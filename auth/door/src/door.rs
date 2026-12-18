//! One account at a time (LLP 1172.026 §1.2, LLP 1172.009 E5, E11, E15). The door owns the
//! login (an [`AuthSessionController`]) and the engine that shows it. Signed out, locked or
//! unavailable, the engine runs outside any partition: its collection never opens and a write
//! is refused. Signed in, the account's partition starts through `exact-origin-start` in the
//! account's own directory, and the engine opens over it.
//!
//! Every change of login retires the engine, whichever session over the credential store
//! made it. Any session's write of the committed record, through any handle and in any
//! process, passes the engine's fences at once, on the writer's thread too, before this door
//! has seen it ([`crate::Committed`]). The door reads the record again at each pump, dispatch
//! and delivery, without waiting for the store's lease; a record it cannot read retires the
//! engine like a sign-out, and while another holder has the lease, account work waits:
//! nothing is dispatched or delivered and nothing is handed out. The door's generation rises
//! at once; the writer refuses whatever the old engine posts after it, and the partition's
//! store refuses any commit after it on the writer's thread; the partition closes without
//! waiting (`keep-sealed`: its files stay); and a fresh engine opens for the login that is
//! now committed. A capability the door handed out carries the generation and the committed
//! login it was handed out under, and a reply or a dispatch under an older one is refused.
//!
//! The door answers `exactAccount`, `exactSignIn` and `exactSignOut` itself, one operation at
//! a time, and never waits: a sign-in's browser and token steps are the host's to run. A host
//! pumps it after each wake and after each call into its engine, dispatches the HTTP work it
//! hands out, runs its sign-in steps and answers the app calls it passes on.
use crate::fence::{Engine, Fence, Fenced, FencedDirectory};
use crate::refresh::{RefreshWork, Refreshes, Resend};
use crate::sign_in::{Attempt, Deferred, Kept, SignInWork, Slot};
use crate::{account, Committed, DoorWork, SharedStore, Unheld};
use exact_auth_oauth::AuthSessionController;
use exact_auth_oauth::{AccountSnapshot, AccountState, AuthError, AuthOutcome};
use exact_collection_api::origin::StoreWhy;
use exact_collection_door::{
    CollectionOp, CollectionReply, Collections, EditDelivery, EditReply, OriginRefusal,
    ReplaceRefusal,
};
use exact_engine_api::{Call, CallFailure, CallFailureKind, Calls, Engine as _};
use exact_engine_api::{Reply, Verdict};
use exact_engine_origin::SelectedCollection;
use exact_engine_origin::{descriptor, Capability, Collecting, CollectionLinks};
use exact_origin_start::{AccountDirectory, CloseProgress, Closing, Ended, Launched};
use exact_origin_start::{ProductLinks, Progress, StartRefused, Started, Starting, Why};
use exact_partition_writer::{ProjectedOrigin, Refused};
use exact_plan::collection::{Admission, CollectionPlan, Error as PlanError};
use exact_plan::{Plan, TypesId, Value};
use exact_secrets::LeasedBackend;
use exact_store_api::{Refusal, StoreDirectory};
use exact_store_file_host::{account_collection_partition, NativeDirectory};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::time::{Duration, Instant};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

/// How long a start refused for a lease this door's last writer still holds waits before it
/// is tried again, and how many times it is.
const RETRY: Duration = Duration::from_millis(20);
const RETRIES: u32 = 100;

/// The engine a plan with an account partition runs.
pub type AccountEngine = Collecting;

/// Builds the engine for a checked selection at a writer's epoch, or at epoch 0 outside any
/// partition: the host's measure, viewport, links and draws.
pub type Opener = Rc<dyn Fn(SelectedCollection, Launched) -> Result<AccountEngine, String>>;

/// Makes the store directory of an account's partition, on the partition's writer thread.
pub type Directories<D> = Arc<dyn Fn(u128) -> D + Send + Sync>;

/// What the door is given once.
pub struct DoorConfig {
    pub auth: exact_auth_oauth::AuthConfig,
    /// The account envelope, as the build emitted it.
    pub envelope: Vec<u8>,
    /// The product's reader of the inner origin.
    pub read: fn(&[u8], Admission) -> Result<CollectionPlan, PlanError>,
    /// The app's data directory: each account's partition is under `Accounts/<key>/Origin`.
    pub base: PathBuf,
    /// The secrets the app keeps (`secret.keep`, and the manifest's `auth.secret`).
    pub grants: Vec<String>,
    /// Where each engine opens.
    pub url: String,
    /// How long a partition's writer may stay silent before its start is refused.
    pub silent: Duration,
}

/// A capability the door handed out, under the door's generation and the committed login
/// generation it was handed out under. Only the door makes one, and only that door admits it.
#[derive(Clone, Debug)]
pub struct DoorCapability {
    pub(crate) door: u128,
    pub(crate) generation: u64,
    pub(crate) login: u64,
    pub(crate) credentialed: bool,
    pub(crate) inner: Capability,
    /// A request carrying the login's OAuth credential, sent for the first time: what it is
    /// sent again as after a refresh, once.
    pub(crate) resend: Option<Resend>,
}

impl DoorCapability {
    /// The identity of the door that handed it out ([`AccountDoor::id`]).
    pub fn door_id(&self) -> u128 {
        self.door
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The committed login generation it was handed out under.
    pub fn login(&self) -> u64 {
        self.login
    }

    /// The engine's own capability, for a host's record.
    pub fn engine(&self) -> &Capability {
        &self.inner
    }
}

/// Work ready for the host at one door generation. Send each request through
/// [`AccountDoor::dispatch`], which checks the login again at handoff.
#[derive(Default)]
#[must_use]
pub struct Outbound {
    pub sign_in: Vec<SignInWork>,
    pub refresh: Vec<RefreshWork>,
    pub requests: Vec<DoorWork>,
    pub calls: Vec<Call<DoorCapability>>,
}

/// Where the door is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// No partition: signed out, locked or unavailable, or the partition refused to start.
    Outside,
    /// The account's partition is starting.
    Starting,
    /// The account's partition is open.
    Inside,
    /// The previous login's partition is closing.
    Closing,
    /// No engine opened; [`AccountDoor::failure`] says why.
    Failed,
}

/// The login an engine outside any partition shows: its state, error and generation, and
/// whether its partition's start was refused.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Under {
    state: AccountState,
    error: String,
    login: u64,
    refused: bool,
}

pub(crate) enum Stage {
    Outside(Box<AccountEngine>, Under),
    Starting(Starting<Engine>, String),
    /// A start refused while this door's last writer of the account still held its lease,
    /// tried again at [`AccountDoor::deadline`].
    Retrying(String),
    Inside(Box<Started<Engine, Fenced>>, String),
    Closing(Closing<Engine, Fenced>),
    Failed,
}

/// The account link's door: the login, its partition and the engine over it.
pub struct AccountDoor<'a, B, D = NativeDirectory>
where
    B: LeasedBackend + 'static,
    D: StoreDirectory + 'static,
{
    pub(crate) controller: AuthSessionController<'a, SharedStore<B>, Deferred>,
    pub(crate) backend: &'a SharedStore<B>,
    /// The committed login as the backing store persists it, read under its lease.
    pub(crate) committed: Arc<dyn Committed>,
    /// This door's own identity, which every sign-in ticket it issues carries.
    pub(crate) id: u128,
    pub(crate) config: DoorConfig,
    opener: Opener,
    directories: Directories<D>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// The inner plan: the shapes of the account sources' rows.
    plan: Plan,
    name: String,
    /// The door's generation, which every fence of the shown engine reads.
    live: Arc<AtomicU64>,
    /// The committed login generation the shown engine opened under.
    login: u64,
    /// The committed record's persisted revision as of which the controller's snapshot was
    /// last read whole, and the one the shown engine opened under.
    pub(crate) verified: u64,
    pub(crate) opened: u64,
    /// The last read of the record found the store's lease held: account work waits.
    pub(crate) contended: bool,
    /// Replies delivered while the lease was held, delivered once the record reads again.
    replies: Vec<(DoorCapability, Reply)>,
    pub(crate) stage: Stage,
    calls: Vec<Call<DoorCapability>>,
    pub(crate) work: Vec<DoorWork>,
    /// The token exchange's hand-off with the controller.
    pub(crate) slot: Rc<RefCell<Slot>>,
    pub(crate) attempt: Option<Attempt>,
    pub(crate) attempts: u64,
    pub(crate) steps: Vec<SignInWork>,
    /// An exchange that failed in a way a retry may mend: its callback, its nonce and the
    /// token endpoint's answer when the endpoint answered.
    pub(crate) kept: Option<Kept>,
    /// Bearer requests waiting on a refresh, and the refresh step.
    pub(crate) refresh: Refreshes,
    refused: Option<StartRefused>,
    writer_wake: std::sync::Weak<Arc<dyn Fn() + Send + Sync>>,
    /// When a start refused for this door's own held lease is tried again, and how often
    /// it was.
    retry: Option<Instant>,
    retries: u32,
    /// The account whose writer this door let go of and which may still hold its lease: a
    /// close in progress, or a dropped start's writer closing by itself.
    released: Option<String>,
    failure: Option<String>,
    ended: Option<Ended>,
}

impl<'a, B: LeasedBackend + 'static> AccountDoor<'a, B> {
    /// Load the committed login, with no network, and open its engine: inside the account's
    /// partition, in the native store directory, when signed in; outside any otherwise.
    /// `wake` asks the host to pump after a writer answers or a call releases more work.
    pub fn open(
        config: DoorConfig,
        backend: &'a SharedStore<B>,
        opener: Opener,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String> {
        let native = Arc::new(|partition| NativeDirectory::new(partition, Default::default()));
        Self::open_in(config, backend, native, opener, wake)
    }
}

impl<'a, B: LeasedBackend + 'static, D: StoreDirectory + 'static> AccountDoor<'a, B, D> {
    /// [`AccountDoor::open`], each account's partition in the directory `directories` makes.
    pub fn open_in(
        config: DoorConfig,
        backend: &'a SharedStore<B>,
        directories: Directories<D>,
        opener: Opener,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String> {
        let opened =
            CollectionPlan::decode_with_account(&config.envelope, Admission::Open, config.read)
                .map_err(|e| e.to_string())?;
        if opened.account_partition().is_none() {
            return Err("the account link opens only an envelope that declares `partition account keep-sealed`".into());
        }
        let slot = Rc::new(RefCell::new(Slot::Record(None)));
        let transport = Deferred(slot.clone());
        let mut controller = AuthSessionController::new(config.auth.clone(), backend, transport)
            .map_err(|e| e.to_string())?;
        let mut id = [0; 16];
        getrandom::fill(&mut id).map_err(|_| AuthError::RandomUnavailable.to_string())?;
        // A store that cannot be read is reported by kind in the snapshot (E11).
        let _ = controller.load_initial();
        let verified = controller.committed();
        let mut door = Self {
            controller,
            backend,
            committed: backend.committed(),
            replies: Vec::new(),
            id: u128::from_ne_bytes(id),
            verified,
            opened: verified,
            contended: false,
            plan: opened.plan().clone(),
            name: opened.declaration().name.clone(),
            config,
            opener,
            directories,
            wake,
            live: Arc::new(AtomicU64::new(0)),
            login: 0,
            stage: Stage::Failed,
            calls: Vec::new(),
            work: Vec::new(),
            slot,
            attempt: None,
            attempts: 0,
            steps: Vec::new(),
            kept: None,
            refresh: Refreshes::default(),
            refused: None,
            writer_wake: std::sync::Weak::new(),
            retry: None,
            retries: 0,
            released: None,
            failure: None,
            ended: None,
        };
        door.stage = door.enter();
        Ok(door)
    }

    pub fn snapshot(&self) -> &AccountSnapshot {
        self.controller.snapshot()
    }

    /// The door's own identity, drawn at random when it opened: no two doors share one.
    pub fn id(&self) -> u128 {
        self.id
    }

    /// The door's generation: every capability handed out before it last rose is refused.
    pub fn generation(&self) -> u64 {
        self.live.load(SeqCst)
    }

    pub fn phase(&self) -> Phase {
        match self.stage {
            Stage::Outside(..) => Phase::Outside,
            Stage::Starting(..) | Stage::Retrying(_) => Phase::Starting,
            Stage::Inside(..) => Phase::Inside,
            Stage::Closing(_) => Phase::Closing,
            Stage::Failed => Phase::Failed,
        }
    }

    /// The account key whose partition is starting or open.
    pub fn partition(&self) -> Option<&str> {
        match &self.stage {
            Stage::Starting(_, key) | Stage::Retrying(key) | Stage::Inside(_, key) => Some(key),
            _ => None,
        }
    }

    /// Stop accepting input and drain this window's writer without changing the login.
    pub fn begin_close(mut self) -> Option<Closing<Engine, Fenced>> {
        self.drop_sign_in();
        match std::mem::replace(&mut self.stage, Stage::Failed) {
            Stage::Inside(started, _) => {
                let wake = self.wake.clone();
                Some(started.begin_close(move || wake()))
            }
            Stage::Closing(closing) => Some(closing),
            _ => None,
        }
    }

    /// Inspect the current scene without driving the engine or pumping the door.
    pub fn engine_ref(&self) -> Option<&AccountEngine> {
        match &self.stage {
            Stage::Inside(started, _) => Some(&started.engine.0),
            Stage::Outside(engine, _) => Some(engine),
            _ => None,
        }
    }

    /// The engine shown now; none while a partition starts or closes.
    pub fn engine(&mut self) -> Option<&mut AccountEngine> {
        current(&mut self.stage)
    }

    /// Why the last partition start was refused, until a start succeeds.
    pub fn refusal(&self) -> Option<&StartRefused> {
        self.refused.as_ref()
    }

    /// Why no engine opened, when none did.
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// What the last partition's close left.
    pub fn ended(&self) -> Option<&Ended> {
        self.ended.as_ref()
    }

    /// Whether nothing waits on a writer or a retry: a host waits for a wake, or until
    /// [`Self::deadline`], only while this is false.
    pub fn settled(&self) -> bool {
        if self.contended || self.refresh.waiting() {
            return false;
        }
        match &self.stage {
            Stage::Outside(..) | Stage::Failed => true,
            Stage::Inside(started, _) => started.outstanding == 0,
            Stage::Starting(..) | Stage::Retrying(_) | Stage::Closing(_) => false,
        }
    }

    /// Whether the shown partition's writer has answered everything posted to it, its first
    /// read included, whatever a refresh or a held lease waits on: a host shows a partition's
    /// engine from then, so its first presented revision holds the account's rows.
    pub fn read_landed(&self) -> bool {
        matches!(&self.stage, Stage::Inside(started, _) if started.outstanding == 0)
    }

    /// When the host pumps again with no wake: a start's bound for a silent writer, the
    /// retry of a start refused for this door's own held lease, or the next read of a record
    /// whose lease was held.
    pub fn deadline(&self) -> Option<Instant> {
        let retry = match self.contended {
            true => Some(Instant::now() + RETRY),
            false => [self.retry, self.refresh.deadline()]
                .into_iter()
                .flatten()
                .min(),
        };
        match &self.stage {
            Stage::Starting(starting, _) => {
                Some(retry.map_or(starting.deadline(), |at| at.min(starting.deadline())))
            }
            _ => retry,
        }
    }

    /// The refusal keeping the current login outside its partition.
    pub fn refused_start(&self) -> Option<&StartRefused> {
        match &self.stage {
            Stage::Outside(_, under) if under.refused => self.refusal(),
            _ => None,
        }
    }

    /// A prompt belongs to one generation of this door. A timed-out writer
    /// can still hold the lease until its last callback is dropped.
    pub fn retry_start(&mut self, generation: u64) {
        self.follow();
        if !self.contended
            && self.generation() == generation
            && self.writer_wake.strong_count() == 0
            && self
                .refused_start()
                .is_some_and(|why| why.retry() == exact_origin_start::Retry::Later)
        {
            self.retry_unlock();
        }
    }

    /// Ask the store again after a lock, an unavailable store or a refused start; the engine
    /// follows.
    pub fn retry_unlock(&mut self) {
        let _ = self.controller.retry_unlock();
        if let Stage::Outside(_, under) = &mut self.stage {
            under.refused = false;
        }
        self.reconcile();
    }

    /// Follow the store, move each start and close on, take the engine's work and calls,
    /// answer the account calls, and only then post the engine's collection work and
    /// deliver the writer's answers: a write admitted before a sign-out in the same pump is
    /// fenced. Never waits: a sign-in's steps run on the host's threads, and a record whose
    /// lease another holder has is read again at the next pump, account work waiting.
    pub fn pump(&mut self) {
        self.follow();
        if self.contended {
            return self.advance();
        }
        let mut replies = std::mem::take(&mut self.replies).into_iter();
        for (capability, reply) in replies.by_ref() {
            self.hand_reply(&capability, reply);
            if self.contended {
                break;
            }
        }
        self.replies.extend(replies);
        self.land_held();
        if self.contended {
            return self.advance();
        }
        if self.retry.is_some_and(|at| Instant::now() >= at) {
            self.retry = None;
            if let Stage::Retrying(_) = self.stage {
                self.stage = self.enter();
            }
        }
        self.advance();
        // Answering a call can deliver to the engine and release more work and calls.
        loop {
            self.collect_work();
            if !self.answer_calls() {
                break;
            }
        }
        match &mut self.stage {
            Stage::Inside(started, _) => {
                started.pump();
            }
            Stage::Outside(engine, _) => refuse_outside(engine),
            _ => {}
        }
        self.advance();
        self.advance_refresh();
    }

    /// Pump once and collect every outbound queue. A busy store withholds them
    /// all until the host retries at [`Self::deadline`].
    pub fn take_outbound(&mut self) -> Outbound {
        self.pump();
        if self.contended {
            return Outbound::default();
        }
        // A writer answer or a newly opened partition can release work after
        // the pump's last scan. Answer late calls before the host sleeps. If
        // an answer releases another turn, yield to the host between turns.
        self.collect_work();
        if self.answer_calls() && !self.contended {
            (self.wake)();
        }
        Outbound {
            sign_in: self.drain_sign_in(),
            refresh: self.drain_refresh(),
            requests: self.drain_work(),
            calls: self.drain_calls(),
        }
    }

    /// The app calls the door does not answer, for the host's carrier.
    pub fn take_calls(&mut self) -> Vec<Call<DoorCapability>> {
        self.pump();
        self.drain_calls()
    }

    fn drain_calls(&mut self) -> Vec<Call<DoorCapability>> {
        if self.contended {
            return Vec::new();
        }
        let generation = self.generation();
        let mut calls = std::mem::take(&mut self.calls);
        calls.retain(|call| call.capability.generation == generation);
        calls
    }

    /// Deliver a reply to work or a call the door handed out: refused when its generation
    /// or its login has passed, whichever engine is shown now and whoever signed out (E15).
    /// A credentialed request's failure is told in the door's own words. While another
    /// holder has the store's lease the reply is held (`Queued`), and a pump delivers it, or
    /// refuses it, once the record reads again. A 401 to a request that carried the login's
    /// OAuth credential for the first time is held too (`Queued`): the request waits on a
    /// refresh and is handed out again once ([`crate::RefreshWork`]); a second answer to it
    /// is refused (`StaleGeneration`).
    pub fn deliver(&mut self, capability: &DoorCapability, reply: Reply) -> Verdict {
        self.follow();
        if self.contended {
            self.replies.push((capability.clone(), reply));
            return Verdict::Queued;
        }
        let verdict = self.hand_reply(capability, reply);
        self.pump();
        verdict
    }

    /// Hand a reply to the shown engine, when it is live, holding the store's lease while it
    /// goes in, under which the persisted login must still be the one the engine opened
    /// under: another session's write since the door last read the record, through any
    /// handle, discards the reply and retires the engine. So does a record that cannot be
    /// read then, even once it reads again unmoved: an engine that lost a reply never takes
    /// another. While another holder has the lease the reply waits, queued, for a later pump.
    pub(crate) fn hand_reply(&mut self, capability: &DoorCapability, reply: Reply) -> Verdict {
        if !self.is_live(capability) {
            return Verdict::StaleGeneration;
        }
        if let Some(verdict) = self.intercept(capability, &reply) {
            return verdict;
        }
        let reply = match reply {
            Reply::Failed { kind, .. } if capability.credentialed => Reply::Failed {
                kind,
                message: crate::work::scrubbed(kind),
            },
            reply => reply,
        };
        let (committed, opened) = (&self.committed, self.opened);
        let Some(engine) = current(&mut self.stage) else {
            return Verdict::StaleGeneration;
        };
        let (mut reply, mut verdict) = (Some(reply), Verdict::StaleGeneration);
        let mut kept_bytes: Option<Vec<u8>> = None;
        let held = committed.holding(opened, false, &mut || {
            if let Some(reply) = reply.take() {
                verdict = engine.deliver(&capability.inner, reply);
                if verdict == Verdict::Accepted {
                    kept_bytes = engine.take_kept();
                }
            }
        });
        match (held, reply) {
            (Ok(()), _) => {
                if let (Some(bytes), Stage::Inside(_, key)) = (kept_bytes, &self.stage) {
                    write_account_kept(&self.config.base, key, &bytes);
                }
                if let Some(resend) = &capability.resend {
                    resend.answered();
                }
                verdict
            }
            (Err(Unheld::Busy), Some(reply)) => {
                self.contended = true;
                self.replies.push((capability.clone(), reply));
                Verdict::Queued
            }
            _ => {
                let generation = self.generation();
                self.follow();
                if self.generation() == generation {
                    self.retire();
                }
                Verdict::StaleGeneration
            }
        }
    }

    /// Whether `capability` was handed out by this door under its generation and the login
    /// that is committed now, and no session wrote the record since the shown engine opened.
    pub(crate) fn is_live(&self, capability: &DoorCapability) -> bool {
        capability.door == self.id
            && capability.generation == self.generation()
            && capability.login == self.controller.snapshot().generation
            && self.verified == self.opened
    }

    /// Whether the shown engine still admits an answer to `capability`'s request: one it
    /// cancelled or superseded, under the same login and generation, it does not.
    pub(crate) fn admitted(&mut self, capability: &DoorCapability) -> bool {
        current(&mut self.stage).is_some_and(|engine| engine.admit(&capability.inner).is_ok())
    }

    pub(crate) fn capability(&self, inner: Capability, credentialed: bool) -> DoorCapability {
        DoorCapability {
            door: self.id,
            generation: self.generation(),
            login: self.controller.snapshot().generation,
            credentialed,
            inner,
            resend: None,
        }
    }

    /// Read the committed record again: when another session over the same store signed
    /// out, or in again even as the same subject, or the store cannot be read, the shown
    /// engine retires before anything else it asked for is answered, sent or written.
    pub(crate) fn follow(&mut self) {
        let moved = self.verify();
        if !self.contended && (moved != Ok(false) || self.opened != self.verified) {
            self.reconcile();
        }
    }

    /// Read the record without waiting for its lease. `Ok` says whether it moved, and the
    /// snapshot is then current as of `verified`, the persisted revision it read; an
    /// unreadable store's state is in the snapshot; a held lease sets `contended`.
    fn verify(&mut self) -> Result<bool, AuthError> {
        let moved = self.controller.try_follow_store();
        self.contended = moved == Err(AuthError::StorageBusy);
        if moved.is_ok() {
            self.verified = self.controller.committed();
        }
        moved
    }

    /// Answer the account calls the engine released; whether there were any.
    fn answer_calls(&mut self) -> bool {
        let generation = self.generation();
        let Some(engine) = current(&mut self.stage) else {
            return false;
        };
        let calls = engine.take_calls();
        let answered = !calls.is_empty();
        for call in calls {
            // An earlier call of this batch retired the engine that asked: the rest are fenced.
            if self.generation() != generation {
                break;
            }
            match call.source.as_str() {
                "exactAccount" => {
                    let snapshot = self.shown();
                    let reply =
                        self.reply(&call.source, |p, t| account::account_value(p, t, &snapshot));
                    self.hand(&call.capability, reply);
                }
                "exactSignIn" => self.begin_sign_in(call.capability),
                "exactSignOut" => {
                    let outcome = self.controller.sign_out();
                    // A sign-out ends the open sign-in: the controller dropped it. A refused
                    // one leaves it as it was, for its steps to finish.
                    if outcome.is_ok() {
                        self.end_sign_in();
                    }
                    let outcome = outcome.unwrap_or_else(AuthOutcome::from);
                    self.conclude(&call.source, &call.capability, &outcome);
                }
                _ => {
                    let capability = self.capability(call.capability, false);
                    self.calls.push(Call {
                        capability,
                        target: call.target,
                        source: call.source,
                        args: call.args,
                    });
                }
            }
        }
        answered
    }

    /// The login the account record shows: a signed-in login whose partition was refused
    /// says why in its `error`, which names the collection and no file.
    fn shown(&self) -> AccountSnapshot {
        let mut snapshot = self.controller.snapshot().clone();
        if let (Stage::Outside(_, under), Some(refused)) = (&self.stage, &self.refused) {
            if under.refused {
                snapshot.error = refused.message();
            }
        }
        snapshot
    }

    /// Answer an account operation's `call` with `outcome`. A changed login raises the
    /// generation before the asking engine hears it: nothing it posts from then on reaches
    /// the old partition.
    pub(crate) fn conclude(&mut self, source: &str, call: &Capability, outcome: &AuthOutcome) {
        let moving = self.moving();
        if moving {
            self.live.fetch_add(1, SeqCst);
        }
        let reply = self.reply(source, |p, t| account::outcome_value(p, t, outcome));
        self.hand(call, reply);
        if moving {
            self.leave();
        }
    }

    /// The record the plan's row for `source` declares, as a call's answer.
    fn reply(
        &self,
        source: &str,
        value: impl FnOnce(&Plan, TypesId) -> Result<Value, String>,
    ) -> Reply {
        let row = self
            .plan
            .sources
            .iter()
            .find(|row| self.plan.str(row.name) == source);
        let value = match row {
            Some(row) => value(&self.plan, row.ty),
            None => Err(format!("the plan declares no source `{source}`")),
        };
        let failure = |message: String| CallFailure::new(CallFailureKind::Unavailable, message);
        Reply::Called(value.map(|v| v.to_bytes()).map_err(failure))
    }

    /// Answer the engine shown now, which asked.
    fn hand(&mut self, capability: &Capability, reply: Reply) {
        if let Some(engine) = current(&mut self.stage) {
            engine.deliver(capability, reply);
        }
    }

    /// Retire the engine when the committed login is not the one it shows.
    fn reconcile(&mut self) {
        if self.moving() {
            self.retire();
        }
    }

    /// Retire the shown engine. The generation rises before anything else: whatever the old
    /// engine posts, is answered or sends from now on is refused, on the writer's thread too.
    fn retire(&mut self) {
        self.live.fetch_add(1, SeqCst);
        self.refresh.detach();
        self.leave();
    }

    /// Whether the committed login is not the one the engine shows: another account, the
    /// same account under another login generation, or a record written since the engine
    /// opened, even with the same login (a write that failed after it began, say): an engine
    /// outside is then opened again under the revision read, so its work is not left fenced.
    fn moving(&self) -> bool {
        let snapshot = self.controller.snapshot();
        let wanted = (snapshot.state == AccountState::SignedIn).then_some(&snapshot.account_key);
        match &self.stage {
            Stage::Inside(_, key) | Stage::Starting(_, key) | Stage::Retrying(key) => {
                wanted != Some(key)
                    || snapshot.generation != self.login
                    || self.opened != self.verified
            }
            // A refused start stays outside until the login changes or a retry is asked.
            Stage::Outside(_, under) if under.refused => {
                (snapshot.state, snapshot.generation) != (under.state, under.login)
                    || self.opened != self.verified
            }
            Stage::Outside(_, under) => {
                wanted.is_some()
                    || (snapshot.state, &snapshot.error, snapshot.generation)
                        != (under.state, &under.error, under.login)
                    || self.opened != self.verified
            }
            Stage::Closing(_) => false,
            Stage::Failed => true,
        }
    }

    /// Leave the retired engine: close its partition, or open the committed login's stage.
    /// An open sign-in ends with it.
    fn leave(&mut self) {
        self.drop_sign_in();
        self.retries = 0;
        self.stage = match std::mem::replace(&mut self.stage, Stage::Failed) {
            Stage::Inside(started, key) => {
                self.released = Some(key);
                let wake = self.wake.clone();
                Stage::Closing(started.begin_close(move || wake()))
            }
            Stage::Closing(closing) => Stage::Closing(closing),
            // A dropped start's writer closes by itself.
            Stage::Starting(_, key) | Stage::Retrying(key) => {
                self.released = Some(key);
                self.retry = None;
                self.enter()
            }
            Stage::Outside(..) | Stage::Failed => {
                self.retry = None;
                self.enter()
            }
        };
        self.advance();
    }

    fn advance(&mut self) {
        loop {
            self.stage = match std::mem::replace(&mut self.stage, Stage::Failed) {
                Stage::Starting(starting, key) => match starting.pump() {
                    Progress::Waiting(starting) => Stage::Starting(starting, key),
                    Progress::Ready(started) => self.inside(started, key),
                    Progress::Refused(why) => self.refused(why, key),
                },
                Stage::Closing(closing) => match closing.pump() {
                    CloseProgress::Closing(closing) => Stage::Closing(closing),
                    CloseProgress::Closed(ended) => {
                        // The writer let its lease go: a refusal from now on is another's.
                        self.released = None;
                        self.ended = Some(ended);
                        self.stage = self.enter();
                        continue;
                    }
                },
                other => other,
            };
            return;
        }
    }

    fn inside(&mut self, started: Started<Engine>, key: String) -> Stage {
        let fence = self.fence();
        let mut started = started.with_door(move |writer| Fenced::new(writer, fence));
        let kept = read_account_kept(&self.config.base, &key);
        if let Err(refusal) = started
            .engine
            .0
            .open_kept_for_account(&self.config.url, &key, &kept)
        {
            self.failure = Some(format!("{refusal:?}"));
        }
        started.post_released();
        (self.retries, self.refused, self.released) = (0, None, None);
        Stage::Inside(Box::new(started), key)
    }

    /// A fence for what opens now: the door's generation and the login revision the shown
    /// engine opens under.
    fn fence(&self) -> Fence {
        Fence::new(self.live.clone(), self.committed.clone(), self.opened)
    }

    /// The stage the committed login asks for, read again: its partition when signed in.
    fn enter(&mut self) -> Stage {
        let _ = self.verify();
        let snapshot = self.controller.snapshot().clone();
        (self.login, self.opened) = (snapshot.generation, self.verified);
        if snapshot.state == AccountState::SignedIn {
            match self.start(&snapshot) {
                Ok(starting) => return Stage::Starting(starting, snapshot.account_key),
                Err(why) => return self.refused(why, snapshot.account_key),
            }
        }
        self.outside(false)
    }

    /// A refused start. Only a lease this door's own last writer of the account still holds
    /// is waited for: tried again shortly, a bounded number of times, with no engine shown.
    /// Any other refusal (another session holds the partition, the disk is full, the files
    /// are denied, the writer was silent) goes outside, and the account record says why.
    fn refused(&mut self, why: StartRefused, key: String) -> Stage {
        let busy = matches!(why.why, Why::Store(Refused::Store(Refusal::Busy)));
        let own = busy && self.released.as_deref() == Some(key.as_str());
        self.refused = Some(why);
        if own && self.retries < RETRIES {
            self.retries += 1;
            self.retry = Some(Instant::now() + RETRY);
            return Stage::Retrying(key);
        }
        if own {
            self.released = None;
        }
        self.retries = 0;
        self.outside(true)
    }

    fn outside(&mut self, refused: bool) -> Stage {
        let snapshot = self.controller.snapshot();
        let under = Under {
            state: snapshot.state,
            error: snapshot.error.clone(),
            login: snapshot.generation,
            refused,
        };
        let opened = self.decode().map_err(|e| e.to_string()).and_then(|plan| {
            let selection = CollectionLinks::for_admitted_plan(&plan).select(plan)?;
            let app_id = selection.plan().plan().app_id.clone();
            let mut engine = (self.opener)(selection, Launched { app_id, epoch: 0 })?;
            engine
                .open(&self.config.url)
                .map_err(|refusal| format!("{refusal:?}"))?;
            Ok(engine)
        });
        match opened {
            Ok(engine) => Stage::Outside(Box::new(engine), under),
            Err(why) => {
                self.failure = Some(why);
                Stage::Failed
            }
        }
    }

    fn decode(&self) -> Result<CollectionPlan, PlanError> {
        CollectionPlan::decode_with_account(
            &self.config.envelope,
            Admission::Open,
            self.config.read,
        )
    }

    /// Start the account's partition. Its directory refuses every commit once this login's
    /// generation has passed, so the writer's thread fences what was posted before it rose.
    fn start(&mut self, snapshot: &AccountSnapshot) -> Result<Starting<Engine>, StartRefused> {
        let account = AccountDirectory::new(&self.config.base, &snapshot.account_key)?;
        let plan = self.decode().map_err(|error| StartRefused {
            name: self.name.clone(),
            path: account.path().into(),
            why: Why::Envelope(error.to_string()),
        })?;
        let app_id = plan.plan().app_id.clone();
        let partition =
            account_collection_partition(&app_id, &snapshot.issuer, &snapshot.subject, &self.name);
        // The collection's declared order is kept by the writer's projected entries.
        let writer = plan.projected_order().and(ProjectedOrigin::LINKS);
        let links = ProductLinks {
            collection: CollectionLinks::for_admitted_plan(&plan),
            writer,
        };
        let opener = self.opener.clone();
        // The door keeps its own wake for future starts. Track just this
        // writer's copies, including one held past a startup timeout.
        let wake = Arc::new(self.wake.clone());
        self.writer_wake = Arc::downgrade(&wake);
        let (directories, fence) = (self.directories.clone(), self.fence());
        exact_origin_start::start_account(
            plan,
            links,
            account,
            move || FencedDirectory::new(directories(partition), fence),
            descriptor,
            self.config.silent,
            move || wake(),
            move |launched, selection| opener(selection, launched).map(Engine),
        )
    }
}

pub(crate) fn current(stage: &mut Stage) -> Option<&mut AccountEngine> {
    match stage {
        Stage::Outside(engine, _) => Some(engine),
        Stage::Inside(started, _) => Some(&mut started.engine.0),
        _ => None,
    }
}

/// Maximum size of an account-scoped `kept.exkp` image read from disk (`LLP 1162.000` D2).
const ACCOUNT_KEPT_MAX_BYTES: u64 = 512 * 1024;

/// Returns `<base>/Accounts/<account_key>/kept.exkp` using `AccountDirectory`'s validated path.
fn account_kept_path(base: &std::path::Path, key: &str) -> Option<PathBuf> {
    let dir = AccountDirectory::new(base, key).ok()?;
    Some(dir.path().parent()?.join("kept.exkp"))
}

fn read_account_kept(base: &std::path::Path, key: &str) -> Vec<u8> {
    let Some(path) = account_kept_path(base, key) else {
        return Vec::new();
    };
    let Ok(meta) = std::fs::metadata(&path) else {
        return Vec::new();
    };
    if meta.len() > ACCOUNT_KEPT_MAX_BYTES {
        return Vec::new();
    }
    std::fs::read(&path).unwrap_or_default()
}

fn write_account_kept(base: &std::path::Path, key: &str, bytes: &[u8]) {
    use std::io::Write;
    if bytes.len() as u64 > ACCOUNT_KEPT_MAX_BYTES {
        return;
    }
    let Some(path) = account_kept_path(base, key) else {
        return;
    };
    let Some(parent) = path.parent() else {
        return;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let mut nonce_bytes = [0u8; 8];
    if getrandom::fill(&mut nonce_bytes).is_err() {
        return;
    }
    let nonce = u64::from_le_bytes(nonce_bytes);
    let pid = std::process::id();
    let mut created = None;
    for attempt in 0..16u32 {
        let tmp = parent.join(format!("kept.{pid}.{nonce:016x}.{attempt}.tmp"));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        match opts.open(&tmp) {
            Ok(file) => {
                created = Some((tmp, file));
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return,
        }
    }
    let Some((tmp, mut file)) = created else {
        return;
    };
    let write_ok = file.write_all(bytes).and_then(|()| file.sync_all()).is_ok();
    drop(file);
    if !write_ok {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    #[cfg(unix)]
    if let Ok(dir) = std::fs::File::open(parent) {
        let _ = dir.sync_all();
    }
}

#[cfg(test)]
mod kept_tests {
    use super::*;

    #[test]
    fn write_account_kept_handles_concurrent_same_process_writes_and_refuses_symlinks() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let key = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        // Concurrent writers in the same process never collide on a shared PID temp file
        // and leave a valid complete payload without stray temp files.
        let payload_a = vec![b'a'; 128];
        let payload_b = vec![b'b'; 128];
        std::thread::scope(|scope| {
            let t1 = scope.spawn(|| {
                for _ in 0..16 {
                    write_account_kept(base, key, &payload_a);
                }
            });
            let t2 = scope.spawn(|| {
                for _ in 0..16 {
                    write_account_kept(base, key, &payload_b);
                }
            });
            t1.join().unwrap();
            t2.join().unwrap();
        });
        let read_back = read_account_kept(base, key);
        assert!(read_back == payload_a || read_back == payload_b);
        let parent = account_kept_path(base, key)
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let leftover_tmps: Vec<_> = std::fs::read_dir(&parent)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(
            leftover_tmps.is_empty(),
            "leftover tmp files: {leftover_tmps:?}"
        );

        // A pre-existing symlink at the predictable PID-only temp name is never followed or overwritten.
        #[cfg(unix)]
        {
            let outside = temp.path().join("outside.txt");
            std::fs::write(&outside, b"untouched").unwrap();
            let pid_tmp = parent.join(format!("kept.{}.tmp", std::process::id()));
            std::os::unix::fs::symlink(&outside, &pid_tmp).unwrap();
            write_account_kept(base, key, b"fresh-bytes");
            assert_eq!(std::fs::read(&outside).unwrap(), b"untouched");
            assert_eq!(read_account_kept(base, key), b"fresh-bytes");
        }
    }
}

/// Outside any partition a write has nowhere to go: refuse each, as a writer that must recover
/// refuses it. The opening stays unanswered, so the collection shows pending, not failed.
fn refuse_outside(engine: &mut AccountEngine) {
    loop {
        let work = Collections::take_collection_work(engine);
        if work.is_empty() {
            return;
        }
        for work in work {
            let recover = OriginRefusal::RecoveryRequired;
            let reply = match work.op {
                CollectionOp::Open { .. } => continue,
                CollectionOp::Replace { .. } => {
                    CollectionReply::Replaced(Err(ReplaceRefusal::Port(recover)))
                }
                CollectionOp::CommitPage(_) => CollectionReply::Paged(Box::new(Err(
                    exact_collection_door::PageRefused::Replace(ReplaceRefusal::Port(recover)),
                ))),
                CollectionOp::Read { .. } => {
                    CollectionReply::Read(Err(OriginRefusal::Store(StoreWhy::RetryWhenAvailable)))
                }
                CollectionOp::Edit(edit) => {
                    CollectionReply::Edited(EditDelivery::Answer(EditReply::Refused {
                        op: edit.op,
                        why: recover,
                    }))
                }
            };
            Collections::deliver_collection(engine, &work.capability, reply);
        }
    }
}

impl<B: LeasedBackend + 'static, D: StoreDirectory + 'static> Drop for AccountDoor<'_, B, D> {
    /// A door that goes away lets the store's sign-in go with it.
    fn drop(&mut self) {
        self.backend.logins().release(self.id);
    }
}
