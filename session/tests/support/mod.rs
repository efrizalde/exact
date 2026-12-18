//! What the session's tests share: the notes app, a session in a scratch directory, and a
//! carrier between client and session that each seed mutates.
#![allow(dead_code)]

pub mod walk;

use exact_core_engine::CoreEngine;
use exact_engine_api::{
    Answered, CapabilityInfo, Engine, Event, Question, Refusal, Reply, Revision, TestClock, Ticket,
    Turn, Verdict, Work,
};
use exact_session::api::{Answer, Op};
use exact_session::client::Client;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub fn app() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/notes")
}

pub fn core_engine() -> exact_core_engine::CoreEngine {
    exact_session::core_engine(&app()).expect("the notes app compiles")
}

pub fn print(report: &exact_engine_slice::Report) {
    for (i, o) in report.0.iter().enumerate() {
        println!("{:>2} {:<5} {} {:?}", i + 1, o.holds, o.name, o.failed);
    }
}

/// A directory under /tmp, short enough for a socket's path; every session started in
/// it is closed, and it is removed, on drop.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        let dir = PathBuf::from(format!("/tmp/exs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    /// Start a session for the notes app in `<scratch>/<name>`.
    pub fn start(&self, name: &str) -> PathBuf {
        let dir = self.0.join(name);
        self.start_with(name, exact_session::core_engine_for(&app(), &dir))
    }

    /// Start a session in `<scratch>/<name>` whose engine `make` builds.
    pub fn start_with<
        E: exact_session::Carries + exact_session::Resolved + exact_session::Provenance + 'static,
    >(
        &self,
        name: &str,
        make: impl Fn() -> Result<E, String> + Send + 'static,
    ) -> PathBuf {
        let dir = self.0.join(name);
        let started = exact_session::start(&dir, make);
        assert!(matches!(started, Ok(exact_session::Started::New(_))));
        dir
    }

    pub fn session(&self) -> Client {
        Client::connect(&self.start("s")).unwrap()
    }

    /// A client whose requests reach the session through a carrier `seed` mutates.
    pub fn through(&self, seed: Seed) -> Client {
        let front = self.0.join("front");
        proxy(&front, &self.start("s"), seed);
        Client::connect(&front).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fn close_owned(dir: &Path) {
            let socket = exact_session::socket(dir);
            let _ = exact_session::close(dir);
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if entry.path().is_dir() {
                    close_owned(&entry.path());
                }
            }
            // A proxy owns its socket name even though it forwards close upstream.
            let _ = std::fs::remove_file(socket);
        }
        close_owned(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Seed {
    /// An arrival dispatches its page handler a second time.
    ScrollTwice,
    /// Clock callbacks are dispatched late before early, before their deadlines.
    ClockOutOfOrder,
    /// A reopen resets the scroll offset and edge latch instead of restoring them.
    OmitsReplayedScroll,
    /// Two posts in a row reach the session second first; the first is acknowledged early.
    Reorders,
    /// Each reply's checkpoint names one turn more than it holds.
    NamesTheWrongTurn,
    /// A reopen replays to the checkpoint before the one asked, and says it reached it.
    ReopensOneShort,
    /// A second client restores and reissues work while `answer` holds the first capability.
    RestoreBeforeAnswer,
    LegacyOwnerBeforeAnswer,
    AnswersWithWrongReplyKind,
    /// Answered work stays in the outstanding list.
    KeepsAnswered,
    /// A wait that missed reports its condition held.
    WaitsFalsely,
    /// A second client waits for the walk to finish before the first gets its handle.
    FinishVerifyBeforeReply,
    /// Back's turn reports no cancelled request.
    DropsCancelled,
    /// An open, once a request has been listed, reports that request released again.
    ReleasesOnOpen,
    /// A token edit's reply, on the engine or a host, names the checkpoint before it.
    EditKeepsCheckpoint,
    /// A token edit aimed at a host is made on the engine.
    EditsTheEngine,
    /// A reopen leaves the design file as it was before the reopen.
    ReplaysCurrentFile,
    /// A record aimed at `ios` reaches `web`.
    ReachesAnother,
    /// Every host's checkpoint counts the events of every host: one journal for all.
    SharesJournal,
    /// A wait aimed at a host is evaluated over the engine.
    WaitsOnEngine,
    /// A style read, on the engine or a host, answered with the value of the last token
    /// edit sent, accepted or not, in the form the read gives.
    AnswersLastEdit,
    /// A close aimed at one host closes the session, and its answer names that host alone.
    ClosesSession,
    /// The carrier answers a close itself, naming no host, and the session runs on.
    AnswersClose,
    /// Each turn `record` reads leaves out its first write.
    OmitsWrite,
    /// Each turn `record` reads reports its commit accepted.
    AcceptsRefused,
    /// `why <state path>` names the first turn that wrote the value the path holds now,
    /// as an answer read from current state would.
    WhyFromCurrentState,
    /// `why <node>` names the first turn of the record as the one that mounted it.
    MountsAtLaunch,
    /// `why <absent node>` names the enclosing condition that is true, not the one that is
    /// false.
    ExcludedByATrueCondition,
    /// A typed edit refused, on the engine or by a host, writes its edit to the source.
    WritesRefusedEdit,
    AcceptsRefusedHeldStyle,
    MovesHeldStyleReceipt,
    DropsHeldStyleSelection,
    /// Not a mutation: after each reply, until one to a request that runs a turn, a
    /// second client reads what `title` shows, and the carrier keeps it.
    ReadsTitle,
}

/// What the carrier remembers across connections, as one CLI run after another needs.
#[derive(Default)]
pub struct Memory {
    checkpoints: Vec<String>,
    answered: Vec<Value>,
    listed: Vec<Value>,
    /// What the second client read, in order, and whether a turn has run since.
    pub read: Vec<Vec<String>>,
    ran: bool,
    /// The first request listed as outstanding.
    first: Option<Value>,
    /// The events sent to any host.
    hosted: u64,
    /// The value of the last token edit sent.
    edited: Option<String>,
}

/// What `title` shows, as a second client of the session at `to` reads it.
fn title(to: &Path) -> Vec<String> {
    let reader = Client::over(UnixStream::connect(to).unwrap()).unwrap();
    let test_id = "title".to_string();
    let Ok(Answer::Answered(Answered::Node(Some(node)))) =
        reader.call(Op::Sync(Question::Find { test_id }))
    else {
        return vec![];
    };
    match reader.call(Op::Sync(Question::Text { node })) {
        Ok(Answer::Answered(Answered::Texts(texts))) => texts,
        _ => vec![],
    }
}

/// The record since `checkpoint`, as a second client of the session at `to` reads it.
fn record_since(to: &Path, checkpoint: &str) -> Vec<exact_session::api::Recorded> {
    let reader = Client::over(UnixStream::connect(to).unwrap()).unwrap();
    let op = Op::Record(exact_session::api::Range::Since(Some(checkpoint.into())));
    match reader.call(op) {
        Ok(Answer::Record(turns)) => turns,
        _ => vec![],
    }
}

/// Listen at `front`'s socket and carry each line to the session at `to`, as `seed` says.
pub fn proxy(front: &Path, to: &Path, seed: Seed) -> Arc<Mutex<Memory>> {
    std::fs::create_dir_all(front).unwrap();
    // A previous run's proxy left its socket; nothing else binds this name.
    let _ = std::fs::remove_file(exact_session::socket(front));
    let listener = UnixListener::bind(exact_session::socket(front)).unwrap();
    let (to, memory) = (
        exact_session::socket(to),
        Arc::new(Mutex::new(Memory::default())),
    );
    let kept = memory.clone();
    let design = front
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("app.forma");
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let (to, memory, design) = (to.clone(), memory.clone(), design.clone());
            std::thread::spawn(move || {
                if let Ok(upstream) = UnixStream::connect(&to) {
                    relay(client, upstream, seed, &memory, (&to, &design));
                }
            });
        }
    });
    kept
}

fn line(from: &mut impl BufRead) -> Option<Value> {
    let mut text = String::new();
    from.read_line(&mut text).ok().filter(|n| *n > 0)?;
    serde_json::from_str(&text).ok()
}

fn put(to: &mut impl Write, value: &Value) -> Option<()> {
    writeln!(to, "{value}").ok()
}

fn relay(
    client: UnixStream,
    upstream: UnixStream,
    seed: Seed,
    memory_of: &Mutex<Memory>,
    (to, design): (&Path, &Path),
) {
    let (mut out, mut up) = (&client, &upstream);
    let (mut client, mut upstream) = (BufReader::new(&client), BufReader::new(&upstream));
    let (mut held, mut opened): (Option<Value>, bool) = (None, false);
    let mut carry = |request: &Value| -> Option<Value> {
        put(&mut up, request)?;
        line(&mut upstream)
    };
    while let Some(mut request) = line(&mut client) {
        let op = request["op"].clone();
        if seed == Seed::Reorders && op.get("post").is_some() {
            match held.take() {
                None => {
                    let early = json!({"seq": request["seq"], "checkpoint": "", "result": {"Ok": {"verdict": "Queued"}}});
                    held = Some(request);
                    put(&mut out, &early);
                }
                Some(first) => {
                    let reply = carry(&request);
                    carry(&first);
                    put(&mut out, &reply.unwrap_or_default());
                }
            }
            continue;
        }
        if let Some(first) = held.take() {
            carry(&first);
        }
        if seed == Seed::AnswersClose && op == json!("close") {
            let closed =
                json!({"seq": request["seq"], "checkpoint": "", "result": {"Ok": {"closed": []}}});
            put(&mut out, &closed);
            continue;
        }
        let mut memory = memory_of.lock().unwrap();
        let record = &op["host"]["record"];
        let token = op
            .get("edit_token")
            .or_else(|| op.get("edit_host_token"))
            .or_else(|| op["sync"].get("SetToken"))
            .or_else(|| record.get("set_token"));
        if let Some(value) = token.and_then(|edit| edit["value"].as_str()) {
            memory.edited = Some(value.to_string());
        }
        let asked = op.get("reopen").and_then(Value::as_str).map(String::from);
        if let (Seed::ReopensOneShort, Some(asked)) = (seed, &asked) {
            let at = memory.checkpoints.iter().position(|c| c == asked);
            if let Some(before) = at.and_then(|i| i.checked_sub(1)) {
                request["op"]["reopen"] = json!(memory.checkpoints[before]);
            }
        }
        match seed {
            Seed::ReachesAnother if op["start_open"]["host"] == "ios" => {
                request["op"]["start_open"]["host"] = json!("web")
            }
            Seed::ReachesAnother if op["host"]["host"] == "ios" => {
                request["op"]["host"]["host"] = json!("web")
            }
            Seed::WaitsOnEngine => {
                let wait = request["op"].get_mut("wait").and_then(Value::as_object_mut);
                drop(wait.map(|w| w.remove("host")))
            }
            Seed::ClosesSession if op["host"]["record"] == "close" => {
                request["op"] = json!("close")
            }
            Seed::EditsTheEngine
                if record.get("set_token").is_some() || op.get("edit_host_token").is_some() =>
            {
                let edit = token.expect("a hosted token edit");
                let (name, value) = (edit["name"].clone(), edit["value"].clone());
                request["op"] = json!({"sync": {"SetToken": {"name": name, "value": value}}});
            }
            _ => {}
        }
        let answer = ["answer", "answer_report"]
            .into_iter()
            .find(|key| op.get(key).is_some());
        if let Some(ticket) = answer.map(|key| op[key]["capability"]["ticket"].clone()) {
            memory.answered.push(ticket);
        }
        opened |= op.get("open").is_some();
        let file = std::fs::read(design).unwrap_or_default();
        // A wait may be in flight here while another connection answers.
        drop(memory);
        let inject = |op| {
            Client::over(UnixStream::connect(to).unwrap())
                .unwrap()
                .call(op)
                .ok()
        };
        let target = |id: &str| match inject(Op::Sync(Question::Find { test_id: id.into() })) {
            Some(Answer::Answered(Answered::Node(Some(node)))) => Some(node),
            _ => None,
        };
        if let (Seed::LegacyOwnerBeforeAnswer, Some(key)) = (seed, answer) {
            let first = !std::mem::replace(&mut memory_of.lock().unwrap().ran, true);
            if first {
                let capability = &mut request["op"][key]["capability"];
                capability["owner"] = json!(0);
                capability["generation"] = json!(1);
            }
        }
        if seed == Seed::AnswersWithWrongReplyKind
            && answer == Some("answer_report")
            && request["op"]["answer_report"]["capability"]["ticket"] == 3
        {
            request["op"]["answer_report"]["reply"] = json!({"Called":{"Ok":[]}});
        }
        if seed == Seed::RestoreBeforeAnswer && answer.is_some() {
            let checkpoint = {
                let mut memory = memory_of.lock().unwrap();
                let first = !std::mem::replace(&mut memory.ran, true);
                first.then(|| memory.checkpoints[0].clone())
            };
            if let Some(checkpoint) = checkpoint {
                assert!(matches!(
                    inject(Op::Reopen(checkpoint)),
                    Some(Answer::Url(_))
                ));
                assert!(matches!(
                    inject(Op::Open("/".into())),
                    Some(Answer::Opened(Ok(_)))
                ));
            }
        }
        if seed == Seed::ScrollTwice && op["input"].get("Scroll").is_some() {
            if let Some(node) = target("more") {
                inject(Op::Input(Event::Press { node }));
            }
        }
        let Some(mut reply) = carry(&request) else {
            return;
        };
        if seed == Seed::FinishVerifyBeforeReply && op.get("start_verify").is_some() {
            let handle = reply["result"]["Ok"]["handle"]["handle"].as_str().unwrap();
            let done = inject(Op::WaitHandle {
                handle: handle.into(),
                within_ms: 60_000,
            });
            assert!(matches!(done, Some(Answer::OpenDone(_))));
        }
        if seed == Seed::ClockOutOfOrder && op["input"].get("Clock").is_some() {
            for id in ["late", "early"] {
                if let Some(node) = target(id) {
                    inject(Op::Input(Event::Press { node }));
                }
            }
        }
        if seed == Seed::OmitsReplayedScroll && op.get("reopen").is_some() {
            if let Some(node) = target("products") {
                inject(Op::Input(Event::Scroll {
                    node,
                    motion: exact_engine_api::ScrollMotion::Start,
                    position: None,
                }));
            }
        }
        let mut memory = memory_of.lock().unwrap();
        let checkpoint = reply["checkpoint"].as_str().unwrap_or("").to_string();
        if !checkpoint.is_empty() && memory.checkpoints.last() != Some(&checkpoint) {
            memory.checkpoints.push(checkpoint.clone());
        }
        let event = ["open", "press", "type", "reply"]
            .iter()
            .any(|k| record.get(k).is_some());
        memory.hosted += (event || record == "back" || op.get("start_open").is_some()) as u64;
        match seed {
            Seed::SharesJournal if op.get("wait_handle").is_some() => {
                let result = &mut reply["result"]["Ok"]["open_done"]["result"];
                if let Some(checkpoint) = result["checkpoint"].as_str() {
                    if let Some((_, digest)) = checkpoint.split_once('.') {
                        result["checkpoint"] = json!(format!("{}.{digest}", memory.hosted));
                    }
                }
            }
            Seed::SharesJournal if op.get("host").is_some() => {
                if let Some((_, digest)) = checkpoint.split_once('.') {
                    reply["checkpoint"] = json!(format!("{}.{digest}", memory.hosted));
                }
            }
            Seed::NamesTheWrongTurn => {
                if let Some((turns, digest)) = checkpoint.split_once('.') {
                    let turns: u64 = turns.parse().unwrap();
                    reply["checkpoint"] = json!(format!("{}.{digest}", turns + 1));
                }
            }
            Seed::ReopensOneShort if asked.is_some() => {
                reply["checkpoint"] = json!(asked);
            }
            Seed::KeepsAnswered if op == json!("outstanding") => {
                let listed = reply["result"]["Ok"]["work"].as_array().cloned();
                let mut listed = listed.unwrap_or_default();
                for item in &memory.listed {
                    let ticket = &item["capability"]["ticket"];
                    let gone = !listed.iter().any(|l| &l["capability"]["ticket"] == ticket);
                    if gone && memory.answered.contains(ticket) {
                        listed.push(item.clone());
                    }
                }
                memory.listed.extend(listed.iter().cloned());
                reply["result"]["Ok"]["work"] = json!(listed);
            }
            Seed::DropsCancelled if op.get("turns").is_some() => {
                for turn in reply["result"]["Ok"]["turns"]
                    .as_array_mut()
                    .into_iter()
                    .flatten()
                {
                    turn["cancelled"] = json!([]);
                }
            }
            Seed::ReleasesOnOpen if op == json!("outstanding") => {
                let listed = reply["result"]["Ok"]["work"].as_array_mut().unwrap();
                match (&memory.first, opened) {
                    (None, _) => memory.first = listed.first().cloned(),
                    (Some(first), true) => listed.push(first.clone()),
                    _ => {}
                }
            }
            Seed::ReleasesOnOpen if opened && op.get("turns").is_some() => {
                let first = memory
                    .first
                    .as_ref()
                    .map(|w| w["capability"]["ticket"].clone());
                let turns = reply["result"]["Ok"]["turns"].as_array_mut().unwrap();
                if let (Some(ticket), Some(turn)) = (first, turns.last_mut()) {
                    turn["released"].as_array_mut().unwrap().push(ticket);
                }
            }
            Seed::EditKeepsCheckpoint if token.is_some() => {
                let n = memory.checkpoints.len();
                reply["checkpoint"] = json!(memory.checkpoints[n.saturating_sub(2)]);
            }
            Seed::AnswersLastEdit if memory.edited.is_some() => {
                let read = match () {
                    _ if op.get("style_trace").is_some() => {
                        Some(&mut reply["result"]["Ok"]["style_trace"]["Ok"][0]["value"])
                    }
                    _ if record.get("style_trace").is_some() => Some(
                        &mut reply["result"]["Ok"]["host"]["result"]["Ok"]["style_trace"][0]
                            ["value"],
                    ),
                    _ if op.get("style").is_some() => {
                        Some(&mut reply["result"]["Ok"]["style"]["Ok"])
                    }
                    _ if record.get("style").is_some() => {
                        Some(&mut reply["result"]["Ok"]["host"]["result"]["Ok"]["style"])
                    }
                    _ => None,
                };
                if let Some(read) = read.filter(|r| r.is_string()) {
                    *read = json!(format!("{}ff", memory.edited.as_deref().unwrap_or("")));
                }
            }
            Seed::ClosesSession if op["host"]["record"] == "close" => {
                let host = &op["host"]["host"];
                let closed = reply["result"]["Ok"]["closed"].as_array_mut();
                closed.into_iter().for_each(|c| c.retain(|e| &e[0] == host));
            }
            Seed::ReplaysCurrentFile if asked.is_some() => {
                std::fs::write(design, &file).unwrap();
            }
            Seed::WritesRefusedEdit
                if reply["result"]["Ok"]["style_set"].get("Err").is_some()
                    || reply["result"]["Ok"]["style_edited"].get("Err").is_some()
                    || (record.get("set_style").is_some()
                        && reply["result"]["Ok"]["host"]["result"].get("Err").is_some()) =>
            {
                let source = design.with_file_name("app.contract");
                let text = std::fs::read_to_string(&source).unwrap();
                let edited = text.replace("gap=8 testId=", "gap=16 testId=");
                std::fs::write(source, edited).unwrap();
            }
            Seed::AcceptsRefusedHeldStyle
                if op.get("edit_style").is_some()
                    && op["edit_style"]["test_id"].is_null()
                    && reply["result"]["Ok"]["style_edited"]["Err"].is_object() =>
            {
                reply["result"]["Ok"]["style_edited"] = json!({"Ok": {
                    "diff": [],
                    "edit": "engine-1",
                    "place": {"file": "app.contract", "start": 0, "end": 0, "was": ""}
                }});
            }
            Seed::MovesHeldStyleReceipt
                if op.get("edit_style").is_some()
                    && op["edit_style"]["test_id"].is_null()
                    && reply["result"]["Ok"]["style_edited"]["Ok"].is_object() =>
            {
                let place = &mut reply["result"]["Ok"]["style_edited"]["Ok"]["place"];
                let value = op["edit_style"]["value"].as_str().unwrap();
                place["end"] = json!(place["start"].as_u64().unwrap() + value.len() as u64);
                place["was"] = json!(value);
            }
            Seed::DropsHeldStyleSelection if op.get("show").is_some() => {
                if let Some(shown) = reply["result"]["Ok"]["shown"]["Ok"].as_array_mut() {
                    shown[1] = json!({"reason": "unselected"});
                }
            }
            Seed::OmitsWrite | Seed::AcceptsRefused if op.get("record").is_some() => {
                let turns = reply["result"]["Ok"]["record"].as_array_mut();
                for turn in turns.into_iter().flatten() {
                    match seed {
                        Seed::OmitsWrite => drop(turn["writes"].as_array_mut().map(|w| {
                            if !w.is_empty() {
                                w.remove(0);
                            }
                        })),
                        _ => turn["commit"] = json!("accepted"),
                    }
                }
            }
            Seed::WhyFromCurrentState if op.get("why").is_some() => {
                let (path, why) = (op["why"].clone(), &mut reply["result"]["Ok"]["why"]["Ok"]);
                let now = why["state"]["written"][1]["new"].clone();
                let turns = json!(record_since(to, &memory.checkpoints[0]));
                let first = turns.as_array().into_iter().flatten().find_map(|t| {
                    let w = t["writes"].as_array()?.iter().find(|w| w["path"] == path)?;
                    (w["new"] == now).then(|| (t.clone(), w.clone()))
                });
                if let Some((turn, write)) = first {
                    let cited = json!({"turn": turn["turn"], "checkpoint": turn["checkpoint"], "input": turn["input"]});
                    why["state"]["written"] = json!([cited, write]);
                }
            }
            Seed::MountsAtLaunch if op.get("why").is_some() => {
                let why = reply.pointer_mut("/result/Ok/why/Ok/node");
                if let Some(why) = why {
                    let turns = json!(record_since(to, &memory.checkpoints[0]));
                    let first = &turns[0];
                    why["mounted"] = json!({"turn": first["turn"], "checkpoint": first["checkpoint"], "input": first["input"]});
                    why["handler"] = first["handler"].clone();
                }
            }
            Seed::ExcludedByATrueCondition if op.get("why").is_some() => {
                let why = reply.pointer_mut("/result/Ok/why/Ok/absent/declarations");
                for d in why.and_then(Value::as_array_mut).into_iter().flatten() {
                    d["at"] = json!("app.contract:47:9");
                }
            }
            Seed::WaitsFalsely
                if op.get("wait").is_some() && reply["result"]["Err"].is_object() =>
            {
                reply["result"] = json!({"Ok": {"held": "[]"}});
            }
            Seed::ReadsTitle if !memory.ran => {
                memory.ran = op == json!("run") || op.get("input").is_some();
                if !memory.ran {
                    memory.read.push(title(to));
                }
            }
            _ => {}
        }
        if put(&mut out, &reply).is_none() {
            return;
        }
    }
}

/// The JSON Schema subset the operation table's schemas use, checked as the CLI's tests do.
#[path = "../../../cli/tests/support/mod.rs"]
mod schema;

/// The built `exact`, with the `exact-session` it starts.
fn prepared() -> &'static (PathBuf, Value) {
    static BUILT: std::sync::OnceLock<(PathBuf, Value)> = std::sync::OnceLock::new();
    BUILT.get_or_init(|| {
        if std::env::var_os("EXACT_SESSION_TEST_PREBUILT").is_none() {
            let built = std::process::Command::new(env!("CARGO"))
                .args(["build", "--quiet", "-p", "exact-cli", "--bins"])
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .status()
                .expect("cargo runs");
            assert!(built.success(), "`cargo build -p exact-cli --bins` failed");
        }
        let deps = std::env::current_exe().expect("the test's own path");
        let dir = deps.parent().unwrap();
        let profile = if dir.ends_with("out")
            && dir.ancestors().nth(3).is_some_and(|p| p.ends_with("build"))
        {
            dir.ancestors().nth(4).unwrap()
        } else {
            dir.parent().unwrap()
        };
        let dir = profile.join(format!("session-cli-{}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
        snapshot(profile, &dir);
        let rows = std::process::Command::new(dir.join("exact"))
            .args(["ops", "--json"])
            .output()
            .expect("the prepared CLI lists operations");
        assert!(rows.status.success(), "exact ops --json failed");
        let rows: Value = serde_json::from_slice(&rows.stdout).unwrap();
        assert!(
            rows["result"]["operations"].is_array(),
            "exact ops lists operation schemas"
        );
        let exact = dir.join("exact");
        (exact, rows)
    })
}

/// The immutable prepared binary; schemas come from that same executable once.
pub fn exact_binary() -> PathBuf {
    prepared().0.clone()
}

/// Immutable names for this harness: another Cargo link cannot remove a running CLI's path.
pub fn snapshot(profile: &Path, dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    {
        let name = "exact";
        std::fs::hard_link(profile.join(name), dir.join(name)).unwrap_or_else(|e| {
            panic!("snapshot {name}: {e}; prepare cargo build -p exact-cli --bins")
        });
    }
}

/// `exact <words> --json` in `dir`, one process, as a person runs it: its envelope, with
/// every violation of its verb's output schema as a failure.
pub fn exact(dir: &Path, words: &[&str]) -> Result<Value, String> {
    let output = std::process::Command::new(exact_binary())
        .args(words)
        .arg("--json")
        .current_dir(dir)
        .output()
        .map_err(|e| e.to_string())?;
    let envelope: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("`exact {}` printed no envelope: {e}", words.join(" ")))?;
    if let Some(verb) = envelope["verb"].as_str() {
        let rows = &prepared().1;
        let row = rows["result"]["operations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["verb"] == verb)
            .unwrap_or_else(|| panic!("no operation schema for {verb}"));
        let schema = &row["output_schema"];
        let broken = schema::validate(schema, &envelope);
        if !broken.is_empty() {
            return Err(format!(
                "`exact {}` breaks its schema: {broken:?}",
                words.join(" ")
            ));
        }
    }
    Ok(envelope)
}

/// A copy of the notes app in a scratch directory, without any session state.
pub fn copy_app(to: &Path) {
    copy(&app(), to);
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (name, path) = (entry.file_name(), entry.path());
        if name == ".exact" {
            continue;
        }
        match path.is_dir() {
            true => copy(&path, &to.join(name)),
            false => drop(std::fs::copy(&path, to.join(name)).unwrap()),
        }
    }
}

/// The engine for the notes app, except that it publishes `revision` at its first
/// take and fails, by panicking, when asked for the test id `fail`.
pub struct Stub(pub CoreEngine, pub Option<Revision>);

impl Stub {
    pub fn new(revision: Option<Revision>) -> Result<Stub, String> {
        Ok(Stub(exact_session::core_engine(&app())?, revision))
    }
}

/// A revision no interim engine publishes: one node, two bytes of text.
pub fn revision() -> Revision {
    let header = exact_scene::Header {
        session: 9,
        revision: 7,
        whole: 1,
        roots: 1,
        ..Default::default()
    };
    let node = exact_scene::Node {
        node: 3,
        width: 13.0,
        ..Default::default()
    };
    let text = exact_scene::Text {
        node: 3,
        text_count: 2,
        ..Default::default()
    };
    Revision {
        header,
        children: vec![3],
        nodes: vec![node],
        texts: vec![text],
        utf8: b"hi".to_vec(),
        ..Default::default()
    }
}

impl exact_session::Carries for Stub {
    fn test_clock(&mut self, step: TestClock) -> Result<Option<TestClock>, String> {
        self.0.test_clock(step)
    }

    fn dispatch_type(
        &mut self,
        _: &str,
        _: String,
    ) -> Result<Option<bool>, exact_engine_api::Verdict> {
        Err(exact_engine_api::Verdict::Ended)
    }

    fn replay_event(
        &mut self,
        event: Event,
        arrival: Option<exact_engine_api::Arrival>,
        admitted_observation: bool,
    ) -> Verdict {
        self.0
            .replay_journal_event(event, arrival, admitted_observation)
    }

    fn replay_clock_step(&mut self, firing: &exact_engine_api::ClockFiring) -> Verdict {
        self.0.replay_clock_step(firing)
    }

    fn finish_journal_replay(&mut self) -> bool {
        self.0.finish_journal_replay()
    }

    fn take_calls(&mut self) -> Vec<exact_engine_api::Call<Self::Capability>> {
        vec![]
    }

    fn deliver_recorded(
        &mut self,
        capability: &Self::Capability,
        reply: Reply,
        admitted: impl FnOnce(&Reply),
    ) -> Result<Verdict, Verdict> {
        self.0.deliver_recorded(capability, reply, admitted)
    }
}

impl exact_session::Resolved for Stub {
    fn style_trace(
        &mut self,
        node: u32,
        property: &str,
    ) -> Result<exact_style_api::StyleTrace, String> {
        exact_session::Resolved::style_trace(&mut self.0, node, property)
    }
    fn state(&self, paths: &[String]) -> Result<Vec<String>, String> {
        self.0.state(paths)
    }
    fn state_schema(&self) -> Result<String, String> {
        self.0.state_schema()
    }
    fn screen(&self) -> Result<Vec<String>, String> {
        self.0.screen()
    }

    fn resolved(&self) -> Result<Option<exact_scene::Tables>, String> {
        self.0.walk()
    }
}

impl exact_session::Provenance for Stub {
    fn detail(&self, turn: u64) -> Option<exact_core_engine::Detail> {
        self.0.detail(turn).cloned()
    }
    fn declared(&self, kind: exact_core_engine::Declaration, name: &str) -> Option<String> {
        exact_session::Provenance::declared(&self.0, kind, name)
    }
    fn place(&self, source: exact_engine_api::Source) -> Option<String> {
        exact_session::Provenance::place(&self.0, source)
    }
    fn mounted(&self, sites: &[u64]) -> Vec<exact_engine_api::Mounted> {
        self.0.mounted(sites)
    }
    fn mounted_at(
        &self,
        at: &exact_session_host::SourcePosition,
    ) -> Option<exact_session_host::Located> {
        exact_session::Provenance::mounted_at(&self.0, at)
    }
    fn enclosing_callers(&self, use_id: u32) -> Option<Vec<exact_session_host::selection::Place>> {
        exact_session::Provenance::enclosing_callers(&self.0, use_id)
    }
    fn development_locations(&self) -> Option<exact_session::DevelopmentLocations<'_>> {
        None
    }
    fn plain_mounts(&self) -> Option<Vec<(u64, Vec<String>)>> {
        None
    }
    fn scene(&self) -> Vec<exact_engine_api::Mounted> {
        self.0.scene()
    }
    fn selection_scene(&self) -> Vec<exact_core_engine::SelectionMount> {
        self.0.selection_scene()
    }
    fn located(&mut self, kind: u8, id: u64) -> Option<String> {
        self.0.located(kind, id).map(|p| p.to_string())
    }
    fn excluded(&self, test_id: &str) -> Option<Vec<exact_core_engine::Exclusion>> {
        self.0.excluded(test_id)
    }
}

impl Engine for Stub {
    type Capability = <CoreEngine as Engine>::Capability;
    fn info(capability: &Self::Capability) -> CapabilityInfo {
        <CoreEngine as Engine>::info(capability)
    }
    fn post(&mut self, event: Event) -> Verdict {
        self.0.post(event)
    }
    fn run(&mut self) -> Verdict {
        self.0.run()
    }
    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        let fail = Question::Find {
            test_id: "fail".into(),
        };
        assert!(question != fail, "the engine fails, as asked");
        self.0.sync(question)
    }
    fn deliver(&mut self, capability: &Self::Capability, reply: Reply) -> Verdict {
        self.0.deliver(capability, reply)
    }
    fn take_work(&mut self) -> Vec<Work<Self::Capability>> {
        self.0.take_work()
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        self.0.take_cancelled()
    }
    fn resize(&mut self, viewport: exact_engine_api::Viewport) -> Verdict {
        self.0.resize(viewport)
    }
    fn refuse(&mut self, shown: exact_engine_api::Acknowledgement) -> Verdict {
        self.0.refuse(shown)
    }
    fn acknowledge(&mut self, shown: exact_engine_api::Acknowledgement) -> Verdict {
        self.0.acknowledge(shown)
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        Ok(self.1.take())
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        self.0.open(url)
    }
    fn url(&self) -> String {
        self.0.url()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        self.0.turns(from)
    }
}

/// The notes app's list, as its server would answer.
pub fn list() -> Reply {
    let body = std::fs::read(app().join("data/notes.json")).unwrap();
    let headers = vec![];
    Reply::Response {
        status: 200,
        headers,
        body,
    }
}

/// Each host walk owns its process's descriptor table, even when the harness runs in parallel.
pub fn isolated() -> bool {
    let thread = std::thread::current();
    let name = thread.name().expect("a named test");
    if std::env::var("EXACT_SESSION_CASE").ok().as_deref() == Some(name) {
        return true;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env("EXACT_SESSION_CASE", name)
        .output()
        .unwrap();
    print!("{}", String::from_utf8_lossy(&output.stdout));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}
