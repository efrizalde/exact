use super::*;
use exact_engine_api::{InsetViewport, WindowInsets};

fn insets(top: f32) -> SafeAreaInsets {
    SafeAreaInsets {
        top,
        ..Default::default()
    }
}

#[test]
fn window_content_and_display_do_not_follow_view_clearance() {
    let plan = compile(
        r#"
component App
  view
    column padding-top=100
      column height="var(--exact-window-content-safe-area-inset-top, 1px)" testId="content"
      column height="var(--exact-screen-safe-area-inset-top, 9px)" testId="screen"
      column height="env(safe-area-inset-top)" testId="view"
"#,
    );
    let viewport = sample_at(720., 620.).viewport();
    let mut engine = CoreEngine::new(&plan, 1, host(viewport)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    for (content, screen, view) in [
        (None, None, 12.),
        (Some(0.), Some(0.), 12.),
        (Some(58.5), Some(0.), 12.),
        (Some(58.5), Some(32.), 12.),
        (Some(58.5), Some(32.), 82.),
        (Some(58.5), None, 82.),
        (None, None, 0.),
    ] {
        let extra = WindowInsets {
            content: content.map(insets),
            screen: screen.map(insets),
            ..Default::default()
        };
        assert_eq!(
            engine.resize_with_window_insets(viewport, insets(view), extra),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        for (name, expected) in [
            ("content", content.unwrap_or(1.)),
            ("screen", screen.unwrap_or(9.)),
            ("view", view),
        ] {
            assert_eq!(node_frame(&mut engine, &scene, name).3, expected, "{name}");
        }
        let pass = engine.viewport_layout_pass();
        let bad = WindowInsets {
            content: Some(insets(f32::NAN)),
            ..extra
        };
        assert_eq!(
            engine.resize_with_window_insets(viewport, insets(14.), bad),
            Verdict::AppRefused
        );
        assert_eq!(
            engine.resize_with_window_insets(viewport, insets(view), extra),
            Verdict::Idle
        );
        assert_eq!(engine.viewport_layout_pass(), pass);
        assert!(engine.take_revision().unwrap().is_none());
    }
}

#[cfg(exact_native)]
#[test]
fn action_frames_follow_the_mounted_owner_and_its_transformed_content() {
    let plan = compile(
        r#"
routes nav
  home "/"
component App
  state answer = ""
  action readBox
    let f = frame("badge")
    let m = measure("badge")
    answer = `${round(f.x)},${round(f.y)},${round(f.width)},${round(f.height)}|${m.width},${m.height}`
  view
    main width="100%" height="100%" viewport-fit="cover"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 testId="owner"
          scroll width=100 height=80 scale=0.5 translate="10% 25%" testId="port"
            column id="badge" width=40 height=20 translate="6px 4px" rotate="90deg" testId="badge"
            column height=240
          button "Read" press=readBox testId="read"
          text answer testId="answer"
"#,
    );
    let mut inputs = host(sample_at(402., 874.).viewport());
    inputs.column = exact_core_plan::StyleColumn::Ios;
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    for (left, top, scroll) in [(0, 106, 0), (84, 47, 24), (0, 106, 24)] {
        let sample = OwnerSample {
            width: 402.,
            height: 874.,
            cover: 0,
            safe_area: SafeAreaInsets {
                top: top as f32,
                left: left as f32,
                ..Default::default()
            },
        };
        assert_eq!(engine.update_owner(owner, Some(sample)), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_frame(&mut engine, &scene, "badge"), (0., 0., 40., 20.));
        if left == 84 {
            let node = node_id(&mut engine, "port");
            engine.post(exact_engine_api::Event::Scroll {
                node,
                motion: exact_engine_api::ScrollMotion::Offset(scroll as f64),
                position: None,
            });
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
        }
        let node = node_id(&mut engine, "read");
        engine.post(exact_engine_api::Event::Press { node });
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        // The rotated badge covers (16, -6) to (36, 34) in its parent.
        // The parent halves those distances and moves its origin by (35, 40).
        assert_eq!(
            node_text(&mut engine, &scene, "answer"),
            format!("{},{},10,20|40,20", left + 43, top + 37 - scroll / 2)
        );
    }
}

#[test]
fn geometry_resource_tracks_adjustment_only_on_the_mounted_scroll() {
    let plan = compile(
        r#"
type Insets = { top: number, right: number, bottom: number, left: number }
type Rect = { x: number, y: number, width: number, height: number }
type ScrollFact = { adjustedContentInset: Insets, frameLayoutGuide: Rect, contentLayoutGuide: Rect }
type Guide = { contentLayoutGuide: Rect }
type GuideBox = { scroll: Guide? }
fn describe(r: Rect) -> string = `${r.x},${r.y},${r.width},${r.height}`
type Box = { scroll: ScrollFact? }
fn edges(b: Box) -> string = match b.scroll { case some(s) => `${s.adjustedContentInset.top} ${s.adjustedContentInset.right} ${s.adjustedContentInset.bottom} ${s.adjustedContentInset.left}`, case none => "absent" }
component App
  state visible = true
  action toggle
    visible = !visible
  resource port = exactGeometry("port") as shape Box
  resource guide = exactGeometry("port") as shape GuideBox
  resource child = exactGeometry("child") as shape Box
  view
    column
      if visible
        scroll id="port" testId="port" width=200 height=120
          column id="child" testId="child" height=400
      text edges(port) testId="answer"
      text edges(child) testId="inside"
      text (match port.scroll { case some(s) => describe(s.frameLayoutGuide), case none => "absent" }) testId="frame"
      text (match guide.scroll { case some(s) => describe(s.contentLayoutGuide), case none => "absent" }) testId="extent"
      button "Toggle" press=toggle testId="toggle"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let port = mounted(&mut engine, &scene, "port");
    let child = mounted(&mut engine, &scene, "child");
    let revision = scene.header.revision;
    assert_eq!(node_text(&mut engine, &scene, "answer"), "absent");
    let mut cursor = 0;
    let (first, fields) = engine.next_scroll_geometry(&mut cursor).unwrap();
    assert_eq!(fields, 31);
    assert_eq!((first.node, first.generation), (port.node, port.generation));
    assert!(engine.next_scroll_geometry(&mut cursor).is_none());
    use exact_engine_api::{ScrollMeasurement, SegmentRect};
    let measured = ScrollMeasurement {
        frame: SegmentRect::new(-4.25, 8.5, 200., 120.),
        content: SegmentRect::new(1., -2.5, 200., 400.5),
        adjusted: SafeAreaInsets {
            top: 58.5,
            right: -3.,
            bottom: 21.,
            left: 4.25,
        },
    };
    let edges = Some(measured);
    let stale = ContentOwnerId {
        generation: port.generation + 1,
        ..port
    };
    for (rev, target) in [(revision + 1, port), (revision, stale), (revision, child)] {
        assert_ne!(
            engine.update_scroll_geometry(rev, target, edges),
            Verdict::Accepted
        );
    }
    for invalid in [
        ScrollMeasurement {
            adjusted: insets(f32::NAN),
            ..measured
        },
        ScrollMeasurement {
            frame: SegmentRect::new(0., 0., -1., 0.),
            ..measured
        },
        ScrollMeasurement {
            content: SegmentRect::new(f32::INFINITY, 0., 0., 0.),
            ..measured
        },
    ] {
        assert_eq!(
            engine.update_scroll_geometry(revision, port, Some(invalid)),
            Verdict::AppRefused
        );
    }
    assert!(engine.take_revision().unwrap().is_none());
    let longer = ScrollMeasurement {
        content: SegmentRect::new(1., -2.5, 200., 500.5),
        ..measured
    };
    for (value, answer, frame, extent) in [
        (
            edges,
            "58.5 -3 21 4.25",
            "-4.25,8.5,200,120",
            "1,-2.5,200,400.5",
        ),
        (
            Some(longer),
            "58.5 -3 21 4.25",
            "-4.25,8.5,200,120",
            "1,-2.5,200,500.5",
        ),
        (None, "absent", "absent", "absent"),
        (
            Some(ScrollMeasurement::default()),
            "0 0 0 0",
            "0,0,0,0",
            "0,0,0,0",
        ),
    ] {
        assert_eq!(
            engine.update_scroll_geometry(scene.header.revision, port, value),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "answer"), answer);
        assert_eq!(
            engine.next_projected_scroll_geometry(&mut 0),
            Some((port, 31, value))
        );
        assert_eq!(node_text(&mut engine, &scene, "frame"), frame);
        assert_eq!(node_text(&mut engine, &scene, "extent"), extent);
        assert_eq!(node_text(&mut engine, &scene, "inside"), "absent");
        let pass = engine.viewport_layout_pass();
        assert_eq!(
            engine.update_scroll_geometry(scene.header.revision, port, value),
            Verdict::Idle
        );
        assert!(engine.take_revision().unwrap().is_none());
        assert_eq!(engine.viewport_layout_pass(), pass);
    }
    for visible in [false, true] {
        let node = node_id(&mut engine, "toggle");
        engine.post(exact_engine_api::Event::Press { node });
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "answer"), "absent");
        assert_eq!(engine.next_scroll_geometry(&mut 0).is_some(), visible);
        assert_ne!(
            engine.update_scroll_geometry(scene.header.revision, port, edges),
            Verdict::Accepted
        );
    }
}

#[test]
fn size_only_scroll_geometry_ignores_motion_and_unrequested_adjustment() {
    use exact_engine_api::{ScrollMeasurement, SegmentRect};
    let plan = compile(
        r#"
type Size = { width: number, height: number }
type Guides = { frameLayoutGuide: Size, contentLayoutGuide: Size }
type Box = { scroll: Guides? }
component App
  resource box = exactGeometry("port") as shape Box
  view
    column
      scroll id="port" testId="port" height=100
        column height=300
      text (match box.scroll { case some(s) => `${s.frameLayoutGuide.height},${s.contentLayoutGuide.height}`, case none => "absent" }) testId="answer"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let (port, fields) = engine.next_scroll_geometry(&mut 0).unwrap();
    assert_eq!(fields, 6);
    let mut sample = ScrollMeasurement {
        frame: SegmentRect::new(0., 0., 200., 100.),
        content: SegmentRect::new(0., 0., 200., 324.25),
        ..Default::default()
    };
    assert_eq!(
        engine.update_scroll_geometry(scene.header.revision, port, Some(sample)),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "answer"), "100,324.25");
    sample.frame.y = 70.;
    sample.adjusted.top = 58.;
    let pass = engine.viewport_layout_pass();
    assert_eq!(
        engine.update_scroll_geometry(scene.header.revision, port, Some(sample)),
        Verdict::Idle
    );
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(engine.viewport_layout_pass(), pass);
}

#[test]
fn geometry_resource_reads_owner_layout_before_scroll_and_transform() {
    let source = r#"
type Rect = { x: number, y: number, width: number, height: number }
type Insets = { top: number, right: number, bottom: number, left: number }
type Observed = { safeArea: Insets?, layoutMargins: Insets?, safeAreaCorners: Insets? }
type Box = { available: bool, generation: number, frame: Rect?, observations: Observed? }
fn safeOf(b: Box) -> Insets? = match b.observations { case some(o) => o.safeArea, case none => none }
fn marginsOf(b: Box) -> Insets? = match b.observations { case some(o) => o.layoutMargins, case none => none }
fn cornersOf(b: Box) -> Insets? = match b.observations { case some(o) => o.safeAreaCorners, case none => none }
fn topOf(o: Insets?) -> number = match o { case some(i) => i.top, case none => -1 }
fn frameOf(b: Box) -> Rect = match b.frame { case some(r) => r, case none => Rect(x=0, y=0, width=0, height=0) }

routes nav
  home "/"
component App
  state visible = true
  action toggle
    visible = !visible
  resource box = exactGeometry("target") as shape Box
  view
    main width="100%" height="100%" viewport-fit="cover"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 testId="owner"
          if visible
            column id="target" left=7 top=12 position="absolute" width=40 height=20 translate="6px 4px" testId="other"
          column testId="target" height=1
          text `${box.available} ${frameOf(box).x} ${frameOf(box).y} ${frameOf(box).width} ${frameOf(box).height} ${topOf(safeOf(box))}` testId="answer"
          text `${box.generation}` testId="generation"
          text `${topOf(marginsOf(box))} ${topOf(cornersOf(box))}` testId="regions"
          button "Toggle" press=toggle testId="toggle"
"#;
    let plan = compile(source);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    let mut previous = 0;
    for (top, cover, expected) in [
        (106., 1, "true 7 12 40 20 94"),
        (47., 1, "true 7 12 40 20 35"),
        (47., 0, "true 7 59 40 20 0"),
    ] {
        let sample = OwnerSample {
            width: 402.,
            height: 874.,
            cover,
            safe_area: insets(top),
        };
        assert_eq!(engine.update_owner(owner, Some(sample)), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "answer"), expected);
        let generation = node_text(&mut engine, &scene, "generation")
            .parse::<u64>()
            .unwrap();
        assert!(generation > previous);
        previous = generation;
        let pass = engine.viewport_layout_pass();
        assert!(engine.take_revision().unwrap().is_none());
        assert_eq!(engine.viewport_layout_pass(), pass);
    }
    assert_eq!(node_text(&mut engine, &scene, "regions"), "-1 -1");
    for (margin, expected) in [(83., "24 13"), (71., "12 13")] {
        let sample = OwnerSample {
            width: 402.,
            height: 874.,
            cover: 0,
            safe_area: insets(47.),
        };
        let mut regions = LayoutRegions::some([[72., 0., 0., 0.]; 5]);
        regions.edges[1][0] = margin;
        assert_eq!(
            engine.update_controller_regions(owner, sample, None, [16., 16.], regions),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "regions"), expected);
        assert_eq!(
            node_text(&mut engine, &scene, "answer"),
            "true 7 59 40 20 0"
        );
    }
    let node = node_id(&mut engine, "toggle");
    engine.post(exact_engine_api::Event::Press { node });
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "answer"), "false 0 0 0 0 -1");
}

#[test]
fn geometry_resource_observes_an_unstyled_document_without_a_layout_dependency() {
    let plan = compile(
        r#"
type Insets = { top: number, right: number }
type Observed = { safeArea: Insets? }
type Report = { observations: Observed? }
type Size = { width: number, height: number }
type Box = { size: Size?, generation: number }
fn safeOf(b: Report) -> Insets? = match b.observations { case some(o) => o.safeArea, case none => none }
component App
  view
    WindowProbe()
component WindowProbe
  resource probe = exactGeometry("fixed") as shape Report
  resource extent = exactGeometry("fixed") as shape Box
  derive safe = match safeOf(probe) { case some(i) => `${i.top} ${i.right}`, case none => "absent" }
  derive size = match extent.size { case some(r) => `${r.width} ${r.height}`, case none => "absent" }
  view
    main width="100%" height="100%"
      column id="fixed" position="absolute" top=0 right=0 width=100 height=100
      text safe testId="bands"
      text size testId="size"
      text `${extent.generation}` testId="generation"
"#,
    );
    let viewport = sample_at(402., 874.).viewport();
    let mut engine = CoreEngine::new(&plan, 1, host(viewport)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "size"), "100 100");
    let generation = node_text(&mut engine, &scene, "generation");
    for (top, right) in [(62., 0.), (24.5, 84.), (0., 0.)] {
        let edges = SafeAreaInsets {
            right,
            ..insets(top)
        };
        assert_eq!(
            engine.resize_with_insets(viewport, edges),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(
            node_text(&mut engine, &scene, "bands"),
            format!("{top} {right}")
        );
        assert_eq!(node_text(&mut engine, &scene, "generation"), generation);
        assert_eq!(engine.resize_with_insets(viewport, edges), Verdict::Idle);
        assert!(engine.take_revision().unwrap().is_none());
    }
}

#[test]
fn geometry_resource_bounds_feedback_and_resumes_on_an_independent_change() {
    let plan = compile(
        r#"
type Size = { height: number }
type Box = { size: Size? }
component App
  state growing = true
  resource probe = exactGeometry("growing") as shape Box
  derive last = match probe.size { case some(s) => s.height, case none => 0 }
  action stop
    growing = false
  view
    column
      column id="growing" testId="growing" height=(growing ? last + 1 : 42)
      text `${last}` testId="last"
      button "Stop" press=stop testId="stop"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "last"), "8");
    assert_eq!(node_frame(&mut engine, &scene, "growing").3, 9.);
    assert!(engine.take_revision().unwrap().is_none());
    let node = node_id(&mut engine, "stop");
    engine.post(exact_engine_api::Event::Press { node });
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "last"), "42");
    assert!(engine.take_revision().unwrap().is_none());
}

// Duo Lab's complete Box declaration in current Contract syntax. Optional
// families can be absent independently even when the measured box is present.
const BOX_FACTS: &str = r#"
type Rect = { x: number, y: number, width: number, height: number }
type Insets = { top: number, right: number, bottom: number, left: number }
type Edges = { top: bool, right: bool, bottom: bool, left: bool }
type Observed = { safeArea: Insets?, safeAreaCorners: Insets?, layoutMargins: Insets?, layoutMarginsCorners: Insets?, readableContent: Insets?, readableContentGuide: Insets?, systemMinimumLayoutMargins: Insets?, keyboard: Insets?, keyboardUndocked: Insets?, bar: Insets? }
type KeyboardFact = { guide: Rect?, occupancy: Rect?, docked: bool?, near: Edges?, away: Edges? }
type ScrollFact = { adjustedContentInset: Insets }
type Chrome = { verticalBarEdge: string?, sidebarAvailable: bool?, overscan: string? }
type Box = { available: bool, generation: number, frame: Rect?, observations: Observed?, keyboard: KeyboardFact?, scroll: ScrollFact?, chrome: Chrome? }
fn depth(b: Box) -> number = match b.observations { case some(o) => match o.keyboard { case some(i) => i.bottom, case none => -1 }, case none => -2 }
fn left(b: Box) -> number = match b.observations { case some(o) => match o.systemMinimumLayoutMargins { case some(i) => i.left, case none => -1 }, case none => -2 }
fn docked(b: Box) -> string = match b.keyboard { case some(k) => match k.docked { case some(d) => (d ? "up" : "down"), case none => "unknown" }, case none => "absent" }
fn top(b: Box) -> number = match b.keyboard { case some(k) => match k.occupancy { case some(r) => r.y, case none => -1 }, case none => -2 }
fn size(b: Box) -> string = match b.keyboard { case some(k) => match k.occupancy { case some(r) => `${r.x},${r.width},${r.height}`, case none => "none" }, case none => "absent" }
routes nav
  home "/"
component App
  resource foot = exactGeometry("foot") as shape Box
  resource row = exactGeometry("row") as shape Box
  view
    main width="100%" height="100%" viewport-fit="cover" interactive-widget="overlays-content"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 testId="owner"
          column id="foot" position="absolute" bottom=10 left=4 width=40 height=1
          scroll position="absolute" inset=0
            column id="row" height=920
          text `${docked(foot)} ${top(foot)} ${size(foot)} ${depth(foot)} ${left(foot)}` testId="answer"
          text `${depth(row)} ${left(row)} ${top(row)}` testId="scroll"
          text `${foot.generation}` testId="generation"
"#;

#[test]
fn geometry_resource_tracks_docked_keyboard_by_owner_and_document() {
    let plan = compile(BOX_FACTS);
    let mut viewport = sample_at(402., 874.);
    let mut engine = CoreEngine::new(&plan, 1, host(viewport.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    assert_eq!(
        node_text(&mut engine, &scene, "answer"),
        "absent -2 absent -1 -1"
    );
    assert_eq!(engine.resize_with_sample(viewport), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_text(&mut engine, &scene, "answer"),
        "down 874 0,402,0 0 -1"
    );
    viewport.keyboard_height = 302.;
    assert_eq!(engine.resize_placed(viewport, 34.), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_text(&mut engine, &scene, "answer"),
        "up 606 0,402,268 258 -1"
    );
    let sample = OwnerSample {
        width: 280.,
        height: 516.,
        cover: 1,
        safe_area: insets(20.),
    };
    for (depth, expected, scroll) in [
        (Some(132.5), "up 383.5 0,280,132.5 122.5 12", "0 0 383.5"),
        (Some(0.), "down 516 0,280,0 0 12", "0 0 516"),
        (None, "absent -2 absent -1 12", "-1 0 -2"),
    ] {
        assert_eq!(
            engine.update_controller(owner, sample, depth, [16., 22.]),
            Verdict::Accepted
        );
        engine.prepare_list_viewports().unwrap();
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "answer"), expected);
        assert_eq!(node_text(&mut engine, &scene, "scroll"), scroll);
        let generation = node_text(&mut engine, &scene, "generation");
        assert_eq!(
            engine.update_controller(owner, sample, depth, [16., 22.]),
            Verdict::Idle
        );
        assert!(engine.take_revision().unwrap().is_none());
        assert_eq!(node_text(&mut engine, &scene, "generation"), generation);
    }
    assert_eq!(engine.update_owner(owner, None), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_text(&mut engine, &scene, "answer"),
        "up 606 0,402,268 258 -1"
    );
}

#[test]
fn geometry_resource_reads_keyboard_only_after_a_complete_sample() {
    let plan = compile(
        r#"
type Rect = { height: number }
type Keys = { occupancy: Rect? }
type Box = { keyboard: Keys? }
component App
  resource box = exactGeometry("target") as shape Box
  view
    column id="target" width=80 height=50
      text (match box.keyboard { case some(k) => match k.occupancy { case some(r) => `${r.height}`, case none => "none" }, case none => "absent" }) testId="answer"
"#,
    );
    for before_open in [false, true] {
        let mut viewport = sample_at(402., 874.);
        let mut engine = CoreEngine::new(&plan, 1, host(viewport.viewport())).unwrap();
        if before_open {
            assert_eq!(engine.resize_with_sample(viewport), Verdict::Accepted);
        }
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        if !before_open {
            engine.resize_with_insets(viewport.viewport(), insets(20.));
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(node_text(&mut engine, &scene, "answer"), "absent");
            viewport.safe_area = insets(20.);
            assert_eq!(engine.resize_with_sample(viewport), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
        }
        assert_eq!(node_text(&mut engine, &scene, "answer"), "0");
        viewport.keyboard_height = 300.;
        for gap in [0., 34., 300.] {
            assert_eq!(engine.resize_placed(viewport, gap), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(
                node_text(&mut engine, &scene, "answer"),
                (300. - gap).to_string()
            );
        }
    }
}

#[test]
fn geometry_resource_rejects_unguarded_or_unknown_measurements() {
    for fields in [
        "frame: Rect",
        "size: number?",
        "other: number?",
        "keyboard: Rect?",
        "scroll: Rect?",
        "chrome: Rect?",
        "chrome: BadChrome?",
        "keyboard: BadKeys?",
        "observations: BadObservation?",
        "observations: Observation?",
    ] {
        let plan = compile(&format!(
            r#"
type Rect = {{ height: number }}
type Observation = {{ safeArea: Rect }}
type BadChrome = {{ verticalBarEdge: bool? }}
type BadKeys = {{ near: number? }}
type BadObservation = {{ keyboardUndocked: number? }}
type Box = {{ available: bool, {fields} }}
component App
  resource probe = exactGeometry("target") as shape Box
  view
    text `${{probe.available}}` id="target"
"#
        ));
        let error = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport()))
            .err()
            .expect("refused");
        assert!(error.contains("resources.geometry-fields"), "{error}");
    }
}

const CHAIN: &str = r#"
type Insets = { top: number, right: number, bottom: number, left: number }
type Rect = { x: number, y: number, width: number, height: number }
type ChainEntry = { number: number?, relation: string?, kinds: string[], frame: Rect?, insets: Insets? }
type Chain = { available: bool, generation: number, entries: ChainEntry[]? }
fn raw(e: ChainEntry) -> number = match e.insets { case some(i) => i.top, case none => -1 }
fn entriesOf(c: Chain) -> ChainEntry[] = match c.entries { case some(list) => list, case none => [] }
fn kindTop(c: Chain, kind: string) -> number = match entriesOf(c).filter(e => e.kinds.includes(kind)).at(0) { case some(e) => raw(e), case none => -2 }
fn relationTop(c: Chain, kind: string) -> number = match entriesOf(c).filter(e => match e.relation { case some(r) => r == kind, case none => false }).at(0) { case some(e) => raw(e), case none => -2 }
fn secondNumber(c: Chain) -> number = match entriesOf(c).at(1) { case some(e) => match e.number { case some(n) => n, case none => -1 }, case none => -2 }
fn firstY(c: Chain) -> number = match entriesOf(c).at(0) { case some(e) => match e.frame { case some(f) => f.y, case none => -1 }, case none => -2 }
fn firstTop(c: Chain) -> number = match c.entries { case some(es) => match es.at(0) { case some(e) => raw(e), case none => -2 }, case none => -3 }
routes nav
  home "/"
component App
  resource chain = exactNativeChain("target") as shape Chain
  view
    main width="100%" height="100%"
      for page in stack(nav) key=page.id
        column position="absolute" inset=0 testId="owner" navigationKey=`${page.id}`
          column id="target" position="absolute" top=60 height=12 width=20
          text `${chain.available} ${firstTop(chain)}` testId="answer"
          text `${chain.generation}` testId="epoch"
          text `${firstY(chain)} ${secondNumber(chain)} ${kindTop(chain, "navigation")} ${kindTop(chain, "column")} ${relationTop(chain, "window")} ${relationTop(chain, "presenter")}` testId="chain"
"#;

#[test]
fn native_chain_requires_an_actual_report() {
    let plan = compile(CHAIN);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    assert_eq!(node_text(&mut engine, &scene, "answer"), "false -3");
    let sample = OwnerSample {
        width: 402.,
        height: 874.,
        cover: 1,
        safe_area: insets(47.),
    };
    assert_eq!(engine.update_owner(owner, Some(sample)), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "answer"), "false -3");
}

#[test]
fn native_chain_sheet_changes_and_withdrawal_are_atomic() {
    let plan = compile(CHAIN);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    let sample = OwnerSample {
        width: 320.,
        height: 400.,
        cover: 0,
        safe_area: insets(31.),
    };
    let mut geometry = exact_engine_api::SheetGeometry {
        pane: exact_engine_api::SegmentRect::new(0., 28., 320., 400.),
        session_safe: insets(74.),
        ..Default::default()
    };
    for top in [23., 42.] {
        geometry.presenter_safe = insets(top);
        assert_eq!(
            engine.update_sheet(owner, sample, geometry),
            Verdict::Accepted
        );
        // The AppKit worker prepares virtualized lists before taking the scene.
        engine.prepare_list_viewports().unwrap();
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "answer"), "true 31");
        assert_eq!(
            node_text(&mut engine, &scene, "chain"),
            format!("28 -1 -2 -2 31 {top}")
        );
        let pass = engine.viewport_layout_pass();
        assert_eq!(engine.update_sheet(owner, sample, geometry), Verdict::Idle);
        let mut bad = geometry;
        bad.presenter.x = f32::NAN;
        assert_eq!(engine.update_sheet(owner, sample, bad), Verdict::AppRefused);
        assert!(engine.take_revision().unwrap().is_none());
        assert_eq!(engine.viewport_layout_pass(), pass);
    }
    assert_eq!(engine.update_owner(owner, None), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "answer"), "false -3");
}

#[test]
fn native_chain_tracks_raw_parents_without_reusing_layout_clearance() {
    use exact_core_plan::NativeBand;
    let plan = compile(CHAIN);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    let sample = OwnerSample {
        width: 402.,
        height: 874.,
        cover: 0,
        safe_area: insets(47.),
    };
    let first = NativeBand {
        frame: [3., 82.5, 402., 874.],
        insets: [106., 4., 34., 6.],
        available: 1,
        ..Default::default()
    };
    let mut chain = [
        first,
        NativeBand {
            kinds: 9,
            insets: [47., 0., 0., 0.],
            ..first
        },
        NativeBand {
            relation: 1,
            ..Default::default()
        },
        NativeBand {
            relation: 4,
            insets: [0.; 4],
            ..first
        },
    ];
    let mut epoch = 0;
    for (top, expected) in [(47., "82.5 2 47 47 0 -1"), (0., "82.5 2 0 0 0 -1")] {
        chain[1].insets[0] = top;
        assert_eq!(
            engine.update_controller_chain(
                owner,
                sample,
                None,
                [0.; 2],
                Default::default(),
                &chain
            ),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "answer"), "true 106");
        assert_eq!(node_text(&mut engine, &scene, "chain"), expected);
        let next = node_text(&mut engine, &scene, "epoch")
            .parse::<u64>()
            .unwrap();
        assert!(next > epoch);
        epoch = next;
        let pass = engine.viewport_layout_pass();
        assert_eq!(
            engine.update_controller_chain(
                owner,
                sample,
                None,
                [0.; 2],
                Default::default(),
                &chain
            ),
            Verdict::Idle
        );
        assert!(engine.take_revision().unwrap().is_none());
        assert_eq!(engine.viewport_layout_pass(), pass);
    }
    let stale = ContentOwnerId {
        generation: owner.generation + 1,
        ..owner
    };
    assert_eq!(
        engine.update_controller_chain(stale, sample, None, [0.; 2], Default::default(), &[first]),
        Verdict::AppRefused
    );
    for bad in [
        NativeBand {
            relation: 4,
            ..first
        },
        NativeBand {
            frame: [f32::NAN; 4],
            ..first
        },
        NativeBand { kinds: 16, ..first },
    ] {
        assert_eq!(
            engine.update_controller_chain(
                owner,
                sample,
                None,
                [0.; 2],
                Default::default(),
                &[bad]
            ),
            Verdict::AppRefused
        );
    }
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(engine.update_owner(owner, None), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "answer"), "false -3");
}

#[test]
fn native_chain_reads_the_window_even_without_styles_and_follows_a_move() {
    use exact_engine_api::WindowFrames;
    let plan = compile(
        r#"
type Rect = { x: number, y: number, width: number, height: number }
type Insets = { top: number }
type ChainEntry = { relation: string?, frame: Rect?, insets: Insets? }
type Chain = { available: bool, entries: ChainEntry[]? }
fn entriesOf(c: Chain) -> ChainEntry[] = match c.entries { case some(list) => list, case none => [] }
fn top(c: Chain, kind: string) -> number = match entriesOf(c).filter(e => match e.relation { case some(r) => r == kind, case none => false }).at(0) { case some(e) => match e.insets { case some(i) => i.top, case none => -1 }, case none => -2 }
fn displayX(c: Chain) -> number = match entriesOf(c).filter(e => match e.relation { case some(r) => r == "screen", case none => false }).at(0) { case some(e) => match e.frame { case some(r) => r.x, case none => -1 }, case none => -2 }
component App
  resource chain = exactNativeChain("probe") as shape Chain
  view
    column id="probe"
      text `${top(chain, "session")} ${top(chain, "window")} ${top(chain, "window-content")} ${top(chain, "screen")} ${displayX(chain)}` testId="answer"
"#,
    );
    let viewport = sample_at(720., 620.).viewport();
    let mut engine = CoreEngine::new(&plan, 1, host(viewport)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let rect = SegmentRect::new(0., 0., 720., 620.);
    let mut frames = WindowFrames {
        session: rect,
        content: rect,
        display: SegmentRect::new(-100., 0., 1440., 900.),
        content_safe: insets(51.),
    };
    for (x, screen, expected) in [
        (-100., Some(0.), "88 51 44 0 -100"),
        (-150., Some(0.), "88 51 44 0 -150"),
        (-150., Some(32.), "88 51 44 32 -150"),
        (-150., None, "88 51 44 -1 -1"),
    ] {
        frames.display.x = x;
        let extra = WindowInsets {
            content: Some(insets(44.)),
            screen: screen.map(insets),
            frames: Some(frames),
            ..Default::default()
        };
        assert_eq!(
            engine.resize_with_window_insets(viewport, insets(88.), extra),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "answer"), expected);
        assert_eq!(
            engine.resize_with_window_insets(viewport, insets(88.), extra),
            Verdict::Idle
        );
    }
    frames.display.x = f32::INFINITY;
    let invalid = WindowInsets {
        frames: Some(frames),
        ..Default::default()
    };
    assert_eq!(
        engine.resize_with_window_insets(viewport, insets(88.), invalid),
        Verdict::AppRefused
    );
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(
        engine.resize_with_window_insets(viewport, insets(88.), Default::default()),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "answer"), "-2 -2 -2 -2 -2");
}

#[test]
fn native_chain_checks_the_entry_schema_before_the_first_host_report() {
    for (field, invalid) in [
        ("kinds: string[]", "kinds: number[]"),
        ("relation: string?", "relation: number?"),
        ("number: number?", "number: number"),
        ("frame: Rect?", "bounds: Rect?"),
    ] {
        let source = format!("{}\ncomponent App\n  resource chain = exactNativeChain(\"target\") as shape Chain\n  view\n    text `${{chain.available}}` id=\"target\"\n", CHAIN.split_once("fn raw").unwrap().0.replace(field, invalid));
        let plan = compile(&source);
        let error = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport()))
            .err()
            .expect("invalid entry");
        assert!(error.contains("resources.geometry-fields"), "{error}");
    }
}

#[test]
fn native_chain_document_precedes_open_and_yields_to_the_mounted_owner() {
    use exact_core_plan::NativeBand;
    let source = CHAIN.replace(
        "relationTop(chain, \"presenter\")",
        "relationTop(chain, \"root\")",
    );
    let plan = compile(&source);
    let mut sample = sample_at(402., 874.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    sample.safe_area = insets(13.);
    let view = NativeBand {
        frame: [0., 15., 402., 874.],
        insets: [13., 0., 0., 0.],
        available: 1,
        ..Default::default()
    };
    let mut document = [
        view,
        NativeBand {
            relation: 2,
            ..view
        },
        NativeBand {
            relation: 3,
            insets: [52., 0., 0., 0.],
            ..view
        },
        NativeBand {
            relation: 4,
            insets: [47., 0., 0., 0.],
            ..view
        },
    ];
    assert_eq!(
        engine.resize_placed_chain(sample, 0., &document),
        Verdict::Accepted
    );
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "answer"), "true 13");
    assert_eq!(node_text(&mut engine, &scene, "chain"), "15 -1 -2 -2 47 52");
    let pass = engine.viewport_layout_pass();
    document[2].insets[0] = 75.;
    assert_eq!(
        engine.resize_placed_chain(sample, 0., &document),
        Verdict::Accepted
    );
    assert_eq!(engine.viewport_layout_pass(), pass);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "chain"), "15 -1 -2 -2 47 75");
    assert_eq!(
        engine.resize_placed_chain(sample, 0., &document),
        Verdict::Idle
    );
    let mut bad = document;
    bad[2].frame[2] = f32::NAN;
    let wider = sample_at(450., 874.);
    assert_eq!(
        engine.resize_placed_chain(wider, 0., &bad),
        Verdict::AppRefused
    );
    assert_eq!(engine.viewport_sample().width, 402.);
    assert!(engine.take_revision().unwrap().is_none());
    let owner = mounted(&mut engine, &scene, "owner");
    let allocation = OwnerSample {
        width: 402.,
        height: 874.,
        cover: 1,
        safe_area: insets(27.),
    };
    let child = NativeBand {
        insets: [91., 0., 0., 0.],
        ..view
    };
    assert_eq!(
        engine.update_controller_chain(
            owner,
            allocation,
            None,
            [0.; 2],
            Default::default(),
            &[child]
        ),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "answer"), "true 91");
    let epoch = node_text(&mut engine, &scene, "epoch");
    document[2].insets[0] = 81.;
    assert_eq!(
        engine.resize_placed_chain(sample, 0., &document),
        Verdict::Accepted
    );
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(node_text(&mut engine, &scene, "epoch"), epoch);
    assert_eq!(engine.update_owner(owner, None), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "chain"), "15 -1 -2 -2 47 81");
    assert_eq!(
        engine.resize_placed_chain(sample, 0., &[]),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "answer"), "false -3");
}

#[test]
fn chrome_uses_the_nearest_mounted_controller_even_at_fixed_insets() {
    use exact_core_plan::NativeBand;
    let plan = compile(
        r#"
type Chrome = { verticalBarEdge: string?, sidebarAvailable: bool? }
type Box = { chrome: Chrome? }
type Edge = { verticalBarEdge: string? }
type EdgeBox = { chrome: Edge? }
type Sidebar = { sidebarAvailable: bool? }
type SidebarBox = { chrome: Sidebar? }
fn edge(b: Box) -> string = match b.chrome { case some(c) => match c.verticalBarEdge { case some(e) => e, case none => "unknown" }, case none => "absent" }
fn sidebar(b: Box) -> string = match b.chrome { case some(c) => match c.sidebarAvailable { case some(v) => (v ? "yes" : "no"), case none => "unknown" }, case none => "absent" }
routes nav
  home "/"
component App
  resource box = exactGeometry("target") as shape Box
  resource edgeOnly = exactGeometry("target") as shape EdgeBox
  resource sidebarOnly = exactGeometry("target") as shape SidebarBox
  view
    main width="100%" height="100%"
      for page in stack(nav) key=page.id
        column position="absolute" inset=0 testId="owner" navigationKey=`${page.id}`
          column id="target" height=12 width=20
          text edge(box) testId="answer"
          text sidebar(box) testId="sidebar"
          text (match edgeOnly.chrome { case some(_) => "yes", case none => "no" }) testId="edgeOnly"
          text (match sidebarOnly.chrome { case some(_) => "yes", case none => "no" }) testId="sidebarOnly"
"#,
    );
    let sample = sample_at(402., 874.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    let band = |vertical_bar_edge| NativeBand {
        available: 1,
        vertical_bar_edge,
        ..Default::default()
    };
    assert_eq!(
        engine.resize_placed_chain(sample, 0., &[band(2)]),
        Verdict::Accepted
    );
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "answer"), "leading");
    let owner = mounted(&mut engine, &scene, "owner");
    let allocation = OwnerSample {
        width: 402.,
        height: 874.,
        cover: 1,
        safe_area: insets(27.),
    };
    let chrome = |edge, sidebar_available| NativeBand {
        sidebar_available,
        ..band(edge)
    };
    for (edge, sidebar, expected, availability) in [
        (0, 0, "absent", "absent"),
        (0, 1, "unknown", "no"),
        (0, 2, "unknown", "yes"),
        (1, 0, "unspecified", "unknown"),
        (3, 2, "trailing", "yes"),
        (2, 0, "leading", "unknown"),
    ] {
        let pass = engine.viewport_layout_pass();
        assert_eq!(
            engine.update_controller_chain(
                owner,
                allocation,
                None,
                [0.; 2],
                Default::default(),
                &[chrome(edge, sidebar)]
            ),
            Verdict::Accepted
        );
        if edge != 0 || sidebar != 0 {
            assert_eq!(engine.viewport_layout_pass(), pass);
        }
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "answer"), expected);
        assert_eq!(node_text(&mut engine, &scene, "sidebar"), availability);
        for (id, code) in [("edgeOnly", edge), ("sidebarOnly", sidebar)] {
            assert_eq!(
                node_text(&mut engine, &scene, id),
                if code == 0 { "no" } else { "yes" }
            );
        }
        assert_eq!(
            engine.update_controller_chain(
                owner,
                allocation,
                None,
                [0.; 2],
                Default::default(),
                &[chrome(edge, sidebar)]
            ),
            Verdict::Idle
        );
    }
    for invalid in [
        vec![band(4)],
        vec![chrome(0, 3)],
        vec![band(0), chrome(0, 1)],
        vec![NativeBand {
            available: 0,
            ..chrome(0, 2)
        }],
        vec![band(0), band(1)],
        vec![NativeBand {
            available: 0,
            ..band(2)
        }],
    ] {
        assert_eq!(
            engine.resize_placed_chain(sample, 0., &invalid),
            Verdict::AppRefused
        );
    }
    assert_eq!(
        engine.resize_placed_chain(sample, 0., &[band(3)]),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "answer"), "leading");
    assert_eq!(engine.update_owner(owner, None), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "answer"), "trailing");
}

#[test]
fn mounted_view_distinguishes_readable_region_guide_and_controller_margins() {
    use exact_engine_api::LayoutRegions;
    let plan = compile(
        r#"
type Insets = { top: number, right: number, bottom: number, left: number }
type Regions = { layoutMargins: Insets?, readableContent: Insets?, readableContentCorners: Insets? }
type Guide = { readableContentGuide: Insets? }
type First = { observations: Regions? }
type Second = { observations: Guide? }
fn right(e: Insets?) -> number = match e { case some(i) => i.right, case none => -1 }
fn describe(b: First) -> string = match b.observations { case some(o) => `${right(o.layoutMargins)} ${right(o.readableContent)} ${right(o.readableContentCorners)}`, case none => "missing" }
fn guide(b: Second) -> string = match b.observations { case some(o) => match o.readableContentGuide { case some(i) => `${i.top} ${i.right} ${i.bottom} ${i.left}`, case none => "absent" }, case none => "missing" }
component App
  state visible = true
  action toggle
    visible = !visible
  resource card = exactGeometry("card") as shape First
  resource line = exactGeometry("card") as shape Second
  view
    column
      if visible
        column id="card" width=320 height=80 testId="mounted"
      text describe(card) testId="regions"
      text guide(line) testId="guide"
      button "Toggle" press=toggle testId="toggle"
"#,
    );
    let mut sample = sample_at(402., 874.);
    sample.regions = LayoutRegions::some([[0., 102., 0., 0.]; 5]);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.resize_with_sample(sample);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let id = mounted(&mut engine, &scene, "mounted");
    let mut cursor = 0;
    assert_eq!(engine.next_view_geometry(&mut cursor), Some((id, 3)));
    assert_eq!(engine.next_view_geometry(&mut cursor), None);
    let projected = node_text(&mut engine, &scene, "regions");
    assert_eq!(projected, "20 20 20");
    assert_eq!(node_text(&mut engine, &scene, "guide"), "absent");
    let mut actual = LayoutRegions::some([[8., 5., 5., 30.]; 5]);
    actual.edges[3][1] = 17.5;
    actual.edges[4][1] = 24.25;
    let guide = Some(SafeAreaInsets {
        top: 8.,
        right: 5.,
        bottom: 5.,
        left: 30.,
    });
    let rev = scene.header.revision;
    let stale = ContentOwnerId {
        generation: id.generation + 1,
        ..id
    };
    for (revision, target) in [(rev + 1, id), (rev, stale)] {
        assert_eq!(
            engine.update_view_geometry(revision, target, actual, guide),
            Verdict::StaleGeneration
        );
    }
    let mut bad = actual;
    bad.edges[3][1] = f32::NAN;
    assert_eq!(
        engine.update_view_geometry(rev, id, bad, guide),
        Verdict::AppRefused
    );
    for invalid in [-1., f32::INFINITY, f32::MAX] {
        assert_eq!(
            engine.update_view_geometry(rev, id, actual, Some(insets(invalid))),
            Verdict::AppRefused
        );
    }
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(
        engine.update_view_geometry(rev, id, actual, guide),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "regions"), "5 17.5 24.25");
    assert_eq!(node_text(&mut engine, &scene, "guide"), "8 5 5 30");
    let pass = engine.viewport_layout_pass();
    assert_eq!(
        engine.update_view_geometry(scene.header.revision, id, actual, guide),
        Verdict::Idle
    );
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(pass, engine.viewport_layout_pass());
    assert_eq!(
        engine.update_view_geometry(scene.header.revision, id, Default::default(), None),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "regions"), projected);
    assert_eq!(node_text(&mut engine, &scene, "guide"), "absent");
    assert_eq!(
        engine.update_view_geometry(scene.header.revision, id, actual, Some(insets(0.))),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "guide"), "0 0 0 0");
    for expected in ["missing", "absent"] {
        let node = node_id(&mut engine, "toggle");
        engine.post(exact_engine_api::Event::Press { node });
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "guide"), expected);
        assert_eq!(
            engine.update_view_geometry(scene.header.revision, id, actual, guide),
            Verdict::StaleGeneration
        );
    }
}

#[test]
fn controller_minimum_only_reaches_the_list_edges_left_exposed_by_the_bar() {
    let plan = compile(
        r#"
type Edges = { left: number, right: number }
type Observed = { systemMinimumLayoutMargins: Edges? }
type Box = { observations: Observed? }
fn edges(b: Box) -> string = match b.observations { case some(o) => match o.systemMinimumLayoutMargins { case some(m) => `${m.left} ${m.right}`, case none => "unmeasured" }, case none => "absent" }
routes nav
  home "/"
component App
  resource list = exactGeometry("list") as shape Box
  resource full = exactGeometry("full") as shape Box
  view
    main viewport-fit="cover" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 testId="owner"
          scroll id="list" position="absolute" left=0 right=84 height=553 testId="port"
          column id="full" position="absolute" inset=0
          text `${edges(list)} / ${edges(full)}` testId="insets"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(951., 669.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    let sample = OwnerSample {
        width: 951.,
        height: 669.,
        cover: 1,
        safe_area: SafeAreaInsets {
            right: 84.,
            ..Default::default()
        },
    };
    for (minimum, expected) in [
        ([20., 20.], "20 0 / 20 20"),
        ([0., 0.], "0 0 / 0 0"),
        ([20., 20.], "20 0 / 20 20"),
    ] {
        assert_eq!(
            engine.update_controller(owner, sample, None, minimum),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_frame(&mut engine, &scene, "port").2, 867.);
        assert_eq!(node_text(&mut engine, &scene, "insets"), expected);
        assert_eq!(
            engine.update_controller(owner, sample, None, minimum),
            Verdict::Idle
        );
        assert!(engine.take_revision().unwrap().is_none());
    }
}

#[test]
fn system_scheme_and_window_edges_commit_together() {
    let plan = compile(
        r#"type Sample = { prefersColorScheme: string, safeAreaTop: number, prefersReducedMotion: bool }
component App:
  resource vp = exactViewport() as shape Sample
  view:
    column height="var(--exact-window-content-safe-area-inset-top, 1px)" testId="content":
      text `${vp.prefersColorScheme}:${vp.safeAreaTop}:${vp.prefersReducedMotion}` testId="facts"
"#,
    );
    let mut sample = sample_at(951., 669.);
    let viewport = sample.viewport();
    let mut engine = CoreEngine::new(&plan, 1, host(viewport)).unwrap();
    sample.preferences = (1 << 17) | 1;
    sample.keyboard_height = 75.;
    sample.fold = duo_fold();
    assert_eq!(engine.resize_with_sample(sample), Verdict::Accepted);
    let mut window = WindowInsets {
        content: Some(insets(60.)),
        system_dark: Some(true),
        ..Default::default()
    };
    sample.safe_area = insets(12.);
    assert_eq!(
        engine.resize_with_window_insets(viewport, sample.safe_area, window),
        Verdict::Accepted
    );
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "facts"), "dark:12:true");
    sample.preferences |= 16;
    assert_eq!(engine.viewport_sample(), sample);
    window.system_dark = Some(false);
    let bad = WindowInsets {
        content: Some(insets(f32::NAN)),
        ..window
    };
    assert_eq!(
        engine.resize_with_window_insets(viewport, sample.safe_area, bad),
        Verdict::AppRefused
    );
    assert_eq!(engine.viewport_sample(), sample);
    for (dark, top, expected) in [
        (Some(false), 12., "light:12:true"),
        (Some(true), 19., "dark:19:true"),
        (None, 22., "dark:22:true"),
    ] {
        window.system_dark = dark;
        assert_eq!(
            engine.resize_with_window_insets(viewport, insets(top), window),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "facts"), expected);
        assert_eq!(node_frame(&mut engine, &scene, "content").3, 60.);
        assert_eq!(
            engine.resize_with_window_insets(viewport, insets(top), window),
            Verdict::Idle
        );
        assert!(engine.take_revision().unwrap().is_none());
    }
}
