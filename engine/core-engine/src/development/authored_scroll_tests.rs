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

const MESSAGES: &str = r#"component App:
  state count = 100
  action append:
    count = count + 1
  action jump:
    scrollIntoView("messages", count - 1, block="end", behavior="instant")
  view:
    column:
      list id="messages" testId="port" virtualized=true listStyle="none" height=120 scroll-start="end" scrollFollowEnd=true:
        for i in range(count) key=i:
          view height=80 testId=`line-${i}`
      button "Append" press=append testId="append"
      button "Jump" press=jump testId="jump"
"#;

#[test]
fn an_append_preserves_the_initial_page_while_reading_older_messages() {
    let source = MESSAGES.replace("count = 100", "count = 4");
    let (_dir, mut engine) = open(&source, true);
    scroll(&mut engine, "port", ScrollMotion::Start);
    press(&mut engine, "append");
    assert_eq!(travelled(&mut engine, "port"), [0.; 2]);
    node(&mut engine, "line-4");
    press(&mut engine, "jump");
    assert_eq!(travelled(&mut engine, "port"), [0., 280.]);
}

#[test]
fn only_an_authored_window_places_and_follows_its_measured_end() {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("app.contract");
    std::fs::write(&entry, MESSAGES).unwrap();
    let app = Compiled::new(&entry).unwrap();
    let mut presented = CoreEngine::compiled(&app, 1).unwrap();
    presented.open("/").unwrap();
    assert_eq!(travelled(&mut presented, "port"), [0.; 2]);
    let mut engine = CoreEngine::compiled_for_test(&app, 2, false).unwrap();
    engine.open("/").unwrap();
    let port = node(&mut engine, "port");
    let at_end = |engine: &mut CoreEngine, last: &str| {
        let position = engine.probe_window_position(port).unwrap();
        assert!(position.maximum > 0.);
        assert_eq!(position.offset, position.maximum);
        let mut scene = exact_scene::Producer::new(1, 1).unwrap();
        scene.walked(engine.walk().unwrap().unwrap()).unwrap();
        let bottom = |id| {
            let (_, y, _, h) = scene.snapshot().window_frame(id).unwrap();
            f64::from(y + h)
        };
        assert_eq!(bottom(node(engine, last)) - bottom(port), position.offset);
        assert!(matches!(
            engine.sync(Question::Find {
                test_id: "line-0".into()
            }),
            Ok(Answered::Node(None))
        ));
    };
    at_end(&mut engine, "line-99");
    press(&mut engine, "append");
    at_end(&mut engine, "line-100");
    scroll(&mut engine, "port", ScrollMotion::Start);
    press(&mut engine, "append");
    assert_eq!(travelled(&mut engine, "port"), [0.; 2]);
    press(&mut engine, "jump");
    at_end(&mut engine, "line-101");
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

#[test]
fn a_reveal_uses_the_id_mounted_by_the_action_and_reports_only_movement() {
    let source = r#"component App:
  state shown = false
  state y = 0
  state ends = 0
  action moved(left: number, top: number):
    y = top
  action stop:
    ends = ends + 1
  action show:
    shown = true
    scrollIntoView("end", block="end", behavior="instant")
  view:
    column:
      button "Jump" press=show testId="show"
      list listStyle="none" height=120 testId="chat" scroll=moved scrollend=stop:
        column height=480 flex-shrink=0 testId="end"
        if shown:
          column id="end" height=1
"#;
    let (_dir, mut engine) = open(source, true);
    press(&mut engine, "show");
    assert_eq!(travelled(&mut engine, "chat"), [0., 361.]);
    let turn = engine.turns(0).pop().unwrap();
    assert!(turn
        .writes
        .iter()
        .any(|w| w.slot == "y" && w.value == "361"));
    press(&mut engine, "show");
    assert_eq!(
        engine.state(&["y".into(), "ends".into()]).unwrap(),
        ["361", "1"]
    );
}

#[test]
fn a_nested_reveal_moves_the_inner_clip_before_aligning_the_outer_one() {
    let source = r#"component App:
  action jump:
    scrollIntoView("item", block="center", inline="end")
  action nearest:
    scrollIntoView("item", block="nearest")
  view:
    column:
      button "Jump" press=jump testId="jump"
      button "Nearest" press=nearest testId="nearest"
      scroll width=200 height=160 testId="outer":
        column height=250 flex-shrink=0
        scroll width=200 height=100 flex-shrink=0 testId="inner" scrollTop=20:
          column height=200 flex-shrink=0
          scroll width=100 height=20 overflow-x="auto" overflow-y="hidden" scroll-padding-right=5 testId="across":
            row:
              column width=160 height=20 flex-shrink=0
              column width=20 height=20 flex-shrink=0 id="item" scroll-margin-right=10
              column width=200 height=20 flex-shrink=0
          column height=200 flex-shrink=0
        column height=250 flex-shrink=0
"#;
    let (_dir, mut engine) = open(source, true);
    for action in ["jump", "nearest"] {
        press(&mut engine, action);
        assert_eq!(travelled(&mut engine, "across"), [95., 0.]);
        assert_eq!(travelled(&mut engine, "inner"), [0., 160.]);
        assert_eq!(travelled(&mut engine, "outer"), [0., 220.]);
    }
}

#[test]
fn orientation_resolves_after_resize_handlers_settle() {
    let source = r#"component App:
  state mode = "portrait"
  action sized(width: number, height: number):
    mode = (width > height ? "landscape" : "portrait")
  view:
    column width="100%" height=100 resize=sized orientationlock=mode
"#;
    let (_dir, mut engine) = open(source, true);
    let lock = engine.orientationlock();
    assert_eq!(lock.mask, 12);
    assert_eq!(lock.revision, 1);
    let narrow = Viewport {
        width: 80.,
        ..DEFAULT_VIEWPORT
    };
    assert_eq!(engine.resize(narrow), Verdict::Accepted);
    assert_eq!(engine.orientationlock().mask, 3);
}

#[test]
fn a_resize_reports_the_content_box_once_per_size_and_mount() {
    let source = r#"component App:
  state shown = true
  state reports = 0
  state w = 0
  state h = 0
  state edge = 0
  action sized(width: number, height: number, box: DOMRectReadOnly):
    reports = reports + 1
    w = width
    h = height
    edge = box.right
  action toggle:
    shown = !shown
  view:
    column:
      button "Toggle" press=toggle testId="toggle"
      if shown:
        column width="100%" height=90 box-sizing="border-box" padding=8 border-style="solid" border-width=2 border-color="black" resize=sized
"#;
    let (_dir, mut engine) = open(source, true);
    assert_eq!(engine.state(&["reports".into()]).unwrap(), ["1"]);
    let viewport = Viewport {
        width: 320.,
        height: 500.,
        ..DEFAULT_VIEWPORT
    };
    assert_eq!(engine.resize(viewport), Verdict::Accepted);
    assert_eq!(engine.resize(viewport), Verdict::Accepted);
    press(&mut engine, "toggle");
    press(&mut engine, "toggle");
    let paths = ["w", "h", "edge", "reports"].map(str::to_owned);
    assert_eq!(engine.state(&paths).unwrap(), ["300", "70", "308", "3"]);
}

#[test]
fn resize_and_reveal_settle_before_the_next_firing_in_the_same_clock_step() {
    let source = r#"component App:
  state tall = false
  state h = 0
  state seen = 0
  action sized(width: number, height: number):
    h = height
    scrollIntoView("end", block="end")
  action grow:
    tall = true
  action read:
    let last = frame("end")
    seen = h + last.y
  task first mount:
    after(100, grow)
  task second mount:
    after(200, read)
  view:
    scroll width=200 height=120 testId="port":
      column resize=sized width=200 height=(tall ? 480 : 50) flex-shrink=0
      column id="end" height=1
"#;
    let (_dir, mut engine) = open(source, true);
    let arm = engine.armed_deadline().unwrap();
    assert_eq!(engine.post_deadline(arm, 300.), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.state(&["seen".into()]).unwrap(), ["599"]);
    assert_eq!(travelled(&mut engine, "port"), [0., 361.]);

    let growth = &engine.turns(1)[0];
    let detail = engine.detail(growth.index).unwrap();
    assert_eq!(detail.handler.as_deref(), Some("grow"));
    assert_eq!(detail.old, [Some("false".into()), Some("50".into())]);
    let assignments: Vec<_> = growth
        .writes
        .iter()
        .map(|write| {
            let start = write.source.expect("assignment site").start as usize;
            source[start..].lines().next().unwrap()
        })
        .collect();
    assert_eq!(assignments, ["tall = true", "h = height"]);

    let (_dir, mut replay) = open(source, true);
    for turn in engine.turns(0) {
        if let Cause::ClockFired(firing) = turn.cause {
            assert_eq!(replay.replay_clock_step(&firing), Verdict::Accepted);
        }
    }
    assert_eq!(replay.turns(0), engine.turns(0));
}

#[test]
fn a_resize_refresh_pauses_the_seek_at_the_timers_deadline() {
    let source = r#"type Item = { id: number }
source getItem() -> Item:
  url "https://fixture.example/item"
component App:
  resource item = getItem() as shape Item else empty()
  state tall = false
  task first mount:
    after(10, grow)
  action grow:
    tall = true
  action sized(width: number, height: number):
    if height > 50:
      refresh item
  view:
    column:
      column resize=sized width=200 height=(tall ? 100 : 50)
"#;
    let (_dir, mut engine) = open(source, true);
    let resume = engine.test_clock(TestClock::Advance(12.)).unwrap();
    assert_eq!(engine.turns(1)[0].released.len(), 1);
    assert_eq!(engine.now_ms(), 10.);
    assert_eq!(
        resume,
        Some(TestClock::Resume {
            until_ms: 12.,
            fired: 1
        })
    );
}

#[test]
fn a_resize_can_mount_an_image_whose_error_changes_the_size_again() {
    let source = r#"component App:
  state mounted = false
  state h = 0
  state failed = false
  action show:
    mounted = true
  action sized(width: number, height: number):
    h = height
  action fail(message: string):
    failed = true
  view:
    column:
      button "Show" press=show testId="show"
      if mounted:
        column resize=sized width=200 height=(failed ? 120 : 40)
      if h > 0:
        image "https://unserved.invalid/icon.jpg" width=20 height=20 error=fail
"#;
    let (_dir, mut engine) = open(source, true);
    engine.test_offline_images();
    press(&mut engine, "show");
    assert_eq!(engine.state(&["h".into()]).unwrap(), ["120"]);
    let turns = engine.turns(1);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].writes.last().unwrap().value, "120");
}

#[test]
fn a_resize_skips_retired_listeners_and_detects_cycles() {
    let source = r#"component App:
  state shown = true
  state looped = false
  state calls = 0
  action hide(width: number, height: number):
    shown = false
  action count(width: number, height: number):
    calls = calls + 1
  action cycle:
    looped = true
  view:
    column:
      column height=20 resize=hide
      if shown:
        column height=10 resize=count
      if looped:
        column height=(calls % 2 + 10) resize=count
      button "Cycle" press=cycle testId="cycle"
"#;
    let (_dir, mut engine) = open(source, true);
    assert_eq!(engine.state(&["calls".into()]).unwrap(), ["0"]);
    let node = node(&mut engine, "cycle");
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::AppRefused);
}
