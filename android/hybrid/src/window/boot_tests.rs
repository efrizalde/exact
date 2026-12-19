use crate::Session;
use exact_core_plan::RootSettings;
use exact_engine_api::Viewport;
use exact_plan::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[test]
fn keyboard_policy_keeps_ime_separate_and_counts_safe_placement_once() {
    let window = Viewport {
        width: 402.,
        height: 874.,
        font: 16.,
    };
    let bars = exact_engine_api::SafeAreaInsets {
        top: 62.,
        bottom: 34.,
        ..Default::default()
    };
    for (widget, shrinks) in [
        ("resizes-content", true),
        ("resizes-visual", false),
        ("overlays-content", false),
    ] {
        let source = format!("component App\n  view\n    main interactive-widget=\"{widget}\" width=\"100%\" height=\"100%\"\n      text \"Keys\"\n");
        let plan = contract::compile(&source).unwrap().encode();
        for safe in [true, false] {
            let mut host =
                crate::Session::boot(&plan, 1, window, bars, crate::FixedMeasure).unwrap();
            for keyboard in [0., 328., 328., 0.] {
                let padding = host.resize_window(window, bars, keyboard, safe, 0).unwrap();
                assert_eq!(padding, if shrinks { keyboard.max(34.) } else { 34. });
                let sample = host.engine().viewport_sample();
                let keyboard_up = shrinks && keyboard > 0.;
                assert_eq!(sample.keyboard_height, keyboard, "{widget}");
                let expected = match (safe, keyboard_up) {
                    (true, true) => 484.,
                    (true, false) => 778.,
                    (false, true) => 546.,
                    (false, false) => 874.,
                };
                assert_eq!(sample.height, expected, "{widget} safe={safe}");
                assert_eq!(
                    sample.safe_area.bottom,
                    if safe || keyboard_up { 0. } else { 34. }
                );
                assert_eq!(sample.safe_area.top, if safe { 0. } else { 62. });
            }
            let before = host.engine().viewport_sample();
            assert_eq!(host.resize_window(window, bars, -1., safe, 0), None);
            assert_eq!(host.engine().viewport_sample(), before);
        }
    }
}

const COUNTER: &str = r#"component App
  state count = 0 persist
  state next = count + 1
  state label = "" persist
  state enabled = false persist
  state choice: option<number> = none persist
  state items: string[2] = [] persist
  action add
    count = count + 1
    label = "🌱"
    enabled = true
    choice = some(7)
    items = ["one", "two"]
  view
    button press=add
      text `Count: ${count}`
"#;

type Store = Arc<Mutex<BTreeMap<String, String>>>;

fn preferences(store: &Store) -> Arc<dyn RootSettings> {
    let store = store.clone();
    Arc::new(super::settings::Preferences(
        move |key: &str, value: Option<&str>| {
            let mut entries = store.lock().unwrap();
            if let Some(value) = value {
                entries.insert(key.to_owned(), value.to_owned());
                return None;
            }
            entries.get(key).cloned()
        },
    ))
}

fn open(store: &Store) -> Session {
    open_with_kept(store, &contract::compile(COUNTER).unwrap(), None)
}

fn open_with_kept(store: &Store, plan: &exact_plan::Plan, kept: Option<&[u8]>) -> Session {
    let mut app = super::AndroidApp::from_bytes(&plan.encode()).unwrap();
    app.settings = Some(preferences(store));
    Session::new_in_app_with_kept(
        &app,
        1,
        true,
        false,
        "/",
        None,
        kept,
        Viewport {
            width: 390.,
            height: 844.,
            font: 16.,
        },
        Default::default(),
        crate::FixedMeasure,
        || {},
    )
    .unwrap()
}

fn press(session: &mut Session, time: u64) -> (u32, u32) {
    fn button(snap: &exact_scene::Snapshot, id: u32) -> Option<(u32, u32)> {
        let item = snap.item(id)?;
        if item.node.flags & exact_scene::flag::PRESSABLE != 0 {
            return Some((id, item.node.generation));
        }
        item.children.iter().find_map(|&child| button(snap, child))
    }
    session.take_and_acknowledge_delta().unwrap();
    let snapshot = session.snapshot();
    let (id, generation) = session
        .roots()
        .iter()
        .find_map(|&root| button(snapshot, root))
        .unwrap();
    assert!(session.press(snapshot.header.revision, id, generation, time));
    (id, generation)
}

#[cfg(all(exact_android_open_url, exact_list_reveals))]
#[test]
fn a_row_reveal_keeps_urls_for_acknowledgement_and_command_only_turns() {
    let plan = contract::compile(
        r#"component App:
  state label = "Jump"
  action go:
    label = "Again"
    openURL("app-settings:")
    scrollIntoView("chapters", "five")
    openURL("https://example.com")
  view:
    column width=320 height="100%":
      button label press=go
      list id="chapters" virtualized=true estimated-item-height=250 listStyle="none" height=350:
        for chapter in ["one", "two", "three", "four", "five", "six"] key=chapter:
          column height=250:
            text chapter
"#,
    )
    .unwrap();
    let mut session = open_with_kept(&Store::default(), &plan, None);
    let (button, generation) = press(&mut session, 1);
    let urls = ["app-settings:", "https://example.com"];
    session.take_delta().unwrap();
    assert!(session.open_urls.1.is_empty());
    assert!(session.acknowledge_in_flight());
    assert_eq!(session.open_urls.1, urls);
    session.open_urls.1.clear();

    let revision = session.snapshot().header.revision;
    assert!(session.press(revision, button, generation, 2));
    session
        .take_delta()
        .expect("the mounted row still needs a reveal");
    assert_eq!(session.snapshot().header.revision, revision);
    assert_eq!(session.open_urls.1, urls);
    assert!(session.acknowledge_in_flight());
    assert!(session.take_delta().is_none());
    assert_eq!(session.open_urls.1, urls);
}

#[cfg(not(exact_android_open_url))]
#[test]
fn android_open_url_needs_the_bridge_at_boot() {
    let source = "component App\n  action go\n    openURL(\"https://example.com\")\n  view\n    button press=go\n      text \"Open\"\n";
    let plan = contract::compile(source).unwrap().encode();
    let viewport = Viewport {
        width: 390.,
        height: 844.,
        font: 16.,
    };
    let error = Session::boot(&plan, 1, viewport, Default::default(), crate::FixedMeasure)
        .err()
        .expect("opened a URL plan without its host bridge");
    assert!(error.contains("exact_android_open_url"), "{error}");
}

#[cfg(exact_android_open_url)]
#[test]
fn the_action_that_signs_out_cannot_open_a_url_in_the_next_epoch() {
    let reset = r#"nav = reset(nav, "/login")"#;
    let launch = r#"openURL("https://example.com")"#;
    let guard = "      when signedIn else redirect login\n";
    let viewport = Viewport {
        width: 390.,
        height: 844.,
        font: 16.,
    };
    for guarded in [true, false] {
        for action in [
            format!("{launch}\n    {reset}"),
            format!("{reset}\n    {launch}"),
        ] {
            let mut source = super::tests::ANDROID_MULTI_WINDOW_APP.replace(reset, &action);
            if !guarded {
                source = source.replace(guard, "");
            }
            let plan = contract::compile(&source).unwrap();
            assert_eq!(plan.route_guards.is_empty(), !guarded);
            let bytes = plan.encode();
            for attached in [true, false] {
                let mut session = if attached {
                    open_with_kept(&Store::default(), &plan, None)
                } else {
                    Session::boot(&bytes, 1, viewport, Default::default(), crate::FixedMeasure)
                        .unwrap()
                };
                press(&mut session, 1);
                session.take_and_acknowledge_delta().unwrap();
                assert_eq!(
                    session.engine().seen_auth_epoch(),
                    u64::from(attached && guarded)
                );
                if guarded {
                    assert!(
                        session.open_urls.1.is_empty(),
                        "attached={attached}: {action}"
                    );
                } else {
                    assert_eq!(
                        session.open_urls.1,
                        ["https://example.com"],
                        "attached={attached}: {action}"
                    );
                }
            }
        }
    }
}

#[cfg(exact_android_open_url)]
#[test]
fn a_sign_out_retires_urls_waiting_for_a_frame() {
    let source = super::tests::ANDROID_MULTI_WINDOW_APP
        .replace(
            "component Home",
            r#"component Home
  state label = "Open"
  action launch
    label = "Sent"
    openURL("https://example.com")"#,
        )
        .replace(
            "      text \"Home\"",
            "      button press=launch testId=\"launch\"\n        text label",
        );
    let plan = contract::compile(&source).unwrap();
    let bytes = plan.encode();
    let viewport = Viewport {
        width: 412.,
        height: 800.,
        font: 16.,
    };
    for (attached, sibling, in_flight) in [
        (true, true, true),
        (true, true, false),
        (true, false, true),
        (true, false, false),
        (false, false, true),
        (false, false, false),
    ] {
        let app = attached.then(|| super::AndroidApp::from_bytes(&bytes).unwrap());
        let open = || match &app {
            Some(app) => Session::new_in_app(
                app,
                1,
                true,
                false,
                "/",
                None,
                viewport,
                Default::default(),
                crate::FixedMeasure,
                || {},
            )
            .unwrap(),
            None => {
                Session::boot(&bytes, 1, viewport, Default::default(), crate::FixedMeasure).unwrap()
            }
        };
        let mut session = open();
        press(&mut session, 1);
        if in_flight {
            session.take_delta().unwrap();
        }
        if sibling {
            app.as_ref()
                .unwrap()
                .app
                .broadcast_fence(2, "/login".into());
            assert!(session.sync_auth_fence());
        } else {
            assert_eq!(
                session.engine_mut().reset("/login"),
                exact_engine_api::Verdict::Accepted
            );
        }
        if let Some(app) = &app {
            assert_eq!(app.auth_epoch(), 1);
        }
        if !in_flight {
            session.take_delta().unwrap();
        }
        assert!(session.acknowledge_in_flight());
        assert!(
            session.open_urls.1.is_empty(),
            "old URL escaped, attached={attached}, sibling={sibling}, in_flight={in_flight}"
        );

        drop(session);
        let mut fresh = open();
        press(&mut fresh, 2);
        fresh.take_and_acknowledge_delta().unwrap();
        assert_eq!(fresh.open_urls.0, u64::from(attached));
        assert_eq!(fresh.open_urls.1, ["https://example.com"]);
    }
}

#[cfg(exact_android_open_url)]
#[test]
fn a_timer_after_a_sign_out_in_the_same_wake_opens_its_url() {
    let source = super::tests::ANDROID_MULTI_WINDOW_APP.replace(
        "  provide\n",
        r#"  action first
    openURL("https://example.com/old")
  action launch
    openURL("https://example.com")
  task firstLater mount
    after(50, first)
  task signOutLater mount
    after(100, signOut)
  task launchLater mount
    after(150, launch)
  provide
"#,
    );
    let plan = contract::compile(&source).unwrap();
    for separate in [true, false] {
        let mut session = open_with_kept(&Store::default(), &plan, None);
        session.set_test_clock_ms(0.0);
        let _ = session.take_and_acknowledge_delta();
        let first = session.next_deadline().unwrap();
        assert_eq!(first.at_ms, 50.0);
        if separate {
            session.set_test_clock_ms(100.0);
            assert_eq!(
                session.wake_deadline(first.token, 100),
                crate::WakeOutcome::Ran
            );
            let _ = session.take_and_acknowledge_delta();
        }
        // A late wake runs all three timers before the host presents a frame.
        session.set_test_clock_ms(150.0);
        let due = session.next_deadline().unwrap();
        assert_eq!(
            session.wake_deadline(due.token, 150),
            crate::WakeOutcome::Ran
        );
        let _ = session.take_and_acknowledge_delta();
        assert_eq!(session.engine().seen_auth_epoch(), 1, "separate={separate}");
        assert_eq!(session.open_urls.0, 1, "separate={separate}");
        assert_eq!(
            session.open_urls.1,
            ["https://example.com"],
            "post-reset timer URL dropped, separate={separate}"
        );
    }
}

#[test]
fn root_settings_survive_a_cold_start_before_dependent_initializers() {
    let store = Store::default();
    let mut first = open(&store);
    assert_eq!(
        first.engine().slot_by_name("count"),
        Some(&Value::Number(0.))
    );
    assert!(store.lock().unwrap().is_empty());
    press(&mut first, 1);
    assert_eq!(store.lock().unwrap()["count"], "1");
    press(&mut first, 2);
    assert_eq!(store.lock().unwrap()["count"], "2");
    drop(first);

    let second = open(&store);
    for (name, value) in [
        ("count", Value::Number(2.)),
        ("next", Value::Number(3.)),
        ("label", Value::str("🌱")),
        ("enabled", Value::Bool(true)),
        ("choice", Value::some(Value::Number(7.))),
        (
            "items",
            Value::list(vec![Value::str("one"), Value::str("two")]),
        ),
    ] {
        assert_eq!(second.engine().slot_by_name(name), Some(&value), "{name}");
    }
    assert_eq!(store.lock().unwrap().len(), 5);
}

#[test]
fn root_settings_and_kept_answers_both_appear_on_the_first_frame() {
    use exact_core_plan::kept::{request_key, KeptImage};
    let plan = contract::compile(
        r#"type Note = {
  title: string,
}

source loadNote() -> Note:
  url "https://notes.example/note"

component App:
  state count = 0 persist
  resource note = loadNote() as shape Note else empty(title="loading") keep
  view:
    text `${note.title} ${count}`
"#,
    )
    .unwrap();
    let store = Store::default();
    store.lock().unwrap().insert("count".into(), "2".into());
    let mut image = KeptImage::default();
    let key = request_key(&plan, 0, &[]).unwrap();
    assert!(image.record(&plan, 0, key, Value::record(vec![Value::str("Note")])));
    let mut session = open_with_kept(&store, &plan, Some(&image.encode()));
    session.take_and_acknowledge_delta().unwrap();
    let texts = session.snapshot().tables().sides.texts;
    assert!(
        texts.values().any(|(_, text)| text == "Note 2"),
        "{texts:?}"
    );
}

#[test]
fn root_settings_ignore_a_damaged_slot_and_replace_it_on_the_next_edit() {
    let store = Store::default();
    store
        .lock()
        .unwrap()
        .insert("enabled".into(), "true".into());
    let oversized = format!("{}1", " ".repeat(exact_plan_observe::PERSIST_LIMIT));
    for data in ["", "garbage", "false", &oversized] {
        store
            .lock()
            .unwrap()
            .insert("count".into(), data.to_owned());
        let mut session = open(&store);
        assert_eq!(
            session.engine().slot_by_name("count"),
            Some(&Value::Number(0.))
        );
        assert_eq!(
            session.engine().slot_by_name("enabled"),
            Some(&Value::Bool(true))
        );
        assert_eq!(store.lock().unwrap()["count"], data);
        press(&mut session, 1);
        assert_eq!(store.lock().unwrap()["count"], "1");
    }
}

#[test]
fn root_settings_keep_the_last_bounded_value_after_an_oversized_write() {
    use exact_plan_observe::PERSIST_LIMIT;

    let store = preferences(&Store::default());
    let plan =
        contract::compile("component App\n  state label = \"\" persist\n  view\n    text label\n")
            .unwrap();
    let id = exact_plan::SlotsId(0);
    let limit = Value::str(&"ø".repeat((PERSIST_LIMIT - 2) / 2));
    store.save(&plan, id, &limit);
    store.save(&plan, id, &Value::str(&"ø".repeat(PERSIST_LIMIT / 2)));
    assert_eq!(store.load(&plan, id), Some(limit));
}

#[cfg(any(exact_wall_clock, not(exact_core_product)))]
#[test]
fn root_settings_and_clock_belong_to_the_opening_window() {
    let plan = contract::compile(
        r#"component App:
  state count = 0 persist
  resource wall = exactTime()
  view:
    text `${count} ${wall.timeZone} ${wall.utcOffset} ${wall.formatLocale} ${wall.epochAtZero}`
"#,
    )
    .unwrap()
    .encode();
    let mut app = super::AndroidApp::from_bytes(&plan).unwrap();
    let store = Store::default();
    store.lock().unwrap().insert("count".into(), "2".into());
    app.settings = Some(preferences(&store));
    let clock = crate::WallClockSample {
        epoch_ms: 1_765_883_820_000.0,
        utc_offset_minutes: 480.0,
        time_zone: "Asia/Singapore".into(),
        locale: "en-SG".into(),
        format_locale: "en-SG".into(),
    };
    let viewport = Viewport {
        width: 390.,
        height: 844.,
        font: 16.,
    };
    let inputs = || crate::BootInputs {
        wall_clock: Some(clock.clone()),
        ..Default::default()
    };
    let mut first = Session::new_in_app_with_hook(
        &app,
        1,
        true,
        false,
        "/",
        None,
        inputs(),
        viewport,
        Default::default(),
        crate::FixedMeasure,
        || {},
        |_| {
            // A second open on this thread must not take the first window's refresh baseline.
            let nested =
                Session::boot(&plan, 2, viewport, Default::default(), crate::FixedMeasure)?;
            assert_eq!(nested.wall_clock.time_zone, "UTC");
            Ok(())
        },
    )
    .unwrap();
    first.take_and_acknowledge_delta().unwrap();
    let texts = first.snapshot().tables().sides.texts;
    assert!(
        texts
            .values()
            .any(|(_, text)| text == "2 Asia/Singapore 480 en-SG 1765883820000"),
        "{texts:?}"
    );
    assert!(!first.refresh_wall_clock(clock, 0));
}
