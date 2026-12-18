use super::*;

#[test]
fn select_detects_unauthored_and_authored_tablists() {
    let compiled = contract::compile(
        r#"component App:
  state key = ""
  action remember(value: string):
    key = value
  view:
    column:
      row role="tablist":
        button role="tab" keyup=remember:
          text key
      row role="tablist":
        button role="tab":
          text "Two"
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    let selection = select(&plan);
    assert!(selection.enabled);
    assert_eq!(selection.authored, BTreeSet::from([1]));
}
