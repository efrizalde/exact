//! A hostless host for the account link: the signed-in Notebook compiled against a loopback
//! identity provider and launched through the account product's entry, a credential store in
//! a directory that can be locked, opened by this session and, independently, by another, a
//! real native store directory, a browser that picks a fixture account, and an HTTP carrier
//! that counts what it sends.
#![allow(dead_code)]

mod file;

pub use file::FileStore;

use exact_auth_door::{AccountDoor, AccountEngine, DoorConfig, DoorWork, SharedStore};
use exact_auth_door::{Outgoing, Phase, Product, RefreshWork, SignInStep};
use exact_auth_oauth::{AuthConfig, AuthError, LoopbackHttpTransport, TokenResponse};
use exact_auth_oauth::{AuthSessionController, Refreshed, TokenTransport};
use exact_auth_test_idp::{IdpConfig, TestIdp};
use exact_engine_api::{Acknowledgement, Answered, Call, Calls as _, Engine as _, Event};
use exact_engine_api::{CallFailure, CallFailureKind, FailureKind, Metrics, Platform, Question};
use exact_engine_api::{Reply, Verdict, Work, DEFAULT_VIEWPORT};
use exact_engine_origin::{Capability, CollectionLinks};
use exact_origin_start::{Launched, Why};
use exact_partition_writer::Refused;
use exact_plan::collection::{Admission, CollectionPlan};
use exact_plan::{Plan, TypesId, Value};
use exact_secrets::{CredentialLease, LeasedBackend};
use exact_secrets::{SecretError, TypedBackend};
use exact_store_api::{Admission as Admit, Batch, Durability, Epoch, Range, Refusal, Space};
use exact_store_api::{Store, StoreDirectory};
use exact_store_file_host::NativeDirectory;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const SECRET: &str = "auth.access_token";
const SESSION: u64 = 7;
const BOUND: Duration = Duration::from_secs(60);

/// The Notebook account fixture with an editor, its provider at `port`.
pub fn source(port: u16) -> String {
    notebook(port, &|source| source)
}

/// [`source`], then changed by `edit`.
fn notebook(port: u16, edit: &dyn Fn(String) -> String) -> String {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contract/tests/fixtures/account/app.contract");
    let source = std::fs::read_to_string(fixture).unwrap();
    let editor = "  mutation signInAttempt";
    let source = source
        .replace("127.0.0.1:8787", &format!("127.0.0.1:{port}"))
        // Notebook's own order: the latest note first.
        .replace("  title: string,\n", "  title: string,\n  updatedAt: number,\n")
        .replace("  order (id)\n", "  order (updatedAt desc)\n")
        .replace(
            "component Notebook:\n",
            "component Notebook:\n  state draft = \"\"\n  state stamp = 1\n",
        )
        .replace(
            editor,
            "  action typeTitle(v: string)\n    draft = v\n  action add\n    write notes.add(Note(title=draft, updatedAt=stamp))\n    stamp = stamp + 1\n  mutation signInAttempt",
        )
        .replace(
            "button \"Sign in\" press=signIn",
            "text account.state testId=\"state\"\n      input value=draft input=typeTitle aria-label=\"Title\" testId=\"draft\"\n      button \"Add\" press=add testId=\"add\"\n      button \"Sign in\" press=signIn testId=\"sign-in\"",
        )
        .replace(
            "button \"Sign out\" press=signOut",
            "button \"Sign out\" press=signOut testId=\"sign-out\"",
        );
    assert!(source.contains("testId=\"add\"") && source.contains("order (updatedAt desc)"));
    edit(source)
}

/// The fixture compiled as a device build bakes it, with its provider at `port`, its source
/// changed by `edit` and its app's data grants `grants`.
pub fn envelope(port: u16, edit: &dyn Fn(String) -> String, grants: Option<&str>) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contract/tests/fixtures/account/app.json");
    let manifest = std::fs::read_to_string(manifest).unwrap();
    let manifest = manifest.replace("127.0.0.1:8787", &format!("127.0.0.1:{port}"));
    std::fs::write(dir.path().join("app.json"), manifest).unwrap();
    std::fs::write(dir.path().join("app.contract"), notebook(port, edit)).unwrap();
    if let Some(grants) = grants {
        let grants = format!("export const grants: string = '{grants}';\n");
        std::fs::write(dir.path().join("app.ts"), grants).unwrap();
    }
    contract::compile_path_collection_mapped(&dir.path().join("app.contract"))
        .unwrap()
        .envelope
}

pub fn idp(port: u16) -> TestIdp {
    TestIdp::listen(
        port,
        IdpConfig {
            allowed_callback_schemes: vec!["com.exact.notebook".into()],
            ..IdpConfig::default()
        },
    )
    .unwrap()
}

/// The credential store as a test drives it: a handle over a credential directory, a hook
/// run inside one typed read, a hook run before one lease is asked for, blocking leases
/// refused as busy, and a credential write that fails. A hook may fail the read or the lease
/// it runs in.
pub struct Hooked {
    pub inner: FileStore,
    hook: Mutex<Option<(String, Hook)>>,
    leasing: Mutex<Option<(usize, Hook)>>,
    pub leases: AtomicUsize,
    busy: AtomicUsize,
    fail: Mutex<Option<(&'static str, Fail)>>,
    unconfirmed: AtomicBool,
    /// Every flight is granted, as a store that keeps none would.
    pub flightless: AtomicBool,
}

/// A test's hook into the store, run once: an error fails the read or lease it runs in.
type Hook = Box<dyn FnOnce() -> Result<(), SecretError> + Send>;

/// How a credential write fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// Refused before anything is written.
    Refused,
    /// Written, but its durability cannot be confirmed.
    Unconfirmed,
}

impl Hooked {
    /// A handle over the credential directory `dir`.
    pub fn over(dir: &Path) -> Self {
        Self {
            inner: FileStore::open(dir),
            hook: Mutex::default(),
            leasing: Mutex::default(),
            leases: AtomicUsize::new(0),
            busy: AtomicUsize::new(0),
            fail: Mutex::default(),
            unconfirmed: AtomicBool::new(false),
            flightless: AtomicBool::new(false),
        }
    }

    /// Fail the next write of a credential whose name starts with `prefix` as `fail` says.
    pub fn fail_write(&self, prefix: &'static str, fail: Fail) {
        *self.fail.lock().unwrap() = Some((prefix, fail));
    }

    /// Run `hook` inside the next typed read of `name`, before it reads.
    pub fn on_read(&self, name: &str, hook: impl FnOnce() + Send + 'static) {
        let hook = move || {
            hook();
            Ok(())
        };
        *self.hook.lock().unwrap() = Some((name.into(), Box::new(hook)));
    }

    /// Refuse the next typed read of `name` as busy, as a store another holder has does.
    pub fn refuse_read(&self, name: &str) {
        *self.hook.lock().unwrap() = Some((name.into(), Box::new(|| Err(SecretError::Busy))));
    }

    /// Refuse the next `count` waiting leases as busy, as a store whose lease another holder
    /// kept past the wait does.
    pub fn refuse_leases(&self, count: usize) {
        self.busy.store(count, Ordering::SeqCst);
    }

    /// Run `hook` before the lease asked for after the next `skip`, waiting or not.
    pub fn before_lease(&self, skip: usize, hook: impl FnOnce() + Send + 'static) {
        let hook = move || {
            hook();
            Ok(())
        };
        *self.leasing.lock().unwrap() = Some((skip, Box::new(hook)));
    }

    /// Fail the lease asked for after the next `skip`, waiting or not, as a store that cannot
    /// be read for a moment; the lease after it is granted as before.
    pub fn fail_lease(&self, skip: usize) {
        let fail = || Err(SecretError::Io("the store could not be read".into()));
        *self.leasing.lock().unwrap() = Some((skip, Box::new(fail)));
    }

    fn leasing(&self) -> Result<(), SecretError> {
        self.leases.fetch_add(1, Ordering::Relaxed);
        let mut held = self.leasing.lock().unwrap();
        let hook = match held.take() {
            Some((0, hook)) => Some(hook),
            Some((skip, hook)) => {
                *held = Some((skip - 1, hook));
                None
            }
            None => None,
        };
        drop(held);
        hook.map_or(Ok(()), |hook| hook())
    }
}

impl TypedBackend for Hooked {
    fn read_typed(&self, name: &str) -> Result<Option<String>, SecretError> {
        let mut held = self.hook.lock().unwrap();
        let hook = match held.take() {
            Some((named, hook)) if named == name => Some(hook),
            other => {
                *held = other;
                None
            }
        };
        drop(held);
        hook.map_or(Ok(()), |hook| hook())?;
        self.inner.read_typed(name)
    }

    fn write_typed(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        self.inner.write_typed(name, value)
    }
}

impl LeasedBackend for Hooked {
    fn lease(&self) -> Result<impl CredentialLease + '_, SecretError> {
        self.leasing()?;
        let busy = self
            .busy
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
        if busy.is_ok() {
            return Err(SecretError::Busy);
        }
        let inner = self.inner.lease()?;
        Ok(HookedLease { inner, store: self })
    }

    fn try_lease(&self) -> Result<impl CredentialLease + '_, SecretError> {
        self.leasing()?;
        let inner = self.inner.try_lease()?;
        Ok(HookedLease { inner, store: self })
    }

    fn try_flight(&self, name: &str) -> Result<exact_secrets::Flight, SecretError> {
        match self.flightless.load(Ordering::SeqCst) {
            true => Ok(exact_secrets::Flight::new(())),
            false => self.inner.try_flight(name),
        }
    }
}

/// A lease of a [`Hooked`] store, which fails a credential write when asked to.
struct HookedLease<'a, L> {
    inner: L,
    store: &'a Hooked,
}

impl<L: CredentialLease> CredentialLease for HookedLease<'_, L> {
    fn read_credential(&self, name: &str) -> Result<Option<String>, SecretError> {
        self.inner.read_credential(name)
    }

    fn write_credential(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        let mut fail = self.store.fail.lock().unwrap();
        let fail = fail.take_if(|(prefix, _)| name.starts_with(*prefix));
        match fail.map(|(_, fail)| fail) {
            Some(Fail::Refused) => Err(SecretError::Io("the write was refused".into())),
            Some(Fail::Unconfirmed) => {
                self.inner.write_credential(name, value)?;
                self.store.unconfirmed.store(true, Ordering::SeqCst);
                Err(SecretError::DurabilityUnknown("unconfirmed".into()))
            }
            None => self.inner.write_credential(name, value),
        }
    }

    fn write_credential_if(
        &self,
        name: &str,
        value: Option<&str>,
        permit: &mut dyn FnMut() -> bool,
    ) -> Result<bool, SecretError> {
        self.inner.write_credential_if(name, value, permit)
    }

    /// An unconfirmed write stays unconfirmed for the write's own check, once.
    fn confirm_durability(&self) -> Result<(), SecretError> {
        match self.store.unconfirmed.swap(false, Ordering::SeqCst) {
            true => Err(SecretError::Io("unconfirmed".into())),
            false => self.inner.confirm_durability(),
        }
    }
}

pub type Credentials = SharedStore<Hooked>;

/// What a test's world keeps across launches: the provider's port, the credential store as
/// this session opens it and as another session opens it independently, the app's data
/// directory and the gate every partition's store passes through.
pub struct World {
    pub port: u16,
    pub idp: RefCell<Option<TestIdp>>,
    pub store: Credentials,
    /// A second handle over the same credential directory, opened on its own: another
    /// session's, as another process would open it.
    pub beside: Credentials,
    pub credentials: tempfile::TempDir,
    pub base: tempfile::TempDir,
    pub envelope: Vec<u8>,
    pub exchanges: Arc<AtomicUsize>,
    /// Shared by every engine, so no two notes draw one key.
    pub draws: Rc<Cell<u128>>,
    pub gate: Arc<Gate>,
}

impl World {
    pub fn new() -> Self {
        Self::with(|source| source)
    }

    /// A world whose Notebook source `edit` changes.
    pub fn with(edit: impl Fn(String) -> String) -> Self {
        Self::granting(edit, None)
    }

    /// [`World::with`], its app's data grants `grants`.
    pub fn granting(edit: impl Fn(String) -> String, grants: Option<&str>) -> Self {
        let first = idp(0);
        let port = port_of(first.issuer());
        let envelope = envelope(port, &edit, grants);
        Self::at(port, Some(first), envelope)
    }

    /// A world whose provider's access tokens last `access_ttl`.
    pub fn lasting(access_ttl: Duration) -> Self {
        let first = TestIdp::listen(
            0,
            IdpConfig {
                allowed_callback_schemes: vec!["com.exact.notebook".into()],
                access_ttl: Some(access_ttl),
                ..IdpConfig::default()
            },
        )
        .unwrap();
        let port = port_of(first.issuer());
        let envelope = envelope(port, &|source| source, None);
        Self::at(port, Some(first), envelope)
    }

    /// A world with `first`'s provider, issuer, client and app, and its own credential store
    /// and data directory: another person's device.
    pub fn sharing(first: &World) -> Self {
        Self::at(first.port, None, first.envelope.clone())
    }

    fn at(port: u16, idp: Option<TestIdp>, envelope: Vec<u8>) -> Self {
        let credentials = tempfile::tempdir().unwrap();
        let open = || SharedStore::new(Hooked::over(credentials.path()));
        Self {
            port,
            idp: RefCell::new(idp),
            store: open(),
            beside: open(),
            credentials,
            base: tempfile::tempdir().unwrap(),
            envelope,
            exchanges: Arc::new(AtomicUsize::new(0)),
            draws: Rc::new(Cell::new(u128::from_be_bytes([7; 16]))),
            gate: Arc::new(Gate::default()),
        }
    }

    pub fn issuer(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn base(&self) -> PathBuf {
        self.base.path().canonicalize().unwrap()
    }

    pub fn auth(&self) -> AuthConfig {
        let issuer = self.issuer();
        AuthConfig {
            authorization_endpoint: format!("{issuer}/oauth/authorize"),
            token_endpoint: format!("{issuer}/oauth/token"),
            issuer,
            client_id: "notebook-ios".into(),
            scopes: vec!["openid".into(), "profile".into()],
            callback_uri: "com.exact.notebook:/oauth".into(),
            access_secret: SECRET.into(),
        }
    }

    /// A launch, retried while the last launch's writer still holds the partition's lease.
    pub fn launch(&self) -> Host<'_> {
        self.launch_granting(vec![SECRET.into()])
    }

    pub fn launch_granting(&self, grants: Vec<String>) -> Host<'_> {
        let mut host = self.launch_with(grants, BOUND);
        host.wait_for_lease();
        host
    }

    /// A launch granting `grants`, whose partition's writer may stay silent for `silent`.
    pub fn launch_with(&self, grants: Vec<String>, silent: Duration) -> Host<'_> {
        let signal = Arc::new(Signal::default());
        let wake = signal.clone();
        let config = DoorConfig {
            auth: self.auth(),
            envelope: self.envelope.clone(),
            read: CollectionPlan::decode_extended,
            base: self.base(),
            grants,
            url: "/".into(),
            silent,
        };
        let gate = self.gate.clone();
        let directories = Arc::new(move |partition| Gated {
            inner: NativeDirectory::new(partition, Default::default()),
            gate: gate.clone(),
        });
        let wake = Arc::new(move || wake.ring());
        let product = product(self.draws.clone());
        let door = AccountDoor::launch_in(config, product, &self.store, directories, wake).unwrap();
        Host {
            door,
            signal,
            pick: String::from("alice"),
            transport: Counted(self.exchanges.clone()),
            failing: 0,
            steps: 0,
            sent: Vec::new(),
            held: Vec::new(),
            hold: false,
            refresh_held: Vec::new(),
            hold_refresh: false,
            refreshed: 0,
            results: Vec::new(),
        }
    }

    /// Stop the provider: nothing answers on its port.
    pub fn stop_idp(&self) {
        drop(self.idp.borrow_mut().take());
    }

    /// Start the provider again on its port: its grants are new.
    pub fn restart_idp(&self) {
        *self.idp.borrow_mut() = Some(idp(self.port));
    }

    /// Lock the credential store, or unlock it, for every handle over it.
    pub fn lock(&self, locked: bool) {
        self.store.backend().inner.set_locked(locked);
    }

    /// The committed session record, read under the credential lease.
    pub fn session_record(&self) -> Option<String> {
        self.store
            .lease()
            .unwrap()
            .read_credential("auth.session")
            .unwrap()
    }
}

fn port_of(issuer: &str) -> u16 {
    issuer.rsplit(':').next().unwrap().parse().unwrap()
}

/// The product as a device build selects it, on one session number for every login.
pub fn product(draws: Rc<Cell<u128>>) -> Product {
    Product {
        session: SESSION,
        viewport: DEFAULT_VIEWPORT,
        platform: Rc::new(|| Box::new(Fixed)),
        draw: Rc::new(move || {
            let next = draws.get();
            draws.set(next + 1);
            next.to_be_bytes()
        }),
        #[cfg(not(target_os = "android"))]
        row_pairs: None,
    }
}

struct Fixed;

impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}

/// The token endpoint over loopback HTTP, counted.
pub struct Counted(Arc<AtomicUsize>);

impl Counted {
    /// A carrier whose exchanges only it counts.
    pub fn new() -> Self {
        Self(Arc::new(AtomicUsize::new(0)))
    }

    /// How many exchanges it sent.
    pub fn count(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

/// Another session's controller over the world's store, through its own handle, its
/// committed login loaded.
pub fn other(world: &World) -> AuthSessionController<'_, Credentials, Counted> {
    other_over(&world.beside, world.auth())
}

/// [`other`], over `store` with `auth`, for another thread.
pub fn other_over(
    store: &Credentials,
    auth: AuthConfig,
) -> AuthSessionController<'_, Credentials, Counted> {
    let mut controller = AuthSessionController::new(auth, store, Counted::new()).unwrap();
    controller.load_initial().unwrap();
    controller
}

impl TokenTransport for Counted {
    fn exchange(&self, endpoint: &url::Url, form: &str) -> Result<TokenResponse, AuthError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        LoopbackHttpTransport.exchange(endpoint, form)
    }
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .build()
        .new_agent()
}

/// The system's sign-in sheet: the person picks the fixture account `account`.
pub fn authorize(authorize_url: &str, account: &str) -> Result<String, AuthError> {
    let url = format!("{authorize_url}&account={account}");
    let response = agent()
        .get(&url)
        .call()
        .map_err(|_| AuthError::TokenTransport)?;
    let location = response
        .headers()
        .get("Location")
        .ok_or(AuthError::AccessDenied)?;
    Ok(location.to_str().unwrap().to_owned())
}

/// Wakes, counted.
#[derive(Default)]
pub struct Signal {
    rung: Mutex<u64>,
    changed: Condvar,
}

impl Signal {
    fn ring(&self) {
        *self.rung.lock().unwrap() += 1;
        self.changed.notify_all();
    }
    fn count(&self) -> u64 {
        *self.rung.lock().unwrap()
    }
    /// Wait for a wake after `seen`, or until `until`; a check that hangs ends at `bound`.
    fn after(&self, seen: u64, until: Instant, bound: Instant) {
        let rung = self.rung.lock().unwrap();
        let left = until.saturating_duration_since(Instant::now());
        let (rung, _) = self
            .changed
            .wait_timeout_while(rung, left, |n| *n <= seen)
            .unwrap();
        assert!(
            *rung > seen || Instant::now() < bound,
            "no wake within {BOUND:?}"
        );
    }
}

/// Which store call a [`Gate`] holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// The next open of a partition's directory.
    Open,
    /// The next read through a partition's handle.
    Read,
}

/// Holds one store call of a partition's writer until the test lets it go: a writer that is
/// slow, or silent.
#[derive(Default)]
pub struct Gate {
    state: Mutex<(Option<Hold>, bool, bool)>,
    changed: Condvar,
}

impl Gate {
    /// Hold the next call of kind `hold`.
    pub fn arm(&self, hold: Hold) {
        *self.state.lock().unwrap() = (Some(hold), false, false);
    }

    /// Wait until the writer is held.
    pub fn wait_held(&self) {
        let state = self.state.lock().unwrap();
        let (state, timeout) = self
            .changed
            .wait_timeout_while(state, BOUND, |(_, held, _)| !*held)
            .unwrap();
        assert!(!timeout.timed_out() && state.1, "the writer was never held");
    }

    /// Let the held call go on.
    pub fn release(&self) {
        let mut state = self.state.lock().unwrap();
        state.0 = None;
        state.2 = true;
        self.changed.notify_all();
    }

    fn pass(&self, kind: Hold) {
        let mut state = self.state.lock().unwrap();
        if state.0 != Some(kind) || state.1 {
            return;
        }
        state.1 = true;
        self.changed.notify_all();
        let _released = self
            .changed
            .wait_timeout_while(state, BOUND, |(_, _, released)| !*released)
            .unwrap();
    }
}

/// The native directory, through a [`Gate`].
pub struct Gated {
    pub inner: NativeDirectory,
    pub gate: Arc<Gate>,
}

pub struct GatedStore<H> {
    inner: H,
    gate: Arc<Gate>,
}

impl Gated {
    fn wrap<H>(&self, inner: H) -> GatedStore<H> {
        let gate = self.gate.clone();
        GatedStore { inner, gate }
    }
}

impl StoreDirectory for Gated {
    type Handle = GatedStore<<NativeDirectory as StoreDirectory>::Handle>;
    fn open(&self, dir: &Path, epoch: Epoch) -> Result<Self::Handle, Refusal> {
        self.gate.pass(Hold::Open);
        Ok(self.wrap(self.inner.open(dir, epoch)?))
    }
    fn open_next(&self, dir: &Path) -> Result<(Self::Handle, Epoch), Refusal> {
        self.gate.pass(Hold::Open);
        let (handle, epoch) = self.inner.open_next(dir)?;
        Ok((self.wrap(handle), epoch))
    }
    fn open_next_when(
        &self,
        dir: &Path,
        admit: &mut Admit<'_>,
    ) -> Result<Option<(Self::Handle, Epoch)>, Refusal> {
        self.gate.pass(Hold::Open);
        let opened = self.inner.open_next_when(dir, admit)?;
        Ok(opened.map(|(handle, epoch)| (self.wrap(handle), epoch)))
    }
    fn close(&self, store: Self::Handle) -> Result<(), Refusal> {
        self.inner.close(store.inner)
    }
    fn destroy(&self, dir: &Path) -> Result<(), Refusal> {
        self.inner.destroy(dir)
    }
}

impl<H: Store> Store for GatedStore<H> {
    fn opened_durable(&self) -> bool {
        self.inner.opened_durable()
    }
    fn get(&self, key: &[u8]) -> Result<Option<exact_store_api::Value>, Refusal> {
        self.gate.pass(Hold::Read);
        self.inner.get(key)
    }
    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<exact_store_api::Value>>, Refusal> {
        self.gate.pass(Hold::Read);
        self.inner.get_many(keys)
    }
    fn range(
        &self,
        range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), Refusal> {
        self.gate.pass(Hold::Read);
        self.inner.range(range, visit)
    }
    fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        self.inner.commit(batch, durability)
    }
    fn maintain(&mut self) -> Result<bool, Refusal> {
        self.inner.maintain()
    }
    fn space(&self) -> Result<Space, Refusal> {
        self.inner.space()
    }
}

/// One request the carrier sent: its URL and headers.
pub struct Sent {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

pub type Door<'a> = AccountDoor<'a, Hooked, Gated>;

pub struct Host<'a> {
    pub door: Door<'a>,
    signal: Arc<Signal>,
    /// The fixture account the person picks in the sign-in sheet.
    pick: String,
    transport: Counted,
    /// How many token exchanges, from now, the carrier answers HTTP 503 without sending.
    pub failing: usize,
    /// How many sign-in steps the host ran.
    pub steps: usize,
    /// Every request the carrier sent.
    pub sent: Vec<Sent>,
    /// Work held instead of dispatched while `hold` is set.
    pub held: Vec<DoorWork>,
    pub hold: bool,
    /// Refresh steps held instead of run while `hold_refresh` is set.
    pub refresh_held: Vec<RefreshWork>,
    pub hold_refresh: bool,
    /// How many refresh steps the host ran, and what each did.
    pub refreshed: usize,
    pub results: Vec<Result<Refreshed, AuthError>>,
}

impl Host<'_> {
    pub fn pick(&mut self, account: &str) {
        self.pick = account.into();
    }

    pub fn engine(&mut self) -> &mut AccountEngine {
        self.door.engine().expect("an engine is shown")
    }

    /// Pump until nothing waits on a writer and no work, call or sign-in step is left.
    pub fn settle(&mut self) {
        let deadline = Instant::now() + BOUND;
        loop {
            let seen = self.signal.count();
            self.door.pump();
            self.present();
            let stepped = self.run_sign_in();
            let refreshing = self.run_refresh();
            let work = self.door.take_work();
            let calls = self.door.take_calls();
            assert!(calls.is_empty(), "the fixture has no app calls");
            let idle = work.is_empty() && !stepped && !refreshing;
            for work in work {
                if self.hold {
                    self.held.push(work);
                } else {
                    let _ = self.dispatch(&work);
                }
            }
            if idle && self.door.settled() {
                return;
            }
            if !self.door.settled() {
                let until = self.door.deadline().map_or(deadline, |at| at.min(deadline));
                self.signal.after(seen, until, deadline);
            }
        }
    }

    /// While the partition's start is refused for a lease another writer still holds (a
    /// dropped launch's, closing by itself), ask the door to start it again.
    pub fn wait_for_lease(&mut self) {
        let deadline = Instant::now() + BOUND;
        loop {
            self.settle_local();
            let held = matches!(
                self.door.refusal().map(|refused| &refused.why),
                Some(Why::Store(Refused::Store(Refusal::Busy)))
            );
            if !held || self.phase() != Phase::Outside {
                return;
            }
            assert!(Instant::now() < deadline, "the lease was never released");
            std::thread::sleep(Duration::from_millis(10));
            self.door.retry_unlock();
        }
    }

    /// Pump the door alone, dispatching nothing and running no sign-in step, until nothing
    /// waits on a writer.
    pub fn settle_local(&mut self) {
        let deadline = Instant::now() + BOUND;
        loop {
            let seen = self.signal.count();
            self.door.pump();
            self.present();
            if self.door.settled() {
                return;
            }
            let until = self.door.deadline().map_or(deadline, |at| at.min(deadline));
            self.signal.after(seen, until, deadline);
        }
    }

    /// Run the door's sign-in steps as a host does off its pumping thread: the sheet picks
    /// the fixture account, and the carrier sends the token request. Whether there were any.
    pub fn run_sign_in(&mut self) -> bool {
        let steps = self.door.take_sign_in();
        let any = !steps.is_empty();
        for work in steps {
            self.steps += 1;
            match work.step() {
                SignInStep::Authorize { url } => {
                    let callback = authorize(url, &self.pick);
                    self.door.authorized(work.ticket(), callback);
                }
                SignInStep::Exchange { .. } if self.failing > 0 => {
                    self.failing -= 1;
                    let reply = work.exchange_with(&Refusing(503)).unwrap();
                    self.door.exchanged(work.ticket(), reply);
                }
                SignInStep::Exchange { .. } => {
                    let reply = work.exchange_with(&self.transport).unwrap();
                    self.door.exchanged(work.ticket(), reply);
                }
            }
        }
        any
    }

    /// Run the door's refresh steps as a host does off its pumping thread, or hold them while
    /// `hold_refresh` is set. Whether there were any.
    pub fn run_refresh(&mut self) -> bool {
        let steps = self.door.take_refresh();
        let any = !steps.is_empty();
        for step in steps {
            if self.hold_refresh {
                self.refresh_held.push(step);
                continue;
            }
            self.refreshed += 1;
            let done = step.refresh_with(&LoopbackHttpTransport);
            self.results.push(done.result());
            self.door.refreshed(step.ticket(), done);
        }
        any
    }

    /// Dispatch every one of `works` before any answer is delivered, as concurrent requests
    /// leave, then deliver each answer: the verdicts, in order.
    pub fn dispatch_all(&mut self, works: &[DoorWork]) -> Vec<Result<Verdict, Verdict>> {
        let sent = &mut self.sent;
        let pending: Vec<_> = works
            .iter()
            .map(|work| self.door.dispatch(work, |out| send(sent, out)))
            .collect();
        let replies: Vec<_> = pending.into_iter().map(|p| p.map(Pending::reply)).collect();
        works
            .iter()
            .zip(replies)
            .map(|(work, reply)| reply.map(|reply| self.door.deliver(work.capability(), reply)))
            .collect()
    }

    fn present(&mut self) {
        if let Some(engine) = self.door.engine() {
            acknowledge(engine);
        }
    }

    /// Dispatch `work` through the door to the loopback carrier, wait for its answer and
    /// deliver it: the answer's verdict, or the refusal's when nothing was sent.
    pub fn dispatch(&mut self, work: &DoorWork) -> Result<Verdict, Verdict> {
        let sent = &mut self.sent;
        let pending = self.door.dispatch(work, |out| send(sent, out))?;
        Ok(self.door.deliver(work.capability(), pending.reply()))
    }

    /// Post an event to the shown engine without pumping the door.
    pub fn post(&mut self, id: &str, text: Option<&str>) {
        post(self.engine(), id, text);
    }

    pub fn press(&mut self, id: &str) {
        self.post(id, None);
        self.settle();
    }

    pub fn add(&mut self, title: &str) {
        self.post("draft", Some(title));
        self.press("add");
    }

    /// The `Account` record's fields: state, subject, error.
    pub fn account(&mut self) -> (String, String, String) {
        let Some(Value::Record(fields)) = self.engine().resource("account") else {
            panic!("the account is answered");
        };
        let text = |i: usize| fields[i].as_str().unwrap().to_owned();
        (text(0), text(1), text(2))
    }

    pub fn profile(&mut self) -> Option<String> {
        match self.engine().resource("profile") {
            Some(Value::Record(fields)) => fields[0].as_str().map(str::to_owned),
            _ => None,
        }
    }

    /// The titles the open window shows, in its order.
    pub fn listed(&mut self) -> Vec<String> {
        let Some(Value::List(rows)) = self.engine().slot("notes") else {
            return Vec::new();
        };
        rows.iter()
            .map(|row| {
                let Value::Record(fields) = row else {
                    panic!("a note is a record")
                };
                fields[1].as_str().unwrap().to_owned()
            })
            .collect()
    }

    /// The titles the open window shows, sorted.
    pub fn notes(&mut self) -> Vec<String> {
        let mut titles = self.listed();
        titles.sort();
        titles
    }

    /// The bearer the carrier last sent.
    pub fn last_bearer(&self) -> Option<String> {
        let sent = self.sent.last()?;
        let (_, value) = sent.headers.iter().find(|(n, _)| n == "Authorization")?;
        value.strip_prefix("Bearer ").map(str::to_owned)
    }

    pub fn phase(&self) -> Phase {
        self.door.phase()
    }

    /// Drain the writer through its real notifications, without presenting another frame.
    pub fn close(self) -> Option<exact_origin_start::Ended> {
        use exact_origin_start::CloseProgress;
        let mut closing = self.door.begin_close()?;
        let bound = Instant::now() + BOUND;
        loop {
            let seen = self.signal.count();
            match closing.pump() {
                CloseProgress::Closed(ended) => return Some(ended),
                CloseProgress::Closing(next) => closing = next,
            }
            self.signal.after(seen, bound, bound);
        }
    }

    /// How many wakes the door's writers rang.
    pub fn wakes(&self) -> u64 {
        self.signal.count()
    }

    /// Wait, without pumping the door, for a wake after `seen`.
    pub fn wait_wake(&self, seen: u64) {
        let bound = Instant::now() + BOUND;
        self.signal.after(seen, bound, bound);
    }
}

/// A request handed to the carrier's own thread: its answer, once it arrives.
pub struct Pending(std::thread::JoinHandle<Reply>);

impl Pending {
    /// Wait for the answer.
    pub fn reply(self) -> Reply {
        self.0.join().unwrap()
    }
}

/// Hand `out` to a thread that sends it over loopback HTTP, recorded in `sent`, and return at
/// once, as a carrier hands a request off.
pub fn send(sent: &mut Vec<Sent>, out: &Outgoing<'_>) -> Pending {
    assert!(out.headers.iter().all(|(_, v)| !v.contains('\u{1}')));
    sent.push(Sent {
        url: out.url.to_owned(),
        headers: out.headers.to_vec(),
    });
    let (url, headers) = (out.url.to_owned(), out.headers.to_vec());
    Pending(std::thread::spawn(move || {
        let mut request = agent().get(&url);
        for (name, value) in &headers {
            request = request.header(name, value);
        }
        match request.call() {
            Ok(mut response) => Reply::Response {
                status: response.status().as_u16(),
                headers: vec![],
                body: response.body_mut().read_to_vec().unwrap(),
            },
            Err(error) => Reply::Failed {
                kind: FailureKind::Network,
                message: error.to_string(),
            },
        }
    }))
}

/// A token endpoint that answers HTTP `0` without sending anything.
pub struct Refusing(pub u16);

impl TokenTransport for Refusing {
    fn exchange(&self, _: &url::Url, _: &str) -> Result<TokenResponse, AuthError> {
        Err(AuthError::TokenHttp(self.0))
    }
}

/// An HTTP endpoint that answers every request with `body`, except that once armed it sends
/// its next answer's status and headers, says it was asked, and withholds the body until it
/// is released or five seconds pass.
pub struct Withholding {
    pub url: String,
    armed: Arc<AtomicBool>,
    asked: Mutex<std::sync::mpsc::Receiver<()>>,
    release: std::sync::mpsc::Sender<()>,
}

impl Withholding {
    pub fn listen(path: &str, body: &'static str) -> Self {
        use std::io::{BufRead, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}{path}", listener.local_addr().unwrap());
        let armed = Arc::new(AtomicBool::new(false));
        let (asking, asked) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let arming = armed.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line != "\r\n" {
                    line.clear();
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream
                    .write_all(head.as_bytes())
                    .and_then(|()| stream.flush());
                if arming.swap(false, Ordering::SeqCst) {
                    let _ = asking.send(());
                    let _ = released.recv_timeout(Duration::from_secs(5));
                }
                let _ = stream.write_all(body.as_bytes());
            }
        });
        Self {
            url,
            armed,
            asked: Mutex::new(asked),
            release,
        }
    }

    /// Wait until the armed request has arrived and its body is withheld.
    pub fn wait_asked(&self) {
        self.asked.lock().unwrap().recv().unwrap();
    }

    /// Withhold the next answer's body.
    pub fn arm(&self) {
        self.armed.store(true, Ordering::SeqCst);
    }

    /// Send the withheld body.
    pub fn release(&self) {
        let _ = self.release.send(());
    }
}

/// Show every revision the engine has.
pub fn acknowledge(engine: &mut AccountEngine) {
    while let Some(revision) = engine.take_revision().unwrap() {
        let h = revision.header;
        let shown = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    }
}

/// Post a press, or a text when `text` is given, to the control with test id `id`, and run it.
pub fn post(engine: &mut AccountEngine, id: &str, text: Option<&str>) {
    let question = Question::Find { test_id: id.into() };
    let Ok(Answered::Node(Some(node))) = engine.sync(question) else {
        panic!("the control {id} is missing");
    };
    let event = match text {
        Some(text) => Event::Text {
            node,
            text: text.into(),
        },
        None => Event::Press { node },
    };
    assert_eq!(engine.post(event), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    acknowledge(engine);
}

/// The account engine as the door opens it outside any partition, with no door around it, and
/// its inner plan: a seed's carrier takes its work and answers its calls itself.
pub fn bare(world: &World) -> (AccountEngine, Plan) {
    let read = CollectionPlan::decode_extended;
    let plan = CollectionPlan::decode_with_account(&world.envelope, Admission::Open, read).unwrap();
    let inner = plan.plan().clone();
    let selection = CollectionLinks::for_admitted_plan(&plan)
        .select(plan)
        .unwrap();
    let app_id = selection.plan().plan().app_id.clone();
    let launched = Launched { app_id, epoch: 0 };
    let mut engine = product(world.draws.clone()).opener()(selection, launched).unwrap();
    engine.open("/").unwrap();
    (engine, inner)
}

/// What the bare engine hands out now: its HTTP work and its calls.
pub fn turn(engine: &mut AccountEngine) -> (Vec<Work<Capability>>, Vec<Call<Capability>>) {
    acknowledge(engine);
    let work = engine.take_work();
    (work, engine.take_calls())
}

/// The call answer the plan's row for `source` declares.
pub fn called(
    plan: &Plan,
    source: &str,
    value: impl FnOnce(&Plan, TypesId) -> Result<Value, String>,
) -> Reply {
    let row = plan
        .sources
        .iter()
        .find(|row| plan.str(row.name) == source)
        .unwrap();
    let failure = |message: String| CallFailure::new(CallFailureKind::Unavailable, message);
    Reply::Called(value(plan, row.ty).map(|v| v.to_bytes()).map_err(failure))
}

/// Every file under `dir`, with its length, sorted.
pub fn files(dir: &Path) -> Vec<(PathBuf, u64)> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(files(&path));
        } else {
            let len = std::fs::metadata(&path).unwrap().len();
            out.push((path, len));
        }
    }
    out.sort();
    out
}

/// Where `token` shows outside the request that carried it: the account record and every
/// resource answer, the turn records (which hold each mutation's outcome), the journal, the
/// failures and the door's refusals.
pub fn exposures(host: &mut Host<'_>, token: &str) -> Vec<String> {
    let refusal = host.door.refusal().map(|r| format!("{r:?}"));
    let failure = host.door.failure().map(str::to_owned);
    let mut seen = exposures_in(host.engine(), token);
    for (place, text) in [("door refusal", refusal), ("door failure", failure)] {
        if text.is_some_and(|text| text.contains(token)) {
            seen.push(place.to_owned());
        }
    }
    seen
}

/// Where `token` shows in `engine`.
pub fn exposures_in(engine: &mut AccountEngine, token: &str) -> Vec<String> {
    assert!(token.len() >= 16, "a bearer to look for");
    let mut seen = Vec::new();
    let mut look = |place: &str, text: String| {
        if text.contains(token) {
            seen.push(place.to_owned());
        }
    };
    look("turns", format!("{:?}", engine.turns(0)));
    for name in ["account", "profile"] {
        look(name, format!("{:?}", engine.resource(name)));
    }
    for slot in ["signInAttempt", "signOutAttempt", "draft"] {
        look(slot, format!("{:?}", engine.slot(slot)));
    }
    look("failures", format!("{:?}", engine.failed_resources()));
    look("journal", engine.engine().journal_lines().join("\n"));
    seen
}
