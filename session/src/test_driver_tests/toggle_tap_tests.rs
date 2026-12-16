use super::*;

#[test]
fn hostless_tap_toggles_change_only_switch_checkbox_bind_and_accessible_names() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state shared = false
  state agreed = false
  state autoSync = false
  state tracked = false
  state log = ""
  state detailed = false
  state eventValue = ""
  state eventChecked = false
  state defaulted = false
  state defaultValue = ""
  state defaultChecked = false
  state picked = false
  state curried = ""

  action toggleShare(next: bool):
    shared = next
  action toggleAgree(next: bool):
    agreed = next
  action trackInput(next: bool):
    tracked = next
    log = log + (next ? "I:true " : "I:false ")
  action trackChange(next: bool):
    tracked = next
    log = log + (next ? "C:true " : "C:false ")
  action recordDetail(next: bool, event: InputEvent):
    detailed = next
    eventValue = event.value
    eventChecked = event.checked
  action recordDefault(next: bool, event: InputEvent):
    defaulted = next
    defaultValue = event.value
    defaultChecked = event.checked
  action pickRow(id: string, next: bool):
    picked = next
    curried = id + (next ? ":true" : ":false")

  view:
    column:
      input type="checkbox" switch aria-label="Share" checked=shared change=toggleShare testId="toggle"
      input type="checkbox" aria-label="Agree" checked=agreed change=toggleAgree testId="check"
      input type="checkbox" switch aria-label="Auto sync" bind=autoSync testId="bound"
      input type="checkbox" aria-label="Tracked" checked=tracked input=trackInput change=trackChange testId="both"
      input type="checkbox" aria-label="Detail" checked=detailed value="yes" change=recordDetail testId="detail"
      input type="checkbox" aria-label="Default value" checked=defaulted change=recordDefault testId="default-val"
      input type="checkbox" aria-label="Row" checked=picked change=pickRow("r1") testId="curried"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "change-only switch toggles by testId and accessible name":
  tap "toggle"
  expect state shared == true
  tap "toggle"
  expect state shared == false
  tap "Share"
  expect state shared == true
  tap "Share"
  expect state shared == false

test "change-only checkbox toggles by testId and accessible name":
  tap "check"
  expect state agreed == true
  tap "check"
  expect state agreed == false
  tap "Agree"
  expect state agreed == true
  tap "Agree"
  expect state agreed == false

test "bind switch, dual input+change, InputEvent record, and curried args":
  tap "bound"
  expect state autoSync == true
  tap "bound"
  expect state autoSync == false

  tap "both"
  expect state tracked == true
  expect state log == "I:true C:true "
  tap "both"
  expect state tracked == false
  expect state log == "I:true C:true I:false C:false "

  tap "detail"
  expect state detailed == true
  expect state eventValue == "yes"
  expect state eventChecked == true
  tap "detail"
  expect state detailed == false
  expect state eventValue == "yes"
  expect state eventChecked == false

  tap "default-val"
  expect state defaulted == true
  expect state defaultValue == "on"
  expect state defaultChecked == true

  tap "curried"
  expect state picked == true
  expect state curried == "r1:true"
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(
        outcome.findings.is_empty(),
        "toggle tap tests must pass under exact test: {:?}",
        outcome.findings
    );
    assert_eq!(outcome.text, "3 tests, 0 failed");
}

#[test]
fn hostless_tap_prefers_explicit_press_over_change_on_checkbox() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state checked = false
  state presses = 0
  state changes = 0
  action onPress:
    presses = presses + 1
  action onChange(next: bool):
    checked = next
    changes = changes + 1
  view:
    input type="checkbox" aria-label="Explicit" checked=checked press=onPress change=onChange testId="explicit"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "explicit press handler stays preferred":
  tap "explicit"
  expect state presses == 1
  expect state changes == 0
  expect state checked == false
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(outcome.findings.is_empty(), "{:?}", outcome.findings);
    assert_eq!(outcome.text, "1 tests, 0 failed");
}

#[test]
fn hostless_tap_refuses_disabled_inert_unwired_and_refused_toggle_controls() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state locked = false
  state hidden = false
  state bad = 0.5
  state broken = false
  state scratch = ""
  action setLocked(next: bool):
    locked = next
  action setHidden(next: bool):
    hidden = next
  action failChange(next: bool):
    broken = next
    scratch = range(bad).join(",")
  view:
    column:
      input type="checkbox" switch aria-label="Disabled share" checked=locked change=setLocked disabled=true testId="disabled-switch"
      column inert=true:
        input type="checkbox" aria-label="Inert box" checked=hidden change=setHidden testId="inert-check"
      input type="checkbox" aria-label="Unwired" checked=false testId="unwired"
      input type="checkbox" switch aria-label="Broken" checked=broken change=failChange testId="broken"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "disabled switch by testId":
  tap "disabled-switch"

test "disabled switch by accessible name":
  tap "Disabled share"

test "inert checkbox":
  tap "inert-check"

test "unwired checkbox":
  tap "unwired"

test "refused change action":
  tap "broken"
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert_eq!(outcome.text, "5 tests, 5 failed", "{:?}", outcome.findings);
    assert_eq!(outcome.findings.len(), 5, "{:?}", outcome.findings);
    for finding in &outcome.findings {
        assert!(
            finding
                .message
                .contains("the Contract test's Tap was refused"),
            "unexpected finding: {finding:?}"
        );
    }

    // Confirm a refused `change=` leaves state unchanged and does not advance checkpoint.
    let boot = parse(
        &dir.0,
        "test \"boot\":\n  expect state broken == false\n",
        CompileMode::Authored,
    )
    .unwrap()
    .remove(0);
    run(
        &dir.0,
        crate::built_carrier(),
        &boot,
        CompileMode::Authored,
        |client, result| {
            assert!(
                result.assertions.is_empty() && result.failures.is_empty(),
                "{result:?}"
            );
            let before = client.checkpoint();
            let node = find(client, "broken")?.expect("broken switch");
            assert!(matches!(
                call(client, Op::Input(Event::Press { node }))?,
                Answer::Verdict(Verdict::CommitRefused)
            ));
            assert_eq!(client.checkpoint(), before);
            assert!(matches!(
                call(client, Op::TestValue("broken".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Bool(false)))
            ));
            let disabled = find(client, "disabled-switch")?.expect("disabled switch");
            assert!(matches!(
                call(client, Op::Input(Event::Press { node: disabled }))?,
                Answer::Verdict(Verdict::Dropped)
            ));
            assert!(matches!(
                call(client, Op::TestValue("locked".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Bool(false)))
            ));
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn hostless_toggle_input_commit_survives_checkpoint_reopen_when_change_refuses() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state on = false
  state n = 1
  state log = ""
  action edit(next: bool):
    on = next
    n = 0.5
  action commit(parts: string, next: bool):
    log = parts + (next ? "true" : "false")
  view:
    input type="checkbox" checked=on input=edit change=commit(range(n).join(",")) aria-label="Split" testId="split"
"#,
    )
    .unwrap();
    let test = parse(
        &dir.0,
        "test \"boot\":\n  expect state on == false\n",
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
            let node = find(client, "split")?.expect("split checkbox");
            assert!(matches!(
                call(client, Op::Input(Event::Press { node }))?,
                Answer::Verdict(Verdict::Accepted)
            ));
            let after = client.checkpoint();
            assert_ne!(after, before, "committed input must advance the checkpoint");
            assert!(matches!(
                call(client, Op::Reopen(after.clone()))?,
                Answer::Url(_)
            ));
            assert_eq!(client.checkpoint(), after);
            assert!(matches!(
                call(client, Op::TestValue("on".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Bool(true)))
            ));
            assert!(matches!(
                call(client, Op::TestValue("log".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Text(ref s))) if s.is_empty()
            ));
            assert!(matches!(
                call(client, Op::Reopen(before.clone()))?,
                Answer::Url(_)
            ));
            assert!(matches!(
                call(client, Op::TestValue("on".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Bool(false)))
            ));
            Ok(())
        },
    )
    .unwrap();
}
