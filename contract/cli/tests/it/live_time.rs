//! Live HTML time and progress, on a seek clock with no app tasks.
use crate::exact_runner::Kernel;
use crate::exact_runner::{DataError, DataSource, Runner, Value};
use exact_kernel_style::PropId;

struct NoData;
impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        panic!("a presentation called app data: {source}")
    }
}

fn text(r: &Runner<NoData>, id: &str) -> String {
    r.kernel()
        .node_by_key(r.kernel().find_by_test_id(id)[0])
        .unwrap()
        .props
        .str(PropId::Text)
        .unwrap_or("")
        .into()
}

#[test]
fn live_time_advances_without_evaluating_the_app() {
    let source = r#"component App
  state unchanged = 0
  derive observed = performanceNow()
  view
    row
      time datetime=-120000 format="relative" testId="relative"
        text "Fallback"
      time datetime=0 format="timer" testId="timer"
      time datetime=120000 format="countdown" testId="countdown"
      progress start=0 end=120000 testId="progress"
      text observed.toString() testId="app-clock"
"#;
    let plan = contract::bake(contract::compile(source).unwrap(), NoData).unwrap();
    let mut r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let initial_slots = r.slot("unchanged").cloned();
    assert_eq!(text(&r, "relative"), "2 min. ago");
    assert_eq!(text(&r, "timer"), "00:00");
    assert_eq!(text(&r, "countdown"), "02:00");
    assert_eq!(r.timer_due_ms(), Some(1000.));
    assert!(r.advance(999.).unwrap().is_empty());
    r.advance(59_999.).unwrap();
    assert_eq!(text(&r, "relative"), "2 min. ago");
    r.advance(60_000.).unwrap();
    assert_eq!(text(&r, "relative"), "3 min. ago");
    assert_eq!(text(&r, "timer"), "01:00");
    assert_eq!(text(&r, "countdown"), "01:00");
    let bar = r
        .kernel()
        .node_by_key(r.kernel().find_by_test_id("progress")[0])
        .unwrap();
    assert_eq!(bar.props.str(PropId::Value), Some("0.5"));
    assert_eq!(r.slot("unchanged").cloned(), initial_slots);
    assert_eq!(text(&r, "app-clock"), "0");
    r.advance(120_000.).unwrap();
    assert_eq!(text(&r, "countdown"), "00:00");
}

#[test]
fn live_time_validates_its_author_forms() {
    for body in [
        "time format=\"relative\"",
        "time datetime=0 format=\"unknown\"",
        "text datetime=0",
        "progress start=0",
        "progress start=2 end=1",
        "progress start=2 end=2",
        "progress start=0 end=-1",
        "progress start=0 end=1 value=0.2",
        "progress start=0 end=1 max=1",
    ] {
        assert!(
            contract::compile(&format!("component App\n  view\n    {body}\n")).is_err(),
            "{body}"
        );
    }
    for body in [
        "time datetime=0",
        "time datetime=0 format=\"date-full\"",
        "progress value=0.4 max=1",
        "progress",
        "progress start=0 end=1",
    ] {
        contract::compile(&format!("component App\n  view\n    {body}\n")).unwrap();
    }
}

fn prop(r: &Runner<NoData>, id: &str, p: PropId) -> String {
    r.kernel()
        .node_by_key(r.kernel().find_by_test_id(id)[0])
        .unwrap()
        .props
        .str(p)
        .unwrap()
        .into()
}

fn presented_width(r: &Runner<NoData>, id: &str) -> f32 {
    let scene = r.engine.project_tables().unwrap().unwrap();
    let node = r.core_node(r.kernel().find_by_test_id(id)[0]);
    scene
        .items
        .iter()
        .find(|i| i.node.node == node)
        .unwrap()
        .node
        .width
}

#[test]
fn duration_reservations_keep_the_initial_fields_and_grow_at_hour_digits() {
    let source = "component App\n  view\n    row\n      time datetime=0 format=\"timer\" testId=\"timer\"\n      time datetime=7200000 format=\"countdown\" testId=\"countdown\"\n";
    let mut r = Runner::boot(
        contract::compile(source).unwrap(),
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let initial_width = presented_width(&r, "timer");
    let countdown_width = presented_width(&r, "countdown");
    assert!(initial_width > 0.0 && countdown_width > 0.0);
    let initial = prop(&r, "timer", PropId::TextReservation);
    assert_eq!(initial.lines().count(), 11);
    assert!(initial.lines().all(|s| s.len() == 7), "{initial}");
    let countdown = prop(&r, "countdown", PropId::TextReservation);
    r.advance(2000.).unwrap();
    assert_eq!(text(&r, "timer"), "00:02");
    assert_eq!(prop(&r, "timer", PropId::TextReservation), initial);
    r.advance(3599000.).unwrap();
    assert_eq!(prop(&r, "timer", PropId::TextReservation), initial);
    assert_eq!(presented_width(&r, "timer"), initial_width);
    r.advance(3600000.).unwrap();
    let hour_width = presented_width(&r, "timer");
    assert!(hour_width > initial_width);
    let hour = prop(&r, "timer", PropId::TextReservation);
    assert!(hour.lines().all(|s| s.len() == 8), "{hour}");
    assert_eq!(r.advance(36000000.).unwrap().len(), 1);
    assert!(presented_width(&r, "timer") > hour_width);
    assert_eq!(presented_width(&r, "countdown"), countdown_width);
    let ten = prop(&r, "timer", PropId::TextReservation);
    assert!(ten.lines().all(|s| s.len() == 9), "{ten}");
    assert_eq!(prop(&r, "countdown", PropId::TextReservation), countdown);
    assert_eq!(text(&r, "countdown"), "00:00");
}

#[test]
fn a_seek_samples_the_timer_without_skipping_app_deadlines() {
    let source = r#"component App
  state observed = 0
  action tick
    observed = observed + performanceNow()
  task ticks mount
    every(3500, tick)
  view
    time datetime=0 format="timer" testId="elapsed"
"#;
    let mut r = Runner::boot(
        contract::compile(source).unwrap(),
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.advance(9900.).unwrap();
    assert_eq!(r.slot("observed"), Some(&Value::Number(10500.)));
    assert_eq!(text(&r, "elapsed"), "00:09");
    assert_eq!(r.timer_due_ms(), Some(10000.));
}

#[test]
fn relative_zero_is_now_at_the_instant_and_thirty_seconds_afterward() {
    let mut r = Runner::boot(
        contract::compile(
            "component App\n  view\n    time datetime=0 format=\"relative\" testId=\"time\"\n",
        )
        .unwrap(),
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text(&r, "time"), "now");
    assert!(r.advance(30000.).unwrap().is_empty());
    assert!(!r.journal().any(|line| line.contains("advance →")));
    assert_eq!(text(&r, "time"), "now");
    r.advance(60000.).unwrap();
    assert_eq!(text(&r, "time"), "1 min. ago");
    assert!(r.journal().any(|s| s.contains("advance → 1 timer fired")));
}

#[test]
fn datetime_edits_name_the_instant_and_the_wrong_tag() {
    let literal =
        contract::compile("component App\n  view\n    time datetime=\"2026-10-17T12:00:00Z\"\n")
            .unwrap_err();
    let bound = contract::compile(
        "component App\n  state raw = \"2026-10-17T12:00:00Z\"\n  view\n    time datetime=raw\n",
    )
    .unwrap_err();
    for error in [&literal, &bound] {
        assert_eq!(error.id, "lower-time-instant");
        assert!(!error.message.contains("date("), "{literal:?}\n{bound:?}");
        for expected in ["epoch milliseconds", "data module", "exactTime()"] {
            assert!(error.message.contains(expected), "{error:?}");
        }
        for repair in [
            "datetime=event.at",
            "datetime=(wall.epochAtZero + performanceNow())",
        ] {
            assert!(error.message.contains(repair), "{error:?}");
        }
    }
    for repair in literal
        .message
        .split('`')
        .filter(|s| s.starts_with("datetime="))
    {
        contract::compile(&format!(
            r#"type Event = {{
  at: number,
}}
type Time = {{
  epochAtZero: number,
  utcOffset: number,
}}
component App
  resource event = eventTime() as shape Event
  resource wall = exactTime() as shape Time
  view
    time {repair}
"#
        ))
        .unwrap();
    }
    let error = contract::compile("component App\n  view\n    view datetime=0\n").unwrap_err();
    assert!(
        error.message.contains("`view`") && error.message.contains("`time`"),
        "{error:?}"
    );
}

#[test]
fn relative_uses_the_kernel_unit_and_rounding_above_an_hour() {
    let mut r = Runner::boot(contract::compile("component App\n  view\n    time datetime=9000000 format=\"relative\" testId=\"time\"\n").unwrap(), NoData,
        Kernel::with_monospace(), Default::default(), "/").unwrap();
    assert_eq!(text(&r, "time"), "in 3 hr.");
    assert_eq!(r.timer_due_ms(), Some(60000.));
    r.advance(60000.).unwrap();
    assert_eq!(text(&r, "time"), "in 2 hr.");
}

#[test]
fn a_runtime_inverted_interval_has_no_range_and_can_recover() {
    let source = r#"component App
  state end = 120000
  action invert
    end = -1
  action restore
    end = 120000
  view
    column
      button "Invert" press=invert testId="invert"
      button "Restore" press=restore testId="restore"
      progress start=0 end=end testId="progress"
"#;
    let mut r = Runner::boot(
        contract::compile(source).unwrap(),
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let bar = r
        .kernel()
        .node_by_key(r.kernel().find_by_test_id("progress")[0])
        .unwrap()
        .id;
    for (button, valid) in [("invert", false), ("restore", true)] {
        let id = r
            .kernel()
            .node_by_key(r.kernel().find_by_test_id(button)[0])
            .unwrap()
            .id;
        r.dispatch(id, crate::exact_runner::Event::Press).unwrap();
        let props = &r.kernel().node(bar).unwrap().props;
        assert_eq!(props.get(PropId::Start).is_some(), valid);
        assert_eq!(props.get(PropId::End).is_some(), valid);
        assert_eq!(props.get(PropId::Value).is_some(), valid);
        assert_eq!(props.get(PropId::Max).is_some(), valid);
        let columns = r.engine.carried(r.core_node(bar));
        for prop in [PropId::Start, PropId::End, PropId::Max] {
            assert_eq!(columns.iter().any(|(id, _)| *id == prop as u16), valid);
        }
        assert_eq!(r.timer_due_ms(), valid.then_some(1000.));
    }
}

/// docs/reference.md (Live time): a time's children are fallback text for a
/// host that cannot format the instant. Formatted, the kernel lays out the
/// formatted text alone: a long fallback does not widen the box (as a native
/// host draws it; the web pages hide the fallback the same way).
#[test]
fn a_formatted_live_time_is_as_wide_without_its_fallback() {
    let source = r#"component App
  view
    column align-items="flex-start"
      time datetime=-120000 format="relative" testId="with"
        text "A fallback far longer than the formatted text"
      time datetime=-120000 format="relative" testId="without"
"#;
    let plan = contract::bake(contract::compile(source).unwrap(), NoData).unwrap();
    let mut r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text(&r, "with"), "2 min. ago");
    let root = r.roots()[0];
    r.kernel_mut()
        .compute_layout(root, crate::exact_runner::Offer::definite(390.0, 844.0))
        .unwrap();
    let k = r.kernel();
    let width = |id: &str| {
        k.node(k.node_by_key(k.find_by_test_id(id)[0]).unwrap().id)
            .unwrap()
            .frame
            .width
    };
    let reserved = presented_width(&r, "without");
    assert!(reserved > 0.);
    assert_eq!(presented_width(&r, "with"), reserved);
    assert!(width("without") > 0.0);
    assert_eq!(width("without"), reserved);
    assert_eq!(
        width("with"),
        width("without"),
        "the fallback is not laid out beside the formatted text"
    );
}

#[test]
fn fallback_runs_return_when_the_bound_instant_cannot_be_formatted() {
    let source = r#"component App
  state instant = 0
  action invalidate
    instant = 253402300800000
  action restore
    instant = 0
  view
    column align-items="flex-start"
      time datetime=instant format="timer" testId="time"
        text "Waiting for a valid instant"
"#;
    let mut r = Runner::boot(
        contract::compile(source).unwrap(),
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let initial = presented_width(&r, "time");
    r.act("invalidate", vec![]).unwrap();
    assert_eq!(r.timer_due_ms(), None);
    assert!(presented_width(&r, "time") > initial);
    r.act("restore", vec![]).unwrap();
    assert_eq!(presented_width(&r, "time"), initial);
    assert_eq!(text(&r, "time"), "00:00");
}

#[test]
fn progress_alone_schedules_the_interval_and_stops_at_its_end() {
    let source = r#"component App
  view
    column
      progress start=500 end=3000 testId="timed"
      progress value=1 max=2 testId="fixed"
      progress testId="spinner"
"#;
    let mut r = Runner::boot(
        contract::compile(source).unwrap(),
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(r.timer_due_ms(), Some(500.));
    assert_eq!(prop(&r, "timed", PropId::Value), "0");
    for (at, value, due) in [
        (500., "0", Some(1500.)),
        (1500., "0.4", Some(2500.)),
        (2500., "0.8", Some(3000.)),
        (4000., "1", None),
    ] {
        r.advance(at).unwrap();
        assert_eq!(prop(&r, "timed", PropId::Value), value);
        assert_eq!(prop(&r, "timed", PropId::Max), "1");
        assert_eq!(r.timer_due_ms(), due);
    }
    assert_eq!(prop(&r, "fixed", PropId::Value), "1");
    assert_eq!(prop(&r, "fixed", PropId::Max), "2");
    let spinner = r.kernel().find_by_test_id("spinner")[0];
    assert!(r
        .kernel()
        .node(spinner)
        .unwrap()
        .props
        .get(PropId::Value)
        .is_none());
}
