//! Drives `slice.toml` through an engine and reports every step, including awaited failures.
#![forbid(unsafe_code)]
use exact_engine_api::*;
use exact_scene::Snapshot;
use serde::Deserialize;
use std::collections::{btree_map::Entry, BTreeMap};
use std::path::Path;
type Checked<T> = Result<T, String>;
type Tokens = Vec<(String, String)>;
#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Construction {
    Source,
    Delivered,
}

#[derive(Deserialize)]
struct Slice {
    step: Vec<Step>,
}
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Step {
    name: String,
    construction: Option<Construction>,
    awaits_engine: String,
    holds: bool,
    awaits: String,
    fails: String,
    open: Option<String>,
    events: Vec<Input>,
    reply: Option<ReplyTo>,
    inspect: Option<String>,
    set_token: Option<(String, String)>,
    verdict: Option<String>,
    url: Option<String>,
    work: Vec<Asked>,
    cancelled: Vec<String>,
    shows: BTreeMap<String, Vec<String>>,
    writes: Option<Vec<Written>>,
    reads: Vec<String>,
    site: Option<(String, String, Tokens)>,
    diff: Option<Vec<String>>,
    restored: Option<String>,
    revision: Option<bool>,
    posted: bool,
    resize: Option<(f32, f32, f32)>,
    acknowledge: bool,
    refuse: bool,
    whole: Option<bool>,
    withhold: bool,
    shown: Option<u32>,
    root_width: Option<f32>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "lowercase")]
enum Input {
    Press(String),
    Text(String, String),
    Back(bool),
    Observed(String, exact_scene::Observed, exact_scene::Phase, String),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyTo {
    to: String,
    status: Option<u16>,
    body: Option<String>,
    failed: Option<String>,
}
#[derive(Deserialize, PartialEq, Debug, Default)]
#[serde(default, deny_unknown_fields)]
struct Asked {
    label: String,
    method: String,
    url: String,
    forced: bool,
    body: Option<String>,
    // Zero-based within the step, irrespective of earlier refusal traces.
    turn: Option<u64>,
}
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Written {
    slot: String,
    value: String,
    source: Option<String>,
}
pub struct Outcome {
    pub name: String,
    pub awaits: String,
    pub holds: bool,
    pub fails: String,
    pub failed: Vec<(String, String)>,
}
impl Outcome {
    pub fn wrong(&self) -> Option<String> {
        let (failed, awaits) = (&self.failed, &self.awaits);
        match (self.holds, failed.as_slice()) {
            (true, []) => None,
            (false, [(one, _)]) if *one == self.fails => None,
            (false, []) => Some(format!(
                "passes: flip it to holds = true; it awaited {awaits}"
            )),
            (true, _) => Some(format!("fails: {failed:?}")),
            (false, _) => Some(format!("fails other than at {}: {failed:?}", self.fails)),
        }
    }
}
pub struct Report(pub Vec<Outcome>);
impl Report {
    pub fn failures(&self) -> Vec<String> {
        let steps = self.0.iter().enumerate();
        let wrong =
            |(i, o): (usize, &Outcome)| Some(format!("step {} ({}) {}", i + 1, o.name, o.wrong()?));
        steps.filter_map(wrong).collect()
    }
}
pub fn run<E: Engine>(engine: &mut E, app: &Path) -> Checked<Report> {
    run_for(engine, app, Construction::Source, "interim")
}
/// Run only steps admitted for this construction, with implementation-scoped awaits.
pub fn run_for<E: Engine>(
    engine: &mut E,
    app: &Path,
    construction: Construction,
    implementation: &str,
) -> Checked<Report> {
    run_steps(engine, app, false, (construction, implementation))
}
/// Present available revisions between steps, retaining explicit withholds and takes.
pub fn run_presented<E: Engine>(engine: &mut E, app: &Path) -> Checked<Report> {
    run_steps(engine, app, true, (Construction::Source, "interim"))
}
/// Drive a delivered plan's steps, presenting available revisions between them.
pub fn run_delivered<E: Engine>(engine: &mut E, app: &Path) -> Checked<Report> {
    run_steps(engine, app, true, (Construction::Delivered, "interim"))
}
fn run_steps<E: Engine>(
    engine: &mut E,
    app: &Path,
    present: bool,
    context: (Construction, &str),
) -> Checked<Report> {
    let read = |name: &str| std::fs::read(app.join(name)).map_err(|e| format!("{name}: {e}"));
    let text = String::from_utf8(read("slice.toml")?).map_err(|e| e.to_string())?;
    let slice: Slice = toml::from_str(&text).map_err(|e| format!("slice.toml: {e}"))?;
    let steps: Vec<_> = slice
        .step
        .iter()
        .filter(|s| s.construction.is_none_or(|c| c == context.0))
        .collect();
    let mut kept = BTreeMap::new();
    for name in steps.iter().filter_map(|s| s.restored.as_ref()) {
        kept.insert(name.clone(), read(name)?);
    }
    let mut labels: BTreeMap<String, E::Capability> = BTreeMap::new();
    let mut outcomes = vec![];
    let mut sources = (Vec::new(), BTreeMap::new());
    let (mut snapshot, mut presented) = (Snapshot::default(), None);
    for step in steps {
        let mut failed = vec![];
        let mut fail = |o: &str, seen: String| failed.push((o.to_string(), seen));
        let (from, before) = (engine.next_turn_index(), engine.url());
        let mut verdicts = vec![];
        if step.revision == Some(false) {
            presented = None;
            // What earlier steps published, refused or not, is not this step's.
            if let Err(e) = take(engine, &mut snapshot, true) {
                fail("revision", e);
            }
        }
        if let Some(url) = &step.open {
            verdicts.push(
                engine
                    .open(url)
                    .map_or("Refused".into(), |_| "Accepted".into()),
            );
        }
        // Every node of a batch is resolved before any of it is posted: a question
        // asked between two posts would drain the first.
        let events: Result<Vec<Event>, String> = step
            .events
            .iter()
            .map(|input| {
                let input = match input {
                    Input::Press(id) => Event::Press {
                        node: find(engine, id)?,
                    },
                    Input::Text(id, text) => Event::Text {
                        node: find(engine, id)?,
                        text: text.clone(),
                    },
                    Input::Observed(id, kind, phase, text) => {
                        let node = find(engine, id)?;
                        let h = snapshot.header;
                        let generation = snapshot
                            .item(node)
                            .ok_or("take the node first")?
                            .node
                            .generation;
                        let mut record = Observation::new(
                            h.session,
                            h.revision,
                            h.generation,
                            node,
                            generation,
                            1,
                            *kind as u32,
                            *phase as u32,
                        );
                        record.value_count = text.len() as u32;
                        Event::Observed {
                            record,
                            value: text.as_bytes().to_vec(),
                        }
                    }
                    Input::Back(true) => Event::Back,
                    Input::Back(false) => return Err("write back = true".into()),
                };
                let Some(offset) = step.shown else {
                    return Ok(input);
                };
                let node = match &input {
                    Event::Press { node } | Event::Text { node, .. } => *node,
                    _ => return Err("aim Press or Text".into()),
                };
                let generation = snapshot
                    .item(node)
                    .ok_or("take the node's revision first")?
                    .node
                    .generation;
                Ok(Event::Shown {
                    revision: snapshot.header.revision,
                    generation: generation + offset,
                    input: Box::new(input),
                })
            })
            .collect();
        let posted = events.map(|e| e.into_iter().map(|e| engine.post(e)).collect::<Vec<_>>());
        if !posted
            .as_ref()
            .is_ok_and(|p| p.iter().all(|v| *v == Verdict::Queued))
        {
            fail("do", format!("{posted:?}"));
        }
        if !step.posted {
            loop {
                match engine.run() {
                    Verdict::Idle => break,
                    verdict => verdicts.push(format!("{verdict:?}")),
                }
            }
        }
        if let Some((width, height, font)) = step.resize {
            let v = engine.resize(Viewport {
                width,
                height,
                font,
            });
            verdicts.push(format!("{v:?}"));
        }
        if step.acknowledge || step.refuse {
            let h = snapshot.header;
            let ack = Acknowledgement::new(h.session, h.revision, h.generation);
            let v = if step.refuse {
                engine.refuse(ack)
            } else {
                engine.acknowledge(ack)
            };
            verdicts.push(format!("{v:?}"));
        }
        if let Some(r) = &step.reply {
            let body = r.body.as_deref().map_or(Ok(vec![]), read);
            let reply = match (&r.failed, body) {
                (Some(message), _) => Ok(Reply::Failed {
                    kind: exact_engine_api::FailureKind::Network,
                    message: message.clone(),
                }),
                (None, body) => body.map(|body| Reply::Response {
                    status: r.status.unwrap_or(200),
                    headers: vec![],
                    body,
                }),
            };
            match (labels.get(&r.to), reply) {
                (Some(c), Ok(reply)) => verdicts.push(format!("{:?}", engine.deliver(c, reply))),
                (c, reply) => fail("do", format!("{}: {c:?} {:?}", r.to, reply.err())),
            }
        }
        if let (Some(id), Some((file, text, tokens))) = (&step.inspect, &step.site) {
            let site = find(engine, id).and_then(|node| ask(engine, Question::Site { node }));
            let seen = match &site {
                Ok(Answered::Site(s)) if s.tokens == *tokens => {
                    at(engine, app, s.source, &mut sources)
                }
                _ => None,
            };
            match seen {
                Some((f, t)) if f == *file && !t.is_empty() && text.starts_with(&t) => {
                    if t != *text {
                        fail("extent", t);
                    }
                }
                seen => fail("site", format!("{seen:?} from {site:?}")),
            }
        }
        if let Some((name, value)) = &step.set_token {
            sources = Default::default();
            let diff = ask(
                engine,
                Question::SetToken {
                    name: name.clone(),
                    value: value.clone(),
                },
            );
            match (&diff, &step.diff) {
                (Ok(Answered::Texts(d)), Some(want)) if d == want => {}
                (Err(refused), _) => fail("set_token", refused.clone()),
                _ => fail("diff", format!("{diff:?}")),
            }
        }
        for (id, want) in &step.shows {
            let shown = match find(engine, id) {
                Ok(node) => ask(engine, Question::Text { node }),
                Err(_) => Ok(Answered::Texts(vec![])),
            };
            if !matches!(&shown, Ok(Answered::Texts(t)) if t == want) {
                fail("shows", format!("{id}: {shown:?}"));
            }
        }
        let turns = engine.turns(from);
        if step.posted {
            let ran = turns.iter().filter(|t| matches!(t.cause, Cause::Event(_)));
            verdicts.extend(ran.map(|t| format!("{:?}", t.verdict)));
        }
        let want = step.verdict.as_deref().unwrap_or("Accepted");
        let all = verdicts.len()
            == step.events.len()
                + step.open.iter().len()
                + step.reply.iter().len()
                + step.resize.iter().len()
                + usize::from(step.acknowledge || step.refuse);
        if !all || verdicts.iter().any(|v| v != want) {
            fail("verdict", format!("{verdicts:?}"));
        }
        if engine.url() != *step.url.as_ref().unwrap_or(&before) {
            fail("url", engine.url());
        }
        let label = |t: &u64| {
            labels
                .iter()
                .find(|(_, c)| E::info(c).ticket == *t)
                .map_or(t.to_string(), |(l, _)| l.clone())
        };
        let mut cancelled: Vec<String> = engine.take_cancelled().iter().map(label).collect();
        cancelled.sort();
        if cancelled != step.cancelled {
            fail("cancelled", format!("{cancelled:?}"));
        }
        let mut seen = vec![];
        for w in engine.take_work() {
            let ticket = E::info(&w.capability).ticket;
            let want = step.work.get(seen.len());
            let turn = turns
                .iter()
                .find(|t| t.released.contains(&ticket))
                .and_then(|t| t.index.checked_sub(from));
            let body = String::from_utf8_lossy(&w.body).into_owned();
            let asked = Asked {
                label: want.map_or(String::new(), |a| a.label.clone()),
                method: w.method,
                url: w.url,
                forced: w.forced,
                body: want.and_then(|a| a.body.as_ref()).and(Some(body)),
                turn: want.and_then(|a| a.turn).and(turn),
            };
            labels.insert(asked.label.clone(), w.capability);
            seen.push(asked);
        }
        if seen != step.work {
            fail("work", format!("{seen:?}"));
        }
        if let Some(want) = &step.writes {
            let writes: Vec<_> = turns.iter().flat_map(|t| &t.writes).collect();
            let seen: Vec<_> = writes.iter().map(|w| (&w.slot, &w.value)).collect();
            if seen != want.iter().map(|w| (&w.slot, &w.value)).collect::<Vec<_>>() {
                fail("writes", format!("{seen:?}"));
            }
            if context.0 == Construction::Source {
                let seen: Vec<_> = writes
                    .iter()
                    .map(|w| Some(at(engine, app, w.source?, &mut sources)?.1))
                    .collect();
                if seen != want.iter().map(|w| w.source.clone()).collect::<Vec<_>>() {
                    fail("source", format!("{seen:?}"));
                }
            }
        }
        if !step.reads.is_empty() {
            let seen: Vec<_> = turns
                .iter()
                .flat_map(|t| &t.reads)
                .map(|r| format!("{} {}", format!("{:?}", r.kind).to_lowercase(), r.name))
                .collect();
            if !step.reads.iter().all(|r| seen.contains(r)) {
                fail("reads", format!("{seen:?}"));
            }
        }
        if step
            .restored
            .as_ref()
            .is_some_and(|f| read(f).ok().as_ref() != kept.get(f))
        {
            fail("restored", "differs from its bytes at the start".into());
        }
        if let Some(want) = step.revision {
            match take(engine, &mut snapshot, !step.withhold).map(|s| s.or(presented)) {
                Ok(s) if step.whole.zip(s).is_some_and(|(w, s)| w != s) => {
                    fail("revision", "revision has the wrong full flag".into())
                }
                Ok(s) if s.is_some() == want => {}
                Ok(s) => fail("published", s.is_some().to_string()),
                Err(e) => fail("revision", e),
            }
            presented = None;
            let width = snapshot.tables().items.first().map(|i| i.node.width);
            if step.root_width.is_some() && width != step.root_width {
                fail("root_width", format!("{width:?}"));
            }
        }
        if present && step.revision.is_none() {
            match take(engine, &mut snapshot, !step.withhold) {
                Ok(seen) => presented = seen.or(presented),
                Err(e) => fail("revision", e),
            }
        }
        outcomes.push(Outcome {
            name: step.name.clone(),
            awaits: step.awaits.clone(),
            holds: step.holds
                || (!step.awaits_engine.is_empty() && step.awaits_engine != context.1),
            fails: step.fails.clone(),
            failed,
        });
    }
    Ok(Report(outcomes))
}
fn at<E: Engine>(
    engine: &mut E,
    app: &Path,
    s: Source,
    (files, texts): &mut (Vec<String>, BTreeMap<usize, String>),
) -> Option<(String, String)> {
    if files.is_empty() {
        let Ok(Answered::Texts(f)) = engine.sync(Question::Sources) else {
            return None;
        };
        *files = f;
    }
    let idx = s.file as usize;
    let file = files.get(idx)?;
    let contents = match texts.entry(idx) {
        Entry::Occupied(entry) => entry.into_mut(),
        Entry::Vacant(entry) => entry.insert(std::fs::read_to_string(app.join(file)).ok()?),
    };
    let text = contents.get(s.start as usize..s.end as usize)?;
    Some((file.clone(), text.into()))
}
fn ask<E: Engine>(engine: &mut E, question: Question) -> Checked<Answered> {
    engine
        .sync(question)
        .map_err(|v| format!("{v:?}: {}", v.fix()))
}
fn find<E: Engine>(engine: &mut E, test_id: &str) -> Checked<u32> {
    let question = Question::Find {
        test_id: test_id.into(),
    };
    match ask(engine, question)? {
        Answered::Node(Some(node)) => Ok(node),
        other => Err(format!("no node has test id {test_id}: {other:?}")),
    }
}
fn take<E: Engine>(e: &mut E, held: &mut Snapshot, ack: bool) -> Checked<Option<bool>> {
    let Some(r) = e.take_revision()? else {
        return Ok(None);
    };
    held.apply(&r)?;
    let h = r.header;
    let shown = Acknowledgement::new(h.session, h.revision, h.generation);
    if ack && e.acknowledge(shown) != Verdict::Accepted {
        return Err("presentation acknowledgement refused".into());
    }
    Ok(Some(h.whole != 0))
}
