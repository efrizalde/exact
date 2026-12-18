//! A counterexample replayed by a session: a fresh one, started for the app under a
//! directory of its own, given the walk's inputs through its client, then read through the
//! same key. It names the checkpoint it stood at and the inputs as its record names them. A
//! panic's counterexample is replayed to the state before its last input, which must then end
//! the session: an engine that panics takes its session's thread with it.
use crate::child::Journal;
use crate::key::{self, Work};
use crate::walk::Input;
use crate::Seed;
use exact_engine_api::{Engine, Viewport};
use exact_session::api::{Answer, Code, Op, Range, Refused};
use exact_session::client::Client;
use exact_session::test_driver::{CompileMode, TestApp};
use exact_session::{Hosts, Started};
use std::path::PathBuf;

/// What the session reached: its state key, its checkpoint and its record's inputs.
#[derive(Clone)]
pub struct Reached {
    pub key: u64,
    pub checkpoint: String,
    pub inputs: Vec<String>,
}

/// The session's directory, removed with what it holds when dropped.
pub(crate) struct Dir(pub PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Replay `path`; when `panics`, its last input must end the session. Where a journal
/// names that replay as one whose last input ended an earlier process, it is what it reached.
pub fn replay(
    app: TestApp<'_>,
    (path, panics): (&[Input], bool),
    (router, journal): (&str, &Journal),
    seed: Option<Seed>,
    read: impl FnOnce(&Client) -> Result<(), String>,
) -> Result<Reached, String> {
    replay_observed(app, (path, panics), (router, journal), (seed, CompileMode::Verification), read)
}

pub(crate) fn replay_observed(
    app: TestApp<'_>,
    (path, panics): (&[Input], bool),
    (router, journal): (&str, &Journal),
    mode: (Option<Seed>, CompileMode),
    read: impl FnOnce(&Client) -> Result<(), String>,
) -> Result<Reached, String> {
    let named = crate::facts::joined(path);
    if let Some(reached) = journal.ended(&named).filter(|_| panics) {
        return Ok(reached.clone());
    }
    let last = path.len() - panics as usize;
    with_session(app, mode, |client| {
        let reached = drive(client, path.split_at(last), router, (journal, &named))?;
        if !panics {
            read(client)?;
        }
        Ok((reached, panics))
    })
}

pub(crate) fn with_session<T>(
    app: TestApp<'_>,
    (seed, mode): (Option<Seed>, CompileMode),
    run: impl FnOnce(&mut Client) -> Result<(T, bool), String>,
) -> Result<T, String> {
    let dir = Dir(fresh()?);
    let started = match seed {
        Some(Seed::RestoresPanic) => {
            let made = app.path.to_path_buf();
            let make = move || mode.engine(&made).map(crate::seed::Panics);
            exact_session::start_for(Some(app.path), &dir.0, make, Hosts::default())?
        }
        _ => app.start_replay(&dir.0, mode)?,
    };
    let Started::New(handle) = started else {
        return Err("a session already answered at a fresh directory".into());
    };
    let reached = Client::connect(&dir.0).map_err(|e| e.to_string()).and_then(|mut c| run(&mut c));
    if matches!(&reached, Ok((_, true))) {
        return reached.map(|(value, _)| value);
    }
    let closed = exact_session::close(&dir.0).map_err(|r| r.message);
    if closed.is_ok() {
        handle.join();
    }
    // A check's own session: what its end said that fails nothing is not its finding.
    exact_session::after_close(reached.map(|(reached, _)| reached), closed).map(|(value, _)| value)
}

/// A directory no other replay holds: claimed by creating it, which fails if it exists, so
/// two replays started in one clock tick do not share a session.
/// In a child that walks, under its parent's directory, which the parent removes: a panic's
/// replay ends the child before its own directory is removed.
pub(crate) fn fresh() -> Result<PathBuf, String> {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let at = at.unwrap_or_default().as_nanos();
    let journal = std::env::var_os(crate::child::JOURNAL).map(PathBuf::from);
    let base = journal.and_then(|j| Some(j.parent()?.to_path_buf()));
    let base = base.unwrap_or_else(std::env::temp_dir);
    for attempt in 0..1000 {
        let name = format!("exact-verify-{}-{at}-{attempt}", std::process::id());
        let dir = base.join(name);
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("no directory for a replay's session: {e}")),
        }
    }
    Err("no free directory for a replay's session".into())
}

/// Give the session `path`, read the state it reaches, then give it `ending`, which must end
/// it.
fn drive(
    client: &mut Client,
    (path, ending): (&[Input], &[Input]),
    router: &str,
    (journal, named): (&Journal, &str),
) -> Result<Reached, String> {
    let refused = |r: Refused| r.message;
    for input in path {
        send(client, input).map_err(refused)?;
        settle(client)?;
    }
    let checkpoint = client.checkpoint();
    let Answer::Record(turns) = client.call(Op::Record(Range::Since(None))).map_err(refused)?
    else {
        return Err("the session answered its record with something else".into());
    };
    let inputs = turns.iter().map(|t| t.input.to_string());
    let inputs = inputs.filter(|i| !i.starts_with("deliver")).collect();
    let observed = observe(client, router)?;
    let mut inputs: Vec<String> = inputs;
    if !ending.is_empty() {
        // Where a panic ends the process, this is all of the replay an earlier one reached.
        let mut all = inputs.clone();
        all.extend(ending.iter().map(Input::to_string));
        let reached = Reached { key: observed.key, checkpoint: checkpoint.clone(), inputs: all };
        journal.reached(named, &reached);
    }
    for input in ending {
        match send(client, input) {
            Err(r) if r.code == Code::Closed => inputs.push(input.to_string()),
            other => return Err(format!("`{input}` did not end the session: {other:?}")),
        }
    }
    Ok(Reached { key: observed.key, checkpoint, inputs })
}

pub(crate) fn observe(client: &mut Client, router: &str) -> Result<key::Observed, String> {
    let url = client.url();
    let writes = client.turns(0).into_iter().flat_map(|t| t.writes);
    let work: Work = (client.outstanding().into_iter())
        .map(|w| (w.capability.ticket, (w.method, w.url, w.target, w.body)))
        .collect();
    let revision = match client.take_revision() {
        Ok(None) => {
            client.resize(Viewport { width: 390., height: 844., font: 17. });
            client.take_revision()
        }
        taken => taken,
    };
    let shown = revision.and_then(|r| {
        let mut shown = exact_scene::Snapshot::default();
        shown.apply(&r.ok_or("the session published no revision")?)?;
        Ok(key::Snapshot::Core(shown))
    });
    // The key is all a replay reads; what the state offers is the walk's.
    let writes = writes.map(|w| (w.slot, w.value));
    key::observe(url, shown, writes, work, router, vec![])
}

pub(crate) fn test_steps(inputs: &[String]) -> Result<Vec<String>, String> {
    inputs
        .iter()
        .map(|input| {
            if let Some(url) = input.strip_prefix("open ") {
                Ok(format!("at {}", quote(url)))
            } else if let Some(target) =
                input.strip_prefix("press ").filter(|t| !t.starts_with("node "))
            {
                Ok(format!("tap {}", quote(target)))
            } else if input == "back" || input.starts_with("clock +") {
                Ok(input.clone())
            } else {
                Err(format!("Contract needs a named test step for `{input}`"))
            }
        })
        .collect()
}

pub(crate) fn quote(text: &str) -> String {
    serde_json::to_string(text).expect("a string serializes")
}

pub(crate) use exact_session::test_driver::{run_step as test_step, settle};

fn send(client: &mut Client, input: &Input) -> Result<(), Refused> {
    let refused = |r: exact_engine_api::Refusal| Refused::new(Code::Malformed, r.detail);
    match input {
        Input::Open(url) => client.open(url).map(drop).map_err(refused),
        other => {
            let event = other
                .event()
                .ok_or_else(|| Refused::new(Code::Malformed, "an open after launch"))?;
            client.call(Op::Input(event)).map(drop)
        }
    }
}
