use super::*;

#[test]
fn seeded_stored_settings_precede_initializers_and_reload_keeps_edits() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state draft = "" persist
  state tags: string[1] = [] persist
  state initial = draft
  state edits = 0
  action edit(value: string):
    draft = value
    edits = edits + 1
  view:
    column testId="root":
      input value=draft input=edit aria-label="Note" testId="note"

test "previous account":
  stored draft "old note"
  stored tags ["work"]
  expect state initial == "old note"
  expect state tags == ["work"]
test "restore before initialization":
  stored draft "unfinished"
  expect state initial == "unfinished"
  expect state tags == []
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
  expect state draft == ""
  reload
  expect state draft == ""
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.contract");
    assert_eq!(out.text, "3 tests, 0 failed", "{:?}", out.findings);
}

#[test]
fn seeded_invalid_settings_fail_before_open_instead_of_taking_the_default() {
    let dir = Dir::fresh().unwrap();
    let limit = exact_plan_observe::PERSIST_LIMIT;
    let full = "ø".repeat((limit - 2) / 2);
    let source = format!(
        r#"component App:
  state draft = "" persist
  state tags: string[1] = [] persist
  state edits = 0
  view:
    text draft

test "unknown":
  stored typo "hello"
test "transient":
  stored edits 1
test "wrong type":
  stored draft false
test "too many":
  stored tags ["a", "b"]
test "one byte over":
  stored draft "{full}x"
test "at the limit":
  stored draft "{full}"
  expect state draft == "{full}"
"#
    );
    std::fs::write(dir.0.join("app.contract"), source).unwrap();
    let out = exact_test(&dir.0, "app.contract");
    assert_eq!(out.text, "6 tests, 5 failed", "{:?}", out.findings);
    let rows = failures(&out);
    let bound = format!("{limit} bytes");
    for (i, reason) in ["persist", "persist", "string", "maximum 1", &bound]
        .iter()
        .enumerate()
    {
        let error = &rows[i].1[0];
        assert!(
            error.contains("stored") && error.contains(reason),
            "{error}"
        );
        assert!(out.result["tests"][i]["checkpoint"].is_null());
    }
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
        (app, app),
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
fn seeded_collection_launch_checks_the_clock_and_refuses_stored_settings() {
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
type Media = { prefersReducedMotion: bool }
component App:
  state draft = "" persist
  resource media = exactViewport() as shape Media
  resource wall = exactTime() as shape Clock
  view:
    column:
      text `${wall.epochAtZero} ${wall.utcOffset} ${wall.timeZone}` testId="clock"
      text (media.prefersReducedMotion ? "Still" : "Moving") testId="motion"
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
  prefer prefers-reduced-motion reduce
  expect text "motion" == "Still"
  prefer prefers-reduced-motion no-preference
  expect text "motion" == "Moving"
  expect text "clock" == "1000 540 Asia/Tokyo"
test "collection setting":
  stored draft "old note"
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.test.contract");
    assert_eq!(out.text, "4 tests, 3 failed", "{:?}", out.findings);
    let rows = failures(&out);
    assert!(rows[0].1[0].contains("unknown time zone"));
    assert!(rows[1].1[0].contains("invalid test epoch"));
    assert!(rows[2].1.is_empty());
    let error = &rows[3].1[0];
    assert!(
        error.contains("stored") && error.contains("collection"),
        "{error}"
    );
}

#[test]
fn seeded_preferences_reach_the_first_view_and_follow_the_test_through_reload() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"type Media = { prefersReducedMotion: bool, prefersColorScheme: string, width: number, keyboardHeight: number }
type Page = { visibilityState: string, hasFocus: bool, persisted: bool, restores: number }
component App:
  resource media = exactViewport() as shape Media
  resource page = exactPage() as shape Page
  view:
    column:
      text `${media.prefersReducedMotion} ${media.prefersColorScheme} ${media.width} ${media.keyboardHeight}` testId="media"
      text `${page.visibilityState} ${page.hasFocus} ${page.persisted} ${page.restores}` testId="page"
      view width="1rem" testId="unit"
      AtLaunch(reduced=media.prefersReducedMotion)
component AtLaunch(reduced: bool):
  state initial = reduced
  view:
    text (initial ? "Still" : "Moving") testId="launch"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"prefer prefers-color-scheme dark

test "motion and text size":
  prefer prefers-reduced-motion reduce
  prefer root-font-size "53px"
  size 320x500
  expect text "launch" == "Still"
  expect text "media" == "true dark 320 0"
  expect layout "unit" width == 53
  reload
  expect text "media" == "true dark 320 0"
  resize 480x600
  expect layout "unit" width == 53
  keyboard height 110
  prefer prefers-reduced-motion no-preference
  prefer root-font-size "24"
  expect text "launch" == "Still"
  expect text "media" == "false dark 480 110"
  expect layout "unit" width == 24
  reload
  expect text "launch" == "Moving"
  expect text "media" == "false dark 480 0"
  expect layout "unit" width == 24

test "hidden at launch":
  prefer visibility-state hidden
  prefer prefers-color-scheme light
  expect text "media" == "false light 390 0"
  expect layout "unit" width == 17
  expect text "page" == "hidden false false 0"
  prefer visibility-state visible
  expect text "page" == "visible true false 0"
  prefer visibility-state hidden
  reload
  expect text "page" == "hidden false false 0"

test "fresh page":
  expect text "page" == "visible true false 0"
test "invalid value":
  prefer prefers-reduced-motion sometimes
test "invalid unit":
  prefer root-font-size "12pxpx"
test "invalid font":
  prefer root-font-size "NaN"
test "unknown name":
  expect layout "unit" width == 17
  prefer unknown banana
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.test.contract");
    assert_eq!(out.text, "7 tests, 4 failed", "{:?}", out.findings);
    let rows = failures(&out);
    for (row, word) in rows[3..]
        .iter()
        .zip(["sometimes", "12pxpx", "NaN", "unknown"])
    {
        assert!(row.1[0].contains(word), "{row:?}");
    }
}
