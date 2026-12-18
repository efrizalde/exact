//! The operations of `exact` that reach a session, one handler per row of the operation
//! table. Each runs in its own process: it attaches to the session of the app in the
//! current directory, makes its requests, and reports the checkpoint it left.
// A refusal is the one record a command returns, built once per process.
#![allow(clippy::result_large_err)]

use crate::api::{self, Answer, Code, Op, Range, Refused, Until};
use crate::client::Client;
use exact_diag::{ids, Applicability, Diagnostic, Fix, Id};
use exact_engine_api::{
    Answered, CapabilityInfo, Cause, Event, Question, Reply, Ticket, Verdict, Work,
};
use exact_op::{Outcome, Request};
use exact_session_host::{Answered as Hosted, Record, StyleChange, Through};
use serde_json::{json, Value};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[path = "lookup.rs"]
mod lookup;
pub use lookup::{lookup, provenance};
mod selection;
pub use selection::{deselect, select};

type Done = Result<Outcome, Diagnostic>;

/// Attach to the app's session and act; any refusal is the outcome's one finding.
fn run(request: &Request, act: impl FnOnce(&Request, &Client) -> Done) -> Outcome {
    let attached = app(request).and_then(|app| attach(&app));
    acted(attached, |client| act(request, client))
}

/// A refusal once a session answered carries the checkpoint it stands at.
fn acted(client: Result<Client, Diagnostic>, act: impl FnOnce(&Client) -> Done) -> Outcome {
    let client = match client {
        Ok(client) => client,
        Err(refused) => return Outcome::refused(vec![refused]),
    };
    act(&client).unwrap_or_else(|refused| Outcome {
        result: json!({ "checkpoint": client.checkpoint() }),
        ..Outcome::refused(vec![refused])
    })
}

fn record(id: Id, message: impl Into<String>, fix: Fix) -> Diagnostic {
    Diagnostic::new(id, message).lost("Nothing ran.").fix(fix)
}

fn explained(id: Id, message: impl Into<String>) -> Diagnostic {
    let title = format!("Read the rule for {}", id.name);
    let fix = Fix::command(title, Applicability::None, ["exact", "explain", id.name]);
    record(id, message, fix)
}

fn app(request: &Request) -> Result<PathBuf, Diagnostic> {
    let found = request.cwd.join("app.contract").is_file();
    let message = "no app.contract in the current directory";
    let missing = || explained(ids::SESSION_NO_APP, message).expected("an app directory");
    found.then(|| request.cwd.clone()).ok_or_else(missing)
}

/// Runs an authored Contract test in its own hostless session.
pub fn authored_test(request: &Request) -> Outcome {
    run_tests(request, None)
}

/// The CLI owns the TypeScript toolchain. Device session libraries never link it.
pub type AppBuilder = fn(&Path, &str, &[String]) -> Result<Vec<u8>, String>;

pub fn test_with_builder(request: &Request, build: AppBuilder) -> Outcome {
    run_tests(request, Some(build))
}

fn run_tests(request: &Request, build: Option<AppBuilder>) -> Outcome {
    let raw_target = request.target.as_deref().unwrap_or("app.test.contract");
    let raw_path = request.cwd.join(raw_target);
    let (file, path) = if raw_path.is_dir() {
        let joined = raw_path.join("app.test.contract");
        (
            format!("{}/app.test.contract", raw_target.trim_end_matches('/')),
            joined,
        )
    } else {
        (raw_target.to_string(), raw_path)
    };
    let refused = |why: String| {
        let refusal = explained(ids::SESSION_REFUSED, format!("{file}: {why}"));
        Outcome::refused(vec![refusal])
    };
    let text = std::fs::read_to_string(&path).map_err(|error| error.to_string());
    // The file is read and classified before any app is looked for, so a
    // named file that is missing, does not parse or has a root that takes
    // props is refused for itself, app or none. A file that declares a
    // component is run standalone: its first component is the root, and
    // the session compiles the file itself.
    let root = match &text {
        Ok(text) => contract::standalone_root(text).map_err(|error| error.to_string()),
        Err(why) if request.target.is_some() => Err(why.clone()),
        Err(_) => Ok(None),
    };
    let root = match root {
        Ok(root) => root,
        Err(why) => return refused(why),
    };
    let app = match &root {
        Some(_) => path,
        None => {
            let parent_app = path
                .parent()
                .filter(|dir| dir.join("app.contract").is_file())
                .map(Path::to_path_buf);
            match parent_app.ok_or(()).or_else(|_| app(request)) {
                Ok(app) => app,
                Err(refusal) => return Outcome::refused(vec![refusal]),
            }
        }
    };
    let mode = crate::test_driver::CompileMode::Authored;
    let tests = text.and_then(|text| {
        if let Some(root) = root {
            crate::test_driver::standalone(&root, &mode.engine(&app)?)?;
        }
        crate::test_driver::parse(&app, &text, mode)
    });
    let tests = match tests {
        Ok(tests) if tests.is_empty() => return refused("declare at least one test".into()),
        Ok(tests) => tests,
        Err(why) => return refused(why),
    };
    let shared = tests.len() > 1 || tests.iter().any(crate::test_driver::reloads);
    let suite = crate::startup::SuitePlan::new(shared, build);
    let mut rows = Vec::with_capacity(tests.len());
    let mut failed = 0;
    let mut unknown = 0;
    let mut findings = Vec::new();
    let read = |client: &mut Client, result| {
        let Answer::Record(record) = client
            .call(Op::Record(Range::Since(None)))
            .map_err(|r| r.message)?
        else {
            return Err("the session did not return the test record".into());
        };
        let inputs: Vec<_> = record
            .into_iter()
            .map(|turn| turn.input.to_string())
            .collect();
        Ok((result, inputs, client.checkpoint()))
    };
    let carrier = crate::built_carrier();
    for test in tests {
        if let Some(reason) = crate::test_driver::host_requirement(&test) {
            unknown += 1;
            findings.push(explained(
                ids::VERIFY_INCOMPLETE,
                format!("{}: {reason}", test.name),
            ));
            rows.push(json!({
                "name": test.name, "unknown": reason, "failures": [], "injected": [],
                "carrier_asks": 0, "inputs": [], "checkpoint": null,
            }));
            continue;
        }
        let result =
            crate::test_driver::run_case(&app, carrier.clone(), &test, mode, Some(&suite), read);
        let (mut result, inputs, checkpoint, said) = match result {
            Ok(((result, inputs, checkpoint), said)) => (result, inputs, Some(checkpoint), said),
            Err(why) => {
                let mut refused = crate::test_driver::TestResult::default();
                refused.failures.push(why);
                (refused, vec![], None, vec![])
            }
        };
        let hits: Vec<_> = result
            .hits
            .into_iter()
            .map(|hit| json!({"ticket": hit.work.capability.ticket, "reply": hit.reply}))
            .collect();
        result.failures.append(&mut result.assertions);
        failed += usize::from(!result.failures.is_empty());
        // What the session's end said that fails nothing: beside the test's row, and a
        // warning.
        for sentence in &said {
            let mut finding = explained(ids::SESSION_REFUSED, format!("{}: {sentence}", test.name));
            finding.severity = exact_diag::Severity::Warning;
            findings.push(finding);
        }
        for why in &result.failures {
            findings.push(explained(
                ids::VERIFY_FALSE,
                format!("{}: {why}", test.name),
            ));
        }
        let mut row = json!({
            "name": test.name, "failures": result.failures, "injected": hits,
            "carrier_asks": result.carrier_asks, "inputs": inputs, "checkpoint": checkpoint,
        });
        if !said.is_empty() {
            row["closed"] = json!(said);
        }
        rows.push(row);
    }
    let mut summary = format!("{} tests, {failed} failed", rows.len());
    if unknown > 0 {
        summary.push_str(&format!(", {unknown} unknown"));
    }
    let mut result = Outcome::new(json!({ "tests": rows }), summary);
    result.findings = findings;
    result
}

fn attach(app: &Path) -> Result<Client, Diagnostic> {
    let dir = crate::default_dir(app).map_err(|e| internal(&e.to_string()))?;
    attached(Client::connect(&dir).map_err(|_| not_running())?)
}

/// A first request, so the client knows the checkpoint it starts from.
fn attached(client: Client) -> Result<Client, Diagnostic> {
    ask(&client, Op::Url, pick!(Answer::Url, u => u))?;
    Ok(client)
}

fn not_running() -> Diagnostic {
    let (title, argv) = ("Open the app's first URL", ["exact", "open", "/"]);
    let fix = Fix::command(title, Applicability::PossiblyWrong, argv);
    record(
        ids::SESSION_NOT_RUNNING,
        "no session runs for this app",
        fix,
    )
}

fn internal(message: &str) -> Diagnostic {
    let argv = ["exact", "version", "--json"];
    let fix = Fix::command("Report this defect", Applicability::None, argv);
    let message = format!("the session failed: {message}");
    record(ids::CLI_INTERNAL, message, fix)
}

fn refused(r: Refused) -> Diagnostic {
    let id = match r.code {
        Code::Closed => return not_running(),
        Code::Missed => ids::SESSION_WAIT_MISSED,
        Code::UnknownCheckpoint => ids::SESSION_UNKNOWN_CHECKPOINT,
        Code::NotReproduced => ids::SESSION_NOT_REPRODUCED,
        Code::Busy | Code::EditRefused => ids::SESSION_REFUSED,
        Code::NoHost => ids::CLI_HOST_UNSUPPORTED,
        Code::OutOfOrder | Code::Malformed => return internal(&r.message),
    };
    explained(id, r.message)
}

fn engine_refused(what: &str, verdict: Verdict) -> Diagnostic {
    let message = format!("{what}: the engine answered {verdict:?}");
    let d = explained(ids::SESSION_REFUSED, message);
    d.expected("Accepted").actual(verdict.fix())
}

fn reply_owner_refused(ticket: u64, host: Option<&str>) -> Diagnostic {
    let command = ["exact", "requests"].into_iter().chain(host);
    record(
        ids::SESSION_REFUSED,
        format!("answering {ticket}: the request's owner lease has changed"),
        Fix::command(
            "Discard the old reply. List the current request and answer its release.",
            Applicability::MachineApplicable,
            command,
        ),
    )
}

type Pick<T> = fn(Answer) -> Result<T, Answer>;

/// One request, and the one kind of answer it should give.
fn ask<T>(client: &Client, op: Op, pick: Pick<T>) -> Result<T, Diagnostic> {
    asked(client, None, op, pick)
}

/// [`ask`], for a request aimed at `host`: a refusal to hold it names it.
fn asked<T>(client: &Client, host: Option<&str>, op: Op, pick: Pick<T>) -> Result<T, Diagnostic> {
    let named = |d: Diagnostic| match host.filter(|_| d.id == ids::CLI_HOST_UNSUPPORTED.name) {
        Some(host) => d.host_fact(host, "the session holds no host by this name"),
        None => d,
    };
    let answer = client.call(op).map_err(|r| named(refused(r)))?;
    pick(answer).map_err(|other| internal(&format!("an answer of another kind: {other:?}")))
}

/// One record to the host the session holds by `host`; a refusal is the host's.
fn on(client: &Client, host: &str, record: Record) -> Result<Hosted, Diagnostic> {
    let op = host_op(host, record)?;
    hosted(client, host, op).map(|(answered, _)| answered)
}

fn host_op(host: &str, record: Record) -> Result<Op, Diagnostic> {
    Ok(Op::Host {
        host: host.into(),
        record: serde_json::to_value(record).map_err(|e| internal(&e.to_string()))?,
    })
}

struct HostEdit {
    diff: Vec<String>,
    design: String,
    edit: String,
    place: Option<crate::api::EditPlace>,
    undid: Option<String>,
}

fn hosted(client: &Client, host: &str, op: Op) -> Result<(Hosted, Option<HostEdit>), Diagnostic> {
    let (answer, edit) = asked(client, Some(host), op, |a| match a {
        Answer::Edited {
            diff,
            host,
            design,
            edit,
            place,
            undid,
        } => Ok((
            host,
            Some(HostEdit {
                diff,
                design,
                edit,
                place,
                undid,
            }),
        )),
        Answer::Host(answer) => Ok((answer, None)),
        other => Err(other),
    })?;
    let answer: exact_session_host::Answer =
        serde_json::from_value(answer).map_err(|e| internal(&e.to_string()))?;
    Ok((answer.result.map_err(|d| *d)?, edit))
}

fn other(answered: Hosted) -> Diagnostic {
    internal(&format!("the host answered another kind: {answered:?}"))
}

/// The requests outstanding on the request's host, or the engine.
fn listed(r: &Request, client: &Client) -> Result<Vec<Work<CapabilityInfo>>, Diagnostic> {
    r.host
        .map_or_else(|| outstanding(client), |h| host_requests(client, h))
}

fn host_requests(client: &Client, host: &str) -> Result<Vec<Work<CapabilityInfo>>, Diagnostic> {
    match on(client, host, Record::Requests)? {
        Hosted::Requests(work) => Ok(work),
        answered => Err(other(answered)),
    }
}

/// An open, input or reply on a host, and what the host released and cancelled since.
fn step(client: &Client, host: &str, record: Record) -> Done {
    let before: Vec<u64> = (host_requests(client, host)?.iter())
        .map(|w| w.capability.ticket)
        .collect();
    let mut position = None;
    let mut now_ms = None;
    let mut reply_refusal = None;
    let reply_ticket = match &record {
        Record::Reply { capability, .. } => Some(capability.ticket),
        _ => None,
    };
    let through = match on(client, host, record)? {
        Hosted::Scrolled {
            position: p,
            through,
        } => {
            position = Some(p);
            Some(through)
        }
        Hosted::Clocked { now_ms: now } => {
            now_ms = Some(now);
            None
        }
        Hosted::Input {
            verdict: Verdict::Accepted,
            through,
        } => Some(through),
        Hosted::Input { verdict, .. } => return Err(engine_refused("the input", verdict)),
        Hosted::Replied(Verdict::OwnerGone) if reply_ticket.is_some() => {
            return Err(reply_owner_refused(reply_ticket.unwrap(), Some(host)));
        }
        Hosted::Replied(v) if !v.delivered() => return Err(engine_refused("the answer", v)),
        Hosted::Replied(v @ (Verdict::CommitRefused | Verdict::ReplyRefused)) => {
            reply_refusal = Some((v, None));
            None
        }
        Hosted::ReplyCommitRefused { cause } => {
            reply_refusal = Some((Verdict::CommitRefused, Some(cause)));
            None
        }
        Hosted::ReplyRefused { cause } => {
            reply_refusal = Some((Verdict::ReplyRefused, Some(cause)));
            None
        }
        _ => None,
    };
    let after = host_requests(client, host)?;
    let new = |w: &&Work<CapabilityInfo>| !before.contains(&w.capability.ticket);
    let released: Vec<Value> = after.iter().filter(new).map(released).collect();
    let (Hosted::Cancelled(cancelled), Hosted::Url(url)) = (
        on(client, host, Record::Cancelled)?,
        on(client, host, Record::Url)?,
    ) else {
        return Err(internal("the host answered another kind"));
    };
    let mut done = settled(client, url, released, cancelled);
    if let Some((verdict, cause)) = reply_refusal {
        report_reply_refusal(&mut done, verdict, cause.as_deref());
    }
    if let Some(p) = position {
        done.result["position"] = json!(p);
    }
    if let Some(now) = now_ms {
        done.result["now_ms"] = json!(now);
    }
    if let Some(through) = through {
        done.result["through"] = json!(match through {
            Through::Platform => "platform".to_string(),
            Through::Engine(why) => format!("engine: {why}"),
        });
    }
    Ok(done)
}

fn sync(client: &Client, question: Question) -> Result<Answered, Diagnostic> {
    let either: Pick<Result<Answered, Verdict>> = |a| match a {
        Answer::Answered(answered) => Ok(Ok(answered)),
        Answer::Verdict(v) => Ok(Err(v)),
        other => Err(other),
    };
    let answered = ask(client, Op::Sync(question), either)?;
    answered.map_err(|v| engine_refused("the question", v))
}

/// The first node carrying the test id.
fn find(client: &Client, test_id: &str) -> Result<u32, Diagnostic> {
    let (test_id, message) = (
        test_id.to_string(),
        format!("no node has test id `{test_id}`"),
    );
    match sync(client, Question::Find { test_id })? {
        Answered::Node(Some(node)) => Ok(node),
        _ => Err(explained(ids::SESSION_NO_TARGET, message)),
    }
}

/// The turn count of the client's last checkpoint.
fn turns(client: &Client) -> Result<u64, Diagnostic> {
    ask(
        client,
        Op::Turns(0),
        pick!(Answer::Turns, turns => turns.len() as u64),
    )
}

fn released(w: &Work<CapabilityInfo>) -> Value {
    let (ticket, body) = (w.capability.ticket, String::from_utf8_lossy(&w.body));
    let (target, method, url, forced) = (&w.target, &w.method, &w.url, w.forced);
    json!({ "ticket": ticket, "target": target, "method": method, "url": url, "forced": forced, "body": body })
}

fn outstanding(client: &Client) -> Result<Vec<Work<CapabilityInfo>>, Diagnostic> {
    ask(client, Op::Outstanding, pick!(Answer::Work, w => w))
}

fn verdict(client: &Client, op: Op) -> Result<Verdict, Diagnostic> {
    ask(client, op, pick!(Answer::Verdict, v => v))
}

/// What the turns since `from` released and cancelled.
fn settle(client: &Client, from: u64, delivered_reply: Option<Ticket>) -> Done {
    let turns = ask(client, Op::Turns(from), pick!(Answer::Turns, t => t))?;
    if let Some(t) = turns.iter().find(|t| {
        t.verdict != Verdict::Accepted
            && !(matches!(t.cause, Cause::Deliver(ticket) if delivered_reply == Some(ticket))
                && t.verdict.delivered())
    }) {
        // The record names the cause: the source of a call whose answer was refused.
        let all = ask(
            client,
            Op::Record(Range::Since(None)),
            pick!(Answer::Record, r => r),
        )?;
        let commit = all.iter().rfind(|r| r.turn == t.index).map(|r| &r.commit);
        let cause = commit.map_or(String::new(), |c| format!(" ({c})"));
        return Err(engine_refused(
            &format!("turn {}{cause}", t.index),
            t.verdict,
        ));
    }
    let tickets: Vec<u64> = turns.iter().flat_map(|t| t.released.clone()).collect();
    let mine = |w: &&Work<CapabilityInfo>| tickets.contains(&w.capability.ticket);
    let all = outstanding(client)?;
    let released: Vec<Value> = all.iter().filter(mine).map(released).collect();
    let cancelled: Vec<u64> = turns.iter().flat_map(|t| t.cancelled.clone()).collect();
    let url = turns.last().map(|t| t.url.clone()).unwrap_or_default();
    Ok(settled(client, url, released, cancelled))
}

fn report_reply_refusal(outcome: &mut Outcome, verdict: Verdict, cause: Option<&str>) {
    outcome.result["commit"] = json!({ "verdict": verdict });
    outcome.text.push_str(if verdict == Verdict::ReplyRefused {
        "Reply refused"
    } else {
        "Commit refused"
    });
    if let Some(cause) = cause {
        outcome.result["commit"]["cause"] = json!(cause);
        outcome.text.push_str(&format!(". {cause}"));
    }
    outcome.text.push('\n');
}

fn settled(client: &Client, url: String, released: Vec<Value>, cancelled: Vec<u64>) -> Outcome {
    settled_at(client.checkpoint(), url, released, cancelled)
}

fn settled_at(
    checkpoint: String,
    url: String,
    released: Vec<Value>,
    cancelled: Vec<u64>,
) -> Outcome {
    let count = released.len();
    let text = format!("{url} at {checkpoint}: {count} released, cancelled {cancelled:?}\n");
    let result = json!({ "checkpoint": checkpoint, "url": url, "released": released, "cancelled": cancelled });
    Outcome::new(result, text)
}

fn unrouted(r: crate::api::Unrouted) -> Diagnostic {
    let message = format!("the engine refused the URL: {:?}: {}", r.reason, r.detail);
    explained(ids::SESSION_REFUSED, message).actual(r.fix)
}

/// Post one input and run it as one turn, in one request, so no other runs it.
fn input(client: &Client, event: Event) -> Done {
    let from = turns(client)?;
    let verdict = verdict(client, Op::Input(event))?;
    if turns(client)? == from {
        return Err(engine_refused("the input", verdict));
    }
    settle(client, from, None)
}

fn target(request: &Request) -> &str {
    request.target.as_deref().unwrap_or_default()
}

pub fn open(request: &Request) -> Outcome {
    if request.flags.get("handle").copied().unwrap_or(false) && request.host.is_none() {
        return conflicting("--handle needs a named host, such as web or ios");
    }
    acted(app(request).and_then(|app| start(&app)), |client| {
        let (from, url) = (turns(client)?, target(request).to_string());
        if let Some(host) = request.host {
            let op = Op::StartOpen {
                host: host.into(),
                url,
            };
            let info = asked(client, Some(host), op, pick!(Answer::Handle, h => h))?;
            if request.flags.get("handle").copied().unwrap_or(false) {
                return Ok(handle_outcome(info, client.checkpoint()));
            }
            return wait_handle(client, info.handle, crate::api::LONGEST_WAIT_MS);
        }
        match ask(client, Op::Open(url), pick!(Answer::Opened, o => o))? {
            Ok(_) => settle(client, from, None),
            Err(r) => Err(unrouted(r)),
        }
    })
}

/// Attach to the app's session, or start this executable in session mode.
/// It prints one line once it answers.
fn start(app: &Path) -> Result<Client, Diagnostic> {
    let dir = crate::default_dir(app).map_err(|e| internal(&e.to_string()))?;
    if let Ok(client) = Client::connect(&dir) {
        return attached(client);
    }
    let exe = std::env::current_exe().map_err(|e| internal(&e.to_string()))?;
    let mut command = Command::new(&exe);
    command.arg("--session").args([app, &dir]);
    command.stderr(Stdio::null());
    let child = command.stdout(Stdio::piped()).spawn();
    let mut child = child.map_err(|e| internal(&format!("{}: {e}", exe.display())))?;
    let mut line = String::new();
    let mut out = std::io::BufReader::new(child.stdout.take().expect("piped"));
    let _ = out.read_line(&mut line);
    if !matches!(line.trim(), "ready" | "attached") {
        let _ = child.wait();
        let message = format!("the session did not start: {}", line.trim());
        return Err(explained(ids::SESSION_NO_APP, message));
    }
    attached(Client::connect(&dir).map_err(|_| not_running())?)
}

pub fn press(request: &Request) -> Outcome {
    run(request, |r, client| match r.host {
        Some(host) => step(client, host, Record::Press(target(r).into())),
        None => {
            let node = find(client, target(r))?;
            input(client, Event::Press { node })
        }
    })
}

pub fn type_text(request: &Request) -> Outcome {
    let text = request.string("text").unwrap_or_default().to_string();
    run(request, |r, client| match r.host {
        Some(host) => {
            let test_id = target(r).into();
            step(client, host, Record::Type { test_id, text })
        }
        None => {
            let node = find(client, target(r))?;
            input(client, Event::Text { node, text })
        }
    })
}

/// Scroll only a container; the answer states its clamped position.
pub fn scroll(request: &Request) -> Outcome {
    use exact_engine_api::ScrollMotion;
    let motion = match (request.string("to"), request.string("by")) {
        (Some("start"), None) => ScrollMotion::Start,
        (Some("end"), None) => ScrollMotion::End,
        (Some(px), None) => match px.parse::<f64>() {
            Ok(n) if n.is_finite() => ScrollMotion::Offset(n),
            _ => return conflicting("give `--to start|end|<px>` or `--by <px>`"),
        },
        (None, Some(px)) => match px.parse::<f64>() {
            Ok(n) if n.is_finite() => ScrollMotion::By(n),
            _ => return conflicting("give a finite pixel count with `--by`"),
        },
        _ => return conflicting("give `--to start|end|<px>` or `--by <px>`"),
    };
    run(request, |r, client| {
        if let Some(host) = r.host {
            return step(
                client,
                host,
                Record::Scroll {
                    test_id: target(r).into(),
                    motion,
                },
            );
        }
        let node = find(client, target(r))?;
        let event = Event::Scroll {
            node,
            motion,
            position: None,
        };
        let mut done = input(client, event)
            .map_err(|d| d.actual(format!("`{}` must be a scroll container", target(r))))?;
        let turns = ask(client, Op::Turns(0), pick!(Answer::Turns, t => t))?;
        if let Some(exact_engine_api::Turn {
            cause:
                exact_engine_api::Cause::Event(Event::Scroll {
                    position: Some(position),
                    ..
                }),
            ..
        }) = turns.last()
        {
            done.result["position"] = json!(position);
            done.text.push_str(&format!(
                "offset {} of {}px\n",
                position.offset, position.maximum
            ));
        }
        Ok(done)
    })
}

/// The session's seek clock moves only on this input.
pub fn clock(request: &Request) -> Outcome {
    let by_ms = match target(request) {
        "settle" => None,
        word => match word.strip_prefix('+').and_then(|n| n.parse::<u64>().ok()) {
            Some(ms) if ms <= 9007199254740991 => Some(ms as f64),
            _ => return conflicting("give `+<ms>` or `settle`"),
        },
    };
    run(request, |r, client| {
        if let Some(host) = r.host {
            return step(client, host, Record::Clock { by_ms });
        }
        let mut done = input(client, Event::Clock { by_ms })?;
        let turns = ask(client, Op::Turns(0), pick!(Answer::Turns, t => t))?;
        done.result["now_ms"] = json!(clock_time(&turns));
        Ok(done)
    })
}

/// Read settled time from captured firings and add subsequent seek intervals.
pub fn clock_time(turns: &[exact_engine_api::Turn]) -> f64 {
    use exact_engine_api::Cause;
    turns.iter().fold(0., |now, t| match &t.cause {
        Cause::ClockFired(firing) => firing.now_ms,
        Cause::Event(Event::Clock { by_ms: Some(ms) }) if t.verdict == Verdict::Accepted => {
            now + ms
        }
        _ => now,
    })
}

pub fn back(request: &Request) -> Outcome {
    run(request, |r, client| match r.host {
        Some(host) => step(client, host, Record::Back),
        None => input(client, Event::Back),
    })
}

pub fn show(request: &Request) -> Outcome {
    use crate::api::selection::{Absence, Query, Selection};
    run(request, |r, client| {
        let missing = || {
            explained(
                ids::SESSION_NO_TARGET,
                format!("no node has test id `{}`", target(r)),
            )
        };
        let (texts, selected) = if let Some(host) = r.host {
            let Hosted::Texts(texts) = on(client, host, Record::Texts(target(r).into()))? else {
                return Err(internal("the host did not answer its texts"));
            };
            if texts.is_empty() && r.target.is_some() {
                return Err(missing());
            }
            let selected = (host != "ios")
                .then(|| selection::ask_selection(r, client, Query::Current))
                .transpose()?;
            (texts, selected)
        } else {
            let (texts, selected) = ask(
                client,
                Op::Show(r.target.clone()),
                pick!(Answer::Shown, shown => shown),
            )?
            .map_err(|error| explained(ids::SESSION_REFUSED, error))?
            .ok_or_else(missing)?;
            (texts, Some(selected))
        };
        let mut text = format!("{}\n", texts.join("\n"));
        let mut result = json!({ "target": target(r), "texts": texts });
        if let Some(selected) = selected {
            if selected
                != (Selection::Absent {
                    reason: Absence::Unselected,
                })
            {
                text.push_str(&selection::describe(&selected));
                text.push('\n');
            }
            result["selection"] = json!(selected);
        }
        result["checkpoint"] = json!(client.checkpoint());
        Ok(Outcome::new(result, text))
    })
}

pub fn requests(request: &Request) -> Outcome {
    run(request, |r, client| {
        let work = listed(r, client)?;
        let line =
            |w: &Work<CapabilityInfo>| format!("{} {} {}\n", w.capability.ticket, w.method, w.url);
        let mut text: String = work.iter().map(line).collect();
        let outstanding: Vec<Value> = work.iter().map(released).collect();
        let calls = match r.host {
            Some(_) => vec![],
            None => ask(client, Op::Calls, pick!(Answer::Calls, c => c))?,
        };
        for c in &calls {
            let (ticket, source, args, settled) = (c.ticket, &c.source, &c.args, &c.settled);
            text += &format!("{ticket} call {source} {args} {settled}\n");
        }
        let calls = serde_json::to_value(calls).map_err(|e| internal(&e.to_string()))?;
        let result = json!({ "checkpoint": client.checkpoint(), "outstanding": outstanding, "calls": calls });
        Ok(Outcome::new(result, text))
    })
}

fn conflicting(message: &str) -> Outcome {
    Outcome::refused(vec![explained(ids::SESSION_CONFLICTING_ARGUMENTS, message)])
}

pub fn answer(request: &Request) -> Outcome {
    let (body, failed) = (
        request.path("body"),
        request.string("failed").map(String::from),
    );
    let reply = match (body, failed, request.integer("status")) {
        // The table bounds the status to 100..=599.
        (Some(body), None, status) => match std::fs::read(&body) {
            Ok(body) => Reply::Response {
                status: status.unwrap_or(200) as u16,
                headers: vec![],
                body,
            },
            Err(e) => return Outcome::refused(vec![internal(&e.to_string())]),
        },
        (None, Some(message), None) => Reply::Failed {
            kind: exact_engine_api::FailureKind::Network,
            message,
        },
        _ => return conflicting("give `--body` (with `--status` if not 200) or `--failed`"),
    };
    let ticket: Option<u64> = target(request).parse().ok();
    run(request, |r, client| {
        let from = turns(client)?;
        let unknown = || engine_refused("the ticket", Verdict::UnknownCapability);
        let mut listed = listed(r, client)?.into_iter().map(|w| w.capability);
        let found = listed.find(|c| Some(c.ticket) == ticket);
        let capability = found.ok_or_else(unknown)?;
        if let Some(host) = r.host {
            return step(client, host, Record::Reply { capability, reply });
        }
        let ticket = capability.ticket;
        let delivery = ask(
            client,
            Op::AnswerReport { capability, reply },
            pick!(Answer::DeliveryReport, report => report),
        )?;
        match delivery.verdict {
            v if v.delivered() => {
                let mut outcome = settle(client, from, Some(ticket))?;
                if matches!(v, Verdict::CommitRefused | Verdict::ReplyRefused) {
                    report_reply_refusal(&mut outcome, v, delivery.refusal.as_deref());
                }
                Ok(outcome)
            }
            Verdict::StaleGeneration => Err(record(
                ids::SESSION_STALE_GENERATION,
                format!("answering {ticket}: the session abandoned this release by restoring a checkpoint"),
                Fix::command(
                    "Discard the old reply. Find a current request and answer it with its own reply.",
                    Applicability::MachineApplicable,
                    ["exact", "requests"],
                ),
            )),
            Verdict::OwnerGone => Err(reply_owner_refused(ticket, None)),
            v => Err(engine_refused(&format!("answering {ticket}"), v)),
        }
    })
}

pub fn wait(request: &Request) -> Outcome {
    // The table bounds both to non-negative values.
    let within_ms = request.integer("within").unwrap_or_default() as u64;
    let shows = request.string("shows").map(String::from);
    let state = request.string("state");
    let presented = request.flag("presented");
    if !presented && state.is_none() {
        if let (Some(handle), None, None, None) = (
            request.target.clone(),
            shows.as_ref(),
            request.integer("settled"),
            request.host,
        ) {
            return run(request, |_, client| wait_handle(client, handle, within_ms));
        }
    }
    let until =
        match (
            request.target.clone(),
            shows,
            request.integer("settled"),
            state,
            presented,
        ) {
            (None, None, None, Some(expression), false) => {
                match crate::condition::compile(&request.cwd, expression) {
                    Ok(until) => until,
                    Err(message) => {
                        return Outcome::refused(vec![explained(ids::SESSION_REFUSED, message)])
                    }
                }
            }
            (revision, None, None, None, true) => {
                let revision = match revision.map(|v| v.parse::<u64>()).transpose() {
                    Ok(value) => value,
                    Err(_) => {
                        return conflicting("a presented revision must be a non-negative integer")
                    }
                };
                Until::Presented(revision)
            }
            (Some(test_id), Some(text), None, None, false) => Until::Shows { test_id, text },
            (None, None, Some(ticket), None, false) => Until::Settled(ticket as u64),
            _ => return conflicting(
                "give `--state`, `--presented`, a test id with `--shows`, `--settled`, or a handle",
            ),
        };
    run(request, |r, client| {
        let host = r.host.map(String::from);
        let op = Op::Wait {
            until,
            within_ms,
            host,
        };
        let held = asked(client, r.host, op, pick!(Answer::Held, h => h))?;
        let result = json!({ "checkpoint": client.checkpoint(), "held": held });
        Ok(Outcome::new(result, format!("{held}\n")))
    })
}

pub fn inspect(request: &Request) -> Outcome {
    run(request, |r, client| {
        let subject = selection::subject(r, client)?;
        let (file, site, sources) = lookup::site(r, client, &subject)?;
        let source = sources.text(&file).ok_or_else(|| {
            explained(
                ids::SESSION_REFUSED,
                format!("{file}: the inspected source is unavailable; reopen the app"),
            )
        })?;
        let range = site.source.start as usize..site.source.end as usize;
        let text = source.get(range).ok_or_else(|| {
            explained(
                ids::SESSION_REFUSED,
                format!("{file}: the inspected range is unavailable; reopen the app"),
            )
        })?;
        let token = |(p, t): &(String, String)| json!({ "property": p, "token": t });
        let tokens: Vec<Value> = site.tokens.iter().map(token).collect();
        let inspected = lookup::inspection(r, client, &file, &site, &subject, &sources)?;
        use std::fmt::Write as _;
        let mut shown = format!(
            "{} at {file}: {text}\n{:?}\n",
            inspected.component, site.tokens
        );
        for call in &inspected.chain {
            let _ = writeln!(
                shown,
                "Called from {} at {}:{}:{}",
                call["component"].as_str().unwrap(),
                call["file"].as_str().unwrap(),
                call["line"],
                call["col"]
            );
        }
        let mut result = json!({
            "checkpoint": client.checkpoint(), "target": subject.label, "file": file, "text": text, "tokens": tokens,
            "place": inspected.place, "component": inspected.component, "chain": inspected.chain, "styles": inspected.styles,
        });
        if let Some(instance) = inspected.instance {
            let _ = writeln!(
                shown,
                "Instance at {}:{}:{}",
                instance["file"].as_str().expect("instance has a file"),
                instance["line"],
                instance["col"],
            );
            result["instance"] = instance;
        }
        Ok(Outcome::new(result, shown))
    })
}

pub fn set_token(request: &Request) -> Outcome {
    let value = request.string("value").unwrap_or_default().to_string();
    run(request, |r, client| {
        let name = target(r).to_string();
        let step = r.string("step").map(String::from);
        let range = r.string("in").map(|bounds| exact_session_host::DialRange {
            bounds: bounds.into(),
            step: step.clone(),
        });
        if range.is_none() && step.is_some() {
            return Err(explained(
                ids::SESSION_REFUSED,
                format!("`{name}`: supply --in low..high with --step"),
            ));
        }
        if range.is_some()
            && !r
                .host
                .is_some_and(|host| host.split('#').next() == Some("web"))
        {
            return Err(explained(
                ids::SESSION_REFUSED,
                format!("`{name}`: use set-token web to supply a dial range"),
            ));
        }
        let (diff, applied, design, edit) = match r.host {
            None => match ask(client, Op::EditToken { name, value }, Ok)? {
                Answer::TokenEdited { diff, design, edit } => (diff, None, design, edit),
                Answer::Verdict(v) => return Err(engine_refused("the question", v)),
                answer => return Err(internal(&format!("an answer of another kind: {answer:?}"))),
            },
            Some(host) => {
                let op = Op::EditHostToken {
                    host: host.into(),
                    name,
                    value,
                    range,
                };
                match hosted(client, host, op)? {
                    (
                        Hosted::TokenSet(applied),
                        Some(HostEdit {
                            diff, design, edit, ..
                        }),
                    ) => (diff, Some(applied), design, edit),
                    (answered, _) => return Err(other(answered)),
                }
            }
        };
        let text = format!("{}\n", diff.join("\n"));
        let mut result = json!({ "checkpoint": client.checkpoint(), "diff": diff, "design": design, "edit": edit });
        if let Some(applied) = applied {
            result["applied"] = json!(applied);
        }
        Ok(Outcome::new(result, text))
    })
}

/// A typed edit (LLP 1172.025 A2a): checked before any host is asked, then taken by the
/// engine (by replay) or by the named host, and written to the app's source once; prints
/// the source's changed lines.
pub fn set_style(request: &Request) -> Outcome {
    let property = request.string("property").unwrap_or_default();
    run(request, |r, client| {
        let value = match (r.string("value"), r.flag("remove")) {
            (Some(value), false) => StyleChange::Set(value.into()),
            (None, true) => StyleChange::Remove,
            _ => {
                return Err(explained(
                    ids::SESSION_REFUSED,
                    "Use exactly one of --value and --remove.",
                ))
            }
        };
        let op = Op::EditStyle {
            host: r.host.map(String::from),
            test_id: r.target.clone(),
            property: property.into(),
            value,
            expect: r.string("expect").map(String::from),
        };
        let (diff, applied, edit, place) = match r.host {
            None => {
                let edited = ask(client, op, pick!(Answer::StyleEdited, e => e))?;
                let crate::api::EditedStyle { diff, edit, place } =
                    edited.map_err(|diagnostic| *diagnostic)?;
                (diff, exact_session_host::Applied::Replayed, edit, place)
            }
            Some(host) => match hosted(client, host, op)? {
                (
                    Hosted::StyleSet(applied),
                    Some(HostEdit {
                        diff,
                        edit,
                        place: Some(place),
                        ..
                    }),
                ) => (diff, applied, edit, place),
                (answered, _) => return Err(other(answered)),
            },
        };
        let text = format!("{}\n", diff.join("\n"));
        let result = json!({
            "checkpoint": client.checkpoint(), "diff": diff, "applied": applied, "edit": edit, "place": place,
        });
        Ok(Outcome::new(result, text))
    })
}

pub fn undo(request: &Request) -> Outcome {
    let cwd = &request.cwd;
    let client = crate::id(cwd)
        .and_then(|id| Client::connect(&cwd.join(".exact").join(id)))
        .map_err(|_| app(request).err().unwrap_or_else(not_running))
        .and_then(attached);
    acted(client, |client| {
        let host = request.host.unwrap_or("web");
        let op = Op::UndoHost {
            host: host.into(),
            expect: request.string("expect").map(String::from),
        };
        let (applied, diff, edit, undid, place) = match hosted(client, host, op)? {
            (
                Hosted::StyleSet(applied) | Hosted::TokenSet(applied),
                Some(HostEdit {
                    diff,
                    edit,
                    place: Some(place),
                    undid: Some(undid),
                    ..
                }),
            ) => (applied, diff, edit, undid, place),
            (answered, _) => return Err(other(answered)),
        };
        let text = format!("{}\n", diff.join("\n"));
        Ok(Outcome::new(
            json!({
                "checkpoint": client.checkpoint(), "diff": diff, "applied": applied,
                "edit": edit, "undid": undid, "place": place,
            }),
            text,
        ))
    })
}

pub fn reopen(request: &Request) -> Outcome {
    run(request, |r, client| {
        let (checkpoint, host) = (target(r).to_string(), r.host.map(String::from));
        let op = match host {
            Some(host) => Op::ReopenHost { host, checkpoint },
            None => Op::Reopen(checkpoint),
        };
        let (url, text_verified) = asked(client, r.host, op, |answer| match answer {
            Answer::Url(url) => Ok((url, None)),
            Answer::ReopenedHost { url, text_verified } => Ok((url, Some(text_verified))),
            other => Err(other),
        })?;
        let checkpoint = client.checkpoint();
        let mut text = format!("{url} at {checkpoint}\n");
        let mut result = json!({ "checkpoint": checkpoint, "url": url });
        if let Some(verified) = text_verified {
            result["text_verified"] = json!(verified);
            if !verified {
                text.push_str("Text was not verified for this checkpoint.\n");
            }
        }
        Ok(Outcome::new(result, text))
    })
}

/// The value a style property resolves to on a node, from what the host presents, or from
/// the engine's resolved scene. It serves `set-token`, so a host that refuses that verb
/// refuses this read by naming it.
pub fn style(request: &Request) -> Outcome {
    style_reader::read(request, false)
}

/// End the session, or with a host close that host alone. Each host's refusal to close is
/// a finding naming it, beside the hosts that closed.
pub fn close(request: &Request) -> Outcome {
    run(request, |r, client| {
        let op = match r.host {
            Some(host) => Op::Host {
                host: host.into(),
                record: json!(Record::Close),
            },
            None => Op::Close,
        };
        let (ended, left) = asked(client, r.host, op, |a| match a {
            Answer::Closed(hosts) => Ok((hosts, api::Ended::default())),
            Answer::Unsaved { hosts, ended } => Ok((hosts, ended)),
            other => Err(other),
        })?;
        let (mut closed, mut refused) = (vec![], vec![]);
        for (host, answer) in ended {
            let answer = serde_json::from_value::<exact_session_host::Answer>(answer);
            let answer = answer.map_err(|e| internal(&e.to_string()));
            match answer.and_then(|a| a.result.map_err(|d| *d)) {
                Ok(Hosted::Closed) => closed.push(host),
                Ok(answered) => refused.push(other(answered).host_fact(host, "it did not close")),
                Err(d) => refused.push(d.host_fact(host, "it did not close")),
            }
        }
        let session = ["closed", "running"][r.host.is_some() as usize];
        let engine = r.host.is_none().then(|| exact_session_host::ENGINE.into());
        closed.extend(engine);
        let text = format!("closed {:?}; the session is {session}\n", closed);
        let mut result = json!({ "closed": closed, "session": session, "unsaved": left.unsaved });
        if left.unstored_replies > 0 {
            result["unstored_replies"] = json!(left.unstored_replies);
        }
        if let Some(why) = &left.store_close {
            result["store_close"] = json!(why);
        }
        refused.extend(not_saved(&left));
        if refused.is_empty() {
            return Ok(Outcome::new(result, text));
        }
        result["checkpoint"] = json!(client.checkpoint());
        let refused = Outcome::refused(refused);
        Ok(Outcome { result, ..refused })
    })
}

/// The edits the app took that its origin collection did not save as the session ended,
/// one finding for each way: refused by the writer (during the end, or before it and still
/// shown), answered by a writer that could not confirm them, and not answered within the
/// end's wait. Then, as warnings, since nothing the person did is lost: the served replies
/// not known stored, and the store's refusal of its close.
pub(crate) fn not_saved(left: &api::Ended) -> Vec<Diagnostic> {
    let mut findings = edits_not_saved(left);
    let warning = |message: String, lost: &str| {
        let mut finding = Diagnostic::new(ids::SESSION_REFUSED, message).lost(lost);
        finding.severity = exact_diag::Severity::Warning;
        finding
    };
    if left.unstored_replies > 0 {
        let n = left.unstored_replies;
        let (replies, was) = if n == 1 {
            ("reply", "was")
        } else {
            ("replies", "were")
        };
        findings.push(warning(
            format!("{n} {replies} of the collection's source {was} not known stored when the session ended"),
            "A reply is not an edit the app took: the next launch shows what the store holds and asks the source again.",
        ));
    }
    if let Some(why) = &left.store_close {
        findings.push(warning(
            format!("the collection's store refused its close: {why}"),
            "What the writer answered as saved stays saved; the next launch recovers the store.",
        ));
    }
    findings
}

/// The edits the app took that its origin collection did not save, one finding a way.
fn edits_not_saved(left: &api::Ended) -> Vec<Diagnostic> {
    let unanswered = left.unsaved - left.refused - left.unconfirmed;
    let within = match left.within_ms % 1000 {
        0 => format!("{} s", left.within_ms / 1000),
        _ => format!("{} ms", left.within_ms),
    };
    let ways = [
        (
            left.refused,
            ("was", "were"),
            "refused by the collection's writer".to_string(),
            "The app's data holds none of them.",
        ),
        (
            left.unconfirmed,
            ("", ""),
            "may or may not be saved: the writer could not confirm".into(),
            "Open the app again to see which its data holds.",
        ),
        (
            unanswered,
            ("", ""),
            format!("had no answer from the collection's writer within {within}"),
            "The app's data holds none of them, unless the writer finished one as it stopped.",
        ),
    ];
    let finding = |(count, verb, what, lost): (usize, (&str, &str), String, &str)| {
        let (edits, verb) = if count == 1 {
            ("edit", verb.0)
        } else {
            ("edits", verb.1)
        };
        let verb = if verb.is_empty() {
            String::new()
        } else {
            format!("{verb} ")
        };
        let message = format!("{count} {edits} the app took {verb}{what}");
        let title = format!("Read the rule for {}", ids::SESSION_REFUSED.name);
        let explain = ["exact", "explain", ids::SESSION_REFUSED.name];
        let fix = Fix::command(title, Applicability::None, explain);
        Diagnostic::new(ids::SESSION_REFUSED, message)
            .lost(lost)
            .fix(fix)
    };
    ways.into_iter().filter(|w| w.0 > 0).map(finding).collect()
}

/// The session's name: its directory's, which qualifies its tickets for `why`.
fn session_name(r: &Request) -> String {
    let dir = crate::default_dir(&r.cwd).ok();
    let name = dir.as_deref().and_then(Path::file_name);
    name.map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The record of the last turn, the turn a checkpoint ends at, or every turn after it, as
/// lines (LLP 1172.025 A3). It reads; it moves no checkpoint.
pub fn turns_recorded(request: &Request) -> Outcome {
    run(request, |r, client| {
        let range = match (r.target.clone(), r.flag("since")) {
            (None, false) => Range::Last,
            (at, true) => Range::Since(at),
            (Some(at), false) => Range::At(at),
        };
        let turns = ask(client, Op::Record(range), pick!(Answer::Record, t => t))?;
        let text: String = turns.iter().map(|t| t.to_string()).collect();
        let result = json!({ "checkpoint": client.checkpoint(), "session": session_name(r), "text": text, "turns": turns });
        Ok(Outcome::new(result, text))
    })
}

/// Why a request or a state path is as it is, answered from the record.
pub fn why(request: &Request) -> Outcome {
    if request.string("property").is_some() {
        return style_reader::read(request, true);
    }
    run(request, |r, client| {
        let subject = target(r).to_string();
        let answered = ask(client, Op::Why(subject.clone()), pick!(Answer::Why, w => w))?;
        let why = answered.map_err(|e| explained(ids::SESSION_WHY_UNANSWERED, e))?;
        let text = why.to_string();
        let (checkpoint, session) = (client.checkpoint(), session_name(r));
        let result = json!({ "checkpoint": checkpoint, "session": session, "subject": subject, "text": text, "why": why });
        Ok(Outcome::new(result, text))
    })
}

#[path = "studio_cli.rs"]
mod studio;
pub use studio::{checkpoint, studio};

/// Every machine lease, read without reclaiming or touching its resource.
pub fn leases(_: &Request) -> Outcome {
    let result = exact_session_host::lease::Registry::machine().and_then(|r| r.list());
    match result {
        Err(e) => Outcome::refused(vec![explained(ids::SESSION_REFUSED, e)]),
        Ok(leases) => {
            let text = leases
                .iter()
                .map(|l| {
                    format!(
                        "{}; taken {}; expiry {}; alive {}\n",
                        l.contention(),
                        l.taken_at_ms,
                        l.expires_at_ms
                            .map_or("until released".into(), |e| e.to_string()),
                        l.alive
                    )
                })
                .collect::<String>();
            Outcome::new(json!({"leases": leases}), text)
        }
    }
}

/// How long `verify` waits for its receipt before it answers with the walk's handle.
const VERIFY_WAIT_MS: u64 = 5_000;

/// The receipt for the app in the current directory, which its session walks with no host
/// (LLP 1172.025 A8), attaching or starting it; a walk that outlasts a short wait, or one
/// asked with `--handle`, answers with its handle, and `exact wait` takes the receipt.
pub fn verify(request: &Request) -> Outcome {
    acted(app(request).and_then(|app| start(&app)), |client| {
        let depth = request.integer("depth").map(|d| d as u32);
        let states = request.integer("states").map(|n| n as u64);
        let merge = request.string("merge").map(String::from);
        let op = Op::StartVerify {
            depth,
            states,
            merge,
        };
        let info = ask(client, op, pick!(Answer::Handle, h => h))?;
        let at_once = request.flags.get("handle").copied().unwrap_or(false);
        let within_ms = if at_once { 0 } else { VERIFY_WAIT_MS };
        match wait_handle(client, info.handle.clone(), within_ms) {
            Err(d) if d.id == ids::SESSION_WAIT_MISSED.name => {
                let handles = ask(client, Op::Handles, pick!(Answer::Handles, h => h))?;
                let now = handles.into_iter().find(|h| h.handle == info.handle);
                Ok(handle_outcome(now.unwrap_or(info), client.checkpoint()))
            }
            done => done,
        }
    })
}

fn handle_outcome(info: crate::api::WorkHandle, checkpoint: String) -> Outcome {
    let text = format!(
        "{}: {} {} {} ({} ms)\n",
        info.handle, info.kind, info.host, info.stage, info.stage_elapsed_ms
    );
    Outcome::new(json!({"checkpoint": checkpoint, "handle": info}), text)
}

fn wait_handle(client: &Client, handle: String, within_ms: u64) -> Done {
    let done = ask(
        client,
        Op::WaitHandle { handle, within_ms },
        pick!(Answer::OpenDone, d => d),
    )?;
    let refused = done.result.is_null() && !done.findings.is_empty();
    let result = match refused {
        true => json!({ "checkpoint": client.checkpoint() }),
        false => done.result,
    };
    Ok(Outcome {
        result,
        text: done.text,
        findings: done.findings,
        ..Outcome::default()
    })
}

pub fn handles(request: &Request) -> Outcome {
    run(request, |_, client| {
        let handles = ask(client, Op::Handles, pick!(Answer::Handles, h => h))?;
        let text = handles
            .iter()
            .map(|h| {
                format!(
                    "{}: {} {} {} {} ({} ms)\n",
                    h.handle, h.kind, h.host, h.state, h.stage, h.stage_elapsed_ms
                )
            })
            .collect::<String>();
        Ok(Outcome::new(
            json!({"checkpoint": client.checkpoint(), "handles": handles}),
            text,
        ))
    })
}

/// The open transaction's one implementation; both CLI forms read its stored answer.
pub(crate) fn open_host(
    hosts: &mut crate::hosts::Running,
    host: &str,
    url: String,
    dir: &Path,
) -> crate::api::OpenVerdict {
    let mut on = |r| -> Result<Hosted, Diagnostic> {
        let record = serde_json::to_value(r).map_err(|e| internal(&e.to_string()))?;
        let answer = hosts.record(host, record).map_err(|r| {
            let d = refused(r);
            if d.id == ids::CLI_HOST_UNSUPPORTED.name {
                d.host_fact(host, "the session holds no host by this name")
            } else {
                d
            }
        })?;
        let Answer::Host(answer) = answer else {
            return Err(internal("another open answer"));
        };
        let answer: exact_session_host::Answer =
            serde_json::from_value(answer).map_err(|e| internal(&e.to_string()))?;
        answer.result.map_err(|d| *d)
    };
    let result = (|| {
        let Hosted::Requests(before) = on(Record::Requests)? else {
            return Err(internal("no requests"));
        };
        exact_session_host::stage::write(dir, "first scene").map_err(|e| internal(&e))?;
        if let Hosted::Opened(Err(r)) = on(Record::Open(url))? {
            return Err(unrouted(r));
        }
        let Hosted::Requests(after) = on(Record::Requests)? else {
            return Err(internal("no requests"));
        };
        let fresh = |w: &&Work<CapabilityInfo>| {
            !before
                .iter()
                .any(|b| b.capability.ticket == w.capability.ticket)
        };
        let released = after.iter().filter(fresh).map(released).collect();
        let (Hosted::Cancelled(cancelled), Hosted::Url(url)) =
            (on(Record::Cancelled)?, on(Record::Url)?)
        else {
            return Err(internal("no URL or cancellations"));
        };
        Ok((url, released, cancelled))
    })();
    let checkpoint = hosts.checkpoint(host);
    let done = match result {
        Ok((url, released, cancelled)) => settled_at(checkpoint, url, released, cancelled),
        Err(d) => Outcome {
            result: json!({"checkpoint": checkpoint}),
            ..Outcome::refused(vec![d])
        },
    };
    crate::api::OpenVerdict {
        result: done.result,
        text: done.text,
        findings: done.findings,
    }
}

#[path = "style.rs"]
mod style_reader;
