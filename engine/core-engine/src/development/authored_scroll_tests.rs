use super::*;
use exact_engine_api::ScrollMotion;

/// A horizontal strip of two pages and a vertical port of two blocks, each with a bound
/// offset. A press remounts the strip, which reports its scrolls to `moved`.
const APP: &str = r#"component App:
  state x = 200
  state y = 80
  state note = 0
  state shown = true
  state last = 999
  action moved(left: number, top: number):
    last = left
  action bump:
    note = note + 1
  action near:
    x = 40
  action past:
    x = 900
  action before:
    x = 0 - 50
  action lower:
    y = 30
  action toggle:
    shown = !shown
  view:
    column:
      if shown:
        scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scrollLeft=x scroll=moved testId="across":
          row:
            column width=200 height=50 flex-shrink=0
            column width=200 height=50 flex-shrink=0
      scroll width=200 height=60 scrollTop=y testId="down":
        column height=100 flex-shrink=0
        column height=100 flex-shrink=0
      text `${note}` testId="note"
      button "Bump" press=bump testId="bump"
      button "Near" press=near testId="near"
      button "Past" press=past testId="past"
      button "Before" press=before testId="before"
      button "Lower" press=lower testId="lower"
      button "Toggle" press=toggle testId="toggle"
"#;

fn open(source: &str, authored: bool) -> (tempfile::TempDir, CoreEngine) {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("app.contract");
    std::fs::write(&entry, source).unwrap();
    let app = Compiled::new(&entry).unwrap();
    let mut engine = match authored {
        true => CoreEngine::compiled_for_test(&app, 1, false).unwrap(),
        false => CoreEngine::compiled(&app, 1).unwrap(),
    };
    engine.open("/").unwrap();
    (dir, engine)
}

fn node(engine: &mut CoreEngine, test_id: &str) -> u32 {
    let found = engine.sync(Question::Find {
        test_id: test_id.into(),
    });
    let Ok(Answered::Node(Some(node))) = found else {
        panic!("no node has test ID {test_id:?}");
    };
    node
}

fn run(engine: &mut CoreEngine, event: Event) {
    assert_eq!(engine.post(event), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
}

fn press(engine: &mut CoreEngine, test_id: &str) {
    let node = node(engine, test_id);
    run(engine, Event::Press { node });
}

/// Scroll a port and return the furthest offset the engine reports for it.
fn scroll(engine: &mut CoreEngine, test_id: &str, motion: ScrollMotion) -> f64 {
    let node = node(engine, test_id);
    run(
        engine,
        Event::Scroll {
            node,
            motion,
            position: None,
        },
    );
    let Cause::Event(Event::Scroll {
        position: Some(position),
        ..
    }) = engine.turns(0).last().unwrap().cause
    else {
        panic!("the scroll turn records no position");
    };
    position.maximum
}

fn travelled(engine: &mut CoreEngine, test_id: &str) -> [f64; 2] {
    let node = node(engine, test_id);
    let offsets = engine.scroll_offsets();
    offsets
        .iter()
        .find(|s| s.0 == node)
        .map_or([0.; 2], |s| s.1)
}

#[test]
fn an_authored_test_engine_opens_each_scroller_at_its_request() {
    let (_dir, mut engine) = open(APP, true);
    assert_eq!(travelled(&mut engine, "across"), [200., 0.]);
    assert_eq!(travelled(&mut engine, "down"), [0., 80.]);
    // Opening at a request reports no scroll.
    assert_eq!(engine.state(&["last".into()]).unwrap(), ["999"]);
}

#[test]
fn a_scroll_away_stays_until_the_request_changes() {
    let (_dir, mut engine) = open(APP, true);
    let maximum = scroll(&mut engine, "across", ScrollMotion::By(-150.));
    assert_eq!(travelled(&mut engine, "across"), [50., 0.]);
    // The scroll started from the request, and `moved` hears where it ended.
    assert_eq!(engine.state(&["last".into()]).unwrap(), ["50"]);
    // An unrelated write renders the same request again.
    press(&mut engine, "bump");
    assert_eq!(travelled(&mut engine, "across"), [50., 0.]);
    // The other port's request changes, and only that port moves.
    press(&mut engine, "lower");
    assert_eq!(travelled(&mut engine, "across"), [50., 0.]);
    assert_eq!(travelled(&mut engine, "down"), [0., 30.]);
    press(&mut engine, "near");
    assert_eq!(travelled(&mut engine, "across"), [40., 0.]);
    // A request past either end stops at that end.
    press(&mut engine, "past");
    assert_eq!(travelled(&mut engine, "across"), [maximum, 0.]);
    assert!(maximum > 40. && maximum < 900., "{maximum}");
    press(&mut engine, "before");
    assert_eq!(travelled(&mut engine, "across"), [0., 0.]);
}

#[test]
fn a_remounted_scroller_takes_its_request_again() {
    let (_dir, mut engine) = open(APP, true);
    scroll(&mut engine, "across", ScrollMotion::Start);
    assert_eq!(travelled(&mut engine, "across"), [0., 0.]);
    press(&mut engine, "toggle");
    press(&mut engine, "toggle");
    assert_eq!(travelled(&mut engine, "across"), [200., 0.]);
}

#[test]
fn an_engine_a_host_may_present_leaves_each_request_to_the_host() {
    let (_dir, mut engine) = open(APP, false);
    assert!(engine.scroll_offsets().is_empty());
    scroll(&mut engine, "across", ScrollMotion::By(30.));
    press(&mut engine, "near");
    assert_eq!(travelled(&mut engine, "across"), [30., 0.]);
}

/// A port bound to `x`, which two timers change 100 ms apart.
const TIMED: &str = r#"component App:
  state x = 200
  action near:
    x = 40
  action back:
    x = 200
  task first mount:
    after(100, near)
  task second mount:
    after(200, back)
  view:
    scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scrollLeft=x testId="across":
      row:
        column width=400 height=50 flex-shrink=0
"#;

#[test]
fn a_clock_step_applies_each_timers_request_as_its_turn_ends() {
    let (_dir, mut engine) = open(TIMED, true);
    scroll(&mut engine, "across", ScrollMotion::By(-150.));
    assert_eq!(travelled(&mut engine, "across"), [50., 0.]);
    // One step fires both timers, each in a turn of its own. The first request moves the
    // port, so the second, which repeats the opening request, moves it back.
    let first = engine.next_turn_index();
    engine.forget_turns(first);
    run(&mut engine, Event::Clock { by_ms: Some(300.) });
    let turns = engine.turns(first);
    assert!(turns.len() >= 2);
    for (turn, (handler, old, line)) in turns.iter().zip([("near", "200", 4), ("back", "40", 6)]) {
        let detail = engine.detail(turn.index).unwrap();
        assert_eq!(detail.handler.as_deref(), Some(handler));
        assert_eq!(detail.old[0].as_deref(), Some(old));
        let source = turn.writes[0].source.unwrap();
        assert_eq!(engine.source_place(source).unwrap().line, line);
    }
    assert_eq!(travelled(&mut engine, "across"), [200., 0.]);
}

#[test]
fn a_replayed_deadline_applies_its_request_as_its_turn_ends() {
    let (_dir, mut engine) = open(TIMED, true);
    scroll(&mut engine, "across", ScrollMotion::By(-150.));
    let arm = engine.armed_deadline().unwrap();
    assert_eq!(engine.post_deadline(arm, 100.), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(travelled(&mut engine, "across"), [40., 0.]);
    let fired = engine
        .turns(0)
        .into_iter()
        .filter_map(|turn| match turn.cause {
            Cause::ClockFired(firing) => Some(*firing),
            _ => None,
        });
    let (_dir, mut replayed) = open(TIMED, true);
    scroll(&mut replayed, "across", ScrollMotion::By(-150.));
    for firing in fired {
        assert_eq!(replayed.replay_clock_step(&firing), Verdict::Accepted);
    }
    assert_eq!(travelled(&mut replayed, "across"), [40., 0.]);
}

/// A strip whose first timer changes its request and whose second reads the last page's
/// frame, 100 ms later.
const FRAMED: &str = r#"component App:
  state x = 200
  state seen = 999
  action near:
    x = 40
  action read:
    let last = frame("last")
    seen = last.x
  task first mount:
    after(100, near)
  task second mount:
    after(200, read)
  view:
    column:
      scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scrollLeft=x testId="across":
        row:
          column width=200 height=50 flex-shrink=0
          column id="last" width=200 height=50 flex-shrink=0
"#;

#[test]
fn a_later_turn_of_a_clock_step_reads_frames_at_the_moved_offset() {
    // One step fires both timers: the second reads the page where the first left it.
    let (_dir, mut stepped) = open(FRAMED, true);
    run(&mut stepped, Event::Clock { by_ms: Some(300.) });
    assert_eq!(travelled(&mut stepped, "across"), [40., 0.]);
    assert_eq!(stepped.state(&["seen".into()]).unwrap(), ["160"]);
    // One deadline wake does the same, and each of its steps replays to the same read.
    let (_dir, mut woken) = open(FRAMED, true);
    let arm = woken.armed_deadline().unwrap();
    assert_eq!(woken.post_deadline(arm, 300.), Verdict::Queued);
    assert_eq!(woken.run(), Verdict::Accepted);
    assert_eq!(woken.state(&["seen".into()]).unwrap(), ["160"]);
    let (_dir, mut replayed) = open(FRAMED, true);
    for turn in woken.turns(0) {
        if let Cause::ClockFired(firing) = turn.cause {
            assert_eq!(replayed.replay_clock_step(&firing), Verdict::Accepted);
        }
    }
    assert_eq!(replayed.state(&["seen".into()]).unwrap(), ["160"]);
    assert_eq!(replayed.turns(0), woken.turns(0));
}

/// A port that is not displayed and one inside a box that is not, each with a request.
const HIDDEN: &str = r#"component App:
  state shown = false
  action toggle:
    shown = !shown
  view:
    column:
      scroll width=200 height=60 display=(shown ? "flex" : "none") overflow-x="auto" overflow-y="hidden" scrollLeft=200 testId="own":
        row:
          column width=400 height=50 flex-shrink=0
      column display=(shown ? "flex" : "none"):
        scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scrollLeft=200 testId="inner":
          row:
            column width=400 height=50 flex-shrink=0
      button "Toggle" press=toggle testId="toggle"
"#;

#[test]
fn a_scroller_that_is_not_displayed_takes_its_request_once_it_is() {
    let (_dir, mut engine) = open(HIDDEN, true);
    assert!(engine.scroll_offsets().is_empty());
    press(&mut engine, "toggle");
    assert_eq!(travelled(&mut engine, "own"), [200., 0.]);
    assert_eq!(travelled(&mut engine, "inner"), [200., 0.]);
    // Hidden again, a port keeps its offset and the request already applied to it.
    scroll(&mut engine, "own", ScrollMotion::By(-150.));
    press(&mut engine, "toggle");
    press(&mut engine, "toggle");
    assert_eq!(travelled(&mut engine, "own"), [50., 0.]);
    assert_eq!(travelled(&mut engine, "inner"), [200., 0.]);
}

/// A port whose content a press narrows.
const SIZED: &str = r#"component App:
  state wide = 400
  action shrink:
    wide = 250
  action fit:
    wide = 100
  view:
    column:
      scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scrollLeft=200 testId="across":
        row:
          column width=wide height=50 flex-shrink=0
      button "Shrink" press=shrink testId="shrink"
      button "Fit" press=fit testId="fit"
"#;

#[test]
fn an_offset_follows_its_range_when_the_content_shrinks() {
    let (_dir, mut engine) = open(SIZED, true);
    assert_eq!(travelled(&mut engine, "across"), [200., 0.]);
    press(&mut engine, "shrink");
    assert_eq!(travelled(&mut engine, "across"), [50., 0.]);
    press(&mut engine, "fit");
    assert_eq!(travelled(&mut engine, "across"), [0., 0.]);
}
