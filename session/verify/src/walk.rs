//! The bounded walk: breadth first from each root URL, over the inputs the scene offers in
//! each state (a press on each control that takes one, a scroll to the end of each list and
//! scroll view, and Back). A fork is a replay: each
//! state is reached by building a fresh engine and replaying its inputs from launch.
use crate::canonical::{CanonicalState, ExactStateIndex};
use crate::child::Journal;
use crate::key::{self, Observed};
use crate::scene_checks::{check_pointer_reachability, OccludedControl};
use crate::symmetry::{canonicalize_orbit, OrbitState, OrbitValue, SymmetryReport};
use crate::world::{CallReleases, Released, World};
use crate::{requests, results, urls, Options};
use exact_core_engine::{CanonicalCore, CanonicalCoreOptions, CoreEngine};
use exact_engine_api::{Deadline, Deadlines, Engine, Event, ScrollMotion, Verdict};
use exact_session::{Carries, Provenance, Resolved};
use exact_session_verify_api::{Merge, Walked};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::{self, Display, Formatter};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Instant;

/// Facts this verifier reads from the engine, including inputs that a scene cannot offer.
pub trait Inspect {
    fn pending_more(&self, name: &str) -> bool;
    fn scrollable(&self) -> Vec<u32>;
    fn deadline(&self) -> Option<Deadline>;
    fn scene(&mut self, schema: key::Schema) -> Result<key::Snapshot, String>;
    fn failure_read(
        &mut self,
        target: requests::Target,
        schema: key::Schema,
    ) -> Result<bool, String>;
    fn canonical(&self, options: CanonicalCoreOptions) -> CanonicalCore;
}

impl Inspect for CoreEngine {
    fn pending_more(&self, name: &str) -> bool {
        CoreEngine::pending_more(self, name)
    }
    fn scrollable(&self) -> Vec<u32> {
        CoreEngine::scrollable(self)
    }
    fn deadline(&self) -> Option<Deadline> {
        Deadlines::deadline(self)
    }
    fn scene(&mut self, schema: key::Schema) -> Result<key::Snapshot, String> {
        schema.read(self)
    }
    fn failure_read(
        &mut self,
        target: requests::Target,
        schema: key::Schema,
    ) -> Result<bool, String> {
        requests::failure_read(self, target, schema)
    }
    fn canonical(&self, options: CanonicalCoreOptions) -> CanonicalCore {
        CoreEngine::canonical(self, options)
    }
}

/// One input the walk issues, as the record names a target by node.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Open(String),
    Press(u32),
    /// A scroll to the end of a list or scroll view, which runs its edge actions.
    Scroll(u32),
    Back,
    Timer(f64),
}

impl Input {
    /// The event that issues it after an open.
    pub fn event(&self) -> Option<Event> {
        match self {
            Input::Open(_) => None,
            Input::Press(node) => Some(Event::Press { node: *node }),
            Input::Scroll(node) => {
                Some(Event::Scroll { node: *node, motion: ScrollMotion::End, position: None })
            }
            Input::Back => Some(Event::Back),
            Input::Timer(by_ms) => Some(Event::Clock { by_ms: Some(*by_ms) }),
        }
    }
}

impl Display for Input {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Input::Open(url) => write!(f, "open {url}"),
            Input::Press(node) => write!(f, "press node {node}"),
            Input::Scroll(node) => write!(f, "scroll node {node} to its end"),
            Input::Back => write!(f, "back"),
            Input::Timer(by_ms) => write!(f, "clock +{by_ms}"),
        }
    }
}

/// A state the walk visited: the inputs that first reached it, and what it showed.
pub struct Seen {
    pub path: Vec<Input>,
    pub observed: Observed,
    pub writes: BTreeMap<String, String>,
    pub parent: Option<usize>,
    pub action: Option<String>,
    pub occluded: Vec<OccludedControl>,
    deadline: Option<Deadline>,
}

/// Static symmetry context attached when an app declares opaque `Id<T>` slots (`LLP 1196` D2a).
#[derive(Clone, Debug)]
pub struct SymmetryContext {
    pub report: SymmetryReport,
    /// Map from state slot name -> opaque `Id<Entity>` tag.
    pub id_slots: BTreeMap<String, String>,
}

pub struct Walk {
    pub states: Vec<Seen>,
    /// Each root URL whose open was refused, with why.
    pub refused: Vec<(String, String)>,
    /// Each input sequence on which the engine panicked, with its message.
    pub panicked: Vec<(Vec<Input>, String)>,
    /// Each input sequence whose last input the engine refused, with why.
    pub declined: Vec<(Vec<Input>, String)>,
    pub walked: Walked,
    pub scene_limits: Vec<String>,
    /// V13 orbit symmetry scope when `Merge::ExactState` ran with eligible `Id<T>` symmetry.
    pub orbit_scope: Option<String>,
    pub urls: urls::Checks,
    pub requests: requests::Checks,
    pub results: results::Checks,
    #[cfg(test)]
    timer_steps: u64,
}

#[derive(Default)]
struct Found {
    states: Vec<Seen>,
    refused: Vec<(String, String)>,
    panicked: Vec<(Vec<Input>, String)>,
    declined: Vec<(Vec<Input>, String)>,
    queue: VecDeque<usize>,
    seen: BTreeSet<(u64, Option<(u64, u64)>)>,
    exact: ExactStateIndex,
    exact_degraded: BTreeSet<String>,
    orbit_max_k: BTreeMap<String, usize>,
    orbit_max_stored: usize,
    events: u64,
    cut: u64,
    #[cfg(test)]
    timer_steps: u64,
    urls: urls::Checks,
    requests: requests::Checks,
    results: results::Checks,
}

fn canonical_options(seed: Option<crate::Seed>) -> CanonicalCoreOptions {
    CanonicalCoreOptions {
        include_raw_epoch_seed: seed == Some(crate::Seed::ExactRawEpoch),
        omit_stamp_relation_seed: seed == Some(crate::Seed::ExactOmitStampRelation),
        omit_first_slot_seed: seed == Some(crate::Seed::ExactLossySlot),
        omit_cached_resources_seed: seed == Some(crate::Seed::ExactOmitCachedResources),
        force_opaque_seed: seed == Some(crate::Seed::ExactForceOpaque),
        quadratic_rescan_seed: seed == Some(crate::Seed::ExactQuadraticRescan),
    }
}

/// What one replay gave: the state with its path, why it reached none, or nothing when the
/// engine panicked (kept apart).
struct Fork<E: Engine> {
    observed: Observed,
    writes: BTreeMap<String, String>,
    action: Option<String>,
    occluded: Vec<OccludedControl>,
    engine: E,
    released: Released<E::Capability>,
    declined_last: Option<String>,
}

type Ran<E> = Option<Result<(Vec<Input>, Fork<E>), String>>;

pub struct Context<'a> {
    pub router: &'a str,
    pub journal: &'a Journal,
    pub urls: &'a urls::Projection<'a>,
    pub plan: &'a exact_plan::Plan,
    pub schema: key::Schema,
    pub symmetry: Option<SymmetryContext>,
}

impl<'a> Context<'a> {
    pub fn new(
        router: &'a str,
        journal: &'a Journal,
        urls: &'a urls::Projection<'a>,
        plan: &'a exact_plan::Plan,
    ) -> Self {
        Self { router, journal, urls, plan, schema: key::Schema::of(plan), symmetry: None }
    }

    pub fn with_symmetry(mut self, sym: SymmetryContext) -> Self {
        self.symmetry = Some(sym);
        self
    }

    pub fn probe<T>(&self, name: &str, run: impl FnOnce() -> T) -> Result<T, String> {
        if let Some(why) = self.journal.panicked(name) {
            return Err(format!("the engine panicked ({why})"));
        }
        self.journal.fork(name);
        let result = catch_unwind(AssertUnwindSafe(run));
        self.journal.done();
        result.map_err(|_| "the engine panicked".into())
    }
}

impl Found {
    /// [`run`], keeping a panic of the engine as what that path does.
    fn run<E, M>(
        &mut self,
        make: &M,
        world: &mut World,
        path: Vec<Input>,
        ctx: &Context<'_>,
        allow_refused: bool,
    ) -> Result<Ran<E>, String>
    where
        E: Engine + Carries + Resolved + Provenance + Inspect,
        M: Fn() -> Result<E, String>,
    {
        // A fork that ended an earlier process (a release build's child) is not run again.
        let named = crate::facts::joined(&path);
        if let Some(message) = ctx.journal.panicked(&named) {
            self.panicked.push((path, message.clone()));
            return Ok(None);
        }
        ctx.journal.fork(&named);
        let ran = catch_unwind(AssertUnwindSafe(|| run(make, world, &path, ctx, allow_refused)));
        ctx.journal.done();
        match ran {
            Ok(ran) => Ok(ran?.map(|reached| (path, reached)).into()),
            Err(panic) => {
                let message = panic.downcast_ref::<String>().cloned();
                let message =
                    message.or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()));
                self.panicked
                    .push((path, message.unwrap_or_else(|| "a panic without a message".into())));
                Ok(None)
            }
        }
    }

    /// Standing merge-falsification replay backstop (LLP 1196 D1a): replay one offered step
    /// from both merged prefixes and verify identical post-step observations and canonical bytes.
    fn check_merge_falsification<E, M>(
        &mut self,
        existing_idx: usize,
        merged_path: &[Input],
        (make, world, ctx): (&M, &mut World, &Context<'_>),
        options: &Options,
    ) where
        E: Engine + Carries + Resolved + Provenance + Inspect,
        M: Fn() -> Result<E, String>,
    {
        let existing = &self.states[existing_idx];
        let probe = existing
            .observed
            .presses
            .first()
            .map(|&n| Input::Press(n))
            .or_else(|| existing.observed.scrolls.first().map(|&n| Input::Scroll(n)))
            .or_else(|| existing.deadline.map(|d| Input::Timer((d.at_ms - d.now_ms).max(0.))))
            .unwrap_or(Input::Back);
        let mut p1 = existing.path.clone();
        p1.push(probe.clone());
        let mut p2 = merged_path.to_vec();
        p2.push(probe.clone());

        let step = |p: &[Input], w: &mut World| -> Result<(Option<String>, u64, Vec<u8>), String> {
            match run(make, w, p, ctx, true)? {
                Ok(fork) => {
                    let c = CanonicalState::from_core(
                        fork.engine.canonical(canonical_options(options.seed)),
                        w.state_key().as_deref(),
                        false,
                    );
                    Ok((fork.declined_last, fork.observed.key, c.bytes))
                }
                Err(why) => Ok((Some(why), 0, Vec::new())),
            }
        };

        match (step(&p1, world), step(&p2, world)) {
            (Ok(a), Ok(b)) if a == b => {}
            _ => {
                self.exact_degraded.insert(format!(
                    "merge falsified: `{}` vs `{}` diverged after `{probe}`",
                    crate::facts::joined(&existing.path),
                    crate::facts::joined(merged_path),
                ));
            }
        }
    }

    /// Keep a state, unless the walk merges it with one it has or its budget is spent.
    fn visit<E, M>(
        &mut self,
        (path, Fork { mut observed, writes, action, occluded, engine, released, declined_last }): (
            Vec<Input>,
            Fork<E>,
        ),
        parent: Option<usize>,
        (make, world, ctx): (&M, &mut World, &Context<'_>),
        options: &Options,
    ) where
        E: Engine + Carries + Resolved + Provenance + Inspect,
        M: Fn() -> Result<E, String>,
    {
        if let Some(why) = declined_last {
            self.declined.push((path.clone(), why));
        }
        let deadline = if ctx.plan.timers.is_empty() { None } else { engine.deadline() };
        let time = deadline.map(|d| (d.at_ms.to_bits(), d.now_ms.to_bits()));
        if options.merge == Merge::Key && !self.seen.insert((observed.key, time)) {
            return;
        }
        if options.merge == Merge::ExactState {
            let force_collision = options.seed == Some(crate::Seed::ExactForceHashCollision);
            let mut canon = CanonicalState::from_core(
                engine.canonical(canonical_options(options.seed)),
                world.state_key().as_deref(),
                force_collision,
            );
            if let Some(sym) = ctx.symmetry.as_ref().filter(|s| s.report.eligible()) {
                let orbit = orbit_state_for(&writes, sym);
                let rep = canonicalize_orbit(&orbit);
                for (entity, k) in &rep.distinct_ids {
                    let e = self.orbit_max_k.entry(entity.clone()).or_insert(0);
                    *e = (*e).max(*k);
                }
                self.orbit_max_stored = self.orbit_max_stored.max(rep.stored_ids);
                if !rep.distinct_ids.is_empty() {
                    canon.bytes.extend_from_slice(&rep.bytes);
                }
            }
            for name in &canon.opaque {
                self.exact_degraded.insert(format!("opaque: {name}"));
            }
            for name in &canon.boundary_violations {
                self.exact_degraded.insert(format!("non-quiescent boundary: {name}"));
            }
            if let Some(existing_idx) = self.exact.lookup_or_insert(canon, self.states.len()) {
                let sample = matches!(
                    options.seed,
                    Some(crate::Seed::ExactForceFalsificationSample | crate::Seed::ExactLossySlot)
                ) || self.exact.merges() <= 8
                    || self.exact.merges() % 16 == 0;
                if sample {
                    self.check_merge_falsification(
                        existing_idx,
                        &path,
                        (make, world, ctx),
                        options,
                    );
                }
                return;
            }
        }
        if self.states.len() as u64 >= options.budget {
            self.cut += 1;
            return;
        }
        self.queue.push_back(self.states.len());
        if options.seed == Some(crate::Seed::SceneSkipsUnread) {
            observed.unread = None;
        }
        let state = Seen { path, observed, writes, parent, action, occluded, deadline };
        self.urls.check(&engine, &state, make, world, ctx, options.seed);
        self.requests.check::<E, M>(&state, &released, make, world, ctx, options.seed);
        self.results.check::<E, M>(&state, &released, make, world, ctx, options);
        self.states.push(state);
    }
}

fn orbit_state_for(writes: &BTreeMap<String, String>, sym: &SymmetryContext) -> OrbitState {
    let mut slots = Vec::new();
    for (name, val) in writes {
        let short = name.rsplit('.').next().unwrap_or(name.as_str());
        if let Some(entity) = sym.id_slots.get(short).or_else(|| sym.id_slots.get(name)) {
            slots.push(OrbitValue::Id { entity: entity.clone(), spelling: val.clone() });
        } else {
            slots.push(OrbitValue::Plain(exact_plan::Value::from(val.as_str())));
        }
    }
    OrbitState { slots, url_params: vec![], requests: vec![], world_events: vec![] }
}

/// Inputs after the open; the root is depth 0.
fn depth(path: &[Input]) -> u32 {
    path.len() as u32 - 1
}

/// Walk from each root within `options`' bound.
pub fn walk<E, M>(
    make: &M,
    world: &mut World,
    roots: &[String],
    ctx: &Context<'_>,
    options: &Options,
) -> Result<Walk, String>
where
    E: Engine + Carries + Resolved + Provenance + Inspect,
    M: Fn() -> Result<E, String>,
{
    let start = Instant::now();
    let mut found = Found::default();
    let allow_refused = options.merge == Merge::ExactState;
    for url in roots {
        let path = vec![Input::Open(url.clone())];
        match found.run(make, world, path, ctx, false)? {
            Some(Ok(reached)) => found.visit(reached, None, (make, world, ctx), options),
            Some(Err(why)) => found.refused.push((url.clone(), why)),
            None => {}
        }
    }
    while let Some(at) = found.queue.pop_front() {
        if depth(&found.states[at].path) >= options.depth {
            continue;
        }
        let state = &found.states[at];
        let presses = state.observed.presses.iter().map(|&n| Input::Press(n));
        let scrolls = state.observed.scrolls.iter().map(|&n| Input::Scroll(n));
        let timer = if options.seed == Some(crate::Seed::TimerSkipsDeadline) {
            None
        } else {
            state.deadline.map(|d| Input::Timer((d.at_ms - d.now_ms).max(0.)))
        };
        #[cfg(test)]
        let duplicate =
            timer.clone().filter(|_| options.seed == Some(crate::Seed::TimerExtraInput));
        #[cfg(not(test))]
        let duplicate = None;
        let offered = presses.chain(scrolls).chain([Input::Back]).chain(timer).chain(duplicate);
        for input in offered.collect::<Vec<_>>() {
            found.events += 1;
            #[cfg(test)]
            if matches!(input, Input::Timer(_)) {
                found.timer_steps += 1;
            }
            let mut path = found.states[at].path.clone();
            path.push(input);
            // Under ExactState, a refused non-open input is visited so non-atomic refusals
            // explore suffix inputs while atomic refusals merge cleanly into their parent.
            match found.run(make, world, path.clone(), ctx, allow_refused)? {
                Some(Ok(reached)) => found.visit(reached, Some(at), (make, world, ctx), options),
                Some(Err(why)) => found.declined.push((path, why)),
                None => {}
            }
        }
    }
    #[cfg(test)]
    let timer_steps = found.timer_steps;
    let Found {
        states,
        refused,
        panicked,
        declined,
        exact_degraded,
        orbit_max_k,
        orbit_max_stored,
        events,
        mut cut,
        urls,
        requests,
        results,
        ..
    } = found;
    if options.seed == Some(crate::Seed::CutClaimsWhole) {
        cut = 0;
    }
    let deepest = states.iter().map(|s| depth(&s.path)).max().unwrap_or(0);
    let mut walked = Walked {
        roots: roots.to_vec(),
        depth: options.depth,
        budget: options.budget,
        states: states.len() as u64,
        deepest,
        events,
        cut,
        merge: options.merge,
        exact_degraded: exact_degraded.into_iter().collect(),
        varied: vec![
            "a press on each control that takes one".into(),
            "a scroll to the end of each list and scroll view".into(),
            "Back".into(),
            "each declared route's URL, opened from launch".into(),
        ],
        fixed: world.fixed(),
        elapsed_ms: start.elapsed().as_millis() as u64,
    };
    let mut orbit_scope = None;
    if options.merge == Merge::ExactState {
        walked.fixed.push(
            "process statics fixed across walk; read-only door journal (`Interim.turns`) excluded"
                .into(),
        );
        if let Some(sym) = ctx.symmetry.as_ref().filter(|s| s.report.eligible()) {
            let k = orbit_max_k.values().copied().max().unwrap_or(0);
            let entities = sym
                .report
                .entities
                .iter()
                .map(|e| format!("Id<{e}>"))
                .collect::<Vec<_>>()
                .join(", ");
            let scope = format!(
                "bounded; symmetric in {entities} up to k={k}, <= {orbit_max_stored} stored ids; assumes runner equivariance under Id<T> renaming"
            );
            walked.fixed.push(scope.clone());
            orbit_scope = Some(scope);
        }
    }
    if !ctx.plan.timers.is_empty() {
        walked.fixed.retain(|what| what != "time");
        walked.fixed.push("the clock moves only to the next deadline".into());
        walked.varied.push("advance to the next engine deadline for declared timers".into());
    }
    let scene_limits = states
        .iter()
        .filter_map(|s| s.observed.unread.as_deref())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|why| format!("unread scene part: {why}"))
        .collect();
    Ok(Walk {
        states,
        refused,
        panicked,
        declined,
        walked,
        scene_limits,
        orbit_scope,
        urls,
        requests,
        results,
        #[cfg(test)]
        timer_steps,
    })
}

/// Build a fresh engine and replay `path`: the state it reaches, or why its last input
/// reached none (a refused open, or an input the engine did not accept). An earlier input
/// that is not accepted is an error: its path was accepted when the walk found it.
fn run<E, M>(
    make: &M,
    world: &mut World,
    path: &[Input],
    ctx: &Context<'_>,
    allow_refused: bool,
) -> Result<Result<Fork<E>, String>, String>
where
    E: Engine + Carries + Resolved + Provenance + Inspect,
    M: Fn() -> Result<E, String>,
{
    let mut engine = make()?;
    let (released, declined_last) = match drive_calls_inner(
        &mut engine,
        world,
        path,
        CallReleases::default(),
        allow_refused,
    )? {
        Ok(done) => done,
        Err(why) => return Ok(Err(why)),
    };
    let _ = engine.resize(exact_engine_api::DEFAULT_VIEWPORT);
    let (observed, writes, action, occluded) =
        observe_full(&mut engine, released.key(), world.state_key().as_deref(), ctx)?;
    Ok(Ok(Fork { observed, writes, action, occluded, engine, released, declined_last }))
}

pub fn observe<E>(engine: &mut E, work: key::Work, ctx: &Context<'_>) -> Result<Observed, String>
where
    E: Engine + Resolved + Provenance + Inspect,
{
    observe_full(engine, work, None, ctx).map(|(obs, ..)| obs)
}

fn observe_full<E>(
    engine: &mut E,
    work: key::Work,
    provider: Option<&[u8]>,
    ctx: &Context<'_>,
) -> Result<(Observed, BTreeMap<String, String>, Option<String>, Vec<OccludedControl>), String>
where
    E: Engine + Resolved + Provenance + Inspect,
{
    let shown = engine.scene(ctx.schema);
    let occluded = match &shown {
        Ok(key::Snapshot::Core(snap)) => check_pointer_reachability(snap, &|_| (0.0, 0.0))
            .occluded
            .into_iter()
            // Require at least one sample to hit a distinct live sibling (not pure off-screen clip).
            .filter(|o| o.hits_observed.iter().any(|h| h.is_some()))
            .collect(),
        _ => vec![],
    };
    let turns = engine.turns(0);
    let action = turns.last().and_then(|t| engine.detail(t.index)).and_then(|d| d.handler);
    let mut writes = BTreeMap::new();
    let mut pairs = Vec::new();
    for t in turns {
        for w in t.writes {
            writes.insert(w.slot.clone(), w.value.clone());
            pairs.push((w.slot, w.value));
        }
    }
    let observed = key::observe(
        engine.url(),
        shown,
        pairs.into_iter(),
        work,
        provider,
        ctx.router,
        engine.scrollable(),
    )?;
    Ok((observed, writes, action, occluded))
}

pub fn drive<E>(
    engine: &mut E,
    world: &mut World,
    path: &[Input],
) -> Result<Result<Released<E::Capability>, String>, String>
where
    E: Engine + Carries + Provenance,
{
    drive_calls(engine, world, path, CallReleases::default())
}

pub fn drive_calls<E>(
    engine: &mut E,
    world: &mut World,
    path: &[Input],
    calls: CallReleases<E::Capability>,
) -> Result<Result<Released<E::Capability>, String>, String>
where
    E: Engine + Carries + Provenance,
{
    Ok(drive_calls_inner(engine, world, path, calls, false)?.map(|(work, _)| work))
}

fn drive_calls_inner<E>(
    engine: &mut E,
    world: &mut World,
    path: &[Input],
    calls: CallReleases<E::Capability>,
    allow_refused: bool,
) -> Result<Result<(Released<E::Capability>, Option<String>), String>, String>
where
    E: Engine + Carries + Provenance,
{
    world.reset();
    let mut work = Released::default();
    work.calls = calls;
    let mut next_turn = 0;
    let mut declined_last = None;
    for (i, input) in path.iter().enumerate() {
        let verdict = match input {
            Input::Open(url) => match engine.open(url) {
                Ok(_) => Verdict::Accepted,
                Err(r) => return Ok(Err(format!("{}: {}", r.detail, r.fix))),
            },
            other => post(engine, other.event().ok_or("an open after launch")?),
        };
        let turns = engine.turns(next_turn);
        let turn = turns.first().map(|t| (t.index, t.verdict));
        next_turn += turns.len() as u64;
        let turned = turn.map(|t| t.1);
        work.latest.clear();
        work.calls.latest.clear();
        world.settle(engine, &mut work)?;
        if i + 1 < path.len() {
            next_turn += engine.turns(next_turn).len() as u64;
        }
        if verdict != Verdict::Accepted || turned != Some(Verdict::Accepted) {
            let refusal = turn.and_then(|(index, _)| engine.detail(index)?.refusal);
            let why = refusal
                .map_or(format!("{verdict:?}, turn {turned:?}"), |r| format!("{turned:?}, {r}"));
            let why = format!("`{input}` was not accepted: {why}");
            if allow_refused && !matches!(input, Input::Open(_)) {
                if i + 1 == path.len() {
                    declined_last = Some(why);
                }
                continue;
            }
            match i + 1 == path.len() {
                true => return Ok(Err(why)),
                false => return Err(format!("the replay diverged: {why}")),
            }
        }
    }
    Ok(Ok((work, declined_last)))
}

pub fn post<E: Engine>(engine: &mut E, event: Event) -> Verdict {
    match engine.post(event) {
        Verdict::Queued => engine.run(),
        refused => refused,
    }
}

#[cfg(test)]
#[path = "walk_tests.rs"]
mod tests;
