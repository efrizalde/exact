use super::*;
use exact_engine_api::Engine;

const PICKER: &str = r#"component App:
  state value = ""
  action pick:
    value = "chosen"
  view:
    column:
      button popovertarget="picker" testId="choose":
        text "Choose"
      column id="picker" popover="auto" role="menu":
        button press=pick popovertarget="picker" popovertargetaction="hide" testId="choice":
          text "Item"
"#;

fn check(app: &str, test: &str) {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), app).unwrap();
    std::fs::write(dir.0.join("app.test.contract"), test).unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert_eq!(outcome.text, "1 tests, 0 failed", "{:?}", outcome.findings);
}

#[test]
fn an_authored_tap_opens_a_menu_and_delivers_the_choice() {
    check(
        PICKER,
        r#"test "choose"
  tap "choose"
  tap "choice"
  expect state value == "chosen"
"#,
    );
}

#[test]
fn a_commandfor_menu_keeps_its_choice_pressable() {
    let app = PICKER.replacen(
        r#"popovertarget="picker" testId="choose""#,
        r#"commandfor="picker" command="show-popover" testId="choose""#,
        1,
    );
    check(
        &app,
        r#"test "choose from a command menu":
  tap "choice"
  expect state value == "chosen"
"#,
    );
}

#[test]
fn grouped_radio_items_keep_their_actions_across_menu_opens() {
    check(
        r#"component App:
  state value = ""
  action pick(name: string):
    value = name
  view:
    column:
      button "Sort" popovertarget="order" testId="sort"
      column id="order" popover="auto" role="menu":
        column role="group" aria-label="Order":
          button "Name" role="menuitemradio" aria-checked=(value == "name") press=pick("name") popovertarget="order" popovertargetaction="hide" testId="name"
          hr
          button "Date" role="menuitemradio" aria-checked=(value == "date") press=pick("date") popovertarget="order" popovertargetaction="hide" testId="date"
"#,
        r#"test "sort":
  tap "sort"
  tap "date"
  expect state value == "date"
  tap "sort"
  tap "name"
  expect state value == "name"
"#,
    );
}

fn press(engine: &mut exact_core_engine::CoreEngine, id: &str) -> Verdict {
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find { test_id: id.into() }) else {
        panic!("missing {id}");
    };
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    engine.run()
}

#[test]
fn auto_menu_triggers_require_a_live_target_and_an_interactive_button() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state mounted = true
  state count = 0
  action countPress:
    count = count + 1
  action flip:
    mounted = !mounted
  view:
    column:
      button "Show" press=countPress popovertarget="menu" popovertargetaction="show" testId="show"
      button "Remove" press=flip testId="flip"
      button "Disabled" disabled=true popovertarget="menu" testId="disabled"
      column inert=true:
        button "Inert" popovertarget="menu" testId="inert"
      button "Dialog" commandfor="confirm" command="show-modal" testId="dialog"
      dialog id="confirm" aria-label="Confirm":
        button "Close" commandfor="confirm" command="close" testId="close"
      button "Missing" popovertarget="missing" testId="missing"
      button "Only" popovertarget="menu" testId="only"
      button "Plain" popovertarget="plain" testId="plain"
      column id="plain" role="menu"
      button "Manual" popovertarget="manual" testId="manual"
      column id="manual" popover="manual" role="menu"
      button "Other" popovertarget="other" testId="other"
      column id="other" popover="auto"
      if mounted:
        column id="menu" role="menu" popover="auto":
          button "Item" press=countPress testId="item"
"#,
    )
    .unwrap();
    let mut engine = CompileMode::Authored.engine(&dir.0).unwrap();
    engine.open("/").unwrap();
    use Verdict::{Accepted, CommitRefused, Dropped};
    for (id, want) in [
        ("missing", CommitRefused),
        ("plain", CommitRefused),
        ("manual", CommitRefused),
        ("other", CommitRefused),
        ("disabled", Dropped),
        ("inert", Dropped),
        ("dialog", Accepted),
        ("show", Dropped),
        ("close", Accepted),
        ("item", Dropped),
        ("show", Accepted),
        ("item", Accepted),
        ("flip", Accepted),
        ("only", CommitRefused),
        ("show", Accepted),
        ("flip", Accepted),
        ("item", Dropped),
    ] {
        assert_eq!(press(&mut engine, id), want, "{id}");
    }
    assert_eq!(engine.state(&["count".into()]).unwrap(), ["3"]);
}

#[test]
fn menu_visibility_follows_committed_presses_and_replays_at_a_checkpoint() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state n = 0.5
  state value = ""
  action pick:
    value = "chosen"
  action refuse:
    value = range(n).join(",")
  view:
    column:
      button "Toggle" popovertarget="menu" testId="toggle"
      button "Switch" popovertarget="menu" popovertargetaction="toggle" testId="switch"
      button "Show" popovertarget="menu" popovertargetaction="show" testId="show"
      button "Hide" popovertarget="menu" popovertargetaction="hide" testId="hide"
      column id="menu" popover="auto" role="menu":
        button "Refuse" press=refuse popovertarget="menu" popovertargetaction="hide" testId="refuse"
        button "Choose" press=pick popovertarget="menu" popovertargetaction="hide" testId="pick"
"#,
    )
    .unwrap();
    let mode = CompileMode::Authored;
    let test = parse(&dir.0, "test \"start\":\n  tap \"toggle\"\n", mode).unwrap();
    run(
        &dir.0,
        crate::built_carrier(),
        &test[0],
        mode,
        |client, result| {
            assert!(result.failures.is_empty(), "{result:?}");
            let press = |id: &str, want| {
                let node = find(client, id).unwrap().unwrap();
                let answer = call(client, Op::Input(Event::Press { node })).unwrap();
                assert!(
                    matches!(answer, Answer::Verdict(v) if v == want),
                    "{id}: {answer:?}"
                );
            };
            use Verdict::{Accepted, CommitRefused, Dropped};
            let opened = client.checkpoint();
            press("refuse", CommitRefused);
            assert_eq!(client.checkpoint(), opened);
            press("pick", Accepted);
            press("pick", Dropped);
            assert!(matches!(call(client, Op::Reopen(opened))?, Answer::Url(_)));
            press("pick", Accepted);
            press("toggle", Accepted);
            press("toggle", Accepted);
            press("pick", Dropped);
            press("switch", Accepted);
            press("pick", Accepted);
            press("show", Accepted);
            press("show", Accepted);
            press("pick", Accepted);
            press("show", Accepted);
            press("hide", Accepted);
            press("hide", Accepted);
            press("pick", Dropped);
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn a_mounted_context_invoker_keeps_its_menu_items_pressable() {
    check(
        r#"component App:
  state value = ""
  action aim:
    value = "aimed"
  action remove:
    value = "removed"
  view:
    column:
      text "Row" contextmenu=aim contextPopover="row-menu"
      column id="row-menu" popover="auto" role="menu":
        button "Remove" press=remove popovertarget="row-menu" popovertargetaction="hide" testId="remove"
"#,
        r#"test "remove a row":
  tap "remove"
  expect state value == "removed"
"#,
    );
}

#[test]
fn ordinary_handlers_run_when_the_popover_target_is_not_an_auto_menu() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state on = false
  state log = ""
  action record(tag: string):
    log = log + tag
  view:
    column:
      button "Tip" press=record("t") popovertarget="tip" testId="tip"
      column id="tip" popover="auto"
      button "Empty" press=record("e") popovertarget="" testId="empty"
      button "Bound" press=record("b") popovertarget=(on ? "m" : "") testId="bound"
      button "Missing" press=record("m") popovertarget="missing" testId="missing"
      button "Alert" press=record("a") popovertarget="alert" testId="alert"
      column id="alert" role="alertdialog" popover="manual" aria-label="Alert":
        button "Confirm" press=record("c") popovertarget="alert" popovertargetaction="hide" testId="confirm"
      column id="m" role="menu" popover="auto"
"#,
    )
    .unwrap();
    let mut engine = CompileMode::Authored.engine(&dir.0).unwrap();
    engine.open("/").unwrap();
    let results =
        ["tip", "empty", "bound", "missing", "alert", "confirm"].map(|id| press(&mut engine, id));
    assert_eq!(results, [Verdict::Accepted; 6]);
    assert_eq!(engine.state(&["log".into()]).unwrap(), [r#""tebmac""#]);
}

#[test]
fn a_context_invoker_only_exempts_its_own_menu_while_mounted() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state active = true
  action remove:
    active = false
  view:
    column:
      if active:
        text "Row" contextPopover="first"
      button "First" popovertarget="first" testId="first"
      column id="first" popover="auto" role="menu":
        button "Remove" press=remove testId="remove"
      button "Second" popovertarget="second" testId="second"
      column id="second" popover="auto" role="menu":
        button "Pick" press=remove testId="pick"
"#,
    )
    .unwrap();
    let mut engine = CompileMode::Authored.engine(&dir.0).unwrap();
    engine.open("/").unwrap();
    use Verdict::{Accepted, Dropped};
    for (id, want) in [
        ("pick", Dropped),
        ("remove", Accepted),
        ("remove", Dropped),
        ("first", Accepted),
        ("second", Accepted),
        ("remove", Dropped),
        ("pick", Accepted),
    ] {
        assert_eq!(press(&mut engine, id), want, "{id}");
    }
}

const CONTEXT: &str = r#"component App:
  state aimed = ""
  state picked = ""
  action aim(key: string):
    aimed = key
  action pick:
    picked = aimed
  action wrong:
    picked = "press"
  view:
    main:
      button "Lake" press=wrong contextmenu=aim("lake") contextPopover="lake-menu" testId="lake"
      button "Hill" press=wrong contextmenu=aim("hill") contextPopover="hill-menu" testId="hill"
      column id="lake-menu" role="menu" popover="auto":
        button "Favorite" press=pick popovertarget="lake-menu" popovertargetaction="hide" testId="lake-pick"
      column id="hill-menu" role="menu" popover="auto":
        button "Favorite" press=pick popovertarget="hill-menu" popovertargetaction="hide" testId="hill-pick"
"#;

#[test]
fn a_context_gesture_selects_the_rows_menu_without_pressing_the_row() {
    check(
        CONTEXT,
        r#"test "choose the right row"
  tap "hill" contextmenu
  expect state aimed == "hill"
  expect state picked == ""
  tap "Favorite"
  expect state picked == "hill"
  tap "lake" contextmenu
  tap "Favorite"
  expect state picked == "lake"
  tap "hill"
  expect state picked == "press"
"#,
    );
}

#[test]
fn a_context_menu_replays_its_target_and_dismisses_on_choice() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), CONTEXT).unwrap();
    let mode = CompileMode::Authored;
    let test = parse(&dir.0, "test \"menu\"\n  tap \"hill\" contextmenu\n", mode).unwrap();
    run(
        &dir.0,
        crate::built_carrier(),
        &test[0],
        mode,
        |client, result| {
            assert!(result.failures.is_empty(), "{result:?}");
            let opened = client.checkpoint();
            let tap = |target: &str, want| {
                let node = find(client, target).unwrap().unwrap();
                let answer = call(client, Op::Input(Event::Press { node })).unwrap();
                assert!(
                    matches!(answer, Answer::Verdict(v) if v == want),
                    "{target}: {answer:?}"
                );
            };
            for _ in 0..2 {
                let Answer::Record(turns) = call(client, Op::Record(Range::Since(None)))? else {
                    panic!("missing journal")
                };
                assert!(turns
                    .iter()
                    .any(|t| t.input.to_string() == "contextmenu hill"
                        && t.handler.to_string().contains("aim")));
                tap("lake-pick", Verdict::Dropped);
                tap("hill-pick", Verdict::Accepted);
                tap("hill-pick", Verdict::Dropped);
                assert!(matches!(
                    call(client, Op::Reopen(opened.clone()))?,
                    Answer::Url(_)
                ));
            }
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn a_context_gesture_needs_a_reachable_invoker_and_an_unambiguous_menu() {
    let dir = Dir::fresh().unwrap();
    for (modifier, want) in [
        ("disabled=true", Verdict::Dropped),
        ("display=\"none\"", Verdict::Dropped),
        ("inert=true", Verdict::Dropped),
        ("", Verdict::AppRefused),
    ] {
        let mut source =
            CONTEXT.replace(r#"testId="hill""#, &format!("testId=\"hill\" {modifier}"));
        if modifier.is_empty() {
            source = source.replace("hill-menu", "lake-menu");
        }
        std::fs::write(dir.0.join("app.contract"), source).unwrap();
        let mut engine = CompileMode::Authored.engine(&dir.0).unwrap();
        engine.open("/").unwrap();
        let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
            test_id: "hill".into(),
        }) else {
            panic!("missing invoker")
        };
        assert_eq!(engine.post(Event::ContextMenu { node }), Verdict::Queued);
        assert_eq!(engine.run(), want, "{modifier}");
    }
}
