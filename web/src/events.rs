//! Every generated event has a web disposition. Only reached attachment mechanisms ship.
use exact_plan::{EventKind, Plan};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Carried {
    None,
    Text,
    Control,
    Selection,
    Select,
    Checked,
    Files,
    Number,
    Key,
    Hover,
    Scroll,
    Wheel,
    Resize,
    Pointer,
    Intersection,
    Location,
    HeightRelease,
    DetentRelease,
    TransformRelease,
    TransformGeometry,
    PanRelease,
    ReorderDrop,
    MediaTime,
    MediaDuration,
    ImageError,
    MediaError,
    MediaFullscreen,
    Toggle,
    Mouse,
    Focus,
    Message,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Attachment {
    Listener,
    Capture,
    Hover,
    Pointer,
    Frame,
    Resize,
    Edge,
    Intersection,
    Navigation,
    Form,
    HeightDrag,
    LayoutPan,
    Gesture,
    Reorder,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lowered {
    pub dom: &'static str,
    pub inline: bool,
    pub carried: Carried,
    pub attachment: Attachment,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Disposition {
    Lowered(Lowered),
    Refused(&'static str),
}
#[rustfmt::skip]
#[deny(unreachable_patterns)]
pub(crate) const fn disposition(kind: EventKind) -> Disposition {
    use EventKind as E;
    match kind {
        E::Press => Disposition::Lowered(Lowered { dom: "click", inline: true, carried: Carried::Mouse, attachment: Attachment::Listener }),
        E::Change => Disposition::Lowered(Lowered { dom: "change", inline: false, carried: Carried::Control, attachment: Attachment::Listener }),
        E::Hover => Disposition::Lowered(Lowered { dom: "pointerenter", inline: false, carried: Carried::Hover, attachment: Attachment::Hover }),
        E::Focus => Disposition::Lowered(Lowered { dom: "focus", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Blur => Disposition::Lowered(Lowered { dom: "blur", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Key => Disposition::Lowered(Lowered { dom: "keydown", inline: false, carried: Carried::Key, attachment: Attachment::Listener }),
        E::Submit => Disposition::Lowered(Lowered { dom: "submit", inline: false, carried: Carried::None, attachment: Attachment::Form }),
        E::Load => Disposition::Lowered(Lowered { dom: "load", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Message => Disposition::Lowered(Lowered { dom: "message", inline: false, carried: Carried::Message, attachment: Attachment::Listener }),
        E::Contextmenu => Disposition::Lowered(Lowered { dom: "contextmenu", inline: false, carried: Carried::Pointer, attachment: Attachment::Listener }),
        E::Dblclick => Disposition::Lowered(Lowered { dom: "dblclick", inline: false, carried: Carried::None, attachment: Attachment::Gesture }),
        E::Swiperight => Disposition::Lowered(Lowered { dom: "swiperight", inline: false, carried: Carried::None, attachment: Attachment::Gesture }),
        E::Scroll => Disposition::Lowered(Lowered { dom: "scroll", inline: false, carried: Carried::Scroll, attachment: Attachment::Frame }),
        E::Navigate => Disposition::Lowered(Lowered { dom: "navigate", inline: false, carried: Carried::Location, attachment: Attachment::Navigation }),
        E::Heightrelease => Disposition::Lowered(Lowered { dom: "heightrelease", inline: false, carried: Carried::HeightRelease, attachment: Attachment::HeightDrag }),
        E::Transformgeometry => Disposition::Lowered(Lowered { dom: "transformgeometry", inline: false, carried: Carried::TransformGeometry, attachment: Attachment::Gesture }),
        E::Transformrelease => Disposition::Lowered(Lowered { dom: "transformrelease", inline: false, carried: Carried::TransformRelease, attachment: Attachment::Gesture }),
        E::Reorderdrop => Disposition::Lowered(Lowered { dom: "reorderdrop", inline: false, carried: Carried::ReorderDrop, attachment: Attachment::Reorder }),
        E::Reachstart => Disposition::Lowered(Lowered { dom: "reachstart", inline: false, carried: Carried::None, attachment: Attachment::Edge }),
        E::Reachend => Disposition::Lowered(Lowered { dom: "reachend", inline: false, carried: Carried::None, attachment: Attachment::Edge }),
        E::Loadedmetadata => Disposition::Lowered(Lowered { dom: "loadedmetadata", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Durationchange => Disposition::Lowered(Lowered { dom: "durationchange", inline: false, carried: Carried::MediaDuration, attachment: Attachment::Listener }),
        E::Timeupdate => Disposition::Lowered(Lowered { dom: "timeupdate", inline: false, carried: Carried::MediaTime, attachment: Attachment::Listener }),
        E::Play => Disposition::Lowered(Lowered { dom: "play", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Playing => Disposition::Lowered(Lowered { dom: "playing", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Pause => Disposition::Lowered(Lowered { dom: "pause", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Ended => Disposition::Lowered(Lowered { dom: "ended", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Waiting => Disposition::Lowered(Lowered { dom: "waiting", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Seeking => Disposition::Lowered(Lowered { dom: "seeking", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Seeked => Disposition::Lowered(Lowered { dom: "seeked", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Ratechange => Disposition::Lowered(Lowered { dom: "ratechange", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Volumechange => Disposition::Lowered(Lowered { dom: "volumechange", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Error => Disposition::Lowered(Lowered { dom: "error", inline: false, carried: Carried::MediaError, attachment: Attachment::Listener }),
        E::Canplay => Disposition::Lowered(Lowered { dom: "canplay", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Pancancel => Disposition::Lowered(Lowered { dom: "pancancel", inline: false, carried: Carried::None, attachment: Attachment::LayoutPan }),
        E::Pan => Disposition::Lowered(Lowered { dom: "pan", inline: false, carried: Carried::PanRelease, attachment: Attachment::LayoutPan }),
        E::Select => Disposition::Lowered(Lowered { dom: "select", inline: false, carried: Carried::Select, attachment: Attachment::Listener }),
        E::Refresh => Disposition::Refused("refresh needs its own web delivery mechanism"),
        E::Input => Disposition::Lowered(Lowered { dom: "input", inline: true, carried: Carried::Text, attachment: Attachment::Listener }),
        E::Cancel => Disposition::Lowered(Lowered { dom: "cancel", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Panrelease => Disposition::Lowered(Lowered { dom: "panrelease", inline: false, carried: Carried::PanRelease, attachment: Attachment::LayoutPan }),
        E::Pointerdown => Disposition::Lowered(Lowered { dom: "pointerdown", inline: false, carried: Carried::Pointer, attachment: Attachment::Pointer }),
        E::Pointerup => Disposition::Lowered(Lowered { dom: "pointerup", inline: false, carried: Carried::Pointer, attachment: Attachment::Pointer }),
        E::Pointermove => Disposition::Lowered(Lowered { dom: "pointermove", inline: false, carried: Carried::Pointer, attachment: Attachment::Pointer }),
        E::Copy => Disposition::Refused("copy needs its own web delivery mechanism"),
        E::Cut => Disposition::Refused("cut needs its own web delivery mechanism"),
        E::Paste => Disposition::Refused("paste needs its own web delivery mechanism"),
        E::Selectionchange => Disposition::Lowered(Lowered { dom: "selectionchange", inline: false, carried: Carried::Selection, attachment: Attachment::Listener }),
        E::Beforeunload => Disposition::Refused("beforeunload needs its own web delivery mechanism"),
        E::Wheel => Disposition::Lowered(Lowered { dom: "wheel", inline: false, carried: Carried::Wheel, attachment: Attachment::Listener }),
        E::Drop => Disposition::Refused("drop needs its own web delivery mechanism"),
        E::Resize => Disposition::Lowered(Lowered { dom: "resize", inline: false, carried: Carried::Resize, attachment: Attachment::Resize }),
        E::Seekbackward => Disposition::Refused("seekbackward needs its own web delivery mechanism"),
        E::Seekforward => Disposition::Refused("seekforward needs its own web delivery mechanism"),
        E::Seekto => Disposition::Refused("seekto needs its own web delivery mechanism"),
        E::Previoustrack => Disposition::Refused("previoustrack needs its own web delivery mechanism"),
        E::Nexttrack => Disposition::Refused("nexttrack needs its own web delivery mechanism"),
        E::Stop => Disposition::Refused("stop needs its own web delivery mechanism"),
        E::Fullscreenchange => Disposition::Lowered(Lowered { dom: "fullscreenchange", inline: false, carried: Carried::MediaFullscreen, attachment: Attachment::Listener }),
        E::Keyup => Disposition::Lowered(Lowered { dom: "keyup", inline: false, carried: Carried::Key, attachment: Attachment::Listener }),
        E::Keycapture => Disposition::Lowered(Lowered { dom: "keydown", inline: false, carried: Carried::Key, attachment: Attachment::Capture }),
        E::Intersect => Disposition::Lowered(Lowered { dom: "intersect", inline: false, carried: Carried::Intersection, attachment: Attachment::Intersection }),
        E::Focusin => Disposition::Lowered(Lowered { dom: "focusin", inline: false, carried: Carried::Focus, attachment: Attachment::Listener }),
        E::Focusout => Disposition::Lowered(Lowered { dom: "focusout", inline: false, carried: Carried::Focus, attachment: Attachment::Listener }),
        E::Close => Disposition::Lowered(Lowered { dom: "close", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Toggle => Disposition::Lowered(Lowered { dom: "toggle", inline: false, carried: Carried::Toggle, attachment: Attachment::Listener }),
        E::Keyboardgeometrychange => Disposition::Refused("keyboardgeometrychange requires a host keyboard geometry source"),
        E::Scrollend => Disposition::Lowered(Lowered { dom: "scrollend", inline: false, carried: Carried::None, attachment: Attachment::Listener }),
        E::Beforeinput => Disposition::Refused("beforeinput needs its own web delivery mechanism"),
        E::Midimessage => Disposition::Refused("midimessage needs its own web delivery mechanism"),
        E::Dragstart | E::Dragend => Disposition::Refused("dragstart and dragend need a web transfer source"),
        E::Dragenter => Disposition::Refused("dragenter needs its own web delivery mechanism"),
        E::Dragover => Disposition::Refused("dragover needs a web drag source"),
        E::Dragleave => Disposition::Refused("dragleave needs its own web delivery mechanism"),
        E::Currententrychange => Disposition::Refused("currententrychange needs its own web delivery mechanism"),
        E::Navigatesuccess => Disposition::Refused("navigatesuccess needs its own web delivery mechanism"),
        E::Navigateerror => Disposition::Refused("navigateerror needs its own web delivery mechanism"),
        E::Atompress => Disposition::Refused("atompress needs its own web delivery mechanism"),
        E::Newwindow => Disposition::Refused("newwindow needs its own web delivery mechanism"),
        E::Download => Disposition::Refused("download needs its own web delivery mechanism"),
        E::Capture => Disposition::Refused("capture needs its own web delivery mechanism"),
        E::Userpromptopened => Disposition::Refused("userpromptopened needs its own web delivery mechanism"),
        E::Enterpictureinpicture => Disposition::Refused("enterpictureinpicture needs its own web delivery mechanism"),
        E::Leavepictureinpicture => Disposition::Refused("leavepictureinpicture needs its own web delivery mechanism"),
        E::Pictureinpictureerror => Disposition::Refused("pictureinpictureerror needs its own web delivery mechanism"),
        E::Historyswipe => Disposition::Refused("historyswipe needs its own web delivery mechanism"),
        E::Swipeleft => Disposition::Lowered(Lowered { dom: "swipeleft", inline: false, carried: Carried::None, attachment: Attachment::Gesture }),
        E::Scrolldragstart => Disposition::Refused("scrolldragstart needs its own web delivery mechanism"),
        E::Scrolldragend => Disposition::Refused("scrolldragend needs its own web delivery mechanism"),
        E::Detentrelease => Disposition::Lowered(Lowered { dom: "detentrelease", inline: false, carried: Carried::DetentRelease, attachment: Attachment::Gesture }),
        E::Longpress => Disposition::Lowered(Lowered { dom: "longpress", inline: false, carried: Carried::None, attachment: Attachment::Gesture }),
    }
}
pub(crate) fn admit(kind: EventKind) -> Result<Lowered, String> {
    admit_for(kind, false)
}
pub(crate) fn admit_for(kind: EventKind, window: bool) -> Result<Lowered, String> {
    if !window {
        match kind {
            EventKind::Reachstart => {
                return Err("reachstart needs an admitted windowed list with keyed rows".into())
            }
            EventKind::Intersect => {
                return Err("intersect needs a row inside an admitted windowed list".into())
            }
            _ => {}
        }
    }
    match disposition(kind) {
        Disposition::Lowered(row) => Ok(row),
        Disposition::Refused(reason) => Err(reason.into()),
    }
}
pub(crate) fn on_control(mut row: Lowered, kind: &str) -> Lowered {
    if matches!(row.carried, Carried::Text | Carried::Control) {
        row.carried = match kind {
            "checkbox" => Carried::Checked,
            "file" => Carried::Files,
            "range" => Carried::Number,
            _ => Carried::Text,
        };
    }
    row
}
pub(crate) fn extended(kind: EventKind) -> bool {
    matches!(
        disposition(kind),
        Disposition::Lowered(Lowered { inline: false, .. })
    )
}
pub(crate) fn replace_once(
    source: &str,
    anchor: &str,
    replacement: &str,
) -> Result<String, String> {
    if source.matches(anchor).count() != 1 {
        return Err(format!(
            "event attachment needs exactly one {anchor:?} hook; restore the DOM attachment seam"
        ));
    }
    Ok(source.replacen(anchor, replacement, 1))
}
/// The runner appends carried values after authored arguments. Scroll always
/// carries two offsets, followed by its record only when the action declares it.
pub(crate) fn arguments(
    row: Lowered,
    count: usize,
    window: bool,
) -> Result<Vec<&'static str>, String> {
    const INPUT_DETAIL: &str = "e.selection??((v,t)=>[e.target.value??t.value,!!(e.target.checked??t.checked),t.selectionStart??0,t.selectionEnd??0,t.selectionDirection??'none',v.inputType??'',v.data??null,!!v.cancelable,!!(v.isComposing||t.composing||t._eventComposing)])(e.raw??e,e.field??e.target)";
    if count == 1 && matches!(row.carried, Carried::Select | Carried::Selection) {
        return Ok(vec![INPUT_DETAIL]);
    }
    let values: &[&str] = match row.carried {
        Carried::Selection | Carried::Select => &[],
        Carried::None => &[],
        Carried::Location => &["e.location"],
        Carried::Text => &[crate::control_emission::PAYLOAD, INPUT_DETAIL],
        Carried::Files => &["e.picked.map(f=>[f.path,f.name,f.type,f.size,f.width??null,f.height??null,f.duration??null])"],
        Carried::Checked => &[crate::control_emission::CHECKED, INPUT_DETAIL],
        Carried::Number => &[crate::control_emission::NUMBER, INPUT_DETAIL],
        Carried::Control => &[crate::control_emission::CONTROL, INPUT_DETAIL],
        Carried::Key => &[
            "e.key",
            "[e.key,e.shiftKey,e.ctrlKey,e.altKey,e.metaKey,e.code,e.repeat,e.isComposing]",
        ],
        Carried::Hover => &["e.type==='pointerenter'"],
        Carried::Intersection => &["[e.isIntersecting,e.intersectionRatio]"],
        Carried::HeightRelease => &["e.height", "e.velocity"],
        Carried::DetentRelease => &["e.target", "e.velocity"],
        Carried::TransformRelease => &[
            "e.detail[0]",
            "e.detail[1]",
            "e.detail[2]",
            "e.detail[3]",
            "e.detail[4]",
            "e.detail[5]",
        ],
        Carried::TransformGeometry => &["e.detail[0]", "e.detail[1]", "e.detail[2]", "e.detail[3]"],
        Carried::PanRelease => &["e.detail[0]", "e.detail[1]"],
        Carried::ReorderDrop => &["e.item", "e.before", "[e.from,e.to]"],
        Carried::MediaTime => &["Number.isFinite(e.target?.currentTime)?e.target.currentTime:0"],
        Carried::MediaDuration => &["Number.isFinite(e.target?.duration)?e.target.duration:0"],
        Carried::ImageError => &["'error'"],
        Carried::MediaError => &["e.message??e.mediaError??mediaErrorCode(e.target)"],
        Carried::MediaFullscreen => &["document.fullscreenElement===e.target"],
        Carried::Mouse => &["[!!e.shiftKey,!!e.ctrlKey,!!e.altKey,!!e.metaKey,e.clientX??0,e.clientY??0,e.detail??0]"],
        Carried::Focus => &["[e.target.id??'',e.relatedTarget?.id||null]"],
        Carried::Toggle => &["[e.oldState,e.newState]"],
        Carried::Message => &["e.data==null?'':String(e.data)"],
        Carried::Pointer => &["pointerPayload(e)"],
        Carried::Wheel => &["wheelPayload(e)"],
        Carried::Resize => &["e.width", "e.height"],
        Carried::Scroll if window && count == 3 => &[
            "e.target.scrollLeft",
            "e.target.scrollTop",
            "[e.target.scrollLeft,e.target.scrollTop,e.target.scrollWidth,e.target.scrollHeight,e.target.clientWidth,e.target.clientHeight,e.firstVisibleKey,e.firstVisibleOffset]",
        ],
        Carried::Scroll => &[
            "e.target.scrollLeft",
            "e.target.scrollTop",
            "[e.target.scrollLeft,e.target.scrollTop,e.target.scrollWidth,e.target.scrollHeight,e.target.clientWidth,e.target.clientHeight,null,0]",
        ],
    };
    if count > values.len() {
        return Err(
            "event parameters need the carried value or record supported by their kind".into(),
        );
    }
    Ok(values[..count].to_vec())
}
pub(crate) fn event_field(kind: EventKind) -> String {
    let row = admit_for(kind, true).expect("admission checked the event row");
    format!(
        ",event:{}",
        serde_json::json!([row.dom, format!("{:?}", row.attachment)])
    )
}
#[path = "reach.rs"]
pub(crate) mod reach;
pub(crate) fn form(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    node.node_type == exact_kernel_style::NodeType::TextInput as u8
        && node
            .handlers
            .iter()
            .any(|h| plan.handler(h).event == EventKind::Submit)
}
pub(crate) fn multiple(plan: &Plan) -> bool {
    plan.nodes.iter().any(|n| n.handlers.len > 1)
}
pub(crate) fn extended_events(
    mut nodes: impl Iterator<Item = exact_plan::NodesRow>,
    mut events: impl Iterator<Item = EventKind>,
) -> bool {
    nodes.any(|n| n.handlers.len > 1)
        || events.any(|event| {
            matches!(
                event,
                EventKind::Submit
                    | EventKind::Select
                    | EventKind::Selectionchange
                    | EventKind::Wheel
                    | EventKind::Resize
                    | EventKind::Pointerdown
                    | EventKind::Pointermove
                    | EventKind::Pointerup
            )
        })
}
pub(crate) fn kinds(plan: &Plan) -> Vec<EventKind> {
    (0..plan.handlers.len())
        .map(|index| plan.handler(exact_plan::HandlersId(index as u32)).event)
        .collect()
}
/// Whether `site` carries a compiler-lowered `gesture="..."` dataset binding.
pub(crate) fn node_has_gesture(plan: &exact_plan::Plan, site: usize) -> bool {
    plan.node(exact_plan::NodesId(site as u32))
        .bindings
        .iter()
        .map(|id| plan.binding(id))
        .any(|b| dataset_mentions(plan, &b, "exact-gesture"))
}

pub(crate) fn dataset(binding: &exact_plan::BindingsRow) -> bool {
    binding.kind == exact_plan::BindingKind::Prop
        && binding.id == exact_kernel_style::PropId::Dataset as u16
}

pub(crate) fn dataset_mentions(
    plan: &exact_plan::Plan,
    binding: &exact_plan::BindingsRow,
    word: &str,
) -> bool {
    dataset(binding)
        && exact_plan::bytecode::instructions(plan.code(binding.expr)).any(|ins| {
            ins.is_ok_and(|i| {
                i.op == exact_plan::Opcode::Str
                    && plan.str(exact_plan::StrId(i.args[0] as u32)) == word
            })
        })
}

pub(crate) fn layout_pan(plan: &Plan) -> bool {
    plan.handlers.iter().any(|h| h.event == EventKind::Pan)
        || (plan
            .handlers
            .iter()
            .any(|h| h.event == EventKind::Panrelease)
            && plan.nodes.iter().enumerate().any(|(site, node)| {
                node.handlers
                    .iter()
                    .any(|id| plan.handler(id).event == EventKind::Panrelease)
                    && !node_has_gesture(plan, site)
            }))
}
pub(crate) fn keyboard(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Key | EventKind::Keyup | EventKind::Keycapture
    )
}

/// A held press needs the original click's count, point and modifiers.
/// Keep the native click shortcut for plans without a press record.
pub(crate) fn replay_click(mouse: bool) -> &'static str {
    if mouse {
        "dispatchEvent(new MouseEvent('click',e))"
    } else {
        "click()"
    }
}

pub(crate) fn menu_record(plan: &Plan, handler: &exact_plan::HandlersRow) -> bool {
    handler.event == EventKind::Contextmenu
        && plan.action(handler.action).params.len > handler.args.len
}

pub(crate) fn key_record(plan: &Plan, handler: &exact_plan::HandlersRow) -> bool {
    keyboard(handler.event) && plan.action(handler.action).params.len > handler.args.len + 1
}

pub(crate) fn hover(plan: &Plan) -> bool {
    plan.handlers.iter().any(|h| h.event == EventKind::Hover)
}
/// The route commit's read of whether the focused node listens for `blur`, from what the
/// listener's attachment writes: its `_events` entry where rows can carry several handlers,
/// otherwise the `_retireBlur` mark (`runtime_for`). A document with an element always has an
/// active element (the body when nothing else is focused), so the read does not guard it.
pub(crate) fn focused_blur(plan: &Plan) -> String {
    if multiple(plan) {
        let row = admit_for(EventKind::Blur, true).expect("blur is admitted");
        format!(
            "||document.activeElement._events?.['{}:{:?}']",
            row.dom, row.attachment
        )
    } else {
        "||document.activeElement._retireBlur".into()
    }
}
pub(crate) fn runtime(plan: &Plan, input: bool) -> String {
    runtime_for_plan(plan, multiple(plan), input)
}
pub(crate) fn direct_form_runtime() -> String {
    runtime_for(
        &[EventKind::Submit],
        false,
        false,
        false,
        false,
        &crate::control_emission::RowHooks::default(),
    )
}
fn runtime_for_plan(plan: &Plan, multi: bool, input: bool) -> String {
    runtime_for(
        &kinds(plan),
        multi,
        input,
        false,
        false,
        &crate::control_emission::RowHooks {
            retired_events: hover(plan),
            layout_pan: layout_pan(plan),
            menu_pointer: plan.handlers.iter().any(|h| menu_record(plan, &h)),
            settle_cancelled_input: plan.router.is_none(),
            route_blur: plan.router.is_some(),
            ..Default::default()
        },
    )
}
const INPUT_START: &str = "if(row.event[0]==='input'){n.onbeforeinput=()=>{n._eventEnding=false};n.addEventListener('compositionstart',()=>{n._eventEnding=false;n._eventComposing=true";
const INPUT_COMMIT: &str = "});n.addEventListener('compositionend',e=>{n._eventComposing=false;";
const INPUT_END: &str = "});n.addEventListener('input',e=>{if(e.isComposing||n._eventComposing)return;if(n._eventEnding){n._eventEnding=false;return}run(e)});return;}";
fn runtime_for(
    kinds: &[EventKind],
    multi: bool,
    input: bool,
    owned: bool,
    routed: bool,
    hooks: &crate::control_emission::RowHooks,
) -> String {
    let crate::control_emission::RowHooks {
        control_dispatch: controls,
        retired_events: retire,
        retain_events,
        window_reach,
        contained_reach,
        window_measured_reach,
        window_scroll,
        window_margin,
        route_blur,
        ..
    } = *hooks;
    let rows: Vec<_> = kinds
        .iter()
        .copied()
        .filter(|k| {
            multi
                || extended(*k)
                || (input && *k == EventKind::Input)
                || (hooks.native_views && *k == EventKind::Press)
        })
        .filter_map(|k| admit_for(k, true).ok())
        .collect();
    let hover = rows.iter().any(|row| row.attachment == Attachment::Hover);
    let pointers = rows.iter().any(|row| row.attachment == Attachment::Pointer);
    let blur = retire && focus_loss(kinds);
    let focusout = retire && kinds.contains(&EventKind::Focusout);
    let mut removal = String::new();
    if kinds.contains(&EventKind::Wheel) {
        removal.push_str(include_str!("wheel.js"));
    }
    let resize = kinds.contains(&EventKind::Resize);
    if resize {
        removal.push_str(include_str!("resize.js"));
    }
    if pointers || (hooks.menu_pointer && kinds.contains(&EventKind::Contextmenu)) {
        removal.push_str(include_str!("pointer-payload.js"));
    }
    if pointers {
        removal.push_str(include_str!("pointer.js"));
    }
    let ownership = retire && (routed || owned);
    if ownership {
        removal.push_str(if routed {
            "function retireOwner(){const visit=published?.stack.at(-1)?.[0];return()=>routeTop()[0]===visit;}"
        } else {
            "const retireOwner=()=>()=>!hidden;"
        });
    }
    if blur {
        removal.push_str("let retiredBlur;function releaseBlur(){const blur=retiredBlur;retiredBlur=undefined;if(blur)queueMicrotask(blur);}");
    }
    if retire {
        let focus = if blur {
            let (owner, guard) = if ownership {
                (",owns=retireOwner()", "owns()&&")
            } else {
                ("", "")
            };
            if focusout {
                // Retirement walks parents first. Replay only listeners that could not
                // receive the native event on this branch, after the turn commits.
                format!(
                    r#"if(node===document.activeElement){{
                    const out=[];
                    for(let p=node;p?._retired;p=p.parentElement)
                        if(p._retireOut)out.push(p._retireOut.bind(p));
                    const blur=node._retireBlur{owner};
                    if(blur||out.length)retiredBlur=()=>{{
                        {guard}blur?.call(node,{{target:node,stopPropagation(){{}}}});
                        const e={{target:node,relatedTarget:null,stopPropagation(){{this.cancelBubble=true}}}};
                        for(const run of out)if({guard}!e.cancelBubble)run(e);
                    }};
                }}"#
                )
            } else {
                format!("if(node._retireBlur&&document.activeElement===node){{const blur=node._retireBlur{owner};retiredBlur=()=>{guard}blur.call(node,{{target:node,stopPropagation(){{}}}});}}")
            }
        } else {
            String::new()
        };
        let release = if pointers { "retirePointer(node);" } else { "" };
        let pointer = match (hover, ownership) {
            (true, true) => "retireHover(node,retireOwner);",
            (true, false) => "retireHover(node);",
            _ => "",
        };
        let unobserve = if resize { "retireResize(node);" } else { "" };
        removal.push_str(&format!("function retireEvents(node){{node._retired=true;{focus}{release}{pointer}{unobserve}for(const child of node.children??node._slots.values())retireEvents(child);}}"));
    }
    if rows.is_empty() {
        return removal;
    }
    let mut out = String::from("function attachEvent(n,row){");
    if hooks.text_input {
        out.push_str("if(n._control&&row.event[0]==='input')return;");
    }
    out.push_str(if multi {
        "const id=row.event.join(':');(n._events??={})[id]=row.press;"
    } else {
        "n._eventRun=row.press;"
    });
    let live = if retire { "!n._retired&&" } else { "" };
    if rows.iter().any(|row| row.attachment == Attachment::Form) {
        let form_live = if retire { "&&!n._retired" } else { "" };
        let submit = if routed && hooks.ordered {
            "const run=n._submitRun;if(run){e.preventDefault();run.call(n,e)}"
        } else {
            "e.preventDefault();n._submitRun(e)"
        };
        let owner = if owned { "regionState.submit=" } else { "" };
        out=format!("r.addEventListener('submit',{owner}e=>{{const n=e.target.matches('[data-submit]')?e.target:e.target.querySelector('[data-submit]');if(n&&r.isConnected&&r.contains(n){form_live}){{{submit}}}}});")+&out;
        out.push_str("if(row.event[1]==='Form'){n._submitRun=row.press;n.setAttribute('data-submit','');return;}");
    }
    if rows
        .iter()
        .any(|row| row.attachment == Attachment::Navigation)
    {
        out.push_str(if retain_events {
            "if(row.event[1]==='Navigation'){n._navigateRun=row.press;if(n.dataset.routeNavigate!=='')n.dataset.routeNavigate='';return;}"
        } else {
            "if(row.event[1]==='Navigation'){n._navigateRun=row.press;n.setAttribute('data-route-navigate','');return;}"
        });
    }
    if rows.iter().any(|row| row.attachment == Attachment::Edge) {
        let edge = reach::runtime(
            window_reach,
            contained_reach,
            retire,
            window_measured_reach,
            kinds.contains(&EventKind::Reachstart),
            window_margin.0,
            window_margin.1,
        );
        out = edge + &out;
        out.push_str(if multi {
            "if(row.event[1]==='Edge'){n._eventRun=row.press;listEdge(n,row);return;}"
        } else {
            "if(row.event[1]==='Edge'){listEdge(n,row);return;}"
        });
    }
    let (attach, call) = if multi {
        (
            "if((n._eventAttached??=new Set()).has(id))return;n._eventAttached.add(id);",
            "n._events[id]",
        )
    } else {
        (
            "if(n._eventAttached)return;n._eventAttached=true;",
            "n._eventRun",
        )
    };
    let dispatch = if hooks.text_input && controls == Some(true) {
        format!("controlRun(n,e,{call})")
    } else if controls == Some(true) {
        format!("controlRun(n,e,e=>{call}(e))")
    } else {
        format!("{call}(e)")
    };
    // A consumed key can unmount its sheet before bubbling to a shortcut
    // on the next route. Never send that key to the new view.
    let dispatch = if routed && kinds.contains(&EventKind::Key) {
        format!(
            "!(e.type==='keydown'&&e.defaultPrevented&&e.target?.isConnected===false)&&{dispatch}"
        )
    } else {
        dispatch
    };
    if kinds.contains(&EventKind::Blur) && (retire || route_blur && !multi) {
        out.push_str("if(row.event[0]==='blur')n._retireBlur=row.press;");
    }
    if focusout {
        out.push_str("if(row.event[0]==='focusout')n._retireOut=row.press;");
    }
    if kinds.contains(&EventKind::Error) {
        out.push_str("if(row.event[0]==='error')n._mediaError=row.press;");
    }
    if kinds.iter().any(|k| {
        matches!(
            k,
            EventKind::Press
                | EventKind::Change
                | EventKind::Hover
                | EventKind::Focus
                | EventKind::Blur
                | EventKind::Key
                | EventKind::Submit
                | EventKind::Load
                | EventKind::Message
        )
    }) && hooks.native_views
    {
        out.push_str("const mv=row.press.moduleEvent?'exact:event:'+row.press.moduleEvent:{click:'press',change:'change',pointerenter:'hover',focus:'focus',blur:'blur',keydown:'key',submit:'submit',load:'load',message:'message'}[row.event[0]];if(mv)(n._modEvents??={})[mv]=row.press;");
    }
    if hooks.text_input && controls == Some(true) {
        out.push_str(&format!("{attach}const run=e=>{dispatch};"));
    } else {
        out.push_str(&format!(
            "{attach}const run=e=>{{if(r.isConnected&&r.contains(n)&&{live}{call}){dispatch}}};"
        ));
    }
    if controls.is_some() && !hooks.text_input {
        out.push_str("if(n._control&&(row.event[0]==='input'||row.event[0]==='change'))return;");
    } else if controls.is_none() && (input || multi) && kinds.contains(&EventKind::Input) {
        let selection_edit = hooks.settle_cancelled_input && multi;
        out.push_str(INPUT_START);
        if selection_edit && hooks.unbound_multi_input {
            out.push_str(&crate::control_emission::owned(";n._eventBefore=n.value"));
        }
        out.push_str(INPUT_COMMIT);
        if selection_edit {
            out.push_str(&crate::control_emission::owned(if hooks.unbound_multi_input {
                "n._eventEnding=true;const prior=n._eventBefore;delete n._eventBefore;if(e.data!==''||n.value!==(n.model??prior))run(e)"
            } else {
                "n._eventEnding=true;if(e.data!==''||n.value!==n.model)run(e)"
            }));
        } else if hooks.settle_cancelled_input {
            out.push_str(&crate::control_emission::owned(
                "n._eventEnding=true;if(e.data!=='')run(e);else if(n.model!=null&&n.value!==n.model)n.value=n.model",
            ));
        } else {
            out.push_str("run(e);n._eventEnding=true");
        }
        out.push_str(INPUT_END);
    }
    if kinds.contains(&EventKind::Selectionchange) || kinds.contains(&EventKind::Select) {
        removal.push_str(include_str!("selection.js"));
        out.push_str("if(row.event[0]==='selectionchange'||row.event[0]==='select'){attachSelection(n,row.event[0],run);return;}");
    }
    if resize {
        out.push_str("if(row.event[1]==='Resize'){observeElement(n,run);return;}");
    }
    if kinds.contains(&EventKind::Close) {
        out.push_str("if(row.event[0]==='close'){n.addEventListener('close',e=>{if(e.target===n&&!n.open)run(e)});return;}");
    }
    if kinds.contains(&EventKind::Scrollend) {
        // Deliver the last coalesced scroll offset before the end event.
        out.push_str("if(row.event[0]==='scrollend'){n.addEventListener('scrollend',e=>requestAnimationFrame(()=>run(e)));return;}");
    }
    if rows.iter().any(|r| r.attachment == Attachment::Frame) {
        out.push_str("if(row.event[1]==='Frame'){");
        if window_scroll {
            out.push_str("const state=windowLists.get(n);if(state?.scrollRecord){state.reportScroll=run;return;}");
        }
        out.push_str("let pending=false;n.addEventListener('scroll',()=>{if(pending)return;pending=true;requestAnimationFrame(()=>{pending=false;run({target:n,stopPropagation(){}})})},{passive:true});return;}");
    }
    if pointers {
        out.push_str("if(row.event[1]==='Pointer'){attachPointer(n,row.event[0],run);return;}");
    }
    if kinds.contains(&EventKind::Intersect) {
        out.push_str("if(row.event[1]==='Intersection'){windowObserveIntersection(n,run);return;}");
    }
    if hover {
        out.push_str(&format!("if(row.event[1]==='Hover'){{const deliver=e=>{call}?.call(n,e),sample=e=>{{if(e.pointerType!=='touch'||e.type==='pointerleave'&&hover.hot?.node===n)queueHover(n,deliver,e);}};n.addEventListener(row.event[0],sample);n.addEventListener('pointerleave',sample);return;}}"));
    }
    if hooks.layout_pan || kinds.contains(&EventKind::Heightrelease) {
        removal.push_str(include_str!("drag-velocity.js"));
    }
    if hooks.layout_pan {
        removal.push_str(include_str!("layout-pan.js"));
        out.push_str("if(row.event[1]==='LayoutPan'){const type=row.event[0];if(type==='panrelease'&&n.dataset.exactGesture!==undefined)n.$panrelease=(...detail)=>run({detail,stopPropagation(){}});else attachLayoutPan(n,type,run);return;}");
    } else if kinds.contains(&EventKind::Panrelease) {
        out.push_str("if(row.event[1]==='LayoutPan'){n.$panrelease=(...detail)=>run({detail,stopPropagation(){}});return;}");
    }
    if kinds.contains(&EventKind::Heightrelease) {
        removal.push_str(include_str!("height-drag.js"));
        out.push_str("if(row.event[1]==='HeightDrag'){if(n.dataset.exactGesture!==undefined){n.$heightrelease=(h,v)=>run({stopPropagation(){},height:h,velocity:v});return;}attachHeightDrag(n,run);return;}");
    }
    if rows
        .iter()
        .any(|r| matches!(r.attachment, Attachment::Gesture | Attachment::Reorder))
    {
        out.push_str(
            "if(row.event[1]==='Gesture'){const k=row.event[0];const h=(...a)=>run({stopPropagation(){},detail:a,target:a[0],velocity:a[1],height:a[0]});if(k==='swiperight')n.$swipe=h;else if(k==='swipeleft')n.$swipeleft=h;else if(k==='detentrelease')n.$detentrelease=h;else if(k==='transformrelease')n.$trelease=h;else if(k==='transformgeometry')n.$tgeometry=h;else if(k==='dblclick')n.$dblclick=h;else if(k==='longpress')n.$longpress=h;else if(k==='heightrelease')n.$heightrelease=h;return;}if(row.event[1]==='Reorder'){n.$reorderdrop=(item,before,ev)=>run({stopPropagation(){},item,before,from:ev?.from??'',to:ev?.to??''});return;}",
        );
    }
    out.push_str(if hooks.text_input {
        "n.addEventListener(row.event[0],run,row.event[1]==='Capture');}"
    } else {
        "n.addEventListener(row.event[0],e=>{run(e)},row.event[1]==='Capture');}"
    });
    if hover {
        removal.push_str(include_str!("hover.js"));
    }
    removal + &out
}
pub(crate) fn focus_loss(kinds: &[EventKind]) -> bool {
    kinds.contains(&EventKind::Blur) || kinds.contains(&EventKind::Focusout)
}

pub(crate) fn retirement_turn(
    mut runtime: String,
    hover: bool,
    blur: bool,
    dialog: bool,
) -> Result<String, String> {
    let reset = format!(
        "{}{}",
        if blur { "retiredBlur=undefined;" } else { "" },
        if hover { "retiredHover=undefined;" } else { "" }
    );
    let blur = if blur { "releaseBlur();" } else { "" };
    // The staged focus actions must be queued before a removed node's blur.
    let (before, after) = if dialog { ("", blur) } else { (blur, "") };
    let release = format!("{before}{}", if hover { "releaseHover();" } else { "" });
    for (anchor, body) in [
        ("/*events.begin*/", reset.as_str()),
        ("/*events.commit*/", release.as_str()),
        ("/*events.after-dialog*/", after),
        ("/*events.refuse*/", reset.as_str()),
    ] {
        runtime = replace_once(&runtime, anchor, body)?;
    }
    Ok(runtime)
}

/// Keep press/input output byte-identical when a plan reaches no new mechanism.
pub(crate) fn wire(plan: &Plan, runtime: &str, anchor: &str) -> Result<String, String> {
    let multi = multiple(plan);
    let helper = runtime_for_plan(plan, multi, true);
    if helper.is_empty() {
        return Ok(runtime.into());
    }
    Ok(helper + &replace_once(runtime, anchor, &attachment(multi, anchor, false, false))?)
}

fn attachment(multi: bool, click: &str, retain_events: bool, native_views: bool) -> String {
    if multi {
        let clear = if native_views {
            "if(!row.nativeView&&node.onclick)node.onclick=null;"
        } else if retain_events {
            "if(node.onclick)node.onclick=null;"
        } else {
            "node.onclick=null;"
        };
        format!("if(row.events){{for(const event of row.events)attachEvent(node,event);{clear}node._press=null;}}else if(row.event)attachEvent(node,row);else{{{click}}}")
    } else {
        format!("if(row.event)attachEvent(node,row);else{{{click}}}")
    }
}

pub(crate) fn row_wire(
    kinds: &[EventKind],
    cold: bool,
    multi: bool,
    _input: bool,
    rows: &crate::control_emission::RowHooks,
    inert: &str,
    routed: bool,
) -> Result<(String, String), String> {
    let helper = runtime_for(kinds, multi, false, cold, routed, rows);
    let press = if rows.native_views {
        "if(!row.nativeView)node.onclick=row.press?node._door:null;"
    } else {
        "node.onclick=row.press?node._door:null;"
    };
    let click = if rows.retain_events {
        format!(
            "{}if(node.onclick!==(row.press?node._door:null)){press}",
            rows.click
        )
    } else {
        format!("{}{press}", rows.click)
    };
    let attaches = kinds.iter().any(|kind| multi || extended(*kind)) || rows.native_views;
    let click = if !attaches {
        click
    } else {
        attachment(multi, &click, rows.retain_events, rows.native_views)
    };
    Ok((helper, rows.runtime("", &click, inert)?))
}
