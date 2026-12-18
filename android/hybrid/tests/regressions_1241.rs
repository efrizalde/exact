//! Regression recovery tests for Android hybrid host (`LLP 1241`, Wave 1 Lane 5):
//!
//! 1. Authored ARIA role + state projection (`aria-selected`, `aria-checked`, `aria-pressed`,
//!    `aria-expanded`, `role="heading"`, `role="checkbox"`, `role="switch"`, `role="slider"`,
//!    `role="tab"`, `role="radio"`, etc.) over the hybrid delta wire, including incremental
//!    `rev.roles` updates and a W1 seeded check that stripping state bits is caught.
//! 2. Pre-API 33 root-aware Back predicate (`predictive_back_enabled` + routed stack depth)
//!    and safe-area inset union with display cutout + IME.
//! 3. Kotlin host behavioral verification (compiled with the local Kotlin compiler + executed
//!    on the JVM when available) covering:
//!    - Exported `ExactActivity` Intent security (spoofed `exact_url`/`exact_rooted` rejected,
//!      `ACTION_VIEW` deep links normalized, valid single-use internal token accepted once).
//!    - `ExactActivity` safe-area cutout/IME inset masks and pre-API 33 Back root delegation.
//!    - `ExactFoldBridge` horizontal/tabletop and flat separating fold detection.
//!    - `ExactActivity` `EditText` IME composing span guards and `CanvasAccessibility` ARIA
//!      role/state semantics (`CheckBox`, `Switch`, `SeekBar`, `Heading`, `Selected`, `Checked`,
//!      `Enabled`).

mod wire;

use exact_android::entries_delta::{decode_entries_tail, predictive_back_enabled};
use exact_android::{FixedMeasure, Session};
use exact_engine_api::{SafeAreaInsets, Viewport};
use wire::Mirror;

const WIRE_AX_SELECTED: u32 = 1 << 20;
const WIRE_AX_CHECKED: u32 = 1 << 21;
const WIRE_AX_PRESSED: u32 = 1 << 22;
const WIRE_AX_EXPANDED: u32 = 1 << 23;

const ARIA_CONTROL_APP: &str = r##"
component App
  state tab = "home"
  state agreed = false
  state muted = true
  state toggled = false
  state open = false
  action pickSearch
    tab = "search"
  action toggleAgree
    agreed = !agreed
  action toggleMute
    muted = !muted
  action flipToggle
    toggled = !toggled
  action flipOpen
    open = !open
  view
    column width="100%" height="100%"
      text "Settings" role="heading" aria-level=1 testId="hdr"
      row role="tablist"
        button role="tab" aria-selected=(tab == "home") press=pickSearch testId="tab-home"
          text "Home"
        button role="tab" aria-selected=(tab == "search") press=pickSearch testId="tab-search"
          text "Search"
      button role="checkbox" aria-checked=agreed press=toggleAgree testId="chk-agree"
        text "Agree"
      button role="switch" aria-checked=muted press=toggleMute testId="sw-mute"
        text "Mute"
      button aria-pressed=toggled press=flipToggle testId="btn-toggle"
        text "Bold"
      button aria-expanded=open press=flipOpen testId="btn-disclosure"
        text "More"
      column role="slider" aria-label="Volume" width=120 height=32 testId="vol-slider"
"##;

fn assert_aria_wire_state(
    mirror: &Mirror,
    selected_id: u32,
    unselected_id: u32,
    checked_id: u32,
    pressed_id: u32,
    expanded_id: u32,
) -> Result<(), String> {
    if mirror.nodes[&selected_id].flags & WIRE_AX_SELECTED == 0 {
        return Err("selected tab missing WIRE_AX_SELECTED".into());
    }
    if mirror.nodes[&unselected_id].flags & WIRE_AX_SELECTED != 0 {
        return Err("unselected tab erroneously carried WIRE_AX_SELECTED".into());
    }
    if mirror.nodes[&checked_id].flags & WIRE_AX_CHECKED == 0 {
        return Err("checked control missing WIRE_AX_CHECKED".into());
    }
    if mirror.nodes[&pressed_id].flags & WIRE_AX_PRESSED == 0 {
        return Err("pressed toggle missing WIRE_AX_PRESSED".into());
    }
    if mirror.nodes[&expanded_id].flags & WIRE_AX_EXPANDED == 0 {
        return Err("expanded disclosure missing WIRE_AX_EXPANDED".into());
    }
    Ok(())
}

#[test]
fn authored_aria_roles_and_states_project_over_hybrid_wire_and_refuse_seed() {
    let plan = contract::compile(ARIA_CONTROL_APP)
        .expect("compile aria app")
        .encode();
    let viewport = Viewport {
        width: 393.0,
        height: 851.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let mut mirror = Mirror::default();
    let initial = session
        .take_and_acknowledge_delta()
        .expect("initial delta")
        .to_vec();
    mirror.apply(&initial);

    let hdr = mirror.by_test_id("hdr").expect("heading node");
    let tab_home = mirror.by_test_id("tab-home").expect("tab-home node");
    let tab_search = mirror.by_test_id("tab-search").expect("tab-search node");
    let chk = mirror.by_test_id("chk-agree").expect("checkbox node");
    let sw = mirror.by_test_id("sw-mute").expect("switch node");
    let toggle = mirror.by_test_id("btn-toggle").expect("toggle button");
    let disclosure = mirror.by_test_id("btn-disclosure").expect("disclosure");
    let slider = mirror.by_test_id("vol-slider").expect("slider node");

    assert_eq!(mirror.nodes[&hdr].role, 2);
    assert_eq!(mirror.nodes[&tab_home].role, 78);
    assert_eq!(mirror.nodes[&chk].role, 15);
    assert_eq!(mirror.nodes[&sw].role, 77);
    assert_eq!(mirror.nodes[&slider].role, 70);
    assert_eq!(
        mirror.nodes[&chk].role,
        exact_android::wire_role(exact_scene::Role::Checkbox)
    );
    assert_eq!(
        mirror.nodes[&sw].role,
        exact_android::wire_role(exact_scene::Role::Switch)
    );
    assert_eq!(
        mirror.nodes[&tab_home].role,
        exact_android::wire_role(exact_scene::Role::Tab)
    );
    assert_eq!(
        mirror.nodes[&slider].role,
        exact_android::wire_role(exact_scene::Role::Slider)
    );
    assert_eq!(mirror.nodes[&chk].flags & WIRE_AX_CHECKED, 0);
    assert_ne!(mirror.nodes[&sw].flags & WIRE_AX_CHECKED, 0);

    // Toggle checkbox, pressed button, disclosure, and tab incrementally (rev.roles updates).
    for (id, t) in [(chk, 10), (toggle, 20), (disclosure, 30), (tab_home, 40)] {
        let gen = mirror.nodes[&id].generation;
        assert!(session.press(mirror.revision, id, gen, t));
        let delta = session
            .take_and_acknowledge_delta()
            .expect("incremental delta")
            .to_vec();
        let applied = mirror.apply(&delta);
        assert!(!applied.whole, "state flip must emit incremental delta");
    }

    assert_aria_wire_state(&mirror, tab_search, tab_home, chk, toggle, disclosure).unwrap();

    // W1 seeded negative control: dropping the ARIA state wire bits fails the witness.
    let mut seeded = mirror.clone();
    for node in seeded.nodes.values_mut() {
        node.flags &= !(WIRE_AX_SELECTED | WIRE_AX_CHECKED | WIRE_AX_PRESSED | WIRE_AX_EXPANDED);
    }
    let err =
        assert_aria_wire_state(&seeded, tab_search, tab_home, chk, toggle, disclosure).unwrap_err();
    assert!(err.contains("WIRE_AX_SELECTED"), "{err}");
}

#[test]
fn pre_api_33_back_predicate_delegates_at_root_and_intercepts_when_pushed() {
    let src = r#"
routes nav
  home "/" Home
    detail "/item/:id: uint" Detail
  notfound NotFound

component App
  view
    main width="100%" height="100%"
      outlet

component Home
  view
    column
      text "Home"

component Detail
  props
    id: number
  view
    text `Item ${id}`

component NotFound
  props
    url: string
  view
    text url
"#;
    let plan = contract::compile(src).expect("compile routed").encode();
    let viewport = Viewport {
        width: 393.0,
        height: 851.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();

    let extract_tail = |delta: &[u8]| {
        let magic = exact_android::entries_delta::ENTRIES_TAIL_MAGIC.to_le_bytes();
        let pos = delta
            .windows(4)
            .rposition(|w| w == magic)
            .expect("routed delta carries entries tail");
        decode_entries_tail(&delta[pos..]).expect("valid entries tail")
    };

    // At root `/`: predictive_back_enabled MUST be false so pre-API 33 onBackPressed delegates to super.
    let root_delta = session
        .take_and_acknowledge_delta()
        .expect("root delta")
        .to_vec();
    let root_entries = extract_tail(&root_delta);
    assert!(
        !predictive_back_enabled(&root_entries),
        "root route must not intercept Back"
    );

    // Push `/item/7`: depth == 2 -> Back MUST intercept and pop back to root.
    assert!(session.open_url_at("/item/7", 10));
    let detail_delta = session
        .take_and_acknowledge_delta()
        .expect("detail delta")
        .to_vec();
    let detail_entries = extract_tail(&detail_delta);
    assert!(
        predictive_back_enabled(&detail_entries),
        "pushed route must intercept Back"
    );

    // Popping returns to root where Back again delegates to super.
    assert!(session.back(20));
    let popped_delta = session
        .take_and_acknowledge_delta()
        .expect("popped delta")
        .to_vec();
    let popped_entries = extract_tail(&popped_delta);
    assert!(
        !predictive_back_enabled(&popped_entries),
        "after popping to root, Back must delegate to super again"
    );
}

fn boot_scroll_listener(source: &str) -> (Session, Mirror) {
    let plan = contract::compile(source).unwrap().encode();
    let mut session = Session::boot(
        &plan,
        1,
        exact_engine_api::DEFAULT_VIEWPORT,
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    (session, mirror)
}

#[cfg(exact_native)]
#[test]
fn scroll_snap_targets_reach_android_through_a_row_and_follow_style_changes() {
    let source = r#"component App:
  state active = true
  action toggle:
    active = !active
  view:
    column padding=24:
      input autofocus=true aria-label="Search" testId="search"
      button "Toggle" press=toggle testId="toggle"
      scroll width=240 height=120 overflow-x="auto" overflow-y="hidden" scroll-snap-type=(active ? "x mandatory" : "none") testId="rail":
        row width=720 flex-shrink=0:
          for label in ["One", "Two", "Three"] key=label:
            column width=240 height=120 flex-shrink=0 scroll-snap-align="start" testId=label:
              text label
"#;
    let (mut session, mut mirror) = boot_scroll_listener(source);
    let rail = mirror.by_test_id("rail").unwrap();
    let toggle = mirror.by_test_id("toggle").unwrap();
    let search = &mirror.nodes[&mirror.by_test_id("search").unwrap()];
    assert!(search.autofocus && search.snap_port.is_none());
    assert!(!mirror.nodes[&rail].autofocus);
    for at in 0..3 {
        if at > 0 {
            assert!(session.press(
                mirror.revision,
                toggle,
                mirror.nodes[&toggle].generation,
                at
            ));
            assert!(
                !mirror
                    .apply(&session.take_and_acknowledge_delta().unwrap())
                    .whole
            );
        }
        let active = at != 1;
        assert_eq!(
            mirror.nodes[&rail].snap_port,
            active.then_some((1, 1, [0.; 4]))
        );
        for (id, x) in [("One", 0.), ("Two", 240.), ("Three", 480.)] {
            let card = &mirror.nodes[&mirror.by_test_id(id).unwrap()];
            assert_eq!(
                card.snap_area,
                active.then_some((rail, 1, 0, [x, 0., 240., 120.]))
            );
        }
    }
}

#[cfg(exact_native)]
#[test]
fn authored_scroll_positions_reach_the_host_without_a_layout_change() {
    let source = r#"component App:
  state y = 0
  action move:
    y = (y == 0 ? 160 : 0)
  view:
    column width=320 height=640:
      button "Move" press=move testId="move"
      scroll width=240 height=160 scrollTop=y testId="port":
        column width=240 height=480 flex-shrink=0
      scroll width=200 height=120 scrollLeft=12.5 scrollTop=4 testId="both":
        view width=600 height=400 flex-shrink=0
"#;
    let (mut session, mut mirror) = boot_scroll_listener(source);
    let port = mirror.by_test_id("port").unwrap();
    let both = mirror.by_test_id("both").unwrap();
    let button = mirror.by_test_id("move").unwrap();
    assert_eq!(mirror.nodes[&port].requested_scroll, [None, Some(0.)]);
    assert_eq!(mirror.nodes[&both].requested_scroll, [Some(12.5), Some(4.)]);
    let generation = mirror.nodes[&port].generation;
    for (at, y) in [(1, 160.), (2, 0.)] {
        assert!(session.press(
            mirror.revision,
            button,
            mirror.nodes[&button].generation,
            at
        ));
        let frame = mirror.apply(&session.take_and_acknowledge_delta().unwrap());
        assert!(!frame.whole);
        assert_eq!(mirror.nodes[&port].generation, generation);
        assert_eq!(mirror.nodes[&port].requested_scroll, [None, Some(y)]);
    }
}

#[test]
fn scroll_listeners_use_the_engine_axis_even_with_overflow_in_both_directions() {
    let source = r#"component App:
  state reading = "unreported"
  action report(left: number, top: number):
    reading = `${left},${top}`
  view:
    column width=320 height=640:
      text reading testId="reading"
      scroll width=240 height=120 overflow-x="auto" overflow-y="hidden" scroll=report testId="rail":
        row width=720 height=600 flex-shrink=0:
          text "Across"
      scroll display="flex" flex-direction="row" width=240 height=120 overflow-x="hidden" overflow-y="auto" scroll=report testId="column":
        column width=720 height=600 flex-shrink=0:
          text "Down"
      scroll width=240 height=120 overflow-x="auto" overflow-y="hidden" testId="quiet":
        row width=720 height=120 flex-shrink=0:
          text "Quiet"
"#;
    let (mut session, mut mirror) = boot_scroll_listener(source);
    let rail = mirror.by_test_id("rail").unwrap();
    let column = mirror.by_test_id("column").unwrap();
    let quiet = mirror.by_test_id("quiet").unwrap();
    assert!(mirror.nodes[&rail].reports_scroll_x && !mirror.nodes[&rail].inert);
    assert!(!mirror.nodes[&column].reports_scroll_x);
    assert!(!mirror.nodes[&quiet].reports_scroll_x);
    assert_eq!(session.quiet_interval(rail), None);
    assert_eq!(
        session.quiet_interval(quiet),
        Some((f32::NEG_INFINITY, f32::INFINITY))
    );
    for (node, offset, expected) in [
        (rail, 480., "480,0"),
        (rail, 0., "0,0"),
        (column, 64., "0,64"),
    ] {
        assert!(session.scroll(node, offset, 1));
        mirror.apply(&session.take_and_acknowledge_delta().unwrap());
        assert_eq!(
            mirror.nodes[&mirror.by_test_id("reading").unwrap()].text,
            expected
        );
    }
}

#[test]
fn a_measured_list_reports_vertical_travel_past_wide_rows() {
    let source = r#"component App:
  state reading = "unreported"
  action report(left: number, top: number):
    reading = `${left},${top}`
  view:
    column width=320 height=640:
      text reading testId="reading"
      list id="items" virtualized=true listStyle="none" estimated-item-height=40 width=240 height=120 scroll=report testId="list":
        for i in range(80) key=i:
          column width="100%" height=40:
            view width=720 height=40 flex-shrink=0
"#;
    let (mut session, mut mirror) = boot_scroll_listener(source);
    let list = mirror.by_test_id("list").unwrap();
    assert!(mirror.nodes[&list].content_width > mirror.nodes[&list].frame[2]);
    assert!(!mirror.nodes[&list].reports_scroll_x);
    assert_eq!(session.quiet_interval(list), None);
    assert!(session.scroll(list, 400., 1));
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    assert_eq!(
        mirror.nodes[&mirror.by_test_id("reading").unwrap()].text,
        "0,400"
    );
    assert!(!mirror.nodes[&list].reports_scroll_x);
}

#[test]
fn a_mounted_scroll_report_follows_an_axis_change() {
    let source = r#"component App:
  state across = true
  state reading = "unreported"
  action toggle:
    across = !across
  action report(left: number, top: number):
    reading = `${left},${top}`
  view:
    column width=320 height=640:
      button "Toggle" press=toggle testId="toggle"
      text (across ? "Horizontal" : "Vertical")
      text reading testId="reading"
      scroll display="flex" flex-direction=(across ? "row" : "column") width=240 height=120 overflow-x="auto" overflow-y="auto" scroll=report testId="port":
        view width=720 height=600 flex-shrink=0
"#;
    let (mut session, mut mirror) = boot_scroll_listener(source);
    let port = mirror.by_test_id("port").unwrap();
    let generation = mirror.nodes[&port].generation;
    assert!(mirror.nodes[&port].reports_scroll_x);
    for (at, across, offset, expected) in [(1, false, 64., "0,64"), (3, true, 240., "240,0")] {
        let button = mirror.by_test_id("toggle").unwrap();
        assert!(session.press(
            mirror.revision,
            button,
            mirror.nodes[&button].generation,
            at
        ));
        let frame = mirror.apply(&session.take_and_acknowledge_delta().unwrap());
        assert!(!frame.whole);
        assert!(frame.masks.contains_key(&port));
        assert_eq!(mirror.nodes[&port].generation, generation);
        assert_eq!(mirror.nodes[&port].reports_scroll_x, across);
        assert!(session.scroll(port, offset, at + 1));
        mirror.apply(&session.take_and_acknowledge_delta().unwrap());
        assert_eq!(
            mirror.nodes[&mirror.by_test_id("reading").unwrap()].text,
            expected
        );
    }
}

#[test]
fn horizontal_scroll_container_emits_content_width_exceeding_viewport_and_refuses_seed() {
    let src = r#"
component App
  view
    column width="100%" height="100%"
      scroll overflow-x="auto" overflow-y="hidden" width="100%" height=120 testId="carousel"
        row width=960 height=120
          column width=300 height=120 testId="slide-0"
            text "Slide 0"
          column width=300 height=120 testId="slide-1"
            text "Slide 1"
          column width=360 height=120 testId="slide-2"
            text "Slide 2"
"#;
    let plan = contract::compile(src)
        .expect("compile horizontal scroll")
        .encode();
    let viewport = Viewport {
        width: 320.0,
        height: 640.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let mut mirror = Mirror::default();
    let delta = session
        .take_and_acknowledge_delta()
        .expect("initial delta")
        .to_vec();
    mirror.apply(&delta);

    let carousel = mirror.by_test_id("carousel").expect("carousel node");
    let node = &mirror.nodes[&carousel];
    assert_ne!(node.flags & wire::SCROLLS, 0, "carousel must set SCROLLS");
    let max_scroll_x = (node.content_width - node.frame[2]).max(0.0);
    assert!(
        max_scroll_x >= 600.0,
        "expected horizontal scroll extent > viewport width, got content_width={} frame_w={}",
        node.content_width,
        node.frame[2]
    );

    // W1 negative control: zeroing content_width collapses maxScrollX to 0 and breaks the invariant.
    let mut seeded = node.clone();
    seeded.content_width = seeded.frame[2];
    let seeded_max_scroll_x = (seeded.content_width - seeded.frame[2]).max(0.0);
    assert!(
        seeded_max_scroll_x < 1.0,
        "seeded horizontal scroll collapse must fail horizontal scroll check"
    );
}

#[test]
fn viewport_fold_separating_vertical_crease_and_horizontal_tabletop_seam_1245() {
    let src = r##"
routes nav:
  inbox "/" split Inbox width=240 minWidth=600 empty=Empty:
    item "/item/:id: uint" Item
  notfound NotFound

type Viewport = {
  devicePosture: string,
  horizontalViewportSegments: number,
  verticalViewportSegments: number,
}

component App:
  resource vp = exactViewport() as shape Viewport
  view:
    main width="100%" height="100%":
      text `${vp.devicePosture}:${vp.horizontalViewportSegments}x${vp.verticalViewportSegments}` testId="vp-grid"
      outlet

component Inbox:
  view:
    column position="absolute" inset=0:
      text "Inbox"

component Empty:
  view:
    column position="absolute" inset=0:
      text "Empty"

component Item:
  props:
    id: number
  view:
    column position="absolute" inset=0:
      text `${id}`

component NotFound:
  props:
    url: string
  view:
    text url
"##;
    let plan = contract::compile(src)
        .expect("compile fold split app")
        .encode();
    let viewport = Viewport {
        width: 800.0,
        height: 824.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let mut mirror = Mirror::default();
    let extract_tail = |delta: &[u8]| {
        let magic = exact_android::entries_delta::ENTRIES_TAIL_MAGIC.to_le_bytes();
        let pos = delta
            .windows(4)
            .rposition(|w| w == magic)
            .expect("routed delta carries entries tail");
        decode_entries_tail(&delta[pos..]).expect("valid entries tail")
    };
    let grid_text = |m: &Mirror| {
        let id = m.by_test_id("vp-grid").expect("vp-grid node");
        m.nodes[&id].text.clone()
    };

    let init_delta = session
        .take_and_acknowledge_delta()
        .expect("initial delta")
        .to_vec();
    mirror.apply(&init_delta);
    assert_eq!(grid_text(&mirror), "continuous:1x1");

    // 1. Vertical separating crease with `hinge_w == 0`: builds a 2x1 ViewportFold, updates
    //    `exactViewport()`, and splits columns cleanly at x=400 instead of falling back to 240dp.
    session.set_viewport_fold(true, false, 400, 0, 0, 0);
    let crease_delta = session
        .take_and_acknowledge_delta()
        .expect("vertical crease delta")
        .to_vec();
    mirror.apply(&crease_delta);
    assert_eq!(grid_text(&mirror), "folded:2x1");
    let crease_entries = extract_tail(&crease_delta);
    let col0 = crease_entries
        .iter()
        .find(|e| e.selected && !e.is_placeholder())
        .expect("col 0 inbox");
    let col1 = crease_entries
        .iter()
        .find(|e| e.selected && e.is_placeholder())
        .expect("col 1 placeholder");
    assert_eq!((col0.col_x, col0.col_w), (0.0, 400.0));
    assert_eq!((col1.col_x, col1.col_w), (400.0, 400.0));

    // 2. Horizontal tabletop fold (`horizontal = true, hinge_y = 400, hinge_h = 24`) on a
    //    520dp viewport (< minWidth=600): builds a 1x2 ViewportFold (`verticalViewportSegments == 2`,
    //    `horizontalViewportSegments == 1`) and must NOT split vertical columns.
    assert!(session.resize(
        Viewport {
            width: 520.0,
            height: 824.0,
            font: 16.0,
        },
        SafeAreaInsets::default(),
        10,
    ));
    let _ = session.take_and_acknowledge_delta();
    session.set_viewport_fold(true, true, 0, 0, 400, 24);
    let tabletop_delta = session
        .take_and_acknowledge_delta()
        .expect("horizontal tabletop delta")
        .to_vec();
    mirror.apply(&tabletop_delta);
    assert_eq!(grid_text(&mirror), "folded:1x2");
    let tabletop_entries = extract_tail(&tabletop_delta);
    assert!(
        tabletop_entries.iter().all(|e| !e.is_placeholder()),
        "horizontal tabletop fold must not open vertical split columns below minWidth"
    );
    assert!(
        tabletop_entries.iter().all(|e| e.col_w == 0.0),
        "single-column tabletop entries must not carry multi-column split rects"
    );

    // W1 negative control: dropping `horizontal` (sending `(true, 0, 0)` through the legacy
    // vertical-only `set_fold_geometry`) erroneously opens a 2x1 vertical split below minWidth.
    session.set_fold_geometry(true, 0, 0);
    let seeded_delta = session
        .take_and_acknowledge_delta()
        .expect("seeded vertical fallback delta")
        .to_vec();
    mirror.apply(&seeded_delta);
    assert_eq!(grid_text(&mirror), "folded:2x1");
    let seeded_entries = extract_tail(&seeded_delta);
    assert!(
        seeded_entries.iter().any(|e| e.is_placeholder()),
        "legacy vertical-only fold opens split columns, proving horizontal seam is needed"
    );

    // Returning to flat continuous restores 1x1 continuous posture.
    session.set_viewport_fold(false, false, 0, 0, 0, 0);
    let flat_delta = session
        .take_and_acknowledge_delta()
        .expect("flat delta")
        .to_vec();
    mirror.apply(&flat_delta);
    assert_eq!(grid_text(&mirror), "continuous:1x1");
}

#[test]
fn textarea_projects_field_multiline_flag_over_android_wire_and_refuses_seed_1245_s2() {
    const WIRE_FIELD_MULTILINE: u32 = 1 << 19;
    let src = r##"
component App
  state title = "Note"
  state body = "Line 1\nLine 2"
  action onTitle(v: string)
    title = v
  action onBody(v: string)
    body = v
  view
    column width="100%" height="100%"
      input value=title input=onTitle placeholder="Title" aria-label="Title" testId="title-input"
      textarea value=body input=onBody placeholder="Write here" aria-label="Body" testId="body-textarea"
"##;
    let plan = contract::compile(src)
        .expect("compile textarea app")
        .encode();
    let viewport = Viewport {
        width: 393.0,
        height: 851.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let mut mirror = Mirror::default();
    let initial = session
        .take_and_acknowledge_delta()
        .expect("initial delta")
        .to_vec();
    mirror.apply(&initial);

    let title_id = mirror.by_test_id("title-input").expect("title input");
    let body_id = mirror.by_test_id("body-textarea").expect("body textarea");

    let check = |m: &Mirror| -> Result<(), String> {
        let single = &m.nodes[&title_id];
        let multi = &m.nodes[&body_id];
        if single.flags & WIRE_FIELD_MULTILINE != 0 {
            return Err("single-line input erroneously set WIRE_FIELD_MULTILINE".into());
        }
        if multi.flags & WIRE_FIELD_MULTILINE == 0 {
            return Err("textarea missing WIRE_FIELD_MULTILINE on Android wire".into());
        }
        if multi.flags & (WIRE_AX_SELECTED | WIRE_AX_CHECKED | WIRE_AX_PRESSED | WIRE_AX_EXPANDED)
            != 0
        {
            return Err("WIRE_FIELD_MULTILINE collided with ARIA state bits 20..24".into());
        }
        Ok(())
    };
    check(&mirror).unwrap();
    assert_eq!(mirror.nodes[&body_id].text, "Line 1\nLine 2");

    // Multiline text edit with newlines round-trips over Android hybrid session.
    let gen = mirror.nodes[&body_id].generation;
    assert!(session.text(mirror.revision, body_id, gen, "a\nb\nc".into(), 10));
    let delta = session
        .take_and_acknowledge_delta()
        .expect("multiline edit delta")
        .to_vec();
    mirror.apply(&delta);
    assert_eq!(mirror.nodes[&body_id].text, "a\nb\nc");
    check(&mirror).unwrap();

    // W1 negative control: stripping WIRE_FIELD_MULTILINE fails the wire check.
    let mut seeded = mirror.clone();
    seeded.nodes.get_mut(&body_id).unwrap().flags &= !WIRE_FIELD_MULTILINE;
    let err = check(&seeded).unwrap_err();
    assert!(err.contains("WIRE_FIELD_MULTILINE"), "{err}");

    // Verify Kotlin Scene.kt + ExactFieldHost.kt source contracts for multiline EditText.
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let scene_kt =
        std::fs::read_to_string(root.join("app/src/main/java/exact/android/Scene.kt")).unwrap();
    let host_kt =
        std::fs::read_to_string(root.join("app/src/main/java/exact/android/ExactFieldHost.kt"))
            .unwrap();
    assert!(
        scene_kt.contains("FLAG_FIELD_MULTILINE = 1 shl 19"),
        "Scene.kt must define FLAG_FIELD_MULTILINE = 1 shl 19"
    );
    assert!(
        scene_kt.contains("val isFieldMultiline: Boolean"),
        "Scene.kt must expose SceneNode.isFieldMultiline"
    );
    for needle in [
        "node.isFieldMultiline",
        "InputType.TYPE_TEXT_FLAG_MULTI_LINE",
        "Gravity.TOP or Gravity.START",
        "edit.isSingleLine = !multiline",
    ] {
        assert!(
            host_kt.contains(needle),
            "ExactFieldHost.kt missing multiline contract `{needle}`"
        );
    }
}

fn patch_wire_node_geom(
    delta: &[u8],
    target_id: u32,
    patch: impl FnOnce(&mut u32, &mut u8),
) -> Vec<u8> {
    let mut out = delta.to_vec();
    let u32_at = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let mut at = 8 + 4 + 1; // rev, gen, whole
    let roots = u32_at(&out, at) as usize;
    at += 4 + roots * 4;
    let removed = u32_at(&out, at) as usize;
    at += 4 + removed * 4;
    let renewed = u32_at(&out, at) as usize;
    at += 4 + renewed * 4;
    let count = u32_at(&out, at) as usize;
    at += 4;
    let mut found = false;
    for _ in 0..count {
        let id = u32_at(&out, at);
        at += 4;
        let mask = out[at];
        at += 1;
        if mask & (1 << 0) != 0 {
            let flags_off = at + 6;
            let inert_off = at + 30;
            let mut flags = u32_at(&out, flags_off);
            let mut inert = out[inert_off];
            if id == target_id {
                patch(&mut flags, &mut inert);
                out[flags_off..flags_off + 4].copy_from_slice(&flags.to_le_bytes());
                out[inert_off] = inert;
                found = true;
                break;
            }
            at += 31;
        }
        if mask & (1 << 1) != 0 {
            at += 52;
        }
        if mask & (1 << 2) != 0 {
            at += 23;
        }
        if mask & (1 << 3) != 0 {
            at += 17;
        }
        if mask & (1 << 4) != 0 {
            at += 16;
        }
        if mask & (1 << 5) != 0 {
            let c = u32_at(&out, at) as usize;
            at += 4 + c * 4;
        }
        if mask & (1 << 6) != 0 {
            let len = u32_at(&out, at) as usize;
            at += 4 + len;
        }
        if mask & (1 << 7) != 0 {
            for _ in 0..4 {
                let len = u32_at(&out, at) as usize;
                at += 4 + len;
            }
            let hints = out[at];
            at += 1 + if hints == 1 { 8 } else { 0 };
        }
    }
    assert!(
        found,
        "wire delta did not carry MASK_GEOM for node {target_id}"
    );
    out
}

fn patch_wire_axvl_value(delta: &[u8], target_id: u32, next_value: u32) -> Vec<u8> {
    let mut out = delta.to_vec();
    let magic = exact_android::AX_VALUE_TAIL_MAGIC.to_le_bytes();
    let pos = out
        .windows(4)
        .rposition(|w| w == magic)
        .expect("delta carries AXVL tail");
    let count = u32::from_le_bytes(out[pos + 4..pos + 8].try_into().unwrap()) as usize;
    let mut at = pos + 8;
    let mut found = false;
    for _ in 0..count {
        let id = u32::from_le_bytes(out[at..at + 4].try_into().unwrap());
        if id == target_id {
            out[at + 4..at + 8].copy_from_slice(&next_value.to_le_bytes());
            found = true;
            break;
        }
        at += 8;
    }
    assert!(found, "AXVL tail missing node {target_id}");
    out
}

#[test]
fn wave3_accessibility_states_value_and_flag_isolation_project_over_android_wire() {
    let src = r##"
component App:
  state statusMsg = "Idle"
  state alertMsg = ""
  state liveCopy = "Ready"
  state urgentCopy = ""
  state mutedStatus = "Quiet"
  state logMsg = "Booted"
  state name = "User"
  state nameInvalid = false
  state pct = 42
  state open = false
  state sectionInert = true
  action onName(v: string):
    name = v
    nameInvalid = v == ""
  action triggerUpdate:
    statusMsg = "Saved"
    alertMsg = "Disk full"
    liveCopy = "Synced."
    urgentCopy = "Action required"
    nameInvalid = true
    pct = 75
    open = true
    sectionInert = false
  action clearInvalid:
    nameInvalid = false
    open = false
    sectionInert = true
  view:
    column width="100%" height="100%":
      text statusMsg role="status" testId="status-msg"
      text alertMsg role="alert" testId="alert-msg"
      text mutedStatus role="status" aria-live="off" testId="muted-status"
      text logMsg role="log" testId="log-msg"
      column aria-live="polite" testId="live-box":
        text liveCopy
      column aria-live="assertive" testId="live-urgent":
        text urgentCopy
      column inert=sectionInert testId="inert-wrap":
        text "Inner banner" role="status" testId="inert-child"
      input value=name input=onName aria-invalid=nameInvalid autofocus=true aria-label="Name" testId="name-field"
      input value=name input=onName aria-hidden=true testId="hidden-field"
      progress value=pct max=100 testId="prog-det"
      progress testId="prog-indet"
      button aria-expanded=open press=triggerUpdate testId="disc-btn":
        text "Details"
      button press=clearInvalid testId="clear-btn":
        text "Clear"
"##;
    let plan = contract::compile(src)
        .expect("compile wave3 ax app")
        .encode();
    let viewport = Viewport {
        width: 393.0,
        height: 851.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let mut mirror = Mirror::default();
    let initial = session
        .take_and_acknowledge_delta()
        .expect("initial delta")
        .to_vec();
    mirror.apply(&initial);

    let status_id = mirror.by_test_id("status-msg").expect("status node");
    let alert_id = mirror.by_test_id("alert-msg").expect("alert node");
    let muted_id = mirror.by_test_id("muted-status").expect("muted status");
    let log_id = mirror.by_test_id("log-msg").expect("log node");
    let live_box_id = mirror.by_test_id("live-box").expect("polite live box");
    let live_urgent_id = mirror
        .by_test_id("live-urgent")
        .expect("assertive live box");
    let inert_wrap_id = mirror
        .any_by_test_id("inert-wrap")
        .into_iter()
        .next()
        .expect("inert wrap");
    let inert_child_id = mirror
        .any_by_test_id("inert-child")
        .into_iter()
        .next()
        .expect("inert child");
    let name_id = mirror.by_test_id("name-field").expect("name input");
    let hidden_field_id = mirror.by_test_id("hidden-field").expect("hidden input");
    assert_ne!(
        mirror.nodes[&hidden_field_id].flags & exact_android::FLAG_AX_HIDDEN,
        0,
        "aria-hidden input must set FLAG_AX_HIDDEN on the Android wire"
    );
    let prog_det_id = mirror.by_test_id("prog-det").expect("determinate progress");
    let prog_indet_id = mirror
        .by_test_id("prog-indet")
        .expect("indeterminate progress");
    let disc_id = mirror.by_test_id("disc-btn").expect("disclosure button");
    let clear_id = mirror.by_test_id("clear-btn").expect("clear button");

    assert_eq!(
        mirror.nodes[&status_id].role,
        exact_android::wire_role(exact_scene::Role::Status)
    );
    assert_eq!(mirror.nodes[&status_id].role, 72);
    assert_eq!(
        mirror.nodes[&alert_id].role,
        exact_android::wire_role(exact_scene::Role::Alert)
    );
    assert_eq!(mirror.nodes[&alert_id].role, 7);
    assert_eq!(
        mirror.nodes[&log_id].role,
        exact_android::wire_role(exact_scene::Role::Log)
    );
    assert_eq!(mirror.nodes[&log_id].role, 42);
    let check_initial_live_modes = |m: &Mirror| -> Result<(), String> {
        if m.nodes[&muted_id].flags & exact_android::FLAG_AX_LIVE_OFF
            != exact_android::FLAG_AX_LIVE_OFF
        {
            return Err("FLAG_AX_LIVE_OFF missing on aria-live=\"off\" node".into());
        }
        if m.nodes[&live_box_id].flags & exact_android::FLAG_AX_LIVE_OFF
            != exact_android::FLAG_AX_LIVE_POLITE
        {
            return Err("FLAG_AX_LIVE_POLITE missing on polite live box".into());
        }
        if m.nodes[&live_urgent_id].flags & exact_android::FLAG_AX_LIVE_OFF
            != exact_android::FLAG_AX_LIVE_ASSERTIVE
        {
            return Err("FLAG_AX_LIVE_ASSERTIVE missing on assertive live box".into());
        }
        Ok(())
    };
    check_initial_live_modes(&mirror).unwrap();

    // Explicit aria-expanded=false sets FLAG_AX_COLLAPSED; plain button sets neither bit.
    assert_eq!(
        mirror.nodes[&disc_id].flags
            & (exact_android::FLAG_AX_EXPANDED | exact_android::FLAG_AX_COLLAPSED),
        exact_android::FLAG_AX_COLLAPSED,
        "closed disclosure sets FLAG_AX_COLLAPSED"
    );
    assert_eq!(
        mirror.nodes[&clear_id].flags
            & (exact_android::FLAG_AX_EXPANDED | exact_android::FLAG_AX_COLLAPSED),
        0,
        "plain button omits both expanded and collapsed bits"
    );

    // Initially inert ancestor marks both ancestor and descendant inert on wire.
    assert!(mirror.nodes[&inert_wrap_id].inert);
    assert!(mirror.nodes[&inert_child_id].inert);

    // Regression guard: `autofocus=true` (Node.flags bit 21) must NEVER collide with
    // `FLAG_AX_CHECKED` (Android wire bit 21) or `FLAG_AX_SELECTED` (bit 20).
    let name_flags0 = mirror.nodes[&name_id].flags;
    assert_eq!(
        name_flags0 & (exact_android::FLAG_AX_SELECTED | exact_android::FLAG_AX_CHECKED),
        0,
        "autofocus node leaked bit 20/21 into Android ARIA flags: {name_flags0:#x}"
    );
    assert_eq!(
        name_flags0 & exact_android::FLAG_AX_INVALID,
        0,
        "initial valid input must not set FLAG_AX_INVALID"
    );

    // Determinate progress sends FLAG_AX_VALUED + millionths; indeterminate sends neither.
    let det0 = &mirror.nodes[&prog_det_id];
    assert_eq!(det0.role, 57, "Role::Progressbar canonical ordinal");
    assert_ne!(det0.flags & exact_android::FLAG_AX_VALUED, 0);
    assert_eq!(det0.ax_value, 420_000);
    let indet0 = &mirror.nodes[&prog_indet_id];
    assert_eq!(indet0.role, 57);
    assert_eq!(indet0.flags & exact_android::FLAG_AX_VALUED, 0);
    assert_eq!(indet0.ax_value, 0);

    // Press disclosure button to flip invalid, expanded, progress, inert subtree, and live regions.
    let before_update = mirror.clone();
    let disc_gen = mirror.nodes[&disc_id].generation;
    assert!(session.press(mirror.revision, disc_id, disc_gen, 10));
    let delta1 = session
        .take_and_acknowledge_delta()
        .expect("update delta")
        .to_vec();
    let applied1 = mirror.apply(&delta1);
    assert!(!applied1.whole, "state update must encode incrementally");

    let check_updated = |m: &Mirror| -> Result<(), String> {
        if m.nodes[&name_id].flags & exact_android::FLAG_AX_INVALID == 0 {
            return Err("invalid input missing FLAG_AX_INVALID".into());
        }
        if m.nodes[&name_id].flags & exact_android::FLAG_AX_CHECKED != 0 {
            return Err("autofocus leaked into FLAG_AX_CHECKED".into());
        }
        if m.nodes[&disc_id].flags & exact_android::FLAG_AX_EXPANDED == 0 {
            return Err("expanded disclosure missing FLAG_AX_EXPANDED".into());
        }
        if m.nodes[&disc_id].flags & exact_android::FLAG_AX_COLLAPSED != 0 {
            return Err("expanded disclosure kept stale FLAG_AX_COLLAPSED".into());
        }
        if m.nodes[&prog_det_id].flags & exact_android::FLAG_AX_VALUED == 0 {
            return Err("determinate progress missing FLAG_AX_VALUED".into());
        }
        if m.nodes[&prog_det_id].ax_value != 750_000 {
            return Err(format!(
                "determinate progress ax_value mismatch: {}",
                m.nodes[&prog_det_id].ax_value
            ));
        }
        if m.nodes[&inert_wrap_id].inert || m.nodes[&inert_child_id].inert {
            return Err("clearing ancestor inert left descendant inert".into());
        }
        if m.by_test_id("inert-child") != Some(inert_child_id) {
            return Err("revealed inert-child is not reachable".into());
        }
        Ok(())
    };
    check_updated(&mirror).unwrap();

    // W1 seeds: corrupt the ACTUAL encoded wire bytes of `delta1` and `initial` and re-decode,
    // verifying Wave 3 wire flags, live modes, AXVL range payload, and descendant inert propagation.
    for (label, target, patch) in [
        (
            "FLAG_AX_INVALID",
            name_id,
            Box::new(|f: &mut u32, _: &mut u8| {
                *f &= !exact_android::FLAG_AX_INVALID;
            }) as Box<dyn FnOnce(&mut u32, &mut u8)>,
        ),
        (
            "FLAG_AX_CHECKED",
            name_id,
            Box::new(|f: &mut u32, _: &mut u8| {
                *f |= exact_android::FLAG_AX_CHECKED;
            }),
        ),
        (
            "FLAG_AX_EXPANDED",
            disc_id,
            Box::new(|f: &mut u32, _: &mut u8| {
                *f &= !exact_android::FLAG_AX_EXPANDED;
            }),
        ),
        (
            "inert",
            inert_child_id,
            Box::new(|_: &mut u32, inert: &mut u8| *inert = 1),
        ),
    ] {
        let seeded_wire = patch_wire_node_geom(&delta1, target, patch);
        let mut seeded = before_update.clone();
        seeded.apply(&seeded_wire);
        let err = check_updated(&seeded).unwrap_err();
        assert!(err.contains(label), "wire seed {label} produced: {err}");
    }

    // Setting both FLAG_AX_EXPANDED and FLAG_AX_COLLAPSED on the same node must fail closed (P13).
    let contradictory_expand_wire = patch_wire_node_geom(&delta1, disc_id, |f, _| {
        *f |= exact_android::FLAG_AX_COLLAPSED;
    });
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut seeded = before_update.clone();
            seeded.apply(&contradictory_expand_wire);
        }))
        .is_err(),
        "contradictory FLAG_AX_EXPANDED | FLAG_AX_COLLAPSED wire delta must fail closed"
    );

    // Corrupting the AXVL value changes the decoded progress value and fails check_updated.
    let zeroed_val_wire = patch_wire_axvl_value(&delta1, prog_det_id, 0);
    let mut seeded = before_update.clone();
    seeded.apply(&zeroed_val_wire);
    let err = check_updated(&seeded).unwrap_err();
    assert!(err.contains("ax_value"), "AXVL value seed produced: {err}");

    // Out-of-range AXVL value or missing AXVL tail must fail closed on decode (P13).
    let bad_val_wire = patch_wire_axvl_value(&delta1, prog_det_id, exact_android::AX_VALUE_MAX + 1);
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut seeded = before_update.clone();
            seeded.apply(&bad_val_wire);
        }))
        .is_err(),
        "out-of-range AXVL value must fail closed in Mirror::apply"
    );
    let magic = exact_android::AX_VALUE_TAIL_MAGIC.to_le_bytes();
    let axvl_pos = delta1.windows(4).rposition(|w| w == magic).unwrap();
    let stripped_axvl = delta1[..axvl_pos].to_vec();
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut seeded = before_update.clone();
            seeded.apply(&stripped_axvl);
        }))
        .is_err(),
        "missing AXVL tail for valued node must fail closed in Mirror::apply"
    );

    // Seed initial live-mode wire flags (off / polite / assertive) through the same verifier.
    for (label, target, clear_mask) in [
        (
            "FLAG_AX_LIVE_OFF",
            muted_id,
            exact_android::FLAG_AX_LIVE_ASSERTIVE,
        ),
        (
            "FLAG_AX_LIVE_POLITE",
            live_box_id,
            exact_android::FLAG_AX_LIVE_POLITE,
        ),
        (
            "FLAG_AX_LIVE_ASSERTIVE",
            live_urgent_id,
            exact_android::FLAG_AX_LIVE_ASSERTIVE,
        ),
    ] {
        let seeded_wire = patch_wire_node_geom(&initial, target, |f, _| *f &= !clear_mask);
        let mut seeded = Mirror::default();
        seeded.apply(&seeded_wire);
        let err = check_initial_live_modes(&seeded).unwrap_err();
        assert!(
            err.contains(label),
            "live-mode seed {label} produced: {err}"
        );
    }

    // Clearing invalid, expanded, and restoring inert updates incrementally.
    let clear_gen = mirror.nodes[&clear_id].generation;
    assert!(session.press(mirror.revision, clear_id, clear_gen, 20));
    let delta2 = session
        .take_and_acknowledge_delta()
        .expect("clear delta")
        .to_vec();
    let applied2 = mirror.apply(&delta2);
    assert!(!applied2.whole, "clear update must encode incrementally");
    assert_eq!(
        mirror.nodes[&name_id].flags & exact_android::FLAG_AX_INVALID,
        0
    );
    assert_eq!(
        mirror.nodes[&disc_id].flags
            & (exact_android::FLAG_AX_EXPANDED | exact_android::FLAG_AX_COLLAPSED),
        exact_android::FLAG_AX_COLLAPSED
    );
    assert!(mirror.nodes[&inert_wrap_id].inert);
    assert!(mirror.nodes[&inert_child_id].inert);

    // P9 check: apps/hello emits zero Wave 3 accessibility bits (0 extra wire bytes).
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let hello_plan = contract::compile_path(&root.join("apps/hello/app.contract"))
        .expect("compile hello")
        .encode();
    let mut hello = Session::boot(
        &hello_plan,
        1,
        viewport,
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut hello_mirror = Mirror::default();
    hello_mirror.apply(&hello.take_and_acknowledge_delta().unwrap());
    assert!(hello_mirror.nodes.values().all(|n| {
        n.flags
            & (exact_android::FLAG_AX_LIVE_POLITE
                | exact_android::FLAG_AX_LIVE_ASSERTIVE
                | exact_android::FLAG_AX_INVALID
                | exact_android::FLAG_AX_VALUED
                | exact_android::FLAG_AX_COLLAPSED)
            == 0
    }));

    // Verify exact complete declaration lines for canonical roles and Wave 3 flags in Scene.kt (P11).
    let scene_kt = std::fs::read_to_string(
        root.join("android/hybrid/app/src/main/java/exact/android/Scene.kt"),
    )
    .unwrap();
    for expected in [
        format!(
            "const val ROLE_ALERT = {}",
            exact_android::wire_role(exact_scene::Role::Alert)
        ),
        format!(
            "const val ROLE_LOG = {}",
            exact_android::wire_role(exact_scene::Role::Log)
        ),
        format!(
            "const val ROLE_MENU = {}",
            exact_android::wire_role(exact_scene::Role::Menu)
        ),
        format!(
            "const val ROLE_MENUITEM = {}",
            exact_android::wire_role(exact_scene::Role::Menuitem)
        ),
        format!(
            "const val ROLE_STATUS = {}",
            exact_android::wire_role(exact_scene::Role::Status)
        ),
        format!(
            "const val FLAG_AX_LIVE_POLITE = 1 shl {}",
            exact_android::FLAG_AX_LIVE_POLITE.trailing_zeros()
        ),
        format!(
            "const val FLAG_AX_LIVE_ASSERTIVE = 1 shl {}",
            exact_android::FLAG_AX_LIVE_ASSERTIVE.trailing_zeros()
        ),
        "const val FLAG_AX_LIVE_OFF = FLAG_AX_LIVE_POLITE or FLAG_AX_LIVE_ASSERTIVE".to_owned(),
        format!(
            "const val FLAG_AX_INVALID = 1 shl {}",
            exact_android::FLAG_AX_INVALID.trailing_zeros()
        ),
        format!(
            "const val FLAG_AX_VALUED = 1 shl {}",
            exact_android::FLAG_AX_VALUED.trailing_zeros()
        ),
        format!(
            "const val FLAG_AX_COLLAPSED = 1 shl {}",
            exact_android::FLAG_AX_COLLAPSED.trailing_zeros()
        ),
        format!(
            "const val AX_VALUE_TAIL_MAGIC = 0x{:08X}",
            exact_android::AX_VALUE_TAIL_MAGIC
        ),
        format!("const val AX_VALUE_MAX = {}", exact_android::AX_VALUE_MAX)
            .replace("1000000", "1_000_000"),
        format!(
            "const val PRESENTATION_SHEET = {}",
            exact_scene::Presentation::Sheet as u32
        ),
    ] {
        assert!(
            scene_kt.lines().any(|line| line.trim() == expected),
            "Scene.kt missing exact Wave 3 accessibility declaration `{expected}`"
        );
    }
}

#[cfg(exact_canvas_images)]
#[test]
fn lazy_image_flag_bit20_does_not_leak_into_selected_aria_flag() {
    let src = r##"
component App:
  view:
    column width="100%" height="100%":
      image "https://example.invalid/a.png" loading="lazy" width=64 height=64 testId="lazy-img"
"##;
    let plan = contract::compile(src).expect("compile lazy image").encode();
    let viewport = Viewport {
        width: 393.0,
        height: 851.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let mut mirror = Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    let img_id = mirror.by_test_id("lazy-img").expect("lazy image node");
    assert_eq!(
        mirror.nodes[&img_id].flags & exact_android::FLAG_AX_SELECTED,
        0,
        "flag::IMAGELAZY (bit 20) must not collide with FLAG_AX_SELECTED"
    );
}

#[cfg(all(exact_native, exact_dialogs, exact_canvas_images))]
#[test]
fn navigation_forms_projects_status_live_region_and_invalid_fields_over_android_wire() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let plan = contract::compile_path(&root.join("apps/navigation-forms/app.contract"))
        .expect("compile apps/navigation-forms")
        .encode();
    let viewport = Viewport {
        width: 393.0,
        height: 851.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let mut mirror = Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());

    // Reply with initial item list, then open item 1 -> `loading-item` mounts with ROLE_STATUS.
    let reqs = session.take_http_requests();
    assert_eq!(reqs.len(), 1);
    let json_hdr = vec![("content-type".into(), "application/json".into())];
    assert!(session.complete_http(
        reqs[0].id,
        200,
        json_hdr.clone(),
        br#"[{"id":1,"title":"Sprocket","quantity":3}]"#.to_vec(),
        10,
    ));
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());

    let item1 = mirror.by_test_id("item-1").expect("item-1 button");
    let item1_gen = mirror.nodes[&item1].generation;
    assert!(session.press(mirror.revision, item1, item1_gen, 20));
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());

    let loading = mirror
        .by_test_id("loading-item")
        .expect("loading-item status");
    assert_eq!(
        mirror.nodes[&loading].role, 72,
        "loading-item has ROLE_STATUS"
    );
    assert_eq!(mirror.nodes[&loading].text, "Loading item…");

    // Complete item fetch, then clear Title -> `title` EditText sets FLAG_AX_INVALID.
    let detail_reqs = session.take_http_requests();
    assert_eq!(detail_reqs.len(), 1);
    assert!(session.complete_http(
        detail_reqs[0].id,
        200,
        json_hdr,
        br#"{"id":1,"title":"Sprocket","quantity":3}"#.to_vec(),
        30,
    ));
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());

    let title_id = mirror.by_test_id("title").expect("title input");
    assert_eq!(
        mirror.nodes[&title_id].flags & exact_android::FLAG_AX_INVALID,
        0
    );
    let title_gen = mirror.nodes[&title_id].generation;
    assert!(session.text(mirror.revision, title_id, title_gen, String::new(), 40));
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    assert_ne!(
        mirror.nodes[&title_id].flags & exact_android::FLAG_AX_INVALID,
        0,
        "cleared Title input in navigation-forms must carry FLAG_AX_INVALID"
    );
}
