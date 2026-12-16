use super::*;

#[test]
fn hostless_back_dispatches_active_navigation_back_guard_with_display_none() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"routes nav:
  home "/":
    entry "/entry"
  notfound

component App:
  state saved = false
  action edit:
    nav = push(nav, "/entry")
  action close:
    saved = true
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back":
      if top(nav).name == "home":
        button "Edit" press=edit testId="edit"
      else:
        button "Back" id="back" press=close display="none"
        text "Editing"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "Back dispatches the active page guard":
  tap "edit"
  back
  expect state saved == true
  expect tree has "edit"
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(outcome.findings.is_empty(), "{:?}", outcome.findings);
    assert_eq!(outcome.text, "1 tests, 0 failed");
}

#[test]
fn hostless_back_guards_nested_routes_and_skips_inactive_tabs() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"routes nav:
  tab home "/":
    entry "/entry":
      preview "/entry/preview"
  tab settings "/settings"
  notfound

component App:
  state dirty = false
  state prompted = 0
  action openEntry:
    nav = push(nav, "/entry")
  action openPreview:
    nav = push(nav, "/entry/preview")
  action markDirty:
    dirty = true
  action leave:
    if dirty:
      prompted = prompted + 1
    else:
      nav = back(nav)
  action pickSettings:
    nav = select(nav, "settings")
  action pickHome:
    nav = select(nav, "home")
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back":
      button "Home" press=pickHome testId="home-tab"
      button "Settings" press=pickSettings testId="settings-tab"
      for tab in nav.tabs key=tab.name:
        for entry in tab.stack key=entry.id:
          column navigationKey=`${entry.id}`:
            if entry.name == "home":
              button "Edit" press=openEntry testId="open-entry"
            if entry.name == "entry":
              button "Back" id="back" press=leave display="none"
              button "Dirty" press=markDirty testId="dirty"
              button "Preview" press=openPreview testId="preview"
              text "Editor" testId="editor-marker"
            if entry.name == "preview":
              text "Preview" testId="preview-marker"
            if entry.name == "settings":
              text "Settings" testId="settings-marker"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "Dirty editor intercepts Back while unguarded routes and other tabs do not":
  tap "open-entry"
  tap "dirty"
  back
  expect state prompted == 1
  expect tree has "editor-marker"
  tap "settings-tab"
  back
  expect state prompted == 1
  tap "home-tab"
  tap "preview"
  back
  expect state prompted == 1
  expect tree has "editor-marker"
  expect tree missing "preview-marker"

test "Clean editor pops through its guard":
  tap "open-entry"
  back
  expect state prompted == 0
  expect tree missing "editor-marker"
  expect tree has "open-entry"
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(outcome.findings.is_empty(), "{:?}", outcome.findings);
    assert_eq!(outcome.text, "2 tests, 0 failed");
}

#[test]
fn hostless_back_refuses_disabled_guard_and_skips_inert_guard() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"routes nav:
  home "/":
    entry "/entry"
  notfound

component App:
  state locked = true
  state muted = false
  state guardHits = 0
  action openEntry:
    nav = push(nav, "/entry")
  action mute:
    muted = true
  action guard:
    guardHits = guardHits + 1
  view:
    main navigationBack="back":
      for entry in stack(nav) key=entry.id:
        column navigationKey=`${entry.id}`:
          if entry.name == "home":
            button "Edit" press=openEntry testId="open-entry"
          if entry.name == "entry":
            column inert=muted:
              button "Back" id="back" press=guard disabled=locked display="none"
            button "Mute" press=mute testId="mute"
            text "Editing" testId="editing"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "Disabled guard drops Back":
  tap "open-entry"
  back

test "Inert guard is skipped and Back pops":
  tap "open-entry"
  tap "mute"
  back
  expect state guardHits == 0
  expect tree missing "editing"
  expect tree has "open-entry"
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert_eq!(outcome.text, "2 tests, 1 failed");
    let ran = failures(&outcome);
    assert_eq!(ran.len(), 2, "{ran:?}");
    assert!(
        ran[0]
            .1
            .iter()
            .any(|msg| msg.contains("the Contract test's Back was refused")),
        "{ran:?}"
    );
    assert!(ran[1].1.is_empty(), "{ran:?}");
}
