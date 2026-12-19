#![allow(dead_code)]
use exact_core_engine::{Capability, CoreEngine, DevStyleSnapshot, HostInputs};
use exact_data_seam::{
    Answer, DataError, DataSource, FailureKind, Outcome, Request, Response, Store,
};
use exact_engine_api::{
    CallFailure, CallFailureKind, Calls, Engine, Measurement, Metrics, Reply, StyledPlatform,
    Ticket, Verdict, Viewport,
};
use exact_kernel_style::style_tree::StyleTree;
type ViewId = u32;
use exact_plan::{EventKind, Plan, Value};
use exact_plan_analysis::viewport::Viewport as AnalysisViewport;
use exact_route::Router;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub struct Declared;
impl DataSource for Declared {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
}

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

pub const DEFAULT_VIEWPORT: Viewport = Viewport {
    width: 390.,
    height: 844.,
    font: 17.,
};

pub fn from_plan(plan: Plan, session: u64) -> Result<CoreEngine, String> {
    from_plan_viewport(plan, session, DEFAULT_VIEWPORT)
}

pub fn from_plan_viewport(
    plan: Plan,
    session: u64,
    viewport: Viewport,
) -> Result<CoreEngine, String> {
    engine_for(plan, session, viewport, false)
}

fn engine_for(
    plan: Plan,
    session: u64,
    viewport: Viewport,
    inspect_styles: bool,
) -> Result<CoreEngine, String> {
    let column = exact_kernel_style::style::metrics::column();
    let mut links = exact_core_link::dynamic(column);
    links.property_mask = (links.property_mask & !exact_core_plan::TABS)
        | exact_core_plan::tabs(&plan)
        | exact_core_plan::IMAGES
        | exact_core_plan::CONTROLS;
    if inspect_styles {
        links.native = Some(&exact_core_plan::native_tables::NativeTables::STYLE_SNAPSHOT);
    }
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

pub fn from_bytes(bytes: &[u8], session: u64) -> Result<CoreEngine, String> {
    let plan = Plan::decode(bytes).map_err(|e| format!("{e:?}"))?;
    from_plan(plan, session)
}

pub fn from_source(source: &str, session: u64) -> Result<CoreEngine, String> {
    let plan = contract::compile(source).map_err(|e| e.to_string())?;
    from_plan(plan, session)
}

pub fn from_path(path: &Path, session: u64) -> Result<CoreEngine, String> {
    let plan = contract::compile_path(path).map_err(|e| e.to_string())?;
    from_plan(plan, session)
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

#[derive(Clone, Debug)]
pub struct KeyboardEvent {
    pub key: String,
    pub alt: bool,
    pub ctrl: bool,
    pub meta: bool,
    pub shift: bool,
    pub repeat: bool,
}

impl KeyboardEvent {
    pub fn chord(key: &str) -> Self {
        Self {
            key: key.into(),
            alt: false,
            ctrl: false,
            meta: false,
            shift: false,
            repeat: false,
        }
    }

    fn into_plan_value(self) -> Value {
        Value::record(vec![
            Value::str(&self.key),
            Value::Bool(self.alt),
            Value::Bool(self.ctrl),
            Value::Bool(self.meta),
            Value::Bool(self.shift),
            Value::Bool(self.repeat),
        ])
    }
}

#[derive(Clone, Debug)]
pub struct ScrollEvent {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub client_width: f64,
    pub client_height: f64,
}

impl ScrollEvent {
    fn into_plan_value(self) -> Value {
        Value::record(vec![
            Value::Number(self.left),
            Value::Number(self.top),
            Value::Number(self.width),
            Value::Number(self.height),
            Value::Number(self.client_width),
            Value::Number(self.client_height),
        ])
    }
}

#[derive(Clone, Debug)]
pub enum TestEvent {
    Press,
    Input(ControlValue),
    Change(ControlValue),
    Submit,
    Focus,
    Blur,
    Hover(bool),
    Key(KeyboardEvent),
    Keyup(KeyboardEvent),
    Keycapture(KeyboardEvent),
    Focusin {
        target: String,
        related_target: Option<String>,
    },
    Focusout {
        target: String,
        related_target: Option<String>,
    },
    Scroll(ScrollEvent),
    Navigate(String),
    Reachstart,
    Reachend,
    Heightrelease(f64, f64),
}

pub struct PendingRequest {
    pub ticket: Ticket,
    pub request: Request,
    pub forced: bool,
    cap: Capability,
}

/// Thin `CoreEngine` test driver exposing a `Runner`-like facade over `exact-core-engine`
/// (`ssr` feature) so web test suites verify against the shipping CoreEngine with zero
/// `exact-runner` dependency.
pub struct TestRunner<D: DataSource = ()> {
    pub engine: CoreEngine,
    pub data: D,
    snapshot: DevStyleSnapshot,
    scene: exact_scene::Snapshot,
    store: Store,
    pending_http: Vec<PendingRequest>,
    live_caps: BTreeMap<Ticket, Capability>,
    cancelled: BTreeSet<Ticket>,
    last_url: String,
    last_top: u64,
    route_changed: bool,
    ahead: Option<String>,
    behind: Vec<String>,
    stalled_queues: BTreeMap<usize, Vec<Value>>,
}

impl<D: DataSource> TestRunner<D> {
    pub fn boot(
        plan: Plan,
        data: D,
        viewport: AnalysisViewport,
        url: &str,
    ) -> Result<Self, String> {
        Self::boot_carrying(plan, data, viewport, url, None)
    }

    pub fn boot_carrying(
        plan: Plan,
        data: D,
        viewport: AnalysisViewport,
        url: &str,
        carried_router: Option<Router>,
    ) -> Result<Self, String> {
        let vp = Viewport {
            width: viewport.width as f32,
            height: viewport.height as f32,
            font: 17.0,
        };
        let mut engine = engine_for(plan, 1, vp, true)?;
        engine.open(url).map_err(|e| format!("{e:?}"))?;
        if let Some(router) = carried_router {
            let v = engine.set_committed_router(router);
            if v != Verdict::Accepted {
                return Err(format!("carried router refused: {v:?}"));
            }
        }
        let store = Store::new(data.grants(), []);
        let snapshot = engine.style_snapshot()?;
        let mut scene = exact_scene::Snapshot::default();
        if let Some(rev) = engine.take_revision()? {
            let ack = exact_scene::Acknowledgement {
                session: rev.header.session,
                generation: rev.header.generation,
                revision: rev.header.revision,
            };
            scene.apply(&rev)?;
            let _ = engine.acknowledge(ack);
        }
        let last_url = engine.url();
        let last_top = engine
            .committed_router()
            .and_then(|r| exact_route::top(&r).map(|e| e.id))
            .unwrap_or(0);
        let mut runner = Self {
            engine,
            data,
            snapshot,
            scene,
            store,
            pending_http: Vec::new(),
            live_caps: BTreeMap::new(),
            cancelled: BTreeSet::new(),
            last_url,
            last_top,
            route_changed: true,
            ahead: None,
            behind: Vec::new(),
            stalled_queues: BTreeMap::new(),
        };
        runner.refresh();
        Ok(runner)
    }

    fn refresh(&mut self) {
        self.pump_data();
        self.snapshot = self.engine.style_snapshot().expect("style_snapshot");
        if let Ok(Some(rev)) = self.engine.take_revision() {
            let ack = exact_scene::Acknowledgement {
                session: rev.header.session,
                generation: rev.header.generation,
                revision: rev.header.revision,
            };
            if self.scene.header.revision != 0
                && (self.scene.header.session != rev.header.session
                    || self.scene.header.generation != rev.header.generation)
            {
                self.scene = exact_scene::Snapshot::default();
            }
            let _ = self.scene.apply(&rev);
            let _ = self.engine.acknowledge(ack);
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
                self.live_caps.remove(&ticket);
                self.cancelled.insert(ticket);
            }
            for work in self.engine.take_work() {
                let ticket = work.capability.ticket();
                self.live_caps.insert(ticket, work.capability.clone());
                let forced = work.forced;
                let mut req = Request::get(&work.url);
                req.method = work.method;
                req.headers = work.headers;
                req.body = work.body;
                self.pending_http.push(PendingRequest {
                    ticket,
                    request: req,
                    forced,
                    cap: work.capability,
                });
            }
            let calls = self.engine.take_calls();
            if calls.is_empty() {
                break;
            }
            for call in calls {
                let ticket = call.capability.ticket();
                let args = match Value::from_bytes(&call.args) {
                    Ok(Value::List(items)) => items.to_vec(),
                    _ => Vec::new(),
                };
                match self.data.answer(&mut self.store, &call.source, &args) {
                    Ok(Answer::Now(val)) => {
                        let _ = self
                            .engine
                            .deliver(&call.capability, Reply::Called(Ok(val.to_bytes())));
                    }
                    Ok(Answer::Later(req)) => {
                        self.live_caps.insert(ticket, call.capability.clone());
                        self.pending_http.push(PendingRequest {
                            ticket,
                            request: req,
                            forced: false,
                            cap: call.capability,
                        });
                    }
                    Err(e) => {
                        let kind = match &e {
                            DataError::UnknownSource(_) => CallFailureKind::UnknownSource,
                            DataError::BadArguments(_) => CallFailureKind::BadArguments,
                            _ => CallFailureKind::Unavailable,
                        };
                        let _ = self.engine.deliver(
                            &call.capability,
                            Reply::Called(Err(CallFailure::new(kind, format!("{e:?}")))),
                        );
                    }
                }
            }
        }
    }

    pub fn plan(&self) -> &Plan {
        self.engine.plan()
    }

    pub fn kernel(&self) -> &StyleTree {
        self.snapshot.tree()
    }

    pub fn kernel_mut(&mut self) -> &mut StyleTree {
        self.snapshot.tree_mut()
    }

    pub fn layout_frames(
        &self,
        root: ViewId,
        width: f32,
        height: f32,
    ) -> Result<std::collections::HashMap<ViewId, contract::testing::Frame>, String> {
        let mut frames = std::collections::HashMap::new();
        contract::testing::compute_layout(self.snapshot.tree(), root, width, height, &mut frames)?;
        Ok(frames)
    }

    pub fn snapshot(&self) -> &DevStyleSnapshot {
        &self.snapshot
    }

    pub fn scene(&self) -> &exact_scene::Snapshot {
        &self.scene
    }

    pub fn core_node(&self, view: ViewId) -> u32 {
        self.snapshot.map_back(view)
    }

    pub fn head(&self) -> exact_plan_kernel_helpers::head::Head {
        self.snapshot.head()
    }

    pub fn inactive(&self, view: ViewId) -> bool {
        self.snapshot.inactive(view)
    }

    pub fn handlers_of(&self, view: ViewId) -> Vec<EventKind> {
        self.snapshot.handlers_of_view(view)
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

    pub fn data_ref(&self) -> &D {
        &self.data
    }

    pub fn set_live_clock(&mut self, clock: Box<dyn FnMut() -> f64>) {
        let _ = self.engine.lend_uncaptured_clock(clock);
    }

    pub fn take_commands(&mut self) -> Vec<(String, Vec<Value>)> {
        self.engine.drain_session_commands()
    }

    pub fn take_requests(&mut self) -> Vec<PendingRequest> {
        self.pump_data();
        std::mem::take(&mut self.pending_http)
    }

    pub fn holds(&self, ticket: Ticket) -> bool {
        self.live_caps
            .get(&ticket)
            .is_some_and(|cap| self.engine.admits_reply(cap).is_ok())
    }

    pub fn fulfill(&mut self, ticket: Ticket, outcome: Outcome) -> Result<Option<()>, String> {
        self.fulfill_inner(ticket, outcome, true)
    }

    pub fn fulfill_unlanded(
        &mut self,
        ticket: Ticket,
        outcome: Outcome,
    ) -> Result<Option<()>, String> {
        self.fulfill_inner(ticket, outcome, false)
    }

    fn unstall_if_changed(&mut self) {
        if self.stalled_queues.is_empty() {
            return;
        }
        let now = self.engine.queue_stall_basis();
        let ready: Vec<usize> = self
            .stalled_queues
            .iter()
            .filter(|(_, basis)| **basis != now)
            .map(|(&i, _)| i)
            .collect();
        for i in ready {
            self.stalled_queues.remove(&i);
            self.engine.defer_due_mutation(i, false);
        }
    }

    pub fn fulfill_inner(
        &mut self,
        ticket: Ticket,
        outcome: Outcome,
        auto_land: bool,
    ) -> Result<Option<()>, String> {
        let Some(cap) = self.live_caps.remove(&ticket) else {
            return Ok(None);
        };
        let reply = match outcome {
            Outcome::Response(Response {
                status,
                headers,
                body,
            }) => Reply::Response {
                status,
                headers,
                body,
            },
            Outcome::Failed { kind, message } => Reply::Failed {
                kind: match kind {
                    FailureKind::Network => exact_engine_api::FailureKind::Network,
                    FailureKind::Timeout => exact_engine_api::FailureKind::Timeout,
                    FailureKind::Refused => exact_engine_api::FailureKind::Refused,
                    _ => exact_engine_api::FailureKind::Status,
                },
                message,
            },
            other => return Err(format!("unsupported outcome in test runner: {other:?}")),
        };
        let verdict = if auto_land {
            self.engine.deliver(&cap, reply)
        } else {
            self.engine.deliver_unlanded(&cap, reply)
        };
        if verdict == Verdict::Accepted {
            self.unstall_if_changed();
        }
        self.refresh();
        if verdict == Verdict::Accepted {
            Ok(Some(()))
        } else {
            Err(format!("{verdict:?}"))
        }
    }

    pub fn act(&mut self, name: &str, params: Vec<Value>) -> Result<(), String> {
        let result = self.engine.act_by_name(name, &params);
        if result.is_ok() {
            self.unstall_if_changed();
        }
        self.refresh();
        result
    }

    fn control_payload(&self, view: ViewId, v: ControlValue) -> Result<Value, String> {
        if let Some(n) = self.snapshot.tree().node(view) {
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
                        let choices = self.snapshot.tree().select_choices(view);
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

    pub fn resource_ready(&self, name: &str) -> bool {
        self.resource(name).is_some() && !self.snapshot.resource_is_placeholder(name)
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

    pub fn dispatch(&mut self, view: ViewId, event: TestEvent) -> Result<(), String> {
        let node = self.snapshot.map_back(view);
        let result = match event {
            TestEvent::Press => self
                .engine
                .dispatch_node_event(node, EventKind::Press, None),
            TestEvent::Submit => self
                .engine
                .dispatch_node_event(node, EventKind::Submit, None),
            TestEvent::Focus => self
                .engine
                .dispatch_node_event(node, EventKind::Focus, None),
            TestEvent::Blur => self.engine.dispatch_node_event(node, EventKind::Blur, None),
            TestEvent::Reachstart => {
                self.engine
                    .dispatch_node_event(node, EventKind::Reachstart, None)
            }
            TestEvent::Reachend => self
                .engine
                .dispatch_node_event(node, EventKind::Reachend, None),
            TestEvent::Input(v) => match self.control_payload(view, v) {
                Ok(val) => self
                    .engine
                    .dispatch_node_event(node, EventKind::Input, Some(val)),
                Err(e) => Err(e),
            },
            TestEvent::Change(v) => match self.control_payload(view, v) {
                Ok(val @ Value::Bool(_))
                    if self.handler_extra_arity(view, EventKind::Change) == 1 =>
                {
                    self.engine
                        .dispatch_node_event_args(node, EventKind::Change, &[val])
                }
                Ok(val) => self
                    .engine
                    .dispatch_node_event(node, EventKind::Change, Some(val)),
                Err(e) => Err(e),
            },
            TestEvent::Hover(over) => {
                self.engine
                    .dispatch_node_event(node, EventKind::Hover, Some(Value::Bool(over)))
            }
            TestEvent::Key(k) => {
                self.engine
                    .dispatch_node_event(node, EventKind::Key, Some(Value::str(&k.key)))
            }
            TestEvent::Keyup(k) => {
                self.engine
                    .dispatch_node_event(node, EventKind::Keyup, Some(Value::str(&k.key)))
            }
            TestEvent::Keycapture(k) => self.engine.dispatch_node_event(
                node,
                EventKind::Keycapture,
                Some(Value::str(&k.key)),
            ),
            TestEvent::Focusin { .. } => {
                self.engine
                    .dispatch_node_event(node, EventKind::Focusin, None)
            }
            TestEvent::Focusout { .. } => {
                self.engine
                    .dispatch_node_event(node, EventKind::Focusout, None)
            }
            TestEvent::Scroll(s) => {
                let extra = [
                    Value::Number(s.left),
                    Value::Number(s.top),
                    Value::Number(s.width),
                    Value::Number(s.height),
                    Value::Number(s.client_width),
                    Value::Number(s.client_height),
                ];
                let count = self
                    .handler_extra_arity(view, EventKind::Scroll)
                    .min(extra.len());
                self.engine
                    .dispatch_node_event_args(node, EventKind::Scroll, &extra[..count])
            }
            TestEvent::Navigate(url) => {
                self.engine
                    .dispatch_node_event(node, EventKind::Navigate, Some(Value::str(&url)))
            }
            TestEvent::Heightrelease(h, v) => self.engine.dispatch_node_event_args(
                node,
                EventKind::Heightrelease,
                &[Value::Number(h), Value::Number(v)],
            ),
        };
        self.refresh();
        result
    }

    pub fn scroll_to(&mut self, test_id: &str, offset: f64) -> Result<(), String> {
        let node = self
            .snapshot
            .find_by_test_id(test_id)
            .ok_or_else(|| format!("missing scroll container {test_id}"))?;
        let posted = self.engine.post(exact_engine_api::Event::Scroll {
            node,
            motion: exact_engine_api::ScrollMotion::Offset(offset),
            position: None,
        });
        if posted != Verdict::Queued {
            return Err(format!("scroll post refused: {posted:?}"));
        }
        let verdict = self.engine.run();
        self.refresh();
        if verdict == Verdict::Accepted {
            Ok(())
        } else {
            Err(format!("scroll run refused: {verdict:?}"))
        }
    }

    pub fn advance(&mut self, cutoff_ms: f64) -> Result<(), String> {
        let verdict = self.engine.clock_to(cutoff_ms);
        self.refresh();
        if verdict == Verdict::Accepted {
            Ok(())
        } else {
            Err(format!("{verdict:?}"))
        }
    }

    pub fn timer_due_ms(&self) -> Option<f64> {
        exact_engine_api::Deadlines::deadline(&self.engine).map(|d| d.at_ms)
    }

    pub fn land_then(&mut self) -> Result<(), String> {
        let (verdict, stalled) = self.engine.land_due_now();
        if let Some(index) = stalled {
            let basis = self.engine.queue_stall_basis();
            self.engine.defer_due_mutation(index, true);
            self.stalled_queues.insert(index, basis);
        } else if verdict == Verdict::Accepted {
            self.unstall_if_changed();
        }
        self.refresh();
        if verdict == Verdict::Accepted {
            Ok(())
        } else {
            Err(format!("{verdict:?}"))
        }
    }

    pub fn committed_router(&self) -> Option<Router> {
        self.engine.committed_router()
    }

    pub fn location_behind(&self) -> Option<String> {
        let router = self.engine.committed_router()?;
        let tab = router.tabs.iter().find(|t| t.name == router.tab)?;
        let len = tab.stack.len();
        (len >= 2).then(|| tab.stack[len - 2].location())
    }

    pub fn location_ahead(&self) -> Option<String> {
        self.ahead.clone()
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

    pub fn host_forward(&mut self) -> Result<Option<()>, String> {
        let Some(target) = self.ahead.take() else {
            return Ok(None);
        };
        self.host_go(&target)
    }
}
