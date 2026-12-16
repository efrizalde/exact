//! The Apple host's account origin (LLP 1172.026.006 §8, LLP 1172.009 E5, E11, E15). One value
//! per session controller owns the credential store, the account door over it and everything
//! the door hands the host (P12). It never blocks the pumping thread (P2): the envelope and the
//! store's handle are read on the origin's own start thread, which also makes the door's first
//! read of the store, so the pumping thread opens the door with no Security call; after an
//! unlock the store is read again on a thread of its own before the door reloads; the store's
//! lease is only tried on the pumping thread ([`Trying`]); the door's partition starts and
//! closes on its writer's thread, the sheet answers on the host's main thread, every request
//! is sent by the host's carrier, and a token request waits on a thread of its own.
//!
//! The pump that lands such a read only opens or reloads the door from it, and wakes the host:
//! the pump after it reads the store itself, so every request is handed off under the login
//! as it stands then, never as a read made before another handle signed out.
//!
//! A cold launch with a kept login opens that account's partition with no network; signed out,
//! the engine runs outside any partition and no directory is made; before first unlock the
//! account reads `locked` and the store is left as it is, and once protected data is available
//! the door reads it again and opens the account; a notice heard before the door opened is
//! kept until it has. While the system prewarms the app nothing is read: the door opens when
//! the app becomes active.
//!
//! Each scene's controller owns its origin, and so its own handle on the credential store, as
//! another process would: the store's lease fences every write across handles, and a door
//! follows a login another handle changed at its next pump, which the host runs at every
//! activation. The one-open-sign-in reservation is a handle's, so two scenes may each show
//! a sheet; the store commits one login, and the other door follows it.
//!
//! The door retires its engine at every change of login, whoever made it. The origin counts
//! the engines it has shown: each new one is a new mount, and the host shows it in a fresh
//! session view, so nothing a person typed under one account reaches another. A view of an
//! earlier mount is refused. A partition's engine is mounted once its writer answered its first
//! read, whatever a refresh or a request waits on, so its first presented revision already
//! shows the account's rows.
//!
//! Every request the origin hands the carrier has an id, a token request's included. When the
//! shown engine cancels a request, the login that asked for it retires, or the sign-in attempt
//! a token exchange is for is no longer the open one, the origin tells the carrier to cancel
//! it: the carrier stops the transfer and answers it once, as refused. So it does for every
//! request in flight when the origin goes.
use crate::carrier::{Answer, Carrier, Completion, ExchangeGate, HostTransport, Inbox};
use crate::launch::Launch;
use crate::startup::{prime, Answers, Start, Trying};
use exact_apple_auth::answer;
use exact_auth_door::{AccountDoor, AccountEngine, Phase, SharedStore, SignInStep, SignInTicket};
use exact_auth_oauth::{AccountSnapshot, AccountState, AuthConfig};
use exact_engine_api::{CallFailure, CallFailureKind, Engine, Reply, Ticket, Verdict};
use exact_secrets::LeasedBackend;
use exact_store_api::StoreDirectory;
use exact_store_file_host::NativeDirectory;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// Whether the system is prewarming the app (`ActivePrewarm=1`): no credential or partition is
/// read until it becomes active (LLP 1192 §S3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Startup {
    Active,
    Prewarming,
}

/// What the origin's start thread prepares: the envelope's bytes, the store's handle and the
/// sign-in configuration the door's first read of the store is made for.
pub struct Prepared<B> {
    pub envelope: Vec<u8>,
    pub backend: B,
    pub auth: AuthConfig,
}

/// Launches the door from the envelope the start thread read, on the pumping thread.
pub type Launcher<D> = Box<dyn FnOnce(Vec<u8>) -> Result<Launch<D>, String>>;

type Landed<B> = (Vec<u8>, Arc<B>, Answers);

/// A request the carrier has not answered: the login generation that asked, and the shown
/// engine's ticket or the sign-in attempt it is for. A refresh is for neither.
struct Flight {
    generation: u64,
    ticket: Option<Ticket>,
    attempt: Option<SignInTicket>,
    gate: Option<Arc<ExchangeGate>>,
}

/// The account origin of one session controller.
pub struct AccountOrigin<B: LeasedBackend + 'static, D: StoreDirectory + 'static = NativeDirectory>
{
    /// Declared before `store`, which it borrows, so it is dropped first.
    door: Option<AccountDoor<'static, Trying<B>, D>>,
    /// Boxed so its address holds while the origin moves. Set once, never replaced or moved
    /// out.
    store: Option<Box<SharedStore<Trying<B>>>>,
    launch: Option<Launch<D>>,
    /// The start thread's work and what launches the door once it lands.
    starting: Option<(Start<Landed<B>>, Launcher<D>)>,
    /// The store read again after an unlock, on a thread of its own.
    unlocking: Option<Start<Answers>>,
    /// Protected data became available before the door opened: it is read again once it has.
    pending_unlock: bool,
    /// The sign-in configuration the store is read for.
    auth: Option<AuthConfig>,
    /// Whether the app is active, so the door opens once the store and launch are prepared.
    active: bool,
    /// The manifest's callback, which every sheet returns to.
    callback: String,
    carrier: Arc<dyn Carrier>,
    inbox: Arc<Inbox>,
    /// The door's generation and phase of the engine shown now.
    shown: Option<(u64, Phase)>,
    /// The engine shown now, counted from 1; 0 while none is.
    mount: u64,
    mounts: u64,
    /// Completions refused because their engine had retired.
    stale: u64,
    /// The last request id handed out; token requests are numbered with the rest.
    requests: u64,
    /// Each request the carrier has not answered, by id.
    in_flight: HashMap<u64, Flight>,
    /// Requests the origin told the carrier to cancel.
    cancelled: u64,
    /// Why the origin could not begin or its door could not open.
    failure: Option<String>,
}

impl<B: LeasedBackend + 'static, D: StoreDirectory + 'static> AccountOrigin<B, D> {
    /// An origin over `backend`, launched by `launch`, whose sheet and requests `carrier`
    /// carries; `wake` asks the host to pump, from any thread. Nothing is read while
    /// `startup` is `Prewarming`.
    pub fn new(
        backend: B,
        launch: Launch<D>,
        carrier: Arc<dyn Carrier>,
        wake: Arc<dyn Fn() + Send + Sync>,
        startup: Startup,
    ) -> Self {
        let mut origin = Self::starting(carrier, wake);
        origin.active = startup == Startup::Active;
        origin.prepared(backend, launch);
        origin
    }

    /// An active origin whose `prepare` runs on the origin's own start thread, which then makes
    /// the door's first read of the store and wakes the host. The pump after that launches the
    /// door with `launch`, its first read answered from what the start thread heard.
    pub fn begin(
        carrier: Arc<dyn Carrier>,
        wake: Arc<dyn Fn() + Send + Sync>,
        prepare: impl FnOnce() -> Result<Prepared<B>, String> + Send + 'static,
        launch: Launcher<D>,
    ) -> Self {
        let start = Start::spawn(
            move || {
                let Prepared {
                    envelope,
                    backend,
                    auth,
                } = prepare()?;
                let backend = Arc::new(backend);
                let answers = prime(&backend, auth);
                Ok((envelope, backend, answers))
            },
            wake.clone(),
        );
        let mut origin = Self::starting(carrier, wake);
        origin.starting = Some((start, launch));
        origin
    }

    /// An active origin whose store and launch are still being prepared off the pumping
    /// thread: it shows nothing until [`Self::prepared`], or [`Self::refused`].
    pub fn starting(carrier: Arc<dyn Carrier>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            door: None,
            callback: String::new(),
            store: None,
            launch: None,
            starting: None,
            unlocking: None,
            pending_unlock: false,
            auth: None,
            active: true,
            carrier,
            inbox: Inbox::new(wake),
            shown: None,
            mount: 0,
            mounts: 0,
            stale: 0,
            requests: 0,
            in_flight: HashMap::new(),
            cancelled: 0,
            failure: None,
        }
    }

    /// The store and launch are prepared: the door opens now when the app is active.
    pub fn prepared(&mut self, backend: B, launch: Launch<D>) {
        self.install(Trying::new(backend), launch);
    }

    fn install(&mut self, store: Trying<B>, launch: Launch<D>) -> bool {
        if self.store.is_some() {
            return false;
        }
        self.callback = launch.config.auth.callback_uri.clone();
        self.auth = Some(launch.config.auth.clone());
        self.store = Some(Box::new(SharedStore::new(store)));
        self.launch = Some(launch);
        self.active && self.open()
    }

    /// The store or launch could not be prepared: the origin shows nothing, and says why.
    pub fn refused(&mut self, why: String) {
        self.failure = Some(why);
    }

    /// The app is active: open the door once its store and launch are prepared.
    pub fn activate(&mut self) {
        self.active = true;
        self.open();
    }

    /// The store, for the door that borrows it.
    fn shared(&self) -> Option<&'static SharedStore<Trying<B>>> {
        let store = self.store.as_deref()?;
        // SAFETY: `store` is boxed, set once, never moved out or replaced, and outlives
        // `door`, which is declared before it and dropped first; no `&mut` to the door leaves
        // this value.
        Some(unsafe { &*(store as *const _) })
    }

    /// Open the door once, reading the kept login with no network and without waiting for
    /// the store's lease, and start the account's partition when it is signed in. The load is
    /// answered from the start thread's read, when it made one.
    fn open(&mut self) -> bool {
        let Some(store) = self.shared() else {
            return false;
        };
        let Some(launch) = self.launch.take() else {
            return false;
        };
        let wake = self.inbox.clone();
        let wake = Arc::new(move || wake.wake());
        let Launch {
            config,
            product,
            directories,
        } = launch;
        let opened = store
            .backend()
            .trying(|| AccountDoor::launch_in(config, product, store, directories, wake));
        match opened {
            Ok(door) => self.door = Some(door),
            Err(why) => self.failure = Some(why),
        }
        self.loaded()
    }

    /// The door opened or reloaded from a read of the store, whose answers went with it: ask
    /// for the pump that reads the store itself. An unlock heard while the door opened is read
    /// now, when the door reads `locked`, and that read's wake asks for the pump instead, so
    /// the door reloads from it off the pumping thread.
    fn loaded(&mut self) -> bool {
        let locked = self
            .snapshot()
            .is_some_and(|s| s.state == AccountState::Locked);
        match std::mem::take(&mut self.pending_unlock) && locked {
            true => self.protected_data_available(),
            false => self.wake(),
        }
        self.follow_engine()
    }

    /// Whether the door has opened.
    pub fn active(&self) -> bool {
        self.door.is_some()
    }

    /// Protected data became available: read the store again, so a login that was `locked`
    /// before first unlock opens its partition.
    ///
    /// The store is read on a thread of the origin's own, which wakes the host; the pump after
    /// it reloads the door from that read, with no Security call on the pumping thread. Heard
    /// before the door opened, it is kept until the door has.
    pub fn protected_data_available(&mut self) {
        let (Some(_), Some(store), Some(auth)) = (&self.door, self.shared(), &self.auth) else {
            self.pending_unlock = self.door.is_none();
            return;
        };
        let (inner, auth) = (store.backend().inner(), auth.clone());
        let wake = self.inbox.clone();
        let wake = Arc::new(move || wake.wake());
        self.unlocking = Some(Start::spawn(move || Ok(prime(&inner, auth)), wake));
    }

    /// Land the start or the unlock read when it is done, opening or reloading the door from
    /// it; otherwise deliver what landed, pump the door, hand its sign-in steps, refreshes and
    /// requests to the host, and answer the app calls it does not take. Whether a new engine
    /// is shown, or the shown one went away: the host then mounts [`Self::mount`].
    pub fn pump(&mut self) -> bool {
        if let Some(landed) = self.starting.as_ref().and_then(|(start, _)| start.take()) {
            let (_, launch) = self.starting.take().expect("the start lands once");
            let launched = landed.and_then(|(envelope, backend, answers)| {
                Ok((Trying::primed(backend, Some(answers)), launch(envelope)?))
            });
            return match launched {
                Ok((store, launch)) => self.install(store, launch),
                Err(why) => {
                    self.refused(why);
                    false
                }
            };
        }
        if let Some(read) = self.unlocking.as_ref().and_then(Start::take) {
            self.unlocking = None;
            if let (Ok(answers), Some(store), Some(door)) = (read, self.shared(), &mut self.door) {
                store.backend().prime(answers);
                store.backend().trying(|| door.retry_unlock());
                return self.loaded();
            }
        }
        self.pump_door()
    }

    fn pump_door(&mut self) -> bool {
        let Some(door) = self.door.as_mut() else {
            return false;
        };
        for completion in self.inbox.take() {
            let verdict = match completion {
                Completion::Authorized(ticket, callback) => door.authorized(&ticket, callback),
                Completion::Exchanged(id, ticket, done) => {
                    self.in_flight.remove(&id);
                    door.exchanged(&ticket, done)
                }
                Completion::Unsent(id) => {
                    self.in_flight.remove(&id);
                    continue;
                }
                Completion::Refreshed(id, ticket, done) => {
                    self.in_flight.remove(&id);
                    door.refreshed(&ticket, done)
                }
                Completion::Answered(id, capability, reply) => {
                    self.in_flight.remove(&id);
                    door.deliver(&capability, reply)
                }
            };
            if verdict == Verdict::StaleGeneration {
                self.stale += 1;
            }
        }
        door.pump();
        for work in door.take_sign_in() {
            let ticket = work.ticket().clone();
            match work.step() {
                SignInStep::Authorize { url } => {
                    let inbox = self.inbox.clone();
                    inbox.owe();
                    self.carrier.authorize(
                        url,
                        &self.callback,
                        Box::new(move |end, url| {
                            let callback = answer(end, &url);
                            inbox.push(Completion::Authorized(ticket, callback));
                        }),
                    );
                }
                SignInStep::Exchange { .. } => {
                    self.requests += 1;
                    let id = self.requests;
                    let gate = Arc::new(ExchangeGate::default());
                    let flight = Flight {
                        generation: door.generation(),
                        ticket: None,
                        attempt: Some(ticket.clone()),
                        gate: Some(gate.clone()),
                    };
                    self.in_flight.insert(id, flight);
                    let inbox = self.inbox.clone();
                    let transport = HostTransport::gated(self.carrier.clone(), id, gate);
                    inbox.owe();
                    off_main(move || match work.exchange_with(&transport) {
                        Some(done) => inbox.push(Completion::Exchanged(id, ticket, done)),
                        None => inbox.push(Completion::Unsent(id)),
                    });
                }
            }
        }
        for step in door.take_refresh() {
            self.requests += 1;
            let id = self.requests;
            let gate = Arc::new(ExchangeGate::default());
            let flight = Flight {
                generation: door.generation(),
                ticket: None,
                attempt: None,
                gate: Some(gate.clone()),
            };
            self.in_flight.insert(id, flight);
            let inbox = self.inbox.clone();
            let transport = HostTransport::gated(self.carrier.clone(), id, gate);
            inbox.owe();
            off_main(move || {
                let done = step.refresh_with(&transport);
                inbox.push(Completion::Refreshed(id, step.ticket().clone(), done));
            });
        }
        for work in door.take_work() {
            let (inbox, carrier) = (self.inbox.clone(), self.carrier.clone());
            let capability = work.capability().clone();
            let ticket = AccountEngine::info(capability.engine()).ticket;
            let generation = capability.generation();
            let id = self.requests + 1;
            // The carrier only takes the request: the door holds the store's lease while it
            // does, and nothing waits for the answer here.
            let owed = inbox.clone();
            let sent = door.dispatch(&work, move |out| {
                owed.owe();
                let request = crate::Request {
                    id,
                    method: out.method.into(),
                    url: out.url.into(),
                    headers: out.headers.to_vec(),
                    body: out.body.to_vec(),
                };
                let done = move |answer: Answer| {
                    inbox.push(Completion::Answered(id, capability, answer.reply()));
                };
                carrier.send(request, Box::new(done));
            });
            if sent.is_ok() {
                self.requests = id;
                let (ticket, attempt) = (Some(ticket), None);
                let flight = Flight {
                    generation,
                    ticket,
                    attempt,
                    gate: None,
                };
                self.in_flight.insert(id, flight);
            }
        }
        let cancelled = door
            .engine()
            .map(Engine::take_cancelled)
            .unwrap_or_default();
        for call in door.take_calls() {
            let failure = CallFailure::new(
                CallFailureKind::Unavailable,
                format!(
                    "the Apple account host answers no app call `{}`",
                    call.source
                ),
            );
            door.deliver(&call.capability, Reply::Called(Err(failure)));
        }
        let open = door.attempt().cloned();
        self.cancel(|flight| flight.ticket.is_some_and(|t| cancelled.contains(&t)));
        // A token exchange for an attempt that ended, or that another replaced, stops.
        self.cancel(|flight| flight.attempt.is_some() && flight.attempt != open);
        self.follow_engine()
    }

    /// Count a new mount when the door shows another engine than the one shown, or none. A
    /// partition's engine is shown once its writer answered its first read, so the first
    /// revision a view presents of it holds its rows, whatever a refresh or a request waits
    /// on; until then none is shown, and a view of the engine before it is refused.
    fn follow_engine(&mut self) -> bool {
        let Some(door) = self.door.as_mut() else {
            return false;
        };
        let current = door
            .engine()
            .is_some()
            .then(|| (door.generation(), door.phase()));
        if current == self.shown {
            return false;
        }
        let (generation, read) = (door.generation(), door.read_landed());
        // Every request of a retired login stops: its answer would be refused anyway.
        self.cancel(|flight| flight.generation != generation);
        if matches!(current, Some((_, Phase::Inside))) && !read {
            let shown = self.mount != 0;
            self.mount = 0;
            return shown;
        }
        self.shown = current;
        self.mount = match current {
            Some(_) => {
                self.mounts += 1;
                self.mounts
            }
            None => 0,
        };
        true
    }

    /// Tell the carrier to cancel each request in flight that `stops`. Each leaves the flight
    /// then, and the carrier answers it once, refused.
    fn cancel(&mut self, stops: impl Fn(&Flight) -> bool) {
        let mut ids: Vec<u64> = self
            .in_flight
            .iter()
            .filter(|(_, flight)| stops(flight))
            .map(|(id, _)| *id)
            .collect();
        ids.sort_unstable();
        for id in ids {
            let flight = self.in_flight.remove(&id);
            self.cancelled += 1;
            let tell_carrier = flight.and_then(|f| f.gate).is_none_or(|gate| gate.cancel());
            if tell_carrier {
                self.carrier.cancel(id);
            }
        }
    }

    /// Requests the origin told the carrier to cancel.
    pub fn cancelled(&self) -> u64 {
        self.cancelled
    }

    /// The engine shown now, counted from 1; 0 while none is.
    pub fn mount(&self) -> u64 {
        self.mount
    }

    /// The shown engine, when `mount` is still the one shown: a view of an earlier mount is
    /// refused, so what it posts never reaches another login's engine.
    pub fn engine_for(&mut self, mount: u64) -> Result<&mut AccountEngine, String> {
        if mount == 0 || mount != self.mount {
            return Err("StaleGeneration; the account changed: show the view now mounted".into());
        }
        self.engine().ok_or_else(|| "no engine is shown".into())
    }

    /// The shown engine, whichever mount it is.
    pub fn engine(&mut self) -> Option<&mut AccountEngine> {
        self.door.as_mut()?.engine()
    }

    pub fn snapshot(&self) -> Option<&AccountSnapshot> {
        self.door.as_ref().map(|door| door.snapshot())
    }

    pub fn phase(&self) -> Option<Phase> {
        self.door.as_ref().map(|door| door.phase())
    }

    pub fn generation(&self) -> u64 {
        self.door.as_ref().map_or(0, |door| door.generation())
    }

    /// The account key whose partition is starting or open.
    pub fn partition(&self) -> Option<String> {
        self.door.as_ref()?.partition().map(str::to_owned)
    }

    /// Whether nothing waits on a writer, a retry, a refresh, a read of the store or the host:
    /// every step and request handed out has answered and been delivered.
    pub fn settled(&self) -> bool {
        let door = self.door.as_ref().is_none_or(|door| door.settled());
        let reading = self.starting.is_some() || self.unlocking.is_some();
        door && !reading && self.inbox.outstanding() == 0
    }

    /// How many sheets, token requests, refreshes and requests handed to the host have not
    /// answered yet.
    pub fn outstanding(&self) -> usize {
        self.inbox.outstanding()
    }

    /// When the host pumps again with no wake.
    pub fn deadline(&self) -> Option<Instant> {
        self.door.as_ref()?.deadline()
    }

    /// Nanoseconds from `now` until the host pumps again with no wake, or `u64::MAX` while
    /// it waits for one.
    pub fn wait_ns(&self, now: Instant) -> u64 {
        wait_ns(self.settled(), self.deadline(), now)
    }

    /// Completions refused because the engine that asked had retired.
    pub fn stale(&self) -> u64 {
        self.stale
    }

    /// Why the door did not open or no engine did.
    pub fn failure(&self) -> Option<String> {
        let door = self.door.as_ref().and_then(|door| door.failure());
        self.failure.clone().or(door.map(str::to_owned))
    }

    /// Why the origin could not begin or its door could not open: it shows nothing.
    pub fn begin_failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// Why the last partition start was refused, until one succeeds.
    pub fn refusal(&self) -> Option<String> {
        Some(self.door.as_ref()?.refusal()?.message())
    }

    /// Ask the host to pump.
    pub(crate) fn wake(&self) {
        self.inbox.wake();
    }

    /// The credential store this origin's door reads, once it is prepared.
    pub fn store(&self) -> Option<&SharedStore<Trying<B>>> {
        self.store.as_deref()
    }
}

impl<B: LeasedBackend + 'static, D: StoreDirectory + 'static> Drop for AccountOrigin<B, D> {
    /// Every request in flight stops with the origin.
    fn drop(&mut self) {
        self.cancel(|_| true);
    }
}

/// How long the host waits before it pumps with no wake: until the door's deadline, or for a
/// wake when it has none. Whatever is in flight, a sheet, a request or a commit, wakes the
/// host when it answers, so nothing in flight asks for a pump of its own.
pub fn wait_ns(settled: bool, deadline: Option<Instant>, now: Instant) -> u64 {
    match (settled, deadline) {
        (false, Some(at)) => at.saturating_duration_since(now).as_nanos() as u64,
        (false, None) | (true, _) => u64::MAX,
    }
}

/// Run `work` on a thread of its own: a token request may wait for its answer.
fn off_main(work: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .name("exact-account-token".into())
        .spawn(work)
        .expect("a token thread starts");
}
