//! Session-owned GTK activity windows (LLP 1231.000 D30).
use crate::Answer;
use exact_core_engine::CoreEngine;
use exact_engine_api::Verdict;
use exact_linux_api::{
    self as api,
    activity::{fact, facts, Local, Placement},
};
use exact_plan::Value;
use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender};
#[cfg(feature = "activity-trial")]
use std::path::Path;
use std::{collections::BTreeMap, sync::Arc, time::Instant};

#[cfg(all(feature = "drawing-activities", feature = "signed-network"))]
#[path = "activity_remote.rs"]
mod remote;

struct Row {
    text: String,
    rect: crate::Rect,
}

struct Render {
    host: crate::Host,
    root: u32,
    origin: Instant,
}

impl Render {
    fn new(
        entry: &Placement,
        state: &Value,
        clock: Option<Box<super::wall::Clock>>,
    ) -> Result<Render, String> {
        if !state.conforms(&entry.plan, entry.state) {
            return Err("wrong activity state".into());
        }
        let origin = clock.as_ref().map_or_else(Instant::now, |c| c.poll.origin);
        let mut host: crate::Host = crate::Host::start_measured(
            entry.plan.clone(),
            (1, "/", |engine| {
                if let Some(c) = &clock {
                    c.boot(engine);
                }
            }),
            (),
            (),
            (380, 128),
            exact_linux_api::desktop_links(),
            Box::new(crate::font::Measurer),
        )?;
        if host.engine.apply_origin_writes(
            1,
            vec![(entry.slot, state.clone())],
            Vec::new(),
            Vec::new,
        ) != exact_engine_api::Verdict::Accepted
        {
            return Err("activity state refused".into());
        }
        host.settle()?;
        host.frame()?;
        let scene = host.snapshot();
        let [wrapper] = scene.roots() else {
            return Err("expected one entry root".into());
        };
        let roots = &scene
            .item(*wrapper)
            .ok_or("missing activity wrapper")?
            .children;
        if roots.len() != entry.plan.activity_slots.len() {
            return Err("missing activity placement".into());
        }
        let root = roots[entry.index];
        host.lend_clock(Box::new(move || origin.elapsed().as_secs_f64() * 1000.))?;
        host.wall = clock;
        Ok(Render { host, root, origin })
    }

    fn deadline(&mut self, session: Instant) -> Option<f64> {
        let offset = self.origin.duration_since(session).as_secs_f64() * 1000.;
        super::backend::Backend::deadline(&mut self.host).map(|due| offset + due)
    }

    fn refresh(&mut self) -> Result<bool, String> {
        super::backend::Backend::wake(&mut self.host, self.origin.elapsed().as_secs_f64() * 1000.)?;
        if !self.host.stale() {
            return Ok(false);
        }
        self.host.frame()?;
        Ok(true)
    }

    fn rows(&self) -> Result<Vec<Row>, String> {
        let mut rows = Vec::new();
        let scene = self.host.snapshot();
        let mut invalid = false;
        self.host.stage_with(|id, kind, rect| {
            let mut node = id;
            while let Some(parent) = scene.parent(node) {
                if parent == self.root {
                    match kind {
                        exact_scene::Kind::Box => {}
                        exact_scene::Kind::Text => {
                            if let Some((_, text)) = scene.row::<exact_scene::Text>(id) {
                                rows.push(Row {
                                    text: text.clone(),
                                    rect,
                                });
                            } else {
                                invalid = true;
                            }
                        }
                        _ => invalid = true,
                    }
                    break;
                }
                node = parent;
            }
            false
        });
        if invalid || rows.is_empty() {
            return Err("expected a text activity placement".into());
        }
        Ok(rows)
    }
}

pub(super) enum Event {
    #[cfg(all(feature = "drawing-activities", feature = "signed-network"))]
    Bulletin(remote::Reply),
    Drawn(String, u64),
    Closed(String),
}
enum Output {
    Show(String, u64, String, Vec<Row>),
    Close(String),
}
type Inbox = UnboundedReceiver<Output>;

struct Active {
    entry: Arc<Placement>,
    state: String,
    render: Render,
    #[cfg(all(feature = "drawing-activities", feature = "signed-network"))]
    cursor: Option<remote::Cursor>,
}

impl Active {
    fn show(&self, id: String, revision: u64) -> Result<Output, String> {
        Ok(Output::Show(
            id,
            revision,
            self.entry.title.clone(),
            self.render.rows()?,
        ))
    }
}

struct Pending {
    revision: u64,
    limit: f64,
    next: Option<Active>,
    answer: Option<Answer>,
}

pub(crate) struct Service {
    pub(super) origin: Instant,
    entries: BTreeMap<String, Arc<Placement>>,
    output: UnboundedSender<Output>,
    active: BTreeMap<String, Active>,
    pending: BTreeMap<String, Pending>,
    #[cfg(all(feature = "drawing-activities", feature = "signed-network"))]
    feeds: BTreeMap<String, remote::Feed>,
    revision: u64,
}

impl Service {
    fn new(placements: Vec<Placement>, output: UnboundedSender<Output>) -> Self {
        Self {
            origin: Instant::now(),
            entries: placements
                .into_iter()
                .map(|entry| (entry.kind.clone(), Arc::new(entry)))
                .collect(),
            output,
            active: BTreeMap::new(),
            pending: BTreeMap::new(),
            #[cfg(all(feature = "drawing-activities", feature = "signed-network"))]
            feeds: BTreeMap::new(),
            revision: 0,
        }
    }

    fn request(&mut self, name: &str, args: &[Value]) -> Result<(String, Option<Active>), String> {
        let (descriptor, values) = args.split_last().ok_or("missing activity arguments")?;
        let [target, state, ..] = values else {
            return Err("missing activity state".into());
        };
        let target = target.as_str().ok_or("missing activity id")?;
        let (id, entry) = match (name, values.len()) {
            ("startActivity", 2) => {
                let entry = self.entries.get(target).ok_or("undeclared activity kind")?;
                if self.active.len()
                    + self
                        .pending
                        .keys()
                        .filter(|k| !self.active.contains_key(*k))
                        .count()
                    >= api::activity::LIMIT
                {
                    return Err("activity capacity reached".into());
                }
                let mut bytes = [0u8; 16];
                getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
                (format!("{:032x}", u128::from_be_bytes(bytes)), entry)
            }
            ("updateActivity", 2) | ("endActivity", 3) => {
                if name == "endActivity" && values[2].as_str() != Some("immediate") {
                    return Err("expected immediate activity dismissal".into());
                }
                let active = self
                    .active
                    .get(target)
                    .ok_or("invalid or retired activity")?;
                (target.to_owned(), &active.entry)
            }
            _ => return Err("invalid activity send".into()),
        };
        let signature = descriptor.as_str().ok_or("missing activity descriptor")?;
        if !entry
            .signatures
            .get(name)
            .is_some_and(|allowed| allowed.contains(signature))
        {
            return Err("unrecognized activity descriptor for this kind".into());
        }
        let state_json = entry.encode(state)?;
        if name == "endActivity" {
            return Ok((id, None));
        }
        if self.pending.contains_key(&id) {
            return Err("activity is busy".into());
        }
        let clock = super::wall::Clock::new(&entry.plan)?;
        let render = Render::new(entry, state, clock)?;
        let next = Active {
            entry: entry.clone(),
            state: state_json,
            render,
            #[cfg(all(feature = "drawing-activities", feature = "signed-network"))]
            cursor: self.active.get(&id).and_then(|a| a.cursor),
        };
        Ok((id, Some(next)))
    }

    fn send(&mut self, cmd: Output) -> Result<(), String> {
        self.output
            .unbounded_send(cmd)
            .map_err(|_| "activity window service closed".into())
    }

    fn publish(&self, engine: &mut CoreEngine) -> Result<(), String> {
        let items = self
            .active
            .iter()
            .map(|(id, active)| {
                let item = fact(&active.entry.kind, id, &active.state);
                #[cfg(all(feature = "drawing-activities", feature = "signed-network"))]
                if self.feeds.get(&active.entry.kind).is_some_and(|f| f.stale) {
                    let mut stale = item;
                    stale["activityState"] = "stale".into();
                    return stale;
                }
                item
            })
            .collect::<Vec<_>>();
        let json = facts(items);
        if engine.set_activities(true, Some(&json)) != Verdict::Accepted {
            return Err("activity facts refused".into());
        }
        Ok(())
    }

    pub(super) fn event(&mut self, event: Event, engine: &mut CoreEngine) -> Result<(), String> {
        let (id, answer) = match event {
            #[cfg(all(feature = "drawing-activities", feature = "signed-network"))]
            Event::Bulletin(reply) => {
                self.receive(reply)?;
                return self.publish(engine);
            }
            Event::Drawn(id, revision) => {
                if self
                    .pending
                    .get(&id)
                    .is_none_or(|p| p.revision != revision || p.next.is_none())
                {
                    return Ok(());
                }
                let now = self.origin.elapsed().as_secs_f64() * 1000.;
                if now >= self.pending[&id].limit {
                    return self.advance(now);
                }
                let pending = self.pending.remove(&id).unwrap();
                self.active.insert(id.clone(), pending.next.unwrap());
                (id, pending.answer)
            }
            Event::Closed(id) => {
                let pending = self.pending.remove(&id);
                if self.active.remove(&id).is_none() && pending.is_none() {
                    return Ok(());
                }
                if pending.as_ref().is_none_or(|p| p.next.is_some()) {
                    self.send(Output::Close(id.clone()))?;
                }
                let answer = pending.and_then(|p| {
                    let answer = p.answer?;
                    if p.next.is_none() {
                        Some(answer)
                    } else {
                        answer.give(Err("activity dismissed".into()));
                        None
                    }
                });
                (id, answer)
            }
        };
        self.publish(engine)?;
        if let Some(answer) = answer {
            answer.give(Ok(Value::record(vec![Value::str(&id)])));
        }
        Ok(())
    }

    pub(super) fn deadline(&mut self) -> Option<f64> {
        let clocks = self
            .active
            .iter_mut()
            .filter(|(id, _)| !self.pending.contains_key(*id))
            .filter_map(|(_, a)| a.render.deadline(self.origin));
        let due = self
            .pending
            .values()
            .map(|p| p.limit)
            .chain(clocks)
            .reduce(f64::min);
        #[cfg(all(feature = "drawing-activities", feature = "signed-network"))]
        let due = due.into_iter().chain(self.feed_deadline()).reduce(f64::min);
        due
    }

    pub(super) fn advance(&mut self, now: f64) -> Result<(), String> {
        let expired = self
            .pending
            .iter()
            .filter(|(_, p)| now >= p.limit)
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in expired {
            let p = self.pending.remove(&id).unwrap();
            match self.active.get(&id) {
                Some(old) => self.send(old.show(id, 0)?)?,
                None => self.send(Output::Close(id))?,
            }
            if let Some(answer) = p.answer {
                answer.give(Err("activity window timed out".into()));
            }
        }
        #[cfg(all(feature = "drawing-activities", feature = "signed-network"))]
        self.poll(now)?;
        for (id, active) in &mut self.active {
            if !self.pending.contains_key(id)
                && active
                    .render
                    .deadline(self.origin)
                    .is_some_and(|due| due <= now)
                && active.render.refresh()?
            {
                self.output
                    .unbounded_send(active.show(id.clone(), 0)?)
                    .map_err(|_| "closed activity display")?;
            }
        }
        Ok(())
    }
}

impl Service {
    pub(crate) fn call(&mut self, name: &str, args: &[Value], answer: Answer) {
        let (id, next) = match self.request(name, args) {
            Ok(result) => result,
            Err(reason) => return answer.give(Err(reason)),
        };
        self.stage(id, next, Some(answer));
    }

    fn stage(&mut self, id: String, next: Option<Active>, answer: Option<Answer>) {
        self.revision += 1;
        let revision = self.revision;
        let output = match &next {
            Some(a) => a.show(id.clone(), revision),
            None => Ok(Output::Close(id.clone())),
        };
        if let Err(reason) = output.and_then(|cmd| self.send(cmd)) {
            if let Some(answer) = answer {
                answer.give(Err(reason));
            }
            return;
        }
        let limit = self.origin.elapsed().as_secs_f64() * 1000. + 3000.;
        if let Some(old) = self.pending.insert(
            id,
            Pending {
                revision,
                next,
                answer,
                limit,
            },
        ) {
            if let Some(answer) = old.answer {
                answer.give(Err("activity ended".into()));
            }
        }
    }
}

#[path = "activity_window.rs"]
mod display;
pub(super) use display::Display;

pub fn installed() -> Result<(), String> {
    let Some((bundle, dev, entry)) = super::package_for::<false>(api::Provider::Activities)? else {
        return Ok(());
    };
    let local = bundle.decode(api::activity::decode)?;
    entry.check(&local.plan)?;
    show(local, entry, dev, ())
}

#[cfg(feature = "activity-queries")]
pub(super) fn pin(path: &std::path::Path) -> Result<(std::fs::File, std::path::PathBuf), String> {
    use std::os::{fd::AsRawFd, unix::fs::PermissionsExt};
    let worker = std::fs::File::open(path).map_err(|e| format!("open {}: {e}", api::live::FILE))?;
    let info = worker.metadata().map_err(|e| e.to_string())?;
    if !info.is_file() || info.permissions().mode() & 0o111 == 0 {
        return Err("the Linux query worker must be executable".into());
    }
    // An upgrade can replace the sibling between worker generations or sessions.
    let pinned = std::path::PathBuf::from(format!("/proc/self/fd/{}", worker.as_raw_fd()));
    Ok((worker, pinned))
}

#[cfg(feature = "activity-queries")]
pub fn installed_queries() -> Result<(), String> {
    let Some((bundle, dev, entry)) = super::package_for::<false>(api::Provider::ActivityQueries)?
    else {
        return Ok(());
    };
    let path = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name(api::live::FILE);
    let (worker, pinned) = pin(&path)?;
    let local = bundle.decode(|data| api::activity::decode_queries(data, &pinned))?;
    entry.check(&local.plan)?;
    let (calls, supervisor) = crate::live::Queries::start(pinned)?;
    let result = show(local, entry, dev, calls);
    supervisor
        .join()
        .map_err(|_| "Linux query supervisor failed")?;
    drop(worker);
    result
}

#[cfg(feature = "activity-trial")]
pub(super) fn compile_plan(root: &Path) -> Result<exact_plan::Plan, String> {
    let compiled = contract::CompileSession::new()
        .compile_path_ported_for_target(&root.join("app.contract"), "linux")
        .map_err(|e| contract::format_compile_errors(&e))?;
    let contract::PortCompiled::Ordinary(plan, _) = compiled else {
        return Err("local activities require an ordinary plan".into());
    };
    Ok(plan)
}

#[cfg(feature = "activity-trial")]
fn load(root: &Path) -> Result<Local, String> {
    let plan = compile_plan(root)?;
    let app = api::activity::compile(root, &plan, false)?;
    api::activity::decode(&api::encode(&app, &plan)?)
}

#[cfg(feature = "activity-trial")]
pub fn run(root: &Path) -> Result<(), String> {
    show(load(root)?, Default::default(), false, ())
}

pub(super) fn connect(placements: Vec<Placement>) -> (Display, impl FnOnce() -> Box<Service>) {
    let (output, inbox) = futures_channel::mpsc::unbounded();
    (Display::new(inbox), move || {
        Box::new(Service::new(placements, output))
    })
}

/// A local send consumes the reply. Only other calls may reach the application.
pub(crate) fn dispatch(
    service: Option<&mut Service>,
    name: &str,
    args: &[Value],
    answer: Answer,
) -> Option<Answer> {
    if !api::activity::is_send(name) {
        return Some(answer);
    }
    match service {
        Some(service) => service.call(name, args, answer),
        None => answer.give(Err("local activities require a presenter".into())),
    }
    None
}

pub(super) fn next_deadline(service: Option<&mut Service>, due: Option<f64>) -> Option<f64> {
    match service.and_then(Service::deadline) {
        Some(next) => Some(due.map_or(next, |at| at.min(next))),
        None => due,
    }
}

fn show(
    Local {
        name,
        images,
        plan,
        placements,
        installed,
        ..
    }: Local,
    entry: super::LaunchUrl,
    dev: bool,
    calls: impl crate::Calls + Send + 'static,
) -> Result<(), String> {
    let (display, service) = connect(placements);
    let options = super::Options {
        entry,
        dev,
        activities: Some(display),
        ..Default::default()
    };
    super::window(name, options, move |font, channels| {
        super::worker::work_session::<false, _>(
            plan,
            false,
            (calls, ()),
            Default::default(),
            images,
            font,
            channels,
            installed.map(|v| v.facts()),
            Some(service()),
        )
    })
}

#[cfg(all(test, feature = "activity-trial"))]
#[path = "../../tests/desktop/activity.rs"]
mod tests;
