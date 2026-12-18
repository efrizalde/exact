//! Drag timelines in Contract (LLP 1057.003 D1, D4): `-exact-drag-timeline`,
//! `animation-timeline`, `animation-range` and `timeline-scope` reach the
//! kernel's rows, the siblings' name resolves through the scope, and a
//! timeline drives paint rows only (Q1): a bound animation whose keyframes
//! animate layout or geometry is refused when the app compiles.

use crate::exact_runner::{agent, DataError, DataSource, Event, Runner};
use exact_kernel_style::timeline::{AnimationTimeline, Axis, DragTimeline, TimelineScope};
use crate::exact_runner::Kernel;
use exact_plan::{Plan, Value};

struct NoData;
impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

const APP: &str = "keyframes fade\n  from opacity=1\n  to opacity=0 background-color=\"#000\"\ncomponent App\n  state zoom = 1\n  action zoomIn\n    zoom = 2\n  view\n    column testId=\"clip\" timeline-scope=\"--dismiss\"\n      box testId=\"backdrop\" animation=(zoom == 1 ? \"fade 1s linear both\" : \"none\") animation-timeline=\"--dismiss\" animation-range=\"0 300px\"\n      box testId=\"photo\" -exact-drag-timeline=\"--dismiss\" translate=\"0px 0px\"\n      button testId=\"zoom\" press=zoomIn\n        text \"2×\"\n";

#[test]
fn the_rows_reach_the_kernel_and_a_computed_animation_keeps_its_binding() {
    let plan = contract::compile(APP).unwrap();
    let mut r = Runner::boot(
        Plan::decode(&plan.encode()).unwrap(),
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let style = |r: &Runner<NoData>, id: &str| {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id(id)[0])
            .unwrap()
            .style
            .clone()
    };
    assert_eq!(
        style(&r, "photo").rare.drag_timeline,
        DragTimeline {
            name: Some("--dismiss".into()),
            axis: Axis::Y
        }
    );
    let backdrop = style(&r, "backdrop");
    assert_eq!(
        backdrop.rare.animation_timeline,
        AnimationTimeline(Some("--dismiss".into()))
    );
    assert_eq!(backdrop.animation_range.lengths(), Some([0.0, 300.0]));
    assert_eq!(backdrop.animation.0[0].name, "fade");
    assert_eq!(
        style(&r, "clip").rare.timeline_scope,
        TimelineScope::Names("--dismiss".into())
    );
    // The agent's node shows each row as its CSS text.
    let shown = |test_id: &str, row: &str| {
        let k = r.kernel();
        let id = k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id;
        let node: serde_json::Value = serde_json::from_str(&agent::node(&r, id)).unwrap();
        node["style"][row]["value"].clone()
    };
    assert_eq!(shown("photo", "drag_timeline"), "--dismiss y");
    assert_eq!(shown("backdrop", "animation_timeline"), "--dismiss");
    assert_eq!(shown("backdrop", "animation_range"), "0px 300px");
    assert_eq!(shown("clip", "timeline_scope"), "--dismiss");
    let k = r.kernel();
    let zoom = k.node_by_key(k.find_by_test_id("zoom")[0]).unwrap().id;
    r.dispatch(zoom, Event::Press).unwrap();
    let backdrop = style(&r, "backdrop");
    assert!(backdrop.animation.0.is_empty(), "zoomed, nothing follows");
    assert_eq!(
        backdrop.rare.animation_timeline,
        AnimationTimeline(Some("--dismiss".into()))
    );
}

/// The animation checks read every string a value can be, as the length
/// checks do: a `match` arm, an enum argument (a type ascription) and a
/// child's derive bound once and read twice (a `let`), not a ternary alone.
#[test]
fn animation_checks_read_every_arm_a_value_can_take() {
    let app = |attr: &str, extra: &str, refused: &str, fine: &str, row: &str| {
        format!(
            "keyframes k\n  to opacity=0\ncomponent App\n  state pick: option<number> = none\n  view\n    column\n      {row}\ncomponent Spin\n  props\n    anim: enum<\"{fine}\", \"{refused}\">\n  view\n    box width=4 height=4 {attr}=anim {extra}\ncomponent Based\n  derive base = \"{refused}\"\n  derive anim = base == \"\" ? \"none\" : base\n  view\n    box width=4 height=4 {attr}=anim {extra}\n"
        )
    };
    let bound = "animation-timeline=\"--pull\" animation-range=\"0px 100px\"";
    for (attr, extra, refused, fine, id) in [
        ("animation", "", "nope 1s", "k 1s", "lower-animation-name"),
        (
            "animation",
            bound,
            "k 1s infinite both",
            "k 1s both",
            "lower-timeline-endless",
        ),
        (
            "-exact-exit-animation",
            "",
            "k 1s infinite",
            "k 1s",
            "lower-exit-endless",
        ),
    ] {
        let arm = format!(
            "box width=4 height=4 {attr}=(match pick {{ case some(x) => \"{refused}\", case none => \"{fine}\" }}) {extra}"
        );
        for row in [
            arm.as_str(),
            &format!("Spin(anim=\"{refused}\")"),
            "Based()",
        ] {
            let error = contract::compile(&app(attr, extra, refused, fine, row)).unwrap_err();
            assert_eq!(error.id, id, "{row}: {error}");
        }
        contract::compile(&app(
            attr,
            extra,
            refused,
            fine,
            &format!("Spin(anim=\"{fine}\")"),
        ))
        .unwrap_or_else(|e| panic!("{attr} {fine}: {e}"));
    }
}

/// Keyframes refuse `height` already (`lower-keyframe-property`), and an SVG
/// element takes no timeline in phase 1, so what reaches this rule is a box
/// binding geometry keyframes.
#[test]
fn a_timeline_drives_paint_rows_only() {
    let app = |keyframes: &str, attrs: &str| {
        format!("keyframes k\n  to {keyframes}\ncomponent App\n  state on = true\n  view\n    column\n      box {attrs}\n")
    };
    let bound = "animation-timeline=\"--pull\" animation-range=\"0px 100px\"";
    for keyframes in ["r=4", "cx=3", "stroke-dashoffset=2"] {
        for animation in [
            "animation=\"k 1s both\"",
            "animation=(on ? \"none\" : \"k 1s both\")",
        ] {
            let error =
                contract::compile(&app(keyframes, &format!("{animation} {bound}"))).unwrap_err();
            assert_eq!(error.id, "lower-timeline-row", "{keyframes}: {error}");
            assert!(error.message.contains("paint rows only"), "{error}");
            assert!(error.message.contains("LLP 1057.003"), "{error}");
        }
        // Unbound, or bound to the clock, the same keyframes play as ever.
        contract::compile(&app(keyframes, "animation=\"k 1s both\"")).unwrap();
        contract::compile(&app(
            keyframes,
            "animation=\"k 1s both\" animation-timeline=\"auto\"",
        ))
        .unwrap();
    }
    for keyframes in [
        "opacity=0.5",
        "translate=\"0px 4px\" scale=2 rotate=\"30deg\"",
        "color=\"#f00\" background-color=\"#00f\" box-shadow=\"0 2px 4px #0003\"",
    ] {
        contract::compile(&app(keyframes, &format!("animation=\"k 1s both\" {bound}"))).unwrap();
    }
    // A timeline spans the animation's whole length: an endless one has none.
    let error = contract::compile(&app(
        "opacity=0",
        &format!("animation=\"k 1s infinite both\" {bound}"),
    ))
    .unwrap_err();
    assert_eq!(error.id, "lower-timeline-endless", "{error}");
    // An SVG element takes no timeline yet.
    let error = contract::compile("keyframes k\n  to opacity=0\ncomponent App\n  view\n    svg viewBox=\"0 0 10 10\" width=10 height=10\n      circle r=2 animation=\"k 1s both\" animation-timeline=\"--pull\"\n").unwrap_err();
    assert_eq!(error.id, "lower-svg-attr", "{error}");
}

#[test]
fn a_row_outside_its_grammar_is_refused_by_name() {
    // Equal ends select a step at that offset.
    contract::compile("component App\n  view\n    box animation-range=\"0% 0%\"\n").unwrap();
    for (attr, says) in [
        ("-exact-drag-timeline=\"dismiss\"", "-exact-drag-timeline"),
        (
            "-exact-drag-timeline=\"--dismiss z\"",
            "-exact-drag-timeline",
        ),
        ("animation-timeline=\"scroll(far)\"", "animation-timeline"),
        ("animation-timeline=\"--a, --b\"", "animation-timeline"),
        ("animation-range=\"0% 0% 0%\"", "animation-range"),
        ("animation-range=\"exit 1em\"", "animation-range"),
        ("scroll-timeline-name=\"cols\"", "scroll-timeline-name"),
        ("scroll-timeline-axis=\"z\"", "scroll-timeline-axis"),
        ("scroll-timeline=\"--a, --b\"", "scroll-timeline"),
        ("scroll-timeline=\"--a x y\"", "scroll-timeline"),
        ("scroll-timeline=\"--a 10px\"", "scroll-timeline"),
        ("view-timeline=\"--a x 1px 2px 3px\"", "view-timeline"),
        ("view-timeline=\"--a 1px x 2px\"", "view-timeline"),
        ("view-timeline-inset=\"1em\"", "view-timeline-inset"),
        ("timeline-scope=\"--a --b\"", "timeline-scope"),
        ("timeline-scope=\"dismiss\"", "timeline-scope"),
        ("timelineScope=\"--a\"", "timeline-scope"),
    ] {
        let error = contract::compile(&format!(
            "component App\n  view\n    column\n      box {attr}\n"
        ))
        .unwrap_err();
        assert!(error.message.contains(says), "{attr}: {error}");
    }
}
