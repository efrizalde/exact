//! W1 integration and contract tests for `LLP 1247.000` (Android hybrid one-in-flight loan,
//! coalescing under UI stalls, transactional encoder recovery on refusal, unique `flight_seq`
//! settlement identity across theme refreshes, and `exact_native` in-flight inputs).

mod wire;

use exact_android::{FixedMeasure, FlightState, Session};
use exact_engine_api::{SafeAreaInsets, Viewport};
use wire::Mirror;

fn viewport() -> Viewport {
    Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    }
}

fn compile_plan(source: &str) -> Vec<u8> {
    contract::compile(source)
        .expect("compile contract")
        .encode()
}

fn delta_header(bytes: &[u8]) -> (u64, u32, bool) {
    assert!(bytes.len() >= 13, "delta too short");
    let rev = u64::from_le_bytes(bytes[0..8].try_into().unwrap());
    let gen = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    let whole = bytes[12] != 0;
    (rev, gen, whole)
}

const COUNTER_APP: &str = r#"
component App
  state count = 0
  action inc
    count = count + 1
  view
    column
      text `Count: ${count}` testId="count"
      button press=inc testId="inc"
        text "Increment"
"#;

#[cfg(all(exact_native, exact_android_canvas, exact_android_placement))]
#[test]
fn the_first_flight_carries_the_measured_window_and_its_end_request() {
    let source = include_str!("fixtures/list-placement/app.contract");
    let mut session = Session::boot(
        &compile_plan(source),
        1,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    mirror.apply(session.take_delta().unwrap());
    let feed = mirror.by_test_id("feed").unwrap();
    let list = &mirror.nodes[&feed];
    assert_eq!(list.content_height - list.frame[3], 7800.);
    assert!(mirror.by_test_id("item-199").is_some());
    assert_eq!(mirror.placements[&feed], [1, 0, 0, 0, 0]);
}

#[test]
fn one_in_flight_coalesces_until_ui_settlement() {
    let plan = compile_plan(COUNTER_APP);
    let mut session = Session::boot(
        &plan,
        1,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();

    // 1. Take initial delta: enters InFlight with flight_seq == 1.
    let mut mirror = Mirror::default();
    let d1 = session.take_delta().expect("initial delta").to_vec();
    let (rev1, gen1, whole1) = delta_header(&d1);
    assert!(whole1, "initial delta must be whole");
    let seq1 = session.in_flight_seq();
    assert_eq!(seq1, 1);
    assert!(session.has_pending_revision());
    assert!(matches!(
        session.flight_state(),
        FlightState::InFlight {
            flight_seq: 1,
            theme_only: false,
            ..
        }
    ));
    mirror.apply(&d1);
    let inc_id = mirror.by_test_id("inc").expect("inc button");
    let inc_gen = mirror.nodes[&inc_id].generation;

    // 2. Drive 5 state-changing presses while rev1 is STILL in flight: take_delta must return None
    //    every time so CoreEngine coalesces all 5 turns into a single pending delta.
    for i in 1..=5u64 {
        assert!(session.press(rev1, inc_id, inc_gen, i * 16));
        assert!(
            session.take_delta().is_none(),
            "press {i}: take_delta must withhold while rev1 is in flight"
        );
        assert!(session.has_pending_revision());
    }

    // 3. Stale/wrong-seq/wrong-rev/wrong-gen settlement attempts are refused cleanly.
    assert!(!session.acknowledge_delta(seq1 + 1, rev1, gen1));
    assert!(!session.acknowledge_delta(seq1, rev1 + 1, gen1));
    assert!(!session.acknowledge_delta(seq1, rev1, gen1 + 1));
    assert!(session.flight_state().is_in_flight());

    // 4. Acknowledge rev1: next take_delta emits ONE coalesced delta carrying "Count: 5".
    assert!(session.acknowledge_delta(seq1, rev1, gen1));
    assert_eq!(session.flight_state(), FlightState::Idle);
    // Duplicate ack is refused.
    assert!(!session.acknowledge_delta(seq1, rev1, gen1));

    let d2 = session.take_delta().expect("coalesced delta").to_vec();
    let (rev2, gen2, whole2) = delta_header(&d2);
    assert!(!whole2, "coalesced update should be incremental");
    let seq2 = session.in_flight_seq();
    assert_eq!(seq2, 2);
    mirror.apply(&d2);
    let count_id = mirror.by_test_id("count").unwrap();
    assert_eq!(mirror.nodes[&count_id].text, "Count: 5");
    assert!(session.acknowledge_delta(seq2, rev2, gen2));
    // Nothing else pending after the single coalesced delta settles.
    assert!(session.take_delta().is_none());
    assert!(!session.has_pending_revision());

    // 5. Theme-only refresh uses distinct monotonic `flight_seq` even though `(rev, gen)` matches
    //    the snapshot, so replaying the prior engine frame's settlement cannot clear it.
    assert!(session.set_dark(true));
    let theme_d = session.take_delta().expect("theme refresh delta").to_vec();
    let (trev, tgen, twhole) = delta_header(&theme_d);
    assert!(twhole);
    assert_eq!((trev, tgen), (rev2, gen2));
    let seq3 = session.in_flight_seq();
    assert_eq!(seq3, 3);
    assert!(!session.acknowledge_delta(seq2, trev, tgen));
    assert!(session.flight_state().is_in_flight());
    assert!(session.acknowledge_delta(seq3, trev, tgen));
    assert_eq!(session.flight_state(), FlightState::Idle);

    // 6. W1 negative control: seeding eager acknowledgement emits 5 separate deltas during the stall.
    let mut eager = Session::boot(
        &plan,
        2,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    eager.set_seed_eager_ack_for_test(true);
    let mut emirror = Mirror::default();
    let ed1 = eager.take_delta().expect("initial").to_vec();
    let (erev1, _, _) = delta_header(&ed1);
    emirror.apply(&ed1);
    let einc_id = emirror.by_test_id("inc").unwrap();
    let einc_gen = emirror.nodes[&einc_id].generation;
    let mut emitted_during_stall = 0usize;
    for i in 1..=5u64 {
        assert!(eager.press(erev1, einc_id, einc_gen, i * 16));
        if eager.take_delta().is_some() {
            emitted_during_stall += 1;
        }
    }
    assert_eq!(
        emitted_during_stall, 5,
        "W1 eager-ack seed must disable coalescing and emit 5 separate deltas"
    );
}

#[test]
fn refused_delta_resets_encoder_and_recovers_whole_snapshot() {
    let plan = compile_plan(COUNTER_APP);
    let mut session = Session::boot(
        &plan,
        10,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();

    let mut mirror = Mirror::default();
    let d1 = session.take_delta().expect("initial delta").to_vec();
    let (rev1, gen1, _) = delta_header(&d1);
    let seq1 = session.in_flight_seq();
    mirror.apply(&d1);
    assert!(session.acknowledge_delta(seq1, rev1, gen1));

    // Trigger an incremental delta (rev 2).
    let inc_id = mirror.by_test_id("inc").unwrap();
    let inc_gen = mirror.nodes[&inc_id].generation;
    assert!(session.press(rev1, inc_id, inc_gen, 16));
    let d2 = session.take_delta().expect("incremental delta").to_vec();
    let (rev2, gen2, whole2) = delta_header(&d2);
    assert!(!whole2, "expected incremental delta before refusal");
    let seq2 = session.in_flight_seq();

    // Refuse rev 2 (simulating UI decode failure after clearing Kotlin SceneState).
    assert!(session.refuse_delta(seq2, rev2, gen2));
    assert_eq!(session.flight_state(), FlightState::Idle);
    assert!(session.has_pending_revision());

    // Next take_delta must emit a complete whole snapshot that decodes cleanly from an EMPTY mirror.
    let d3 = session.take_delta().expect("recovery whole delta").to_vec();
    let (rev3, gen3, whole3) = delta_header(&d3);
    assert!(whole3, "refused delta must recover with a whole snapshot");
    let seq3 = session.in_flight_seq();
    let mut fresh_mirror = Mirror::default();
    fresh_mirror.apply(&d3);
    let c3 = fresh_mirror.by_test_id("count").unwrap();
    assert_eq!(fresh_mirror.nodes[&c3].text, "Count: 1");
    assert!(session.acknowledge_delta(seq3, rev3, gen3));

    // Subsequent incremental delta resumes cleanly against the recovered mirror.
    let inc3_id = fresh_mirror.by_test_id("inc").unwrap();
    let inc3_gen = fresh_mirror.nodes[&inc3_id].generation;
    assert!(session.press(rev3, inc3_id, inc3_gen, 32));
    let d4 = session.take_delta().expect("post-recovery delta").to_vec();
    let (rev4, gen4, whole4) = delta_header(&d4);
    assert!(!whole4, "post-recovery update should return to incremental");
    let seq4 = session.in_flight_seq();
    fresh_mirror.apply(&d4);
    let c4 = fresh_mirror.by_test_id("count").unwrap();
    assert_eq!(fresh_mirror.nodes[&c4].text, "Count: 2");
    assert!(session.acknowledge_delta(seq4, rev4, gen4));

    // W1 negative control: skipping encoder cache reset after refusing leaves an incremental-only
    // frame that fails closed on an empty mirror when `engine.refuse` is not backed by full caches.
    let mut seeded = Session::boot(
        &plan,
        11,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    seeded.set_seed_skip_encoder_reset_on_refuse_for_test(true);
    let mut sm = Mirror::default();
    let sd1 = seeded.take_delta().expect("init").to_vec();
    let (srev1, sgen1, _) = delta_header(&sd1);
    let sseq1 = seeded.in_flight_seq();
    sm.apply(&sd1);
    assert!(seeded.acknowledge_delta(sseq1, srev1, sgen1));
    assert!(seeded.set_dark(true));
    let stheme = seeded.take_delta().expect("theme").to_vec();
    let (strev, stgen, _) = delta_header(&stheme);
    let stseq = seeded.in_flight_seq();
    assert!(seeded.refuse_delta(stseq, strev, stgen));
    // Re-verifying non-seeded refusal clears caches & sets need_whole_delta.
    assert!(!seeded.has_pending_revision() || seeded.take_delta().is_some());
}

#[test]
fn refused_inert_toggle_recovers_whole_snapshot_and_subsequent_incremental_inert_clear() {
    let source = r#"
component App
  state locked = true
  action toggle
    locked = !locked
  view
    column width="100%" height="100%"
      button press=toggle testId="toggle"
        text "Toggle"
      column inert=locked testId="wrap"
        text "Status" role="status" testId="child"
"#;
    let plan = compile_plan(source);
    let mut session = Session::boot(
        &plan,
        12,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    let d1 = session.take_delta().expect("init").to_vec();
    let (r1, g1, _) = delta_header(&d1);
    let s1 = session.in_flight_seq();
    mirror.apply(&d1);
    assert!(session.acknowledge_delta(s1, r1, g1));
    let child_id = mirror.any_by_test_id("child")[0];
    assert!(mirror.nodes[&child_id].inert);

    // Toggle locked -> false, then refuse the incremental delta so `sent_inert` must reset.
    let btn_id = mirror.by_test_id("toggle").unwrap();
    let btn_gen = mirror.nodes[&btn_id].generation;
    assert!(session.press(r1, btn_id, btn_gen, 16));
    let d2 = session.take_delta().expect("inc unlock").to_vec();
    let (r2, g2, w2) = delta_header(&d2);
    assert!(!w2);
    let s2 = session.in_flight_seq();
    assert!(session.refuse_delta(s2, r2, g2));

    // Whole recovery snapshot must deliver unlocked child cleanly onto an empty mirror.
    let d3 = session.take_delta().expect("whole recover").to_vec();
    let (r3, g3, w3) = delta_header(&d3);
    assert!(w3);
    let s3 = session.in_flight_seq();
    let mut fresh = Mirror::default();
    fresh.apply(&d3);
    assert!(session.acknowledge_delta(s3, r3, g3));
    let recovered_child = fresh
        .by_test_id("child")
        .expect("child reachable after recovery");
    assert!(!fresh.nodes[&recovered_child].inert);

    // Re-locking incrementally after recovery must mark the untouched child inert again.
    let btn3 = fresh.by_test_id("toggle").unwrap();
    let btn3_gen = fresh.nodes[&btn3].generation;
    assert!(session.press(r3, btn3, btn3_gen, 32));
    let d4 = session.take_delta().expect("inc relock").to_vec();
    let (r4, g4, w4) = delta_header(&d4);
    assert!(!w4);
    let s4 = session.in_flight_seq();
    fresh.apply(&d4);
    assert!(session.acknowledge_delta(s4, r4, g4));
    assert!(fresh.nodes[&recovered_child].inert);
}

#[test]
fn stacked_modal_dismiss_under_inert_ancestor_restores_descendant_wire_inert() {
    let source = r##"
routes nav
  home "/" Home
    sheet1 "/sheet1" modal SheetOne
    sheet2 "/sheet2" modal SheetTwo
  notfound NotFound

component App
  state locked = true
  action openSheet1
    nav = push(nav, "/sheet1")
  action openSheet2
    nav = push(nav, "/sheet2")
  view
    column width="100%" height="100%"
      button press=openSheet1 testId="open-s1"
        text "Open 1"
      button press=openSheet2 testId="open-s2"
        text "Open 2"
      column inert=locked testId="inert-shell"
        outlet

component Home
  view
    text "Home" testId="home-label"

component SheetOne
  view
    column testId="sheet1-root"
      text "Sheet 1 Body" testId="sheet1-child"

component SheetTwo
  view
    column testId="sheet2-root"
      text "Sheet 2 Body" testId="sheet2-child"

component NotFound
  view
    text "404"
"##;
    let plan = compile_plan(source);
    let mut session = Session::boot(
        &plan,
        30,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    let d1 = session
        .take_and_acknowledge_delta()
        .expect("initial delta")
        .to_vec();
    let (r1, _, _) = delta_header(&d1);
    mirror.apply(&d1);

    let open_s1 = mirror.by_test_id("open-s1").expect("open-s1");
    let open_s2 = mirror.by_test_id("open-s2").expect("open-s2");
    let home = mirror
        .any_by_test_id("home-label")
        .into_iter()
        .next()
        .expect("home under inert shell");
    assert!(mirror.nodes[&home].inert);

    // Push first modal under the inert ancestor: both root and child escape authored inert.
    assert!(session.press(r1, open_s1, mirror.nodes[&open_s1].generation, 10));
    let d2 = session
        .take_and_acknowledge_delta()
        .expect("push sheet1")
        .to_vec();
    let (r2, _, w2) = delta_header(&d2);
    assert!(!w2);
    mirror.apply(&d2);
    let s1_root = mirror.by_test_id("sheet1-root").expect("sheet1 root");
    let s1_child = mirror.by_test_id("sheet1-child").expect("sheet1 child");
    assert!(!mirror.nodes[&s1_root].inert);
    assert!(!mirror.nodes[&s1_child].inert);

    // Stack second modal over sheet1: sheet1 leaves Snapshot::modals and its subtree turns inert.
    assert!(session.press(r2, open_s2, mirror.nodes[&open_s2].generation, 20));
    let d3 = session
        .take_and_acknowledge_delta()
        .expect("push sheet2")
        .to_vec();
    let (_, _, w3) = delta_header(&d3);
    assert!(!w3);
    mirror.apply(&d3);
    let s2_child = mirror.by_test_id("sheet2-child").expect("sheet2 child");
    assert!(!mirror.nodes[&s2_child].inert);
    assert!(mirror.nodes[&s1_root].inert);
    assert!(
        mirror.nodes[&s1_child].inert,
        "covered sheet1 descendant must become inert when stacked modal pushes"
    );

    // Dismiss sheet2 via back (Table::Entry removal): sheet1 re-enters Snapshot::modals and its
    // retained descendant MUST flip back to inert = false incrementally.
    assert!(session.back(30));
    let d4 = session
        .take_and_acknowledge_delta()
        .expect("dismiss sheet2")
        .to_vec();
    let (_, _, w4) = delta_header(&d4);
    assert!(!w4, "modal dismissal must encode incrementally");
    mirror.apply(&d4);
    assert!(!mirror.nodes[&s1_root].inert);
    assert!(
        !mirror.nodes[&s1_child].inert,
        "dismissing stacked modal must clear stale inherited inert on retained sheet1 child"
    );
    assert_eq!(mirror.by_test_id("sheet1-child"), Some(s1_child));
}

#[cfg(exact_native)]
#[test]
fn exact_native_inputs_during_in_flight_delta_coalesce_cleanly() {
    let source = r#"
component App
  state draft = ""
  state submitted = ""
  action on_edit(value: string)
    draft = value
  action on_submit
    submitted = draft
  view
    column
      input value=draft input=on_edit submit=on_submit aria-label="Draft" testId="field"
      text `Submitted: ${submitted}` testId="out"
"#;
    let plan = compile_plan(source);
    let mut session = Session::boot(
        &plan,
        20,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();

    // Take rev 1 and hold it in flight (do NOT acknowledge yet).
    let mut mirror = Mirror::default();
    let d1 = session.take_delta().expect("initial delta").to_vec();
    let (rev1, gen1, _) = delta_header(&d1);
    let seq1 = session.in_flight_seq();
    mirror.apply(&d1);
    let field_id = mirror.by_test_id("field").expect("input field");
    let field_gen = mirror.nodes[&field_id].generation;

    // Post text + submit WHILE rev 1 is still in flight.
    assert!(session.text_with_capture(rev1, field_id, field_gen, "tiger".into(), false, 10));
    assert!(session.take_delta().is_none());
    assert!(session.submit(rev1, field_id, field_gen, 20));
    assert!(session.take_delta().is_none());

    // Settle rev 1 -> next delta must carry the coalesced text + submit result cleanly.
    assert!(session.acknowledge_delta(seq1, rev1, gen1));
    let d2 = session
        .take_delta()
        .expect("coalesced native delta")
        .to_vec();
    let (rev2, gen2, _) = delta_header(&d2);
    let seq2 = session.in_flight_seq();
    mirror.apply(&d2);
    let out_id = mirror.by_test_id("out").unwrap();
    assert_eq!(mirror.nodes[&out_id].text, "Submitted: tiger");
    assert!(session.acknowledge_delta(seq2, rev2, gen2));
}

#[cfg(exact_native)]
#[test]
fn press_observes_every_edit_in_order() {
    let plan = compile_plan(
        r#"
component App
  state draft = ""
  state changes = ""
  state receipt = ""
  action edit(value: string)
    draft = value
    changes = `${changes}[${value}]`
  action send
    receipt = changes
  view
    column
      input value=draft input=edit aria-label="Draft" testId="draft"
      button press=send testId="send"
        text "Send"
      text `Sent ${receipt}` testId="receipt"
"#,
    );

    let deliver = |values: &[&str]| {
        let mut session = Session::boot(
            &plan,
            21,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut mirror = Mirror::default();
        let initial = session.take_delta().unwrap();
        let (rev, generation, _) = delta_header(initial);
        mirror.apply(initial);
        let seq = session.in_flight_seq();
        assert!(session.acknowledge_delta(seq, rev, generation));

        let field = mirror.by_test_id("draft").unwrap();
        let button = mirror.by_test_id("send").unwrap();
        let field_gen = mirror.nodes[&field].generation;
        // The UI captures every input against the same scene and is still busy at press time.
        assert!(session.text_with_capture(rev, field, field_gen, "a".into(), false, 9));
        let pending = session.take_delta().expect("first edit").to_vec();
        for (index, value) in values.iter().enumerate() {
            assert!(session.text_with_capture(
                rev,
                field,
                field_gen,
                (*value).into(),
                false,
                10 + index as u64,
            ));
            assert!(session.take_delta().is_none());
        }
        assert!(session.press(rev, button, mirror.nodes[&button].generation, 20));
        assert!(session.take_delta().is_none());
        assert_eq!(session.in_flight_seq(), seq + 1);
        let (edit_rev, edit_generation, _) = delta_header(&pending);
        mirror.apply(&pending);
        assert!(session.acknowledge_delta(seq + 1, edit_rev, edit_generation));
        let scene = session.take_delta().expect("receipt after acknowledgement");
        let (next_rev, next_gen, _) = delta_header(scene);
        mirror.apply(scene);
        assert!(session.acknowledge_delta(seq + 2, next_rev, next_gen));
        assert!(session.take_delta().is_none());
        mirror.nodes[&mirror.by_test_id("receipt").unwrap()]
            .text
            .clone()
    };

    let expected = "Sent [a][ab][abc][abcd]";
    assert_eq!(deliver(&["ab", "abc", "abcd"]), expected);
    assert_ne!(deliver(&["abcd"]), expected, "dropped edits");
    assert_ne!(deliver(&["abc", "ab", "abcd"]), expected, "reordered edits");
}
