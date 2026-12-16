use super::*;

#[test]
fn reload_restores_only_committed_settings_in_the_same_test() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state draft = "" persist
  state initial = draft
  state edits = 0
  action edit(value: string):
    draft = value
    edits = edits + 1
  view:
    column testId="root":
      input value=draft input=edit aria-label="Note" testId="note"

test "restore before initialization":
  type "note" "tea"
  expect state edits == 1
  resize 320x500
  reload
  expect layout "root" width == 320
  expect state initial == "tea"
  expect state edits == 0
  type "note" "coffee"
  reload
  expect state draft == "coffee"
test "fresh install":
  reload
  expect state draft == ""
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.contract");
    assert_eq!(out.text, "2 tests, 0 failed", "{:?}", out.findings);
}

pub(super) fn single_test_reload(app: &Path, items: &str, build: crate::cli::AppBuilder) {
    let mode = CompileMode::Authored;
    std::fs::write(app.join("items.ts"), items).unwrap();
    let reload = r#"test "reload reuses bytecode with fresh state"
  clock settle
  expect text "status" == "Hill 1"
  reload
  clock settle
  expect text "status" == "Hill 1"
"#;
    std::fs::write(app.join("app.test.contract"), reload).unwrap();
    let tests = parse(app, reload, mode).unwrap();
    let uncached = crate::startup::SuitePlan::new(false, Some(build));
    let error = run_case(
        app,
        crate::built_carrier(),
        &tests[0],
        mode,
        Some(&uncached),
        |_, _| Ok(()),
    )
    .unwrap_err();
    assert!(error.contains("missing items.ts"), "{error}");

    std::fs::write(app.join("items.ts"), items).unwrap();
    let out = crate::cli::test_with_builder(&request(app, "app.test.contract"), build);
    assert_eq!(out.text, "1 tests, 0 failed", "{:?}", out.findings);
}
