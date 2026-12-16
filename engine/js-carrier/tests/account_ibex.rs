//! An app with both `app.ts` on ibex3 and an account-partitioned origin collection (LLP
//! 1172.009 E5, E15; LLP 1172.026.006 §8): the signed-in Notebook host of the account link,
//! a loopback identity provider, a native store directory, and the account carrier answering
//! the app's own sources. Every runtime serves one login: Alice's module state, answers and
//! notes never reach Bob, and no credential reaches `app.ts`.
#[path = "../../../auth/door/tests/support/mod.rs"]
mod support;

use exact_auth_door::{DoorCapability, Phase, SharedStore};
use exact_engine_api::{Call, Reply, Verdict};
use exact_engine_carrier::{Asked, Heard};
use exact_engine_js_carrier::{AccountJsCarrier, Carrier, Counts, Options, Scope};
use exact_js_api::EngineConfig;
use exact_js_ts_build::BuildMode;
use exact_plan::collection::{Admission, CollectionPlan};
use exact_plan::{Plan, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicUsize;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use support::*;

const BOUND: Duration = Duration::from_secs(120);

/// The spins of a call that runs for some seconds, within the runaway backstop.
const CRAWL: u64 = 20_000_000;

const CONTRACT: &str = r#"type Note = {
  id: string,
  title: string,
}

type Account = {
  state: string,
  subject: string,
  error: string,
}

type AuthOutcome = {
  ok: bool,
  code: string,
  message: string,
  retryable: bool,
}

type Profile = {
  subject: string,
}

type Prepared = {
  title: string,
  seen: string,
}

source whoAmI() -> Profile:
  url "http://127.0.0.1:PORT/api/me"
  header "Authorization" "Bearer {secret:auth.access_token}"

collection notes: Note key id origin:
  order (id)
  partition account keep-sealed

component Notebook:
  state draft = ""
  resource account = exactAccount() as shape Account
  resource profile = whoAmI() when account.state == "signed-in" as shape Profile else empty(subject="")
  mutation signInAttempt as shape AuthOutcome
  mutation signOutAttempt as shape AuthOutcome
  mutation prepared as shape Prepared then save
  mutation slowed as shape Prepared then saveSlow
  mutation peeked as shape Prepared
  derive title = match prepared { case some(p) => p.title, case none => "" }
  derive slowTitle = match slowed { case some(p) => p.title, case none => "" }
  derive waiting = pending(prepared) || pending(slowed) || pending(peeked)
  derive lost = failed(prepared) && failed(slowed) && failed(peeked)
  derive peekFailed = failed(peeked)
  action typeTitle(v: string):
    draft = v
  action add:
    send prepared = prepareNote(draft)
  action save:
    write notes.add(Note(title=title))
  action addSlow:
    send slowed = slowNote(draft, 400000)
  action crawl:
    send slowed = slowNote(draft, CRAWL)
  action saveSlow:
    write notes.add(Note(title=slowTitle))
  action peek:
    send peeked = peekLastSeen()
  action signIn:
    send signInAttempt = exactSignIn()
  action signOut:
    send signOutAttempt = exactSignOut()
  view:
    column:
      text account.state testId="state"
      input value=draft input=typeTitle aria-label="Title" testId="draft"
      button "Add" press=add testId="add"
      button "Add slowly" press=addSlow testId="add-slow"
      button "Crawl" press=crawl testId="crawl"
      button "Peek" press=peek testId="peek"
      button "Sign in" press=signIn testId="sign-in"
      button "Sign out" press=signOut testId="sign-out"
      list virtualized=true height=384 estimated-item-height=48:
        for note in notes:
          row height=48:
            text note.title
"#;

/// Module-level state, which ibex3 resets before every call (LLP 1208 D3), and the runtime's
/// session entropy, which it keeps from call to call: a call's draw shows where the stream
/// stood.
const MODULE: &str = r#"export const grants = "crypto.random";
let lastSeen = "";
const heard: string[] = [];

export function prepareNote(title: string): { title: string; seen: string } {
  heard.push(title);
  lastSeen = title;
  return { title: title.trim().toUpperCase(), seen: crypto.randomUUID() };
}

export function slowNote(title: string, spins: number): { title: string; seen: string } {
  heard.push(title, String(spins));
  let turns = 0;
  for (let i = 0; i < spins; i++) turns += i % 7;
  lastSeen = title;
  return { title: title.toUpperCase(), seen: String(turns) };
}

export function peekLastSeen(): { title: string; seen: string } {
  return { title: heard.join("|") + lastSeen, seen: crypto.randomUUID() };
}
"#;

/// The app on disk, its account envelope and inner plan, and the world it runs in.
struct App {
    _dir: tempfile::TempDir,
    path: PathBuf,
    plan: Plan,
}

/// A world whose app is [`CONTRACT`] with [`MODULE`], built as a device build bakes it.
fn world() -> (World, App) {
    let first = idp(0);
    let port: u16 = first.issuer().rsplit(':').next().unwrap().parse().unwrap();
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let path = dir.path().join("app");
    std::fs::create_dir(&path).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contract/tests/fixtures/account/app.json");
    let manifest = std::fs::read_to_string(fixture).unwrap();
    let manifest = manifest.replace("127.0.0.1:8787", &format!("127.0.0.1:{port}"));
    std::fs::write(path.join("app.json"), manifest).unwrap();
    let contract = CONTRACT
        .replace("PORT", &port.to_string())
        .replace("CRAWL", &CRAWL.to_string());
    std::fs::write(path.join("app.contract"), contract).unwrap();
    std::fs::write(path.join("app.ts"), MODULE).unwrap();
    let envelope = contract::compile_path_collection_mapped(&path.join("app.contract"))
        .unwrap()
        .envelope;
    let read = CollectionPlan::decode_extended;
    let plan = CollectionPlan::decode_with_account(&envelope, Admission::Open, read)
        .unwrap()
        .plan()
        .clone();
    let credentials = tempfile::tempdir().unwrap();
    let open = || SharedStore::new(Hooked::over(credentials.path()));
    let world = World {
        port,
        idp: RefCell::new(Some(first)),
        store: open(),
        beside: open(),
        credentials,
        base: tempfile::tempdir().unwrap(),
        envelope,
        exchanges: Arc::new(AtomicUsize::new(0)),
        draws: Rc::new(Cell::new(u128::from_be_bytes([7; 16]))),
        gate: Arc::new(Gate::default()),
    };
    let app = App {
        _dir: dir,
        path,
        plan,
    };
    (world, app)
}

const DEVELOPMENT: BuildMode = BuildMode::Development {
    skip_typecheck: false,
};

fn options(counts: &Counts) -> Options {
    options_in(DEVELOPMENT, counts)
}

fn options_in(mode: BuildMode, counts: &Counts) -> Options {
    let release = mode == BuildMode::Release;
    Options {
        mode,
        config: EngineConfig {
            memory_limit_bytes: 16 * 1024 * 1024,
            runaway_timeout_ms: 10_000,
            agent_seed: Some(0x5eed),
            freeze_intrinsics: release,
            disable_eval: release,
            ..EngineConfig::default()
        },
        bundle_timeout: Duration::from_secs(60),
        counts: counts.clone(),
    }
}

fn carrier(app: &App, counts: &Counts) -> AccountJsCarrier {
    carrier_in(DEVELOPMENT, app, counts)
}

fn carrier_in(mode: BuildMode, app: &App, counts: &Counts) -> AccountJsCarrier {
    let options = options_in(mode, counts);
    AccountJsCarrier::new(&app.path, &app.plan, options, Arc::new(|| {})).unwrap()
}

/// A carrier whose wakes `wakes` counts.
#[cfg(debug_assertions)]
fn counting(app: &App, counts: &Counts, wakes: &Arc<AtomicUsize>) -> AccountJsCarrier {
    let wakes = wakes.clone();
    let wake = Arc::new(move || {
        wakes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    AccountJsCarrier::new(&app.path, &app.plan, options(counts), wake).unwrap()
}

/// What answers the app's own calls beside the door.
trait Serve {
    /// Pump the door and exchange calls and answers: whether anything moved.
    fn serve(&mut self, door: &mut Door<'_>) -> bool;
    fn settled(&self) -> bool;
    /// Ask one call the door handed out.
    fn ask(&mut self, door: &mut Door<'_>, call: Call<DoorCapability>);
    /// Whether a runtime runs.
    fn live(&self) -> bool;
    /// Join the threads of retired runtimes.
    fn join(&mut self) {}
}

impl Serve for AccountJsCarrier {
    fn serve(&mut self, door: &mut Door<'_>) -> bool {
        self.pump(door)
    }
    fn settled(&self) -> bool {
        AccountJsCarrier::settled(self)
    }
    fn ask(&mut self, door: &mut Door<'_>, call: Call<DoorCapability>) {
        AccountJsCarrier::ask(self, door, call);
    }
    fn live(&self) -> bool {
        self.scope().is_some()
    }
    fn join(&mut self) {
        self.join_retired();
    }
}

/// Pump until nothing waits on a writer, a sign-in or refresh step, HTTP work or an app.ts
/// answer.
fn settle(host: &mut Host<'_>, js: &mut dyn Serve) {
    let deadline = Instant::now() + BOUND;
    loop {
        let stepped = host.run_sign_in();
        let refreshing = host.run_refresh();
        let work = host.door.take_work();
        let mut idle = work.is_empty() && !stepped && !refreshing;
        for work in work {
            if host.hold {
                host.held.push(work);
            } else {
                let _ = host.dispatch(&work);
            }
        }
        idle &= !js.serve(&mut host.door);
        if let Some(engine) = host.door.engine() {
            acknowledge(engine);
        }
        if idle && host.door.settled() && js.settled() {
            return;
        }
        assert!(Instant::now() < deadline, "the host never settled");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn press(host: &mut Host<'_>, js: &mut dyn Serve, id: &str) {
    host.post(id, None);
    settle(host, js);
}

/// Type `title` and add it through `app.ts`.
fn add(host: &mut Host<'_>, js: &mut dyn Serve, title: &str) {
    host.post("draft", Some(title));
    press(host, js, "add");
}

fn sign_in(host: &mut Host<'_>, js: &mut dyn Serve, account: &str) {
    host.pick(account);
    press(host, js, "sign-in");
    assert_eq!(host.phase(), Phase::Inside, "{:?}", host.door.refusal());
    assert_eq!(host.account().0, "signed-in");
    assert_eq!(host.account().1, account);
}

fn sign_out(host: &mut Host<'_>, js: &mut dyn Serve) {
    press(host, js, "sign-out");
    assert_eq!(host.phase(), Phase::Outside);
    assert_eq!(host.account().0, "signed-out");
}

/// `peekLastSeen()`'s answer, as the engine shows it: the module state a call finds, and the
/// runtime's next entropy draw.
fn peek(host: &mut Host<'_>, js: &mut dyn Serve) -> (String, String) {
    press(host, js, "peek");
    prepared(host, "peeked").expect("peekLastSeen answered")
}

/// The `Prepared` record a mutation slot holds.
fn prepared(host: &mut Host<'_>, slot: &str) -> Option<(String, String)> {
    let Some(Value::Option(Some(value))) = host.engine().slot(slot) else {
        return None;
    };
    let Value::Record(fields) = &**value else {
        panic!("{slot} is a record")
    };
    let text = |i: usize| fields[i].as_str().unwrap().to_owned();
    Some((text(0), text(1)))
}

fn provider(world: &World) -> std::cell::Ref<'_, exact_auth_test_idp::TestIdp> {
    std::cell::Ref::map(world.idp.borrow(), |idp| idp.as_ref().unwrap())
}

/// Every bearer the carrier sent.
fn bearers(host: &Host<'_>) -> Vec<String> {
    let headers = host.sent.iter().flat_map(|sent| &sent.headers);
    let values = headers.filter(|(name, _)| name == "Authorization");
    values
        .filter_map(|(_, value)| value.strip_prefix("Bearer ").map(str::to_owned))
        .collect()
}

#[cfg(debug_assertions)]
fn wait_answered(counts: &Counts, answered: usize) {
    let deadline = Instant::now() + BOUND;
    while counts.read().answered < answered {
        assert!(Instant::now() < deadline, "app.ts never answered");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The first draw of a fresh runtime of `app`, from a module carrier of its own.
fn fresh_draw(app: &App) -> String {
    let (send, answers) = mpsc::channel();
    let hear = Arc::new(move |heard| {
        let _ = send.send(heard);
    });
    let mut carrier = Carrier::start(
        &app.path,
        app.plan.encode(),
        options(&Counts::default()),
        hear,
        |_| {},
    )
    .unwrap();
    let args = Value::list(Vec::new()).to_bytes();
    let source = "peekLastSeen".into();
    carrier
        .ask(Asked {
            key: 1,
            source,
            args,
        })
        .unwrap();
    let Ok(Heard::Answered(answer)) = answers.recv_timeout(BOUND) else {
        panic!("the fresh runtime never answered");
    };
    let Reply::Called(Ok(bytes)) = answer.reply else {
        panic!("{:?}", answer.reply);
    };
    let Value::Record(fields) = Value::from_bytes(&bytes).unwrap() else {
        panic!("a Prepared record");
    };
    assert_eq!(fields[0].as_str(), Some(""));
    fields[1].as_str().unwrap().to_owned()
}

/// Post `id`'s press and take the one app call it releases, unasked. No bearer the host
/// sent is in its arguments.
fn released(host: &mut Host<'_>, id: &str) -> Call<DoorCapability> {
    host.post(id, None);
    let calls = host.door.take_calls();
    let [call]: [_; 1] = calls.try_into().expect("one app call");
    for bearer in bearers(host) {
        let found = call
            .args
            .windows(bearer.len())
            .any(|w| w == bearer.as_bytes());
        assert!(!found, "a bearer reached app.ts's arguments");
    }
    call
}

/// A `Prepared` answer, as `app.ts` sends it.
fn answer(title: &str, seen: &str) -> Reply {
    let value = Value::record(vec![Value::str(title), Value::str(seen)]);
    Reply::Called(Ok(value.to_bytes()))
}

#[test]
fn app_ts_runs_one_runtime_per_login_beside_the_account_partition() {
    for mode in [DEVELOPMENT, BuildMode::Release] {
        one_runtime_per_login(mode);
    }
}

fn one_runtime_per_login(mode: BuildMode) {
    let carrier = |app: &App, counts: &Counts| carrier_in(mode, app, counts);
    let (world, app) = world();
    let first = fresh_draw(&app);
    let fresh = (String::new(), first.clone());
    let counts = Counts::default();

    // 1. Cold and signed out: no partition, and app.ts has run nothing.
    let mut host = world.launch();
    let mut js = carrier(&app, &counts);
    settle(&mut host, &mut js);
    assert_eq!(host.phase(), Phase::Outside);
    assert_eq!(host.account().0, "signed-out");
    assert!(!world.base().join("Accounts").exists());
    assert_eq!(js.scope(), None);
    #[cfg(debug_assertions)]
    assert_eq!(counts.read(), exact_engine_js_carrier::Work::default());

    // 2. Alice signs in; her profile's bearer request is answered 401 once and sent again
    // after one refresh; app.ts writes her canary into module state and titles her note.
    host.hold = true;
    sign_in(&mut host, &mut js, "alice");
    provider(&world).expire_access();
    for work in std::mem::take(&mut host.held) {
        assert_eq!(
            host.dispatch(&work),
            Ok(Verdict::Queued),
            "a 401 waits on a refresh"
        );
    }
    host.hold = false;
    settle(&mut host, &mut js);
    assert_eq!(host.refreshed, 1);
    assert_eq!(host.profile().as_deref(), Some("alice"));
    assert_eq!(js.scope(), None, "no app call yet, so no runtime");
    add(&mut host, &mut js, " alice canary 7f3e ");
    assert_eq!(host.notes(), ["ALICE CANARY 7F3E"]);
    assert_eq!(prepared(&mut host, "prepared").unwrap().1, first);
    assert_eq!(js.scope(), Some(Scope::of(&host.door)));
    // ibex3 resets module state before each call; the runtime's entropy stream goes on.
    let (heard, draw) = peek(&mut host, &mut js);
    assert_eq!(heard, "");
    assert_ne!(draw, first);
    let sent = bearers(&host);
    assert_eq!(sent.len(), 2, "one first send and one after the refresh");
    for bearer in &sent {
        assert!(exposures(&mut host, bearer).is_empty());
    }
    let key = host.door.partition().unwrap().to_owned();
    let origin = world.base().join("Accounts").join(&key).join("Origin");
    assert!(origin.is_dir(), "{origin:?}");
    #[cfg(debug_assertions)]
    {
        let work = counts.read();
        assert_eq!((work.bundles, work.runtimes, work.threads), (1, 1, 1));
        assert_eq!((work.asked, work.invoked, work.answered), (2, 2, 2));
    }

    // 3. A cold relaunch with no network: the note app.ts titled reopens from Alice's
    // partition, and app.ts runs on a runtime of its own.
    drop(js);
    drop(host);
    world.stop_idp();
    let counts = Counts::default();
    let mut host = world.launch();
    let mut js = carrier(&app, &counts);
    host.hold = true;
    settle(&mut host, &mut js);
    assert_eq!(host.phase(), Phase::Inside);
    assert_eq!(host.account().1, "alice");
    assert_eq!(host.notes(), ["ALICE CANARY 7F3E"]);
    assert_eq!(host.door.partition(), Some(key.as_str()));
    assert_eq!(peek(&mut host, &mut js), fresh);
    add(&mut host, &mut js, "offline note");
    assert_eq!(host.notes(), ["ALICE CANARY 7F3E", "OFFLINE NOTE"]);
    assert!(host.sent.is_empty(), "the relaunch sent nothing");
    host.held.clear();
    host.hold = false;
    world.restart_idp();

    // 4a. An answer ready but not delivered when Alice signs out through the door: the
    // runtime is joined, its answer dropped, and the door refuses it too.
    #[cfg(debug_assertions)]
    let before = counts.read();
    host.post("draft", Some("late via door"));
    let call = released(&mut host, "add");
    let late = call.capability.clone();
    js.ask(&mut host.door, call);
    #[cfg(debug_assertions)]
    wait_answered(&counts, before.answered + 1);
    sign_out(&mut host, &mut js);
    assert_eq!(js.scope(), None);
    js.join_retired();
    let refused = host.door.deliver(&late, answer("LATE VIA DOOR", ""));
    assert_eq!(refused, Verdict::StaleGeneration);
    #[cfg(debug_assertions)]
    {
        let work = counts.read();
        assert_eq!(work.joined, before.joined + 1);
        assert_eq!(work.dropped, before.dropped + 1);
    }

    // 4b. A call still running when another session signs out over the same store.
    sign_in(&mut host, &mut js, "alice");
    #[cfg(debug_assertions)]
    let before = counts.read();
    host.post("draft", Some("late via another handle"));
    let call = released(&mut host, "add-slow");
    let late = call.capability.clone();
    js.ask(&mut host.door, call);
    assert!(other(&world).sign_out().unwrap().ok);
    settle(&mut host, &mut js);
    assert_eq!(host.phase(), Phase::Outside);
    assert_eq!(js.scope(), None);
    js.join_retired();
    let refused = host
        .door
        .deliver(&late, answer("LATE VIA ANOTHER HANDLE", "0"));
    assert_eq!(refused, Verdict::StaleGeneration);
    #[cfg(debug_assertions)]
    {
        let work = counts.read();
        assert_eq!(work.joined, before.joined + 1);
        assert_eq!(work.dropped, before.dropped + 1);
    }

    // 5. Bob: a fresh runtime, an empty partition, and nothing Alice's calls left in either.
    sign_in(&mut host, &mut js, "bob");
    #[cfg(debug_assertions)]
    let before = counts.read();
    assert!(host.notes().is_empty());
    assert_eq!(peek(&mut host, &mut js), fresh);
    #[cfg(debug_assertions)]
    assert_eq!(counts.read().runtimes, before.runtimes + 1);
    add(&mut host, &mut js, "bob note");
    assert_eq!(host.notes(), ["BOB NOTE"]);

    // 6. Back to Alice: her notes as she left them, none of Bob's or the late ones, and a
    // fresh runtime again.
    sign_out(&mut host, &mut js);
    sign_in(&mut host, &mut js, "alice");
    assert_eq!(host.notes(), ["ALICE CANARY 7F3E", "OFFLINE NOTE"]);
    assert_eq!(peek(&mut host, &mut js), fresh);

    // 7. A store locked while signed in retires the engine and the runtime; unlocking opens
    // a fresh runtime.
    add(&mut host, &mut js, "before the lock");
    #[cfg(debug_assertions)]
    let before = counts.read();
    world.lock(true);
    settle(&mut host, &mut js);
    assert_eq!(host.account().0, "locked");
    assert_eq!(host.phase(), Phase::Outside);
    assert_eq!(js.scope(), None);
    js.join_retired();
    #[cfg(debug_assertions)]
    assert_eq!(counts.read().joined, before.joined + 1);
    world.lock(false);
    host.door.retry_unlock();
    settle(&mut host, &mut js);
    assert_eq!(host.phase(), Phase::Inside);
    assert_eq!(host.account().1, "alice");
    assert_eq!(peek(&mut host, &mut js), fresh);
    let notes = ["ALICE CANARY 7F3E", "BEFORE THE LOCK", "OFFLINE NOTE"];
    assert_eq!(host.notes(), notes);
    js.join_retired();
    #[cfg(debug_assertions)]
    {
        let work = counts.read();
        assert_eq!(work.runtimes, before.runtimes + 1);
        // One build served every login since the relaunch.
        assert_eq!(work.bundles, 1);
        assert_eq!(work.threads, work.joined + 1);
        println!("{mode:?}: {work:?}");
    }
}

/// `logins` sign-ins, alternating Alice and Bob, each making `calls` app.ts calls, on one
/// carrier or, `rebuilt`, on a carrier made for each login: the carrier's work.
#[cfg(debug_assertions)]
fn work_per_login(logins: usize, calls: usize, rebuilt: bool) -> Result<(), String> {
    let (world, app) = world();
    let counts = Counts::default();
    let wakes = Arc::new(AtomicUsize::new(0));
    let mut host = world.launch();
    let mut js = counting(&app, &counts, &wakes);
    settle(&mut host, &mut js);
    let began = Instant::now();
    for login in 0..logins {
        if rebuilt {
            js = counting(&app, &counts, &wakes);
        }
        sign_in(&mut host, &mut js, ["alice", "bob"][login % 2]);
        for _ in 0..calls {
            peek(&mut host, &mut js);
        }
        sign_out(&mut host, &mut js);
    }
    drop(js);
    let work = counts.read();
    let wakes = wakes.load(std::sync::atomic::Ordering::SeqCst);
    println!(
        "{logins} logins of {calls} calls: {work:?}, {wakes} wakes in {:?}",
        began.elapsed()
    );
    let (n, total) = (logins, logins * calls);
    let bound = exact_engine_js_carrier::Work {
        threads: n,
        joined: n,
        bundles: 1,
        runtimes: n,
        asked: total,
        invoked: total,
        answered: total,
        dropped: 0,
    };
    if work != bound {
        return Err(format!("one build, and one runtime per login: {work:?}"));
    }
    if wakes != total {
        return Err(format!("one wake per answer: {wakes} for {total}"));
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn carrier_work_is_one_build_and_one_runtime_per_login() {
    for (logins, calls) in [(1, 2), (8, 2), (1, 16)] {
        work_per_login(logins, calls, false).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_carrier_per_login_rebuilds_the_bytecode() {
    for logins in [1, 8] {
        let why = work_per_login(logins, 2, true);
        if logins == 1 {
            why.unwrap();
            continue;
        }
        let why = why.unwrap_err();
        assert!(why.contains(&format!("bundles: {logins},")), "{why}");
        println!("{why}");
    }
}

/// A host that keeps one module carrier for the door's whole life, whatever the login.
struct Pinned {
    carrier: Carrier,
    answers: mpsc::Receiver<Heard>,
    owed: BTreeMap<u64, DoorCapability>,
    next: u64,
}

impl Pinned {
    fn start(app: &App) -> Self {
        let (send, answers) = mpsc::channel();
        let lost = send.clone();
        let carrier = Carrier::start(
            &app.path,
            app.plan.encode(),
            options(&Counts::default()),
            Arc::new(move |heard| {
                let _ = send.send(heard);
            }),
            move |why| {
                let _ = lost.send(Heard::Ended(why));
            },
        )
        .unwrap();
        Self {
            carrier,
            answers,
            owed: BTreeMap::new(),
            next: 0,
        }
    }
}

impl Serve for Pinned {
    fn serve(&mut self, door: &mut Door<'_>) -> bool {
        door.pump();
        let mut moved = false;
        while let Ok(Heard::Answered(answer)) = self.answers.try_recv() {
            let capability = self.owed.remove(&answer.key).unwrap();
            door.deliver(&capability, answer.reply);
            moved = true;
        }
        for call in door.take_calls() {
            self.ask(door, call);
            moved = true;
        }
        moved
    }
    fn settled(&self) -> bool {
        self.owed.is_empty()
    }
    fn ask(&mut self, _: &mut Door<'_>, call: Call<DoorCapability>) {
        self.next += 1;
        let asked = Asked {
            key: self.next,
            source: call.source,
            args: call.args,
        };
        self.carrier.ask(asked).unwrap();
        self.owed.insert(self.next, call.capability);
    }
    fn live(&self) -> bool {
        true
    }
}

/// Alice's call draws from her runtime's entropy and she signs out; Bob signs in and draws.
fn isolation(serve: impl FnOnce(&App) -> Box<dyn Serve>) -> Result<(), String> {
    let (world, app) = world();
    let first = fresh_draw(&app);
    let mut js = serve(&app);
    let js = &mut *js;
    let mut host = world.launch();
    settle(&mut host, js);
    sign_in(&mut host, js, "alice");
    add(&mut host, js, "alice canary 51c0");
    sign_out(&mut host, js);
    sign_in(&mut host, js, "bob");
    let (heard, draw) = peek(&mut host, js);
    if !heard.is_empty() {
        return Err(format!("Bob's app.ts read Alice's module state: {heard:?}"));
    }
    if draw != first {
        return Err(format!(
            "Bob's runtime continued Alice's entropy stream: drew {draw}, a fresh runtime draws {first}"
        ));
    }
    Ok(())
}

#[test]
fn bob_never_reads_alice_s_module_state() {
    let counts = Counts::default();
    isolation(|app| Box::new(carrier(app, &counts))).unwrap();
}

#[test]
fn seeded_reusing_ibex_runtime_across_sign_out_leaks_account_js_state() {
    let why = isolation(|app| Box::new(Pinned::start(app))).unwrap_err();
    assert!(why.contains("continued Alice's entropy stream"), "{why}");
    println!("{why}");
}

/// Alice's answer arrives after another session signed her out; Bob then peeks. `misroute`
/// hands Alice's answer to Bob's call, as a carrier with no fence on the login would.
fn late_answer(misroute: bool) -> Result<(), String> {
    let (world, app) = world();
    let first = fresh_draw(&app);
    let counts = Counts::default();
    let mut host = world.launch();
    let mut js = carrier(&app, &counts);
    settle(&mut host, &mut js);
    sign_in(&mut host, &mut js, "alice");
    host.post("draft", Some("alice late"));
    let call = released(&mut host, "add");
    let alice = call.capability.clone();
    js.ask(&mut host.door, call);
    assert!(other(&world).sign_out().unwrap().ok);
    settle(&mut host, &mut js);
    let late = answer("ALICE LATE", "");
    let refused = host.door.deliver(&alice, late.clone());
    if refused != Verdict::StaleGeneration {
        return Err(format!("Alice's late answer was taken: {refused:?}"));
    }
    sign_in(&mut host, &mut js, "bob");
    let call = released(&mut host, "peek");
    match misroute {
        true => {
            host.door.deliver(&call.capability, late);
        }
        false => js.ask(&mut host.door, call),
    }
    settle(&mut host, &mut js);
    let peeked = prepared(&mut host, "peeked");
    if peeked != Some((String::new(), first)) {
        return Err(format!("Bob's engine showed {peeked:?}"));
    }
    if !host.notes().is_empty() {
        return Err(format!("Bob's partition holds {:?}", host.notes()));
    }
    Ok(())
}

#[test]
fn a_late_app_ts_answer_never_reaches_the_next_account() {
    late_answer(false).unwrap();
}

#[test]
fn seeded_late_app_ts_reply_without_generation_fence_reaches_next_account() {
    let why = late_answer(true).unwrap_err();
    assert!(why.contains("ALICE LATE"), "{why}");
    println!("{why}");
}

/// A carrier with none of the fences the checks below make: a runtime per door generation
/// and login whatever the door, followed before the door hands out its calls but not after,
/// asked without reading the login again, joined at once when retired, waking the host
/// whatever became of its channel, and failing only the call whose ask found its thread gone.
struct Naive {
    app: PathBuf,
    plan: Vec<u8>,
    counts: Counts,
    wake: Arc<dyn Fn() + Send + Sync>,
    runtime: Option<NaiveRuntime>,
    next: u64,
}

struct NaiveRuntime {
    scope: (u64, u64),
    answers: mpsc::Receiver<Heard>,
    owed: BTreeMap<u64, DoorCapability>,
    carrier: Carrier,
}

impl Naive {
    fn new(app: &App, counts: &Counts, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            app: app.path.clone(),
            plan: app.plan.encode(),
            counts: counts.clone(),
            wake,
            runtime: None,
            next: 0,
        }
    }

    fn scope(door: &Door<'_>) -> (u64, u64) {
        (door.generation(), door.snapshot().generation)
    }

    fn follow(&mut self, door: &Door<'_>) {
        if self
            .runtime
            .as_ref()
            .is_some_and(|r| r.scope != Self::scope(door))
        {
            self.runtime = None;
        }
    }

    fn start(&self, scope: (u64, u64)) -> NaiveRuntime {
        let (send, answers) = mpsc::channel();
        let (lost, wake) = (send.clone(), self.wake.clone());
        let woken = wake.clone();
        let hear = Arc::new(move |heard| {
            let _ = send.send(heard);
            wake();
        });
        let lost = move |why| {
            let _ = lost.send(Heard::Ended(why));
            woken();
        };
        let options = options(&self.counts);
        let carrier = Carrier::start(&self.app, self.plan.clone(), options, hear, lost).unwrap();
        NaiveRuntime {
            scope,
            answers,
            owed: BTreeMap::new(),
            carrier,
        }
    }
}

impl Serve for Naive {
    fn serve(&mut self, door: &mut Door<'_>) -> bool {
        door.pump();
        self.follow(door);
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
                Heard::Ended(why) | Heard::WriteFailed(why) => {
                    let owed = std::mem::take(&mut runtime.owed);
                    self.runtime = None;
                    for capability in owed.into_values() {
                        door.deliver(&capability, failure(&why));
                    }
                }
            }
            self.follow(door);
        }
        for call in door.take_calls() {
            self.ask(door, call);
            moved = true;
        }
        moved
    }
    fn settled(&self) -> bool {
        self.runtime.as_ref().is_none_or(|r| r.owed.is_empty())
    }
    fn ask(&mut self, door: &mut Door<'_>, call: Call<DoorCapability>) {
        self.follow(door);
        let scope = Self::scope(door);
        if (call.capability.generation(), call.capability.login()) != scope {
            return;
        }
        let runtime = match self.runtime.take() {
            Some(runtime) => self.runtime.insert(runtime),
            None => self.runtime.insert(self.start(scope)),
        };
        self.next += 1;
        let asked = Asked {
            key: self.next,
            source: call.source,
            args: call.args,
        };
        if let Err(why) = runtime.carrier.ask(asked) {
            self.runtime = None;
            door.deliver(&call.capability, failure(&why));
            return;
        }
        runtime.owed.insert(self.next, call.capability);
    }
    fn live(&self) -> bool {
        self.runtime.is_some()
    }
}

fn failure(why: &str) -> Reply {
    Reply::Called(Err(exact_engine_api::CallFailure::new(
        exact_engine_api::CallFailureKind::Unavailable,
        why,
    )))
}

/// How a check makes the carrier it runs: over `app`, counting into `counts`, with `wake`.
type Make = fn(&App, &Counts, Arc<dyn Fn() + Send + Sync>) -> Box<dyn Serve>;

fn account_carrier(
    app: &App,
    counts: &Counts,
    wake: Arc<dyn Fn() + Send + Sync>,
) -> Box<dyn Serve> {
    Box::new(AccountJsCarrier::new(&app.path, &app.plan, options(counts), wake).unwrap())
}

fn naive(app: &App, counts: &Counts, wake: Arc<dyn Fn() + Send + Sync>) -> Box<dyn Serve> {
    Box::new(Naive::new(app, counts, wake))
}

fn pinned(app: &App, _: &Counts, _: Arc<dyn Fn() + Send + Sync>) -> Box<dyn Serve> {
    Box::new(Pinned::start(app))
}

fn quiet() -> Arc<dyn Fn() + Send + Sync> {
    Arc::new(|| {})
}

/// A world beside `world`: its own credential store and data directory, the same provider
/// and app.
fn elsewhere(world: &World) -> World {
    let credentials = tempfile::tempdir().unwrap();
    let open = || SharedStore::new(Hooked::over(credentials.path()));
    World {
        port: world.port,
        idp: RefCell::new(None),
        store: open(),
        beside: open(),
        credentials,
        base: tempfile::tempdir().unwrap(),
        envelope: world.envelope.clone(),
        exchanges: Arc::new(AtomicUsize::new(0)),
        draws: Rc::new(Cell::new(u128::from_be_bytes([9; 16]))),
        gate: Arc::new(Gate::default()),
    }
}

fn derived(host: &mut Host<'_>, name: &str) -> bool {
    host.engine().derive(name) == Some(&Value::Bool(true))
}

/// Two doors over two stores, Alice behind one and Bob behind the other, at one door
/// generation and login generation. Alice's answer is ready but undelivered when one carrier
/// is pumped with Bob's door; then a call Alice's door handed out is asked with Bob's.
#[cfg(debug_assertions)]
fn two_doors(make: Make) -> Result<(), String> {
    let (world, app) = world();
    let beside = elsewhere(&world);
    let first = fresh_draw(&app);
    let mut alice = world.launch();
    let mut bob = beside.launch();
    for (host, account) in [(&mut alice, "alice"), (&mut bob, "bob")] {
        let mut own = account_carrier(&app, &Counts::default(), quiet());
        settle(host, &mut *own);
        sign_in(host, &mut *own, account);
    }
    let (a, b) = (Scope::of(&alice.door), Scope::of(&bob.door));
    assert_eq!((a.generation, a.login), (b.generation, b.login));
    assert_ne!(a.door, b.door);
    let counts = Counts::default();
    let mut js = make(&app, &counts, quiet());
    alice.post("draft", Some("alice late"));
    let call = released(&mut alice, "add");
    js.ask(&mut alice.door, call);
    wait_answered(&counts, 1);
    let (_, draw) = peek(&mut bob, &mut *js);
    let mut wrong = Vec::new();
    let (asked, call) = (counts.read().asked, released(&mut alice, "peek"));
    let capability = call.capability.clone();
    // Bob's door shows the generation and login Alice's call was handed out under.
    let shown = Scope::of(&bob.door);
    let handed = (capability.generation(), capability.login());
    assert_eq!(handed, (shown.generation, shown.login));
    js.ask(&mut bob.door, call);
    if counts.read().asked != asked {
        wrong.push("a call Alice's door handed out ran in Bob's runtime".to_owned());
    }
    js.join();
    if draw != first {
        wrong.push(format!(
            "Bob's runtime continued Alice's entropy stream: drew {draw}"
        ));
    }
    if let Some(shown) = prepared(&mut bob, "prepared") {
        wrong.push(format!(
            "Alice's late answer reached Bob's engine: {shown:?}"
        ));
    }
    let work = counts.read();
    if (work.runtimes, work.joined) != (2, 1) {
        wrong.push(format!(
            "a runtime for each door, the first joined: {work:?}"
        ));
    }
    match wrong.is_empty() {
        true => Ok(()),
        false => Err(wrong.join("; ")),
    }
}

#[cfg(debug_assertions)]
#[test]
fn a_runtime_serves_one_door() {
    two_doors(account_carrier).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_runtime_shared_by_two_doors_at_one_generation_is_refused() {
    let why = two_doors(naive).unwrap_err();
    assert!(why.contains("continued Alice's entropy stream"), "{why}");
    assert!(why.contains("ran in Bob's runtime"), "{why}");
    println!("{why}");
}

/// The store locks at each lease one pump takes in turn, Alice's runtime running: after
/// that pump no runtime of the login the door left runs. How many leases were reached.
fn lock_in_a_pump(make: Make) -> Result<usize, String> {
    let (world, app) = world();
    let counts = Counts::default();
    let mut host = world.launch();
    let mut js = make(&app, &counts, quiet());
    settle(&mut host, &mut *js);
    sign_in(&mut host, &mut *js, "alice");
    let marker = world.credentials.path().join("locked");
    for skip in 0..16 {
        peek(&mut host, &mut *js);
        assert!(js.live());
        let fired = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (seen, marker) = (fired.clone(), marker.clone());
        world.store.backend().before_lease(skip, move || {
            std::fs::write(marker, b"").unwrap();
            seen.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        js.serve(&mut host.door);
        if !fired.load(std::sync::atomic::Ordering::SeqCst) {
            world.store.backend().before_lease(usize::MAX, || {});
            return Ok(skip);
        }
        if js.live() {
            return Err(format!(
                "the store locked at lease {skip} of one pump, and the runtime of the login the door left still runs"
            ));
        }
        world.lock(false);
        host.door.retry_unlock();
        settle(&mut host, &mut *js);
        assert_eq!(host.phase(), Phase::Inside);
    }
    panic!("one idle pump took sixteen leases");
}

#[test]
fn a_store_locked_while_the_calls_are_taken_retires_the_runtime() {
    let reached = lock_in_a_pump(account_carrier).unwrap();
    // The door's own pump and the pump that hands out its calls.
    assert!(reached >= 2, "{reached}");
}

#[test]
fn seeded_runtime_followed_only_before_the_calls_are_taken_is_refused() {
    let why = lock_in_a_pump(naive).unwrap_err();
    assert!(why.contains("at lease 1 of one pump"), "{why}");
    println!("{why}");
}

/// A call held while another session signs Alice out is then asked: nothing reaches a
/// runtime.
#[cfg(debug_assertions)]
fn held_call(make: Make) -> Result<(), String> {
    let (world, app) = world();
    let counts = Counts::default();
    let mut host = world.launch();
    let mut js = make(&app, &counts, quiet());
    settle(&mut host, &mut *js);
    sign_in(&mut host, &mut *js, "alice");
    peek(&mut host, &mut *js);
    let before = counts.read();
    let call = released(&mut host, "peek");
    assert!(other(&world).sign_out().unwrap().ok);
    js.ask(&mut host.door, call);
    let work = counts.read();
    if work.asked != before.asked || js.live() {
        return Err(format!(
            "a call held across another session's sign-out reached a runtime: {work:?}, a runtime running: {}",
            js.live()
        ));
    }
    let dropped = work.dropped - before.dropped;
    if dropped != 1 {
        return Err(format!(
            "the held call was not counted as dropped: {work:?}"
        ));
    }
    settle(&mut host, &mut *js);
    assert_eq!(host.account().0, "signed-out");
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn a_call_held_across_a_sign_out_is_dropped_unasked() {
    held_call(account_carrier).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_ask_without_reading_the_login_again_is_refused() {
    let why = held_call(naive).unwrap_err();
    assert!(why.contains("reached a runtime"), "{why}");
    println!("{why}");
}

/// A long call runs when another session signs Alice out; one pump follows. The pump does
/// not wait for the call, and its answer, when it comes, neither wakes the host nor
/// reaches the door.
#[cfg(debug_assertions)]
fn retired_mid_call(make: Make) -> Result<(), String> {
    let (world, app) = world();
    let counts = Counts::default();
    let wakes = Arc::new(AtomicUsize::new(0));
    let woke = wakes.clone();
    let wake = Arc::new(move || {
        woke.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    let mut host = world.launch();
    let mut js = make(&app, &counts, wake);
    settle(&mut host, &mut *js);
    sign_in(&mut host, &mut *js, "alice");
    peek(&mut host, &mut *js);
    let before = counts.read();
    let woken = wakes.load(std::sync::atomic::Ordering::SeqCst);
    host.post("draft", Some("crawling"));
    let call = released(&mut host, "crawl");
    js.ask(&mut host.door, call);
    // The call runs for seconds; the sign-out lands while it does.
    std::thread::sleep(Duration::from_millis(200));
    assert!(other(&world).sign_out().unwrap().ok);
    let began = Instant::now();
    js.serve(&mut host.door);
    let waited = began.elapsed();
    let answered_then = counts.read().answered - before.answered;
    let mut wrong = Vec::new();
    if answered_then != 0 {
        wrong.push(format!(
            "the pump waited {waited:?} for the retired runtime's call to end"
        ));
    }
    if js.live() {
        wrong.push("the signed-out login's runtime still runs".to_owned());
    }
    js.join();
    assert_eq!(counts.read().answered, before.answered + 1, "the call ran");
    let late = wakes.load(std::sync::atomic::Ordering::SeqCst) - woken;
    if late != 0 {
        wrong.push(format!("the retired runtime woke the host {late} times"));
    }
    settle(&mut host, &mut *js);
    if let Some(shown) = prepared(&mut host, "slowed") {
        wrong.push(format!("the late answer reached the engine: {shown:?}"));
    }
    let work = counts.read();
    if work.joined != before.joined + 1 {
        wrong.push(format!("the retired runtime was not joined: {work:?}"));
    }
    println!("pumped in {waited:?}: {work:?}");
    match wrong.is_empty() {
        true => Ok(()),
        false => Err(wrong.join("; ")),
    }
}

#[cfg(debug_assertions)]
#[test]
fn a_pump_never_waits_on_a_retired_runtime() {
    retired_mid_call(account_carrier).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_retirement_that_joins_and_wakes_is_refused() {
    let why = retired_mid_call(naive).unwrap_err();
    assert!(why.contains("the pump waited"), "{why}");
    assert!(why.contains("woke the host 1 times"), "{why}");
    println!("{why}");
}

/// Alice's runtime's thread blocks inside its wake, on a channel of no capacity nothing
/// drains, when another session signs her out: the pump that retires it returns without
/// waiting, and once the channel is drained the thread ends and is joined.
#[cfg(debug_assertions)]
fn blocked_wake(make: Make) -> Result<(), String> {
    use std::sync::atomic::Ordering::SeqCst;
    let (world, app) = world();
    let counts = Counts::default();
    let (ring, rung) = mpsc::sync_channel::<()>(0);
    let entered = Arc::new(AtomicUsize::new(0));
    let inside = entered.clone();
    let wake = Arc::new(move || {
        inside.fetch_add(1, SeqCst);
        let _ = ring.send(());
    });
    let mut host = world.launch();
    let mut js = make(&app, &counts, wake);
    settle(&mut host, &mut *js);
    sign_in(&mut host, &mut *js, "alice");
    let call = released(&mut host, "peek");
    js.ask(&mut host.door, call);
    let deadline = Instant::now() + BOUND;
    while entered.load(SeqCst) == 0 {
        assert!(Instant::now() < deadline, "app.ts never woke the host");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(other(&world).sign_out().unwrap().ok);
    // Drains the channel only if the pump still waits after five seconds.
    let (done, watched) = mpsc::channel::<()>();
    let watchdog = std::thread::spawn(move || {
        let rescued = watched.recv_timeout(Duration::from_secs(5)).is_err();
        if rescued {
            let _ = rung.recv();
        }
        (rung, rescued)
    });
    let began = Instant::now();
    js.serve(&mut host.door);
    let waited = began.elapsed();
    let _ = done.send(());
    let (rung, rescued) = watchdog.join().unwrap();
    let mut wrong = Vec::new();
    if rescued {
        wrong.push(format!("the pump waited {waited:?} on a blocked wake"));
    } else {
        rung.recv_timeout(BOUND).expect("the blocked wake");
    }
    if js.live() {
        wrong.push("the signed-out login's runtime still runs".to_owned());
    }
    js.join();
    let work = counts.read();
    if (work.joined, work.dropped, entered.load(SeqCst)) != (1, 1, 1) {
        wrong.push(format!("one wake, drop and join: {work:?}"));
    }
    match wrong.is_empty() {
        true => Ok(()),
        false => Err(wrong.join("; ")),
    }
}

#[cfg(debug_assertions)]
#[test]
fn a_pump_never_waits_on_a_runtime_blocked_in_its_wake() {
    blocked_wake(account_carrier).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_retirement_that_joins_a_blocked_wake_is_refused() {
    let why = blocked_wake(naive).unwrap_err();
    assert!(why.contains("on a blocked wake"), "{why}");
    println!("{why}");
}

/// Alice's first login finds `app.ts` broken; it is mended, and her next logins run it.
#[cfg(debug_assertions)]
fn mended_between_logins(make: Make) -> Result<usize, String> {
    let (world, app) = world();
    let source = app.path.join("app.ts");
    std::fs::write(&source, format!("{MODULE}\nexport const broken = ;\n")).unwrap();
    let counts = Counts::default();
    let mut host = world.launch();
    let mut js = make(&app, &counts, quiet());
    settle(&mut host, &mut *js);
    sign_in(&mut host, &mut *js, "alice");
    press(&mut host, &mut *js, "peek");
    assert!(
        derived(&mut host, "peekFailed"),
        "the broken build fails its call"
    );
    std::fs::write(&source, MODULE).unwrap();
    for _ in 0..2 {
        sign_out(&mut host, &mut *js);
        sign_in(&mut host, &mut *js, "alice");
        press(&mut host, &mut *js, "peek");
        if prepared(&mut host, "peeked").is_none() {
            return Err("the login after the mend still failed: the failed build was kept".into());
        }
    }
    drop(js);
    Ok(counts.read().bundles)
}

#[cfg(debug_assertions)]
#[test]
fn a_failed_build_is_not_kept_for_the_next_login() {
    // The failed build and the one after the mend, which the last login reused.
    assert_eq!(mended_between_logins(account_carrier), Ok(2));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_failure_kept_past_its_login_is_refused() {
    let why = mended_between_logins(pinned).unwrap_err();
    assert!(why.contains("the failed build was kept"), "{why}");
    println!("{why}");
}

/// The runtime's thread ends on the first answer, two calls owed; a third is asked once it
/// has. Every call gets an answer.
#[cfg(debug_assertions)]
fn thread_lost(make: Make) -> Result<(), String> {
    let (world, app) = world();
    let counts = Counts::default();
    let wakes = Arc::new(AtomicUsize::new(0));
    let woke = wakes.clone();
    // The answer's wake and the end's wake panic: the module thread ends.
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        if woke.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
            panic!("a wake that ends the module thread");
        }
    });
    let mut host = world.launch();
    let mut js = make(&app, &counts, wake.clone());
    settle(&mut host, &mut *js);
    sign_in(&mut host, &mut *js, "alice");
    host.post("draft", Some("first"));
    let first = released(&mut host, "add");
    js.ask(&mut host.door, first);
    let second = released(&mut host, "add-slow");
    js.ask(&mut host.door, second);
    // The thread holds a copy of the wake for its answers and one for its end.
    let deadline = Instant::now() + BOUND;
    while Arc::strong_count(&wake) > 2 {
        assert!(Instant::now() < deadline, "the module thread never ended");
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(50));
    let third = released(&mut host, "peek");
    js.ask(&mut host.door, third);
    settle(&mut host, &mut *js);
    if derived(&mut host, "waiting") {
        return Err("a call its runtime owed was left without an answer".into());
    }
    if !derived(&mut host, "lost") {
        return Err("a call of the lost runtime did not fail".into());
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn every_call_a_lost_runtime_owes_fails() {
    thread_lost(account_carrier).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_lost_runtime_failing_only_the_last_call_is_refused() {
    let why = thread_lost(naive).unwrap_err();
    assert!(why.contains("left without an answer"), "{why}");
    println!("{why}");
}
