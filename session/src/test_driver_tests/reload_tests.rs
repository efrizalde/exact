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

#[test]
fn seeded_launch_time_survives_reload_and_resolves_each_tests_zone_at_its_instant() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"type Clock = { epochAtZero: number, utcOffset: number, timeZone: string }
component App:
  resource wall = exactTime() as shape Clock
  view:
    text `${wall.epochAtZero} ${wall.utcOffset} ${wall.timeZone}` testId="clock"

test "winter":
  epoch "2026-12-06T15:00:00Z"
  time-zone "America/St_Johns"
  expect text "clock" == "1796569200000 -210 America/St_Johns"
  reload
  expect text "clock" == "1796569200000 -210 America/St_Johns"
test "summer":
  time-zone "America/St_Johns"
  epoch 1782864000000
  expect text "clock" == "1782864000000 -150 America/St_Johns"
test "default zone":
  epoch "2026-07-01"
  expect text "clock" == "1782864000000 0 UTC"
test "default instant":
  time-zone "Asia/Kolkata"
  expect text "clock" == "0 330 Asia/Kolkata"
test "unconfigured":
  expect text "clock" == "0 0 UTC"
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.contract");
    assert_eq!(out.text, "5 tests, 0 failed", "{:?}", out.findings);
}

#[test]
fn seeded_collection_launch_checks_the_clock_before_opening_the_app() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.json"),
        r#"{"app":{"id":"dev.exact.clock","name":"Clock"}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"type Note = { id: string }
collection notes: Note key id origin:
  order (id)
type Clock = { epochAtZero: number, utcOffset: number, timeZone: string }
component App:
  resource wall = exactTime() as shape Clock
  view:
    column:
      text `${wall.epochAtZero} ${wall.utcOffset} ${wall.timeZone}` testId="clock"
      list virtualized=true height=200 estimated-item-height=40:
        for note in notes:
          text note.id
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "unknown zone":
  time-zone "Invalid/City"
test "invalid date":
  epoch "2026-02-30"
test "fixed offset":
  epoch "1970-01-01T01:00:01+01:00"
  time-zone "Asia/Tokyo"
  expect text "clock" == "1000 540 Asia/Tokyo"
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.test.contract");
    assert_eq!(out.text, "3 tests, 2 failed", "{:?}", out.findings);
    let rows = failures(&out);
    assert!(rows[0].1[0].contains("unknown time zone"));
    assert!(rows[1].1[0].contains("invalid test epoch"));
    assert!(rows[2].1.is_empty());
}
