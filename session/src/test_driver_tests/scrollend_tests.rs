use super::*;
use crate::api::TestValue;
use exact_engine_api::ScrollMotion;

fn scroll_input(client: &Client, node: u32, motion: ScrollMotion) -> Result<(), String> {
    assert!(matches!(
        call(
            client,
            Op::Input(Event::Scroll {
                node,
                motion,
                position: None,
            })
        )?,
        Answer::Verdict(Verdict::Accepted)
    ));
    settle(client)
}

fn state_number(client: &Client, name: &str) -> Result<f64, String> {
    match call(client, Op::TestValue(name.into()))? {
        Answer::TestValue(Ok(TestValue::Number(value))) => Ok(value),
        other => Err(format!("expected number for {name}, got {other:?}")),
    }
}

fn state_bool(client: &Client, name: &str) -> Result<bool, String> {
    match call(client, Op::TestValue(name.into()))? {
        Answer::TestValue(Ok(TestValue::Bool(value))) => Ok(value),
        other => Err(format!("expected bool for {name}, got {other:?}")),
    }
}

#[test]
fn hostless_horizontal_scroll_delivers_scrollend_once_and_replays_checkpoint() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state left = -1
  state stopped = false
  state stops = 0
  action moved(x: number, y: number):
    left = x
  action stop:
    stopped = true
    stops = stops + 1
  view:
    column:
      scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scroll=moved scrollend=stop testId="port":
        row:
          column width=200 height=50 flex-shrink=0
          column id="last" testId="last" width=200 height=50 flex-shrink=0
"#,
    )
    .unwrap();
    let test = parse(
        &dir.0,
        "test \"settled\":\n  clock settle\n  expect state left == -1\n  expect state stopped == false\n",
        CompileMode::Authored,
    )
    .unwrap()
    .remove(0);
    run(
        &dir.0,
        crate::built_carrier(),
        &test,
        CompileMode::Authored,
        |client, result| {
            assert!(
                result.assertions.is_empty() && result.failures.is_empty(),
                "{result:?}"
            );
            let before = client.checkpoint();
            let port = find(client, "port")?.expect("scroll port");

            scroll_input(client, port, ScrollMotion::Offset(200.0))?;
            assert_eq!(state_number(client, "left")?, 200.0);
            assert!(state_bool(client, "stopped")?);
            assert_eq!(state_number(client, "stops")?, 1.0);
            let after = client.checkpoint();
            assert_ne!(after, before);

            scroll_input(client, port, ScrollMotion::Offset(200.0))?;
            scroll_input(client, port, ScrollMotion::End)?;
            assert_eq!(state_number(client, "left")?, 200.0);
            assert_eq!(state_number(client, "stops")?, 1.0);

            assert!(matches!(call(client, Op::Reopen(after))?, Answer::Url(_)));
            assert_eq!(state_number(client, "left")?, 200.0);
            assert!(state_bool(client, "stopped")?);
            assert_eq!(state_number(client, "stops")?, 1.0);

            assert!(matches!(
                call(client, Op::Reopen(before.clone()))?,
                Answer::Url(_)
            ));
            assert_eq!(state_number(client, "left")?, -1.0);
            assert!(!state_bool(client, "stopped")?);
            assert_eq!(state_number(client, "stops")?, 0.0);
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn hostless_vertical_scroll_and_handlerless_scroll_settle_cleanly() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state top = 0
  state stops = 0
  state plain = 0
  action moved(x: number, y: number):
    top = y
  action stop:
    stops = stops + 1
  action plainMoved(x: number, y: number):
    plain = y
  view:
    column:
      scroll width=200 height=80 scroll=moved scrollend=stop testId="vertical":
        column width=200 height=300 flex-shrink=0
      scroll width=200 height=80 scroll=plainMoved testId="plain":
        column width=200 height=300 flex-shrink=0
"#,
    )
    .unwrap();
    let test = parse(
        &dir.0,
        "test \"vertical\":\n  clock settle\n  expect state top == 0\n  expect state stops == 0\n",
        CompileMode::Authored,
    )
    .unwrap()
    .remove(0);
    run(
        &dir.0,
        crate::built_carrier(),
        &test,
        CompileMode::Authored,
        |client, result| {
            assert!(
                result.assertions.is_empty() && result.failures.is_empty(),
                "{result:?}"
            );
            let vertical = find(client, "vertical")?.expect("vertical port");
            let plain = find(client, "plain")?.expect("plain port");

            scroll_input(client, vertical, ScrollMotion::By(120.0))?;
            assert_eq!(state_number(client, "top")?, 120.0);
            assert_eq!(state_number(client, "stops")?, 1.0);

            scroll_input(client, vertical, ScrollMotion::Offset(120.0))?;
            assert_eq!(state_number(client, "stops")?, 1.0);

            scroll_input(client, plain, ScrollMotion::By(60.0))?;
            assert_eq!(state_number(client, "plain")?, 60.0);
            assert_eq!(state_number(client, "stops")?, 1.0);
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn hostless_scroll_unmounting_container_in_scroll_handler_skips_scrollend() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state visible = true
  state top = 0
  state stops = 0
  action moved(x: number, y: number):
    top = y
    visible = false
  action stop:
    stops = stops + 1
  view:
    column:
      if visible:
        scroll width=200 height=80 scroll=moved scrollend=stop testId="port":
          column width=200 height=300 flex-shrink=0
"#,
    )
    .unwrap();
    let test = parse(
        &dir.0,
        "test \"unmount\":\n  clock settle\n  expect tree has \"port\"\n",
        CompileMode::Authored,
    )
    .unwrap()
    .remove(0);
    run(
        &dir.0,
        crate::built_carrier(),
        &test,
        CompileMode::Authored,
        |client, result| {
            assert!(
                result.assertions.is_empty() && result.failures.is_empty(),
                "{result:?}"
            );
            let port = find(client, "port")?.expect("scroll port");
            scroll_input(client, port, ScrollMotion::By(80.0))?;
            assert_eq!(state_number(client, "top")?, 80.0);
            assert_eq!(state_number(client, "stops")?, 0.0);
            assert!(find(client, "port")?.is_none());
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn hostless_scroll_commit_survives_checkpoint_reopen_when_scrollend_refuses() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state left = -1
  state n = 1
  state log = ""
  action moved(x: number, y: number):
    left = x
    n = 0.5
  action stop(parts: string):
    log = parts
  view:
    column:
      scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scroll=moved scrollend=stop(range(n).join(",")) testId="port":
        row:
          column width=200 height=50 flex-shrink=0
          column width=200 height=50 flex-shrink=0
"#,
    )
    .unwrap();
    let test = parse(
        &dir.0,
        "test \"refused-scrollend\":\n  clock settle\n  expect state left == -1\n",
        CompileMode::Authored,
    )
    .unwrap()
    .remove(0);
    run(
        &dir.0,
        crate::built_carrier(),
        &test,
        CompileMode::Authored,
        |client, result| {
            assert!(
                result.assertions.is_empty() && result.failures.is_empty(),
                "{result:?}"
            );
            let before = client.checkpoint();
            let port = find(client, "port")?.expect("scroll port");
            scroll_input(client, port, ScrollMotion::Offset(200.0))?;
            let after = client.checkpoint();
            assert_ne!(
                after, before,
                "committed scroll must advance the checkpoint"
            );

            assert!(matches!(call(client, Op::Reopen(after))?, Answer::Url(_)));
            assert_eq!(state_number(client, "left")?, 200.0);
            assert!((state_number(client, "n")? - 0.5).abs() < 1e-9);
            assert!(matches!(
                call(client, Op::TestValue("log".into()))?,
                Answer::TestValue(Ok(TestValue::Text(ref s))) if s.is_empty()
            ));

            assert!(matches!(call(client, Op::Reopen(before))?, Answer::Url(_)));
            assert_eq!(state_number(client, "left")?, -1.0);
            assert_eq!(state_number(client, "n")?, 1.0);
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn hostless_scrollend_only_refusal_reports_commit_refused_with_no_writes() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state n = 0.5
  state log = ""
  action stop(parts: string):
    log = parts
  view:
    column:
      scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scrollend=stop(range(n).join(",")) testId="port":
        row:
          column width=200 height=50 flex-shrink=0
          column width=200 height=50 flex-shrink=0
"#,
    )
    .unwrap();
    let test = parse(
        &dir.0,
        "test \"scrollend-only-refusal\":\n  clock settle\n  expect state log == \"\"\n",
        CompileMode::Authored,
    )
    .unwrap()
    .remove(0);
    run(
        &dir.0,
        crate::built_carrier(),
        &test,
        CompileMode::Authored,
        |client, result| {
            assert!(
                result.assertions.is_empty() && result.failures.is_empty(),
                "{result:?}"
            );
            let before = client.checkpoint();
            let port = find(client, "port")?.expect("scroll port");
            assert!(matches!(
                call(
                    client,
                    Op::Input(Event::Scroll {
                        node: port,
                        motion: ScrollMotion::Offset(200.0),
                        position: None,
                    })
                )?,
                Answer::Verdict(Verdict::CommitRefused)
            ));
            assert_eq!(client.checkpoint(), before);
            assert!(matches!(
                call(client, Op::TestValue("log".into()))?,
                Answer::TestValue(Ok(TestValue::Text(ref s))) if s.is_empty()
            ));
            Ok(())
        },
    )
    .unwrap();
}
