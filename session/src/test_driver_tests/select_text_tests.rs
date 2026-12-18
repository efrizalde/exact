use super::*;

#[test]
fn hostless_test_reads_select_bound_value_without_option_labels() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state country = "CA"
  state note = ""
  action choose(next: string):
    country = next
  action setNote(next: string):
    note = next
  view:
    column:
      column testId="card":
        text "Region "
        select value=country change=choose aria-label="Country" testId="country":
          option (country == "CA" ? "Canada (current)" : "Canada") value="CA"
          option "France" value="FR"
        text " Done"
      select value=note change=setNote aria-label="Empty" testId="empty":
        option "None" value=""
        option "One" value="1"
      column testId="unbound-card":
        text "Region "
        select aria-label="Unbound" testId="unbound":
          option "Alpha" value="a"
          option "Beta" value="b"
        text "Done"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "selection":
  expect text "country" == "CA"
  expect text "empty" == ""
  expect text "unbound" == ""
  expect text "card" == "Region CA Done"
  expect text "unbound-card" == "Region Done"
  type "country" "FR"
  expect state country == "FR"
  expect text "country" == "FR"
  expect text "card" == "Region FR Done"
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(
        outcome.findings.is_empty(),
        "select expect text must read the bound value without option labels: {:?}",
        outcome.findings
    );
    assert_eq!(outcome.text, "1 tests, 0 failed");

    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "mismatched selection":
  expect text "country" == "FR"
"#,
    )
    .unwrap();
    let failed = exact_test(&dir.0, "app.test.contract");
    assert_eq!(failed.text, "1 tests, 1 failed", "{:?}", failed.findings);
    assert_eq!(failed.findings.len(), 1, "{:?}", failed.findings);
    assert!(
        failed.findings[0]
            .message
            .contains(r#"expected text "country" to be "FR", got Some("CA")"#),
        "unexpected finding: {:?}",
        failed.findings[0]
    );
}
