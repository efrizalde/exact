use super::*;
use exact_engine_api::ScrollMotion;

/// Two pages in a horizontal port that opens at the second.
const PAGES: &str = r#"component App:
  view:
    column:
      scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scrollLeft=200 testId="port":
        row:
          column width=200 height=50 flex-shrink=0
          column id="last" testId="last" width=200 height=50 flex-shrink=0
"#;

#[test]
fn a_horizontal_port_opens_at_its_authored_scroll_left() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), PAGES).unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        "test \"start\"\n  clock settle\n  expect layout \"last\" left <= layout \"port\" left within 1\n",
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(outcome.findings.is_empty(), "{:?}", outcome.findings);
    assert_eq!(outcome.text, "1 tests, 0 failed");
}

#[test]
fn a_list_opens_at_its_measured_end_and_reveals_rows_by_key() {
    let dir = Dir::fresh().unwrap();
    let app = r#"type Line = { id: string }
source lines() -> Line[]:
  url "https://example.org/lines"
component App:
  resource rows = lines() as shape Line[] else empty()
  action start:
    scrollIntoView("thread", "first", block="start", behavior="instant")
  action middle:
    scrollIntoView("thread", "second", block="end", behavior="instant")
  action center:
    scrollIntoView("thread", "second", block="center", behavior="instant")
  action nearest:
    scrollIntoView("thread", "second", block="nearest", behavior="instant")
  action restore:
    scrollIntoView("thread", "third", offset=-7)
  action end:
    scrollIntoView("thread", "last", block="end", behavior="instant")
  view:
    column height=500:
      list id="thread" testId="port" virtualized=true listStyle="none" height=120 scroll-start="end" scrollFollowEnd=true:
        for line in rows key=line.id:
          text line.id height=80 testId=line.id
      button "Start" press=start testId="start"
      button "Middle" press=middle testId="middle"
      button "Center" press=center testId="center"
      button "Nearest" press=nearest testId="nearest"
      button "Restore" press=restore testId="restore"
      button "End" press=end testId="end"
"#;
    let script = r#"answer fetch "https://example.org/lines" with 200 [{"id":"first"},{"id":"second"},{"id":"third"},{"id":"last"}]
test "read older messages and return":
  clock data
  clock settle
  expect layout "last" bottom == layout "port" bottom
  tap "start"
  expect layout "first" top == layout "port" top
  expect layout "last" top == layout "port" bottom + 120
  tap "middle"
  expect layout "second" bottom == layout "port" bottom
  tap "center"
  expect layout "second" top == layout "port" top + 20
  tap "nearest"
  expect layout "second" top == layout "port" top + 20
  tap "restore"
  expect layout "third" top == layout "port" top + 7
  tap "end"
  expect layout "last" bottom == layout "port" bottom
"#;
    std::fs::write(dir.0.join("app.contract"), app).unwrap();
    std::fs::write(dir.0.join("app.test.contract"), script).unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(outcome.findings.is_empty(), "{:?}", outcome.findings);
    assert_eq!(outcome.text, "1 tests, 0 failed");
}

/// A strip bound to `x`, a vertical port bound to `y`, and an action that reads the
/// last page's frame as an action sees it.
const BOUND: &str = r#"component App:
  state x = 200
  state y = 80
  state note = 0
  state seen = 999
  action bump:
    note = note + 1
  action near:
    x = 40
  action past:
    x = 900
  action read:
    let last = frame("last")
    seen = last.x
  view:
    column:
      scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scrollLeft=x testId="port":
        row:
          column width=200 height=50 flex-shrink=0
          column id="last" testId="last" width=200 height=50 flex-shrink=0
      scroll width=200 height=60 scrollTop=y testId="down":
        column testId="first" height=100 flex-shrink=0
        column height=100 flex-shrink=0
      text `${note}` testId="note"
      button "Bump" press=bump testId="bump"
      button "Near" press=near testId="near"
      button "Past" press=past testId="past"
      button "Read" press=read testId="read"
"#;

/// How far `node`'s `side` lies past its port's.
fn gap(client: &Client, node: &str, port: &str, side: &str) -> f64 {
    let measures = [node, port].map(|target| (target.to_owned(), side.to_owned()));
    match call(client, Op::Layout(measures.into())).unwrap() {
        Answer::Layout(Ok(read)) => read[0] - read[1],
        _ => panic!("no layout for {node:?} in {port:?}"),
    }
}

fn input(client: &Client, event: Event) {
    let answer = call(client, Op::Input(event)).unwrap();
    assert!(matches!(answer, Answer::Verdict(Verdict::Accepted)));
}

fn press(client: &Client, target: &str) {
    let node = find(client, target).unwrap().unwrap();
    input(client, Event::Press { node });
}

#[test]
fn a_scroll_away_from_an_authored_offset_stays_until_the_offset_changes() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), BOUND).unwrap();
    let mode = CompileMode::Authored;
    let script = r#"test "bound offsets":
  expect layout "last" left == layout "port" left
  expect layout "first" top == layout "down" top - 80
  expect layout "port" width == 200
  tap "read"
  expect state seen == 0
"#;
    let tests = parse(&dir.0, script, mode).unwrap();
    run(
        &dir.0,
        crate::built_carrier(),
        &tests[0],
        mode,
        |client, result| {
            assert!(result.failures.is_empty(), "{result:?}");
            assert!(result.assertions.is_empty(), "{result:?}");
            let scroll = Event::Scroll {
                node: find(client, "port")?.unwrap(),
                motion: ScrollMotion::By(-150.),
                position: None,
            };
            input(client, scroll);
            assert_eq!(gap(client, "last", "port", "left"), 150.);
            // An unrelated write renders the same offsets again.
            press(client, "bump");
            assert_eq!(gap(client, "last", "port", "left"), 150.);
            assert_eq!(gap(client, "first", "down", "top"), -80.);
            // A new offset moves the port, and one past the end stops at the end.
            press(client, "near");
            assert_eq!(gap(client, "last", "port", "left"), 160.);
            press(client, "past");
            assert_eq!(gap(client, "last", "port", "left"), 0.);
            Ok(())
        },
    )
    .unwrap();
}

/// A strip bound to `x`, which two timers change 100 ms apart.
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
    column:
      scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scrollLeft=x testId="port":
        row:
          column width=200 height=50 flex-shrink=0
          column testId="last" width=200 height=50 flex-shrink=0
"#;

#[test]
fn a_reopened_checkpoint_replays_a_clock_steps_offsets_turn_by_turn() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), TIMED).unwrap();
    let mode = CompileMode::Authored;
    let tests = parse(&dir.0, "test \"timers\":\n  at \"/\"\n", mode).unwrap();
    run(
        &dir.0,
        crate::built_carrier(),
        &tests[0],
        mode,
        |client, result| {
            assert!(result.failures.is_empty(), "{result:?}");
            let scroll = |by| Event::Scroll {
                node: find(client, "port").unwrap().unwrap(),
                motion: ScrollMotion::By(by),
                position: None,
            };
            input(client, scroll(-150.));
            assert_eq!(gap(client, "last", "port", "left"), 150.);
            // One step fires both timers: the port moves to 40, then back to 200.
            input(client, Event::Clock { by_ms: Some(300.) });
            assert_eq!(gap(client, "last", "port", "left"), 0.);
            input(client, scroll(-10.));
            assert_eq!(gap(client, "last", "port", "left"), 10.);
            // The replay runs the step's turns one at a time and ends at the same offset.
            let checkpoint = client.checkpoint();
            assert!(matches!(
                call(client, Op::Reopen(checkpoint))?,
                Answer::Url(_)
            ));
            assert_eq!(gap(client, "last", "port", "left"), 10.);
            Ok(())
        },
    )
    .unwrap();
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
      scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scrollLeft=x testId="port":
        row:
          column width=200 height=50 flex-shrink=0
          column id="last" width=200 height=50 flex-shrink=0
"#;

#[test]
fn a_reopened_checkpoint_replays_a_frame_read_after_a_moved_offset() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), FRAMED).unwrap();
    let mode = CompileMode::Authored;
    let tests = parse(&dir.0, "test \"frames\":\n  at \"/\"\n", mode).unwrap();
    run(
        &dir.0,
        crate::built_carrier(),
        &tests[0],
        mode,
        |client, result| {
            assert!(result.failures.is_empty(), "{result:?}");
            let seen = |client: &Client| match call(client, Op::TestValue("seen".into())) {
                Ok(Answer::TestValue(Ok(crate::api::TestValue::Number(seen)))) => seen,
                other => panic!("no number for `seen`: {other:?}"),
            };
            // One step fires both timers: the second reads the page where the first left it.
            input(client, Event::Clock { by_ms: Some(300.) });
            assert_eq!(seen(client), 160.);
            // The replay runs the timers one at a time and makes the same read.
            let checkpoint = client.checkpoint();
            assert!(matches!(
                call(client, Op::Reopen(checkpoint))?,
                Answer::Url(_)
            ));
            assert_eq!(seen(client), 160.);
            Ok(())
        },
    )
    .unwrap();
}
