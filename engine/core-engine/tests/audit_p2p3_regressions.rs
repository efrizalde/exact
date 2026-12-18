//! Engine regressions across input, session state and scene publication (LLP 1190).
use exact_core_engine::{CoreEngine, HostInputs, Lifecycle};
use exact_engine_api::*;
use exact_scene::Snapshot;

const VIEWPORT: Viewport = Viewport {
    width: 320.,
    height: 240.,
    font: 16.,
};

struct Fixed;
impl StyledPlatform for Fixed {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
        let size = r.runs[0].style.font_size;
        Metrics::new((text.len() as f32) * (size / 2.), size, size * 0.75)
    }
}

fn host(viewport: Viewport) -> HostInputs {
    HostInputs {
        viewport,
        platform: Box::new(Fixed),
        column: exact_core_plan::StyleColumn::Web,
    }
}

fn ack(engine: &mut CoreEngine, rev: &Revision) {
    let h = rev.header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
}

fn find_node(engine: &mut CoreEngine, test_id: &str) -> u32 {
    let Ok(Answered::Node(Some(id))) = engine.sync(Question::Find {
        test_id: test_id.into(),
    }) else {
        panic!("missing node with testId={test_id:?}");
    };
    id
}

#[test]
fn non_list_scroll_and_mismatched_list_archetypes_never_pair() {
    // Trigger 1: plain scroll container (not a virtualized List) swapping conditional children
    // must emit zero `replaces` even when RowPairConfig is opted in.
    let plain_scroll = r#"component App
  state toggle = false
  action flip
    toggle = !toggle
  view
    column width=320 height=240
      button "Flip" press=flip testId="flip" height=32
      scroll width=320 height=160
        if !toggle
          column height=40
            button "Action" press=flip height=32
        if toggle
          column height=40
            box height=32
"#;
    let plan = contract::compile(plain_scroll).unwrap();
    let mut engine = CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    #[cfg(not(target_os = "android"))]
    engine.set_row_pairs(Some(exact_core_engine::RowPairConfig::DEFAULT));
    engine.open("/").unwrap();
    let mut snap = Snapshot::default();
    let r0 = engine.take_revision().unwrap().unwrap();
    snap.apply(&r0).unwrap();
    ack(&mut engine, &r0);

    let flip = find_node(&mut engine, "flip");
    assert_eq!(engine.post(Event::Press { node: flip }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let r1 = engine.take_revision().unwrap().unwrap();
    assert_eq!(r1.header.whole, 0);
    assert!(
        r1.replaces.is_empty(),
        "non-list ScrollView children must never emit replaces, got {:?}",
        r1.replaces
    );
    snap.apply(&r1).unwrap();
    ack(&mut engine, &r1);

    // Trigger 2: virtualized list swapping rows with mismatched archetypes (`button` vs `box`)
    // must emit zero replaces under both `exact_native=false` and `exact_native=true`.
    let mismatched = r#"component App
  state mode = 0
  state rowsA: number[] = range(30)
  state rowsB: number[] = range(30)
  action swap
    mode = mode == 0 ? 1 : 0
  view
    column width=320 height=240
      button "Swap" press=swap testId="swap" height=32
      list virtualized=true height=120 width=320 estimated-item-height=30
        for i in (mode == 0 ? rowsA : rowsB) key=`${mode}-${i}`
          row height=30
            if mode == 0
              button "Tap" press=swap height=24
            if mode == 1
              box height=24
"#;
    let plan2 = contract::compile(mismatched).unwrap();
    let mut engine2 = CoreEngine::new(&plan2, 2, host(VIEWPORT)).unwrap();
    #[cfg(not(target_os = "android"))]
    engine2.set_row_pairs(Some(exact_core_engine::RowPairConfig::DEFAULT));
    engine2.open("/").unwrap();
    let mut snap2 = Snapshot::default();
    let r0 = engine2.take_revision().unwrap().unwrap();
    snap2.apply(&r0).unwrap();
    ack(&mut engine2, &r0);

    let swap = find_node(&mut engine2, "swap");
    assert_eq!(engine2.post(Event::Press { node: swap }), Verdict::Queued);
    assert_eq!(engine2.run(), Verdict::Accepted);
    let r1 = engine2.take_revision().unwrap().unwrap();
    assert_eq!(r1.header.whole, 0);
    assert!(
        r1.replaces.is_empty(),
        "mismatched button vs box row archetypes must never pair, got {:?}",
        r1.replaces
    );
}

#[test]
fn virtual_list_replace_revives_suffix_zero_height_row_when_head_drops() {
    let src = r#"type Row = {
  id: string,
  h: number,
}

component App
  state rows: Row[] = [
    Row(id="r0", h=30), Row(id="r1", h=30), Row(id="r2", h=30),
    Row(id="r3", h=30), Row(id="r4", h=30), Row(id="r5", h=30),
    Row(id="r6", h=30), Row(id="r7", h=30), Row(id="r8", h=30),
    Row(id="r9", h=30)
  ]
  action appendZero
    rows = rows.concat([Row(id="c", h=0)])
  action dropFirstAndGrowC
    rows = rows.slice(1, 10).concat([Row(id="c", h=90)])
  view
    column width=200 height=160
      button "Append" press=appendZero testId="append" height=20
      button "Grow" press=dropFirstAndGrowC testId="grow" height=20
      list virtualized=true height=100 width=200 estimated-item-height=30 testId="list"
        for item in rows key=item.id
          box height=item.h width=200
            if item.h > 0
              text item.id
"#;
    let plan = contract::compile(src).unwrap();
    let mut engine = CoreEngine::new(&plan, 3, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let r0 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r0);

    let append = find_node(&mut engine, "append");
    let grow = find_node(&mut engine, "grow");
    let list = find_node(&mut engine, "list");

    // Step 2: append row "c" with 0px height (stored in self.suffix).
    assert_eq!(engine.post(Event::Press { node: append }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    if let Some(r) = engine.take_revision().unwrap() {
        ack(&mut engine, &r);
    }

    // Step 3: scroll to end so "c" is measured at 0px and enters self.zeroes, then scroll to 0.
    assert_eq!(
        engine.post(Event::Scroll {
            node: list,
            motion: ScrollMotion::End,
            position: None,
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let pos_zero = engine.probe_window_position(list).unwrap();
    assert_eq!(pos_zero.maximum, 200.0, "10*30 + 0 - 100 == 200");
    if let Some(r) = engine.take_revision().unwrap() {
        ack(&mut engine, &r);
    }

    assert_eq!(
        engine.post(Event::Scroll {
            node: list,
            motion: ScrollMotion::Offset(0.0),
            position: None,
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    if let Some(r) = engine.take_revision().unwrap() {
        ack(&mut engine, &r);
    }

    // Step 4: drop row "r0" and grow "c" to 90px in a single turn, then scroll to end.
    assert_eq!(engine.post(Event::Press { node: grow }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    if let Some(r) = engine.take_revision().unwrap() {
        ack(&mut engine, &r);
    }

    assert_eq!(
        engine.post(Event::Scroll {
            node: list,
            motion: ScrollMotion::End,
            position: None,
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let pos_grown = engine.probe_window_position(list).unwrap();
    assert_eq!(
        pos_grown.maximum, 260.0,
        "suffix zero-height row 'c' must revive on List::replace: 9*30 + 90 - 100 == 260"
    );
}

#[cfg(feature = "development")]
#[test]
fn mutation_failure_read_and_canonical_encode_observe_option_record_slot() {
    let src = r#"source saveApi() -> number
  url "https://example.test/api/save"
  method "POST"

component App
  mutation save as shape number
  action trigger
    send save = saveApi()
  view
    column width=320 height=200
      button "Save" press=trigger testId="save" height=32
      if failed(save)
        text "Error!" testId="err"
"#;
    let mut plan = contract::compile(src).unwrap();
    let spare = plan.strings.len();
    plan.strings.push("spare");
    let mut engine = CoreEngine::new(&plan, 4, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let r0 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r0);

    let save = find_node(&mut engine, "save");
    assert_eq!(engine.post(Event::Press { node: save }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let work = engine.take_work();
    assert_eq!(work.len(), 1);
    let cap = &work[0].capability;
    // The pending send still names its source in the session's string table.
    let mut edited = plan.clone();
    let old = plan.sources[0].name;
    edited.strings.set(spare, plan.str(old));
    edited.strings.set(old.0 as usize, "spare");
    edited.sources[0].name = exact_plan::StrId(spare as u32);
    let mut reader = exact_plan::bytes::Reader::new(&plan.code);
    while !reader.is_empty() {
        let pc = reader.position();
        let (op, _) = exact_core_eval::instruction(&mut reader).unwrap();
        if op == exact_plan::Opcode::Send {
            edited.code.to_mut()[pc + 5..pc + 9].copy_from_slice(&(spare as u32).to_le_bytes());
        }
    }
    engine.replace_design_plan(&edited.encode()).unwrap();
    let before = engine.canonical(Default::default()).bytes;
    assert_eq!(
        engine.deliver(
            cap,
            Reply::Response {
                status: 500,
                body: b"boom".to_vec(),
                headers: Vec::new(),
            }
        ),
        Verdict::Accepted
    );
    let err_node = find_node(&mut engine, "err");
    assert_eq!(
        engine.failure_read(&[err_node], None, Some(0)),
        Ok(true),
        "failure_read must detect Value::Option(Some(Record)) on failed mutation slot"
    );
    let after = engine.canonical(Default::default()).bytes;
    assert_ne!(
        before, after,
        "canonical_encode must distinguish failed mutation state"
    );
}

#[test]
fn modal_input_escapes_inert_ancestor_and_disabled_direct_press_drops() {
    let src = r#"routes nav
  home "/"
  sheet "/sheet" modal

component App
  state sheetClicks = 0
  state disabledClicks = 0
  action openSheet
    nav = push(nav, "/sheet")
  action tapSheet
    sheetClicks = sheetClicks + 1
  action tapDisabled
    disabledClicks = disabledClicks + 1
  view
    column width=320 height=240 inert=(top(nav).name == "sheet")
      button "Open" press=openSheet testId="open" height=32
      button "Disabled" press=tapDisabled disabled=true testId="dis" height=32
      for entry in stack(nav) key=entry.id
        column navigationKey=`${entry.id}`
          if entry.name == "sheet"
            button "InsideSheet" press=tapSheet testId="sheet-btn" height=32
"#;
    let plan = contract::compile(src).unwrap();
    let mut engine = CoreEngine::new(&plan, 5, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut snap = Snapshot::default();
    let r0 = engine.take_revision().unwrap().unwrap();
    snap.apply(&r0).unwrap();
    ack(&mut engine, &r0);

    // Direct Event::Press on a disabled button must drop.
    let dis = find_node(&mut engine, "dis");
    assert_eq!(engine.post(Event::Press { node: dis }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Dropped);
    assert_eq!(
        engine.slot_by_name("disabledClicks"),
        Some(&exact_plan::Value::Number(0.0))
    );

    // Open modal sheet under an `inert=(top(nav).name == "sheet")` ancestor.
    let open = find_node(&mut engine, "open");
    assert_eq!(engine.post(Event::Press { node: open }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let r1 = engine.take_revision().unwrap().unwrap();
    snap.apply(&r1).unwrap();
    ack(&mut engine, &r1);

    let sheet_btn = find_node(&mut engine, "sheet-btn");
    let gen = snap.item(sheet_btn).unwrap().node.generation;
    assert!(
        !snap.inert(sheet_btn),
        "modal sheet button escapes ancestor inert"
    );
    assert_eq!(
        engine.post(Event::Shown {
            revision: r1.header.revision,
            generation: gen,
            input: Box::new(Event::Press { node: sheet_btn }),
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(
        engine.slot_by_name("sheetClicks"),
        Some(&exact_plan::Value::Number(1.0)),
        "input inside open modal must not be dropped by ancestor inert=true"
    );
}

#[test]
fn split_collapse_preserves_reactive_pane_height_binding() {
    let src = r#"routes nav
  home "/" split width=300 minWidth=600
    detail "/detail"

component App
  state tall = false
  action grow
    tall = true
  view
    main navigationBack="back" position="relative" width="100%" height="100%"
      for entry in stack(nav) key=entry.id
        column navigationKey=`${entry.id}` height=(tall ? 400 : 200) testId=`pane-${entry.name}`
          button "Grow" press=grow testId="grow" height=32
"#;
    let plan = contract::compile(src).unwrap();
    let wide = Viewport {
        width: 900.,
        height: 600.,
        font: 16.,
    };
    let narrow = Viewport {
        width: 390.,
        height: 600.,
        font: 16.,
    };
    let mut engine = CoreEngine::new(&plan, 6, host(wide)).unwrap();
    engine.open("/").unwrap();
    let mut snap = Snapshot::default();
    let r0 = engine.take_revision().unwrap().unwrap();
    snap.apply(&r0).unwrap();
    ack(&mut engine, &r0);

    let pane = find_node(&mut engine, "pane-home");
    assert_eq!(snap.item(pane).unwrap().node.height, 200.0);

    // Reactively update height from 200 -> 400 while width-only split override is active.
    let grow = find_node(&mut engine, "grow");
    assert_eq!(engine.post(Event::Press { node: grow }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let r1 = engine.take_revision().unwrap().unwrap();
    snap.apply(&r1).unwrap();
    ack(&mut engine, &r1);
    assert_eq!(snap.item(pane).unwrap().node.height, 400.0);

    // Resize below split threshold (390px) so the split collapses (`bounds = None`).
    assert_eq!(engine.resize(narrow), Verdict::Accepted);
    if let Some(r2) = engine.take_revision().unwrap() {
        snap.apply(&r2).unwrap();
        ack(&mut engine, &r2);
    }
    assert_eq!(
        snap.item(pane).unwrap().node.height,
        400.0,
        "collapsing width-only split must not clobber reactive height back to 200"
    );
}

#[test]
fn terminal_driver_forwards_intrinsic_size_and_terminal_key_modal_reproject_router() {
    // 1. TerminalLayoutDriver forwards set_intrinsic_size so textarea rows=6 lays out taller than rows=2.
    let ta_src = r#"component App
  view
    column width=300 height=300
      textarea aria-label="Notes" rows=6 testId="ta6"
      textarea aria-label="Short" rows=2 testId="ta2"
"#;
    let plan = contract::compile(ta_src).unwrap();
    let mut engine = CoreEngine::open_terminal(
        plan,
        7,
        Box::new(Fixed),
        VIEWPORT,
        exact_core_link::terminal(),
    )
    .unwrap();
    engine.open("/").unwrap();
    let mut snap = Snapshot::default();
    let r0 = engine.take_revision().unwrap().unwrap();
    snap.apply(&r0).unwrap();
    ack(&mut engine, &r0);
    let ta6 = find_node(&mut engine, "ta6");
    let ta2 = find_node(&mut engine, "ta2");
    let h6 = snap.item(ta6).unwrap().node.height;
    let h2 = snap.item(ta2).unwrap().node.height;
    assert!(
        h6 > h2 * 2.0,
        "TerminalLayoutDriver must forward set_intrinsic_size: rows=6 height ({h6}) must exceed 2x rows=2 height ({h2})"
    );

    // 2. dispatch_terminal_key and dismiss_terminal_modal reproject engine.url() on router mutation.
    let nav_src = r#"routes nav
  home "/"
  detail "/detail"

component App
  action onKey(k: string)
    if k == "d"
      nav = push(nav, "/detail")
    if k == "m"
      showModal("confirm")
  action onCancel
    nav = push(nav, "/detail")
  view
    column width=300 height=200 keydown=onKey
      text `at:${top(nav).name}`
      dialog id="confirm" cancel=onCancel testId="dlg"
        text "Confirm?"
"#;
    let nav_plan = contract::compile(nav_src).unwrap();
    let mut eng = CoreEngine::open_terminal(
        nav_plan.clone(),
        8,
        Box::new(Fixed),
        VIEWPORT,
        exact_core_link::terminal(),
    )
    .unwrap();
    eng.open("/").unwrap();
    let r0 = eng.take_revision().unwrap().unwrap();
    ack(&mut eng, &r0);
    assert_eq!(eng.url(), "/");

    assert!(eng.dispatch_terminal_key(None, None, "d").unwrap());
    assert_eq!(
        eng.url(),
        "/detail",
        "dispatch_terminal_key mutating router must reproject engine.url()"
    );

    // Reset via a fresh engine to test dismiss_terminal_modal router reprojection.
    let mut eng2 = CoreEngine::open_terminal(
        nav_plan,
        9,
        Box::new(Fixed),
        VIEWPORT,
        exact_core_link::terminal(),
    )
    .unwrap();
    eng2.open("/").unwrap();
    let r0 = eng2.take_revision().unwrap().unwrap();
    ack(&mut eng2, &r0);
    assert!(eng2.dispatch_terminal_key(None, None, "m").unwrap());
    let dlg = find_node(&mut eng2, "dlg");
    assert!(eng2.dismiss_terminal_modal("confirm", Some(dlg)).unwrap());
    assert_eq!(
        eng2.url(),
        "/detail",
        "dismiss_terminal_modal Cancel mutating router must reproject engine.url()"
    );
}

#[test]
fn lifecycle_delegates_retire_step_and_post_viewport_never_underflows() {
    let src = r#"component App
  state count = 0
  action bump
    count = count + 1
  view
    button "Bump" press=bump testId="btn"
"#;
    let plan = contract::compile(src).unwrap();
    let core = CoreEngine::new(&plan, 10, host(VIEWPORT)).unwrap();
    let mut lc = Lifecycle::select(core);
    lc.open("/").unwrap();
    let r0 = lc.take_revision().unwrap().unwrap();
    let h = r0.header;
    assert_eq!(
        lc.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );

    let Ok(Answered::Node(Some(btn))) = lc.sync(Question::Find {
        test_id: "btn".into(),
    }) else {
        panic!("missing btn");
    };

    // Post an event, queue a viewport, drain the event directly on `engine_mut()`,
    // then post a second viewport: must NOT underflow `events_before_viewports`.
    assert_eq!(lc.post(Event::Press { node: btn }), Verdict::Queued);
    assert_eq!(
        lc.post_viewport(Viewport {
            width: 400.,
            height: 300.,
            font: 16.
        }),
        Verdict::Queued
    );
    assert_eq!(lc.engine_mut().run(), Verdict::Accepted);
    assert_eq!(
        lc.post_viewport(Viewport {
            width: 500.,
            height: 300.,
            font: 16.
        }),
        Verdict::Queued
    );
    assert_eq!(lc.run(), Verdict::Accepted);
    assert_eq!(lc.run(), Verdict::Accepted);

    // retire_step must delegate to wrapped engine and end the session.
    while !lc.retire_step() {}
    assert_eq!(
        lc.sync(Question::Find {
            test_id: "btn".into()
        }),
        Err(Verdict::Ended),
        "Lifecycle::retire_step must retire wrapped CoreEngine"
    );
}

#[test]
fn dynamic_popover_toggle_invalidates_and_recomputes_paint_order() {
    let src = r#"component App
  state open = false
  action toggle
    open = !open
  view
    column width=320 height=200
      button "Toggle" press=toggle testId="toggle" height=32
      box position="relative" z-index=5 width=100 height=40
      box role="alertdialog" popover=(open ? some("auto") : none) position="relative" z-index=2 width=100 height=40 testId="pop"
"#;
    let plan = contract::compile(src).unwrap();
    let mut engine = CoreEngine::new(&plan, 11, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut snap = Snapshot::default();
    let r0 = engine.take_revision().unwrap().unwrap();
    snap.apply(&r0).unwrap();
    ack(&mut engine, &r0);

    let toggle = find_node(&mut engine, "toggle");
    let pop = find_node(&mut engine, "pop");
    assert!(
        snap.row::<exact_scene::PaintOrder>(pop).is_some(),
        "before popover is set, positioned z-index=2 box has a PaintOrder row"
    );

    assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let r1 = engine
        .take_revision()
        .unwrap()
        .expect("toggling popover must publish a PaintOrder update");
    snap.apply(&r1).unwrap();
    ack(&mut engine, &r1);
    assert!(
        snap.row::<exact_scene::PaintOrder>(pop).is_none(),
        "toggling popover on must invalidate stacking and remove its in-flow PaintOrder row"
    );
}

#[cfg(exact_native)]
#[test]
fn back_guard_does_not_fire_from_covered_route() {
    let back_src = r#"routes nav
  home "/"
    detail "/detail"

component App
  state homeGuardRan = 0
  action openDetail
    nav = push(nav, "/detail")
  action guardHome
    homeGuardRan = homeGuardRan + 1
  view
    main navigationBack="back" position="absolute" inset=0
      for entry in stack(nav) key=entry.id
        column navigationKey=`${entry.id}` position="absolute" inset=0
          if entry.name == "home"
            button id="back" press=guardHome "HomeGuard"
            button press=openDetail testId="go" "Detail"
          if entry.name == "detail"
            text "Detail screen"
"#;
    let plan = contract::compile(back_src).unwrap();
    let mut engine = CoreEngine::new(&plan, 12, host(VIEWPORT)).unwrap();
    engine.select_dialog_commands().unwrap();
    engine.open("/").unwrap();
    let r0 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r0);

    let go = find_node(&mut engine, "go");
    assert_eq!(engine.post(Event::Press { node: go }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let r1 = engine.take_revision().unwrap().unwrap();
    let detail_entry = r1
        .entries
        .iter()
        .max_by_key(|e| e.visit)
        .expect("detail entry");
    assert!(
        !detail_entry.back_guarded(),
        "/detail has no id=back button and must publish back_guarded == false"
    );
    ack(&mut engine, &r1);

    assert_eq!(engine.post(Event::Back), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(
        engine.url(),
        "/",
        "Event::Back from unguarded /detail must pop to / instead of firing covered / guard"
    );
    assert_eq!(
        engine.slot_by_name("homeGuardRan"),
        Some(&exact_plan::Value::Number(0.0))
    );
}

#[cfg(exact_native)]
#[test]
fn named_height_targets_use_their_current_vertical_anchor() {
    let plan = contract::compile(r#"component App
  state topEdge = false
  action switchEdge
    topEdge = !topEdge
  action released(height: number, velocity: number)
    topEdge = true
  view
    column height=240
      button "Switch edge" testId="switch" press=switchEdge
      column testId="sheet" id="sheet" position="absolute" bottom=0 top=(topEdge ? "60px" : "auto") height=180 box-sizing="border-box"
        column heightDragFor="sheet" heightrelease=released
      column testId="plain" position="absolute" bottom=0 height=80
"#).unwrap();
    let mut engine = CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let first = engine.take_revision().unwrap().unwrap();
    scene.apply(&first).unwrap();
    ack(&mut engine, &first);
    let sheet = find_node(&mut engine, "sheet");
    let plain = find_node(&mut engine, "plain");
    let flag = exact_scene::flag::HEIGHTDRAGPINNEDBOTTOM;
    assert_ne!(scene.item(sheet).unwrap().node.flags & flag, 0);
    assert_eq!(scene.item(plain).unwrap().node.flags & flag, 0);
    let before = scene.item(sheet).unwrap().node.y;
    let switch = find_node(&mut engine, "switch");
    assert_eq!(engine.post(Event::Press { node: switch }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    scene
        .apply(&engine.take_revision().unwrap().unwrap())
        .unwrap();
    let after = &scene.item(sheet).unwrap().node;
    assert_eq!(after.y, before);
    assert_eq!(after.flags & flag, 0);
}

#[cfg(exact_native)]
#[test]
fn named_height_releases_require_one_eligible_mounted_ancestor() {
    let plan = contract::compile(
        r#"component App
  state count = 0
  state name = "tôle"
  action released(height: number, speed: number)
    count = count + height + speed
  action rename
    name = "closed"
  view
    column
      button "Rename" testId="rename" press=rename
      column id="tôle" height=180 box-sizing="border-box"
        column testId="first" heightDragFor=name heightrelease=released
      column id="tôle" height=180 box-sizing="border-box"
        column testId="second" heightDragFor=name heightrelease=released
        column id="tôle" height=180 box-sizing="border-box"
          column testId="ambiguous" heightDragFor=name heightrelease=released
      column id="wrong-box" height=180 box-sizing="content-box"
        column testId="content" heightDragFor="wrong-box" heightrelease=released
      column id="sheet" height=180 box-sizing="border-box"
        column display="none"
          column testId="hidden" heightDragFor="sheet" heightrelease=released
        column inert=true
          column testId="inert" heightDragFor="sheet" heightrelease=released
        column disabled=true
          column testId="disabled" heightDragFor="sheet" heightrelease=released
      column id="relative" height="50%" box-sizing="border-box"
        column testId="percent" heightDragFor="relative" heightrelease=released
      column testId="orphan" heightDragFor=name heightrelease=released
      column id="itself" testId="self" height=180 box-sizing="border-box" heightDragFor="itself" heightrelease=released
      column testId="same-node" height=180 gesture="height-drag(min=0,max=300,detents=0 180)" heightrelease=released
"#,
    )
    .unwrap();
    let mut engine = CoreEngine::new(
        &plan,
        1,
        HostInputs {
            column: exact_core_plan::StyleColumn::Ios,
            ..host(VIEWPORT)
        },
    )
    .unwrap();
    engine.open("/").unwrap();
    let revision = engine.take_revision().unwrap().unwrap();
    let mut snap = Snapshot::default();
    snap.apply(&revision).unwrap();
    ack(&mut engine, &revision);
    let release = |engine: &mut CoreEngine, handle: &str| {
        let node = find_node(engine, handle);
        let target = exact_scene::Target::new(
            snap.header.revision,
            node,
            snap.item(node).unwrap().node.generation,
        );
        assert_eq!(
            engine.post(Event::Native {
                target,
                kind: exact_scene::NativeEvent::HeightRelease,
                request: 0,
                value: "215,-15".into(),
            }),
            Verdict::Queued
        );
        engine.run()
    };
    for handle in [
        "orphan",
        "ambiguous",
        "self",
        "content",
        "percent",
        "disabled",
        "hidden",
        "inert",
    ] {
        assert_eq!(release(&mut engine, handle), Verdict::Dropped, "{handle}");
    }
    for handle in ["first", "second", "same-node"] {
        assert_eq!(release(&mut engine, handle), Verdict::Accepted, "{handle}");
    }
    let rename = find_node(&mut engine, "rename");
    assert_eq!(engine.post(Event::Press { node: rename }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(release(&mut engine, "first"), Verdict::Dropped);
    assert_eq!(
        engine.slot_by_name("count"),
        Some(&exact_plan::Value::Number(600.))
    );
}

#[cfg(exact_native)]
#[test]
fn native_scale_tracks_state_and_releases_the_compositor_at_identity() {
    let plan = contract::compile(
        r#"component App
  state zoom = 2
  action hide
    zoom = 0
  action reset
    zoom = 1
  view
    column
      column testId="plain" scale=zoom width=80 height=40
        text "Scaled"
      column testId="shift" scale=zoom translate="10px 5px" touch-action="pan-y" width=80 height=40
        text "Shifted"
      column testId="gesture" scale=zoom gesture="detents(translate, 0, 200)"
        text "Handle"
      button "Hide" testId="hide" press=hide
      button "Reset" testId="reset" press=reset
"#,
    )
    .unwrap();
    let mut engine = CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut snap = Snapshot::default();
    let rev = engine.take_revision().unwrap().unwrap();
    snap.apply(&rev).unwrap();
    ack(&mut engine, &rev);
    let node = find_node(&mut engine, "plain");
    let shifted = find_node(&mut engine, "shift");
    let gesture = find_node(&mut engine, "gesture");
    let check = |snap: &Snapshot, scale: f32| {
        assert_eq!(
            snap.row::<exact_scene::Transform>(node)
                .map(|(row, _)| row.scale),
            (scale != 1.0).then_some(scale)
        );
        let (row, _) = snap.row::<exact_scene::Transform>(shifted).unwrap();
        assert_eq!((row.scale, row.tx, row.ty), (scale, 10.0, 5.0));
        assert_eq!(row.touch_action, 3);
        assert!(snap.row::<exact_scene::Transform>(gesture).is_none());
        assert_eq!(
            snap.row::<exact_scene::Gesture>(gesture).unwrap().0.scale,
            scale
        );
    };
    check(&snap, 2.0);
    for (button, scale) in [("hide", 0.0), ("reset", 1.0)] {
        let button = find_node(&mut engine, button);
        assert_eq!(engine.post(Event::Press { node: button }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let rev = engine.take_revision().unwrap().unwrap();
        snap.apply(&rev).unwrap();
        ack(&mut engine, &rev);
        check(&snap, scale);
    }
}

#[cfg(exact_native)]
#[test]
fn native_gestures_are_published_from_dataset_keys_even_after_matching_values() {
    let plan = contract::compile(
        r#"component App
  state show = true
  view
    column
      column testId="literal" data-a="exact-gesture" gesture="detents(translate, 0, 300)"
        text "First"
      column testId="computed" data-a=(show ? "exact-gesture" : "none") gesture="detents(translate, 0, 200)"
        text "Second"
      column testId="plain" data-a="\"exact-gesture\":\"detents(translate, 0, 100)\""
        text "Third"
"#,
    )
    .unwrap();
    let mut engine = CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut snap = Snapshot::default();
    snap.apply(&engine.take_revision().unwrap().unwrap())
        .unwrap();
    let specs = ["literal", "computed", "plain"].map(|id| {
        snap.row::<exact_scene::Gesture>(find_node(&mut engine, id))
            .map(|(_, text)| text.as_str())
    });
    assert_eq!(
        specs,
        [
            Some("detents(translate, 0, 300)"),
            Some("detents(translate, 0, 200)"),
            None
        ]
    );
}

#[cfg(exact_native)]
#[test]
fn dialog_sheet_heights_and_grabber_follow_closed_bindings() {
    let plan = contract::compile(
        r#"component App
  state compact = false
  action toggle
    compact = !compact
  view
    column
      button "Toggle" press=toggle testId="toggle"
      dialog id="sheet" testId="sheet" closedby="none" navigationDetent=(compact ? "240" : "medium large") navigationGrabber=(compact ? "visible" : "hidden")
        text "Contents"
"#,
    ).unwrap();
    let mut inputs = host(VIEWPORT);
    inputs.column = exact_core_plan::StyleColumn::Ios;
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.open("/").unwrap();
    let mut snap = Snapshot::default();
    for (heights, grabber) in [("medium large", 2), ("240", 1)] {
        if heights == "240" {
            let node = find_node(&mut engine, "toggle");
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        let rev = engine.take_revision().unwrap().unwrap();
        snap.apply(&rev).unwrap();
        ack(&mut engine, &rev);
        let id = find_node(&mut engine, "sheet");
        let (row, text) = snap.row::<exact_scene::Dialog>(id).unwrap();
        assert_eq!((row.kind, row.closedby, row.has_detents), (1, 0, 1));
        assert_eq!((text.as_str(), row.grabber), (heights, grabber));
    }
}

#[cfg(exact_native)]
#[test]
fn native_request_close_preserves_prior_commands_and_cancel_haptics() {
    let dlg_src = r#"component App
  state closedCount = 0
  action focusLater
    focus("field")
    haptic("selection")
  action allowCancel
    closedCount = closedCount + 1
    haptic("success")
  action preventCancel
    preventDefault()
    haptic("warning")
  action modalCancel
    showModal("confirm")
  view
    column width=320 height=200
      input id="field" aria-label="Field" height=32
      button "Focus" press=focusLater testId="focus" height=32
      dialog id="plain" cancel=allowCancel testId="plain-dlg"
        text "Plain"
      dialog id="prevented" cancel=preventCancel testId="prevented-dlg"
        text "Prevented"
      dialog id="guarded" cancel=modalCancel testId="guarded-dlg"
        text "Guarded"
      dialog id="confirm"
        text "Confirm"
"#;
    let dlg_plan = contract::compile(dlg_src).unwrap();
    let mut dlg_engine = CoreEngine::new(&dlg_plan, 13, host(VIEWPORT)).unwrap();
    dlg_engine.select_dialog_commands().unwrap();
    dlg_engine.open("/").unwrap();
    let mut snap = Snapshot::default();
    let r0 = dlg_engine.take_revision().unwrap().unwrap();
    snap.apply(&r0).unwrap();
    ack(&mut dlg_engine, &r0);

    // Leave both commands from the prior turn queued through all three requests.
    let focus_btn = find_node(&mut dlg_engine, "focus");
    assert_eq!(
        dlg_engine.post(Event::Press { node: focus_btn }),
        Verdict::Queued
    );
    assert_eq!(dlg_engine.run(), Verdict::Accepted);
    if let Some(r) = dlg_engine.take_revision().unwrap() {
        snap.apply(&r).unwrap();
        ack(&mut dlg_engine, &r);
    }

    for (request, id, allowed) in [
        (1, "plain-dlg", 1),
        (2, "prevented-dlg", 0),
        (3, "guarded-dlg", 0),
    ] {
        let node = find_node(&mut dlg_engine, id);
        let generation = snap.item(node).unwrap().node.generation;
        let target = exact_scene::Target::new(snap.header.revision, node, generation);
        assert_eq!(
            dlg_engine.post(Event::Native {
                target,
                kind: exact_scene::NativeEvent::RequestClose,
                request,
                value: String::new(),
            }),
            Verdict::Queued
        );
        assert_eq!(dlg_engine.run(), Verdict::Accepted);
        let decision = dlg_engine.native_decision();
        assert_eq!(
            (decision.request, decision.allowed),
            (request, allowed),
            "{id}"
        );
    }
    assert_eq!(
        dlg_engine.slot_by_name("closedCount"),
        Some(&exact_plan::Value::Number(1.0))
    );

    let mut cues = Vec::new();
    dlg_engine.take_haptics(|code| cues.push(exact_plan::HAPTIC_KINDS[usize::from(code)]));
    assert_eq!(cues, ["selection", "success", "warning"]);
    dlg_engine.take_haptics(|_| panic!("duplicate cue"));
    assert!(matches!(
        dlg_engine.drain_terminal_commands().as_slice(),
        [(name, _)] if name == "focus"
    ));
}

#[test]
fn replace_design_plan_refusal_and_resize_refusal_preserve_live_state() {
    // 1. `resize_viewport_at` refusal must roll back `dev.viewport` (matching `resize_with_sample`).
    let src = r#"component App
  view
    column width=300 height=200
      text "ok"
"#;
    let plan = contract::compile(src).unwrap();
    let mut engine = CoreEngine::new(&plan, 14, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let r0 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r0);
    // Non-finite viewport refuses cleanly without changing the held viewport.
    #[cfg(feature = "development")]
    let before_vp = engine.canonical(Default::default()).bytes;
    assert_eq!(
        engine.resize(Viewport {
            width: f32::NAN,
            height: 200.,
            font: 16.,
        }),
        Verdict::AppRefused
    );
    #[cfg(feature = "development")]
    assert_eq!(engine.canonical(Default::default()).bytes, before_vp);

    // 2. `Session::replace_design_plan` erroring during `core.turn` / lowering must not leave
    //    `self.plan` replaced when an incompatible/invalid plan fails.
    #[cfg(feature = "development")]
    {
        let structural_change = r#"component App
  view
    column width=300 height=200
      text "ok"
      text "extra"
"#;
        let bad = contract::compile(structural_change).unwrap().encode();
        assert!(engine.replace_design_plan(&bad).is_err());
        let same = contract::compile(src).unwrap().encode();
        assert!(engine.replace_design_plan(&same).is_ok());
    }
}

#[cfg(exact_native)]
#[test]
fn pan_deltas_preserve_the_scroll_axis_and_release_velocity() {
    use exact_scene::{NativeEvent, Target, Transform};
    let plan = contract::compile(
        r#"component App:
  state dx = 0
  state dy = 0
  state speed = 0
  state cancelled = 0
  action restore:
    cancelled = cancelled + 1
  action move(x: number, y: number):
    dx = dx + x
    dy = dy + y
  action lift(x: number, y: number):
    speed = x - y
  view:
    column:
      view testId="drag" pan=move panrelease=lift pancancel=restore touch-action="pan-y" height=50
      view testId="free" pan=move height=50
      view testId="blocked" pan=move inert=true height=50
      view testId="scroll" touch-action="pan-x" height=50
"#,
    )
    .unwrap();
    let mut engine = CoreEngine::new(
        &plan,
        1,
        HostInputs {
            column: exact_core_plan::StyleColumn::Ios,
            ..host(VIEWPORT)
        },
    )
    .unwrap();
    engine.open("/").unwrap();
    let revision = engine.take_revision().unwrap().unwrap();
    let mut snap = Snapshot::default();
    snap.apply(&revision).unwrap();
    ack(&mut engine, &revision);
    let [drag, free, blocked, scroll] =
        ["drag", "free", "blocked", "scroll"].map(|id| find_node(&mut engine, id));
    let policy = |id| snap.row::<Transform>(id).unwrap().0.touch_action;
    assert_eq!(
        [policy(drag), policy(free), policy(scroll)],
        [3 | 4 | 8 | 16, 4, 2]
    );
    let pan = NativeEvent::named("pan").unwrap();
    let mut send = |node, kind, value: &str| {
        let target = Target::new(
            snap.header.revision,
            node,
            snap.item(node).unwrap().node.generation,
        );
        let posted = engine.post(Event::Native {
            target,
            kind,
            request: 0,
            value: value.into(),
        });
        if posted == Verdict::Queued {
            engine.run()
        } else {
            posted
        }
    };
    assert_eq!(send(drag, pan, "-11.25,3"), Verdict::Accepted);
    assert_eq!(send(drag, pan, "3.5,-1"), Verdict::Accepted);
    assert_eq!(
        send(drag, NativeEvent::PanRelease, "678.5,-11"),
        Verdict::Accepted
    );
    assert_eq!(send(drag, NativeEvent::PanCancel, ""), Verdict::Accepted);
    assert_eq!(
        send(drag, NativeEvent::PanCancel, "0,0"),
        Verdict::AppRefused
    );
    assert_eq!(send(free, NativeEvent::PanCancel, ""), Verdict::Dropped);
    assert_eq!(send(free, NativeEvent::PanRelease, "1,2"), Verdict::Dropped);
    assert_eq!(send(scroll, pan, "1,2"), Verdict::Dropped);
    assert_eq!(send(blocked, pan, "1,2"), Verdict::Dropped);
    for invalid in ["1", "1,2,3", "NaN,0", "0,inf", "1e40,0", "0,-1e40"] {
        assert_eq!(send(drag, pan, invalid), Verdict::AppRefused, "{invalid}");
    }
    for (slot, expected) in [
        ("dx", -7.75),
        ("dy", 2.),
        ("speed", 689.5),
        ("cancelled", 1.),
    ] {
        assert_eq!(
            engine.slot_by_name(slot),
            Some(&exact_plan::Value::Number(expected))
        );
    }
}

#[cfg(exact_native)]
#[test]
fn disabled_back_keeps_the_editor_until_its_own_control_is_enabled() {
    let source = r#"routes nav:
  home "/":
    detail "/detail"
component App:
  state editing = true
  state hits = 0
  action leave:
    nav = back(nav)
  action shared:
    hits = hits + 1
  action done:
    editing = false
  view:
    main navigationBack="back":
      button id="back" press=shared:
        text "Shared"
      for entry in stack(nav) key=entry.id:
        column navigationKey=`${entry.id}`:
          if entry.name == "home":
            text "Home"
          if entry.name == "detail":
            header:
              button id="back" press=leave disabled=editing:
                text "Back"
              text "Details" role="heading" aria-level=2
              button press=done testId="done":
                text "Done"
"#;
    let without_shared = source.replace(
        "      button id=\"back\" press=shared:\n        text \"Shared\"\n",
        "",
    );
    assert_ne!(source, without_shared);
    for (attached, contract) in [(false, source), (true, without_shared.as_str())] {
        let plan = contract::compile(contract).unwrap();
        let mut engine = CoreEngine::new(&plan, 7, host(VIEWPORT)).unwrap();
        if attached {
            engine.attach_app(exact_core_engine::ExactApp::new(plan), true, || {});
        } else {
            engine.select_back_guards().unwrap();
        }
        engine.open("/detail").unwrap();
        let initial = engine.take_revision().unwrap().unwrap();
        assert!(initial.entries.iter().any(|e| e.back_guarded()));
        ack(&mut engine, &initial);
        assert!(engine.back_top_is_guarded());
        assert_eq!(engine.post(Event::Back), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Dropped);
        assert_eq!(engine.url(), "/detail");
        assert_eq!(
            engine.slot_by_name("hits"),
            Some(&exact_plan::Value::Number(0.))
        );
        assert!(engine.take_revision().unwrap().is_none());
        let node = find_node(&mut engine, "done");
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let updated = engine.take_revision().unwrap().unwrap();
        ack(&mut engine, &updated);
        assert_eq!(engine.post(Event::Back), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(engine.url(), "/");
    }
}

#[cfg(exact_native)]
#[test]
fn native_hit_slop_expands_controls_without_changing_layout() {
    let plan = contract::compile(
        r#"component App:
  state active = false
  action toggle:
    active = !active
  view:
    column:
      button aria-label="More" testId="more" appearance="none" press=toggle width=36 height=44 -exact-hit-slop="0px 4px"
      button aria-label="Opt in" testId="opt-in" role="checkbox" aria-checked=active appearance="none" press=toggle height=24 -exact-hit-slop="6px 8px"
"#,
    )
    .unwrap();
    let mut engine = CoreEngine::new(
        &plan,
        1,
        HostInputs {
            column: exact_core_plan::StyleColumn::Ios,
            ..host(VIEWPORT)
        },
    )
    .unwrap();
    engine.open("/").unwrap();
    let revision = engine.take_revision().unwrap().unwrap();
    let mut snap = Snapshot::default();
    snap.apply(&revision).unwrap();
    ack(&mut engine, &revision);
    for (name, height, edges) in [
        ("more", 44., [0., 4., 0., 4.]),
        ("opt-in", 24., [6., 8., 6., 8.]),
    ] {
        let node = find_node(&mut engine, name);
        let (s, _) = snap.row::<exact_scene::Slop>(node).unwrap();
        assert_eq!([s.top, s.right, s.bottom, s.left], edges);
        assert_eq!(snap.item(node).unwrap().node.height, height);
    }
}

#[test]
fn fractional_percent_meter_beside_conditional_width_loop_updates_on_tap() {
    let source = r##"component App:
  state done = 0
  action setDone(n: number):
    done = n
  view:
    column width=300 padding=48 gap=12:
      button "Half" press=setDone(3) testId="half"
      button "Two thirds" press=setDone(4) testId="thirds"
      button "Five sixths" press=setDone(5) testId="five"
      button "Negative" press=setDone(-1) testId="neg"
      button "Overflow" press=setDone(1000000000) testId="overflow"
      button "NaN" press=setDone(0 / 0) testId="nan"
      button "Inf" press=setDone(1 / 0) testId="inf"
      text `Done: ${done} of 6` testId="status"
      for k in [1, 2] key=k:
        row width=(k == 1 ? 2 : 1) height=4
      for id in [1] key=id:
        Meter(done=done)
component Meter:
  props:
    done: number
  view:
    row width=300 background-color="#CCCCCC":
      row width=`${done / 6 * 100}%` height=12 background-color="#0000FF" testId="bar"
"##;
    let plan = contract::compile(source).unwrap();
    let mut engine = CoreEngine::new(&plan, 7, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let rev = engine.take_revision().unwrap().unwrap();
    scene.apply(&rev).unwrap();
    ack(&mut engine, &rev);

    for (button, expected_status, expected_width) in [
        ("half", "Done: 3 of 6", 150.),
        ("thirds", "Done: 4 of 6", 200.01),
        ("five", "Done: 5 of 6", 249.99),
    ] {
        let node = find_node(&mut engine, button);
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted, "{button}");
        let rev = engine.take_revision().unwrap().unwrap();
        scene.apply(&rev).unwrap();
        ack(&mut engine, &rev);
        let status = find_node(&mut engine, "status");
        assert_eq!(
            engine.sync(Question::Text { node: status }).unwrap(),
            Answered::Texts(vec![expected_status.into()])
        );
        let bar = find_node(&mut engine, "bar");
        let width = scene.item(bar).unwrap().node.width;
        assert!(
            (width - expected_width).abs() <= 1. / 64.,
            "{button}: {width}"
        );
    }

    for invalid in ["neg", "overflow", "nan", "inf"] {
        let node = find_node(&mut engine, invalid);
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::CommitRefused, "{invalid}");
        assert!(engine.take_revision().unwrap().is_none(), "{invalid}");
        assert_eq!(
            engine.slot_by_name("done"),
            Some(&exact_plan::Value::Number(5.))
        );
    }
}

#[cfg(feature = "development")]
#[test]
fn live_design_replacement_keeps_non_keyed_and_keyed_dynamic_widths() {
    let source = r##"component App:
  state raw = "50%"
  state flag = true
  action setRaw(s: string):
    raw = s
  view:
    column width=300:
      text "Label" color="#112233"
      button "Two thirds" press=setRaw("66.6666667%") testId="thirds"
      button "Unset" press=setRaw("UnSeT") testId="unset"
      button "Three quarters" press=setRaw("75%") testId="three-quarters"
      row width=raw height=12 testId="static-bar"
      for k in [1, 2] key=k:
        row width=(flag ? 2 : 1) height=4
      for id in [1] key=id:
        row width=raw height=12 testId="keyed-bar"
"##;
    let mut base = contract::compile(source).unwrap();
    let word = base.strings.iter().position(|s| s == "#112233").unwrap();
    base.strings.set(word, "accent");
    let with_accent = |colour: &str| {
        let mut builder = exact_plan::builder::PlanBuilder::from_plan(base.clone());
        builder.theme_entry("accent", "", colour);
        builder.finish().unwrap()
    };
    let initial = with_accent("#112233");
    let mut engine = CoreEngine::new(&initial, 7, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let rev = engine.take_revision().unwrap().unwrap();
    scene.apply(&rev).unwrap();
    ack(&mut engine, &rev);

    for (button, accent, expected) in [
        ("thirds", "#445566", Some(200.01)),
        ("unset", "#778899", None),
        ("three-quarters", "#aabbcc", Some(225.)),
    ] {
        let node = find_node(&mut engine, button);
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted, "{button}");
        let rev = engine.take_revision().unwrap().unwrap();
        scene.apply(&rev).unwrap();
        ack(&mut engine, &rev);

        let edited = with_accent(accent).encode();
        engine
            .replace_design_plan(&edited)
            .unwrap_or_else(|err| panic!("design replacement failed on {button}: {err}"));
        if let Some(rev) = engine.take_revision().unwrap() {
            scene.apply(&rev).unwrap();
            ack(&mut engine, &rev);
        }
        if let Some(expected_px) = expected {
            for id in ["static-bar", "keyed-bar"] {
                let width = scene.item(find_node(&mut engine, id)).unwrap().node.width;
                assert!(
                    (width - expected_px).abs() <= 1. / 64.,
                    "{button} {id}: {width}"
                );
            }
        }
    }
}

#[cfg(exact_native)]
#[test]
fn markdown_links_follow_the_displayed_words_and_the_current_destination() {
    let plan = contract::compile(
        r#"component App:
  state next = false
  action advance:
    next = !next
  view:
    column:
      button "Next" testId="advance" press=advance
      text (next ? "🌎 [map](https://example.org/2) and [key](http://example.org/)" : "🌎 [map](https://example.org/1) and [key](http://example.org/)") testId="guide" markup="markdown" user-select="text" data-markdown-links="true"
      text "[map](https://example.org/)" testId="label" markup="markdown" data-markdown-links="true"
      text "[map](https://example.org/)" testId="plain" markup="markdown" user-select="text"
      text "[map](https://example.org/)" testId="toggle" markup="markdown" user-select="text" data-markdown-links=(next ? "false" : "true")
      text "[go](javascript:alert) [bad](https://user@example.org/) [relative](//example.org/)" testId="other" markup="markdown" user-select="text" data-markdown-links="true"
"#,
    )
    .unwrap();
    let mut inputs = host(VIEWPORT);
    inputs.column = if cfg!(exact_host_appkit) {
        exact_core_plan::StyleColumn::Mac
    } else {
        exact_core_plan::StyleColumn::Ios
    };
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.open("/").unwrap();
    let mut snap = Snapshot::default();
    let [guide, label, plain, toggle, other, advance] =
        ["guide", "label", "plain", "toggle", "other", "advance"]
            .map(|id| find_node(&mut engine, id));
    for page in 1..=2 {
        if page == 2 {
            assert_eq!(engine.post(Event::Press { node: advance }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        let revision = engine.take_revision().unwrap().unwrap();
        snap.apply(&revision).unwrap();
        ack(&mut engine, &revision);
        let links = |node| {
            snap.row::<exact_scene::ParagraphLinks>(node)
                .map(|(_, v)| v.as_str())
        };
        let text = snap.row::<exact_scene::Text>(guide).unwrap();
        assert_eq!(text.0.selectable, 1);
        assert_eq!(text.1, "🌎 map and key");
        #[cfg(exact_mac_markdown)]
        assert!(snap.row::<exact_scene::MarkdownRuns>(guide).is_some());
        assert_eq!(
            links(guide).unwrap(),
            format!("3:3:https://example.org/{page}\n11:3:http://example.org/\n")
        );
        assert_eq!(links(toggle).is_some(), page == 1);
        for node in [label, plain, other] {
            assert_eq!(links(node), None);
        }
    }
}
