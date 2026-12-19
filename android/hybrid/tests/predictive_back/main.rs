//! Behavioral wire, owner-fencing, P9 isolation, P11 engine-to-Kotlin parity, and host-side JVM
//! regression tests for Android API 34+ interactive Predictive Back (`OnBackAnimationCallback` +
//! `BackEvent`).

mod incoming;
mod jvm;
#[cfg(exact_native)]
#[path = "../wire/tab_back.rs"]
mod tab_back;
#[path = "../wire/mod.rs"]
mod wire;

use exact_android::entries_delta::{
    decode_entries_tail, encode_entries_tail, extract_entries_with, ENTRIES_TAIL_MAGIC,
};
use exact_android::{FixedMeasure, Session};
use exact_core_engine::{CoreEngine, HostInputs};
use exact_core_plan::StyleColumn;
use exact_engine_api::{
    Acknowledgement, Answered, Engine, Event, Metrics, Question, SafeAreaInsets, StyledPlatform,
    Verdict, Viewport,
};
use exact_plan::Plan;
use std::fs;
use std::path::PathBuf;
use wire::Mirror;

const PHONE_VP: Viewport = Viewport {
    width: 390.0,
    height: 844.0,
    font: 16.0,
};

struct FixedPlatform;

impl StyledPlatform for FixedPlatform {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let size = r.runs.first().map_or(16.0, |run| run.style.font_size);
        let chars: usize = r.runs.iter().map(|run| run.text.chars().count()).sum();
        Metrics::new(chars as f32 * size * 0.5, size * 1.2, size * 0.8)
    }
}

const GUARDED_LOWER_STACK_APP: &str = r##"
routes nav:
  home "/"
  detail "/detail"
  extra "/extra"

component App:
  action openDetail:
    nav = push(nav, "/detail")
  action openExtra:
    nav = push(nav, "/extra")
  action guardHome:
    nav = back(nav)
  view:
    column width="100%" height="100%":
      main navigationBack="back" flex=1 min-height=0 width="100%":
        for e in stack(nav) key=e.id:
          column navigationKey=`${e.id}` position="absolute" inset=0:
            if e.name == "home":
              button id="back" press=guardHome testId="home-guard":
                text "Home Guard"
              button press=openDetail testId="open-detail":
                text "Open Detail"
            elif e.name == "detail":
              text "Detail" testId="detail-text"
              button press=openExtra testId="open-extra":
                text "Open Extra"
            else:
              text "Extra" testId="extra-text"
"##;

#[cfg(any(exact_back_fence, exact_dialogs))]
const DUE_TIMER_PUSH_APP: &str = r##"
routes nav:
  home "/"
  detail "/detail"
  extra "/extra"

component App:
  state armed = false
  action pushExtra:
    armed = false
    nav = push(nav, "/extra")
  action openDetailAndArm:
    nav = push(nav, "/detail")
    armed = true
  task pushLater when armed:
    after(50, pushExtra)
  view:
    column width="100%" height="100%":
      main flex=1 min-height=0 width="100%":
        for e in stack(nav) key=e.id:
          column navigationKey=`${e.id}` position="absolute" inset=0:
            if e.name == "home":
              button press=openDetailAndArm testId="open-and-arm":
                text "Open Detail"
            elif e.name == "detail":
              text "Detail" testId="detail-text"
            else:
              text "Extra" testId="extra-text"
"##;

pub(crate) const PARITY_GUARDED_AND_MODAL_APP: &str = r##"
routes nav:
  home "/"
  detail "/detail"
  guarded "/guarded"
  sheet "/modal" modal
  nested "/modal/nested" modal

component App:
  state guardCount = 0
  state outletGuarded = false
  state disabledGuard = false
  action openDetail:
    nav = push(nav, "/detail")
  action openOutletGuarded:
    outletGuarded = true
    nav = push(nav, "/detail")
  action openGuarded:
    nav = push(nav, "/guarded")
  action openDisabledGuard:
    disabledGuard = true
    nav = push(nav, "/guarded")
  action openModal:
    nav = push(nav, "/modal")
  action openNestedModal:
    nav = push(nav, "/modal/nested")
  action interceptBack:
    guardCount = guardCount + 1
  view:
    column width="100%" height="100%":
      main navigationBack="back" flex=1 min-height=0 width="100%":
        if outletGuarded:
          button id="back" press=interceptBack testId="outlet-guard":
            text "Outlet Guard"
        for e in stack(nav) key=e.id:
          column navigationKey=`${e.id}` position="absolute" inset=0:
            if e.name == "home":
              text "Home" testId="home-text"
              button press=openDetail testId="open-detail":
                text "Detail"
              button press=openOutletGuarded testId="open-outlet-guarded":
                text "Outlet Guarded"
              button press=openGuarded testId="open-guarded":
                text "Guarded"
              button press=openDisabledGuard testId="open-disabled-guard":
                text "Disabled Guard"
              button press=openModal testId="open-modal":
                text "Modal"
            elif e.name == "detail":
              text "Detail" testId="detail-text"
              button press=openModal testId="open-modal-from-detail":
                text "Modal"
            elif e.name == "guarded":
              text `Guarded ${guardCount}` testId="guarded-text"
              button id="back" disabled=disabledGuard press=interceptBack testId="guarded-back":
                text "Guard"
            elif e.name == "sheet":
              text "Modal Sheet" testId="modal-text"
              button press=openNestedModal testId="open-nested-modal":
                text "Nested Modal"
            else:
              text "Nested Modal Sheet" testId="nested-modal-text"
"##;

const PARITY_TABBED_APP: &str = r##"
routes nav:
  tab inbox "/":
    item "/inbox/:id"
  tab settings "/settings":
    sub "/settings/sub"

component App:
  action openItem:
    nav = push(nav, "/inbox/42")
  action openSub:
    nav = push(nav, "/settings/sub")
  action switchSettings:
    nav = select(nav, "settings")
  action switchInbox:
    nav = select(nav, "inbox")
  view:
    column width="100%" height="100%":
      main navigationBack="back" flex=1 min-height=0 width="100%" position="relative":
        for t in nav.tabs key=t.name:
          column position="absolute" inset=0:
            for e in t.stack key=e.id:
              column navigationKey=`${e.id}` navigationBar="none" position="absolute" inset=0:
                if e.name == "inbox":
                  text "Inbox Root"
                  button press=openItem testId="open-item":
                    text "Open Item"
                elif e.name == "item":
                  text "Inbox Item" testId="inbox-item"
                elif e.name == "settings":
                  text "Settings Root" testId="settings-root"
                  button press=openSub testId="open-sub":
                    text "Open Sub"
                else:
                  text "Settings Sub" testId="settings-sub"
      row height=48 width="100%":
        button press=switchInbox testId="tab-inbox":
          text "Inbox"
        button press=switchSettings testId="tab-settings":
          text "Settings"
"##;

const PARITY_WIDE_SPLIT_APP: &str = r##"
routes nav:
  inbox "/" split Inbox width=280 minWidth=600 empty=NoMessage:
    thread "/inbox/:id: uint" Thread
  notfound NotFound

component App:
  view:
    main width="100%" height="100%":
      outlet

component Inbox:
  action openFirst:
    nav = push(nav, "/inbox/7")
  view:
    column width="100%" height="100%":
      text "Inbox"
      button press=openFirst testId="open-first":
        text "Open 7"

component Thread:
  props:
    id: number
  action openNext:
    nav = push(nav, "/inbox/8")
  view:
    column width="100%" height="100%":
      text `Thread ${id}` testId=`thread-${id}`
      button press=openNext testId=`open-next-${id}`:
        text "Next"

component NoMessage:
  view:
    text "Pick a message"

component NotFound:
  props:
    url: string
  view:
    text url
"##;

#[cfg(all(exact_native, exact_dialogs))]
const ROUTED_PENDING_DIALOG_APP: &str = r##"
routes nav:
  home "/"
  detail "/detail"
  extra "/extra"

component App:
  state ticks = 0
  action openDetail:
    nav = push(nav, "/detail")
  action touchAndShowImperative:
    ticks = ticks + 1
    showModal("imp-sheet")
  action touchForDeclarative:
    ticks = ticks + 1
  action pushAfterClose:
    nav = push(nav, "/extra")
  view:
    column width="100%" height="100%":
      main flex=1 min-height=0 width="100%":
        for e in stack(nav) key=e.id:
          column navigationKey=`${e.id}` position="absolute" inset=0:
            if e.name == "home":
              button press=openDetail testId="open-detail":
                text "Detail"
            elif e.name == "detail":
              text `Detail ${ticks}` testId="detail-text"
              button press=touchAndShowImperative testId="open-imp":
                text "Open Imperative"
              button commandfor="decl-sheet" command="show-modal" press=touchForDeclarative testId="open-decl":
                text "Open Declarative"
            else:
              text "Extra" testId="extra-text"
      dialog id="imp-sheet" closedby="any" testId="imp-dialog":
        column width="100%" height=200:
          text "Imperative Sheet"
          button commandfor="decl-sheet" command="show-modal" press=touchForDeclarative testId="open-decl-from-imp":
            text "Stack Declarative"
      dialog id="decl-sheet" closedby="any" close=pushAfterClose testId="decl-dialog":
        column width="100%" height=200:
          text "Declarative Sheet"
          button commandfor="decl-sheet" command="close" testId="close-decl":
            text "Close Declarative"
"##;

#[cfg(all(exact_native, exact_dialogs))]
const STACKED_DIALOGS_APP: &str = r##"
component App:
  view:
    column width="100%" height="100%":
      button commandfor="sheet-a" command="show-modal" testId="open-a":
        text "Open A"
      dialog id="sheet-a" closedby="any" testId="dialog-a":
        column width="100%" height=240:
          text "Sheet A"
          button commandfor="sheet-b" command="show-modal" testId="open-b":
            text "Open B"
      dialog id="sheet-b" closedby="any" testId="dialog-b":
        column width="100%" height=200:
          text "Sheet B"
          button commandfor="sheet-a" command="request-close" testId="req-close-a-from-b":
            text "Request Close A"
"##;

fn take_and_apply(engine: &mut CoreEngine, snap: &mut exact_scene::Snapshot) -> u64 {
    while engine.run() != Verdict::Idle {}
    let rev = engine
        .take_revision()
        .expect("take revision")
        .expect("expected revision");
    let rev_num = rev.header.revision;
    snap.apply(&rev).expect("apply scene revision");
    let ack = Acknowledgement::new(
        rev.header.session,
        rev.header.revision,
        rev.header.generation,
    );
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    rev_num
}

pub(crate) fn boot_session_viewport(source: &str, width: f32, height: f32) -> Session {
    let plan = contract::compile(source)
        .expect("compile contract")
        .encode();
    Session::boot(
        &plan,
        1,
        Viewport {
            width,
            height,
            font: 16.0,
        },
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .expect("boot session")
}

fn boot_session(source: &str) -> Session {
    boot_session_viewport(source, 390.0, 844.0)
}

pub(crate) fn decode_entr_from_delta(
    delta: &[u8],
) -> Vec<exact_android::entries_delta::EntryDeltaRow> {
    let magic = ENTRIES_TAIL_MAGIC.to_le_bytes();
    (0..delta.len().saturating_sub(4))
        .rev()
        .find_map(|pos| {
            (delta[pos..pos + 4] == magic)
                .then(|| decode_entries_tail(&delta[pos..]))
                .flatten()
        })
        .expect("ENTR tail in delta")
}

#[test]
fn entries_delta_strips_back_guarded_bit_from_wire_order_and_marks_back_top() {
    let compiled = contract::compile(GUARDED_LOWER_STACK_APP).expect("compile guarded stack app");
    let plan = Plan::decode(&compiled.encode()).expect("decode plan");
    let mut engine = CoreEngine::new(
        plan,
        1,
        HostInputs {
            viewport: PHONE_VP,
            platform: Box::new(FixedPlatform),
            column: StyleColumn::Web,
        },
    )
    .expect("create CoreEngine");
    engine.select_back_guards().expect("enable back guards");
    engine.open("/").expect("open home");
    let mut snap = exact_scene::Snapshot::default();
    let _ = take_and_apply(&mut engine, &mut snap);

    let initial_rows = extract_entries_with(&snap, &[], None, None);
    assert_eq!(initial_rows.len(), 1);
    assert!(initial_rows[0].back_guarded, "home route is back-guarded");
    assert_eq!(
        initial_rows[0].order & (1 << 31),
        0,
        "wire order must strip bit 31 BACK_GUARDED flag"
    );

    // Push unguarded detail over guarded home; guarded home's wire order must stay < detail's order,
    // selected_orders range checks must still select it, and is_back_top marks only detail.
    let open_id = match engine
        .sync(Question::Find {
            test_id: "open-detail".into(),
        })
        .expect("find open-detail")
    {
        Answered::Node(Some(id)) => id,
        other => panic!("missing open-detail node: {other:?}"),
    };
    assert_eq!(engine.post(Event::Press { node: open_id }), Verdict::Queued);
    let _ = take_and_apply(&mut engine, &mut snap);

    let top_visit = engine.back_top_visit();
    let raw_rows = extract_entries_with(&snap, &[], Some(0..2), top_visit);
    let mut tail = Vec::new();
    encode_entries_tail(&mut tail, &raw_rows);
    let pushed_rows = decode_entries_tail(&tail).expect("decode ENTR tail");
    assert_eq!(pushed_rows.len(), 2);
    let guarded_home = pushed_rows
        .iter()
        .find(|r| r.back_guarded)
        .expect("guarded lower entry");
    let unguarded_detail = pushed_rows
        .iter()
        .find(|r| !r.back_guarded)
        .expect("unguarded top entry");
    assert!(
        guarded_home.selected,
        "selected_orders range must match entry.stack_order() with bit 31 stripped"
    );
    assert!(!guarded_home.is_back_top);
    assert!(unguarded_detail.is_back_top);
    assert_eq!(Some(unguarded_detail.visit), top_visit);
    assert_eq!(
        guarded_home.order & (1 << 31),
        0,
        "covered guarded entry wire order must not carry bit 31"
    );
    assert!(
        guarded_home.order < unguarded_detail.order,
        "guarded lower entry order ({}) must remain below unguarded top entry ({})",
        guarded_home.order,
        unguarded_detail.order
    );
}

#[cfg(exact_native)]
#[test]
fn session_wire_strips_back_guarded_bit_from_entr_tail() {
    // Works under `--cfg exact_native` alone (without `--cfg exact_dialogs`) because
    // core_engine::boot_with_plan enables back_guards whenever the plan requires them.
    let mut session = boot_session(GUARDED_LOWER_STACK_APP);
    let first = session.take_and_acknowledge_delta().expect("initial delta");
    let mut mirror = Mirror::default();
    mirror.apply(&first);
    let open_id = mirror
        .by_test_id("open-detail")
        .expect("open-detail button");
    let open_gen = mirror.nodes[&open_id].generation;
    assert!(session.press(mirror.revision, open_id, open_gen, 10));
    let second = session
        .take_and_acknowledge_delta()
        .expect("pushed detail delta");
    let pushed_rows = decode_entr_from_delta(&second);
    assert_eq!(pushed_rows.len(), 2);
    let guarded_home = pushed_rows
        .iter()
        .find(|r| r.back_guarded)
        .expect("guarded home entry");
    let unguarded_detail = pushed_rows
        .iter()
        .find(|r| !r.back_guarded)
        .expect("unguarded detail entry");
    assert_eq!(guarded_home.order & (1 << 31), 0);
    assert!(guarded_home.order < unguarded_detail.order);
    assert!(unguarded_detail.is_back_top);
    assert!(!guarded_home.is_back_top);
}

#[test]
fn back_if_visit_refuses_stale_swipe_during_withheld_publication_and_seeded_unqualified_fails() {
    let setup = || {
        let mut session = boot_session(GUARDED_LOWER_STACK_APP);
        let d0 = session.take_and_acknowledge_delta().expect("home delta");
        let mut mirror = Mirror::default();
        mirror.apply(&d0);
        let open_detail = mirror.by_test_id("open-detail").expect("open-detail");
        assert!(session.press(
            mirror.revision,
            open_detail,
            mirror.nodes[&open_detail].generation,
            10
        ));
        // Take Detail's delta WITHOUT acknowledging it: publication stays InFlight (withheld).
        let d1 = session.take_delta().expect("detail delta").to_vec();
        mirror.apply(&d1);
        let visit_b = decode_entr_from_delta(&d1)
            .into_iter()
            .find(|r| r.is_back_top)
            .expect("detail entry")
            .visit;

        // Owner advances to Extra (visit C) while Detail's delta is still in flight.
        let open_extra = mirror.by_test_id("open-extra").expect("open-extra");
        assert!(session.press(
            mirror.revision,
            open_extra,
            mirror.nodes[&open_extra].generation,
            20
        ));
        assert!(
            session.take_delta().is_none(),
            "Extra's publication must remain withheld while Detail is in flight"
        );
        let visit_c = session.back_top_visit().expect("live top is Extra");
        assert_ne!(visit_b, visit_c);
        (session, visit_b, visit_c)
    };

    // 1. Real path: back_if_visit(visit_b) refuses because live top is already visit_c.
    let (mut fenced, visit_b, visit_c) = setup();
    assert!(
        !fenced.back_if_visit(visit_b, 30),
        "stale swipe for Detail must be refused once owner pushed Extra"
    );
    assert_eq!(
        fenced.back_top_visit(),
        Some(visit_c),
        "Extra must remain on top after stale swipe refusal"
    );
    // Matching visit_c commits cleanly.
    assert!(fenced.back_if_visit(visit_c, 40));
    assert_eq!(fenced.back_top_visit(), Some(visit_b));

    // 2. Seeded failure (W1): unqualified back() pops the newly pushed Extra route.
    let (mut seeded, visit_b_seeded, visit_c_seeded) = setup();
    assert_ne!(visit_b_seeded, visit_c_seeded);
    assert!(seeded.back(30));
    assert_eq!(
        seeded.back_top_visit(),
        Some(visit_b_seeded),
        "seeded unqualified back() erroneously pops Extra"
    );
}

#[cfg(any(exact_back_fence, exact_dialogs))]
#[test]
fn post_back_for_visit_drops_when_due_timer_pushes_new_route_before_dispatch() {
    // Regression: a due timer action queued/fired right before Event::Back dispatches pushes Extra
    // (visit C) after Detail (visit B) was live at posting time. post_back_for_visit(B) validates
    // inside CoreEngine::run() AFTER due work and drops cleanly instead of popping Extra.
    let setup = || {
        let compiled = contract::compile(DUE_TIMER_PUSH_APP).expect("compile due timer push app");
        let plan = Plan::decode(&compiled.encode()).expect("decode plan");
        let mut engine = CoreEngine::new(
            plan,
            1,
            HostInputs {
                viewport: PHONE_VP,
                platform: Box::new(FixedPlatform),
                column: StyleColumn::Web,
            },
        )
        .expect("create CoreEngine");
        engine.open("/").expect("open home");
        let mut snap = exact_scene::Snapshot::default();
        let _ = take_and_apply(&mut engine, &mut snap);

        let open_id = match engine
            .sync(Question::Find {
                test_id: "open-and-arm".into(),
            })
            .expect("find open-and-arm")
        {
            Answered::Node(Some(id)) => id,
            other => panic!("missing open-and-arm node: {other:?}"),
        };
        assert_eq!(engine.post(Event::Press { node: open_id }), Verdict::Queued);
        let _ = take_and_apply(&mut engine, &mut snap);
        let visit_b = engine.back_top_visit().expect("Detail is live top");
        // Queue a Clock advance past the 50ms deadline FIRST, then queue Back before running!
        assert_eq!(
            engine.post(Event::Clock { by_ms: Some(60.0) }),
            Verdict::Queued
        );
        (engine, visit_b)
    };

    // 1. Real path: post_back_fenced(Some(visit_b)) drops after the due timer pushes Extra.
    let (mut fenced, visit_b) = setup();
    assert_eq!(fenced.post_back_fenced(Some(visit_b)), Verdict::Queued);
    assert_eq!(fenced.run(), Verdict::Accepted); // clock fires `after 50`, pushing Extra
    let visit_c = fenced.back_top_visit().expect("Extra pushed by due timer");
    assert_ne!(visit_b, visit_c);
    assert_eq!(
        fenced.run(),
        Verdict::Dropped,
        "visit-fenced Back must drop at dispatch time after due timer pushed Extra"
    );
    assert_eq!(
        fenced.back_top_visit(),
        Some(visit_c),
        "Extra stays on top after fenced Back drops"
    );

    // 2. Seeded failure (W1): unqualified Event::Back pops Extra.
    let (mut seeded, visit_b_seeded) = setup();
    assert_eq!(seeded.post(Event::Back), Verdict::Queued);
    assert_eq!(seeded.run(), Verdict::Accepted);
    assert_eq!(seeded.run(), Verdict::Accepted);
    assert_eq!(
        seeded.back_top_visit(),
        Some(visit_b_seeded),
        "seeded unqualified Event::Back erroneously pops Extra"
    );

    // 3. Queue transfer round-trip (take_posted -> restore_posted) preserves dispatch fences.
    let (mut xfer, visit_b_xfer) = setup();
    assert_eq!(xfer.post_back_fenced(Some(visit_b_xfer)), Verdict::Queued);
    let saved = xfer.take_posted().expect("take_posted");
    assert_eq!(saved.len(), 2);
    xfer.restore_posted(saved).expect("restore_posted");
    assert_eq!(xfer.run(), Verdict::Accepted);
    let visit_c_xfer = xfer.back_top_visit().expect("Extra pushed after restore");
    assert_ne!(visit_b_xfer, visit_c_xfer);
    assert_eq!(
        xfer.run(),
        Verdict::Dropped,
        "restored fenced Back must still drop after due timer pushes Extra"
    );
    assert_eq!(xfer.back_top_visit(), Some(visit_c_xfer));

    // 4. Raw event-only drain (take_posted_events) drops fenced inputs fail-closed (P13).
    let (mut raw_drain, visit_b_raw) = setup();
    assert_eq!(
        raw_drain.post_back_fenced(Some(visit_b_raw)),
        Verdict::Queued
    );
    let raw_events = raw_drain.take_posted_events();
    assert_eq!(
        raw_events.len(),
        1,
        "only unfenced Clock survives raw event drain"
    );
    assert!(matches!(raw_events[0], Event::Clock { .. }));

    // 5. restore_posted refuses a pre-auth-fence PostedInputs carrier fail-closed after a sibling
    //    auth-fence bump so a saved direct Back cannot resurrect across logout/login.
    let auth_plan = Plan::decode(&contract::compile(DUE_TIMER_PUSH_APP).unwrap().encode()).unwrap();
    let auth_app = exact_core_engine::ExactApp::new(auth_plan);
    let mut win_a = CoreEngine::new(
        auth_app.plan(),
        10,
        HostInputs {
            viewport: Viewport {
                width: 390.0,
                height: 844.0,
                font: 16.0,
            },
            platform: Box::new(FixedPlatform),
            column: StyleColumn::Web,
        },
    )
    .expect("create win_a");
    win_a.attach_app(auth_app.clone(), true, || {});
    win_a.open("/detail").expect("open detail");
    let mut snap_a = exact_scene::Snapshot::default();
    let _ = take_and_apply(&mut win_a, &mut snap_a);
    assert_eq!(win_a.post_back_fenced(None), Verdict::Queued);
    let pre_fence = win_a.take_posted().expect("take pre-fence Back");
    assert_eq!(pre_fence.len(), 1);
    auth_app.broadcast_fence(99, "/".to_owned());
    assert_eq!(
        win_a.restore_posted(pre_fence),
        Err(Verdict::Dropped),
        "restore_posted must refuse pre-auth-fence carrier after intervening auth reset"
    );
    assert_eq!(
        win_a.run(),
        Verdict::Idle,
        "no pre-auth-fence input may survive rejected restore_posted"
    );

    // 5b. A stale carrier rejected after an already-observed auth reset must NOT strip fences
    //     belonging to newer inputs queued in the current epoch.
    win_a.open("/").expect("open home at epoch 1");
    let _ = take_and_apply(&mut win_a, &mut snap_a);
    assert_eq!(win_a.post_back_fenced(None), Verdict::Queued);
    let epoch1_stale = win_a.take_posted().expect("take epoch-1 carrier");
    auth_app.broadcast_fence(99, "/".to_owned());
    win_a.open("/").expect("observe epoch-2 reset at home");
    let _ = take_and_apply(&mut win_a, &mut snap_a);
    let open_arm_id = match win_a
        .sync(Question::Find {
            test_id: "open-and-arm".into(),
        })
        .expect("find open-and-arm")
    {
        Answered::Node(Some(id)) => id,
        other => panic!("missing open-and-arm node: {other:?}"),
    };
    assert_eq!(
        win_a.post(Event::Press { node: open_arm_id }),
        Verdict::Queued
    );
    let _ = take_and_apply(&mut win_a, &mut snap_a);
    let detail_epoch2 = win_a.back_top_visit().expect("detail visit at epoch 2");
    assert_eq!(
        win_a.post(Event::Clock { by_ms: Some(60.0) }),
        Verdict::Queued
    );
    assert_eq!(win_a.post_back_fenced(Some(detail_epoch2)), Verdict::Queued);
    assert_eq!(
        win_a.restore_posted(epoch1_stale),
        Err(Verdict::Dropped),
        "stale epoch-1 carrier must be refused while epoch-2 queue is populated"
    );
    assert_eq!(win_a.run(), Verdict::Accepted);
    assert_eq!(
        win_a.run(),
        Verdict::Dropped,
        "rejected stale restore_posted must NOT clear newer epoch-2 queue fences"
    );
    assert_ne!(
        win_a.back_top_visit(),
        Some(detail_epoch2),
        "Extra pushed by epoch-2 timer remains on top (Back dropped)"
    );
    assert!(win_a.back_top_visit().is_some());
}

#[cfg(all(exact_native, exact_dialogs))]
#[test]
fn light_dismiss_refuses_non_topmost_stacked_dialog_while_request_close_and_programmatic_cascade() {
    let mut session = boot_session(STACKED_DIALOGS_APP);
    let d0 = session.take_and_acknowledge_delta().expect("initial delta");
    let mut mirror = Mirror::default();
    mirror.apply(&d0);

    // Open Sheet A, then stack Sheet B above Sheet A.
    let open_a = mirror.by_test_id("open-a").expect("open-a");
    assert!(session.press(
        mirror.revision,
        open_a,
        mirror.nodes[&open_a].generation,
        10
    ));
    let d1 = session.take_and_acknowledge_delta().expect("sheet-a delta");
    mirror.apply(&d1);

    let open_b = mirror.any_by_test_id("open-b")[0];
    assert!(session.press(
        mirror.revision,
        open_b,
        mirror.nodes[&open_b].generation,
        20
    ));
    let d2 = session.take_and_acknowledge_delta().expect("sheet-b delta");
    mirror.apply(&d2);

    let dialog_a = mirror.any_by_test_id("dialog-a")[0];
    let dialog_b = mirror.any_by_test_id("dialog-b")[0];
    let gen_a = mirror.nodes[&dialog_a].generation;
    let gen_b = mirror.nodes[&dialog_b].generation;

    // 1. Light-dismiss targeting non-topmost Sheet A must be refused without closing Sheet B
    //    and without forcing an unnecessary unchanged delta (P1).
    assert!(
        !session.dismiss_dialog(dialog_a, gen_a, true, 30),
        "non-topmost light-dismiss must be refused"
    );
    assert!(
        session.take_and_acknowledge_delta().is_none(),
        "pure stale non-topmost light-dismiss refusal must emit no extra delta"
    );

    // 2. Declarative `commandfor="sheet-a" command="request-close"` from inside Sheet B MUST
    //    cascade and close both Sheet B and Sheet A (matching Apple DialogHost.requestClose).
    let req_close_a = mirror.any_by_test_id("req-close-a-from-b")[0];
    assert!(session.press(
        mirror.revision,
        req_close_a,
        mirror.nodes[&req_close_a].generation,
        35
    ));
    while let Some(delta) = session.take_and_acknowledge_delta() {
        mirror.apply(&delta);
    }
    assert!(
        !session.dismiss_dialog(dialog_b, gen_b, true, 40),
        "declarative request-close on Sheet A must cascade stacked Sheet B"
    );
    assert!(
        !session.dismiss_dialog(dialog_a, gen_a, true, 41),
        "declarative request-close must close Sheet A"
    );

    // 3. Re-open A and B, verify topmost light-dismiss closes B leaving A open, then A closes.
    let open_a = mirror.by_test_id("open-a").expect("open-a 2");
    assert!(session.press(
        mirror.revision,
        open_a,
        mirror.nodes[&open_a].generation,
        50
    ));
    let d3 = session.take_and_acknowledge_delta().expect("reopen-a");
    mirror.apply(&d3);
    let open_b = mirror.any_by_test_id("open-b")[0];
    assert!(session.press(
        mirror.revision,
        open_b,
        mirror.nodes[&open_b].generation,
        60
    ));
    let d4 = session.take_and_acknowledge_delta().expect("reopen-b");
    mirror.apply(&d4);
    let dialog_a = mirror.any_by_test_id("dialog-a")[0];
    let dialog_b = mirror.any_by_test_id("dialog-b")[0];
    let gen_a = mirror.nodes[&dialog_a].generation;
    let gen_b = mirror.nodes[&dialog_b].generation;
    assert!(session.dismiss_dialog(dialog_b, gen_b, true, 70));
    let d5 = session.take_and_acknowledge_delta().expect("close-b delta");
    mirror.apply(&d5);
    assert!(
        session.dismiss_dialog(dialog_a, gen_a, true, 80),
        "Sheet A is now topmost and dismissable"
    );
    let _ = session.take_and_acknowledge_delta();

    // 4. Re-open A and B, verify programmatic close_dialog_and_notify(A) still cascades B.
    let open_a = mirror.by_test_id("open-a").expect("open-a 3");
    assert!(session.press(
        mirror.revision,
        open_a,
        mirror.nodes[&open_a].generation,
        90
    ));
    let d6 = session.take_and_acknowledge_delta().expect("reopen-a 2");
    mirror.apply(&d6);
    let open_b = mirror.any_by_test_id("open-b")[0];
    assert!(session.press(
        mirror.revision,
        open_b,
        mirror.nodes[&open_b].generation,
        100
    ));
    let d7 = session.take_and_acknowledge_delta().expect("reopen-b 2");
    mirror.apply(&d7);
    let dialog_a = mirror.any_by_test_id("dialog-a")[0];
    assert!(session.close_dialog_and_notify(dialog_a, 110));
    let _ = session.take_and_acknowledge_delta();
    assert!(
        !session.dismiss_dialog(dialog_b, gen_b, true, 120),
        "programmatic close of Sheet A must still cascade stacked Sheet B"
    );
}

#[cfg(all(exact_native, exact_dialogs))]
#[test]
fn pending_dialog_presentation_blocks_activity_back_before_acknowledgment() {
    let mut session = boot_session(ROUTED_PENDING_DIALOG_APP);
    let d0 = session.take_and_acknowledge_delta().expect("initial delta");
    let mut mirror = Mirror::default();
    mirror.apply(&d0);

    let open_detail = mirror.by_test_id("open-detail").expect("open-detail");
    assert!(session.press(
        mirror.revision,
        open_detail,
        mirror.nodes[&open_detail].generation,
        10
    ));
    let d1 = session.take_and_acknowledge_delta().expect("detail delta");
    mirror.apply(&d1);
    let detail_visit = session.back_top_visit().expect("detail top visit");

    // 1. Imperative showModal("imp-sheet") with delta taken but acknowledgment withheld:
    //    `dialogs.open` is still empty while `in_flight` holds ShowModal. Activity Back must be refused.
    let open_imp = mirror.by_test_id("open-imp").expect("open-imp");
    assert!(session.press(
        mirror.revision,
        open_imp,
        mirror.nodes[&open_imp].generation,
        20
    ));
    let in_flight_imp = session.take_delta().expect("imperative dialog delta");
    mirror.apply(in_flight_imp);
    let exact_android::FlightState::InFlight {
        flight_seq: imp_seq,
        revision: imp_rev,
        generation: imp_gen,
        ..
    } = session.flight_state()
    else {
        panic!("expected InFlight delta");
    };
    assert!(
        !session.back_if_visit(detail_visit, 25),
        "fenced Back must refuse while imperative showModal is in flight before ack"
    );
    assert!(
        !session.back(26),
        "direct Back must refuse while imperative showModal is in flight before ack"
    );
    assert_eq!(session.back_top_visit(), Some(detail_visit));
    assert!(session.acknowledge_delta(imp_seq, imp_rev, imp_gen));
    while let Some(delta) = session.take_and_acknowledge_delta() {
        mirror.apply(&delta);
    }
    let imp_dialog = mirror.any_by_test_id("imp-dialog")[0];
    let imp_dialog_gen = mirror.nodes[&imp_dialog].generation;
    // 2. While `imp-dialog` is open, a deferred declarative `show-modal` for `decl-sheet` must
    //    refuse BOTH Activity Back AND light-dismiss on the older `imp-dialog`.
    let stack_decl = mirror.any_by_test_id("open-decl-from-imp")[0];
    assert!(session.press(
        mirror.revision,
        stack_decl,
        mirror.nodes[&stack_decl].generation,
        30
    ));
    assert!(!session.back_if_visit(detail_visit, 31));
    assert!(!session.back(32));
    assert!(
        !session.dismiss_dialog(imp_dialog, imp_dialog_gen, true, 33),
        "light-dismiss on lower open sheet must refuse while newer dialog is pending presentation"
    );
    let mut last_entries_before_close = Vec::new();
    while let Some(delta) = session.take_and_acknowledge_delta() {
        last_entries_before_close = decode_entr_from_delta(&delta);
        mirror.apply(&delta);
    }
    // 3. Declarative `command="close"` whose close handler pushes `/extra` emits a tail-only delta:
    //    `ENTR` must preserve the exact displayed snapshot entry rows (visit, top, incoming, column rects)
    //    until `/extra` lands.
    let close_decl = mirror.any_by_test_id("close-decl")[0];
    assert!(session.press(
        mirror.revision,
        close_decl,
        mirror.nodes[&close_decl].generation,
        50
    ));
    let tail_delta = session
        .take_and_acknowledge_delta()
        .expect("tail-only close delta");
    let tail_entries = decode_entr_from_delta(&tail_delta);
    assert_eq!(
        tail_entries, last_entries_before_close,
        "tail-only delta after close-handler navigation must preserve full snapshot entry equality"
    );
    assert!(
        tail_entries.iter().any(|e| e.visit == detail_visit && e.is_back_top),
        "tail-only delta after close-handler navigation must keep snapshot's top visit as is_back_top"
    );
    while let Some(delta) = session.take_and_acknowledge_delta() {
        mirror.apply(&delta);
    }
    assert!(session.close_dialog_and_notify(imp_dialog, 55));
    while let Some(delta) = session.take_and_acknowledge_delta() {
        mirror.apply(&delta);
    }
    let extra_visit = session
        .back_top_visit()
        .expect("Extra pushed by close handler");
    assert_ne!(extra_visit, detail_visit);
    assert!(session.back_if_visit(extra_visit, 60));
    assert_eq!(session.back_top_visit(), Some(detail_visit));
    assert!(session.back_if_visit(detail_visit, 70));
    assert_eq!(session.back_top_visit(), None);
}

#[cfg(all(exact_native, exact_dialogs))]
#[test]
fn due_timer_show_modal_blocks_fenced_and_direct_back_at_engine_dispatch() {
    const TIMER_MODAL_APP: &str = r##"
routes nav:
  home "/"
  detail "/detail"

component App:
  state armed = false
  state cancels = 0
  action openDetailAndArm:
    nav = push(nav, "/detail")
    armed = true
  action openLiveSheet:
    showModal("live-sheet")
  action onCancelLive:
    cancels = cancels + 1
  action openModalLater:
    armed = false
    showModal("due-sheet")
  task fireLater when armed:
    after(50, openModalLater)
  view:
    column width="100%" height="100%":
      text `cancels=${cancels}` testId="cancel-count"
      main flex=1 min-height=0 width="100%":
        for e in stack(nav) key=e.id:
          column navigationKey=`${e.id}` position="absolute" inset=0:
            if e.name == "home":
              button press=openDetailAndArm testId="open-and-arm":
                text "Open Detail"
            else:
              column:
                text "Detail" testId="detail-text"
                button press=openLiveSheet testId="open-live":
                  text "Open Live"
      dialog id="live-sheet" closedby="any" cancel=onCancelLive testId="live-dialog":
        column width="100%" height=180:
          text "Live Sheet"
      dialog id="due-sheet" closedby="any" testId="due-dialog":
        column width="100%" height=200:
          text "Due Modal"
"##;

    let setup = || {
        let compiled = contract::compile(TIMER_MODAL_APP).expect("compile timer modal app");
        let plan = Plan::decode(&compiled.encode()).expect("decode plan");
        let mut engine = CoreEngine::new(
            plan,
            1,
            HostInputs {
                viewport: PHONE_VP,
                platform: Box::new(FixedPlatform),
                column: StyleColumn::Web,
            },
        )
        .expect("create CoreEngine");
        engine
            .select_dialog_commands()
            .expect("select dialog commands");
        engine.open("/").expect("open home");
        let mut snap = exact_scene::Snapshot::default();
        let _ = take_and_apply(&mut engine, &mut snap);

        let open_id = match engine
            .sync(Question::Find {
                test_id: "open-and-arm".into(),
            })
            .expect("find")
        {
            Answered::Node(Some(id)) => id,
            other => panic!("missing open-and-arm node: {other:?}"),
        };
        assert_eq!(engine.post(Event::Press { node: open_id }), Verdict::Queued);
        let _ = take_and_apply(&mut engine, &mut snap);
        let detail_visit = engine.back_top_visit().expect("Detail is live top");
        assert_eq!(
            engine.post(Event::Clock { by_ms: Some(60.0) }),
            Verdict::Queued
        );
        (engine, snap, detail_visit)
    };

    // Fenced visit Back and Android direct fenced Back must drop when a due timer stages showModal.
    let (mut fenced, _, detail_visit) = setup();
    assert_eq!(fenced.post_back_fenced(Some(detail_visit)), Verdict::Queued);
    assert_eq!(fenced.run(), Verdict::Accepted);
    assert!(fenced.has_pending_dialog_show());
    assert_eq!(fenced.run(), Verdict::Dropped);
    assert_eq!(fenced.back_top_visit(), Some(detail_visit));

    let (mut direct, _, detail_visit_direct) = setup();
    assert_eq!(direct.post_back_fenced(None), Verdict::Queued);
    assert_eq!(direct.run(), Verdict::Accepted);
    assert!(direct.has_pending_dialog_show());
    assert_eq!(direct.run(), Verdict::Dropped);
    assert_eq!(direct.back_top_visit(), Some(detail_visit_direct));

    let (mut unfenced, _, _) = setup();
    assert_eq!(unfenced.post(Event::Back), Verdict::Queued);
    assert_eq!(unfenced.run(), Verdict::Accepted);
    assert!(unfenced.has_pending_dialog_show());
    assert_eq!(unfenced.run(), Verdict::Accepted);
    assert_eq!(unfenced.back_top_visit(), None);

    // Positive control + fenced check for live-sheet RequestClose against due-timer showModal:
    let setup_with_live_sheet = |arm_timer: bool| {
        let compiled = contract::compile(TIMER_MODAL_APP).expect("compile timer modal app");
        let plan = Plan::decode(&compiled.encode()).expect("decode plan");
        let mut engine = CoreEngine::new(
            plan,
            1,
            HostInputs {
                viewport: PHONE_VP,
                platform: Box::new(FixedPlatform),
                column: StyleColumn::Web,
            },
        )
        .expect("create CoreEngine");
        engine
            .select_dialog_commands()
            .expect("select dialog commands");
        engine.open("/").expect("open home");
        let mut snap = exact_scene::Snapshot::default();
        let _ = take_and_apply(&mut engine, &mut snap);
        let open_id = match engine
            .sync(Question::Find {
                test_id: "open-and-arm".into(),
            })
            .expect("find open-and-arm")
        {
            Answered::Node(Some(id)) => id,
            other => panic!("missing open-and-arm: {other:?}"),
        };
        assert_eq!(engine.post(Event::Press { node: open_id }), Verdict::Queued);
        let _ = take_and_apply(&mut engine, &mut snap);
        let open_live = match engine
            .sync(Question::Find {
                test_id: "open-live".into(),
            })
            .expect("find open-live")
        {
            Answered::Node(Some(id)) => id,
            other => panic!("missing open-live: {other:?}"),
        };
        assert_eq!(
            engine.post(Event::Press { node: open_live }),
            Verdict::Queued
        );
        while engine.run() != Verdict::Idle {}
        assert!(
            engine.has_pending_dialog_show(),
            "live-sheet showModal must stage dialog command"
        );
        let rev = engine
            .take_revision()
            .expect("take revision")
            .expect("expected live-sheet revision");
        snap.apply(&rev).expect("apply live-sheet revision");
        assert!(
            engine.has_pending_dialog_show(),
            "live-sheet showModal stays in flight before ack"
        );
        let ack = Acknowledgement::new(
            rev.header.session,
            rev.header.revision,
            rev.header.generation,
        );
        let cmds = exact_engine_api::DialogCommands::acknowledge_dialogs(&mut engine, ack)
            .expect("acknowledge_dialogs");
        assert!(
            !cmds.is_empty(),
            "live-sheet showModal must deliver dialog command"
        );
        assert!(
            !engine.has_pending_dialog_show(),
            "live-sheet presented after ack"
        );
        let live_dlg = match engine
            .sync(Question::Find {
                test_id: "live-dialog".into(),
            })
            .expect("find live-dialog")
        {
            Answered::Node(Some(id)) => id,
            other => panic!("missing live-dialog: {other:?}"),
        };
        exact_engine_api::DialogCommands::set_presented_dialogs(&mut engine, &[live_dlg]);
        let live_gen = snap
            .item(live_dlg)
            .expect("live-dialog item")
            .node
            .generation;
        let rev = snap.header.revision;
        if arm_timer {
            assert_eq!(
                engine.post(Event::Clock { by_ms: Some(60.0) }),
                Verdict::Queued
            );
        }
        (
            engine,
            snap,
            exact_scene::Target::new(rev, live_dlg, live_gen),
        )
    };

    let read_cancels = |engine: &mut CoreEngine, snap: &mut exact_scene::Snapshot| -> String {
        let _ = take_and_apply(engine, snap);
        let cid = match engine
            .sync(Question::Find {
                test_id: "cancel-count".into(),
            })
            .expect("find cancel-count")
        {
            Answered::Node(Some(id)) => id,
            other => panic!("missing cancel-count: {other:?}"),
        };
        snap.row::<exact_scene::Text>(cid)
            .map_or("", |(_, s)| s)
            .to_string()
    };

    // Positive control: unfenced RequestClose reaches live-sheet's cancel handler (cancels == 1).
    let (mut pos_eng, mut pos_snap, pos_target) = setup_with_live_sheet(false);
    assert_eq!(
        pos_eng.post(Event::Native {
            target: pos_target,
            kind: exact_scene::NativeEvent::RequestClose,
            request: 7,
            value: String::new(),
        }),
        Verdict::Queued
    );
    assert_eq!(pos_eng.run(), Verdict::Accepted);
    assert_eq!(
        read_cancels(&mut pos_eng, &mut pos_snap),
        "cancels=1",
        "positive control: unfenced RequestClose must reach live-sheet cancel handler"
    );

    // Fenced RequestClose drops when a due timer stages showModal("due-sheet") before dispatch
    // (cancels stays 0; lower sheet never receives cancel underneath the due sheet).
    let (mut dlg_fenced, mut dlg_snap, dlg_target) = setup_with_live_sheet(true);
    assert_eq!(
        dlg_fenced.post(Event::Native {
            target: dlg_target,
            kind: exact_scene::NativeEvent::RequestClose,
            request: 8,
            value: String::new(),
        }),
        Verdict::Queued
    );
    dlg_fenced.fence_last_queued_for_dialog();
    assert_eq!(dlg_fenced.run(), Verdict::Accepted);
    assert!(dlg_fenced.has_pending_dialog_show());
    assert_eq!(dlg_fenced.run(), Verdict::Dropped);
    assert_eq!(
        read_cancels(&mut dlg_fenced, &mut dlg_snap),
        "cancels=0",
        "fenced RequestClose must drop before invoking live-sheet cancel when due timer opens due-sheet"
    );
}

#[test]
fn routes_back_top_and_popped_visits_match_exact_route_back_and_dismiss_group() {
    let compiled = contract::compile(GUARDED_LOWER_STACK_APP).expect("compile app");
    let plan = Plan::decode(&compiled.encode()).expect("decode plan");
    let mut engine = CoreEngine::new(
        plan,
        1,
        HostInputs {
            viewport: PHONE_VP,
            platform: Box::new(FixedPlatform),
            column: StyleColumn::Web,
        },
    )
    .expect("create CoreEngine");
    engine.open("/").expect("open home");
    let mut snap = exact_scene::Snapshot::default();
    let _ = take_and_apply(&mut engine, &mut snap);
    assert_eq!(engine.back_top_visit(), None);
    assert!(engine.back_popped_visits().is_empty());

    for btn in ["open-detail", "open-extra"] {
        let id = match engine
            .sync(Question::Find {
                test_id: btn.into(),
            })
            .expect("find btn")
        {
            Answered::Node(Some(id)) => id,
            other => panic!("missing {btn}: {other:?}"),
        };
        assert_eq!(engine.post(Event::Press { node: id }), Verdict::Queued);
        let _ = take_and_apply(&mut engine, &mut snap);
    }
    let top_before = engine.back_top_visit().expect("Extra is top");
    let popped = engine.back_popped_visits();
    assert_eq!(popped, vec![top_before]);
    assert_eq!(engine.post(Event::Back), Verdict::Queued);
    let _ = take_and_apply(&mut engine, &mut snap);
    let top_after = engine.back_top_visit().expect("Detail after Back");
    assert_ne!(top_after, top_before);
    assert!(
        !snap.entries().iter().any(|(e, _)| e.visit == top_before),
        "back_popped_visits must match the exact visit removed by Event::Back"
    );

    // Live inspector dismiss_group: CoreEngine::back_popped_visits() returns BOTH the detail
    // root and inspector visit when an inspector is attached to detail, matching Event::Back.
    const LIVE_INSPECTOR_APP: &str = r#"
routes nav:
  home "/":
    detail "/detail":
      info "/detail/info"
component App:
  action follow(url: string):
    nav = push(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationSplit="split" testId="sidebar" position="absolute" inset=0:
            link href="/detail" height=64 testId="open-detail":
              text "Detail"
        if e.name == "detail":
          column navigationKey=`${e.id}` testId="detail" position="absolute" inset=0:
            link href="/detail/info" height=64 testId="open-info":
              text "Info"
        if e.name == "info":
          column navigationKey=`${e.id}` navigationPresentation="modal" navigationInspector=true testId="info" position="absolute" inset=0:
            text "Inspector"
"#;
    let insp_plan = Plan::decode(&contract::compile(LIVE_INSPECTOR_APP).unwrap().encode()).unwrap();
    let mut insp = CoreEngine::new(
        insp_plan,
        2,
        HostInputs {
            viewport: Viewport {
                width: 1024.0,
                height: 810.0,
                font: 16.0,
            },
            platform: Box::new(FixedPlatform),
            column: StyleColumn::Web,
        },
    )
    .expect("create inspector engine");
    insp.open("/detail/info").expect("open detail + inspector");
    let mut insp_snap = exact_scene::Snapshot::default();
    let _ = take_and_apply(&mut insp, &mut insp_snap);
    let info_visit = insp.back_top_visit().expect("info visit");
    let detail_visit = insp_snap
        .entries()
        .iter()
        .find(|(e, _)| e.column == 1)
        .expect("detail entry in column 1")
        .0
        .visit;
    let info_node = insp_snap
        .entries()
        .iter()
        .find(|(e, _)| e.visit == info_visit)
        .expect("info entry")
        .0
        .node;
    let info_gen = insp_snap.item(info_node).unwrap().node.generation;
    let info_owner = exact_engine_api::ContentOwnerId {
        node: info_node,
        generation: info_gen,
    };
    assert_eq!(
        insp.attach_inspector(info_visit, info_owner, true),
        Verdict::Accepted
    );
    let _ = take_and_apply(&mut insp, &mut insp_snap);
    assert_eq!(
        insp.back_popped_visits(),
        vec![detail_visit, info_visit],
        "attached inspector back_popped_visits must include both detail root and inspector visit"
    );
    assert_eq!(insp.post(Event::Back), Verdict::Queued);
    let _ = take_and_apply(&mut insp, &mut insp_snap);
    assert_eq!(insp.back_top_visit(), None);
    assert!(
        !insp_snap
            .entries()
            .iter()
            .any(|(e, _)| e.visit == detail_visit || e.visit == info_visit),
        "Event::Back must remove the exact visits returned by back_popped_visits"
    );
}

#[cfg(all(exact_native, not(exact_dialogs)))]
#[test]
fn routed_without_dialogs_enforces_back_guards() {
    for (open, enabled) in [("open-guarded", true), ("open-disabled-guard", false)] {
        let mut session = boot_session(PARITY_GUARDED_AND_MODAL_APP);
        let mut mirror = Mirror::default();
        mirror.apply(&session.take_and_acknowledge_delta().expect("initial delta"));
        let id = mirror.by_test_id(open).expect("open guard");
        assert!(session.press(mirror.revision, id, mirror.nodes[&id].generation, 10));
        let delta = session.take_and_acknowledge_delta().expect("guarded delta");
        mirror.apply(&delta);
        let entries = decode_entr_from_delta(&delta);
        let visit = session.back_top_visit().expect("guarded top visit");
        let top = entries
            .iter()
            .find(|e| e.visit == visit)
            .expect("guarded ENTR row");
        assert!(top.is_back_top && top.back_guarded);
        assert_eq!(session.back_if_visit(visit, 20), enabled, "{open}");
        let change = session.take_and_acknowledge_delta();
        assert_eq!(session.last_error(), "", "{open}");
        assert_eq!(change.is_some(), enabled, "{open}");
        if let Some(delta) = change {
            mirror.apply(&delta);
        }
        assert_eq!(session.back_top_visit(), Some(visit));
        let text = mirror.by_test_id("guarded-text").expect("guard counter");
        assert_eq!(
            mirror.nodes[&text].text,
            if enabled { "Guarded 1" } else { "Guarded 0" }
        );
    }
}

#[cfg(exact_native)]
#[test]
fn rooted_depth_1_modal_does_not_enable_predictive_back() {
    let compiled = contract::compile(PARITY_GUARDED_AND_MODAL_APP).expect("compile modal app");
    let app = exact_android::window::AndroidApp::from_bytes(&compiled.encode())
        .expect("build AndroidApp");
    let mut session = Session::new_in_app(
        &app,
        9,
        false,
        true,
        "/modal",
        None,
        PHONE_VP,
        SafeAreaInsets::default(),
        FixedMeasure,
        || {},
    )
    .expect("boot rooted modal session");
    let d0 = session
        .take_and_acknowledge_delta()
        .expect("rooted modal delta");
    let entries = decode_entr_from_delta(&d0);
    assert_eq!(entries.len(), 1);
    assert_eq!(session.back_top_visit(), None);
    assert!(
        !entries[0].is_back_top && !exact_android::entries_delta::predictive_back_enabled(&entries)
    );
}

#[test]
fn android_predictive_back_structural_and_p9_isolation_contracts_hold() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let manifest =
        fs::read_to_string(root.join("app/src/main/AndroidManifest.xml")).expect("read manifest");
    let stub_kt =
        fs::read_to_string(root.join("app/src/main/java/exact/android/ExactPredictiveBackStub.kt"))
            .expect("read ExactPredictiveBackStub.kt");
    let dialog_kt =
        fs::read_to_string(root.join("app/src/main/java/exact/android/dialogs/ExactDialogHost.kt"))
            .expect("read dialogs/ExactDialogHost.kt");
    let dialog_stub_kt =
        fs::read_to_string(root.join("app/src/main/java/exact/android/ExactDialogHostStub.kt"))
            .expect("read ExactDialogHostStub.kt");
    let build_sh = fs::read_to_string(root.join("build.sh")).expect("read build.sh");

    // Manifest opt-in for Android 14+ predictive back animations.
    assert!(manifest.contains("android:enableOnBackInvokedCallback=\"true\""));

    // P9 zero-cost stub isolation: unrouted apps never link route-stack predictive back classes,
    // and dialog-only apps link dialogs/ExactDialogHost.kt without depending on ExactPredictiveBack.
    assert!(stub_kt.contains("const val ENABLED: Boolean = false"));
    for forbidden in [
        "OnBackAnimationCallback",
        "BackEvent",
        "RenderNode",
        "Path(",
    ] {
        assert!(
            !stub_kt.contains(forbidden),
            "ExactPredictiveBackStub.kt must not reference `{forbidden}`"
        );
    }
    assert!(
        !dialog_kt.contains("ExactPredictiveBack"),
        "dialogs/ExactDialogHost.kt must be self-contained so dialog-only apps need no route predictive-back code"
    );
    assert!(build_sh.contains("--has-routes"));
    assert!(build_sh.contains("--cfg exact_back_fence"));
    assert!(build_sh.contains("ExactPredictiveBackStub.kt"));
    assert!(build_sh.contains("predictiveback/*.kt"));

    // ExactDialogHostStub remains free of Android Dialog / AlertDialog / JNI references.
    for forbidden in ["AlertDialog", "android.app.Dialog", "DialogNative"] {
        assert!(!dialog_stub_kt.contains(forbidden));
    }

    // 1,500-line file cap on every predictive-back Kotlin file.
    for rel in [
        "app/src/main/java/exact/android/ExactActivity.kt",
        "app/src/main/java/exact/android/ExactCanvasView.kt",
        "app/src/main/java/exact/android/ExactFieldHost.kt",
        "app/src/main/java/exact/android/ExactPredictiveBackStub.kt",
        "app/src/main/java/exact/android/predictiveback/ExactPredictiveBack.kt",
        "app/src/main/java/exact/android/predictiveback/ExactPredictiveBackRenderer.kt",
        "app/src/main/java/exact/android/dialogs/ExactDialogHost.kt",
        "app/src/main/java/exact/android/dialogs/SheetDetentState.kt",
        "app/src/main/java/exact/android/dialogs/SheetPredictiveBackState.kt",
        "app/src/main/java/exact/android/ExactDialogHostStub.kt",
    ] {
        let content =
            fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"));
        let lines = content.lines().count();
        assert!(lines <= 1500, "{rel} has {lines} lines (cap 1500)");
    }
}
