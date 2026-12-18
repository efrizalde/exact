//! Shared runner-free `CoreEngine` (`ssr`) test harness for `contract/cli/tests/`
//! (`LLP 1230` Wave 6B). Provides a drop-in `TestRunner<D: DataSource>` over `CoreEngine`
//! plus `DevStyleSnapshot`, `exact-data-seam`, `exact-plan-analysis`, and `exact-plan-observe`.

#![allow(dead_code, unused_imports)]

pub use exact_data_seam::failure::FailureCode;
pub use exact_data_seam::{
    Answer, CallOrigin, DataError, DataSource, Dispatch, FailureKind, Outcome, Overlaid, Reply,
    Request, RequestOut, Response, Store, Work, Write,
};
pub use exact_origin_state::time;
pub use exact_origin_state::time::{Launch, Place, WallTime};
pub use exact_plan::bytecode as vm;
pub use exact_plan::{Items, Value};
pub use exact_plan_analysis::delivery::{BuildAuthority, Delivery};
pub use exact_plan_analysis::page::Page;
pub use exact_plan_analysis::viewport::{
    Contrast, Fold, Posture, Preferences, Viewport, Viewport as AnalysisViewport,
};
pub use exact_plan_analysis::TIMER_FIRE_LIMIT;
pub use exact_plan_kernel_helpers::{
    bridge,
    bridge::icon_of,
    decorations, design,
    head::Head,
    uses::{uses, Capability, Uses},
};

use exact_core_engine::{Capability as EngineCapability, CoreEngine, DevStyleSnapshot, HostInputs};
use exact_core_plan::native_tables::NativeTables;
use exact_engine_api::{
    CallFailure, CallFailureKind, Calls, Engine, Measurement, Metrics, Reply as EngineReply,
    StyledPlatform, Ticket, Verdict, Viewport as EngineViewport,
};
use exact_kernel_style::style::roles;
use exact_kernel_style::PropId;
use exact_plan::{EventKind, Plan};
use exact_route::Router;
use std::collections::BTreeMap;

#[path = "test_kernel.rs"]
mod test_kernel;
#[path = "window.rs"]
mod window;
pub use test_kernel::{Frame, Kernel, NodeRef, Offer, SortedMap, TestKernel, TestNodeRef, ViewId};

pub struct Mono;
impl StyledPlatform for Mono {
    fn measure(&self, r: &Measurement<'_>) -> Metrics {
        use exact_kernel_style::mono_text::{
            FromStyleRows as _, Monospace, Paragraph, TextRun, TextStyle,
        };
        let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
        let size = r.runs[0].style.font_size;
        let runs = [TextRun::new(
            &text,
            TextStyle {
                font_size: size,
                ..TextStyle::from_style(&Default::default())
            },
        )];
        let m = Monospace::default().measure(
            &runs,
            &Paragraph::from_style(&Default::default()),
            r.width,
        );
        Metrics::new(m.width, m.height, m.first_baseline.unwrap_or(0.))
    }
}

pub fn from_plan_viewport(
    plan: Plan,
    session: u64,
    viewport: EngineViewport,
) -> Result<CoreEngine, String> {
    build_engine(plan, session, viewport, None)
}

fn build_engine(
    plan: Plan,
    session: u64,
    viewport: EngineViewport,
    native: Option<&'static NativeTables>,
) -> Result<CoreEngine, String> {
    let column = exact_kernel_style::style::metrics::column();
    let mut links = exact_core_link::dynamic(column);
    links.native = native.or(links.native);
    links.property_mask = (links.property_mask & !exact_core_plan::TABS)
        | exact_core_plan::tabs(&plan)
        | exact_core_plan::IMAGES
        | exact_core_plan::CONTROLS;
    links.regions = Some(exact_core_plan::delivering(
        exact_core_plan::tab_regions_with::<
            {
                exact_core_plan::UNREAD_ROWS
                    | exact_core_plan::GUARD_CALLS
                    | exact_core_plan::IMAGES
                    | exact_core_plan::CONTROLS
            },
        >()
        .with_descriptions(),
        |program, p, region, scope, kept| {
            exact_core_plan::delivered_tabs(program, p, region, scope, kept, |p, region| {
                exact_core_plan::delivered_regions(p)
                    .into_iter()
                    .find(|fed| fed.0 == region)
                    .map(|fed| fed.1)
            })
        },
    ));
    if let Some(routes) = links.routes {
        links.routes = Some(exact_core_engine::session_routes(routes));
    }
    CoreEngine::selected(
        plan,
        session,
        HostInputs {
            viewport,
            platform: Box::new(Mono),
            column,
        },
        links,
    )
}

#[derive(Clone, Debug, PartialEq)]
pub enum ControlValue {
    Text(String),
    Checked(bool),
    Number(f64),
}

impl From<&str> for ControlValue {
    fn from(s: &str) -> Self {
        Self::Text(s.into())
    }
}
impl From<String> for ControlValue {
    fn from(s: String) -> Self {
        Self::Text(s)
    }
}
impl From<bool> for ControlValue {
    fn from(b: bool) -> Self {
        Self::Checked(b)
    }
}
impl From<f64> for ControlValue {
    fn from(n: f64) -> Self {
        Self::Number(n)
    }
}

impl ControlValue {
    fn into_plan_value(self) -> Value {
        match self {
            Self::Text(s) => Value::str(&s),
            Self::Checked(b) => Value::Bool(b),
            Self::Number(n) => Value::Number(n),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct KeyboardEvent {
    pub key: String,
    pub alt: bool,
    pub ctrl: bool,
    pub meta: bool,
    pub shift: bool,
    pub code: String,
    pub repeat: bool,
    pub is_composing: bool,
}

impl KeyboardEvent {
    pub fn chord(mut key: &str) -> Self {
        let mut event = Self::default();
        while let Some((modifier, rest)) = key.split_once('+').filter(|(_, rest)| !rest.is_empty())
        {
            match modifier {
                "Alt" => event.alt = true,
                "Control" => event.ctrl = true,
                "Meta" => event.meta = true,
                "Shift" => event.shift = true,
                _ => break,
            }
            key = rest;
        }
        event.key = key.into();
        event
    }
}

#[derive(Clone, Debug, Default)]
pub struct ScrollEvent {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub client_width: f64,
    pub client_height: f64,
}

#[derive(Clone, Debug)]
pub enum Event {
    Press,
    Longpress,
    Dblclick,
    Contextmenu,
    Submit,
    Focus,
    Blur,
    Close,
    Load,
    Message(String),
    Media(EventKind, String),
    Input(ControlValue),
    Change(ControlValue),
    Hover(bool),
    Key(KeyboardEvent),
    Keyup(KeyboardEvent),
    Keycapture(KeyboardEvent),
    Focusin {
        within: bool,
    },
    Focusout {
        within: bool,
    },
    Scroll(ScrollEvent),
    Scrollend,
    Scrolldragstart,
    Swiperight,
    Swipeleft,
    Reachstart,
    Reachend,
    Navigate(String),
    Pan(f64, f64),
    PanRelease(f64, f64),
    Heightrelease(f64, f64),
    ReorderDrop {
        item: String,
        before: Option<String>,
    },
    Intersect {
        is_intersecting: bool,
        intersection_ratio: f64,
    },
    Custom(EventKind, Vec<Value>),
}

#[derive(Clone, Debug, Default)]
pub struct Advanced {
    pub receipts: Vec<()>,
    pub now_ms: f64,
    pub error: Option<String>,
}

impl Event {
    pub fn scroll_payload(raw: &str) -> Option<Self> {
        let parts: Vec<f64> = raw
            .split(',')
            .map(|s| s.trim().parse::<f64>().ok())
            .collect::<Option<Vec<_>>>()?;
        if parts.len() != 6 || parts.iter().any(|x| !x.is_finite()) {
            return None;
        }
        if parts[2] < 0.0 || parts[3] < 0.0 || parts[4] < 0.0 || parts[5] < 0.0 {
            return None;
        }
        Some(Self::Scroll(ScrollEvent {
            left: parts[0],
            top: parts[1],
            width: parts[2],
            height: parts[3],
            client_width: parts[4],
            client_height: parts[5],
        }))
    }

    pub fn key(spec: &str) -> Self {
        Self::Key(KeyboardEvent::chord(spec))
    }

    pub fn of_host_kind(kind: u32, payload: &str) -> Result<Self, &'static str> {
        match kind {
            21 => {
                let mut parts = payload.splitn(5, '\n');
                let formats = parts.next().ok_or("invalid Markdown selection")?;
                let mixed = match parts.next().ok_or("invalid Markdown selection")? {
                    "0" => false,
                    "1" => true,
                    _ => return Err("invalid Markdown selection"),
                };
                let unavailable = parts.next().ok_or("invalid Markdown selection")?;
                let atom = parts.next().ok_or("invalid Markdown selection")?;
                let link = parts.next().ok_or("invalid Markdown selection")?;
                let tokens = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' ');
                if !tokens(formats) || !tokens(unavailable) {
                    return Err("invalid Markdown selection");
                }
                let rec = Value::record(vec![
                    Value::str(formats),
                    Value::Bool(mixed),
                    Value::str(link),
                    Value::str(unavailable),
                    Value::str(atom),
                ]);
                Ok(Self::Custom(EventKind::Select, vec![rec]))
            }
            50 => {
                let (old, new) = payload.split_once(',').ok_or("invalid toggle event")?;
                if ![old, new].iter().all(|s| matches!(*s, "open" | "closed")) {
                    return Err("invalid toggle event");
                }
                let rec = Value::record(vec![Value::str(old), Value::str(new)]);
                Ok(Self::Custom(EventKind::Toggle, vec![rec]))
            }
            59 => {
                let mut lines = payload.splitn(4, '\n');
                let first = lines.next().ok_or("invalid atom press")?;
                let mut head = first.split(',');
                let start: f64 = head
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or("invalid atom press")?;
                let end: f64 = head
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or("invalid atom press")?;
                let mods = head.next().ok_or("invalid atom press")?;
                if head.next().is_some() {
                    return Err("invalid atom press");
                }
                let kind_name = lines.next().ok_or("invalid atom press")?;
                let href = lines.next().ok_or("invalid atom press")?;
                let source = lines.next().ok_or("invalid atom press")?;
                let whole = |n: f64| n.is_finite() && n >= 0.0 && n.fract() == 0.0;
                let fits = whole(start)
                    && whole(end)
                    && start < end
                    && (end - start) as usize == source.encode_utf16().count();
                if !fits || kind_name.is_empty() {
                    return Err("invalid atom press");
                }
                let shift = mods.contains("Shift");
                let ctrl = mods.contains("Control");
                let alt = mods.contains("Alt");
                let meta = mods.contains("Meta");
                let rec = Value::record(vec![
                    Value::str(kind_name),
                    Value::str(source),
                    Value::str(href),
                    Value::Number(start),
                    Value::Number(end),
                    Value::Bool(shift),
                    Value::Bool(ctrl),
                    Value::Bool(alt),
                    Value::Bool(meta),
                ]);
                Ok(Self::Custom(EventKind::Atompress, vec![rec]))
            }
            _ => Err("unknown event kind"),
        }
    }
}

/// String-backed test error preserving `RunnerError` match arms.
pub type RunnerError = String;

/// Minimal commit receipt returned by `act` / `dispatch` in tests inspecting layout flags.
#[derive(Clone, Debug, Default)]
pub struct CommitReceipt {
    pub epoch: u64,
    pub layout_invalidated: bool,
}

#[derive(Clone, Debug)]
pub struct PendingRequest {
    pub ticket: Ticket,
    pub target: String,
    pub request: Request,
    pub forced: bool,
}

struct SourceCall {
    target: String,
    source: String,
    args: Items,
}

struct InFlight {
    cap: EngineCapability,
    call: Option<SourceCall>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub name: String,
    pub args: Vec<Value>,
}

#[derive(Clone, Debug, Default)]
pub struct CollectionSnapshot {
    pub view: ViewId,
    pub count: usize,
}

#[derive(Clone, Debug)]
pub struct IntersectDue {
    pub view: ViewId,
    pub is_intersecting: bool,
    pub intersection_ratio: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Carried {
    pub router: Option<Router>,
    pub slots: BTreeMap<String, Value>,
    pub store: Vec<(String, Vec<u8>)>,
}

/// Drop-in `Runner<D>` replacement built over `CoreEngine` (`ssr`) + `DevStyleSnapshot`.
pub struct Runner<D: DataSource = ()> {
    pub engine: CoreEngine,
    pub data: D,
    roles: roles::Installed,
    snapshot: DevStyleSnapshot,
    kernel: TestKernel,
    store: Store,
    pending_http: Vec<PendingRequest>,
    in_flight: BTreeMap<Ticket, InFlight>,
    viewport: AnalysisViewport,
    page: Page,
    display_scale: f32,
    last_url: String,
    last_top: u64,
    route_changed: bool,
    ahead: Option<String>,
    stalled_queues: BTreeMap<usize, Vec<Value>>,
    presenting_frames: bool,
}

impl<D: DataSource> Runner<D> {
    pub fn boot(
        plan: Plan,
        data: D,
        _kernel: TestKernel,
        viewport: AnalysisViewport,
        url: &str,
    ) -> Result<Self, String> {
        Self::boot_internal(plan, data, viewport, url, None, Vec::new(), None)
    }

    pub fn boot_native(
        plan: Plan,
        data: D,
        viewport: AnalysisViewport,
        url: &str,
        native: &'static NativeTables,
    ) -> Result<Self, String> {
        Self::boot_internal(plan, data, viewport, url, None, Vec::new(), Some(native))
    }

    pub fn boot_stored(
        plan: Plan,
        data: D,
        _kernel: TestKernel,
        store_entries: Vec<(String, Vec<u8>)>,
        viewport: AnalysisViewport,
        url: &str,
    ) -> Result<Self, String> {
        Self::boot_internal(plan, data, viewport, url, None, store_entries, None)
    }

    pub fn boot_carrying(
        plan: Plan,
        data: D,
        _kernel: TestKernel,
        carried: &Carried,
        viewport: AnalysisViewport,
        url: &str,
    ) -> Result<Self, String> {
        Self::boot_internal(
            plan,
            data,
            viewport,
            url,
            carried.router.clone(),
            carried.store.clone(),
            None,
        )
    }

    fn boot_internal(
        plan: Plan,
        data: D,
        viewport: AnalysisViewport,
        url: &str,
        carried_router: Option<Router>,
        store_entries: Vec<(String, Vec<u8>)>,
        native: Option<&'static NativeTables>,
    ) -> Result<Self, String> {
        let vp = EngineViewport {
            width: viewport.width as f32,
            height: viewport.height as f32,
            font: 16.0,
        };
        // Bind the candidate during boot. Install it only after the engine
        // accepts it, so a refused candidate leaves the live session intact.
        let roles = roles::Installed::new(roles::Roles::new(bridge::role_overrides(&plan)));
        let _scope = roles::bind(roles.roles());
        let mut engine = build_engine(plan, 1, vp, native)?;
        if viewport.preferences.bits() != 0 {
            Self::apply_preferences(&mut engine, viewport.preferences)?;
        }
        window::open(&mut engine, url, carried_router)?;
        let store = Store::new(data.grants(), store_entries);
        let snapshot = engine.style_snapshot()?;
        let kernel = TestKernel::from_tree(snapshot.tree().clone());
        let last_url = engine.url();
        let last_top = engine
            .committed_router()
            .and_then(|r| exact_route::top(&r).map(|e| e.id))
            .unwrap_or(0);
        let mut runner = Self {
            roles,
            engine,
            data,
            snapshot,
            kernel,
            store,
            pending_http: Vec::new(),
            in_flight: BTreeMap::new(),
            viewport,
            page: Page::default(),
            display_scale: 1.0,
            last_url,
            last_top,
            route_changed: true,
            ahead: None,
            stalled_queues: BTreeMap::new(),
            presenting_frames: false,
        };
        runner.pump_data();
        runner.refresh();
        runner.roles.install();
        Ok(runner)
    }

    fn refresh(&mut self) {
        let _scope = self.bind_roles();
        self.pump_data();
        // Flush any pending CoreEngine delta so `numbers` / `sites` reflect newly mounted nodes.
        while let Ok(Some(rev)) = self.engine.take_revision() {
            let _ = self.engine.acknowledge(exact_engine_api::Acknowledgement {
                session: rev.header.session,
                generation: rev.header.generation,
                revision: rev.header.revision,
            });
        }
        self.snapshot = self.engine.style_snapshot().expect("style_snapshot");
        let mut prev_env = self.kernel.env();
        self.kernel = TestKernel::from_tree(self.snapshot.tree().clone());
        let env = self.kernel.env();
        prev_env.root_font_size = env.root_font_size;
        if prev_env != env {
            let _ = self.kernel.set_env(prev_env);
        }
        self.kernel
            .set_bold_text(self.viewport.preferences.bold_text);
        if (self.display_scale - 1.0).abs() > f32::EPSILON {
            let _ = self.kernel.set_display_scale(self.display_scale);
        }
        let url = self.engine.url();
        let top = self
            .engine
            .committed_router()
            .and_then(|r| exact_route::top(&r).map(|e| e.id))
            .unwrap_or(0);
        if url != self.last_url || top != self.last_top {
            self.last_url = url;
            self.last_top = top;
            self.route_changed = true;
        }
    }

    fn pump_data(&mut self) {
        for _ in 0..32 {
            for ticket in self.engine.take_cancelled() {
                self.in_flight.remove(&ticket);
            }
            for work in self.engine.take_work() {
                let ticket = work.capability.ticket();
                self.in_flight.insert(
                    ticket,
                    InFlight {
                        cap: work.capability,
                        call: None,
                    },
                );
                let mut req = Request::get(&work.url);
                req.method = work.method;
                req.headers = work.headers;
                req.body = work.body;
                self.pending_http.push(PendingRequest {
                    ticket,
                    target: work.target,
                    request: req,
                    forced: work.forced,
                });
            }
            let calls = self.engine.take_calls();
            if calls.is_empty() {
                break;
            }
            for call in calls {
                let Ok(Value::List(items)) = Value::from_bytes(&call.args) else {
                    panic!("invalid arguments for {}", call.source);
                };
                let answer = self.data.answer(&mut self.store, &call.source, &items);
                let source = SourceCall {
                    target: call.target,
                    source: call.source,
                    args: items,
                };
                self.answer_call(call.capability, source, answer);
            }
        }
    }

    // A source may ask for more than one request before returning its typed reply.
    fn answer_call(
        &mut self,
        cap: EngineCapability,
        call: SourceCall,
        answer: Result<Answer, DataError>,
    ) -> Option<Verdict> {
        let result = match answer {
            Ok(Answer::Now(value)) => Ok(value.to_bytes()),
            Ok(Answer::Later(request)) => {
                let ticket = cap.ticket();
                self.pending_http.push(PendingRequest {
                    ticket,
                    target: call.target.clone(),
                    request,
                    forced: false,
                });
                self.in_flight.insert(
                    ticket,
                    InFlight {
                        cap,
                        call: Some(call),
                    },
                );
                return None;
            }
            Err(error) => {
                let kind = match error {
                    DataError::UnknownSource(_) => CallFailureKind::UnknownSource,
                    DataError::BadArguments(_) => CallFailureKind::BadArguments,
                    _ => CallFailureKind::Unavailable,
                };
                Err(CallFailure::new(kind, format!("{error:?}")))
            }
        };
        Some(self.engine.deliver(&cap, EngineReply::Called(result)))
    }

    pub fn plan(&self) -> &Plan {
        self.engine.plan()
    }

    pub fn kernel(&self) -> &TestKernel {
        &self.kernel
    }

    pub fn kernel_mut(&mut self) -> &mut TestKernel {
        &mut self.kernel
    }

    /// Map a snapshot `ViewId` back to its stable live `CoreEngine` node ID.
    pub fn core_node(&self, view: ViewId) -> exact_engine_api::Node {
        self.snapshot.map_back(view)
    }

    pub fn roots(&self) -> Vec<ViewId> {
        self.kernel.roots()
    }

    pub fn data(&mut self) -> &mut D {
        &mut self.data
    }

    pub fn data_ref(&self) -> &D {
        &self.data
    }

    pub fn site_of(&self, view: ViewId) -> Option<(exact_plan::NodesId, ())> {
        self.snapshot.view_site(view).map(|s| (s, ()))
    }

    pub fn handlers(&self) -> SortedMap<ViewId, Vec<EventKind>> {
        let mut map = SortedMap::new();
        let k = &self.kernel;
        let mut stack = k.roots();
        while let Some(view) = stack.pop() {
            let events = self.snapshot.handlers_of_view(view);
            if !events.is_empty() {
                map.insert(view, events);
            }
            if let Some(node) = k.node(view) {
                stack.extend(node.children());
            }
        }
        map
    }

    pub fn bind_roles(&self) -> roles::RolesScope {
        roles::bind(self.roles.roles())
    }

    pub fn set_full_evaluation(&mut self, _full: bool) {}

    pub fn top_layer(&self, _ids: &[ViewId]) {}

    pub fn host_root_font_size(&self) -> f64 {
        f64::from(self.engine.viewport_sample().font)
    }

    pub fn collections(&self) -> Vec<CollectionSnapshot> {
        let mut out = Vec::new();
        for row in self.kernel.tree().preorder_nodes() {
            if let Some(c) = self.snapshot.collection(row.id) {
                out.push(CollectionSnapshot {
                    view: row.id,
                    count: c.count,
                });
            }
        }
        out
    }

    pub fn intersect_due(&self) -> Vec<IntersectDue> {
        let mut out = Vec::new();
        for row in self.kernel.tree().preorder_nodes() {
            if self
                .snapshot
                .handlers_of_view(row.id)
                .contains(&EventKind::Intersect)
            {
                out.push(IntersectDue {
                    view: row.id,
                    is_intersecting: true,
                    intersection_ratio: 1.0,
                });
            }
        }
        out
    }

    pub fn intersect_delivered(&mut self, _entry: &IntersectDue) -> bool {
        true
    }

    pub fn store_changed(&mut self, entries: Vec<(String, Vec<u8>)>) -> Result<(), String> {
        self.store.refresh_snapshot(entries);
        self.refresh();
        Ok(())
    }

    pub fn slot(&self, name: &str) -> Option<&Value> {
        self.engine.slot_by_name(name)
    }

    pub fn derive(&self, name: &str) -> Option<&Value> {
        self.engine.derive_by_name(name)
    }

    pub fn resource(&self, name: &str) -> Option<&Value> {
        self.engine.resource_by_name(name)
    }

    pub fn resource_args(&self, name: &str) -> Option<&[Value]> {
        self.engine.resource_args_by_name(name)
    }

    pub fn head(&self) -> Head {
        self.snapshot.head()
    }

    pub fn inactive(&self, view: ViewId) -> bool {
        self.snapshot.inactive(view)
    }

    pub fn handlers_of(&self, view: ViewId) -> Vec<EventKind> {
        self.snapshot.handlers_of_view(view)
    }

    pub fn journal(&self) -> impl Iterator<Item = &str> {
        self.engine
            .session_journal()
            .iter()
            .map(String::as_str)
            .chain(self.snapshot.journal())
    }

    pub fn now_ms(&self) -> f64 {
        self.engine.now_ms()
    }

    pub fn timer_due_ms(&self) -> Option<f64> {
        if self.presenting_frames && self.plan().timers.iter().all(|t| t.frame) {
            return None;
        }
        exact_engine_api::Deadlines::deadline(&self.engine).map(|d| d.at_ms)
    }

    pub fn wants_frames(&self) -> bool {
        self.plan().timers.iter().any(|t| t.frame)
    }

    pub fn present_frames(&mut self, presenting: bool) {
        self.presenting_frames = presenting;
    }

    pub fn frame(&mut self, at_ms: f64) -> Advanced {
        let before = self.engine.turns(0).len();
        let mut fired = 0usize;
        if let Some(d) = exact_engine_api::Deadlines::deadline(&self.engine) {
            let verdict = self.engine.clock_to(d.at_ms);
            self.refresh();
            let after = self.engine.turns(0).len();
            fired = after.saturating_sub(before).max(1);
            if at_ms > self.engine.now_ms() {
                // Seek clock to frame timestamp without firing extra virtual frames.
            }
            return Advanced {
                receipts: vec![(); fired],
                now_ms: self.engine.now_ms().max(at_ms),
                error: (verdict != Verdict::Accepted).then(|| format!("{verdict:?}")),
            };
        }
        Advanced {
            receipts: vec![(); fired],
            now_ms: self.engine.now_ms(),
            error: None,
        }
    }

    pub fn advance_timed(&mut self, cutoff_ms: f64) -> Advanced {
        if self.presenting_frames && self.plan().timers.iter().all(|t| t.frame) {
            return Advanced {
                receipts: Vec::new(),
                now_ms: cutoff_ms,
                error: None,
            };
        }
        let before = self.engine.next_turn_index();
        let verdict = self.engine.clock_to(cutoff_ms);
        let fired = self
            .engine
            .turns(before)
            .iter()
            .filter(|turn| {
                turn.verdict == Verdict::Accepted
                    && matches!(
                        turn.cause,
                        exact_engine_api::Cause::Event(exact_engine_api::Event::Clock { .. })
                    )
            })
            .count();
        if fired > 0 {
            let plural = if fired == 1 { "" } else { "s" };
            self.engine
                .push_log(format!("advance → {fired} timer{plural} fired"));
        }
        self.refresh();
        Advanced {
            receipts: vec![(); fired],
            now_ms: self.engine.now_ms(),
            error: (verdict != Verdict::Accepted).then(|| format!("{verdict:?}")),
        }
    }

    pub fn viewport(&self) -> AnalysisViewport {
        self.viewport
    }

    pub fn page(&self) -> Page {
        self.page
    }

    pub fn root_font_size(&self) -> f64 {
        f64::from(self.kernel.env().root_font_size)
    }

    pub fn set_root_font_size(&mut self, px: f64) -> Result<Option<()>, String> {
        let mut sample = self.engine.viewport_sample();
        sample.font = px as f32;
        let before = self.root_font_size();
        match self.engine.resize_with_sample(sample) {
            Verdict::Accepted => self.refresh(),
            Verdict::Idle => return Ok(None),
            verdict => return Err(format!("root font refused: {verdict:?}")),
        }
        Ok((self.root_font_size() != before).then_some(()))
    }

    pub fn set_display_scale(&mut self, scale: f64) -> Result<Option<()>, String> {
        let s = scale as f32;
        if !s.is_finite() || s <= 0.0 {
            return Err("invalid display scale".into());
        }
        self.display_scale = s;
        self.kernel.set_display_scale(s)?;
        Ok(Some(()))
    }

    pub fn set_viewport(&mut self, width: f64, height: f64) -> Result<Option<()>, String> {
        self.viewport.width = width;
        self.viewport.height = height;
        let _ = self.engine.resize(EngineViewport {
            width: width as f32,
            height: height as f32,
            font: self.engine.viewport_sample().font,
        });
        self.refresh();
        Ok(Some(()))
    }

    fn apply_preferences(engine: &mut CoreEngine, prefs: Preferences) -> Result<Verdict, String> {
        let mut sample = engine.viewport_sample();
        sample.preferences = prefs.bits();
        match engine.resize_with_sample(sample) {
            verdict @ (Verdict::Accepted | Verdict::Idle) => Ok(verdict),
            verdict => Err(format!("preferences refused: {verdict:?}")),
        }
    }

    pub fn set_preferences(&mut self, prefs: Preferences) -> Result<Option<CommitReceipt>, String> {
        if self.viewport.preferences == prefs {
            return Ok(None);
        }
        let verdict = Self::apply_preferences(&mut self.engine, prefs)?;
        self.viewport.preferences = prefs;
        if verdict == Verdict::Accepted {
            self.refresh();
        } else {
            self.kernel.set_bold_text(prefs.bold_text);
        }
        Ok(Some(CommitReceipt {
            epoch: self.engine.turns(0).len() as u64 + 1,
            layout_invalidated: true,
        }))
    }

    pub fn set_bold_text(&mut self, bold: bool) -> Result<Option<CommitReceipt>, String> {
        let mut prefs = self.viewport.preferences;
        if prefs.bold_text == bold {
            return Ok(None);
        }
        prefs.bold_text = bold;
        self.set_preferences(prefs)
    }

    pub fn set_page(&mut self, page: Page) -> Result<Option<()>, String> {
        if self.page == page {
            return Ok(None);
        }
        let verdict = self
            .engine
            .update_host_facts(|facts| facts.window_page = Some(page));
        if verdict != Verdict::Accepted {
            return Err(format!("{verdict:?}"));
        }
        self.page = page;
        self.refresh();
        Ok(Some(()))
    }

    pub fn set_fold(&mut self, fold: exact_engine_api::ViewportFold) -> Result<(), String> {
        let mut sample = self.engine.viewport_sample();
        sample.fold = fold;
        let verdict = self.engine.resize_with_sample(sample);
        if verdict != Verdict::Accepted {
            return Err(format!("fold refused: {verdict:?}"));
        }
        self.viewport.fold = Fold {
            posture: Posture::from_bits(fold.posture.into()),
            cols: fold.cols.into(),
            rows: fold.rows.into(),
        };
        self.refresh();
        self.kernel.set_segments(
            fold.cols,
            fold.rows,
            fold.segments[..usize::from(fold.segment_count)]
                .iter()
                .map(|r| exact_kernel_style::Rect::new(r.x, r.y, r.width, r.height))
                .collect(),
        )?;
        Ok(())
    }

    pub fn take_commands(&mut self) -> Vec<Command> {
        self.engine
            .drain_session_commands()
            .into_iter()
            .map(|(name, args)| Command { name, args })
            .collect()
    }

    pub fn take_requests(&mut self) -> Vec<PendingRequest> {
        self.pump_data();
        std::mem::take(&mut self.pending_http)
    }

    pub fn pending(&self) -> Vec<(String, Ticket)> {
        self.pending_http
            .iter()
            .map(|r| (r.request.url.clone(), r.ticket))
            .collect()
    }

    pub fn holds(&self, ticket: Ticket) -> bool {
        self.in_flight
            .get(&ticket)
            .is_some_and(|pending| self.engine.admits_reply(&pending.cap).is_ok())
    }

    pub fn fulfill(&mut self, ticket: Ticket, outcome: Outcome) -> Result<Option<()>, String> {
        let Some(InFlight { cap, call }) = self.in_flight.remove(&ticket) else {
            return Ok(None);
        };
        let verdict = if let Some(call) = call {
            if self.engine.admits_reply(&cap).is_err() {
                return Ok(None);
            }
            let answer = self
                .data
                .parse(&mut self.store, &call.source, &call.args, outcome);
            let Some(verdict) = self.answer_call(cap, call, answer) else {
                return Ok(None);
            };
            verdict
        } else {
            let reply = match outcome {
                Outcome::Response(Response {
                    status,
                    headers,
                    body,
                }) => EngineReply::Response {
                    status,
                    headers,
                    body,
                },
                Outcome::Failed { kind, message } => EngineReply::Failed {
                    kind: match kind {
                        FailureKind::Network => exact_engine_api::FailureKind::Network,
                        FailureKind::Timeout => exact_engine_api::FailureKind::Timeout,
                        FailureKind::Refused => exact_engine_api::FailureKind::Refused,
                        _ => exact_engine_api::FailureKind::Status,
                    },
                    message,
                },
                other => return Err(format!("unsupported outcome: {other:?}")),
            };
            self.engine.deliver(&cap, reply)
        };
        self.refresh();
        if verdict == Verdict::Accepted {
            Ok(Some(()))
        } else {
            Err(format!("{verdict:?}"))
        }
    }

    pub fn act(&mut self, name: &str, params: Vec<Value>) -> Result<CommitReceipt, String> {
        let res = self.engine.act_by_name(name, &params);
        self.refresh();
        res.map(|()| CommitReceipt {
            epoch: self.engine.turns(0).len() as u64,
            layout_invalidated: true,
        })
    }

    pub fn advance(&mut self, cutoff_ms: f64) -> Result<Vec<()>, String> {
        let step = self.advance_timed(cutoff_ms);
        step.error.map_or(Ok(step.receipts), Err)
    }

    pub fn land_then(&mut self) -> Result<(), String> {
        let (verdict, _) = self.engine.land_due_now();
        self.refresh();
        if verdict == Verdict::Accepted {
            Ok(())
        } else {
            Err(format!("{verdict:?}"))
        }
    }

    fn control_payload(&self, view: ViewId, v: ControlValue) -> Result<Value, String> {
        if let Some(n) = self.kernel.node(view) {
            match exact_kernel_style::control::control_kind(n.node_type, n.props) {
                Some(exact_kernel_style::ControlKind::Range) => {
                    let range = exact_kernel_style::Range::of(n.props);
                    let num = match &v {
                        ControlValue::Number(x) => *x,
                        ControlValue::Text(s) => s.parse::<f64>().unwrap_or(range.min),
                        ControlValue::Checked(_) => range.min,
                    };
                    return Ok(Value::Number(range.sanitize(num)));
                }
                Some(exact_kernel_style::ControlKind::Select) => {
                    if let ControlValue::Text(s) = &v {
                        let choices = self.kernel.select_choices(view);
                        if !choices.iter().any(|c| !c.disabled && c.value == *s) {
                            return Err(format!("InvalidValue: choice {s:?} not enabled"));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(v.into_plan_value())
    }

    fn handler_extra_arity(&self, view: ViewId, kind: EventKind) -> usize {
        let Some(site) = self.snapshot.view_site(view) else {
            return 0;
        };
        let plan = self.engine.plan();
        let Some(handler) = plan
            .node(site)
            .handlers
            .iter()
            .map(|id| plan.handler(id))
            .find(|h| h.event == kind)
        else {
            return 0;
        };
        let total = plan.action(handler.action).params.len as usize;
        let bound = handler.args.len as usize;
        total.saturating_sub(bound)
    }

    fn dispatch_event(
        &mut self,
        view: ViewId,
        kind: EventKind,
        payload: Option<Value>,
    ) -> Result<(), String> {
        let node = self.snapshot.map_back(view);
        let res = self.engine.dispatch_node_event(node, kind, payload.clone());
        if res.is_err() {
            if let Some(tid) = self
                .kernel
                .node(view)
                .and_then(|n| n.props.str(PropId::TestId))
                .map(str::to_owned)
            {
                return self.engine.dispatch_test_id_event(&tid, kind, payload);
            }
        }
        res
    }

    fn dispatch_key(
        &mut self,
        view: ViewId,
        kind: EventKind,
        event: KeyboardEvent,
    ) -> Result<(), String> {
        let key = Value::str(&event.key);
        if self.handler_extra_arity(view, kind) != 2 {
            return self.dispatch_event(view, kind, Some(key));
        }
        // Field order follows KeyboardEvent in contract/types/src/selection.rs.
        let record = Value::record(vec![
            key.clone(),
            Value::Bool(event.shift),
            Value::Bool(event.ctrl),
            Value::Bool(event.alt),
            Value::Bool(event.meta),
            Value::str(&event.code),
            Value::Bool(event.repeat),
            Value::Bool(event.is_composing),
        ]);
        self.engine
            .dispatch_node_event_args(self.core_node(view), kind, &[key, record])
    }

    pub fn dispatch(&mut self, view: ViewId, event: Event) -> Result<CommitReceipt, String> {
        let node = self.snapshot.map_back(view);
        let result = match event {
            Event::Press => self.dispatch_event(view, EventKind::Press, None),
            Event::Longpress => self.dispatch_event(view, EventKind::Longpress, None),
            Event::Dblclick => self.dispatch_event(view, EventKind::Dblclick, None),
            Event::Contextmenu => self.dispatch_event(view, EventKind::Contextmenu, None),
            Event::Submit => self.dispatch_event(view, EventKind::Submit, None),
            Event::Focus => self.dispatch_event(view, EventKind::Focus, None),
            Event::Blur => self.dispatch_event(view, EventKind::Blur, None),
            Event::Close => self.dispatch_event(view, EventKind::Close, None),
            Event::Load => self.dispatch_event(view, EventKind::Load, None),
            Event::Message(msg) => {
                self.dispatch_event(view, EventKind::Message, Some(Value::str(&msg)))
            }
            Event::Media(kind, msg) => self.dispatch_event(view, kind, Some(Value::str(&msg))),
            Event::Scrollend => self.dispatch_event(view, EventKind::Scrollend, None),
            Event::Scrolldragstart => self.dispatch_event(view, EventKind::Scrolldragstart, None),
            Event::Swiperight => self.dispatch_event(view, EventKind::Swiperight, None),
            Event::Swipeleft => self.dispatch_event(view, EventKind::Swipeleft, None),
            Event::Reachstart => self.dispatch_event(view, EventKind::Reachstart, None),
            Event::Reachend => self.dispatch_event(view, EventKind::Reachend, None),
            Event::Pan(x, y) => self.engine.dispatch_node_event_args(
                node,
                EventKind::Pan,
                &[Value::Number(x), Value::Number(y)],
            ),
            Event::PanRelease(vx, vy) => self.engine.dispatch_node_event_args(
                node,
                EventKind::Panrelease,
                &[Value::Number(vx), Value::Number(vy)],
            ),
            Event::ReorderDrop { item, before } => self.engine.dispatch_node_event_args(
                node,
                EventKind::Reorderdrop,
                &[
                    Value::str(&item),
                    before.map_or(Value::NONE, |b| Value::some(Value::str(&b))),
                ],
            ),
            Event::Input(v) => match self.control_payload(view, v) {
                Ok(val) => self.dispatch_event(view, EventKind::Input, Some(val)),
                Err(e) => Err(e),
            },
            Event::Change(v) => match self.control_payload(view, v) {
                Ok(val) => self.dispatch_event(view, EventKind::Change, Some(val)),
                Err(e) => Err(e),
            },
            Event::Hover(over) => {
                self.dispatch_event(view, EventKind::Hover, Some(Value::Bool(over)))
            }
            Event::Key(k) => self.dispatch_key(view, EventKind::Key, k),
            Event::Keyup(k) => self.dispatch_key(view, EventKind::Keyup, k),
            Event::Keycapture(k) => self.dispatch_key(view, EventKind::Keycapture, k),
            Event::Focusin { .. } => self.dispatch_event(view, EventKind::Focusin, None),
            Event::Focusout { .. } => self.dispatch_event(view, EventKind::Focusout, None),
            Event::Scroll(s) => {
                let record = Value::record(vec![
                    Value::Number(s.left),
                    Value::Number(s.top),
                    Value::Number(s.width),
                    Value::Number(s.height),
                    Value::Number(s.client_width),
                    Value::Number(s.client_height),
                    Value::NONE,
                    Value::Number(0.0),
                ]);
                let arity = self.handler_extra_arity(view, EventKind::Scroll);
                if arity == 0 {
                    self.engine
                        .dispatch_node_event_args(node, EventKind::Scroll, &[])
                } else if arity == 1 {
                    self.engine
                        .dispatch_node_event(node, EventKind::Scroll, Some(record))
                } else if arity == 2 {
                    self.engine.dispatch_node_event_args(
                        node,
                        EventKind::Scroll,
                        &[Value::Number(s.left), Value::Number(s.top)],
                    )
                } else {
                    self.engine.dispatch_node_event_args(
                        node,
                        EventKind::Scroll,
                        &[Value::Number(s.left), Value::Number(s.top), record],
                    )
                }
            }
            Event::Navigate(url) => {
                self.engine
                    .dispatch_node_event(node, EventKind::Navigate, Some(Value::str(&url)))
            }
            Event::Heightrelease(h, v) => self.engine.dispatch_node_event_args(
                node,
                EventKind::Heightrelease,
                &[Value::Number(h), Value::Number(v)],
            ),
            Event::Intersect {
                is_intersecting,
                intersection_ratio,
            } => self.dispatch_event(
                view,
                EventKind::Intersect,
                Some(Value::record(vec![
                    Value::Bool(is_intersecting),
                    Value::Number(intersection_ratio),
                ])),
            ),
            Event::Custom(kind, args) => self.engine.dispatch_node_event_args(node, kind, &args),
        };
        self.refresh();
        result.map(|()| CommitReceipt {
            epoch: self.engine.turns(0).len() as u64,
            layout_invalidated: true,
        })
    }

    pub fn take_router_change(&mut self) -> Option<(u64, String)> {
        if !self.route_changed {
            return None;
        }
        self.route_changed = false;
        Some((self.last_top, self.last_url.clone()))
    }

    pub fn host_go(&mut self, location: &str) -> Result<Option<()>, String> {
        self.ahead = None;
        let v = self.engine.host_navigate_go(location);
        self.refresh();
        if v == Verdict::Accepted {
            Ok(Some(()))
        } else {
            Err(format!("{v:?}"))
        }
    }

    pub fn host_back(&mut self) -> Result<Option<()>, String> {
        let before = self.engine.url();
        let v = self.engine.host_navigate_back();
        self.refresh();
        if v == Verdict::Accepted {
            if self.engine.url() != before {
                self.ahead = Some(before);
                Ok(Some(()))
            } else {
                Ok(None)
            }
        } else {
            Err(format!("{v:?}"))
        }
    }

    pub fn carry(&self) -> Carried {
        let mut slots = BTreeMap::new();
        for s in &self.plan().slots {
            if s.owner.is_none() {
                let name = self.plan().str(s.name);
                if let Some(v) = self.slot(name) {
                    slots.insert(name.to_owned(), v.clone());
                }
            }
        }
        Carried {
            router: self.engine.committed_router(),
            slots,
            store: Vec::new(),
        }
    }

    pub fn set_surface_record(&mut self, name: &str, json: Option<&str>) -> Result<(), String> {
        let v = self.engine.set_surface_record(name, json);
        self.refresh();
        if v == Verdict::Accepted {
            Ok(())
        } else {
            Err(format!("{v:?}"))
        }
    }
}

/// Minimal `agent::{state, tree, node, logs}` JSON readback helpers over [`Runner`].
pub mod agent {
    use super::{DataSource, Runner, ViewId};
    use exact_kernel_style::PropValue;
    use exact_plan::{Plan, TypesId, Value};
    use serde_json::{json, Map, Value as Json};

    fn typed(plan: &Plan, ty: TypesId, value: &Value) -> Json {
        let row = plan.type_(ty);
        match value {
            Value::Record(items) => row
                .fields
                .iter()
                .zip(items.iter())
                .map(|(id, item)| {
                    let field = plan.field(id);
                    (plan.str(field.name).to_owned(), typed(plan, field.ty, item))
                })
                .collect(),
            Value::List(items) => items
                .iter()
                .map(|v| typed(plan, row.elem.unwrap(), v))
                .collect(),
            Value::Option(Some(v)) => typed(plan, row.elem.unwrap(), v),
            _ => {
                let mut text = String::new();
                exact_plan_observe::encode(value, &mut text);
                serde_json::from_str(&text).unwrap()
            }
        }
    }

    pub fn state<D: DataSource>(r: &Runner<D>) -> String {
        let plan = r.plan();
        let mut slots = Map::new();
        for s in plan.slots.iter().filter(|s| s.owner.is_none()) {
            let name = plan.str(s.name);
            if let Some(v) = r.slot(name) {
                slots.insert(name.to_owned(), typed(plan, s.ty, v));
            }
        }
        let mut derives = Map::new();
        for d in plan.derives.iter().filter(|d| d.owner.is_none()) {
            let name = plan.str(d.name);
            if let Some(v) = r.derive(name) {
                derives.insert(name.to_owned(), typed(plan, d.ty, v));
            }
        }
        let mut resources = Map::new();
        for row in &plan.resources {
            let name = plan.str(row.name);
            if let Some(v) = r.resource(name) {
                resources.insert(name.to_owned(), typed(plan, row.ty, v));
            }
        }
        let head = r.head();
        let mut fields = json!({"status": head.status, "edited": head.edited});
        for (name, value) in head.fields() {
            fields[name] = json!(value);
        }
        json!({ "slots": slots, "derives": derives, "resources": resources, "head": fields })
            .to_string()
    }

    pub fn tree<D: DataSource>(r: &Runner<D>) -> String {
        let roots = r.kernel().roots();
        let mut pending = roots.iter().rev().copied().collect::<Vec<_>>();
        let mut nodes = Vec::new();
        while let Some(id) = pending.pop() {
            let item = r.kernel().node(id).unwrap();
            pending.extend(item.children().into_iter().rev());
            nodes.push(describe(r, id));
        }
        json!({ "roots": roots, "nodes": nodes }).to_string()
    }

    pub fn node<D: DataSource>(r: &Runner<D>, id: ViewId) -> String {
        let mut description = describe(r, id);
        if let Some(n) = r.kernel().node(id) {
            for row in n.style.mask.iter() {
                let mut encoded = String::new();
                exact_kernel_style::row_json::row_json(row, n.computed(row), &mut encoded);
                description["style"][row.name()]["value"] = serde_json::from_str(&encoded).unwrap();
            }
        }
        description.to_string()
    }

    fn describe<D: DataSource>(r: &Runner<D>, id: ViewId) -> Json {
        let Some(n) = r.kernel().node(id) else {
            return Json::Null;
        };
        let mut props = Map::new();
        for (pid, val) in n.props.iter() {
            let value = match val {
                PropValue::Str(v) => json!(v.as_str()),
                PropValue::Bool(v) => json!(v),
                PropValue::Int(v) => json!(v),
                PropValue::Float(v) => json!(v),
            };
            props.insert(pid.name().to_owned(), value);
        }
        let handlers: Vec<_> = r
            .handlers_of(id)
            .into_iter()
            .map(|event| event.name())
            .collect();
        json!({
            "id": id, "type": n.node_type.name(), "props": props,
            "handlers": handlers, "children": n.children(),
        })
    }

    pub fn logs<D: DataSource>(r: &Runner<D>, since: usize) -> String {
        let lines: Vec<&str> = r.journal().skip(since).collect();
        json!(lines).to_string()
    }
}
