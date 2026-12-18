use super::*;

/// A control an authored test presses by its label and checks by state.
const OPENED: &str = r#"component App:
  state opened = false
  action open:
    opened = true
  view:
    button "View" press=open aria-label="Open Photo" testId="photo-1"
"#;

/// One control with a label that differs from its text and its test ID.
const PHOTO: &str = r#"component App:
  state log = ""
  action open:
    log = log + "open "
  view:
    button "View" press=open aria-label="Open Photo" testId="photo-1"
"#;

/// Controls named by their text alone, written on the button and as its child.
const TEXTS: &str = r#"component App:
  state log = ""
  action open:
    log = log + "open "
  action close:
    log = log + "close "
  view:
    column:
      button "Open" press=open
      button press=close:
        text "Close"
"#;

/// The first control's test ID is the second control's name.
const CONFLICT: &str = r#"component App:
  state log = ""
  action first:
    log = log + "first "
  action second:
    log = log + "second "
  view:
    column:
      button "First" press=first testId="Second"
      button "Second" press=second testId="other"
"#;

/// Two live controls share a name, by text and by label.
const TWINS: &str = r#"component App:
  state log = ""
  action first:
    log = log + "first "
  action second:
    log = log + "second "
  view:
    column:
      button "Save" press=first
      button "Keep" press=second aria-label="Save"
"#;

/// A live `Save` beside an inert one and one that `More` mounts; `Hidden` is only inert,
/// and `Later` is unmounted before `More`.
const INERT: &str = r#"component App:
  state log = ""
  state more = false
  action reveal:
    more = true
  action live:
    log = log + "live "
  action covered:
    log = log + "covered "
  action later:
    log = log + "later "
  view:
    column:
      button "Save" press=live
      button "More" press=reveal
      column inert=true:
        button "Save" press=covered
        button "Hidden" press=covered
      if more:
        button "Save" press=later
        button "Later" press=later
"#;

/// A disabled control with a name no other control has.
const DISABLED: &str = r#"component App:
  state log = ""
  action archive:
    log = log + "archive "
  view:
    button "Archive" press=archive disabled=true testId="old-items"
"#;

/// A shown `Save` beside two that `display="none"` hides, on the control and above it;
/// `Gone` and `Under` are only hidden.
const HIDDEN: &str = r#"component App:
  state log = ""
  action shown:
    log = log + "shown "
  action hidden:
    log = log + "hidden "
  view:
    column:
      button "Save" press=shown
      button "Save" press=hidden display="none"
      button "Gone" press=hidden display="none"
      column display="none":
        button "Save" press=hidden
        button "Under" press=hidden
"#;

/// A `Save` on the page, one in a modal dialog and one in an auto menu.
const SURFACES: &str = r#"component App:
  state log = ""
  action page:
    log = log + "page "
  action dialog:
    log = log + "dialog "
  action item:
    log = log + "item "
  view:
    column:
      button "Save" press=page
      button "Edit" commandfor="confirm" command="show-modal"
      dialog id="confirm" aria-label="Confirm":
        button "Save" press=dialog
        button "Done" commandfor="confirm" command="close"
      button "More" popovertarget="actions"
      column id="actions" popover="auto" role="menu":
        button "Save" press=item popovertarget="actions" popovertargetaction="hide"
        button "Share" press=item popovertarget="actions" popovertargetaction="hide"
"#;

/// Boxes a written role makes controls, named by a label and by their text.
const ROLES: &str = r#"component App:
  state log = ""
  action card:
    log = log + "card "
  action line:
    log = log + "line "
  view:
    column:
      column role="button" press=card aria-label="Card":
        text "Details"
      row role="button" press=line:
        text "Line"
"#;

/// Run `steps` as one test of `app`: the test's failures and the app's `log` after it.
fn tapped(app: &str, steps: &str) -> (Vec<String>, String) {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), app).unwrap();
    let mode = CompileMode::Authored;
    let script = format!("test \"tap\"\n{steps}");
    let test = parse(&dir.0, &script, mode).unwrap().remove(0);
    let ran = run(
        &dir.0,
        crate::built_carrier(),
        &test,
        mode,
        |client, result| {
            assert!(result.assertions.is_empty(), "{result:?}");
            match call(client, Op::TestValue("log".into()))? {
                Answer::TestValue(Ok(crate::api::TestValue::Text(log))) => {
                    Ok((result.failures, log))
                }
                other => Err(format!("the session did not read the log: {other:?}")),
            }
        },
    );
    ran.unwrap().0
}

/// The same, where every step must pass.
fn pressed(app: &str, steps: &str) -> String {
    let (failures, log) = tapped(app, steps);
    assert!(failures.is_empty(), "{failures:?}");
    log
}

#[test]
fn a_tap_presses_the_control_its_label_names() {
    assert_eq!(pressed(PHOTO, "  tap \"Open Photo\"\n"), "open ");
    // The label is the name, so the text under it names no control.
    let (failures, log) = tapped(PHOTO, "  tap \"View\"\n");
    assert_eq!(failures, ["the Contract test found no control \"View\""]);
    assert_eq!(log, "");
}

#[test]
fn a_tap_by_label_passes_an_authored_test() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), OPENED).unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        "test \"press by accessible name\"\n  tap \"Open Photo\"\n  expect state opened == true\n",
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(outcome.findings.is_empty(), "{:?}", outcome.findings);
    assert_eq!(outcome.text, "1 tests, 0 failed");
}

#[test]
fn a_tap_presses_the_control_its_text_names() {
    let steps = "  tap \"Open\"\n  tap \"Close\"\n  tap \"Open\"\n";
    assert_eq!(pressed(TEXTS, steps), "open close open ");
}

#[test]
fn a_test_id_is_pressed_before_a_control_of_that_name() {
    assert_eq!(pressed(CONFLICT, "  tap \"Second\"\n"), "first ");
    // The second control still has its own test ID and the name no test ID takes.
    assert_eq!(pressed(CONFLICT, "  tap \"other\"\n"), "second ");
    assert_eq!(pressed(CONFLICT, "  tap \"First\"\n"), "first ");
}

#[test]
fn a_name_two_controls_share_is_refused_and_presses_neither() {
    let (failures, log) = tapped(TWINS, "  tap \"Save\"\n");
    assert_eq!(
        failures,
        ["the Contract test found 2 controls named \"Save\"; give the one to press a testId"]
    );
    assert_eq!(log, "");
}

#[test]
fn an_inert_or_unmounted_control_does_not_share_a_name() {
    assert_eq!(pressed(INERT, "  tap \"Save\"\n"), "live ");
    for name in ["Hidden", "Later"] {
        let (failures, log) = tapped(INERT, &format!("  tap \"{name}\"\n"));
        let refusal = format!("the Contract test found no control \"{name}\"");
        assert_eq!(failures, [refusal], "{name}");
        assert_eq!(log, "", "{name}");
    }
    // Mounted, the third `Save` shares the name and `Later` is a control.
    let later = "  tap \"More\"\n  tap \"Later\"\n";
    assert_eq!(pressed(INERT, later), "later ");
    let (failures, log) = tapped(INERT, "  tap \"More\"\n  tap \"Save\"\n");
    assert_eq!(
        failures,
        ["the Contract test found 2 controls named \"Save\"; give the one to press a testId"]
    );
    assert_eq!(log, "");
}

#[test]
fn a_disabled_control_found_by_name_is_refused_as_by_test_id() {
    let by_id = tapped(DISABLED, "  tap \"old-items\"\n");
    let by_name = tapped(DISABLED, "  tap \"Archive\"\n");
    assert_eq!(by_id.0, ["the Contract test's Tap was refused"]);
    assert_eq!(by_name, by_id);
    assert_eq!(by_name.1, "");
}

/// The failure of a tap on a name no control a person can press has.
fn missing(name: &str) -> [String; 1] {
    [format!("the Contract test found no control \"{name}\"")]
}

#[test]
fn a_control_display_none_hides_does_not_share_a_name() {
    assert_eq!(pressed(HIDDEN, "  tap \"Save\"\n"), "shown ");
    for name in ["Gone", "Under"] {
        let (failures, log) = tapped(HIDDEN, &format!("  tap \"{name}\"\n"));
        assert_eq!(failures, missing(name), "{name}");
        assert_eq!(log, "", "{name}");
    }
}

#[test]
fn a_name_is_read_on_the_dialog_and_menu_a_person_sees() {
    // Closed, the dialog and the menu hold no control.
    assert_eq!(pressed(SURFACES, "  tap \"Save\"\n"), "page ");
    for name in ["Done", "Share"] {
        let (failures, log) = tapped(SURFACES, &format!("  tap \"{name}\"\n"));
        assert_eq!(failures, missing(name), "{name}");
        assert_eq!(log, "", "{name}");
    }
    // The open dialog has its own `Save` and keeps the page's controls from the press.
    let (failures, log) = tapped(SURFACES, "  tap \"Edit\"\n  tap \"Save\"\n  tap \"More\"\n");
    assert_eq!(failures, missing("More"));
    assert_eq!(log, "dialog ");
    let closed = "  tap \"Edit\"\n  tap \"Done\"\n  tap \"Save\"\n";
    assert_eq!(pressed(SURFACES, closed), "page ");
    // The open menu has its items, and does not cover the page.
    let chosen = "  tap \"More\"\n  tap \"Share\"\n  tap \"Save\"\n";
    assert_eq!(pressed(SURFACES, chosen), "item page ");
    let (failures, log) = tapped(SURFACES, "  tap \"More\"\n  tap \"Save\"\n");
    assert_eq!(
        failures,
        ["the Contract test found 2 controls named \"Save\"; give the one to press a testId"]
    );
    assert_eq!(log, "");
}

#[test]
fn a_dialog_button_runs_its_press_before_its_command() {
    let app = r#"component App:
  state log = ""
  state n = 0.5
  action ask:
    showModal("confirm")
  action refuse:
    log = range(n).join(",")
  action record(event: string):
    log = log + event
  action stay:
    log = log + "stay "
    preventDefault()
  action reopen:
    log = log + "reopen "
    close("confirm")
    showModal("confirm")
  view:
    column:
      button "Ask" press=ask
      button "Open" press=record("open ") commandfor="confirm" command="show-modal"
      dialog id="confirm" aria-label="Sure?" cancel=record("cancel ") close=record("close "):
        button "Yes" press=record("yes ") commandfor="confirm" command="close" testId="yes"
        button "Stay" press=stay commandfor="confirm" command="close"
        button "Refuse" press=refuse commandfor="confirm" command="close"
        button "Reopen" press=reopen commandfor="confirm" command="close"
        button "Leave" press=record("leave ") commandfor="confirm" command="request-close"
"#;
    let steps = r#"  tap "Ask"
  tap "yes"
  tap "Ask"
  tap "Stay"
  tap "Refuse" expect refusal
  tap "Reopen"
  tap "Leave"
  tap "Open"
  tap "Yes"
"#;
    assert_eq!(
        pressed(app, steps),
        "yes close stay reopen leave cancel close open yes close "
    );
}

#[test]
fn a_tap_presses_a_box_its_role_makes_a_control() {
    let steps = "  tap \"Card\"\n  tap \"Line\"\n";
    assert_eq!(pressed(ROLES, steps), "card line ");
}
