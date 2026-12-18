//! The refusal of a handler whose action takes the wrong number of
//! parameters spells the declaration that fits: what the call site passes, then what the event appends,
//! each payload named after the DOM property it carries and typed by the
//! element. Analysis and lowering print it through this one function, and
//! the type stage for an action the miscount leaves untyped, which
//! analysis never reaches.

use crate::Ty;
use contract_syntax::Expr;

/// Every DOM/host event handler attribute recognized across `contract-types`,
/// `contract-analyze`, and `contract-lower` (`LLP 1223.002` D4, `P15`).
pub const HANDLERS: [&str; 94] = [
    "press",
    "change",
    "input",
    // A file input's picker was dismissed (LLP 1069.002 D2).
    "cancel",
    "close",
    "toggle",
    "select",
    "hover",
    "focus",
    "blur",
    "focusin",
    "focusout",
    "keydown",
    "key",
    "keycapture",
    // DOM's `keyup`: the key's release, a modifier's included, bubbling as
    // `key` (keydown) does, with the same name and `KeyboardEvent`.
    "keyup",
    "submit",
    "load",
    "message",
    "contextmenu",
    // A list row's swipe to delete (LLP 1116.020 D1): lowering expands it
    // to the row's swipe and its Delete button's `press`.
    "delete",
    "dblclick",
    // A touch or button went down on the node, and came up or was cancelled (the DOM's
    // event names, for hold-to-record, LLP 1005 §3); the pointer moved over it or while
    // held (LLP 1056 §3 stage 3). Each may hand its action a `PointerEvent`.
    "pointerdown",
    "pointerup",
    "pointermove",
    // DOM's clipboard events at the focused node;
    // each may hand its action a `ClipboardEvent`.
    "copy",
    "cut",
    "paste",
    // The part of the reader's text selection inside a paragraph; its action may take a
    // `Selection`.
    "selectionchange",
    // DOM's `beforeunload`: the window closing or the app quitting; an action calling
    // `preventDefault()` keeps it open.
    "beforeunload",
    "beforeinput",
    // `MIDIInput`'s event (LLP 1125 D8), heard as `beforeunload` is: by every
    // mounted element that declares it; it may hand its action a
    // `MIDIMessageEvent`.
    "midimessage",
    // DOM's `wheel`: a wheel's or a trackpad's scroll, and a pinch as a Control-held wheel;
    // it may hand its action a `WheelEvent`.
    "wheel",
    // DOM's `drop` of files from outside: each a `doc:` handle in the `DragEvent` its action
    // may take. `dragenter` and `dragleave` bracket a file drag over the node, with the same
    // record.
    "drop",
    "dragenter",
    "dragover",
    "dragleave",
    "dragstart",
    "dragend",
    // A press on an inline atom of a Markdown text or field (LLP 1045.000
    // D7); it may hand its action an `AtomEvent`.
    "atompress",
    "swiperight",
    // Its mirror.
    "swipeleft",
    "refresh",
    "scroll",
    // DOM's `scrollend`: a scroll finished, its momentum or animation
    // included; no payload.
    "scrollend",
    // A drag of a scroller began, and let go: the release may hand its action a
    // `ScrollDragEvent`.
    "scrolldragstart",
    "scrolldragend",
    "pan",
    // A pan that began ended (LLP 1057 §10.6 phase 2): release velocity.
    "panrelease",
    "pancancel",
    "loadedmetadata",
    "durationchange",
    "fullscreenchange",
    "enterpictureinpicture",
    "leavepictureinpicture",
    "pictureinpictureerror",
    "timeupdate",
    "play",
    "playing",
    "pause",
    "ended",
    "waiting",
    "seeking",
    "seeked",
    "ratechange",
    "volumechange",
    "error",
    "canplay",
    // The media session's actions (LLP 1098 D2): no payload, then the
    // `MediaSessionActionDetails` record to take or leave.
    "seekbackward",
    "seekforward",
    "seekto",
    "previoustrack",
    "nexttrack",
    "stop",
    "navigate",
    // The platform's history swipe as it tracks it (LLP 1115.000 D5.5),
    // on the navigation root: a `HistorySwipeEvent` to take or leave.
    "historyswipe",
    // An iframe's guest, by the Navigation API's names (LLP 1020.002 D2):
    // each may hand its action a `FrameNavigation`.
    "currententrychange",
    "navigatesuccess",
    "navigateerror",
    // A guest's window request and its downloads (LLP 1020.002 D5), with a
    // `FrameNewWindow` or a `FrameDownload`.
    "newwindow",
    "download",
    // A frame's `captureScreenshot` answered (LLP 1020.002 D7), with a
    // `FrameCapture`.
    "capture",
    // An agent-controlled frame's dialog (LLP 1020.002 D9), with a
    // `FrameUserPrompt`.
    "userpromptopened",
    "detentrelease",
    "longpress",
    "keyboardgeometrychange",
    "heightrelease",
    "transformgeometry",
    "transformrelease",
    "reorderdrop",
    "reachstart",
    "reachend",
    // The element resize event, ResizeObserver's: an action given to
    // `resize`, whose string is CSS's property ([`is_handler`]).
    "resize",
    "intersect",
];

/// Whether `name=value` is a handler: one of [`HANDLERS`], except `resize`
/// with anything but an action (an `Ident` or a `Call`, never valid CSS
/// there), which is CSS's `resize` property, and `capture` with anything
/// but an action, which is a file input's attribute (refused by lowering).
pub fn is_handler(name: &str, value: &Expr) -> bool {
    HANDLERS.contains(&name)
        && (!matches!(name, "resize" | "capture")
            || matches!(value, Expr::Ident(..) | Expr::Call(..)))
}

impl crate::Shapes {
    pub(crate) fn view_event(&self, tag: &str, name: &str) -> Option<&[String]> {
        self.view_events.get(tag)?.get(name).map(Vec::as_slice)
    }

    /// Lowering checks a local view's declared events against its own schema.
    /// Only the remaining handlers take their signature from the host table.
    pub fn is_host_handler(&self, tag: &str, attr: &contract_syntax::Attr) -> bool {
        is_handler(&attr.name, &attr.value) && self.view_event(tag, &attr.name).is_none()
    }
}

/// What a handler's event carries as its action's last argument: `input`
/// and `change` the new value (a text field's text, a checkbox's checked
/// state: LLP 1069.001 D4), `hover` whether the pointer is over, `key` the
/// key's name, `message` the posted string; the others nothing. An event
/// may then offer its record ([`crate::event_record`]).
pub fn handler_payload(attr: &str) -> Option<&'static str> {
    match attr {
        "change"
        | "input"
        | "keydown"
        | "key"
        | "keycapture"
        | "keyup"
        | "message"
        | "navigate"
        | "error"
        | "pictureinpictureerror" => Some("string"),
        "timeupdate" | "durationchange" => Some("number"),
        "hover" | "fullscreenchange" => Some("bool"),
        "select" => Some("MarkdownSelection"),
        _ => None,
    }
}

/// The permitted action parameter counts after an event appends its payload.
/// `None` means that this event forbids the supplied explicit arguments.
/// Analysis and lowering share this rule, including navigate's optional payload.
/// A list's edges and a pull to refresh carry no payload, so their action takes
/// exactly the arguments bound at the site (LLP 1054.000.006).
pub fn handler_arity(attr: &str, given: usize) -> Option<std::ops::RangeInclusive<usize>> {
    if attr == "navigate" {
        return (given == 0).then_some(0..=1);
    }
    let payload = match attr {
        "transformgeometry" => 4,
        "transformrelease" => 6,
        "scroll" | "pan" | "panrelease" | "detentrelease" | "heightrelease" | "reorderdrop"
        | "resize" => 2,
        _ => usize::from(handler_payload(attr).is_some()),
    };
    // Then the event's record, the action's to take or leave.
    let record = usize::from(crate::event_record(attr).is_some());
    Some(given + payload..=given + payload + record)
}

/// Whether an action whose parameters are `params` (its bound arguments
/// first) can be `attr=`'s with `given` bound ([`handler_arity`]). The
/// event's optional record is taken by a last parameter of the record's
/// type, or one left to inference; any other type there is an argument
/// left unbound, an arity mistake, as it was before the event offered a
/// record (`press` and its `MouseEvent`).
pub fn handler_accepts(attr: &str, given: usize, params: &[Ty]) -> bool {
    let Some(range) = handler_arity(attr, given) else {
        return false;
    };
    if !range.contains(&params.len()) {
        return false;
    }
    match crate::event_record(attr) {
        Some(record) if params.len() == *range.end() && range.start() < range.end() => {
            matches!(params.last(), Some(Ty::Record(r)) if r == record)
                || matches!(params.last(), Some(Ty::Unknown))
        }
        _ => true,
    }
}

/// What `event` appends on this element, as `(name, type, said)`: `said`
/// is how the message describes a single payload.
fn payload(event: &str, control: Option<&str>) -> Vec<(&'static str, &'static str, &'static str)> {
    let one = |name, ty, said| vec![(name, ty, said)];
    let numbers = |names: &[&'static str]| names.iter().map(|n| (*n, "number", "")).collect();
    match (event, control) {
        ("change" | "input", Some("checkbox")) => {
            one("checked", "bool", "the checkbox's new `checked`")
        }
        ("change" | "input", Some("radio")) => one("value", "string", "the radio's `value`"),
        ("change" | "input", Some("range")) => one("value", "number", "the range's new `value`"),
        ("change" | "input", Some("file")) => one("files", "Picked[]", "the picked `files`"),
        ("change" | "input", Some("select")) => one("value", "string", "the select's new `value`"),
        ("change" | "input", _) => one("value", "string", "the field's new `value`"),
        ("keydown" | "key" | "keycapture" | "keyup", _) => {
            one("key", "string", "the key's name, `key`")
        }
        ("message", _) => one("data", "string", "the message's `data`"),
        ("error", _) => one("message", "string", "the error's `message`"),
        ("pictureinpictureerror", _) => one(
            "message",
            "string",
            "why the platform's window did not open or ended",
        ),
        ("hover", _) => one("hovered", "bool", "whether the pointer is over, `hovered`"),
        ("timeupdate", _) => one("currentTime", "number", "the media's `currentTime`"),
        ("durationchange", _) => one("duration", "number", "the media's `duration`"),
        ("select", Some("field")) => one("event", "InputEvent", "the field's `InputEvent`"),
        ("fullscreenchange", _) => {
            one("fullscreen", "bool", "whether the media is now full screen")
        }
        ("select", _) => one("selection", "MarkdownSelection", "the editor's `selection`"),
        ("navigate", Some("iframe")) => Vec::new(),
        ("navigate", _) => one("location", "string", "the location"),
        ("scroll", _) => numbers(&["scrollLeft", "scrollTop"]),
        ("resize", _) => numbers(&["width", "height"]),
        ("pan", _) => numbers(&["dx", "dy"]),
        ("panrelease", _) => numbers(&["vx", "vy"]),
        ("detentrelease", _) => numbers(&["target", "velocity"]),
        ("heightrelease", _) => numbers(&["height", "velocity"]),
        ("transformgeometry", _) => numbers(&["bw", "bh", "pw", "ph"]),
        ("transformrelease", _) => numbers(&["x", "y", "scale", "vx", "vy", "vscale"]),
        ("reorderdrop", _) => vec![("item", "string", ""), ("before", "option<string>", "")],
        _ => Vec::new(),
    }
}

/// What `event` appends on an element whose payload control is `control`
/// ([`contract_syntax::payload_control`]), as `(name, type)`, before the
/// event's record: the parameters an action given to it declares (the
/// variant gallery's inert one, LLP 1139 §9 Q2).
pub fn handler_parameters(event: &str, control: Option<&str>) -> Vec<(&'static str, &'static str)> {
    payload(event, control)
        .into_iter()
        .map(|(name, ty, _)| (name, ty))
        .collect()
}

/// An argument as written, when it is short enough to quote.
fn written(e: &Expr) -> Option<String> {
    Some(match e {
        Expr::Ident(n, _) => n.split(['#', '@']).next().unwrap_or(n).to_string(),
        Expr::Member(inner, field, _) => format!("{}.{field}", written(inner)?),
        Expr::Number(n, _) => n.to_string(),
        Expr::Str(s, _) => format!("{s:?}"),
        Expr::Bool(b, _) => b.to_string(),
        _ => return None,
    })
}

/// The refusal's text. `control` is [`contract_syntax::input_control`] of
/// the element; `params` the action's declared parameters with their types
/// as far as they are known; `arg_types` the call site's arguments' types.
/// The formatter omits captures injected by expansion.
pub fn handler_arity_message(
    event: &str,
    control: Option<&str>,
    name: &str,
    args: &[Expr],
    params: &[(String, Ty)],
    arg_types: &[Option<Ty>],
) -> String {
    let captures = params
        .iter()
        .take_while(|(n, _)| n.starts_with(crate::calls::CAPTURE))
        .count();
    let params = &params[captures..];
    let args = &args[captures.min(args.len())..];
    let arg_types = &arg_types[captures.min(arg_types.len())..];
    let name = name.split('#').next().unwrap_or(name);
    let quoted: Vec<String> = args
        .iter()
        .map(|a| written(a).map_or("…".into(), |w| format!("`{w}`")))
        .collect();
    let site = match args.iter().map(written).collect::<Option<Vec<_>>>() {
        Some(w) if !args.is_empty() => format!("`{event}={name}({})`", w.join(", ")),
        Some(_) => format!("`{event}={name}`"),
        None => format!("`{event}={name}(…)`"),
    };
    let appended = payload(event, control);
    let then = match appended.as_slice() {
        [] => None,
        [(_, ty, said)] => Some(format!("{said} ({ty})")),
        many => Some(
            many.iter()
                .map(|(n, ty, _)| format!("`{n}` ({ty})"))
                .collect::<Vec<_>>()
                .join(", "),
        ),
    };
    // The event's record, the action's to take or leave
    // (`event_record`).
    let record = crate::event_record(contract_syntax::typed_event(event, control));
    let calls = match (quoted.is_empty(), &then) {
        (true, None) => format!("{site} calls `{name}` with nothing"),
        (true, Some(then)) => format!("{site} calls `{name}` with {then}"),
        (false, None) => format!(
            "{site} calls `{name}` with {} and nothing more",
            quoted.join(", ")
        ),
        (false, Some(then)) => format!(
            "{site} calls `{name}` with {} and then {then}",
            quoted.join(", ")
        ),
    };
    let mut declared: Vec<String> = Vec::new();
    for (i, arg) in args.iter().enumerate() {
        let param = params.get(i);
        let pname = param.map(|(n, _)| n.clone()).unwrap_or_else(|| {
            written(arg)
                .and_then(|w| w.rsplit('.').next().map(str::to_string))
                .filter(|w| w.chars().next().is_some_and(char::is_alphabetic))
                .unwrap_or_else(|| format!("arg{}", i + 1))
        });
        let ty = param
            .map(|(_, t)| t)
            .filter(|t| t.is_complete())
            .or(arg_types
                .get(i)
                .and_then(Option::as_ref)
                .filter(|t| t.is_complete()))
            .map_or("<type>".into(), Ty::to_string);
        declared.push(format!("{pname}: {ty}"));
    }
    declared.extend(appended.iter().map(|(n, ty, _)| format!("{n}: {ty}")));
    let declare = |declared: &[String]| {
        if declared.is_empty() {
            format!("`action {name}`")
        } else {
            format!("`action {name}({})`", declared.join(", "))
        }
    };
    let mut declaration = declare(&declared);
    if let Some(record) = record {
        declared.push(format!("event: {record}"));
        declaration = format!(
            "{declaration}, or {} for its `{record}`",
            declare(&declared)
        );
    }
    if event == "navigate" && control != Some("iframe") {
        return format!(
            "`navigate={name}` passes no arguments of its own, then the location (string) when the action takes one; declare `action {name}` or `action {name}(location: string)`"
        );
    }
    format!("{calls}; declare {declaration}")
}

/// The action `event=act` calls, for `contract vocab`: what the event
/// appends, then optionally its record. `None` where the payload or record
/// depends on the element (`change`, `input`, `select`, `selectionchange`)
/// or the payload is optional (`navigate`): the refusal of a wrong arity
/// spells the one that fits there.
pub fn handler_signature(event: &str) -> Option<String> {
    if matches!(
        event,
        "change" | "input" | "select" | "selectionchange" | "navigate"
    ) {
        return None;
    }
    let mut params: Vec<String> = payload(event, None)
        .iter()
        .map(|(n, ty, _)| format!("{n}: {ty}"))
        .collect();
    let declare = |params: &[String]| match params {
        [] => "`action act`".to_string(),
        _ => format!("`action act({})`", params.join(", ")),
    };
    let mut signature = format!("`{event}=act` calls {}", declare(&params));
    if let Some(record) = crate::event_record(event) {
        params.push(format!("event: {record}"));
        signature += &format!(", or {} for its `{record}`", declare(&params));
    }
    Some(signature)
}

#[test]
fn handler_arity_message_omits_lifted_captures() {
    let span = contract_syntax::Span::default();
    let args = [
        Expr::Str("label".into(), span),
        Expr::Ident("mode".into(), span),
    ];
    let params = [
        ("@capture:1:0".into(), Ty::String),
        ("x".into(), Ty::Unknown),
        ("y".into(), Ty::Number),
    ];
    let arg_types = [Some(Ty::String), Some(Ty::Bool)];
    assert_eq!(
        handler_arity_message("press", None, "pick#1", &args, &params, &arg_types),
        "`press=pick(mode)` calls `pick` with `mode` and nothing more; declare `action pick(x: bool)`, or `action pick(x: bool, event: MouseEvent)` for its `MouseEvent`"
    );
}
