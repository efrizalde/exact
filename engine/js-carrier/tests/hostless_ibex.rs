use exact_engine_api::{
    Answered, Call, CallFailureKind, Calls, Cause, Engine, Event, Question, Reply, Verdict,
};
use exact_engine_carrier::{Asked, Heard};
use exact_engine_js_carrier::{start_app, start_collection_app, Carrier, Counts, Options};
use exact_js_api::{EngineConfig, JsEngine};
use exact_js_ibex::IbexEngine;
use exact_js_ibex_compile::{compile_bundle, BundleInput};
use exact_js_ts_build::{build_with_default_tools, BuildMode, BuildRequest};
use exact_plan::Value;
use exact_session::{
    api::{Answer, Op},
    client::Client,
    CarrierChannel, Hosts, Started,
};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

const CONTRACT: &str = r#"
  resource score = compute(mode) as shape number else empty()
  resource label = label() as shape Label else empty()
  action replace:
    mode = mode == "second" ? "last" : "second"
  view:
    column:
      button press=replace testId="replace":
        text "Replace"
      text `Score: ${score}`
      text `Label: ${label.value}`
"#;

const MODULE: &str = r#"
import { scale } from "./helper";
export const grants = "crypto.random";
let calls = 0;
export function compute(mode: string): number {
  if (typeof mode !== "string") return 99;
  if (fixtureMode === "extra-field") console.log("authored scalar console note");
  if (mode === "spin" || mode === "draw") {
    crypto.randomUUID();
    if (mode === "spin") { while (true) {} }
  }
  if (mode === "memory") {
    const kept: Uint8Array[] = [];
    while (true) kept.push(new Uint8Array(1024 * 1024));
  }
  if (mode === "throw") throw new Error("non-finite number returned from JS");
  if (mode === "wrong") return "wrong kind" as unknown as number;
  if (mode === "nan") return NaN;
  if (mode === "infinity") return Infinity;
  if (mode === "negative-infinity") return -Infinity;
  return scale(mode.length) + ++calls;
}
export function label(): { value: string; ready: boolean } {
  if (fixtureMode === "wrong-record") return { ready: true, value: 17 as unknown as string };
  if (fixtureMode === "extra-field") {
    console.warn("authored console note");
    const record = { ready: true, value: "ready", extra: true };
    return record;
  }
  if (fixtureMode === "release-diagnostic-trap")
    return new Proxy({ ready: true, value: "ready" }, { ownKeys() { while (true) {} } });
  if (fixtureMode === "entropy") return { ready: true, value: crypto.randomUUID() };
  if (fixtureMode === "hardening") {
    return { ready: Object.isFrozen(Object.prototype), value: "ready" };
  }
  return { ready: true, value: "ready" };
}
"#;

struct Fixture {
    _scratch: tempfile::TempDir,
    app: PathBuf,
    session: PathBuf,
}

impl Fixture {
    fn new(mode: &str) -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let app = scratch.path().join("app");
        fs::create_dir(&app).unwrap();
        fs::write(
            app.join("app.contract"),
            format!("type Label = {{\n  value: string,\n  ready: bool,\n}}\n\ncomponent Calls:\n  state mode = {mode:?}\n{CONTRACT}"),
        )
        .unwrap();
        fs::write(
            app.join("app.ts"),
            format!("const fixtureMode: string = {mode:?};\n{MODULE}"),
        )
        .unwrap();
        fs::write(
            app.join("helper.ts"),
            "export const scale = (n: number) => n * 3;",
        )
        .unwrap();
        Self {
            session: scratch.path().join("session"),
            _scratch: scratch,
            app,
        }
    }

    fn plan(&self) -> exact_plan::Plan {
        contract::compile_path(&self.app.join("app.contract")).unwrap()
    }
}

const MODES: [BuildMode; 2] = [
    BuildMode::Development {
        skip_typecheck: false,
    },
    BuildMode::Release,
];

fn options(mode: BuildMode) -> Options {
    Options {
        mode,
        config: EngineConfig {
            memory_limit_bytes: 16 * 1024 * 1024,
            runaway_timeout_ms: 500,
            ..EngineConfig::default()
        },
        bundle_timeout: Duration::from_secs(30),
        counts: Counts::default(),
    }
}

struct Live(PathBuf, Option<exact_session::Handle>);

type Notice = Arc<dyn Fn(Heard) + Send + Sync>;

impl Live {
    fn new(fixture: &Fixture, options: Options) -> Result<Self, String> {
        Self::from_started(
            fixture,
            start_app(&fixture.session, &fixture.app, Hosts::default(), options)?,
        )
    }

    fn with_collection(fixture: &Fixture, options: Options) -> Result<Self, String> {
        Self::from_started(
            fixture,
            start_collection_app(&fixture.session, &fixture.app, Hosts::default(), options)?,
        )
    }

    fn with_answers(
        fixture: &Fixture,
        options: Options,
        answer: impl Fn(Heard, &Notice) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::from_started(
            fixture,
            CarrierChannel::start_app_with(
                &fixture.session,
                &fixture.app,
                Hosts::default(),
                move |app, plan, mailbox| {
                    let hear = mailbox.clone();
                    let terminal = mailbox.clone();
                    let mut carrier = Carrier::start(
                        app,
                        plan,
                        options,
                        Arc::new(move |heard| answer(heard, &hear)),
                        move |why| terminal(Heard::Ended(why)),
                    )?;
                    Ok(move |asked| {
                        if let Err(why) = carrier.ask(asked) {
                            mailbox(Heard::Ended(why));
                        }
                    })
                },
            )?,
        )
    }

    fn from_started(fixture: &Fixture, started: Started) -> Result<Self, String> {
        match started {
            Started::New(handle) => Ok(Self(fixture.session.clone(), Some(handle))),
            Started::Attached => Err("fixture attached to a different session".into()),
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        exact_session::close(&self.0).unwrap();
        self.1.take().unwrap().join();
    }
}

fn screen(client: &Client) -> Vec<String> {
    let Answer::Screen(text) = client.call(Op::Screen).unwrap() else {
        panic!("session screen")
    };
    text.unwrap()
}

fn calls(client: &Client) -> Vec<exact_session::api::Called> {
    let Answer::Calls(calls) = client.call(Op::Calls).unwrap() else {
        panic!("call listing");
    };
    calls
}

fn await_calls(client: &Client, expected: impl Fn(&[exact_session::api::Called]) -> bool) {
    let start = Instant::now();
    loop {
        let listing = calls(client);
        if expected(&listing) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "calls did not settle: {listing:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn opens_and_replays(mode: BuildMode, rerun: bool) -> Result<(), String> {
    let fixture = Fixture::new("first");
    let opts = options(mode);
    let (observed, posts) = mpsc::channel();
    let (started, dispatch) = mpsc::channel();
    let start_options = opts.clone();
    let live = Live::from_started(
        &fixture,
        CarrierChannel::start_app_with(
            &fixture.session,
            &fixture.app,
            Hosts::default(),
            move |app, plan, mailbox| {
                let terminal = mailbox.clone();
                let mut carrier =
                    Carrier::start(app, plan, start_options, mailbox.clone(), move |why| {
                        terminal(Heard::Ended(why))
                    })?;
                let dispatch = Arc::new(Mutex::new(move |asked: Asked| {
                    let _ = observed.send(asked.clone());
                    carrier.ask(asked).unwrap();
                }));
                started.send(dispatch.clone()).unwrap();
                Ok(move |asked| dispatch.lock().unwrap()(asked))
            },
        )?,
    )?;
    let dispatch = dispatch.recv_timeout(Duration::from_secs(5)).unwrap();
    let mut client = Client::connect(&fixture.session).unwrap();
    client.open("/").unwrap();
    await_calls(&client, |calls| {
        calls.len() == 2 && calls.iter().all(|c| c.settled == "answered")
    });
    let expected = ["Replace", "Score: 16", "Label: ready"];
    let texts = screen(&client);
    if texts != expected {
        return Err(format!(
            "the two unbaked answers must reach the screen: {texts:?}"
        ));
    }
    let Answer::Calls(calls) = client.call(Op::Calls).unwrap() else {
        panic!("call listing")
    };
    assert_eq!(calls.len(), 2);
    assert!(calls.iter().all(|c| c.settled == "answered"));
    let turns = client.turns(0);
    for call in &calls {
        assert_eq!(
            turns
                .iter()
                .filter(|turn| turn.cause == Cause::Deliver(call.ticket))
                .count(),
            1,
            "{} joined the journal once",
            call.source,
        );
    }
    let checkpoint = client.checkpoint();
    let original = posts.try_iter().collect::<Vec<_>>();
    assert_eq!(original.len(), 2);
    if rerun {
        // Model a replay sending a release it already answered through the same module dispatch.
        dispatch.lock().unwrap()(original[0].clone());
    }
    client.call(Op::Reopen(checkpoint.clone())).unwrap();
    assert_eq!(client.checkpoint(), checkpoint);
    assert_eq!(client.turns(0), turns);
    assert_eq!(screen(&client), expected);
    if let Ok(repeated) = posts.try_recv() {
        if rerun {
            assert_eq!(repeated, original[0]);
        }
        return Err("replay asked the carrier again".into());
    }
    drop(dispatch);
    drop(live);
    #[cfg(debug_assertions)]
    {
        let work = opts.counts.read();
        assert_eq!((work.threads, work.joined, work.asked), (1, 1, 2));
    }
    Ok(())
}

#[test]
fn app_opens_and_replays_without_running_app_code_again() {
    for mode in MODES {
        opens_and_replays(mode, false).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_replay_runs_the_carrier_again() {
    let why = opens_and_replays(MODES[0], true).unwrap_err();
    assert_eq!(why, "replay asked the carrier again");
    println!("{why}");
}

fn worker(fixture: &Fixture, options: Options) -> Result<(Carrier, mpsc::Receiver<Heard>), String> {
    let (send, receive) = mpsc::channel();
    let terminal = send.clone();
    let carrier = Carrier::start(
        &fixture.app,
        fixture.plan().encode(),
        options,
        Arc::new(move |heard| {
            let _ = send.send(heard);
        }),
        move |why| {
            let _ = terminal.send(Heard::Ended(why));
        },
    )?;
    Ok((carrier, receive))
}

#[test]
fn panicking_answer_callback_reports_worker_loss_before_another_ask() {
    let fixture = Fixture::new("first");
    let (send, receive) = mpsc::channel();
    let mut carrier = Carrier::start(
        &fixture.app,
        fixture.plan().encode(),
        options(MODES[0]),
        Arc::new(|_| panic!("module answer callback failed")),
        move |why| {
            let _ = send.send(Heard::Ended(why));
        },
    )
    .unwrap();
    for (key, source) in [(1, "compute"), (2, "label")] {
        carrier
            .ask(Asked {
                key,
                source: source.into(),
                args: Value::list(vec![Value::str("first")]).to_bytes(),
            })
            .unwrap();
    }
    let notice = receive.recv_timeout(Duration::from_secs(10));
    let closed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(carrier)));
    assert!(
        matches!(notice, Ok(Heard::Ended(why)) if why.contains("compute") && why.contains("panicked")),
        "worker loss did not name the active source"
    );
    assert!(closed.is_ok(), "closing propagated the module panic");
    assert!(matches!(
        receive.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
}

#[test]
fn a_panicking_worker_fails_each_live_session_ticket_once() {
    let fixture = Fixture::new("first");
    let live = Live::with_answers(&fixture, options(BuildMode::Release), |_, _| {
        panic!("module answer observer failed");
    })
    .unwrap();
    let mut client = Client::connect(&fixture.session).unwrap();
    client.open("/").unwrap();
    await_calls(&client, |calls| {
        calls.len() == 2 && calls.iter().all(|c| c.settled.starts_with("failed:"))
    });
    assert_eq!(screen(&client), ["Replace", "Score: 0", "Label: "]);
    let turns = client.turns(0);
    for call in calls(&client) {
        assert!(
            call.settled.starts_with(&format!(
                "failed: {}: the app.ts module thread panicked",
                call.source
            )),
            "{call:?}"
        );
        assert_eq!(
            turns
                .iter()
                .filter(|turn| turn.cause == Cause::Deliver(call.ticket))
                .count(),
            1
        );
    }
    drop(live);
}

#[test]
fn dropping_the_carrier_from_its_callback_does_not_join_itself() {
    let fixture = Fixture::new("first");
    let owner = Arc::new(Mutex::new(None::<Carrier>));
    let callback_owner = owner.clone();
    let (done, finished) = mpsc::channel();
    let carrier = Carrier::start(
        &fixture.app,
        fixture.plan().encode(),
        options(BuildMode::Release),
        Arc::new(move |_| {
            let carrier = callback_owner.lock().unwrap().take();
            drop(carrier);
            let _ = done.send(());
        }),
        |_| {},
    )
    .unwrap();
    let mut held = owner.lock().unwrap();
    held.insert(carrier)
        .ask(Asked {
            key: 1,
            source: "compute".into(),
            args: Value::list(vec![Value::str("first")]).to_bytes(),
        })
        .unwrap();
    drop(held);
    assert_eq!(finished.recv_timeout(Duration::from_secs(5)), Ok(()));
}

#[test]
fn seeded_stalled_checker_fails_with_a_bundle_deadline_and_bounds_close() {
    const MARKER: &str = "EXACT_TEST_STALLED_CHECKER";
    const REAL_CHECKER: &str = "EXACT_TEST_REAL_CHECKER";
    if let Some(marker) = std::env::var_os(MARKER) {
        let marker = PathBuf::from(marker);
        let passes = std::env::var_os(REAL_CHECKER).is_some();
        for closing in [false, true]
            .into_iter()
            .filter(|closing| !passes || *closing)
        {
            let fixture = Fixture::new("first");
            let mut opts = options(BuildMode::Release);
            opts.bundle_timeout = Duration::from_secs(if passes { 4 } else { 1 });
            let (mut worker, answers) = worker(&fixture, opts.clone()).unwrap();
            let start = Instant::now();
            worker
                .ask(Asked {
                    key: 1,
                    source: "compute".into(),
                    args: Value::list(vec![Value::str("first")]).to_bytes(),
                })
                .unwrap();
            let pid = loop {
                if let Ok(pid) = fs::read_to_string(&marker) {
                    if let Ok(pid) = pid.trim().parse::<u32>() {
                        break pid;
                    }
                }
                assert!(
                    start.elapsed() < Duration::from_secs(1),
                    "checker never started"
                );
                std::thread::sleep(Duration::from_millis(5));
            };
            if !closing {
                let Heard::Answered(answer) = answers.recv_timeout(Duration::from_secs(3)).unwrap()
                else {
                    panic!("module ended without a typed build failure");
                };
                assert_eq!(answer.key, 1);
                assert!(
                    matches!(answer.reply, Reply::Called(Err(ref err))
                    if err.kind == CallFailureKind::Unavailable
                    && err.message.starts_with("[js:bundle-timeout] compute:")
                    && err.message.contains("1000 ms")),
                    "{:?}",
                    answer.reply
                );
            }
            drop(worker);
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "bundle blocked the module thread"
            );
            assert!(
                !PathBuf::from(format!("/proc/{pid}")).exists(),
                "checker was not reaped"
            );
            assert!(matches!(
                answers.try_recv(),
                Err(mpsc::TryRecvError::Disconnected)
            ));
            #[cfg(debug_assertions)]
            assert_eq!(
                (opts.counts.read().runtimes, opts.counts.read().invoked),
                (usize::from(passes), 0)
            );
            fs::remove_file(&marker).unwrap();
        }
        return;
    }
    let tools = tempfile::tempdir().unwrap();
    let marker = tools.path().join("checker-pid");
    let bin = tools.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let real_tools = installed_tools();
    symlink(
        real_tools.join("bin/esbuild").canonicalize().unwrap(),
        bin.join("esbuild"),
    )
    .unwrap();
    let real_checker = exact_js_ts_build::Tools::resolve_in(&real_tools)
        .unwrap()
        .checker()
        .to_path_buf();
    let checker_copy = bin.join("native-tsc");
    fs::copy(&real_checker, &checker_copy).unwrap();
    let stub = bin.join("tsc");
    fs::write(
        &stub,
        r#"#!/bin/sh
if [ "$1" != --version ]; then
  printf '%s\n' "$$" > "$EXACT_TEST_STALLED_CHECKER"
  if [ -z "$EXACT_TEST_REAL_CHECKER" ]; then exec sleep 4; fi
  sleep 0.3
fi
exec "$EXACT_TEST_REAL_CHECKER" "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    // The verified builder identifies standard library files relative to the checker.
    for file in fs::read_dir(real_checker.parent().unwrap()).unwrap() {
        let file = file.unwrap();
        if file.file_name().to_string_lossy().ends_with(".d.ts") {
            fs::copy(file.path(), bin.join(file.file_name())).unwrap();
        }
    }
    let mut launch = Command::new(std::env::current_exe().unwrap());
    launch
        .args([
            "--exact",
            "seeded_stalled_checker_fails_with_a_bundle_deadline_and_bounds_close",
            "--nocapture",
        ])
        .env(exact_js_ts_build::TOOLS_DIR_ENV, tools.path())
        .env(MARKER, marker)
        .env_remove(REAL_CHECKER);
    for checker in [None, Some(checker_copy.as_path())] {
        if let Some(checker) = checker {
            launch.env(REAL_CHECKER, checker);
        }
        let output = launch.output().unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

fn installed_tools() -> PathBuf {
    use exact_js_ts_build::{TOOLS_CACHE_SUBDIR, TOOLS_DIR_ENV};
    if let Some(path) = std::env::var_os(TOOLS_DIR_ENV).filter(|p| !p.is_empty()) {
        return PathBuf::from(path);
    }
    let suffix = Path::new("exact/ts-tools").join(TOOLS_CACHE_SUBDIR);
    if let Some(root) = std::env::var_os("XDG_CACHE_HOME")
        .map(|p| PathBuf::from(p).join(&suffix))
        .filter(|p| p.is_dir())
    {
        return root;
    }
    PathBuf::from(std::env::var_os("HOME").unwrap())
        .join(".cache")
        .join(suffix)
}

fn answer<C>(
    worker: &mut Carrier,
    answers: &mpsc::Receiver<Heard>,
    key: u64,
    call: &Call<C>,
) -> Reply {
    worker
        .ask(Asked {
            key,
            source: call.source.clone(),
            args: call.args.clone(),
        })
        .unwrap();
    let Heard::Answered(answer) = answers.recv_timeout(Duration::from_secs(30)).unwrap() else {
        panic!("carrier ended instead of answering")
    };
    assert_eq!(answer.key, key);
    answer.reply
}

fn ask(
    worker: &mut Carrier,
    answers: &mpsc::Receiver<Heard>,
    key: u64,
    source: &str,
    mode: &str,
) -> Reply {
    answer(
        worker,
        answers,
        key,
        &Call {
            capability: (),
            target: "score".into(),
            source: source.into(),
            args: Value::list(vec![Value::str(mode)]).to_bytes(),
        },
    )
}

fn number(value: f64) -> Reply {
    Reply::Called(Ok(Value::Number(value).to_bytes()))
}

fn check_cancellation(mode: BuildMode, misroute: bool) -> Result<(), String> {
    let fixture = Fixture::new("first");
    let (held, answers) = mpsc::channel();
    let _live = Live::with_answers(&fixture, options(mode), move |heard, mailbox| match heard {
        Heard::Answered(answer)
            if matches!(answer.reply, Reply::Called(Ok(ref bytes))
                if matches!(Value::from_bytes(bytes), Ok(Value::Number(n)) if n != 16.0)) =>
        {
            let _ = held.send((answer, mailbox.clone()));
        }
        other => mailbox(other),
    })?;
    let mut client = Client::connect(&fixture.session).unwrap();
    client.open("/").unwrap();
    assert_eq!(screen(&client), ["Replace", "Score: 16", "Label: ready"]);
    let Answer::Answered(Answered::Node(Some(node))) = client
        .call(Op::Sync(Question::Find {
            test_id: "replace".into(),
        }))
        .unwrap()
    else {
        panic!("replace control");
    };
    let press = || {
        let client = Client::connect(&fixture.session).unwrap();
        assert!(matches!(
            client.call(Op::Input(Event::Press { node })).unwrap(),
            Answer::Verdict(Verdict::Accepted)
        ));
    };
    let before = client.turns(0);
    std::thread::scope(|scope| {
        let replace = scope.spawn(press);
        let (mut original, original_mailbox) =
            answers.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(original.reply, number(19.0));
        let replace_again = scope.spawn(press);
        let (replacement, replacement_mailbox) =
            answers.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_ne!(replacement.key, original.key);
        assert_eq!(replacement.reply, number(13.0));
        if misroute {
            original.key = replacement.key;
        }
        original_mailbox(Heard::Answered(original));
        replacement_mailbox(Heard::Answered(replacement));
        replace.join().unwrap();
        replace_again.join().unwrap();
    });
    let texts = screen(&client);
    if texts != ["Replace", "Score: 13", "Label: ready"] {
        return Err(format!("a late answer applied: {texts:?}"));
    }
    let [initial, retired, current] = calls(&client)
        .into_iter()
        .filter(|call| call.source == "compute")
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    assert_eq!(initial.settled, "answered");
    assert_eq!(retired.settled, "cancelled");
    assert_eq!(current.settled, "answered");
    assert_eq!(retired.args, r#"["second"]"#);
    assert_eq!(current.args, r#"["last"]"#);
    let turns = client.turns(0);
    assert_eq!(turns[..before.len()], before);
    let delivered = turns[before.len()..]
        .iter()
        .filter_map(|turn| match turn.cause {
            Cause::Deliver(ticket) => Some(ticket),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(delivered, [current.ticket]);
    Ok(())
}

#[test]
fn a_cancelled_call_applies_nothing() {
    for mode in MODES {
        check_cancellation(mode, false).unwrap();
    }
}

#[test]
fn seeded_late_answer_is_delivered_to_the_replacement() {
    let why = check_cancellation(MODES[0], true).unwrap_err();
    assert_eq!(
        why,
        "a late answer applied: [\"Replace\", \"Score: 19\", \"Label: ready\"]"
    );
    println!("{why}");
}

const WRONG_SHAPES: [&str; 5] = [
    "wrong",
    "wrong-record",
    "nan",
    "infinity",
    "negative-infinity",
];

fn check_wrong_type(mode: BuildMode, state: &str, accept: bool) -> Result<(), String> {
    let (source, valid) = if state == "wrong-record" {
        (
            "label",
            Reply::Called(Ok(Value::record(vec![
                Value::str("ready"),
                Value::Bool(true),
            ])
            .to_bytes())),
        )
    } else {
        ("compute", number(16.0))
    };
    let fixture = Fixture::new(state);
    let (mut worker, answers) = worker(&fixture, options(mode))?;
    let mut engine = exact_session::calling(&fixture.app).unwrap();
    engine.open("/").unwrap();
    let calls = engine.take_calls();
    let call = calls.iter().find(|call| call.source == source).unwrap();
    let wrong = answer(&mut worker, &answers, 1, call);
    let before = engine.screen().unwrap();
    let mark = engine.turns(0).len() as u64;
    let verdict = engine.deliver(
        &call.capability,
        if accept { valid.clone() } else { wrong.clone() },
    );
    if verdict != Verdict::ReplyRefused {
        return Err(format!(
            "{state}: a wrong type was not refused: {verdict:?}, {wrong:?}"
        ));
    }
    assert_eq!(engine.screen().unwrap(), before);
    assert!(engine.turns(mark).iter().all(|turn| turn.writes.is_empty()));
    assert_eq!(engine.deliver(&call.capability, valid), Verdict::Consumed);
    Ok(())
}

#[test]
fn a_wrong_type_spends_its_call_and_writes_nothing() {
    let mut failures = Vec::new();
    for mode in MODES {
        for state in WRONG_SHAPES {
            if let Err(why) = check_wrong_type(mode, state, false) {
                failures.push(why);
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn extra_fields_leave_the_declared_reply_unchanged() {
    const MODE: &str = "EXACT_TEST_EXTRA_FIELD_MODE";
    if let Some(mode) = std::env::var_os(MODE) {
        let (mode, fixture) = match mode.to_str().unwrap() {
            "development" => (MODES[0], "extra-field"),
            "release" => (MODES[1], "extra-field"),
            "release-trap" => (MODES[1], "release-diagnostic-trap"),
            _ => panic!("unknown diagnostic test mode"),
        };
        let fixture = Fixture::new(fixture);
        let _live =
            Live::with_answers(&fixture, options(mode), |heard, mailbox| mailbox(heard)).unwrap();
        let mut client = Client::connect(&fixture.session).unwrap();
        client.open("/").unwrap();
        await_calls(&client, |calls| {
            calls.len() == 2 && calls.iter().all(|call| call.settled == "answered")
        });
        assert_eq!(
            screen(&client).last().map(String::as_str),
            Some("Label: ready")
        );
        return;
    }

    for mode in ["development", "release", "release-trap"] {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "extra_fields_leave_the_declared_reply_unchanged",
                "--nocapture",
            ])
            .env(MODE, mode)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "{}\n{stderr}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(
            !stderr.contains("authored console note")
                && !stderr.contains("authored scalar console note"),
            "{mode}: {stderr}"
        );
        assert_eq!(
            stderr
                .lines()
                .filter(|line| *line == "app.ts label: [warn] undeclared record field `extra`")
                .count(),
            usize::from(cfg!(debug_assertions) && mode == "development"),
            "{mode}: {stderr}"
        );
    }
}

#[test]
fn seeded_wrong_type_is_admitted() {
    for state in WRONG_SHAPES {
        let why = check_wrong_type(MODES[0], state, true).unwrap_err();
        assert!(
            why.starts_with(&format!("{state}: a wrong type was not refused: Accepted")),
            "{why}"
        );
        println!("{why}");
    }
}

#[test]
fn a_wrong_argument_is_refused_before_javascript_runs() {
    for mode in MODES {
        let fixture = Fixture::new("first");
        let opts = options(mode);
        let (mut worker, answers) = worker(&fixture, opts.clone()).unwrap();
        let reply = answer(
            &mut worker,
            &answers,
            1,
            &Call {
                capability: (),
                target: "score".into(),
                source: "compute".into(),
                args: Value::list(vec![Value::Number(12.0)]).to_bytes(),
            },
        );
        assert!(
            matches!(reply, Reply::Called(Err(ref err)) if err.kind == CallFailureKind::BadArguments && err.message.contains("compute")),
            "{reply:?}"
        );
        #[cfg(debug_assertions)]
        assert_eq!(opts.counts.read().invoked, 0);
        assert_eq!(
            ask(&mut worker, &answers, 2, "compute", "first"),
            number(16.0)
        );
    }
}

#[test]
fn a_plan_enum_refuses_an_undeclared_string_before_javascript_runs() {
    for mode in MODES {
        let fixture = Fixture::new("first");
        fs::write(
            fixture.app.join("app.contract"),
            format!("type Label = {{\n  value: string,\n  ready: bool,\n}}\n\ncomponent Calls:\n  state mode: enum<\"first\", \"second\", \"last\"> = \"first\"\n{CONTRACT}"),
        ).unwrap();
        let (mut worker, answers) = worker(&fixture, options(mode)).unwrap();
        let reply = ask(&mut worker, &answers, 1, "compute", "undeclared");
        assert!(
            matches!(reply, Reply::Called(Err(ref err))
            if err.kind == CallFailureKind::BadArguments && err.message.contains("argument 1")),
            "{reply:?}"
        );
        assert_eq!(
            ask(&mut worker, &answers, 2, "compute", "first"),
            number(16.0)
        );
    }
}

#[test]
fn release_refuses_disabled_hardening_and_constructs_a_hardened_engine() {
    let fixture = Fixture::new("hardening");
    for (freeze_intrinsics, disable_eval) in [(false, true), (true, false)] {
        let mut opts = options(BuildMode::Release);
        opts.config.freeze_intrinsics = freeze_intrinsics;
        opts.config.disable_eval = disable_eval;
        assert!(
            matches!(worker(&fixture, opts), Err(why) if why.contains("freeze_intrinsics") && why.contains("disable_eval"))
        );
    }
    let (mut worker, answers) = worker(&fixture, options(BuildMode::Release)).unwrap();
    assert_eq!(
        label(&mut worker, &answers, 1),
        Value::record(vec![Value::str("ready"), Value::Bool(true)])
    );
}

fn label(worker: &mut Carrier, answers: &mpsc::Receiver<Heard>, key: u64) -> Value {
    let reply = answer(
        worker,
        answers,
        key,
        &Call {
            capability: (),
            target: "label".into(),
            source: "label".into(),
            args: Value::list(vec![]).to_bytes(),
        },
    );
    let Reply::Called(Ok(bytes)) = reply else {
        panic!("label reply: {reply:?}");
    };
    Value::from_bytes(&bytes).unwrap()
}

#[test]
fn timeout_replacement_keeps_the_session_entropy_position() {
    for mode in MODES {
        let sequence = |mid| {
            let fixture = Fixture::new("entropy");
            let mut opts = options(mode);
            opts.config.agent_seed = Some(42);
            let (mut worker, answers) = worker(&fixture, opts).unwrap();
            let first = label(&mut worker, &answers, 1);
            let during = ask(&mut worker, &answers, 2, "compute", mid);
            if mid == "spin" {
                assert!(
                    matches!(during, Reply::Called(Err(err)) if err.message.starts_with("[js:timeout] compute:"))
                );
            } else {
                assert_eq!(during, number(13.0));
            }
            [first, label(&mut worker, &answers, 3)]
        };
        let control = sequence("draw");
        assert_ne!(control[0], control[1]);
        assert_eq!(
            sequence("spin"),
            control,
            "the seeded stream rewound after retirement"
        );
    }
}

const FAULTS: [(&str, &str); 3] = [
    ("spin", "[js:timeout]"),
    ("memory", "[js:oom]"),
    ("throw", "[js:runtime]"),
];

fn containment(faults: &[(&str, &str)], mut run: impl FnMut(&str) -> Reply) -> Result<(), String> {
    for &(mode, prefix) in faults {
        let Reply::Called(Err(failure)) = run(mode) else {
            return Err(format!("{mode} did not fail its call"));
        };
        assert_eq!(failure.kind, CallFailureKind::Unavailable);
        assert!(
            failure.message.starts_with(&format!("{prefix} compute:")),
            "{failure:?}"
        );
        let next = run("first");
        if next != number(16.0) {
            return Err(format!("the call after {mode} did not recover: {next:?}"));
        }
    }
    Ok(())
}

#[test]
fn only_the_faulting_call_fails_and_the_worker_recovers() {
    for mode in MODES {
        let fixture = Fixture::new("first");
        let opts = options(mode);
        let (mut worker, answers) = worker(&fixture, opts.clone()).unwrap();
        let mut key = 0;
        containment(&FAULTS, |mode| {
            key += 1;
            ask(&mut worker, &answers, key, "compute", mode)
        })
        .unwrap();
        assert_eq!(key, 6);
        drop(worker);
        #[cfg(debug_assertions)]
        {
            let count = opts.counts.read();
            assert_eq!(
                (count.threads, count.joined, count.runtimes, count.bundles),
                (1, 1, 3, 1)
            );
        }
    }
}

#[test]
fn seeded_reusing_a_retired_runtime_is_refused() {
    for fault in FAULTS[..2].iter().copied() {
        let fixture = Fixture::new("first");
        let mut engine = IbexEngine::new(options(MODES[0]).config).unwrap();
        let bundle = build_with_default_tools(&BuildRequest {
            app_dir: &fixture.app,
            entry_file: "app.ts",
            contract_dts: &contract::typescript(&fixture.plan()).unwrap(),
            expected_sources: &["compute".into(), "label".into()],
            dep_root: None,
            grants: Default::default(),
            mode: MODES[0],
        })
        .unwrap();
        let clause = bundle.bundle_mjs.export().unwrap();
        let input =
            BundleInput::admit(&bundle.bundle_mjs, clause.range.clone(), &clause.bindings).unwrap();
        let bytecode =
            compile_bundle("app.bundle.mjs", &input, bundle.manifest.export_range).unwrap();
        let why = containment(&[fault], |mode| {
            let result = engine.call_stateless(&bytecode, "compute", &[Value::str(mode)], None);
            Reply::Called(
                result
                    .map(|out| out.value_bytes)
                    .map_err(|why| why.to_call_failure("compute")),
            )
        });
        let why = why.unwrap_err();
        assert!(
            why.contains("did not recover") && why.contains("[js:retired]"),
            "{why}"
        );
        println!("{why}");
    }
}

fn selection(ambiguous: bool, bypass: bool) -> Result<(), String> {
    let fixture = Fixture::new("first");
    if ambiguous {
        fs::create_dir(fixture.app.join("data")).unwrap();
        fs::write(fixture.app.join("data/Cargo.toml"), "").unwrap();
    }
    if !ambiguous || bypass {
        fs::remove_file(fixture.app.join("app.ts")).unwrap();
        fs::write(
            fixture.app.join("app.contract"),
            "component Plain:\n  view:\n    text \"plain\"\n",
        )
        .unwrap();
    }
    let opts = options(MODES[0]);
    let opened = Live::new(&fixture, opts.clone());
    match (ambiguous, opened) {
        (true, Err(why)) if why.contains("app.ts") && why.contains("data/Cargo.toml") => {
            assert!(!fixture.session.exists(), "selection left session state");
            Ok(())
        }
        (true, _) => Err("the two implementation files were not refused by name".into()),
        (false, Ok(_live)) => {
            let mut client = Client::connect(&fixture.session).unwrap();
            client.open("/").unwrap();
            assert_eq!(screen(&client), ["plain"]);
            assert!(
                matches!(client.call(Op::Calls).unwrap(), Answer::Calls(calls) if calls.is_empty())
            );
            #[cfg(debug_assertions)]
            assert_eq!(opts.counts.read().threads, 0);
            Ok(())
        }
        (false, Err(why)) => Err(why),
    }
}

#[test]
fn selection_refuses_both_and_opens_neither() {
    selection(true, false).unwrap();
    selection(false, false).unwrap();
}

#[test]
fn the_app_launcher_opens_a_collection_without_an_app_module() {
    let fixture = process_collection(r#"      text "Ready" testId="heading""#, "");
    let _live = Live::new(&fixture, options(MODES[0])).unwrap();
    let mut client = Client::connect(&fixture.session).unwrap();
    client.open("/").unwrap();
    shows(&client, "heading", "Ready");
    shows(&client, "collection", "Collection open");
    assert!(calls(&client).is_empty());
}

#[test]
fn the_collection_launcher_uses_the_rust_data_crate() {
    let fixture = process_collection(
        r#"      text title testId="heading""#,
        "  resource title = heading() as shape string else empty()\n",
    );
    let data = fixture.app.join("data");
    fs::create_dir_all(data.join("src")).unwrap();
    let runner = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runner");
    fs::write(
        data.join("Cargo.toml"),
        format!(
            "[package]\nname = \"heading\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[dependencies]\nexact-runner = {{ path = {runner:?} }}\n\n[workspace]\n"
        ),
    )
    .unwrap();
    fs::write(
        data.join("src/lib.rs"),
        r#"use exact_runner::{DataError, DataSource, Value};
pub struct Heading;
impl DataSource for Heading {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        assert_eq!(source, "heading");
        Ok(Value::str("Process title"))
    }
}
"#,
    )
    .unwrap();
    let _live = Live::with_collection(&fixture, options(MODES[0])).unwrap();
    let mut client = Client::connect(&fixture.session).unwrap();
    client.open("/").unwrap();
    shows(&client, "collection", "Collection open");
    await_calls(&client, |calls| {
        calls.len() == 1 && calls[0].source == "heading" && calls[0].settled == "answered"
    });
    shows(&client, "heading", "Process title");
}

fn process_collection(heading: &str, resource: &str) -> Fixture {
    let scratch = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let app = scratch.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"test.hostless.process","name":"Calls"}}"#,
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        format!(
            r#"type Note = {{
  id: string,
  title: string,
}}
collection notes: Note key id origin:
  order (id)
component Calls:
{resource}  view:
    column:
{heading}
      if current(notes):
        text "Collection open" testId="collection"
      list virtualized=true height=192 estimated-item-height=48:
        for note in notes:
          text note.title height=48
"#
        ),
    )
    .unwrap();
    Fixture {
        session: scratch.path().join("session"),
        _scratch: scratch,
        app,
    }
}

#[test]
fn app_ts_answers_can_be_saved_in_an_origin_collection() {
    for mode in MODES {
        for size in [1, 8] {
            save_and_reopen(mode, size, false).unwrap();
        }
    }
}

fn save_and_reopen(mode: BuildMode, size: usize, repeated: bool) -> Result<(), String> {
    const ACTIONS: &str = r#"type Note = {
  id: string,
  title: string,
}
collection notes: Note key id origin:
  order (id)
component Calls:
  state key = "0"
  resource title = heading() as shape string else empty()
  action typeKey(v: string):
    key = v
  action save:
    write saved = notes.put(Note(id=key, title=title))
"#;
    const VIEW: &str = r#"  view:
    column:
      text title testId="heading"
      if current(notes):
        input value=key input=typeKey aria-label="Note key" testId="key"
        button "Save" press=save testId="save"
      list virtualized=true height=384 estimated-item-height=48 testId="notes":
        for note in notes:
          row height=48:
            text note.title testId=note.id
"#;
    let fixture = Fixture::new("first");
    let contract = fixture.app.join("app.contract");
    fs::write(&contract, [ACTIONS, VIEW].concat()).unwrap();
    fs::write(
        fixture.app.join("app.ts"),
        "export function heading(): string { return 'Module title'; }",
    )
    .unwrap();
    fs::write(
        fixture.app.join("app.json"),
        r#"{"name":"Calls","app":{"id":"test.hostless.origincalls","name":"Calls"}}"#,
    )
    .unwrap();
    {
        let _live = Live::with_collection(&fixture, options(mode)).unwrap();
        let mut client = Client::connect(&fixture.session).unwrap();
        client.open("/").unwrap();
        await_heading(&client);
        shows(&client, "save", "Save");
        let input = |event| {
            let answer = client.call(Op::Input(event)).unwrap();
            assert!(
                matches!(answer, Answer::Verdict(Verdict::Accepted)),
                "{answer:?}"
            );
        };
        let find = |test_id: &str| {
            let question = Question::Find {
                test_id: test_id.into(),
            };
            let answer = client.call(Op::Sync(question)).unwrap();
            match answer {
                Answer::Answered(Answered::Node(Some(node))) => node,
                _ => panic!("{test_id}: {answer:?}"),
            }
        };
        let key = find("key");
        let save = find("save");
        for i in 0..size {
            let id = i.to_string();
            input(Event::Text {
                node: key,
                text: id.clone(),
            });
            input(Event::Press { node: save });
            shows(&client, &id, "Module title");
        }
    }
    // Both reopens run the same timers. The seed also writes each retained row back unchanged.
    let reopen = format!(
        r#"  state ticks = 0
  action tick:
    if {repeated}:
      write repeated = notes.put(Note(id=ticks.toString(), title="Module title"))
    ticks = ticks + 1
  task replayRows when current(notes) && !pending(repeated) && ticks < {size} key=ticks:
    after(1, tick)
"#
    );
    let progress = r#"      if current(notes) && !pending(repeated):
        text ticks.toString() testId="reopen-ticks"
"#;
    fs::write(&contract, [ACTIONS, &reopen, VIEW, progress].concat()).unwrap();
    let opts = options(mode);
    #[cfg(debug_assertions)]
    let counts = opts.counts.clone();
    let began = Instant::now();
    let (observed, publications) = mpsc::channel();
    let started = exact_session::test_driver::start_observed_module_collection(
        &fixture.session,
        &fixture.app,
        Hosts::default(),
        exact_engine_js_carrier::app_carriers(opts),
        move |attempts| {
            let _ = observed.send(attempts);
        },
    )
    .unwrap();
    let live = Live::from_started(&fixture, started).unwrap();
    let mut client = Client::connect(&fixture.session).unwrap();
    client.open("/").unwrap();
    await_heading(&client);
    shows(&client, "reopen-ticks", "0");
    for done in 1..=size {
        let clock = Event::Clock { by_ms: Some(1.0) };
        let answer = client.call(Op::Input(clock)).unwrap();
        assert!(
            matches!(answer, Answer::Verdict(Verdict::Accepted)),
            "{answer:?}"
        );
        shows(&client, "reopen-ticks", &done.to_string());
    }
    for i in 0..size {
        shows(&client, &i.to_string(), "Module title");
    }
    await_heading(&client);
    drop(live);
    let publications = publications.recv_timeout(Duration::from_secs(5)).unwrap()?;
    println!(
        "{mode:?}, {size} stored rows: {publications} origin publication attempts, {:?}",
        began.elapsed()
    );
    #[cfg(debug_assertions)]
    {
        let work = counts.read();
        assert_eq!((work.asked, work.invoked, work.answered), (1, 1, 1));
    }
    // One publication each for the open and window replies at either retained size.
    if publications != 2 {
        return Err(format!(
            "reopen needs two origin publication attempts, saw {publications}"
        ));
    }
    Ok(())
}

#[test]
fn seeded_reopen_republishes_retained_rows() {
    for mode in MODES {
        for size in [1, 8] {
            let why = save_and_reopen(mode, size, true).unwrap_err();
            let attempts: usize = why
                .strip_prefix("reopen needs two origin publication attempts, saw ")
                .expect(&why)
                .parse()
                .unwrap();
            assert_eq!(attempts, 2 + 2 * size, "{why}");
            println!("{why}");
        }
    }
}

fn await_heading(client: &Client) {
    await_calls(client, |calls| {
        calls.len() == 1 && calls[0].source == "heading" && calls[0].settled == "answered"
    });
    shows(client, "heading", "Module title");
}

fn shows(client: &Client, test_id: &str, text: &str) {
    use exact_session::api::Until;
    let answer = client
        .call(Op::Wait {
            until: Until::Shows {
                test_id: test_id.into(),
                text: text.into(),
            },
            within_ms: 5000,
            host: None,
        })
        .unwrap();
    assert!(matches!(answer, Answer::Held(_)), "{test_id}: {answer:?}");
}

#[test]
fn seeded_selection_ignores_the_second_implementation() {
    let why = selection(true, true).unwrap_err();
    assert_eq!(why, "the two implementation files were not refused by name");
    println!("{why}");
}

#[cfg(debug_assertions)]
fn work(n: usize, repeated: bool) -> Result<(), String> {
    let fixture = Fixture::new("first");
    let opts = options(MODES[0]);
    let (mut worker, answers) = worker(&fixture, opts.clone())?;
    let start = Instant::now();
    for key in 1..=n as u64 {
        let asked = Asked {
            key,
            source: "compute".into(),
            args: Value::list(vec![Value::str("first")]).to_bytes(),
        };
        worker.ask(asked.clone()).unwrap();
        let dispatched = if repeated && key == 1 {
            worker.ask(asked).unwrap();
            2
        } else {
            1
        };
        for _ in 0..dispatched {
            let Heard::Answered(answer) = answers.recv_timeout(Duration::from_secs(5)).unwrap()
            else {
                panic!("carrier ended");
            };
            assert_eq!(answer.key, key);
            assert_eq!(answer.reply, number(16.0));
        }
    }
    drop(worker);
    let actual = opts.counts.read();
    println!("{n} calls: {actual:?} in {:?}", start.elapsed());
    let bound = exact_engine_js_carrier::Work {
        threads: 1,
        joined: 1,
        bundles: 1,
        runtimes: 1,
        asked: n,
        invoked: n,
        answered: n,
        dropped: 0,
    };
    if actual != bound {
        return Err(format!(
            "one ask, invocation and reply per call: {actual:?}"
        ));
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn carrier_work_is_one_invocation_per_ask() {
    for n in [2, 16] {
        work(n, false).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_worker_repeats_a_call() {
    for n in [2, 16] {
        let why = work(n, true).unwrap_err();
        let excess = n + 1;
        assert!(
            why.ends_with(&format!(
                "asked: {excess}, invoked: {excess}, answered: {excess} }}"
            )),
            "{why}"
        );
        println!("{why}");
    }
}
