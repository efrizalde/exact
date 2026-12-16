//! `app.ts` beside an account partition (LLP 1172.009 E5, E15; LLP 1172.026.006 §8). The
//! account link hands the host the app calls its engine releases; this carrier answers them on
//! an ibex3 runtime that serves one login only. The bytecode compiled from `app.ts` holds no
//! account data and is built once, by the first runtime that needs it; each runtime made from
//! it has a heap of its own. Every change of the link's generation or of the committed login
//! (a sign-out or a sign-in, through any session over the store, a locked or unreadable
//! store, an engine the link retired) and every other door retires the runtime: its channel
//! closes, the answers it had not delivered are dropped and it wakes the host no more, so
//! module state and late answers never reach another login's engine. Its thread ends once
//! the call it is running returns and is joined at a later pump or when the carrier drops,
//! so a pump never waits on it. The link refuses an answer under a passed generation too.
//! The runtime hears only a call's source and arguments: no credential, capability or store
//! handle crosses to it.
use crate::{Carrier, Options, Shared};
use exact_auth_door::{AccountDoor, DoorCapability};
use exact_engine_api::{Call, CallFailure, CallFailureKind, Reply};
use exact_engine_carrier::{Asked, Heard};
use exact_plan::Plan;
use exact_secrets::LeasedBackend;
use exact_store_api::StoreDirectory;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;

/// The door, its generation and the committed login generation one runtime serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scope {
    pub door: u128,
    pub generation: u64,
    pub login: u64,
}

impl Scope {
    /// What `door` shows now.
    pub fn of<B: LeasedBackend + 'static, D: StoreDirectory + 'static>(
        door: &AccountDoor<'_, B, D>,
    ) -> Self {
        Self {
            door: door.id(),
            generation: door.generation(),
            login: door.snapshot().generation,
        }
    }

    /// Whether `capability` was handed out by this scope's door under its generation and
    /// login.
    fn admits(&self, capability: &DoorCapability) -> bool {
        let handed = (
            capability.door_id(),
            capability.generation(),
            capability.login(),
        );
        handed == (self.door, self.generation, self.login)
    }
}

/// The account link's `app.ts` carrier. It lives on the host's pumping thread beside the
/// door; each runtime it starts runs on a thread of its own.
pub struct AccountJsCarrier {
    app: PathBuf,
    plan: Vec<u8>,
    options: Options,
    compiled: Shared,
    wake: Arc<dyn Fn() + Send + Sync>,
    runtime: Option<Runtime>,
    /// The threads of retired runtimes, joined once they end.
    retired: Vec<JoinHandle<()>>,
    next: u64,
}

/// One login's runtime: its thread, the answers it sends back and the calls it owes.
struct Runtime {
    scope: Scope,
    answers: mpsc::Receiver<Heard>,
    owed: BTreeMap<u64, DoorCapability>,
    carrier: Carrier,
}

impl AccountJsCarrier {
    /// A carrier for the app in `app` whose inner plan is `plan`. Nothing is built or started
    /// until the first call. `wake` is called from a runtime's thread whenever an answer is
    /// ready, and the host then pumps; it must not block, and a retired runtime never calls
    /// it.
    pub fn new(
        app: &Path,
        plan: &Plan,
        options: Options,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String> {
        options.admit()?;
        Ok(Self {
            app: app.to_owned(),
            plan: plan.encode(),
            options,
            compiled: Shared::default(),
            wake,
            runtime: None,
            retired: Vec::new(),
            next: 0,
        })
    }

    /// The scope of the runtime running now, if one is.
    pub fn scope(&self) -> Option<Scope> {
        self.runtime.as_ref().map(|runtime| runtime.scope)
    }

    /// Whether no call waits on an answer.
    pub fn settled(&self) -> bool {
        self.runtime
            .as_ref()
            .is_none_or(|runtime| runtime.owed.is_empty())
    }

    /// Pump the door, retire the runtime when its scope has passed, deliver the answers that
    /// arrived, then ask the calls the door hands out, and join the retired runtimes' threads
    /// that have ended: whether any answer or call moved.
    pub fn pump<B: LeasedBackend + 'static, D: StoreDirectory + 'static>(
        &mut self,
        door: &mut AccountDoor<'_, B, D>,
    ) -> bool {
        door.pump();
        self.follow(door);
        let mut moved = self.deliver(door);
        let calls = door.take_calls();
        // Taking the calls pumps the door again, which may have moved on.
        self.follow(door);
        for call in calls {
            self.dispatch(door, call);
            moved = true;
        }
        self.reap(false);
        moved
    }

    /// Retire the runtime when `door` shows another scope than it serves.
    pub fn follow<B: LeasedBackend + 'static, D: StoreDirectory + 'static>(
        &mut self,
        door: &AccountDoor<'_, B, D>,
    ) {
        if self.scope().is_some_and(|scope| scope != Scope::of(door)) {
            self.retire();
        }
    }

    /// Ask one call `door` handed out, on the runtime of the scope it was handed out under,
    /// once the door has read its login again; a call whose scope has passed is dropped
    /// unasked.
    pub fn ask<B: LeasedBackend + 'static, D: StoreDirectory + 'static>(
        &mut self,
        door: &mut AccountDoor<'_, B, D>,
        call: Call<DoorCapability>,
    ) {
        door.pump();
        self.dispatch(door, call);
    }

    /// Join the retired runtimes' threads, waiting for each to end.
    pub fn join_retired(&mut self) {
        self.reap(true);
    }

    fn dispatch<B: LeasedBackend + 'static, D: StoreDirectory + 'static>(
        &mut self,
        door: &mut AccountDoor<'_, B, D>,
        call: Call<DoorCapability>,
    ) {
        self.follow(door);
        let scope = Scope::of(door);
        if !scope.admits(&call.capability) {
            return self.count_dropped(1);
        }
        if self.runtime.is_none() {
            match self.start(scope) {
                Ok(runtime) => self.runtime = Some(runtime),
                Err(why) => {
                    door.deliver(&call.capability, unavailable(why));
                    return;
                }
            }
        }
        let Some(runtime) = &mut self.runtime else {
            return;
        };
        self.next += 1;
        let key = self.next;
        let asked = Asked {
            key,
            source: call.source,
            args: call.args,
        };
        let sent = runtime.carrier.ask(asked);
        runtime.owed.insert(key, call.capability);
        if let Err(why) = sent {
            self.lose(door, why);
        }
    }

    fn start(&self, scope: Scope) -> Result<Runtime, String> {
        let (send, answers) = mpsc::channel();
        let (lost, wake) = (send.clone(), self.wake.clone());
        let woken = wake.clone();
        // Once the runtime is retired its receiver is gone: nothing reaches the host.
        let carrier = Carrier::spawn(
            &self.app,
            self.plan.clone(),
            self.options.clone(),
            self.compiled.clone(),
            Arc::new(move |heard| {
                if send.send(heard).is_ok() {
                    wake();
                }
            }),
            move |why| {
                if lost.send(Heard::Ended(why)).is_ok() {
                    woken();
                }
            },
        )?;
        Ok(Runtime {
            scope,
            answers,
            owed: BTreeMap::new(),
            carrier,
        })
    }

    /// Deliver the answers that arrived, each under the capability its call was handed out
    /// with, while its scope is the door's; the door refuses one whose login has passed.
    /// Whether any arrived.
    fn deliver<B: LeasedBackend + 'static, D: StoreDirectory + 'static>(
        &mut self,
        door: &mut AccountDoor<'_, B, D>,
    ) -> bool {
        let mut moved = false;
        while let Some(runtime) = &mut self.runtime {
            let Ok(heard) = runtime.answers.try_recv() else {
                break;
            };
            moved = true;
            match heard {
                Heard::Answered(answer) => {
                    if let Some(capability) = runtime.owed.remove(&answer.key) {
                        door.deliver(&capability, answer.reply);
                    }
                }
                // The module thread ends only by a panic, which it reports as its end.
                Heard::Ended(why) | Heard::WriteFailed(why) => self.lose(door, why),
            }
            // A delivery pumps the door, which may have moved on.
            self.follow(door);
        }
        moved
    }

    /// The runtime's thread has ended: retire it, and every call it owes fails as
    /// unavailable.
    fn lose<B: LeasedBackend + 'static, D: StoreDirectory + 'static>(
        &mut self,
        door: &mut AccountDoor<'_, B, D>,
        why: String,
    ) {
        let owed = match &mut self.runtime {
            Some(runtime) => std::mem::take(&mut runtime.owed),
            None => return,
        };
        self.retire();
        for capability in owed.into_values() {
            door.deliver(&capability, unavailable(why.clone()));
        }
    }

    /// Close the runtime's channel, drop what it owes and keep its thread to join.
    fn retire(&mut self) {
        if let Some(mut runtime) = self.runtime.take() {
            self.count_dropped(runtime.owed.len());
            self.retired.extend(runtime.carrier.close());
        }
    }

    /// Join the retired threads that have ended, or with `wait` all of them.
    fn reap(&mut self, wait: bool) {
        let (ended, running) = std::mem::take(&mut self.retired)
            .into_iter()
            .partition(|thread| wait || thread.is_finished());
        self.retired = running;
        for thread in ended {
            let _ = thread.join();
            #[cfg(debug_assertions)]
            self.options.counts.count(|work| work.joined += 1);
        }
    }

    #[cfg(debug_assertions)]
    fn count_dropped(&self, dropped: usize) {
        self.options.counts.count(|work| work.dropped += dropped);
    }

    #[cfg(not(debug_assertions))]
    fn count_dropped(&self, _: usize) {}
}

impl Drop for AccountJsCarrier {
    fn drop(&mut self) {
        self.retire();
        self.reap(true);
    }
}

fn unavailable(why: String) -> Reply {
    Reply::Called(Err(CallFailure::new(
        CallFailureKind::Unavailable,
        format!("app.ts: {why}"),
    )))
}
