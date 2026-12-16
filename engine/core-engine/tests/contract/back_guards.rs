use super::{find, host, received, Engine, Event, Snapshot, Verdict, VIEWPORT};
use exact_core_engine::CoreEngine;
use exact_plan::Value;

fn open_engine(source: &str, url: &str) -> CoreEngine {
    let plan = contract::compile(source).unwrap();
    let mut engine = CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    #[cfg(exact_native)]
    engine.select_back_guards().unwrap();
    assert_eq!(engine.open(url).unwrap(), url);
    engine
}

fn press(engine: &mut CoreEngine, test_id: &str) {
    let node = find(engine, test_id).unwrap_or_else(|| panic!("missing testId {test_id:?}"));
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
}

#[test]
fn hostless_back_dispatches_active_guard_on_same_element_with_display_none() {
    let source = r#"routes nav:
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
"#;
    let mut engine = open_engine(source, "/");
    press(&mut engine, "edit");
    assert_eq!(engine.url(), "/entry");

    assert_eq!(engine.post(Event::Back), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.url(), "/");
    assert_eq!(engine.slot_by_name("saved"), Some(&Value::Bool(true)));

    // On `/` no guard is mounted; Back falls back cleanly to router back.
    assert_eq!(engine.post(Event::Back), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.url(), "/");
}

#[test]
fn hostless_back_resolves_nested_entry_under_dual_keyed_outlet_and_ignores_inactive_routes() {
    let source = r#"routes nav:
  tab home "/":
    entry "/entry":
      detail "/entry/detail"
  tab settings "/settings"
  notfound

component App:
  state entryGuards = 0
  state sharedGuards = 0
  state useShared = false
  action openEntry:
    nav = push(nav, "/entry")
  action openDetail:
    nav = push(nav, "/entry/detail")
  action selectSettings:
    nav = select(nav, "settings")
  action selectHome:
    nav = select(nav, "home")
  action enableShared:
    useShared = true
  action guardEntry:
    entryGuards = entryGuards + 1
  action guardShared:
    sharedGuards = sharedGuards + 1
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back":
      button "Settings" press=selectSettings testId="settings-tab"
      button "Home" press=selectHome testId="home-tab"
      button "Use Shared" press=enableShared testId="use-shared"
      if useShared:
        button "Shared Back" id="back" press=guardShared display="none"
      for tab in nav.tabs key=tab.name:
        for entry in tab.stack key=entry.id:
          column navigationKey=`${entry.id}`:
            if entry.name == "home":
              button "Edit" press=openEntry testId="open-entry"
            if entry.name == "entry":
              button "Entry Back" id="back" press=guardEntry display="none"
              button "Detail" press=openDetail testId="open-detail"
            if entry.name == "detail":
              text "Detail"
            if entry.name == "settings":
              text "Settings"
"#;
    let mut engine = open_engine(source, "/");
    press(&mut engine, "open-entry");
    assert_eq!(engine.url(), "/entry");

    // Inner `column navigationKey` wins over outer `main navigationKey navigationBack`.
    assert_eq!(engine.post(Event::Back), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.url(), "/entry");
    assert_eq!(engine.slot_by_name("entryGuards"), Some(&Value::Number(1.)));
    assert_eq!(
        engine.slot_by_name("sharedGuards"),
        Some(&Value::Number(0.))
    );

    // Switching to an unguarded tab must not fire the inactive tab's guard.
    press(&mut engine, "settings-tab");
    assert_eq!(engine.url(), "/settings");
    assert_eq!(engine.post(Event::Back), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.slot_by_name("entryGuards"), Some(&Value::Number(1.)));

    // Returning to `/entry` and pushing an unguarded child must pop without firing covered `/entry`.
    press(&mut engine, "home-tab");
    assert_eq!(engine.url(), "/entry");
    press(&mut engine, "open-detail");
    assert_eq!(engine.url(), "/entry/detail");
    assert_eq!(engine.post(Event::Back), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.url(), "/entry");
    assert_eq!(engine.slot_by_name("entryGuards"), Some(&Value::Number(1.)));

    // When the active entry has no local guard, the outlet's shared guard intercepts Back.
    press(&mut engine, "open-detail");
    press(&mut engine, "use-shared");
    assert_eq!(engine.post(Event::Back), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.url(), "/entry/detail");
    assert_eq!(
        engine.slot_by_name("sharedGuards"),
        Some(&Value::Number(1.))
    );
}

#[test]
fn hostless_back_respects_disabled_inert_and_handlerless_guards() {
    let source = r#"routes nav:
  home "/":
    entry "/entry"
  notfound

component App:
  state locked = true
  state muted = false
  state sharedHits = 0
  state leaves = 0
  action unlock:
    locked = false
  action mute:
    muted = true
  action leave:
    leaves = leaves + 1
    nav = back(nav)
  action shared:
    sharedHits = sharedHits + 1
  view:
    main navigationBack="back":
      button "Shared" id="back" press=shared display="none"
      for entry in stack(nav) key=entry.id:
        column navigationKey=`${entry.id}`:
          if entry.name == "home":
            text "Home"
          if entry.name == "entry":
            column inert=muted:
              text "Placeholder" id="back"
              button "Leave" id="back" press=leave disabled=locked display="none"
            button "Unlock" press=unlock testId="unlock"
            button "Mute" press=mute testId="mute"
"#;
    // Disabled active guard drops Back without falling through to the shared outlet guard or pop.
    let mut engine = open_engine(source, "/entry");
    assert_eq!(engine.post(Event::Back), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Dropped);
    assert_eq!(engine.url(), "/entry");
    assert_eq!(engine.slot_by_name("sharedHits"), Some(&Value::Number(0.)));
    assert_eq!(engine.slot_by_name("leaves"), Some(&Value::Number(0.)));

    // Inert local subtree is skipped so the shared outlet guard runs instead.
    press(&mut engine, "mute");
    assert_eq!(engine.post(Event::Back), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.url(), "/entry");
    assert_eq!(engine.slot_by_name("sharedHits"), Some(&Value::Number(1.)));

    // Re-enabling a non-inert guard runs it and pops via its own action.
    let mut engine = open_engine(source, "/entry");
    press(&mut engine, "unlock");
    assert_eq!(engine.post(Event::Back), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.url(), "/");
    assert_eq!(engine.slot_by_name("leaves"), Some(&Value::Number(1.)));
    assert_eq!(engine.slot_by_name("sharedHits"), Some(&Value::Number(0.)));
}

#[test]
fn back_after_remounting_published_entry_before_next_revision_fires_live_guard() {
    let source = r#"routes nav:
  home "/":
    entry "/entry"
  notfound

component App:
  state alt = false
  state guardHits = 0
  action openEntry:
    nav = push(nav, "/entry")
  action swap:
    alt = true
  action guard:
    guardHits = guardHits + 1
  view:
    main navigationBack="back":
      for entry in stack(nav) key=entry.id:
        if entry.name == "home":
          column navigationKey=`${entry.id}`:
            button "Edit" press=openEntry testId="open-entry"
        if entry.name == "entry":
          if alt:
            column navigationKey=`${entry.id}`:
              button "Back" id="back" press=guard display="none"
              text "Alt"
          else:
            column navigationKey=`${entry.id}`:
              button "Swap" press=swap testId="swap"
              button "Back" id="back" press=guard display="none"
"#;
    let mut engine = open_engine(source, "/");
    let mut scene = Snapshot::default();
    let ack = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);

    press(&mut engine, "open-entry");
    assert_eq!(engine.url(), "/entry");
    let ack = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);

    // Remount the keyed entry column without publishing a new revision yet.
    press(&mut engine, "swap");
    assert_eq!(engine.post(Event::Back), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.url(), "/entry");
    assert_eq!(engine.slot_by_name("guardHits"), Some(&Value::Number(1.)));
}
