//! Development-only records; no network transport is installed on this link path.
#[cfg(exact_apple_canvas)]
use exact_apple_session::Session;
#[cfg(not(exact_apple_canvas))]
type Session =
    exact_apple_session::captured_session::Session<exact_apple_images::captured::both::E>;
use exact_engine_api::{Answered as Asked, Cause, Engine, Event, Question};
use exact_loader::Exchange;
use exact_schema::StyleId;
use exact_session_host::{Answered, Applied, Located, Record, Through, Ticket, Verdict, Work};
use exact_style::StyleRead;
use serde_json::{json, Value};
use std::{ffi::c_void, slice};
mod selections;
#[derive(Default)]
struct Listener {
    record: Option<Record>,
    alert_verdict: Option<Verdict>,
    state_schema: Option<String>,
    work: Vec<Work<Exchange>>,
    cancelled: Vec<Ticket>,
    ended: Vec<Ticket>,
    output: String,
    kept: bool,
    selections: Option<Vec<u8>>,
    #[cfg(test)]
    lookup_visits: usize,
    #[cfg(test)]
    seed_rescan: bool,
}
/// # Safety
/// Return is owned until freed exactly once.
#[no_mangle]
pub unsafe extern "C" fn exact_host_create() -> *mut c_void {
    Box::into_raw(Box::new(Listener::default())).cast()
}
/// # Safety
/// Bytes are readable for len. Whether the plan routes, so its first scene mounts navigation.
#[no_mangle]
pub unsafe extern "C" fn exact_host_routes(bytes: *const u8, len: usize) -> bool {
    exact_plan::Plan::decode(slice::from_raw_parts(bytes, len)).is_ok_and(|p| p.router.is_some())
}

pub const PLAN_FLAG_DIALOG_COMMANDS: u32 = 1 << 0;
pub const PLAN_FLAG_BACK_GUARDS: u32 = 1 << 1;
pub const PLAN_FLAG_NATIVE_DIALOG_INVOKERS: u32 = 1 << 2;
pub const PLAN_FLAG_AUTHORED_INERT: u32 = 1 << 3;
pub const PLAN_FLAG_TEST_IDENTIFIERS: u32 = 1 << 4;
pub const PLAN_FLAG_FIELD_SUBMIT: u32 = 1 << 5;

/// Derives resident host runtime feature flags directly from a decoded plan (`LLP 1242` D2.4),
/// replacing the four Exact-private `Info.plist` keys.
pub fn plan_flags(plan: &exact_plan::Plan) -> u32 {
    use exact_plan::{BindingKind, EventKind};
    use exact_schema::{NodeType, PropId};
    let has_prop = |prop: PropId| {
        plan.bindings
            .iter()
            .any(|b| b.kind == BindingKind::Prop && b.id == prop as u16)
    };
    let mut flags = 0u32;
    if exact_core_engine::dialog_commands_required(plan) {
        flags |= PLAN_FLAG_DIALOG_COMMANDS;
    }
    if exact_core_engine::back_guards_required(plan) {
        flags |= PLAN_FLAG_BACK_GUARDS;
    }
    if plan_alerts(plan) {
        flags |= PLAN_FLAG_NATIVE_DIALOG_INVOKERS;
    }
    if has_prop(PropId::Inert) {
        flags |= PLAN_FLAG_AUTHORED_INERT;
    }
    if has_prop(PropId::TestId) {
        flags |= PLAN_FLAG_TEST_IDENTIFIERS;
    }
    if plan.nodes.iter().any(|n| {
        n.node_type == NodeType::TextInput as u8
            && n.handlers
                .iter()
                .any(|h| plan.handler(h).event == EventKind::Submit)
    }) {
        flags |= PLAN_FLAG_FIELD_SUBMIT;
    }
    flags
}

fn plan_alerts(plan: &exact_plan::Plan) -> bool {
    use exact_plan::BindingKind;
    use exact_schema::PropId;
    plan.bindings.iter().any(|b| {
        b.kind == BindingKind::Prop
            && (b.id == PropId::Commandfor as u16
                || b.id == PropId::Popovertarget as u16
                || b.id == PropId::Popover as u16
                || (b.id == PropId::SemanticTag as u16 && code_names_role(plan, b.expr, "dialog"))
                || (b.id == PropId::AccessibilityRole as u16
                    && code_names_role(plan, b.expr, "alertdialog")))
    })
}

fn code_names_role(plan: &exact_plan::Plan, code: exact_plan::Code, role: &str) -> bool {
    use exact_plan::{bytecode::instructions, Operand, StrId};
    instructions(&plan.code_at(code)).any(|decoded| {
        let Ok(i) = decoded else { return true };
        i.op.operands().iter().zip(i.args).any(|(kind, arg)| {
            matches!(kind, Operand::Str)
                && plan
                    .str(StrId(arg as u32))
                    .split_ascii_whitespace()
                    .any(|t| t.eq_ignore_ascii_case(role))
        })
    })
}

/// # Safety
/// Bytes are readable for `len` (null returns `0`).
#[no_mangle]
pub unsafe extern "C" fn exact_session_plan_flags(bytes: *const u8, len: usize) -> u32 {
    if bytes.is_null() {
        return 0;
    }
    exact_plan::Plan::decode(slice::from_raw_parts(bytes, len))
        .map(|p| plan_flags(&p))
        .unwrap_or(0)
}
/// # Safety
/// The image session and target are live and exclusive.
#[no_mangle]
pub unsafe extern "C" fn exact_host_scrolled(
    raw: *mut c_void,
    session: u64,
    _publication_generation: u32,
    target: *const exact_apple_images::Target,
    offset: f64,
    maximum: f64,
    completed: bool,
) -> bool {
    #[cfg(exact_apple_canvas)]
    return exact_apple_images::inputs::exact_session_scrolled(
        raw,
        session,
        _publication_generation,
        target,
        offset,
        maximum,
        completed,
    );
    #[cfg(not(exact_apple_canvas))]
    exact_apple_images::scroll(raw, session, target, offset, maximum, completed)
}
/// # Safety
/// Pointer is an unfreed return from create.
#[no_mangle]
pub unsafe extern "C" fn exact_host_free(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<Listener>()));
}
impl Listener {
    fn bound_selections(
        &self,
        old: &[u8],
        new: &[u8],
        excess: bool,
    ) -> Result<(Vec<u8>, selections::Work), String> {
        let input = self.selections()?;
        let (table, mut work) = selections::bind(&input, old, new, excess)?;
        // Include the metadata load/copy and the old publication's encoding.
        work.bytes += input.len() + old.len();
        Ok((table, work))
    }
    fn selections(&self) -> Result<Vec<u8>, String> {
        if let Some(table) = &self.selections {
            return Ok(table.clone());
        }
        let executable = std::env::current_exe().map_err(|e| e.to_string())?;
        let bundle = executable
            .parent()
            .ok_or("no app bundle; rebuild the development host")?;
        std::fs::read(bundle.join("hello.selections")).map_err(|e| e.to_string())
    }
    fn node(s: &mut Session, id: String) -> Result<Option<u32>, String> {
        match s.engine()?.sync(Question::Find { test_id: id }) {
            Ok(Asked::Node(n)) => Ok(n),
            v => Err(format!("target lookup: {v:?}; inspect the test id")),
        }
    }
    fn act(&mut self, s: &mut Session, shown: Value, platform: bool) -> Result<Answered, String> {
        self.work.extend(s.engine()?.take_work());
        let cancelled = s.engine()?.take_cancelled();
        self.ended.extend(cancelled.iter().copied());
        self.cancelled.extend(cancelled);
        let record = self.record.take().ok_or("no record; begin one first")?;
        Ok(match record {
            Record::Build => {
                return Err("the development host has no build record; ask its carrier".into())
            }
            Record::Open(url) => Answered::Opened(s.engine()?.open(&url).map_err(Into::into)),
            Record::Press(_) | Record::Type { .. } | Record::Back => {
                let verdict = match self.alert_verdict.take() {
                    Some(verdict) => verdict,
                    None => s.engine()?.latest_press_verdict(),
                };
                let through = if platform {
                    Through::Platform
                } else {
                    Through::Engine("UIKit has no previous controller to pop".into())
                };
                Answered::Input { verdict, through }
            }
            Record::Texts(_) => {
                Answered::Texts(serde_json::from_value(shown).map_err(|e| e.to_string())?)
            }
            Record::Url => Answered::Url(s.engine()?.url()),
            Record::Requests => {
                let work = self
                    .work
                    .iter()
                    .filter(|w| !self.ended.contains(&w.capability.info().ticket))
                    .map(|w| Work {
                        capability: w.capability.info(),
                        target: w.target.clone(),
                        method: w.method.clone(),
                        url: w.url.clone(),
                        headers: w.headers.clone(),
                        body: w.body.clone(),
                        forced: w.forced,
                        cacheable: w.cacheable,
                    })
                    .collect();
                Answered::Requests(work)
            }
            Record::Cancelled => Answered::Cancelled(std::mem::take(&mut self.cancelled)),
            Record::Reply { capability, reply } => {
                #[cfg(test)]
                if self.seed_rescan {
                    for entry in &self.work {
                        std::hint::black_box(entry.capability.info());
                        self.lookup_visits += 1;
                    }
                }
                let mut legacy = false;
                let work = self.work.iter().find(|w| {
                    #[cfg(test)]
                    {
                        self.lookup_visits += 1;
                    }
                    let issued = w.capability.info();
                    legacy |= capability.owner == 0
                        && issued.session == capability.session
                        && issued.ticket == capability.ticket
                        && issued.kind == capability.kind;
                    issued == capability
                });
                let Some(w) = work else {
                    let ended = legacy
                        && self.ended.iter().any(|&ticket| {
                            #[cfg(test)]
                            {
                                self.lookup_visits += 1;
                            }
                            ticket == capability.ticket
                        });
                    return Ok(Answered::Replied(if legacy && !ended {
                        Verdict::OwnerGone
                    } else {
                        Verdict::UnknownCapability
                    }));
                };
                let engine = s.engine()?;
                let turn = engine.engine.next_turn_index();
                let verdict = engine.deliver(&w.capability, reply);
                if verdict.delivered() {
                    self.ended.push(capability.ticket);
                }
                if matches!(verdict, Verdict::CommitRefused | Verdict::ReplyRefused) {
                    #[cfg(test)]
                    {
                        self.lookup_visits += 1;
                    }
                    if let Some(cause) = engine.engine.detail(turn).and_then(|d| d.refusal.clone())
                    {
                        return Ok(if verdict == Verdict::ReplyRefused {
                            Answered::ReplyRefused { cause }
                        } else {
                            Answered::ReplyCommitRefused { cause }
                        });
                    }
                }
                Answered::Replied(verdict)
            }
            Record::Inspect(id) => {
                let node = Self::node(s, id)?.ok_or("no target; inspect a mounted test id")?;
                let site = match s.engine()?.sync(Question::Site { node }) {
                    Ok(Asked::Site(site)) => site,
                    v => return Err(format!("site lookup: {v:?}; embed development sites")),
                };
                let files = match s.engine()?.sync(Question::Sources) {
                    Ok(Asked::Texts(files)) => files,
                    v => return Err(format!("source lookup: {v:?}; embed development sites")),
                };
                let file = files
                    .get(site.source.file as usize)
                    .ok_or("source file is missing")?
                    .clone();
                Answered::Inspected { file, site }
            }
            Record::StyleTrace { test_id, property } => {
                let node = Self::node(s, test_id)?.ok_or("no target; inspect a mounted test id")?;
                let table = self.selections()?;
                Answered::StyleTrace(
                    s.engine()?
                        .engine
                        .style_trace_from(node, &property, &table)?,
                )
            }
            Record::State(read) => {
                let engine = &s.engine()?.engine;
                if self.state_schema.is_none() {
                    self.state_schema = Some(engine.state_schema()?);
                }
                Answered::State(
                    read.check_schema(
                        self.state_schema
                            .as_deref()
                            .expect("the running schema was just read"),
                    )
                    .and_then(|()| engine.state(&read.paths)),
                )
            }
            Record::SelectNode(_) | Record::Selected { .. } | Record::PublishedSite(_) => {
                return Err("published sites and selection require engine or web".into())
            }
            Record::MountedAt {
                place,
                source_revision,
                ..
            } => {
                let engine = &s.engine()?.engine;
                if !source_revision.is_empty() {
                    engine.check_contract_revision(&source_revision, &place.file)?;
                }
                let located = place
                    .col
                    .and_then(|col| engine.mounted_at(&place.file, place.line, col))
                    .map(|(at, sites, nodes)| Located {
                        file: at.path,
                        range: at.range,
                        position: at.position,
                        sites,
                        nodes,
                    });
                Answered::Located(located)
            }
            Record::Mounted(sites) => Answered::Mounted(s.engine()?.engine.mounted(&sites)),
            Record::Revisions => Answered::Revisions,
            Record::ReplayDrafts => {
                Answered::ReplayDrafts(serde_json::from_value(shown).map_err(|e| e.to_string())?)
            }
            Record::Close => Answered::Closed,
            Record::SetToken { .. } => Answered::TokenSet(if self.kept {
                Applied::Kept
            } else {
                Applied::Replayed
            }),
            Record::Style { .. } => {
                Answered::Style(serde_json::from_value(shown).map_err(|e| e.to_string())?)
            }
            Record::Relaunch => return Err("the carrier relaunches".into()),
            Record::SetStyle { .. } => Answered::StyleSet(Applied::Replayed),
            // UIKit moved its scroll view and delivered the offset captured by its delegate.
            Record::Scroll { .. } => Answered::Scrolled {
                position: serde_json::from_value(shown).map_err(|e| e.to_string())?,
                through: Through::Platform,
            },
            // The development host's session clock is a seek clock: only this input moves it.
            Record::Clock { by_ms } => {
                let e = s.engine()?;
                if e.post(Event::Clock { by_ms }) != Verdict::Queued || e.run() != Verdict::Accepted
                {
                    return Err("clock advance refused; inspect the engine record".into());
                }
                let turns = e.turns(0);
                let now_ms = turns.iter().filter_map(|t| match t.cause {
                    Cause::Event(Event::Clock { by_ms: Some(ms) })
                        if t.verdict == Verdict::Accepted =>
                    {
                        Some(ms)
                    }
                    _ => None,
                });
                Answered::Clocked {
                    now_ms: now_ms.sum(),
                }
            }
        })
    }
    fn output(&mut self, value: Value, count: *mut usize) -> *const u8 {
        self.output = value.to_string();
        unsafe { *count = self.output.len() };
        self.output.as_ptr()
    }
}
/// # Safety
/// Both owners are exclusive on main; bytes readable, count writable, output borrowed until next call.
#[no_mangle]
pub unsafe extern "C" fn exact_host_begin(
    raw: *mut c_void,
    session: *mut c_void,
    bytes: *const u8,
    len: usize,
    count: *mut usize,
) -> *const u8 {
    host_begin::<false>(raw, session, bytes, len, count)
}

unsafe fn host_begin<const SKIP_DRAIN: bool>(
    raw: *mut c_void,
    session: *mut c_void,
    bytes: *const u8,
    len: usize,
    count: *mut usize,
) -> *const u8 {
    let l = &mut *raw.cast::<Listener>();
    let result = (|| -> Result<Value, String> {
        let wire: Value =
            serde_json::from_slice(slice::from_raw_parts(bytes, len)).map_err(|e| e.to_string())?;
        let record: Record = serde_json::from_value(wire.clone()).map_err(|e| e.to_string())?;
        l.kept = false;
        if matches!(record, Record::SetToken { .. }) && !wire["set_token"]["publication"].is_null()
        {
            let bytes: Vec<u8> = serde_json::from_value(wire["set_token"]["publication"].clone())
                .map_err(|e| e.to_string())?;
            let old = (&mut *session.cast::<Session>())
                .engine()?
                .engine
                .read_development(|plan, _| Ok(plan.encode()))?;
            let (table, _) = l.bound_selections(&old, &bytes, false)?;
            #[cfg(not(exact_apple_canvas))]
            if !cfg!(test) || !SKIP_DRAIN {
                exact_apple_images::drain_input(session)?;
            }
            (&mut *session.cast::<Session>())
                .engine()?
                .engine
                .replace_design_plan(&bytes)?;
            l.selections = Some(table);
            l.kept = true;
        }
        let s = &mut *session.cast::<Session>();
        let action = match &record {
            Record::Press(id) => json!({"press":Listener::node(s,id.clone())?, "inputTarget":id}),
            Record::Type { test_id, text } => {
                json!({"type":Listener::node(s,test_id.clone())?,"text":text,"inputTarget":test_id})
            }
            Record::Texts(id) if id.is_empty() => json!({"screen":true}),
            Record::Texts(id) => json!({"texts":Listener::node(s,id.clone())?, "testId":id}),
            Record::Scroll { test_id, motion } => {
                json!({"scroll":Listener::node(s,test_id.clone())?, "motion":motion, "inputTarget":test_id})
            }
            Record::Back => json!({"back":true}),
            Record::SetToken { .. } => json!({"edited":true}),
            Record::Revisions => json!({"applicationState":true}),
            Record::ReplayDrafts => json!({"replayDrafts":true}),
            Record::Style { test_id, property } => {
                let probe = match exact_style::style_property(property)? {
                    StyleId::TextColor => "colour",
                    StyleId::RowGap => "gap",
                    StyleId::Opacity => "alpha",
                    StyleId::FontSize => "font",
                    _ => {
                        return Err(format!(
                            "UIKit does not observe `{property}`; read its origin with style"
                        ))
                    }
                };
                json!({"style": Listener::node(s, test_id.clone())?, "styleProbe": probe})
            }
            _ => json!({}),
        };
        l.record = Some(record);
        Ok(action)
    })();
    l.output(result.unwrap_or_else(|e| json!({"error":e})), count)
}
/// # Safety
/// The listener is live and exclusive on main.
#[no_mangle]
pub unsafe extern "C" fn exact_host_abort(raw: *mut c_void) {
    let listener = &mut *raw.cast::<Listener>();
    listener.record = None;
    listener.alert_verdict = None;
}
/// # Safety
/// Owners are live and exclusive on main, and target is readable for this call.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_host_alert_action(
    raw: *mut c_void,
    session: *mut c_void,
    target: *const exact_scene::Target,
    _shown: *const exact_engine_api::ShownIdentity,
) -> bool {
    let listener = &mut *raw.cast::<Listener>();
    #[cfg(not(exact_apple_canvas))]
    {
        let verdict = if _shown.is_null() {
            Verdict::Dropped
        } else {
            match exact_apple_images::deliver_alert(session, *target, *_shown) {
                Ok(verdict) => verdict,
                Err(error) => return (&mut *session.cast::<Session>()).record(Err(error)),
            }
        };
        listener.alert_verdict = Some(verdict);
        matches!(verdict, Verdict::Accepted | Verdict::CommitRefused)
    }
    #[cfg(exact_apple_canvas)]
    {
        let session = &mut *session.cast::<Session>();
        let Ok(engine) = session.engine() else {
            return false;
        };
        let event = Event::Native {
            target: *target,
            kind: exact_scene::NativeEvent::Activate,
            request: 0,
            value: String::new(),
        };
        #[cfg(exact_canvas_field_events)]
        let queued = if let Some(shown) = _shown.as_ref() {
            use exact_engine_api::ShownInputs;
            let target = *target;
            engine
                .engine
                .post_shown(*shown, target.revision, target.generation, event)
        } else {
            Verdict::Dropped
        };
        #[cfg(not(exact_canvas_field_events))]
        let queued = engine.post(event);
        let delivered = queued == Verdict::Queued;
        listener.alert_verdict = Some(if delivered { engine.run() } else { queued });
        delivered
    }
}
/// # Safety
/// Owners exclusive on main; texts is readable JSON, count writable; output borrowed until next call.
#[no_mangle]
pub unsafe extern "C" fn exact_host_end(
    raw: *mut c_void,
    session: *mut c_void,
    bytes: *const u8,
    len: usize,
    platform: bool,
    count: *mut usize,
) -> *const u8 {
    let l = &mut *raw.cast::<Listener>();
    let s = &mut *session.cast::<Session>();
    let texts = serde_json::from_slice(slice::from_raw_parts(bytes, len));
    let result = texts
        .map_err(|e| e.to_string())
        .and_then(|texts| l.act(s, texts, platform));
    l.output(json!({"result":result}), count)
}

macro_rules! session_constructor {
    ($name:ident, $measure:ident, $platform:ident, $boot:ident) => {
        /// # Safety
        /// Same ownership and callback requirements as exact_session_create.
        #[cfg(not(exact_apple_canvas))]
        #[no_mangle]
        pub unsafe extern "C" fn $name(
            bytes: *const u8,
            len: usize,
            id: u64,
            width: f32,
            height: f32,
            font: f32,
            measure: exact_apple_session::$measure,
            links: *mut c_void,
        ) -> *mut c_void {
            let _links = exact_apple_session::links::Registry::take(links);
            let result = exact_apple_images::resident_image_session(id, || {
                let engine = exact_apple_session::$boot(
                    slice::from_raw_parts(bytes, len),
                    id,
                    Box::new(exact_apple_session::$platform(measure)),
                    exact_engine_api::Viewport {
                        width,
                        height,
                        font,
                    },
                );
                #[cfg(exact_native)]
                let engine = engine.and_then(exact_apple_images::captured::select_dialog_carrier);
                engine
            });
            match result {
                Ok(raw) => raw,
                Err(e) => {
                    eprintln!("host session refused: {e}");
                    std::ptr::null_mut()
                }
            }
        }
    };
}
session_constructor!(exact_host_session, Measure, PlatformMeasure, core_engine);
session_constructor!(
    exact_host_styled_session,
    StyledMeasure,
    PlatformStyledMeasure,
    core_styled_engine
);
#[cfg(exact_app_calls)]
mod calls;
#[cfg(exact_app_calls)]
mod calls_wire;

#[cfg(exact_app_calls)]
use calls::PressTurns;
#[cfg(not(exact_app_calls))]
trait PressTurns {
    fn latest_press_verdict(&self) -> Verdict;
}
#[cfg(not(exact_app_calls))]
impl<E: Engine> PressTurns for exact_apple_session::SessionLoader<E> {
    #[inline(always)]
    fn latest_press_verdict(&self) -> Verdict {
        self.turns(0)
            .last()
            .map_or(Verdict::Idle, |turn| turn.verdict)
    }
}

#[cfg(all(test, not(exact_apple_canvas), not(exact_app_calls)))]
mod reply_tests;
