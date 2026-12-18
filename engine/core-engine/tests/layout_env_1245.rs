//! LLP 1245.000 Slices S1–S3 integration tests on `CoreEngine`:
//! - Ported behavioral assertions from `kernel/tests/it/env.rs` and `kernel/tests/it/regions.rs`
//!   (safe-area insets, 5 layout regions with safe-area fallback & reset, fractional viewport
//!   segments, undefined segments, `f64` cancellation & `2^25` clamping, non-finite & malformed
//!   grid refusals).
//! - Live `exactViewport()` posture, segment counts, segment rects, safe-area insets, and
//!   keyboard height updated atomically in lockstep with `env(...)` layout.
//! - Canonical `ViewportFold` driving `route_splits` (zero-width separating crease agreement,
//!   horizontal/tabletop fold non-splitting).
//! - W1 transactional rollback across `LayoutEnv`, `exactViewport()`, and split columns on
//!   `Verdict::CommitRefused`.

use exact_core_engine::CoreEngine;
use exact_engine_api::{
    Acknowledgement, Answered, ContentOwnerId, Engine, EnvViewport, LayoutRegions, OwnerSample,
    Question, SafeAreaInsets, SegmentRect, Verdict, Viewport, ViewportFold, ViewportSample,
};
use exact_plan::Plan;
use exact_scene::{Snapshot, Text};

fn host(viewport: Viewport) -> exact_core_engine::HostInputs {
    struct Grid;
    impl exact_engine_api::StyledPlatform for Grid {
        fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> exact_engine_api::Metrics {
            let width = match r.width {
                exact_scene::text::AxisOffer::Definite(w) => w,
                exact_scene::text::AxisOffer::MinContent => 0.,
                exact_scene::text::AxisOffer::MaxContent => f32::INFINITY,
            };
            let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
            let size = r.runs[0].style.font_size;
            let advance = size / 2.;
            let wrap = ((width / advance).floor() as usize).max(1);
            let (mut widest, mut lines) = (0, 0);
            for line in text.split('\n') {
                let n = line.chars().count();
                widest = widest.max(n.min(wrap));
                lines += n.max(1).div_ceil(wrap);
            }
            exact_engine_api::Metrics::new(
                (advance * widest as f32).min(width),
                size * lines as f32,
                size - size / 4.,
            )
        }
    }
    exact_core_engine::HostInputs {
        viewport,
        platform: Box::new(Grid),
        column: exact_kernel_style::style::metrics::Column::Web,
    }
}

fn compile(src: &str) -> Plan {
    Plan::decode(&contract::compile(src).expect("compiles").encode()).expect("decodes")
}

fn sync_snapshot(engine: &mut CoreEngine, scene: &mut Snapshot) {
    if let Some(rev) = engine.take_revision().expect("take revision") {
        let ack = Acknowledgement::new(
            rev.header.session,
            rev.header.revision,
            rev.header.generation,
        );
        scene.apply(&rev).expect("apply revision");
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    }
}

fn node_id(engine: &mut CoreEngine, test_id: &str) -> u32 {
    let Answered::Node(Some(id)) = engine
        .sync(Question::Find {
            test_id: test_id.into(),
        })
        .expect("find")
    else {
        panic!("node `{test_id}` not found");
    };
    id
}

fn node_frame(engine: &mut CoreEngine, scene: &Snapshot, test_id: &str) -> (f32, f32, f32, f32) {
    let id = node_id(engine, test_id);
    let n = scene
        .item(id)
        .unwrap_or_else(|| panic!("node `{test_id}` ({id}) missing from snapshot"))
        .node;
    (n.x, n.y, n.width, n.height)
}

fn node_text(engine: &mut CoreEngine, scene: &Snapshot, test_id: &str) -> String {
    let id = node_id(engine, test_id);
    scene
        .row::<Text>(id)
        .unwrap_or_else(|| panic!("text row for `{test_id}` missing"))
        .1
        .to_string()
}

fn sample_at(width: f32, height: f32) -> ViewportSample {
    ViewportSample::from_viewport(Viewport {
        width,
        height,
        font: 16.0,
    })
}

fn duo_fold() -> ViewportFold {
    ViewportFold {
        posture: 1,
        cols: 2,
        rows: 1,
        separating: true,
        hinge_x: 455.5,
        hinge_w: 40.0,
        hinge_y: 0.0,
        hinge_h: 0.0,
        segment_count: 2,
        segments: [
            SegmentRect::new(0.0, 0.0, 455.5, 669.0),
            SegmentRect::new(495.5, 0.0, 455.5, 669.0),
            SegmentRect::default(),
            SegmentRect::default(),
        ],
    }
}

/// Distinct per-region, per-edge insets (`10 * region + edge + 1`), matching `kernel/tests/it/regions.rs`.
fn reported_regions() -> [[f32; 4]; 5] {
    std::array::from_fn(|r| std::array::from_fn(|e| (10 * r + e + 1) as f32))
}

#[test]
fn env_safe_area_insets_relayout_readers_ignore_noop_and_refuse_non_finite() {
    let src = r#"
component App
  view
    view testId="root" width="100%" height="100%" box-sizing="border-box" padding-top="env(safe-area-inset-top)" padding-bottom="calc(env(safe-area-inset-bottom) + 12px)"
      view testId="child" height=40
"#;
    let plan = compile(src);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390.0, 844.0).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);

    // Zero until the host sets insets.
    assert_eq!(
        node_frame(&mut engine, &scene, "child"),
        (0.0, 0.0, 390.0, 40.0)
    );

    // Exercise the `EnvViewport` trait boundary directly as well.
    let mut s = sample_at(390.0, 844.0);
    s.safe_area = SafeAreaInsets {
        top: 62.0,
        right: 0.0,
        bottom: 34.0,
        left: 0.0,
    };
    assert_eq!(
        EnvViewport::resize_with_sample(&mut engine, s),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_frame(&mut engine, &scene, "child"),
        (0.0, 62.0, 390.0, 40.0)
    );

    // Identical sample again: no work (`Verdict::Idle`).
    assert_eq!(engine.resize_with_sample(s), Verdict::Idle);
    assert!(engine.take_revision().unwrap().is_none());

    // Non-finite inset is refused fail-closed, keeping prior sample untouched.
    let mut bad = s;
    bad.safe_area.top = f32::NAN;
    assert_eq!(engine.resize_with_sample(bad), Verdict::AppRefused);
    assert_eq!(engine.viewport_sample(), s);

    // Rotation: new viewport + landscape insets.
    let mut rotated = sample_at(844.0, 390.0);
    rotated.safe_area = SafeAreaInsets {
        top: 0.0,
        right: 62.0,
        bottom: 21.0,
        left: 62.0,
    };
    assert_eq!(engine.resize_with_sample(rotated), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_frame(&mut engine, &scene, "child"),
        (0.0, 0.0, 844.0, 40.0)
    );
}

#[test]
fn a_tree_without_env_lengths_returns_idle_and_retains_the_environment() {
    let src = r#"
component App
  view
    view testId="root" padding-top=8
      view testId="child" height=20
"#;
    let plan = compile(src);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390.0, 844.0).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);

    let mut s = sample_at(390.0, 844.0);
    s.safe_area.top = 62.0;
    s.safe_area.bottom = 34.0;
    assert_eq!(engine.resize_with_sample(s), Verdict::Idle);
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(engine.viewport_sample().safe_area.top, 62.0);
}

#[test]
fn regions_fall_back_to_safe_area_update_independently_reset_and_refuse_non_finite() {
    let src = r#"
component App
  view
    view testId="root" width="100%" height="100%" box-sizing="border-box" padding-left="env(-exact-layout-margins-inset-left)" padding-top="env(-exact-safe-area-corners-inset-top)" padding-right="calc(env(-exact-readable-content-inset-right) + 2px)" padding-bottom="max(16px, env(-exact-layout-margins-corners-inset-bottom))"
      view testId="fill" height="100%"
"#;
    let plan = compile(src);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(951.0, 669.0).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);

    // No host regions: each region resolves against safe_area (0 until set).
    assert_eq!(
        node_frame(&mut engine, &scene, "fill"),
        (0.0, 0.0, 951.0 - 2.0, 669.0 - 16.0)
    );

    // Safe area alone drives all region fallbacks.
    let mut s = sample_at(951.0, 669.0);
    s.safe_area = SafeAreaInsets {
        top: 5.0,
        right: 6.0,
        bottom: 30.0,
        left: 8.0,
    };
    assert_eq!(engine.resize_with_sample(s), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_frame(&mut engine, &scene, "fill"),
        (8.0, 5.0, 951.0 - 8.0 - 8.0, 669.0 - 5.0 - 30.0)
    );

    // Explicit host regions override safe_area independently:
    // margins left = 14, safe-area corners top = 1, readable right = 32 (+2 = 34),
    // margins corners bottom = 23 (under max(16px, 23)).
    let mut with_regions = s;
    with_regions.regions = LayoutRegions::some(reported_regions());
    assert_eq!(engine.resize_with_sample(with_regions), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_frame(&mut engine, &scene, "fill"),
        (14.0, 1.0, 951.0 - 14.0 - 34.0, 669.0 - 1.0 - 23.0)
    );

    // Unchanged sample: Idle.
    assert_eq!(engine.resize_with_sample(with_regions), Verdict::Idle);

    // Non-finite region is refused without changing committed regions.
    let mut bad_edges = reported_regions();
    bad_edges[3][2] = f32::INFINITY;
    let mut bad = with_regions;
    bad.regions = LayoutRegions::some(bad_edges);
    assert_eq!(engine.resize_with_sample(bad), Verdict::AppRefused);
    assert_eq!(engine.viewport_sample().regions, with_regions.regions);

    // Resetting regions back to `LayoutRegions::none()` restores safe_area fallback (not zeros).
    assert_eq!(engine.resize_with_sample(s), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_frame(&mut engine, &scene, "fill"),
        (8.0, 5.0, 951.0 - 8.0 - 8.0, 669.0 - 5.0 - 30.0)
    );
}

#[path = "viewport/preferences.rs"]
mod preferences;

#[test]
fn page_projects_the_platform_alongside_viewport_display_mode() {
    let plan = compile(
        r#"
type Page = { platform: string }
type Viewport = { displayMode: string }
component App:
  resource page = exactPage() as shape Page
  resource viewport = exactViewport() as shape Viewport
  view:
    text `${page.platform}:${viewport.displayMode}` testId="facts"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390., 844.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let platform = std::env::consts::OS;
    let mode = if cfg!(target_os = "ios") {
        "standalone"
    } else {
        "browser"
    };
    assert_eq!(
        node_text(&mut engine, &scene, "facts"),
        format!("{platform}:{mode}")
    );
}

#[test]
fn segments_relayout_at_fixed_size_restore_on_flat_refuse_malformed_and_sync_exact_viewport() {
    let src = r#"
type Segment = {
  x: number,
  y: number,
  width: number,
  height: number,
}

type Viewport = {
  width: number,
  height: number,
  devicePosture: string,
  horizontalViewportSegments: number,
  verticalViewportSegments: number,
  safeAreaTop: number,
  safeAreaRight: number,
  safeAreaBottom: number,
  safeAreaLeft: number,
  keyboardHeight: number,
  segments: Segment[],
}

component App:
  resource vp = exactViewport() as shape Viewport
  view:
    view testId="root" width="100%" height="100%" position="relative":
      view testId="list" width="env(viewport-segment-width 0 0)" height=40
      view testId="detail"
        position="absolute"
        left="env(viewport-segment-left 1 0)"
        top="env(viewport-segment-top 1 0)"
        width="calc(env(viewport-segment-width 1 0) - 10px)"
        height=40
      view testId="plain" height=20
      text `${vp.devicePosture}:${vp.horizontalViewportSegments}x${vp.verticalViewportSegments}:${vp.segments.length}:${vp.safeAreaTop}:${vp.keyboardHeight}` testId="facts"
"#;
    let plan = compile(src);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(951.0, 669.0).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);

    // Initially 1x1 continuous: segments resolve to initial values (auto).
    assert_eq!(
        node_frame(&mut engine, &scene, "list"),
        (0.0, 0.0, 951.0, 40.0)
    );
    assert_eq!(
        node_frame(&mut engine, &scene, "detail"),
        (0.0, 40.0, 0.0, 40.0)
    );
    assert_eq!(
        node_frame(&mut engine, &scene, "plain"),
        (0.0, 40.0, 951.0, 20.0)
    );
    assert_eq!(
        node_text(&mut engine, &scene, "facts"),
        "continuous:1x1:0:0:0"
    );

    // Fixed-size 951x669 Duo fold with fractional 455.5pt segments + safe area + keyboard height:
    // both `env(viewport-segment-*)` and `exactViewport()` update in the exact same turn.
    let mut duo = sample_at(951.0, 669.0);
    duo.safe_area.top = 24.0;
    duo.keyboard_height = 291.0;
    duo.fold = duo_fold();
    let pass_before = engine.viewport_layout_pass();
    assert_eq!(engine.resize_with_sample(duo), Verdict::Accepted);
    assert_eq!(engine.viewport_layout_pass(), pass_before + 1);
    sync_snapshot(&mut engine, &mut scene);

    assert_eq!(
        node_frame(&mut engine, &scene, "list"),
        (0.0, 0.0, 455.5, 40.0),
        "list pane covers fractional left segment"
    );
    assert_eq!(
        node_frame(&mut engine, &scene, "detail"),
        (495.5, 0.0, 445.5, 40.0),
        "detail pane sits past the 40pt hinge band"
    );
    assert_eq!(
        node_frame(&mut engine, &scene, "plain"),
        (0.0, 40.0, 951.0, 20.0),
        "plain sibling untouched"
    );
    assert_eq!(
        node_text(&mut engine, &scene, "facts"),
        "folded:2x1:2:24:291"
    );

    // Identical Duo sample again -> Idle.
    assert_eq!(engine.resize_with_sample(duo), Verdict::Idle);

    // Malformed grids are refused fail-closed without mutating prior Duo state.
    let malformed = [
        ViewportFold {
            cols: 0,
            ..duo_fold()
        },
        ViewportFold {
            rows: 0,
            ..duo_fold()
        },
        ViewportFold {
            cols: 2,
            rows: 1,
            segment_count: 0,
            ..duo_fold()
        },
        ViewportFold {
            cols: 1,
            rows: 1,
            segment_count: 1,
            segments: [
                SegmentRect::new(0.0, 0.0, 1.0, 1.0),
                SegmentRect::default(),
                SegmentRect::default(),
                SegmentRect::default(),
            ],
            ..ViewportFold::continuous()
        },
        ViewportFold {
            segments: [
                SegmentRect::new(0.0, 0.0, f32::NAN, 1.0),
                SegmentRect::new(495.5, 0.0, 455.5, 669.0),
                SegmentRect::default(),
                SegmentRect::default(),
            ],
            ..duo_fold()
        },
    ];
    for bad_fold in malformed {
        let mut bad = duo;
        bad.fold = bad_fold;
        assert_eq!(
            engine.resize_with_sample(bad),
            Verdict::AppRefused,
            "malformed fold {bad_fold:?} must be refused"
        );
        assert_eq!(engine.viewport_fold(), duo_fold());
    }

    // Return to flat 1x1 continuous -> initial values and continuous posture restore.
    let flat = sample_at(951.0, 669.0);
    assert_eq!(engine.resize_with_sample(flat), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_frame(&mut engine, &scene, "list"),
        (0.0, 0.0, 951.0, 40.0)
    );
    assert_eq!(
        node_frame(&mut engine, &scene, "detail"),
        (0.0, 40.0, 0.0, 40.0)
    );
    assert_eq!(
        node_text(&mut engine, &scene, "facts"),
        "continuous:1x1:0:0:0"
    );
}

#[test]
fn segments_corpus_fixture_renders_two_panes_and_bottom_right_corner_marker() {
    let plan = compile(include_str!("../../../contract/corpus/segments.contract"));
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(951.0, 669.0).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "fact-posture"), "continuous");
    assert_eq!(node_text(&mut engine, &scene, "fact-h"), "1");
    assert_eq!(node_text(&mut engine, &scene, "fact-v"), "1");

    let mut duo = sample_at(951.0, 669.0);
    duo.fold = duo_fold();
    assert_eq!(engine.resize_with_sample(duo), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);

    assert_eq!(node_text(&mut engine, &scene, "fact-posture"), "folded");
    assert_eq!(node_text(&mut engine, &scene, "fact-h"), "2");
    assert_eq!(node_text(&mut engine, &scene, "fact-v"), "1");
    assert_eq!(
        node_frame(&mut engine, &scene, "pane-list"),
        (0.0, 0.0, 455.5, 669.0)
    );
    assert_eq!(
        node_frame(&mut engine, &scene, "pane-detail"),
        (495.5, 0.0, 455.5, 669.0)
    );
    // Corner marker: left = right(0,0) - 4 = 451.5, top = bottom(0,0) - 4 = 665.0
    assert_eq!(
        node_frame(&mut engine, &scene, "corner"),
        (451.5, 665.0, 8.0, 8.0)
    );
}

#[test]
fn env_math_preserves_f64_cancellation_and_2_to_25_clamping() {
    use exact_core::layout_seam::{LayoutEnv, SegmentRect as CoreSeg, ViewportFold as CoreFold};
    use exact_core_layout::math::{eval_ops, CalcId, LengthValue};
    use exact_kernel_style::style::{Dimension, Edge, SegmentVar};

    // 1. Authored offset is not rounded to f32 environment precision before subtraction.
    let env = LayoutEnv {
        safe_area: [16_777_216.0, 0.0, 0.0, 0.0],
        ..Default::default()
    };
    let d = Dimension::parse_env("calc(env(safe-area-inset-top) - 16777217px)").unwrap();
    let mut ops = Vec::new();
    let root = exact_core_link::lower_dimension(&d, &mut ops).unwrap();
    let mut calcs = Vec::new();
    let val = eval_ops(&ops, root, &env, true, &mut |c| {
        let id = CalcId(calcs.len() as u32);
        calcs.push(c);
        id
    });
    assert_eq!(val, Some(LengthValue::Px(-1.0)));

    // 2. Compact inset sums clamp to +/- 2^25 px and cancel cleanly in f64.
    for (inset, offset, expected) in [
        (3e38_f32, 1e38_f32, 33_554_432.0_f32),
        (3e38_f32, -3e38_f32, 0.0_f32),
        (24.0_f32, -32.0_f32, -8.0_f32),
    ] {
        let env = LayoutEnv {
            safe_area: [inset, 0.0, 0.0, 0.0],
            ..Default::default()
        };
        let d = Dimension::Env(Edge::Top, offset);
        ops.clear();
        let root = exact_core_link::lower_dimension(&d, &mut ops).unwrap();
        let v = eval_ops(&ops, root, &env, true, &mut |_| CalcId(0));
        assert_eq!(v, Some(LengthValue::Px(expected)));
    }

    // 3. Segment right/bottom preserve f64 cancellation before narrowing to 2^25 px.
    for var in [SegmentVar::Right, SegmentVar::Bottom] {
        for (origin, size, offset, expected) in [
            (3e38_f32, 3e38_f32, -3e38_f32, 33_554_432.0_f32),
            (20.0_f32, 40.0_f32, -70.0_f32, -10.0_f32),
        ] {
            let env = LayoutEnv {
                fold: CoreFold {
                    posture: 1,
                    cols: 2,
                    rows: 1,
                    separating: true,
                    segment_count: 2,
                    segments: [
                        CoreSeg::new(origin, origin, size, size),
                        CoreSeg::default(),
                        CoreSeg::default(),
                        CoreSeg::default(),
                    ],
                    ..CoreFold::continuous()
                },
                ..Default::default()
            };
            let d = Dimension::Segment(var, 0, 0, offset);
            ops.clear();
            let root = exact_core_link::lower_dimension(&d, &mut ops).unwrap();
            assert_eq!(
                eval_ops(&ops, root, &env, true, &mut |_| CalcId(0)),
                Some(LengthValue::Px(expected))
            );
            // Undefined on 1x1 continuous -> None (initial value).
            assert_eq!(
                eval_ops(&ops, root, &LayoutEnv::default(), true, &mut |_| CalcId(0)),
                None
            );
        }
    }
}

#[test]
fn zero_width_separating_crease_and_horizontal_tabletop_fold_agree_with_route_splits() {
    let src = r##"
routes nav:
  inbox "/" split Inbox width=240 minWidth=600 empty=Empty:
    item "/item/:id: uint" Item
  notfound NotFound

type Viewport = {
  horizontalViewportSegments: number,
  verticalViewportSegments: number,
}

component App:
  resource vp = exactViewport() as shape Viewport
  view:
    main width="100%" height="100%":
      text `${vp.horizontalViewportSegments}x${vp.verticalViewportSegments}` testId="grid"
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
    let plan = compile(src);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(900.0, 680.0).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);

    // 1. Zero-width separating crease at x=450 (`hinge_w == 0.0`, `separating == true`):
    // splits columns into [0, 450) and [450, 900) rather than falling back to authored 240pt.
    let mut crease = sample_at(900.0, 680.0);
    crease.fold = ViewportFold {
        posture: 1,
        cols: 2,
        rows: 1,
        separating: true,
        hinge_x: 450.0,
        hinge_w: 0.0,
        hinge_y: 0.0,
        hinge_h: 0.0,
        segment_count: 2,
        segments: [
            SegmentRect::new(0.0, 0.0, 450.0, 680.0),
            SegmentRect::new(450.0, 0.0, 450.0, 680.0),
            SegmentRect::default(),
            SegmentRect::default(),
        ],
    };
    assert_eq!(engine.resize_with_sample(crease), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    let rects = engine.column_rects();
    assert_eq!(rects.len(), 2);
    assert_eq!((rects[0].x_px, rects[0].width_px), (0, 450));
    assert_eq!((rects[1].x_px, rects[1].width_px), (450, 450));
    assert_eq!(node_text(&mut engine, &scene, "grid"), "2x1");

    // 2. Horizontal tabletop fold (`cols == 1, rows == 2, separating == true`) at 520pt (< minWidth=600):
    // must NOT trigger vertical split columns, while `exactViewport()` reports `1x2`.
    let mut tabletop = sample_at(520.0, 680.0);
    tabletop.fold = ViewportFold {
        posture: 1,
        cols: 1,
        rows: 2,
        separating: true,
        hinge_x: 0.0,
        hinge_w: 0.0,
        hinge_y: 320.0,
        hinge_h: 40.0,
        segment_count: 2,
        segments: [
            SegmentRect::new(0.0, 0.0, 520.0, 320.0),
            SegmentRect::new(0.0, 360.0, 520.0, 320.0),
            SegmentRect::default(),
            SegmentRect::default(),
        ],
    };
    assert_eq!(engine.resize_with_sample(tabletop), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    let tabletop_rects = engine.column_rects();
    assert_eq!(
        tabletop_rects.len(),
        1,
        "horizontal/tabletop fold must not split vertical columns below minWidth"
    );
    assert_eq!(
        (tabletop_rects[0].x_px, tabletop_rects[0].width_px),
        (0, 520)
    );
    assert_eq!(node_text(&mut engine, &scene, "grid"), "1x2");
}

/// W1 transactional rollback test: when a `resize_with_sample` turn is refused by layout overflow
/// (`Verdict::CommitRefused`), `LayoutEnv`, `exactViewport()`, `viewport_sample()`,
/// `viewport_fold()`, `column_rects()`, and laid-out frames ALL roll back to the prior committed
/// state atomically.
#[test]
fn refused_resize_with_sample_rolls_back_env_viewport_and_split_columns_atomically() {
    let src = r##"
routes nav:
  inbox "/" split Inbox width=240 minWidth=600 empty=Empty:
    item "/item/:id: uint" Item
  notfound NotFound

type Viewport = {
  width: number,
  devicePosture: string,
  horizontalViewportSegments: number,
  safeAreaTop: number,
  keyboardHeight: number,
}

component App:
  resource vp = exactViewport() as shape Viewport
  view:
    main width="100%" height="100%":
      view testId="padded" padding-top="env(-exact-layout-margins-inset-top)" width="env(viewport-segment-width 0 0)" height=40:
        view testId="inner" height="calc(1rem + 3px)"
      text `${vp.devicePosture}:${vp.horizontalViewportSegments}:${vp.safeAreaTop}:${vp.keyboardHeight}` testId="facts"
      text "abcdefghijkl" font-size=3000000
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
    let plan = compile(src);
    let wide = Viewport {
        width: 25_000_000.0,
        height: 800.0,
        font: 16.0,
    };
    let mut engine = CoreEngine::new(&plan, 1, host(wide)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);

    // Commit a rich initial sample with regions, keyboard, safe area, and 2x1 fold.
    let mut committed = ViewportSample::from_viewport(wide);
    committed.safe_area.top = 44.0;
    committed.keyboard_height = 260.0;
    committed.preferences = 17;
    committed.regions = LayoutRegions::some(reported_regions());
    committed.fold = ViewportFold {
        posture: 1,
        cols: 2,
        rows: 1,
        separating: true,
        hinge_x: 12_000_000.0,
        hinge_w: 1_000_000.0,
        hinge_y: 0.0,
        hinge_h: 0.0,
        segment_count: 2,
        segments: [
            SegmentRect::new(0.0, 0.0, 12_000_000.0, 800.0),
            SegmentRect::new(13_000_000.0, 0.0, 12_000_000.0, 800.0),
            SegmentRect::default(),
            SegmentRect::default(),
        ],
    };
    assert_eq!(engine.resize_with_sample(committed), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    let committed_rects = engine.column_rects();
    let committed_inner = node_frame(&mut engine, &scene, "inner");
    let committed_facts = node_text(&mut engine, &scene, "facts");
    assert_eq!(committed_facts, "folded:2:44:260");
    assert_eq!(committed_inner.1, 11.0, "layout margins top = 11");
    assert_eq!(
        (committed_rects[0].width_px, committed_rects[1].x_px),
        (12_000_000, 13_000_000)
    );

    // Now issue a sample that overflows layout (`width = 1.0`, forcing 12 lines of 3M pt text)
    // while simultaneously changing safe_area, regions, keyboard, and fold.
    let mut overflowing = sample_at(1.0, 800.0);
    overflowing.font = 31.;
    overflowing.safe_area.top = 99.0;
    overflowing.keyboard_height = 0.0;
    overflowing.regions = LayoutRegions::none();
    overflowing.fold = ViewportFold::continuous();
    assert_eq!(
        engine.resize_with_sample(overflowing),
        Verdict::CommitRefused
    );
    assert!(engine.take_revision().unwrap().is_none());

    // Every copy of viewport/env/fold/split state must remain at `committed`.
    assert_eq!(engine.viewport_sample(), committed);
    assert_eq!(engine.viewport_fold(), committed.fold);
    assert_eq!(engine.column_rects(), committed_rects);
    assert_eq!(engine.resize_with_sample(committed), Verdict::Idle);

    // Follow-up valid resize at a slightly narrower safe width must observe the rolled-back
    // `committed` state rather than any leaked values from the refused turn.
    let mut followup = committed;
    followup.width = 24_000_000.0;
    followup.fold.segments[1].width = 11_000_000.0;
    assert_eq!(engine.resize_with_sample(followup), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "facts"), "folded:2:44:260");
    let inner = node_frame(&mut engine, &scene, "inner");
    assert_eq!(inner.1, 11.0);
    assert_eq!(inner.3, 19., "refused body font leaked into box math");
}

#[test]
fn textarea_publishes_field_multiline_flag_while_input_clears_it_1245_s2() {
    let src = r#"
component App
  state single = "hello"
  state body = "line 1\nline 2"
  action onSingle(v: string)
    single = v
  action onBody(v: string)
    body = v
  view
    column width="100%" height="100%"
      input value=single input=onSingle aria-label="Title" testId="single"
      textarea value=body input=onBody aria-label="Body" testId="multi"
"#;
    let plan = compile(src);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390.0, 844.0).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);

    let find = |eng: &mut CoreEngine, id: &str| match eng
        .sync(Question::Find { test_id: id.into() })
        .unwrap()
    {
        Answered::Node(Some(n)) => n,
        other => panic!("missing {id}: {other:?}"),
    };
    let single = find(&mut engine, "single");
    let multi = find(&mut engine, "multi");

    let single_flags = scene.item(single).unwrap().node.flags;
    let multi_flags = scene.item(multi).unwrap().node.flags;
    assert_ne!(single_flags & exact_scene::flag::EDITABLE, 0);
    assert_eq!(
        single_flags & exact_scene::flag::FIELDMULTILINE,
        0,
        "single-line input must not set flag::FIELDMULTILINE"
    );
    assert_ne!(multi_flags & exact_scene::flag::EDITABLE, 0);
    assert_ne!(
        multi_flags & exact_scene::flag::FIELDMULTILINE,
        0,
        "textarea must set flag::FIELDMULTILINE"
    );
    // Multiline text value with embedded newline round-trips through Event::Text.
    assert_eq!(node_text(&mut engine, &scene, "multi"), "line 1\nline 2");
    assert_eq!(
        engine.post(exact_engine_api::Event::Text {
            node: multi,
            text: "a\nb\nc".into(),
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "multi"), "a\nb\nc");
    assert_ne!(
        scene.item(multi).unwrap().node.flags & exact_scene::flag::FIELDMULTILINE,
        0,
        "flag::FIELDMULTILINE must persist across incremental text updates"
    );
}

#[test]
fn image_edges_follow_inherited_direction_without_affecting_fit_or_loading() {
    let plan = compile(
        r#"
component App:
  view:
    column direction="rtl":
      image "https://example.com/hero.png" width=100 height=100 object-fit="cover" -exact-safe-area-extend="top start" decoding="sync"
      image "https://example.com/second.png" width=100 height=100 direction="ltr" -exact-safe-area-extend="start"
      image "https://example.com/other.png" width=100 height=100
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390.0, 844.0).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let (images, _) = engine.image_and_vector_rows().unwrap();
    assert_eq!(images.len(), 3);
    for (row, (fit, edges)) in images.iter().zip([(3, 3), (0, 8), (0, 0)]) {
        assert_eq!(
            (row.fit, row.extend, row.lazy),
            (fit, edges, false),
            "{row:?}"
        );
        #[cfg(exact_canvas_images)]
        assert_eq!(
            scene
                .row::<exact_scene::ImageStyle>(row.node)
                .map(|(style, _)| style.extend)
                .unwrap_or_default(),
            edges
        );
    }
}

#[test]
fn image_loading_lazy_projects_lazy_flag_while_eager_and_default_clear_it() {
    let src = r#"
component App:
  view:
    column width="100%" height="100%":
      image "https://example.com/lazy.png" alt="Lazy" width=100 height=100 loading="lazy"
      image "https://example.com/eager.png" alt="Eager" width=100 height=100 loading="eager"
      image "https://example.com/default.png" alt="Default" width=100 height=100
"#;
    let plan = compile(src);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390.0, 844.0).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);

    let (images, _) = engine.image_and_vector_rows().unwrap();
    assert_eq!(images.len(), 3, "expected 3 images: {images:?}");
    let by_src = |needle: &str| {
        images
            .iter()
            .find(|r| r.source.contains(needle))
            .unwrap_or_else(|| panic!("missing image {needle} in {images:?}"))
    };
    assert!(
        by_src("lazy.png").lazy,
        "loading=\"lazy\" must set ImageNodeRow::lazy"
    );
    assert!(
        !by_src("eager.png").lazy,
        "loading=\"eager\" must clear ImageNodeRow::lazy"
    );
    assert!(
        !by_src("default.png").lazy,
        "absent loading must clear ImageNodeRow::lazy"
    );
}

#[test]
fn duo_reading_body_tracks_the_strip_without_centering_the_opposite_margin() {
    // Compile the actual app styles without its native hatches or data sources.
    let app = include_str!("../../../apps/duo-lab/app.contract");
    let start = app.find("style ReadingBody:").unwrap();
    let end = start + app[start..].find("\nstyle ").unwrap();
    let offsets =
        &app[app.find("  derive gutter =").unwrap()..app.find("  action choose(").unwrap()];
    let plan = compile(&format!(
        r#"{}
component App:
  derive twoAcross = false
{offsets}
  view:
    column width="100%":
      column class=ReadingBody:
        view testId="line" width="100%" height=20
      column margin-left=paneLeft margin-right=paneRight padding-left=panePadLeft padding-right=panePadRight:
        row testId="header" padding-left=16 padding-right=16:
          view testId="note" width="100%" height=20
"#,
        &app[start..end]
    ));
    let mut sample = sample_at(466., 678.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    for (strip_left, strip_right, margin_left, margin_right, x) in
        [(0., 84., 20., 84., 20.), (84., 0., 84., 20., 100.)]
    {
        let mut edges = [[0.; 4]; 5];
        edges[0] = [0., strip_right, 0., strip_left];
        edges[2] = [0., margin_right, 0., margin_left];
        // Readable content centers the remaining width, losing the asymmetry.
        edges[4] = [0., 52., 0., 52.];
        sample.regions = LayoutRegions::some(edges);
        assert_eq!(engine.resize_with_sample(sample), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_frame(&mut engine, &scene, "line"), (x, 16., 346., 20.));
        let header = node_frame(&mut engine, &scene, "header");
        let note = node_frame(&mut engine, &scene, "note");
        assert_eq!((header.0 + note.0, note.2), (x, 346.));
    }
}

// Measured on the two orientations of the inner panel, iOS 27.1.
fn duo_poses() -> (ViewportSample, ViewportSample) {
    let mut book = sample_at(951., 669.);
    book.fold = duo_fold();
    let mut laptop = sample_at(669., 951.);
    laptop.fold = ViewportFold {
        posture: 1,
        cols: 1,
        rows: 2,
        separating: true,
        hinge_y: 455.5,
        hinge_h: 40.,
        segment_count: 2,
        segments: [
            SegmentRect::new(0., 0., 669., 455.5),
            SegmentRect::new(0., 495.5, 669., 455.5),
            SegmentRect::default(),
            SegmentRect::default(),
        ],
        ..ViewportFold::continuous()
    };
    book.safe_area = SafeAreaInsets {
        top: 0.,
        right: 84.,
        bottom: 34.,
        left: 0.,
    };
    laptop.safe_area = SafeAreaInsets {
        top: 82.,
        right: 0.,
        bottom: 34.,
        left: 0.,
    };
    let mut corners = [[0.; 4]; 5];
    corners[0] = [16., 84., 34., 16.];
    book.regions = LayoutRegions::some(corners);
    corners[0] = [82., 16., 34., 16.];
    laptop.regions = LayoutRegions::some(corners);
    (book, laptop)
}

#[test]
fn duo_panes_stay_in_their_segments_when_the_document_is_taller_than_the_screen() {
    let arrangement = include_str!("../../../apps/duo-lab/arrangement.contract");
    let pane = &arrangement[arrangement.find("component Pane:").unwrap()..];
    let plan = compile(&format!(
        r#"type Pose = {{
  horizontalViewportSegments: number,
  verticalViewportSegments: number,
}}

component App:
  resource viewport = exactViewport() as shape Pose
  derive across = viewport.horizontalViewportSegments == 2
  derive down = viewport.verticalViewportSegments == 2
  view:
    column width="100%" height="100%" position="relative":
      Pane(name="Workspace", prefix="first", anchored=true, leading=true, across=across, down=down)
      Pane(name="Activity", prefix="second", anchored=true, leading=false, across=across, down=down)

{pane}
"#
    ));
    let (book, laptop) = duo_poses();
    let mut engine = CoreEngine::new(&plan, 1, host(book.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let draft = node_id(&mut engine, "first-draft");
    let add = node_id(&mut engine, "second-increment");
    for event in [
        exact_engine_api::Event::Text {
            node: draft,
            text: "keep this".into(),
        },
        exact_engine_api::Event::Press { node: add },
    ] {
        assert_eq!(engine.post(event), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
    }
    for sample in [book, laptop, book] {
        assert_eq!(engine.resize_with_sample(sample), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_id(&mut engine, "first-draft"), draft);
        assert_eq!(node_text(&mut engine, &scene, "first-echo"), "keep this");
        assert_eq!(node_text(&mut engine, &scene, "second-count"), "1");
        assert_eq!(node_text(&mut engine, &scene, "first-count"), "0");
        assert_eq!(
            node_text(&mut engine, &scene, "second-row-40"),
            "Activity 40"
        );
        // The top edge of the lower pane meets the hinge, clear of the 82pt top bar.
        let first = node_frame(&mut engine, &scene, "first-draft");
        let second = node_frame(&mut engine, &scene, "second-draft");
        let top = if sample.fold.rows == 2 { 82. } else { 0. };
        assert_eq!(first.1 - second.1, top);
        for (id, rect) in ["first-pane", "second-pane"]
            .into_iter()
            .zip(sample.fold.segments)
        {
            assert_eq!(
                node_frame(&mut engine, &scene, id),
                (rect.x, rect.y, rect.width, rect.height),
                "{id}"
            );
        }
    }
}

fn mounted(engine: &mut CoreEngine, scene: &Snapshot, name: &str) -> ContentOwnerId {
    let node = node_id(engine, name);
    ContentOwnerId {
        node,
        generation: scene.item(node).unwrap().node.generation,
    }
}

fn visual_keyboard_fixture() -> (CoreEngine, Snapshot, ViewportSample) {
    let plan = compile(include_str!(
        "../../../contract/cli/tests/fixtures/duo-lab/fixtures/keyboard-visual.contract"
    ));
    let mut sample = sample_at(402., 874.);
    sample.safe_area = SafeAreaInsets {
        top: 62.,
        right: 0.,
        bottom: 34.,
        left: 0.,
    };
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert!(matches!(
        engine.resize_with_sample(sample),
        Verdict::Idle | Verdict::Accepted
    ));
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(engine.viewport_sample(), sample);
    let route = mounted(&mut engine, &scene, "route");
    let report = OwnerSample {
        width: sample.width,
        height: sample.height,
        safe_area: sample.safe_area,
        cover: 0,
    };
    assert_eq!(engine.update_owner(route, Some(report)), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(engine.update_owner(route, Some(report)), Verdict::Idle);
    assert!(engine.take_revision().unwrap().is_none());
    (engine, scene, sample)
}

#[test]
fn duo_visual_list_ends_above_the_home_indicator() {
    let (mut engine, scene, sample) = visual_keyboard_fixture();
    let list = node_frame(&mut engine, &scene, "list");
    let route = node_frame(&mut engine, &scene, "route");
    assert_eq!(route, (0., 62., 402., 778.));
    assert_eq!(
        route.1 + list.1 + list.3,
        sample.height - sample.safe_area.bottom
    );
    assert_eq!(node_frame(&mut engine, &scene, "root").3, 874.);
    let id = mounted(&mut engine, &scene, "route");
    assert_eq!(engine.update_owner(id, None), Verdict::Accepted);
    let mut scene = scene;
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_frame(&mut engine, &scene, "route"),
        (0., 0., 402., 874.)
    );
}

#[test]
fn duo_visual_keyboard_keeps_list_frame_and_draft_across_dismissal() {
    let (mut engine, mut scene, mut sample) = visual_keyboard_fixture();
    let list = node_frame(&mut engine, &scene, "list");
    let field = node_id(&mut engine, "field");
    assert_eq!(
        engine.post(exact_engine_api::Event::Text {
            node: field,
            text: "typed".into()
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert!(list.2 > 0. && list.3 > 0.);
    let scroller = node_id(&mut engine, "list");
    assert!(engine.scroll_terms(scene.header.revision, field).is_none());
    assert!(engine
        .scroll_terms(scene.header.revision + 1, scroller)
        .is_none());
    for height in [328., 0.] {
        sample.keyboard_height = height;
        let verdict = engine.resize_with_sample(sample);
        assert!(matches!(verdict, Verdict::Idle | Verdict::Accepted));
        assert_eq!(engine.viewport_sample(), sample);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_frame(&mut engine, &scene, "list"), list);
        let terms = engine
            .scroll_terms(scene.header.revision, scroller)
            .unwrap();
        assert_eq!(terms.reach.bottom, 34.);
        assert_eq!(terms.overlap.bottom, 0.);
        assert_eq!(terms.keyboard.bottom, height);
        assert_eq!(node_id(&mut engine, "field"), field);
        assert_eq!(node_text(&mut engine, &scene, "field"), "typed");
    }
}

#[test]
fn duo_fold_tab_keeps_the_selected_detail_through_close_and_reopen() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/duo-lab/app.contract");
    // Keep the real tab, actions and routes. Supply two items without the native data library.
    let src = include_str!("../../../apps/duo-lab/app.contract").replace(
        "resource items = items() as shape Item[]",
        r#"derive items = [Item(id=1, title="First", summary="One", body=["Body"]), Item(id=3, title="Choice", summary="Three", body=["Text"])]"#,
    );
    let plan = contract::compile_path_source(&path, &src).unwrap();
    let (book, laptop) = duo_poses();
    let mut flat = book;
    flat.fold = ViewportFold::continuous();
    let mut closed = sample_at(466., 678.);
    closed.safe_area = book.safe_area;
    let mut corners = [[0.; 4]; 5];
    corners[0] = [17.333334, 84., 34., 2.3333333];
    closed.regions = LayoutRegions::some(corners);
    let mut engine = CoreEngine::new(&plan, 1, host(flat.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let item = node_id(&mut engine, "item-3");
    assert_eq!(
        engine.post(exact_engine_api::Event::Press { node: item }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    for sample in [flat, book, closed, flat, laptop, flat] {
        assert_eq!(engine.resize_with_sample(sample), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        let list = node_frame(&mut engine, &scene, "pane-list");
        let detail = node_frame(&mut engine, &scene, "pane-detail");
        assert_eq!(node_text(&mut engine, &scene, "detail-title"), "Choice");
        let title = node_frame(&mut engine, &scene, "detail-title");
        let scroll = node_frame(&mut engine, &scene, "detail-scroll");
        assert_eq!(list.0, 0.);
        assert_eq!(list.1, 0.);
        if sample.width == 951. {
            let gap = sample.fold.hinge_w;
            assert_eq!(list.0 + list.2, 475.5 - gap / 2.);
            assert_eq!(detail.0, 475.5 + gap / 2.);
            assert_eq!(detail.0 + detail.2, 951.);
            assert_eq!(detail.0 + scroll.0 + title.0, 491.5 + gap / 2.);
        } else if sample.fold.rows == 2 {
            assert_eq!(list.3, 455.5);
            assert_eq!(detail.1, 495.5);
            assert_eq!(detail.1 + scroll.1 + title.1, 511.5);
        } else {
            assert_eq!(list.3, detail.1);
            assert_eq!(detail.2, 466.);
        }
    }
}

#[path = "layout_env_1245/text_size.rs"]
mod text_size;

#[path = "layout_env_1245/grouped.rs"]
mod grouped;
#[path = "layout_env_1245/local_regions.rs"]
mod local_regions;
#[path = "layout_env_1245/window.rs"]
mod window;

#[path = "layout_env_1245/owners.rs"]
mod owners;

#[test]
fn keyboard_geometry_only_on_root_main() {
    for root in ["column", "main:\n      column", "column:\n      main"] {
        let src = format!("component App:\n  action ping():\n    let x = 1\n  view:\n    {root} keyboardgeometrychange=ping\n");
        let error = contract::compile(&src).err().expect("invalid subscription");
        assert_eq!(error.id, "lower-keyboardgeometrychange-root", "{error}");
    }
}

#[test]
fn keyboard_geometry_follows_committed_overlap_only_at_rest() {
    let plan = compile(
        r#"type Viewport = { keyboardHeight: number }
component App:
  resource vp = exactViewport() as shape Viewport
  state seen = "start:"
  action rested(e: KeyboardGeometryEvent):
    seen = `${seen}${e.height}/${vp.keyboardHeight};`
  view:
    main keyboardgeometrychange=rested:
      text seen testId="seen"
"#,
    );
    let mut sample = sample_at(402., 874.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(engine.keyboard_settled(0.), Verdict::Idle);
    for bad in [-1., f32::NAN, f32::INFINITY] {
        assert_eq!(engine.keyboard_settled(bad), Verdict::AppRefused);
    }
    for height in [100., 291.] {
        sample.keyboard_height = height;
        engine.resize_placed(sample, height);
    }
    assert_eq!(engine.keyboard_settled(100.), Verdict::Idle);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "seen"), "start:");
    for height in [291., 336.5, 0.] {
        sample.keyboard_height = height;
        engine.resize_placed(sample, height);
        assert_eq!(engine.keyboard_settled(height), Verdict::Accepted);
        engine.resize_placed(sample, 0.);
        assert_eq!(engine.keyboard_settled(height), Verdict::Idle);
        sync_snapshot(&mut engine, &mut scene);
    }
    assert_eq!(
        node_text(&mut engine, &scene, "seen"),
        "start:291/291;336.5/336.5;0/0;"
    );
}

#[test]
fn keyboard_geometry_can_omit_event_and_cancel_dismissal() {
    let plan = compile(
        r#"component App:
  state count = 0
  action ping():
    count = count + 1
  view:
    main keyboardgeometrychange=ping:
      text `${count}` testId="count"
"#,
    );
    let mut sample = sample_at(402., 874.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    sample.keyboard_height = 291.;
    engine.resize_placed(sample, 0.);
    assert_eq!(engine.keyboard_settled(291.), Verdict::Accepted);
    for height in [100., 0., 291.] {
        sample.keyboard_height = height;
        engine.resize_placed(sample, 0.);
    }
    assert_eq!(engine.keyboard_settled(291.), Verdict::Idle);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "count"), "1");
}

#[test]
fn keyed_root_split_uses_the_route_projection_across_fold_changes() {
    let src = r#"
routes nav:
  home "/":
    item "/item"
component App:
  action follow(url: string):
    nav = push(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationSplit="split" testId="sidebar" position="absolute" inset=0:
            text "Library"
        if e.name == "item":
          column navigationKey=`${e.id}` testId="detail" position="absolute" inset=0:
            text "Item"
"#;
    let plan = compile(src);
    let bare = src.replace(r#" navigationSplit="split""#, "");
    let declared = bare.replace(r#"home "/":"#, r#"home "/" split:"#);
    assert_eq!(plan.encode(), compile(&declared).encode());
    assert!(compile(&bare).route_splits.is_empty());
    assert!(compile(&src.replace(r#""split""#, r#""none""#))
        .route_splits
        .is_empty());
    for bad in [
        src.replace("key=e.id", "key=e.name"),
        src.replace("`${e.id}` navigationSplit", "`${e.name}` navigationSplit"),
        src.replace(r#"e.name == "home""#, r#"e.name == "item""#),
        src.replace(r#" navigationBack="back""#, ""),
    ] {
        let error = contract::compile(&bad).unwrap_err();
        assert_eq!(error.id, "lower-attr-value", "{error}");
    }
    let leaf = src.replace("    item \"/item\"", "  item \"/item\"");
    assert_eq!(contract::compile(&leaf).unwrap_err().id, "route-split-leaf");
    let wide = sample_at(900., 680.);
    let mut engine = CoreEngine::new(&plan, 1, host(wide.viewport())).unwrap();
    engine.open("/item").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let sidebar = node_id(&mut engine, "sidebar");
    let detail = node_id(&mut engine, "detail");
    for (sample, widths) in [
        (wide, [320., 580.]),
        (sample_at(402., 874.), [402., 402.]),
        (duo_poses().0, [456., 455.]),
        (wide, [320., 580.]),
    ] {
        assert!(matches!(
            engine.resize_with_sample(sample),
            Verdict::Accepted | Verdict::Idle
        ));
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_id(&mut engine, "sidebar"), sidebar);
        assert_eq!(node_id(&mut engine, "detail"), detail);
        assert_eq!(node_frame(&mut engine, &scene, "sidebar").2, widths[0]);
        assert_eq!(node_frame(&mut engine, &scene, "detail").2, widths[1]);
    }
}

#[path = "layout_env_1245/inspector.rs"]
mod inspector;

#[path = "layout_env_1245/container_units.rs"]
mod container_units;

#[path = "layout_env_1245/captions.rs"]
mod captions;

#[test]
fn fixed_window_padding_refreshes_credit_without_changing_rows() {
    use exact_engine_api::InsetViewport;

    let plan = compile(
        r#"
component App
  view
    main viewport-fit="cover" width="100%" height="100%"
      scroll testId="port" width="100%" height="100%" box-sizing="border-box" padding-top="max(140px, env(safe-area-inset-top))" padding-bottom="max(90px, env(safe-area-inset-bottom))"
        column testId="marker" height=1600
"#,
    );
    let viewport = sample_at(402., 874.).viewport();
    let mut engine = CoreEngine::new(&plan, 1, host(viewport)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let port = node_id(&mut engine, "port");
    let revision = scene.header.revision;
    for (top, bottom) in [(62., 34.), (90., 51.), (74., 39.), (62., 34.), (0., 0.)] {
        let insets = SafeAreaInsets {
            top,
            bottom,
            ..Default::default()
        };
        assert_eq!(engine.resize_with_insets(viewport, insets), Verdict::Idle);
        assert!(engine.take_revision().unwrap().is_none());
        let current = engine.scroll_clearance(revision, port).unwrap();
        assert_eq!((current.padding.top, current.padding.bottom), (140., 90.));
        assert_eq!(current.credit, insets);
        assert_eq!(node_frame(&mut engine, &scene, "marker").1, 140.);
    }
}

#[path = "layout_env_1245/root_lengths.rs"]
mod root_lengths;

#[path = "layout_env_1245/scroll_resize.rs"]
mod scroll_resize;

#[cfg(exact_native)]
#[path = "layout_env_1245/field_keys.rs"]
mod field_keys;
