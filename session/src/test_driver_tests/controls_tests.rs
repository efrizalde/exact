use super::*;

#[test]
fn hostless_test_drives_select_range_dialog_modal_route_svg_role_and_app_ts() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.json"),
        r#"{"app":{"id":"dev.exact.wave9","name":"Wave 9"}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.ts"),
        r#"export function doubleVal(n: number): { doubled: number; label: string } {
  return { doubled: n * 2, label: "x2=" + (n * 2) };
}
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"routes nav:
  home "/" render=build
  detail "/detail" render=build

type Calc = {
  doubled: number,
  label: string,
}

component App:
  state city = "sf"
  state level = 2
  state cleared = false
  resource calc = doubleVal(level) as shape Calc else empty(doubled=0, label="empty")

  action setCity(v: string):
    city = v
  action setLevel(v: number):
    level = v
  action showConfirm:
    showModal("confirm")
  action doClear:
    cleared = true
  action openDetail:
    nav = push(nav, "detail")

  view:
    main:
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}`:
            svg viewBox="0 0 24 24" width=24 height=24 role="img" aria-label="Icon":
              circle cx=12 cy=12 r=8
            select value=city change=setCity aria-label="City" testId="city":
              option value="sf" "San Francisco"
              option value="ny" "New York"
            text city testId="city-out"
            input type="range" value=level min=0 max=10 input=setLevel aria-label="Level" testId="level"
            text calc.label testId="calc-out"
            button press=showConfirm testId="open-action-modal":
              text "Show"
            button commandfor="confirm" command="show-modal" testId="open-cmd-modal":
              text "Cmd Show"
            button press=openDetail disabled=(city != "ny") testId="go-detail":
              text "Detail"
            text (cleared ? "cleared" : "active") testId="cleared-out"
            dialog id="confirm" role="alertdialog" aria-label="Confirm":
              text "Confirm reset?"
              button commandfor="confirm" command="close" testId="cancel-clear":
                text "Cancel"
              button commandfor="confirm" command="close" press=doClear testId="confirm-clear":
                text "Confirm"
        else:
          column navigationKey=`${e.id}` navigationPresentation="modal":
            text "Detail sheet" testId="detail-out"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "drives select, range, app.ts, dialog, svg role=img, and modal route":
  at "/"
  expect text "city-out" == "sf"
  expect text "calc-out" == "x2=4"
  expect disabled "go-detail"
  type "city" "ny"
  expect enabled "go-detail"
  expect text "city-out" == "ny"
  type "level" "7"
  expect text "calc-out" == "x2=14"
  tap "open-action-modal"
  tap "open-cmd-modal"
  tap "confirm-clear"
  expect text "cleared-out" == "cleared"
  tap "go-detail"
  expect text "detail-out" == "Detail sheet"
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(
        outcome.findings.is_empty(),
        "select/range/dialog/svg/modal/app.ts test must pass under exact test: {:?}",
        outcome.findings
    );
    assert_eq!(outcome.text, "1 tests, 0 failed");
}

#[test]
fn hostless_test_suggests_near_match_testid_and_explains_missing_request_body() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.json"),
        r#"{"app":{"id":"dev.exact.r8-hints","name":"Hints"}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"type Item = {
  id: string,
}

source save(id: string) -> Item:
  url "http://127.0.0.1:43210/items/{id}"
  method "PATCH"
  body json

component App:
  mutation saved as shape Item
  action go:
    send saved = save("1")
  view:
    main:
      text "Hello" testId="Detail-name"
      button press=go testId="save-btn":
        text "Save"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "case typo suggests real testId":
  at "/"
  expect text "detail-name" == "Hello"

test "missing request body explains JSON body":
  at "/"
  tap "save-btn"
  expect request PATCH "http://127.0.0.1:43210/items/1"

test "wrong control state":
  expect disabled "save-btn"
test "missing control":
  expect enabled "absent"
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert_eq!(outcome.text, "4 tests, 4 failed");
    let rows = failures(&outcome);
    assert!(rows[2].1[0].contains("expected disabled"));
    assert!(rows[3].1[0].contains("no node has test ID"));
    assert!(
        outcome
            .findings
            .iter()
            .any(|f| f.message.contains(r#"(did you mean "Detail-name"?)"#)),
        "expected near-match testId hint: {:?}",
        outcome.findings
    );
    assert!(
        outcome.findings.iter().any(|f| f
            .message
            .contains("request carried a JSON body; include the expected body after the URL")),
        "expected request body hint: {:?}",
        outcome.findings
    );
}
