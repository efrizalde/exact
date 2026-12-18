use super::*;

const SAMPLE_MANIFEST: &str =
    r#"{"app":{"id":"com.example.sample","name":"Sample"},"host":{"ios":{}}}"#;

#[test]
fn type_expect_refusal_handles_bounds_disabled_readonly_accepted_and_missing() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.json"), SAMPLE_MANIFEST).unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state day = "2026-12-06"
  action pick(value: string):
    day = value
  view:
    column:
      input type="date" value=day min="1980-01-01" max="2026-12-31" change=pick aria-label="Day" testId="day"
      input type="date" value=day disabled=true change=pick aria-label="Disabled day" testId="disabled-day"
      input type="date" value=day readonly=true change=pick aria-label="Readonly day" testId="readonly-day"
"#,
    )
    .unwrap();

    // Out-of-bounds, invalid, disabled, and readonly writes succeed with `expect refusal`,
    // leave state untouched, and let subsequent steps and assertions run normally.
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "refused date writes leave day unchanged":
  type "day" "1970-01-01" expect refusal
  expect state day == "2026-12-06"
  type "day" "2027-01-01" expect refusal
  type "day" "2026-02-29" expect refusal
  type "disabled-day" "2000-01-01" expect refusal
  type "readonly-day" "2000-01-01" expect refusal
  expect state day == "2026-12-06"
  type "day" "2000-01-01"
  expect state day == "2000-01-01"
"#,
    )
    .unwrap();
    let passed = exact_test(&dir.0, "app.test.contract");
    assert!(
        passed.findings.is_empty(),
        "expected refusal date test must pass: {:?}",
        passed.findings
    );
    assert_eq!(passed.text, "1 tests, 0 failed");

    // An accepted write, a missing target, and a plain refused write must all fail clearly.
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "accepted write fails expect refusal":
  type "day" "2000-01-01" expect refusal

test "missing target fails expect refusal":
  type "missing" "1970-01-01" expect refusal

test "plain type remains strict on refusal":
  type "day" "1970-01-01"
"#,
    )
    .unwrap();
    let failed = exact_test(&dir.0, "app.test.contract");
    assert_eq!(failed.text, "3 tests, 3 failed", "{:?}", failed.findings);
    assert_eq!(failed.findings.len(), 3, "{:?}", failed.findings);
    assert!(
        failed.findings[0]
            .message
            .contains("the Contract test expected Type to be refused, but it was accepted"),
        "{:?}",
        failed.findings[0]
    );
    assert!(
        failed.findings[1]
            .message
            .contains("the Contract test found no field \"missing\""),
        "{:?}",
        failed.findings[1]
    );
    assert!(
        failed.findings[2]
            .message
            .contains("the Contract test's Type was refused"),
        "{:?}",
        failed.findings[2]
    );
}

#[test]
fn tap_expect_refusal_handles_non_interactive_disabled_inert_refusing_accepted_and_missing() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.json"), SAMPLE_MANIFEST).unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state open = false
  state count = 0
  state n = 0.5
  state value = ""
  action show:
    open = true
  action bump:
    count = count + 1
  action refuse:
    value = range(n).join(",")
  view:
    column:
      row testId="pending":
        text "Pending"
      button "Open" press=show testId="open"
      button "Disabled" disabled=true press=bump testId="disabled"
      column inert=true:
        button "Inert" press=bump testId="inert-btn"
      button "Refuse" press=refuse testId="refuse"
      if open:
        column testId="sheet":
          text "Sheet"
"#,
    )
    .unwrap();

    // Non-interactive rows (`CommitRefused`), disabled/inert buttons (`Dropped`),
    // refusing actions (`CommitRefused`), and non-menu contextmenu taps (`CommitRefused`)
    // all satisfy `expect refusal` and allow remaining assertions to run.
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "refused taps do nothing and continue":
  tap "pending" expect refusal
  expect tree missing "sheet"
  tap "disabled" expect refusal
  tap "Disabled" expect refusal
  tap "inert-btn" expect refusal
  tap "refuse" expect refusal
  tap "pending" contextmenu expect refusal
  expect state count == 0
  expect state value == ""
  expect tree missing "sheet"
  tap "open"
  expect tree has "sheet"
"#,
    )
    .unwrap();
    let passed = exact_test(&dir.0, "app.test.contract");
    assert!(
        passed.findings.is_empty(),
        "expected refusal tap test must pass: {:?}",
        passed.findings
    );
    assert_eq!(passed.text, "1 tests, 0 failed");

    // An accepted tap, a missing target, and plain refused taps must all fail clearly.
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "accepted tap fails expect refusal":
  tap "open" expect refusal

test "missing tap target fails expect refusal":
  tap "missing" expect refusal

test "missing context target fails expect refusal":
  tap "missing" contextmenu expect refusal

test "plain tap on non-interactive row stays strict":
  tap "pending"

test "plain tap on disabled button stays strict":
  tap "disabled"

test "plain tap on refusing action stays strict":
  tap "refuse"
"#,
    )
    .unwrap();
    let failed = exact_test(&dir.0, "app.test.contract");
    assert_eq!(failed.text, "6 tests, 6 failed", "{:?}", failed.findings);
    assert_eq!(failed.findings.len(), 6, "{:?}", failed.findings);
    assert!(
        failed.findings[0]
            .message
            .contains("the Contract test expected Tap to be refused, but it was accepted"),
        "{:?}",
        failed.findings[0]
    );
    assert!(
        failed.findings[1]
            .message
            .contains("the Contract test found no control \"missing\""),
        "{:?}",
        failed.findings[1]
    );
    assert!(
        failed.findings[2]
            .message
            .contains("the Contract test found no context target \"missing\""),
        "{:?}",
        failed.findings[2]
    );
    for finding in &failed.findings[3..] {
        assert!(
            finding
                .message
                .contains("the Contract test's Tap was refused"),
            "unexpected finding: {finding:?}"
        );
    }
}

#[test]
fn expect_refusal_preserves_checkpoint_and_reopen_state() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state day = "2026-12-06"
  state count = 0
  action pick(value: string):
    day = value
  action bump:
    count = count + 1
  view:
    column:
      input type="date" value=day min="1980-01-01" max="2026-12-31" change=pick aria-label="Day" testId="day"
      row testId="pending":
        text "Pending"
      button "Disabled" disabled=true press=bump testId="disabled"
"#,
    )
    .unwrap();
    let boot = parse(
        &dir.0,
        "test \"boot\":\n  expect state day == \"2026-12-06\"\n",
        CompileMode::Authored,
    )
    .unwrap()
    .remove(0);
    let steps = parse(
        &dir.0,
        r#"test "steps":
  type "day" "1970-01-01" expect refusal
  tap "pending" expect refusal
  tap "disabled" expect refusal
  type "day" "2000-01-01"
"#,
        CompileMode::Authored,
    )
    .unwrap()
    .remove(0)
    .steps;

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
            // CommitRefused steps leave the checkpoint unchanged.
            run_step(client, &steps[0])?;
            assert_eq!(client.checkpoint(), before);
            run_step(client, &steps[1])?;
            assert_eq!(client.checkpoint(), before);
            // Dropped step leaves state unchanged and replays cleanly.
            run_step(client, &steps[2])?;
            assert!(matches!(
                call(client, Op::TestValue("day".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Text(ref s))) if s == "2026-12-06"
            ));
            // Subsequent accepted write commits and survives reopen.
            run_step(client, &steps[3])?;
            let after = client.checkpoint();
            assert_ne!(after, before);
            assert!(matches!(
                call(client, Op::Reopen(after.clone()))?,
                Answer::Url(_)
            ));
            assert_eq!(client.checkpoint(), after);
            assert!(matches!(
                call(client, Op::TestValue("day".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Text(ref s))) if s == "2000-01-01"
            ));
            assert!(matches!(
                call(client, Op::Reopen(before.clone()))?,
                Answer::Url(_)
            ));
            assert!(matches!(
                call(client, Op::TestValue("day".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Text(ref s))) if s == "2026-12-06"
            ));
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn expecting_a_refusal_does_not_consume_the_turn_record() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state n = 0.5
  state value = ""
  action refuse:
    value = range(n).join(",")
  view:
    column:
      button "Disabled" disabled=true press=refuse testId="disabled"
      button "Refuse" press=refuse testId="refuse"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "a dropped input has no refused turn":
  tap "disabled" expect refusal
  expect no failures

test "each refused turn is reported once, even across reload":
  tap "refuse" expect refusal
  expect no failures
  expect no failures
  tap "refuse" expect refusal
  reload
  tap "refuse" expect refusal
  expect no failures
  expect no failures
"#,
    )
    .unwrap();
    let result = exact_test(&dir.0, "app.test.contract");
    let rows = failures(&result);
    assert_eq!(rows.len(), 2, "{:?}", result.findings);
    assert!(rows[0].1.is_empty(), "{rows:?}");
    assert_eq!(rows[1].1.len(), 3, "{rows:?}");
    for (message, turn) in rows[1].1.iter().zip([1, 2, 1]) {
        assert!(
            message.starts_with(&format!("expected no failures, but turn {turn} ")),
            "{rows:?}"
        );
    }
}
