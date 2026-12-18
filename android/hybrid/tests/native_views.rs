//! Hostless integration and W1 seeded tests for Android app-owned native views
//! (`Kind::NativeView`, `Table::NativeViewData`, `EXNV` delta wire tail, `NativeEvent` routing
//! including `Key`/`HoverEnter`/`HoverLeave`, fail-closed unlinked refusal, and JVM host suite;
//! `LLP 1024`).

mod wire;

fn compile_module_app(manifest_json: &str, source: &str) -> Vec<u8> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let unique = format!(
        "exact-android-nv-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let app = std::env::temp_dir().join(unique);
    let _ = std::fs::remove_dir_all(&app);
    std::fs::create_dir_all(&app).expect("mkdir temp app");
    std::fs::write(app.join("app.json"), manifest_json).expect("write app.json");
    std::fs::write(app.join("app.contract"), source).expect("write app.contract");
    let compiled = contract::compile_path(&app.join("app.contract"));
    let _ = std::fs::remove_dir_all(&app);
    compiled.expect("compile module contract").encode()
}

#[cfg(all(exact_native, any(exact_local_calls, exact_native_views)))]
fn viewport() -> exact_engine_api::Viewport {
    exact_engine_api::Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    }
}

#[cfg(all(exact_native, exact_local_calls))]
mod native_call_tests {
    use super::{viewport, wire::Mirror};
    use exact_android::{FixedMeasure, Session};
    use exact_engine_api::SafeAreaInsets;
    use std::path::PathBuf;

    #[cfg(feature = "app-modules")]
    #[test]
    fn local_stream_preserves_one_lease_until_resource_stop_and_rejects_stale_samples() {
        use exact_plan::Value;
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/native-calls-demo/app.contract");
        let plan = contract::compile_path(&source).unwrap();
        let mut session = Session::boot(
            &plan.encode(),
            73,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut mirror = Mirror::default();
        mirror.apply(&session.take_and_acknowledge_delta().unwrap());
        let toggle = mirror.by_test_id("stream").unwrap();
        assert!(session.press(
            mirror.revision,
            toggle,
            mirror.nodes[&toggle].generation,
            10
        ));
        let frame = session.take_local_calls();
        let ticket = u64::from_le_bytes(frame[4..12].try_into().unwrap());
        assert_eq!(
            u64::from_le_bytes(frame[12..20].try_into().unwrap()),
            0,
            "a resource remains unactivated when a press reveals it"
        );
        let first = Value::from("First").to_bytes();
        assert!(!session.publish_local_sample(ticket, 1, &Value::Bool(true).to_bytes()));
        assert!(!session.publish_local_sample(ticket, 2, &first));
        assert!(session.publish_local_sample(ticket, 1, &first));
        mirror.apply(&session.take_and_acknowledge_delta().unwrap());
        let node = mirror.by_test_id("sample").unwrap();
        assert_eq!(mirror.nodes[&node].text, "First");
        assert!(!session.publish_local_sample(ticket, 1, &first));
        assert!(session.publish_local_sample(ticket, 2, &Value::from("Second").to_bytes()));
        mirror.apply(&session.take_and_acknowledge_delta().unwrap());
        assert_eq!(mirror.nodes[&node].text, "Second");
        assert!(session.press(
            mirror.revision,
            toggle,
            mirror.nodes[&toggle].generation,
            20
        ));
        let revoke = session.take_local_calls();
        assert_eq!(
            i64::from_le_bytes(revoke[4..12].try_into().unwrap()),
            -(ticket as i64)
        );
        assert!(!session.publish_local_sample(ticket, 3, &first));
        assert!(!session.complete_local_call(ticket, Some(first), 30));
    }

    #[test]
    fn local_presentation_activation_belongs_to_one_accepted_input() {
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/native-calls-demo/app.contract");
        let plan = contract::compile_path(&source).unwrap();
        let mut session = Session::boot(
            &plan.encode(),
            75,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut mirror = Mirror::default();
        mirror.apply(&session.take_and_acknowledge_delta().unwrap());
        let open = mirror.by_test_id("open").unwrap();
        let generation = mirror.nodes[&open].generation;
        assert!(!session.press(mirror.revision, open, generation + 1, 15));
        assert!(session.take_local_calls().is_empty());
        assert!(session.press(mirror.revision, open, generation, 20));
        let frame = session.take_local_calls();
        assert_ne!(u64::from_le_bytes(frame[12..20].try_into().unwrap()), 0);
        let ticket = u64::from_le_bytes(frame[4..12].try_into().unwrap());
        assert!(session.complete_local_call(
            ticket,
            Some(exact_plan::Value::from("done").to_bytes()),
            30
        ));
        assert!(!session.complete_local_call(ticket, None, 38));
    }
}

#[cfg(all(exact_native, exact_native_views))]
mod native_view_tests {
    use super::wire::Mirror;
    use super::{compile_module_app, viewport};
    use exact_android::native_views::{decode_native_views_tail, NATIVE_VIEW_TAIL_MAGIC};
    use exact_android::{FixedMeasure, Session};
    use exact_engine_api::SafeAreaInsets;
    use exact_scene::NativeEvent;
    use std::path::PathBuf;
    use std::process::Command;

    const MANIFEST: &str = r#"{"name":"MapDemo","app":{"id":"dev.exact.mapdemo","name":"MapDemo"},"modules":["map-box"]}"#;

    const MAP_APP: &str = r#"component App:
  state level = 10
  state showMap = true
  state note = "init"
  state events = ""
  action onLoad:
    events = `${events}L;`
  action onMsg(payload: string):
    events = `${events}M:${payload};`
  action onChange(value: string):
    events = `${events}C:${value};`
  action onSubmit:
    events = `${events}S;`
  action onFocus:
    events = `${events}F;`
  action onBlur:
    events = `${events}B;`
  action onPress:
    events = `${events}P;`
  action onKey(k: string):
    events = `${events}K:${k};`
  action onHover(over: bool):
    if over:
      events = `${events}H1;`
    else:
      events = `${events}H0;`
  action bumpLevel:
    level = level + 1
  action toggleMap:
    showMap = !showMap
  action bumpNote:
    note = `${note}!`
  view:
    column width="100%" height="100%":
      if showMap:
        map-box city="sf-EXNV" level=level role="button" load=onLoad message=onMsg change=onChange submit=onSubmit focus=onFocus blur=onBlur press=onPress keydown=onKey hover=onHover width=280 height=180 border-radius=12 aria-label="City Map" testId="hero-map"
      button press=bumpLevel testId="bump-level":
        text "BumpLevel"
      button press=toggleMap testId="toggle-map":
        text "ToggleMap"
      button press=bumpNote testId="bump-note":
        text "BumpNote"
      text `${note}|${events}|${level}` testId="status"
"#;

    #[cfg(exact_local_calls)]
    #[test]
    fn local_view_releases_one_typed_call_and_consumes_its_ticket_once() {
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/native-views-demo/app.contract");
        let plan = contract::compile_path(&source).unwrap();
        let mut session = Session::boot(
            &plan.encode(),
            71,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut mirror = Mirror::default();
        mirror.apply(&session.take_and_acknowledge_delta().unwrap());
        let node = mirror.by_test_id("nv-counter").unwrap();
        let gen = mirror.nodes[&node].generation;
        let nv = &mirror.native_views.as_ref().unwrap().upserts[0];
        assert_eq!(nv.tag, "local-s7-counter-counter-box");
        assert!(session.native_event(
            mirror.revision,
            node,
            gen,
            NativeEvent::Load as u32,
            String::new(),
            10
        ));
        use exact_plan::Value;
        let (ticket, activation) = super::wire::local_call(
            &session.take_local_calls(),
            "local/counter",
            "read",
            Value::list(vec![Value::record(vec![Value::from("Shop")])]),
        );
        assert_eq!(activation, 0, "load events cannot activate presentations");
        assert!(session.take_local_calls().is_empty());
        assert!(!session.complete_local_call(ticket + 1, None, 15));
        assert!(session.complete_local_call(
            ticket,
            Some(Value::from("Hello Shop").to_bytes()),
            20
        ));
        assert!(!session.complete_local_call(ticket, None, 25));
        mirror.apply(&session.take_and_acknowledge_delta().unwrap());
        let reply = mirror.by_test_id("reply").unwrap();
        assert_eq!(mirror.nodes[&reply].text, "Hello Shop");
        #[cfg(feature = "app-modules")]
        {
            assert!(session.native_event(
                mirror.revision,
                node,
                gen,
                NativeEvent::Message as u32,
                r#"{"exact:event":"changed","args":["tap:1"]}"#.into(),
                30
            ));
            mirror.apply(&session.take_and_acknowledge_delta().unwrap());
            let status = mirror.by_test_id("status").unwrap();
            assert_eq!(mirror.nodes[&status].text, "Loads:1 Msg:tap:1");
        }
    }

    #[test]
    fn native_view_mounts_updates_props_routes_all_events_omits_unrelated_tail_and_retires() {
        let plan_bytes = compile_module_app(MANIFEST, MAP_APP);
        let decoded = exact_plan::Plan::decode(&plan_bytes).unwrap();
        assert!(exact_core_link::plan_uses_native_views(&decoded));
        assert!(!exact_core_link::plan_uses_video(&decoded));

        let mut session = Session::boot(
            &plan_bytes,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();

        let mut mirror = Mirror::default();
        let d1 = session
            .take_and_acknowledge_delta()
            .expect("initial whole delta")
            .to_vec();
        mirror.apply(&d1);

        let map_id = mirror.by_test_id("hero-map").expect("hero-map node");
        assert_eq!(
            mirror.nodes[&map_id].kind, 9,
            "NativeView wire kind must equal KIND_NATIVE_VIEW (9)"
        );
        assert_eq!(mirror.nodes[&map_id].label, "City Map");
        let tail1 = mirror
            .native_views
            .clone()
            .expect("initial whole delta carries EXNV tail");
        assert!(tail1.whole);
        assert!(tail1.removals.is_empty());
        assert_eq!(tail1.upserts.len(), 1);
        assert_eq!(tail1.upserts[0].node, map_id);
        assert_eq!(tail1.upserts[0].tag, "map-box");
        assert_eq!(
            tail1.upserts[0].props_json,
            r#"{"city":"sf-EXNV","level":"10"}"#
        );

        // Unrelated text state mutation emits zero EXNV tail bytes (P1), even when props contain "EXNV".
        let bump_note = mirror.by_test_id("bump-note").expect("bump-note");
        assert!(session.press(
            mirror.revision,
            bump_note,
            mirror.nodes[&bump_note].generation,
            10,
        ));
        let d_unrelated = session
            .take_and_acknowledge_delta()
            .expect("delta after unrelated state change")
            .to_vec();
        mirror.apply(&d_unrelated);
        assert!(
            mirror.native_views.is_none(),
            "unrelated state delta must emit zero EXNV bytes"
        );

        // Reactive prop change emits incremental EXNV upsert with updated props JSON.
        let bump_level = mirror.by_test_id("bump-level").expect("bump-level");
        assert!(session.press(
            mirror.revision,
            bump_level,
            mirror.nodes[&bump_level].generation,
            20,
        ));
        let d_level = session
            .take_and_acknowledge_delta()
            .expect("delta after level bump")
            .to_vec();
        mirror.apply(&d_level);
        let tail_level = mirror
            .native_views
            .as_ref()
            .expect("incremental EXNV tail after prop change");
        assert!(!tail_level.whole);
        assert!(tail_level.removals.is_empty());
        assert_eq!(tail_level.upserts.len(), 1);
        assert_eq!(tail_level.upserts[0].node, map_id);
        assert_eq!(
            tail_level.upserts[0].props_json,
            r#"{"city":"sf-EXNV","level":"11"}"#
        );

        // All 10 native-to-Contract event wire ordinals route end-to-end (including Key & Hover).
        for (idx, (kind, payload)) in [
            (NativeEvent::Load, ""),
            (NativeEvent::Message, "pin:37.77"),
            (NativeEvent::ControlChange, "sat"),
            (NativeEvent::Submit, ""),
            (NativeEvent::Focus, ""),
            (NativeEvent::Blur, ""),
            (NativeEvent::Activate, ""),
            (NativeEvent::Key, "Enter"),
            (NativeEvent::HoverEnter, ""),
            (NativeEvent::HoverLeave, ""),
        ]
        .into_iter()
        .enumerate()
        {
            let gen = mirror.nodes[&map_id].generation;
            assert!(
                session.native_event(
                    mirror.revision,
                    map_id,
                    gen,
                    kind as u32,
                    payload.to_owned(),
                    30 + idx as u64 * 10,
                ),
                "native_event {:?} should be accepted",
                kind
            );
            let delta = session
                .take_and_acknowledge_delta()
                .expect("delta after native_event")
                .to_vec();
            mirror.apply(&delta);
        }
        let status_id = mirror.by_test_id("status").expect("status");
        assert_eq!(
            mirror.nodes[&status_id].text,
            "init!|L;M:pin:37.77;C:sat;S;F;B;P;K:Enter;H1;H0;|11"
        );

        // Conditional unmount emits incremental EXNV removal.
        let toggle_map = mirror.by_test_id("toggle-map").expect("toggle-map");
        assert!(session.press(
            mirror.revision,
            toggle_map,
            mirror.nodes[&toggle_map].generation,
            200,
        ));
        let d_unmount = session
            .take_and_acknowledge_delta()
            .expect("delta after unmount")
            .to_vec();
        mirror.apply(&d_unmount);
        let tail_unmount = mirror.native_views.as_ref().expect("EXNV removal tail");
        assert!(!tail_unmount.whole);
        assert_eq!(tail_unmount.removals, vec![map_id]);
        assert!(tail_unmount.upserts.is_empty());

        // Remount restores EXNV upsert, and flight refusal forces a fresh whole EXNV recovery.
        let toggle_map = mirror.by_test_id("toggle-map").expect("toggle-map");
        assert!(session.press(
            mirror.revision,
            toggle_map,
            mirror.nodes[&toggle_map].generation,
            210,
        ));
        let raw_remount = session
            .take_delta()
            .expect("in-flight remount delta")
            .to_vec();
        let seq = session.in_flight_seq();
        let rev = u64::from_le_bytes(raw_remount[0..8].try_into().unwrap());
        let gen = u32::from_le_bytes(raw_remount[8..12].try_into().unwrap());
        assert!(session.refuse_delta(seq, rev, gen));

        let d_recover = session
            .take_and_acknowledge_delta()
            .expect("whole recovery delta after refuse_delta")
            .to_vec();
        mirror.apply(&d_recover);
        let tail_recover = mirror
            .native_views
            .as_ref()
            .expect("whole EXNV recovery tail");
        assert!(tail_recover.whole);
        assert_eq!(tail_recover.upserts.len(), 1);
        assert_eq!(tail_recover.upserts[0].tag, "map-box");
        assert_eq!(
            tail_recover.upserts[0].props_json,
            r#"{"city":"sf-EXNV","level":"11"}"#
        );
    }

    #[cfg(exact_dialogs)]
    #[test]
    fn native_view_and_dialog_tails_coexist_in_same_delta() {
        const BOTH_APP: &str = r#"component App:
  view:
    column width="100%" height="100%":
      map-box city="nyc" width=200 height=120 testId="map"
      dialog id="info-dlg":
        text "Info"
"#;
        let plan_bytes = compile_module_app(MANIFEST, BOTH_APP);
        let mut session = Session::boot(
            &plan_bytes,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let delta = session
            .take_and_acknowledge_delta()
            .expect("initial delta with dialog + native view")
            .to_vec();
        let mut mirror = Mirror::default();
        mirror.apply(&delta);
        assert!(mirror.dialogs.is_some(), "EXDG dialog tail must decode");
        let nv = mirror
            .native_views
            .as_ref()
            .expect("EXNV native-view tail must decode after EXDG");
        assert_eq!(nv.upserts.len(), 1);
        assert_eq!(nv.upserts[0].tag, "map-box");
        assert_eq!(nv.upserts[0].props_json, r#"{"city":"nyc"}"#);
    }

    #[test]
    fn native_view_covered_flag_updates_on_incremental_route_push_and_pop() {
        const ROUTE_APP: &str = r##"routes nav:
  home "/" Home:
    modal "/modal" modal Modal
  notfound NotFound

component App:
  action openModal:
    nav = push(nav, "/modal")
  action closeModal:
    nav = back(nav)
  view:
    column width="100%" height="100%":
      button press=openModal testId="open-modal":
        text "Open"
      button press=closeModal testId="close-modal":
        text "Close"
      outlet

component Home:
  view:
    column width="100%" height=240:
      column width="100%" height=200:
        map-box city="sf" width=240 height=160 testId="route-map"

component Modal:
  view:
    column width="100%" height="100%" background-color="#ffffff":
      text "Covering"

component NotFound:
  view:
    text "404"
"##;
        let plan_bytes = compile_module_app(MANIFEST, ROUTE_APP);
        let mut session = Session::boot(
            &plan_bytes,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut mirror = Mirror::default();
        let d0 = session
            .take_and_acknowledge_delta()
            .expect("initial route delta")
            .to_vec();
        mirror.apply(&d0);
        let map_id = mirror.by_test_id("route-map").expect("route-map node");
        let has_covered_ancestor = |m: &Mirror, start: u32| -> bool {
            let mut cur = start;
            for _ in 0..256 {
                let Some(n) = m.nodes.get(&cur) else { break };
                if n.flags & super::wire::COVERED != 0 {
                    return true;
                }
                if n.parent == 0 {
                    break;
                }
                cur = n.parent;
            }
            false
        };
        let has_inert_ancestor = |m: &Mirror, start: u32| -> bool {
            let mut cur = start;
            for _ in 0..256 {
                let Some(n) = m.nodes.get(&cur) else { break };
                if n.inert {
                    return true;
                }
                if n.parent == 0 {
                    break;
                }
                cur = n.parent;
            }
            false
        };
        assert!(
            !has_covered_ancestor(&mirror, map_id),
            "uncovered route native view must start uncovered"
        );

        let open_btn = mirror.by_test_id("open-modal").expect("open-modal");
        assert!(session.press(
            mirror.revision,
            open_btn,
            mirror.nodes[&open_btn].generation,
            10,
        ));
        let d_push = session
            .take_and_acknowledge_delta()
            .expect("incremental push delta")
            .to_vec();
        let applied_push = mirror.apply(&d_push);
        assert!(!applied_push.whole);
        assert!(
            has_covered_ancestor(&mirror, map_id),
            "covering modal route must mark the covered route root FLAG_COVERED"
        );
        assert!(has_inert_ancestor(&mirror, map_id));

        // Force a whole snapshot refresh while covered (theme flip), then pop incrementally.
        assert!(session.set_dark(true));
        let d_whole_covered = session
            .take_and_acknowledge_delta()
            .expect("whole refresh while covered")
            .to_vec();
        let applied_whole = mirror.apply(&d_whole_covered);
        assert!(applied_whole.whole);
        assert!(has_covered_ancestor(&mirror, map_id));

        let close_btn = mirror.by_test_id("close-modal").expect("close-modal");
        assert!(session.press(
            mirror.revision,
            close_btn,
            mirror.nodes[&close_btn].generation,
            20,
        ));
        let d_pop = session
            .take_and_acknowledge_delta()
            .expect("incremental pop delta")
            .to_vec();
        let applied_pop = mirror.apply(&d_pop);
        assert!(!applied_pop.whole);
        assert!(
            !has_covered_ancestor(&mirror, map_id),
            "popping covering modal route after covered whole refresh must clear FLAG_COVERED on route root"
        );
        assert!(!has_inert_ancestor(&mirror, map_id));
    }

    #[test]
    fn native_view_authored_inert_ancestor_toggle_updates_descendant_and_events() {
        const INERT_APP: &str = r#"component App:
  state locked = true
  state msg = "none"
  action toggle:
    locked = !locked
  action onMsg(payload: string):
    msg = payload
  view:
    column width="100%" height="100%":
      button press=toggle testId="toggle-lock":
        text "Toggle"
      column inert=locked width="100%" height=220 testId="lock-wrap":
        column width="100%" height=180 testId="inner-wrap":
          map-box city="sf" message=onMsg width=200 height=140 testId="inert-map"
      text msg testId="msg-text"
"#;
        let plan_bytes = compile_module_app(MANIFEST, INERT_APP);
        let mut session = Session::boot(
            &plan_bytes,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut mirror = Mirror::default();
        let d0 = session
            .take_and_acknowledge_delta()
            .expect("initial delta")
            .to_vec();
        mirror.apply(&d0);

        let map_id = mirror.any_by_test_id("inert-map")[0];
        let inner_id = mirror.any_by_test_id("inner-wrap")[0];
        assert!(
            mirror.nodes[&map_id].inert,
            "starts inert under locked ancestor"
        );
        assert!(mirror.nodes[&inner_id].inert);

        // Unlock ordinary non-entry ancestor: both intermediate wrapper and native view clear inert.
        let toggle_btn = mirror.by_test_id("toggle-lock").expect("toggle-lock");
        assert!(session.press(
            mirror.revision,
            toggle_btn,
            mirror.nodes[&toggle_btn].generation,
            10,
        ));
        let d_unlock = session
            .take_and_acknowledge_delta()
            .expect("unlock incremental delta")
            .to_vec();
        let applied_unlock = mirror.apply(&d_unlock);
        assert!(!applied_unlock.whole);
        assert!(
            !mirror.nodes[&map_id].inert,
            "clearing authored inert on non-entry ancestor must clear native view inert"
        );
        assert!(!mirror.nodes[&inner_id].inert);

        // Native event now delivers through CoreEngine.
        assert!(session.native_event(
            mirror.revision,
            map_id,
            mirror.nodes[&map_id].generation,
            NativeEvent::Message as u32,
            "unlocked".to_owned(),
            20,
        ));
        let d_msg = session
            .take_and_acknowledge_delta()
            .expect("delta after message")
            .to_vec();
        mirror.apply(&d_msg);
        let msg_id = mirror.by_test_id("msg-text").expect("msg-text");
        assert_eq!(mirror.nodes[&msg_id].text, "unlocked");

        // Re-locking sets inert back to true on both inner wrapper and native view.
        let toggle_btn = mirror.by_test_id("toggle-lock").expect("toggle-lock");
        assert!(session.press(
            mirror.revision,
            toggle_btn,
            mirror.nodes[&toggle_btn].generation,
            30,
        ));
        let d_relock = session
            .take_and_acknowledge_delta()
            .expect("relock incremental delta")
            .to_vec();
        mirror.apply(&d_relock);
        assert!(mirror.nodes[&map_id].inert);
        assert!(mirror.nodes[&inner_id].inert);
    }

    #[test]
    fn native_view_late_first_mount_refreshes_stale_ancestors_after_route_pop_and_inert_unlock() {
        // Scenario A: Covered whole refresh while native view is unmounted, incremental modal pop,
        // then first conditional mount of the native view under an untouched intermediate wrapper.
        const LATE_ROUTE_MOUNT_APP: &str = r##"routes nav:
  home "/" Home:
    modal "/modal" modal Modal
  notfound NotFound

component App:
  action openModal:
    nav = push(nav, "/modal")
  action closeModal:
    nav = back(nav)
  view:
    column width="100%" height="100%":
      button press=openModal testId="open-modal":
        text "Open"
      button press=closeModal testId="close-modal":
        text "Close"
      outlet

component Home:
  state showMap = false
  action show:
    showMap = true
  view:
    column width="100%" height=260 testId="outer-wrap":
      button press=show testId="show-map":
        text "Show"
      column width="100%" height=200 testId="inner-wrap":
        if showMap:
          map-box city="sf" width=200 height=120 testId="late-map"

component Modal:
  view:
    column width="100%" height="100%" background-color="#ffffff":
      text "Covering"

component NotFound:
  view:
    text "404"
"##;
        let plan_a = compile_module_app(MANIFEST, LATE_ROUTE_MOUNT_APP);
        let mut s_a = Session::boot(
            &plan_a,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut m_a = Mirror::default();
        let d0 = s_a.take_and_acknowledge_delta().unwrap().to_vec();
        m_a.apply(&d0);
        let outer_a = m_a.by_test_id("outer-wrap").expect("outer-wrap");
        let inner_a = m_a.by_test_id("inner-wrap").expect("inner-wrap");
        assert!(m_a.by_test_id("late-map").is_none());

        // Push covering modal, force whole refresh while covered, then pop incrementally.
        let open_a = m_a.by_test_id("open-modal").expect("open-modal");
        assert!(s_a.press(m_a.revision, open_a, m_a.nodes[&open_a].generation, 10));
        let d_push = s_a.take_and_acknowledge_delta().unwrap().to_vec();
        m_a.apply(&d_push);
        assert!(s_a.set_dark(true));
        let d_whole = s_a.take_and_acknowledge_delta().unwrap().to_vec();
        m_a.apply(&d_whole);
        let has_covered_ancestor = |m: &Mirror, start: u32| -> bool {
            let mut cur = start;
            for _ in 0..256 {
                let Some(n) = m.nodes.get(&cur) else { break };
                if n.flags & super::wire::COVERED != 0 {
                    return true;
                }
                if n.parent == 0 {
                    break;
                }
                cur = n.parent;
            }
            false
        };
        assert!(has_covered_ancestor(&m_a, inner_a));

        let close_a = m_a.by_test_id("close-modal").expect("close-modal");
        assert!(s_a.press(m_a.revision, close_a, m_a.nodes[&close_a].generation, 20));
        let d_pop = s_a.take_and_acknowledge_delta().unwrap().to_vec();
        m_a.apply(&d_pop);

        // Now conditionally mount the native view for the first time: no ancestor carries COVERED/inert.
        let show_a = m_a.any_by_test_id("show-map")[0];
        assert!(s_a.press(m_a.revision, show_a, m_a.nodes[&show_a].generation, 30));
        let d_mount = s_a.take_and_acknowledge_delta().unwrap().to_vec();
        let applied_mount = m_a.apply(&d_mount);
        assert!(!applied_mount.whole);
        let late_id = m_a.by_test_id("late-map").expect("late-map mounted");
        assert!(!has_covered_ancestor(&m_a, late_id));
        assert!(!m_a.nodes[&late_id].inert);
        assert!(!m_a.nodes[&inner_a].inert);
        assert!(!m_a.nodes[&outer_a].inert);

        // Scenario B: Authored inert=true ancestor unlocked BEFORE conditional first mount under
        // an untouched intermediate wrapper.
        const LATE_INERT_APP: &str = r#"component App:
  state locked = true
  state showMap = false
  action unlock:
    locked = false
  action mountMap:
    showMap = true
  view:
    column width="100%" height="100%":
      button press=unlock testId="unlock-btn":
        text "Unlock"
      button press=mountMap testId="mount-btn":
        text "Mount"
      column inert=locked width="100%" height=220 testId="lock-wrap":
        column width="100%" height=180 testId="mid-wrap":
          column width="100%" height=160 testId="leaf-wrap":
            if showMap:
              map-box city="sf" width=200 height=120 testId="late-inert-map"
"#;
        let plan_b = compile_module_app(MANIFEST, LATE_INERT_APP);
        let mut s_b = Session::boot(
            &plan_b,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut m_b = Mirror::default();
        let db0 = s_b.take_and_acknowledge_delta().unwrap().to_vec();
        m_b.apply(&db0);
        let mid_b = m_b.any_by_test_id("mid-wrap")[0];
        let leaf_b = m_b.any_by_test_id("leaf-wrap")[0];
        assert!(m_b.nodes[&mid_b].inert);
        assert!(m_b.nodes[&leaf_b].inert);

        let unlock_b = m_b.by_test_id("unlock-btn").expect("unlock-btn");
        assert!(s_b.press(m_b.revision, unlock_b, m_b.nodes[&unlock_b].generation, 10));
        let db1 = s_b.take_and_acknowledge_delta().unwrap().to_vec();
        m_b.apply(&db1);

        let mount_b = m_b.by_test_id("mount-btn").expect("mount-btn");
        assert!(s_b.press(m_b.revision, mount_b, m_b.nodes[&mount_b].generation, 20));
        let db2 = s_b.take_and_acknowledge_delta().unwrap().to_vec();
        let applied_b = m_b.apply(&db2);
        assert!(!applied_b.whole);
        let late_b = m_b.by_test_id("late-inert-map").expect("late-inert-map");
        assert!(!m_b.nodes[&late_b].inert);
        assert!(!m_b.nodes[&mid_b].inert);
        assert!(!m_b.nodes[&leaf_b].inert);
    }

    #[test]
    fn seeded_native_view_tail_decoder_rejects_corrupt_frames() {
        assert!(decode_native_views_tail(b"EXNV").is_none());
        assert!(decode_native_views_tail(&[0u8; 16]).is_none());

        let mut valid = Vec::new();
        valid.extend_from_slice(&NATIVE_VIEW_TAIL_MAGIC.to_le_bytes());
        valid.push(1);
        valid.extend_from_slice(&0u32.to_le_bytes());
        valid.extend_from_slice(&0u32.to_le_bytes());
        assert!(decode_native_views_tail(&valid).is_some());

        // Non-canonical whole byte (2) refused.
        let mut bad_whole = valid.clone();
        bad_whole[4] = 2;
        assert!(decode_native_views_tail(&bad_whole).is_none());

        let mut trailing = valid.clone();
        trailing.push(0xAA);
        assert!(decode_native_views_tail(&trailing).is_none());

        let mut trunc = Vec::new();
        trunc.extend_from_slice(&NATIVE_VIEW_TAIL_MAGIC.to_le_bytes());
        trunc.push(0);
        trunc.extend_from_slice(&0u32.to_le_bytes());
        trunc.extend_from_slice(&1u32.to_le_bytes());
        trunc.extend_from_slice(&7u32.to_le_bytes());
        trunc.extend_from_slice(&10u32.to_le_bytes());
        trunc.extend_from_slice(b"short");
        assert!(decode_native_views_tail(&trunc).is_none());

        let mut bad_utf8 = Vec::new();
        bad_utf8.extend_from_slice(&NATIVE_VIEW_TAIL_MAGIC.to_le_bytes());
        bad_utf8.push(0);
        bad_utf8.extend_from_slice(&0u32.to_le_bytes());
        bad_utf8.extend_from_slice(&1u32.to_le_bytes());
        bad_utf8.extend_from_slice(&7u32.to_le_bytes());
        bad_utf8.extend_from_slice(&2u32.to_le_bytes());
        bad_utf8.extend_from_slice(&[0xFF, 0xFE]);
        bad_utf8.extend_from_slice(&2u32.to_le_bytes());
        bad_utf8.extend_from_slice(b"{}");
        assert!(decode_native_views_tail(&bad_utf8).is_none());

        // Duplicate upsert node IDs in one frame must be refused to match Kotlin's fail-closed parser.
        let mut dup = Vec::new();
        dup.extend_from_slice(&NATIVE_VIEW_TAIL_MAGIC.to_le_bytes());
        dup.push(0);
        dup.extend_from_slice(&0u32.to_le_bytes());
        dup.extend_from_slice(&2u32.to_le_bytes());
        for tag in [b"a".as_slice(), b"b".as_slice()] {
            dup.extend_from_slice(&7u32.to_le_bytes());
            dup.extend_from_slice(&(tag.len() as u32).to_le_bytes());
            dup.extend_from_slice(tag);
            dup.extend_from_slice(&2u32.to_le_bytes());
            dup.extend_from_slice(b"{}");
        }
        assert!(decode_native_views_tail(&dup).is_none());

        // Duplicate removal node IDs and removal+upsert overlap must both be refused.
        let mut dup_rem = Vec::new();
        dup_rem.extend_from_slice(&NATIVE_VIEW_TAIL_MAGIC.to_le_bytes());
        dup_rem.push(0);
        dup_rem.extend_from_slice(&2u32.to_le_bytes());
        dup_rem.extend_from_slice(&7u32.to_le_bytes());
        dup_rem.extend_from_slice(&7u32.to_le_bytes());
        dup_rem.extend_from_slice(&0u32.to_le_bytes());
        assert!(decode_native_views_tail(&dup_rem).is_none());

        let mut overlap = Vec::new();
        overlap.extend_from_slice(&NATIVE_VIEW_TAIL_MAGIC.to_le_bytes());
        overlap.push(0);
        overlap.extend_from_slice(&1u32.to_le_bytes());
        overlap.extend_from_slice(&7u32.to_le_bytes());
        overlap.extend_from_slice(&1u32.to_le_bytes());
        overlap.extend_from_slice(&7u32.to_le_bytes());
        overlap.extend_from_slice(&1u32.to_le_bytes());
        overlap.extend_from_slice(b"a");
        overlap.extend_from_slice(&2u32.to_le_bytes());
        overlap.extend_from_slice(b"{}");
        assert!(decode_native_views_tail(&overlap).is_none());
    }

    fn resolve_android_jar() -> Option<PathBuf> {
        let mut roots = Vec::new();
        for key in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
            if let Ok(v) = std::env::var(key) {
                roots.push(PathBuf::from(v));
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            roots.push(PathBuf::from(&home).join("Library/Android/sdk"));
            roots.push(PathBuf::from(&home).join("Android/Sdk"));
        }
        for root in roots {
            let platforms = root.join("platforms");
            let Ok(entries) = std::fs::read_dir(&platforms) else {
                continue;
            };
            let mut jars: Vec<(u32, PathBuf)> = entries
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name();
                    let s = name.to_str()?;
                    let api: u32 = s
                        .strip_prefix("android-")?
                        .split(|c| c == '.' || c == '-')
                        .next()?
                        .parse()
                        .ok()?;
                    let jar = e.path().join("android.jar");
                    (api >= 36 && jar.is_file()).then_some((api, jar))
                })
                .collect();
            jars.sort_by_key(|(api, _)| *api);
            if let Some((_, jar)) = jars.pop() {
                return Some(jar);
            }
        }
        None
    }

    fn resolve_kotlinc_and_stdlib() -> Option<(PathBuf, PathBuf)> {
        let mut candidates: Vec<PathBuf> = [
            std::env::var("KOTLINC").ok().map(PathBuf::from),
            Some(PathBuf::from(
                "/Applications/Android Studio.app/Contents/plugins/Kotlin/kotlinc/bin/kotlinc",
            )),
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".local/kotlinc/bin/kotlinc")),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let Ok(out) = Command::new("sh")
            .args(["-c", "command -v kotlinc"])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if !s.is_empty() {
                    candidates.push(PathBuf::from(s));
                }
            }
        }
        for cand in candidates {
            if !cand.is_file() {
                continue;
            }
            let resolved = std::fs::canonicalize(&cand).unwrap_or(cand);
            let stdlib = std::env::var("KOTLIN_STDLIB")
                .ok()
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .or_else(|| {
                    let prefix = resolved.parent()?.parent()?;
                    [
                        prefix.join("lib/kotlin-stdlib.jar"),
                        prefix.join("libexec/lib/kotlin-stdlib.jar"),
                    ]
                    .into_iter()
                    .find(|p| p.is_file())
                });
            if let Some(stdlib) = stdlib {
                return Some((resolved, stdlib));
            }
        }
        None
    }

    struct ScratchDir(PathBuf);
    impl Drop for ScratchDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn resolve_java_home() -> Option<PathBuf> {
        if let Ok(v) = std::env::var("JAVA_HOME") {
            let p = PathBuf::from(v);
            if p.join("bin/java").is_file() {
                return Some(p);
            }
        }
        let jbr = PathBuf::from("/Applications/Android Studio.app/Contents/jbr/Contents/Home");
        if jbr.join("bin/java").is_file() {
            return Some(jbr);
        }
        None
    }

    /// Compiles `ExactNativeViewHost.kt`, `Scene.kt`, `CanvasAccessibility.kt`, and
    /// `tests/jvm/NativeViewHost*.kt` against `android.jar` and runs all 10 Kotlin JVM suites
    /// with wire ordinals derived directly from `exact_scene::NativeEvent`.
    #[test]
    #[ignore]
    fn jvm_native_view_host_suite_runs() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let android_jar =
            resolve_android_jar().expect("set ANDROID_HOME or ANDROID_SDK_ROOT for android.jar");
        let (kotlinc, kotlin_stdlib) = resolve_kotlinc_and_stdlib()
            .expect("set KOTLINC and KOTLIN_STDLIB for Android native-view JVM tests");
        let java_home = resolve_java_home();

        let scratch = ScratchDir(
            std::env::temp_dir().join(format!("exact-android-nv-jvm-{}", std::process::id())),
        );
        let _ = std::fs::remove_dir_all(&scratch.0);
        let prod_classes = scratch.0.join("prod");
        let stub_classes = scratch.0.join("stubs");
        let test_classes = scratch.0.join("tests");
        std::fs::create_dir_all(&prod_classes).unwrap();
        std::fs::create_dir_all(&stub_classes).unwrap();
        std::fs::create_dir_all(&test_classes).unwrap();

        let stub_kt = scratch.0.join("TestStubs.kt");
        std::fs::write(
            &stub_kt,
            r#"package exact.android
class TextMeasurer
class CanvasPrimitives
class Tier2Host {
    fun clear() {}
    fun removeNode(id: Int) {}
    fun applyTail(buf: java.nio.ByteBuffer, scene: SceneState, markDirty: (Int) -> Unit) {}
    fun render(canvas: android.graphics.Canvas, node: SceneNode, l: Float, t: Float, r: Float, b: Float) {}
    fun invalidate(id: Int) {}
}
class GestureController {
    class TransformState {
        var tx: Float = 0f
        var ty: Float = 0f
        var scale: Float = 1f
        var rotateDeg: Float = 0f
        var opacity: Float = 1f
        var heightOverride: Float = Float.NaN
        fun hasNonIdentity(): Boolean =
            kotlin.math.abs(tx) > 0.01f || kotlin.math.abs(ty) > 0.01f ||
                kotlin.math.abs(scale - 1f) > 0.0005f ||
                kotlin.math.abs(rotateDeg) > 0.01f ||
                kotlin.math.abs(opacity - 1f) > 0.002f
    }
    var hiddenReorderRowId: Int = 0
    var testTransforms: Map<Int, TransformState> = emptyMap()
    fun transformFor(id: Int): TransformState? = testTransforms[id]
    fun reorderAvailableActions(id: Int): Array<String>? = null
    fun performReorderAction(id: Int, kind: Int, target: Long): Boolean = false
}
internal fun GestureController.TransformState?.heightOr(layoutHeight: Float): Float {
    val sampled = this?.heightOverride ?: return layoutHeight
    return if (sampled.isFinite() && sampled >= 0f) sampled else layoutHeight
}
class ExactCanvasView(context: android.content.Context) : android.view.View(context) {
    class ScrollAxisLock(val nodeId: Int, val axis: Int)
    class ScrollStepResult(val nextX: Float, val nextY: Float)
    var renderRootOverride: Int = 0
    var isAnnouncementSurfaceActive: () -> Boolean = { true }
    var videoLiveSpecCheck: ((Int) -> Boolean)? = null
    var nativeViewAncestorCheck: ((Int) -> Boolean)? = null
    var nativeViewSpecAncestorCheck: ((Int) -> Boolean)? = null
    var nativeViewPreLayerPunch: NativeViewPreLayerPunch? = null
    var nativeViewPunchClipOut: ((android.graphics.Canvas, Int, Float, Float, Float) -> Int)? = null
    var hasVisibleNativeViewAt: ((Float, Float) -> Boolean)? = null
    var hardwareLayerAcquireCount: Int = 0
    var invalidateCount: Int = 0
    var exposedIdsForTest: Set<Int> = emptySet()
    override fun invalidate() { invalidateCount++ }
    fun gestureTransform(id: Int): GestureController.TransformState? = null
    fun hasActiveGestureTransforms(): Boolean = false
    fun hiddenReorderRowId(): Int = 0
    fun setNativeViewTransformListener(listener: (() -> Unit)?) {}
    fun acquireHardwareLayer() { hardwareLayerAcquireCount++ }
    fun releaseHardwareLayer() { if (hardwareLayerAcquireCount > 0) hardwareLayerAcquireCount-- }
    fun exposedAccessibilityIds(): Set<Int> = exposedIdsForTest
    fun dispatchNativeViewHandoffTouch(event: android.view.MotionEvent): Boolean = false
    internal fun handleNativeGenericMotion(event: android.view.MotionEvent): Boolean = false
    companion object {
        const val PUNCH_SKIP_HIDDEN = -2
        const val SCROLL_AXIS_NONE = 0
        const val SCROLL_AXIS_Y = 1
        const val SCROLL_AXIS_X = 2
        fun exceededTouchSlop(totalDxPx: Float, totalDyPx: Float, touchSlopPx: Float): Boolean =
            totalDxPx * totalDxPx + totalDyPx * totalDyPx > touchSlopPx * touchSlopPx
        fun pickScrollAxisLock(scene: SceneState, scrollChain: IntArray, fallbackScrollId: Int, dx: Float, dy: Float): ScrollAxisLock =
            pickCanvasScrollAxisLock(scene, scrollChain, fallbackScrollId, dx, dy)
        fun accessibilityScrollAxis(node: SceneNode, forward: Boolean, preferredAxis: Int = SCROLL_AXIS_NONE): Int =
            computeCanvasAccessibilityScrollAxis(node, forward, preferredAxis)
        fun computeAccessibilityScrollStep(node: SceneNode, forward: Boolean, preferredAxis: Int = SCROLL_AXIS_NONE): ScrollStepResult? =
            computeCanvasAccessibilityScrollStep(node, forward, preferredAxis)
    }
}
"#,
        )
        .unwrap();

        // 1. Compile production Kotlin sources strictly against the real Android SDK android.jar.
        let mut compile = Command::new(&kotlinc);
        if let Some(ref jh) = java_home {
            compile.env("JAVA_HOME", jh);
        }
        let status = compile
            .args(["-jvm-target", "17", "-no-reflect", "-classpath"])
            .arg(&android_jar)
            .arg("-d")
            .arg(&prod_classes)
            .arg(&stub_kt)
            .arg(root.join("app/src/main/java/exact/android/Scene.kt"))
            .arg(root.join("app/src/main/java/exact/android/ExactPickerHostStub.kt"))
            .arg(root.join("app/src/main/java/exact/android/ScrollSnapStub.kt"))
            .arg(root.join("app/src/main/java/exact/android/SceneMetadata.kt"))
            .arg(root.join("app/src/main/java/exact/android/SceneOcclusion.kt"))
            .arg(root.join("app/src/main/java/exact/android/CanvasTouchMath.kt"))
            .arg(root.join("app/src/main/java/exact/android/CanvasHitTest.kt"))
            .arg(root.join("app/src/main/java/exact/android/CanvasMotion.kt"))
            .arg(root.join("app/src/main/java/exact/android/ExactTransformsStub.kt"))
            .arg(root.join("app/src/main/java/exact/android/LayoutMotionStub.kt"))
            .arg(root.join("app/src/main/java/exact/android/ParagraphStub.kt"))
            .arg(root.join("app/src/main/java/exact/android/LiveRegionTracker.kt"))
            .arg(root.join("app/src/main/java/exact/android/CanvasAccessibility.kt"))
            .arg(root.join("app/src/main/java/exact/android/nativeviews/ExactNativeApi.kt"))
            .arg(root.join("app/src/main/java/exact/android/nativeviews/ExactNativeViewWire.kt"))
            .arg(root.join("app/src/main/java/exact/android/nativeviews/NativePlacement.kt"))
            .arg(root.join("app/src/main/java/exact/android/nativeviews/NativeViewGeometry.kt"))
            .arg(root.join("app/src/main/java/exact/android/nativeviews/NativeViewBackdrop.kt"))
            .arg(root.join("app/src/main/java/exact/android/nativeviews/OcclusionSyncCache.kt"))
            .arg(root.join("app/src/main/java/exact/android/nativeviews/ExactNativeViewHost.kt"))
            .output()
            .expect("invoke kotlinc for prod sources");
        assert!(
            status.status.success(),
            "kotlinc prod failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&status.stdout),
            String::from_utf8_lossy(&status.stderr)
        );

        // 2. Compile JVM framework shims (Matrix + View/FrameLayout/Canvas/Accessibility stubs).
        let javac_bin = java_home
            .as_ref()
            .map(|h| h.join("bin/javac"))
            .unwrap_or_else(|| PathBuf::from("javac"));
        let mut java_stubs = vec![root.join("tests/jvm/stubs/android/graphics/Matrix.java")];
        fn collect_java_files(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let p = entry.unwrap().path();
                if p.is_dir() {
                    collect_java_files(&p, out);
                } else if p.extension().is_some_and(|e| e == "java") {
                    out.push(p);
                }
            }
        }
        collect_java_files(&root.join("tests/jvm/nv_stubs"), &mut java_stubs);
        java_stubs.sort();
        let mut javac = Command::new(&javac_bin);
        javac
            .args(["--release", "17", "-cp"])
            .arg(&android_jar)
            .arg("-d")
            .arg(&stub_classes);
        for s in &java_stubs {
            javac.arg(s);
        }
        let stub_out = javac.output().expect("invoke javac for JVM stubs");
        assert!(
            stub_out.status.success(),
            "javac JVM stubs failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&stub_out.stdout),
            String::from_utf8_lossy(&stub_out.stderr)
        );

        // 3. Compile JVM test suites against stubs + compiled production classes + android.jar.
        let test_cp = format!(
            "{}:{}:{}",
            stub_classes.display(),
            prod_classes.display(),
            android_jar.display()
        );
        let mut test_compile = Command::new(&kotlinc);
        if let Some(ref jh) = java_home {
            test_compile.env("JAVA_HOME", jh);
        }
        let test_status = test_compile
            .args(["-jvm-target", "17", "-no-reflect", "-classpath"])
            .arg(&test_cp)
            .arg(format!("-Xfriend-paths={}", prod_classes.display()))
            .arg("-d")
            .arg(&test_classes)
            .arg(root.join("tests/jvm/NativeViewHostTest.kt"))
            .arg(root.join("tests/jvm/NativeViewOcclusionAndLifecycleTest.kt"))
            .arg(root.join("tests/jvm/NativeViewHostLifecycleTest.kt"))
            .arg(root.join("tests/jvm/NativeViewHardeningTest.kt"))
            .output()
            .expect("invoke kotlinc for JVM tests");
        assert!(
            test_status.status.success(),
            "kotlinc tests failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&test_status.stdout),
            String::from_utf8_lossy(&test_status.stderr)
        );

        let java_bin = java_home
            .as_ref()
            .map(|h| h.join("bin/java"))
            .unwrap_or_else(|| PathBuf::from("java"));
        let cp = format!(
            "{}:{}:{}:{}:{}",
            test_classes.display(),
            prod_classes.display(),
            stub_classes.display(),
            kotlin_stdlib.display(),
            android_jar.display()
        );
        let ordinals = [
            NativeEvent::Activate as u32,
            NativeEvent::Focus as u32,
            NativeEvent::Blur as u32,
            NativeEvent::Key as u32,
            NativeEvent::HoverEnter as u32,
            NativeEvent::HoverLeave as u32,
            NativeEvent::ControlChange as u32,
            NativeEvent::Load as u32,
            NativeEvent::Message as u32,
            NativeEvent::Submit as u32,
        ];
        let run = Command::new(&java_bin)
            .arg("-cp")
            .arg(&cp)
            .arg("exact.android.NativeViewHostTest")
            .args(ordinals.iter().map(u32::to_string))
            .output()
            .expect("invoke java");
        assert!(
            run.status.success(),
            "NativeViewHostTest failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
    }
}

#[test]
fn kotlin_native_event_wire_ordinals_and_kind_match_scene_schema_p3_p11() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let api_kt = std::fs::read_to_string(
        root.join("app/src/main/java/exact/android/nativeviews/ExactNativeApi.kt"),
    )
    .expect("read ExactNativeApi.kt");
    let scene_kt = std::fs::read_to_string(root.join("app/src/main/java/exact/android/Scene.kt"))
        .expect("read Scene.kt");
    assert!(
        scene_kt
            .lines()
            .any(|line| line.trim() == "const val KIND_NATIVE_VIEW = 9"),
        "Scene.kt must keep KIND_NATIVE_VIEW == 9"
    );
    let schema_raw = std::fs::read_to_string(root.join("../../scene/tables/scene.json"))
        .expect("read scene/tables/scene.json");
    let schema: serde_json::Value =
        serde_json::from_str(&schema_raw).expect("parse scene/tables/scene.json");
    let entries = schema["native_events"]
        .as_array()
        .expect("scene.json native_events array");
    let mut ordinals = std::collections::BTreeMap::<String, u64>::new();
    for pair in entries {
        let arr = pair.as_array().expect("native_events [name, id] pair");
        let name = arr[0].as_str().expect("event name").to_owned();
        let id = arr[1].as_u64().expect("event ordinal");
        ordinals.insert(name, id);
    }
    for (kt_const, schema_key) in [
        ("WIRE_ACTIVATE", "activate"),
        ("WIRE_FOCUS", "focus"),
        ("WIRE_BLUR", "blur"),
        ("WIRE_KEY", "key"),
        ("WIRE_HOVER_ENTER", "hover-enter"),
        ("WIRE_HOVER_LEAVE", "hover-leave"),
        ("WIRE_CONTROL_CHANGE", "control-change"),
        ("WIRE_LOAD", "load"),
        ("WIRE_MESSAGE", "message"),
        ("WIRE_SUBMIT", "submit"),
    ] {
        let expected = *ordinals
            .get(schema_key)
            .unwrap_or_else(|| panic!("scene.json missing native_events.{schema_key}"));
        let decl = format!("const val {kt_const} = {expected}");
        assert!(
            api_kt.lines().any(|line| line.trim() == decl),
            "ExactNativeApi.kt missing exact line `{decl}` matching scene/tables/scene.json"
        );
    }
    #[cfg(exact_native)]
    {
        assert_eq!(
            ordinals["activate"],
            exact_scene::NativeEvent::Activate as u64
        );
        assert_eq!(ordinals["focus"], exact_scene::NativeEvent::Focus as u64);
        assert_eq!(ordinals["blur"], exact_scene::NativeEvent::Blur as u64);
        assert_eq!(ordinals["key"], exact_scene::NativeEvent::Key as u64);
        assert_eq!(
            ordinals["hover-enter"],
            exact_scene::NativeEvent::HoverEnter as u64
        );
        assert_eq!(
            ordinals["hover-leave"],
            exact_scene::NativeEvent::HoverLeave as u64
        );
        assert_eq!(
            ordinals["control-change"],
            exact_scene::NativeEvent::ControlChange as u64
        );
        assert_eq!(ordinals["load"], exact_scene::NativeEvent::Load as u64);
        assert_eq!(
            ordinals["message"],
            exact_scene::NativeEvent::Message as u64
        );
        assert_eq!(ordinals["submit"], exact_scene::NativeEvent::Submit as u64);
    }
}

#[cfg(not(all(exact_native, exact_native_views)))]
#[test]
fn seeded_unlinked_native_view_plan_fails_closed_without_exact_native_views_cfg() {
    let manifest = r#"{"name":"MapDemo","app":{"id":"dev.exact.mapdemo","name":"MapDemo"},"modules":["map-box"]}"#;
    let source = r#"component App:
  view:
    column width="100%" height="100%":
      map-box city="sf" width=240 height=160
"#;
    let plan = compile_module_app(manifest, source);
    let err = exact_android::Session::boot(
        &plan,
        1,
        exact_engine_api::Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        exact_engine_api::SafeAreaInsets::default(),
        exact_android::FixedMeasure,
    )
    .err()
    .expect("plan with NativeView must fail closed without --cfg exact_native_views");
    assert!(err.contains("exact_native_views"), "{err}");
}

#[test]
fn plain_plan_does_not_enable_native_views() {
    let plain = contract::compile(
        r#"component App:
  view:
    column width="100%" height="100%":
      text "Hello"
"#,
    )
    .unwrap();
    assert!(!exact_core_link::plan_uses_native_views(&plain));
}

#[test]
fn build_script_uses_positional_args_for_all_optional_kotlin_sources_and_stub_omits_companion() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let build_sh = std::fs::read_to_string(root.join("build.sh")).unwrap();
    assert!(
        !build_sh.contains("kt_sources"),
        "build.sh must append every optional Kotlin source via `set -- \"$@\"`, never dead $kt_sources"
    );
    for required in [
        "ibex/ExactIbexBoot.kt",
        "transforms/ExactTransforms.kt",
        "links/ExactExternalLink.kt",
        "colours/ExactDynamicPalette.kt",
        "vectors/ExactVectorRenderer.kt",
    ] {
        let needle = format!(
            "set -- \"$@\" \"$root/android/hybrid/app/src/main/java/exact/android/{required}\""
        );
        assert!(
            build_sh.contains(&needle),
            "build.sh missing positional append for {required}"
        );
    }
    let stub = std::fs::read_to_string(
        root.join("app/src/main/java/exact/android/ExactNativeViewHostStub.kt"),
    )
    .unwrap();
    assert!(
        !stub.contains("class ") && !stub.contains("object ") && !stub.contains("= {"),
        "ExactNativeViewHostStub.kt must declare only inline functions (zero stub classes or lambdas) so D8 fallback builds emit zero native-view classes"
    );
}
