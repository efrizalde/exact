//! Compare incremental publication with a whole projection and check cache invalidation.

use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::{
    Acknowledgement, Answered, Engine, Event, Metrics, Question, StyledPlatform, Verdict, Viewport,
};

struct FixedPlatform;

impl StyledPlatform for FixedPlatform {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let chars: usize = r.runs.iter().map(|run| run.text.chars().count()).sum();
        let width = (chars as f32 * 8.0).max(24.0);
        Metrics::new(width, 16.0, 12.0)
    }
}

fn host_inputs() -> HostInputs {
    HostInputs {
        viewport: Viewport {
            width: 1200.0,
            height: 800.0,
            font: 16.0,
        },
        platform: Box::new(FixedPlatform),
        column: exact_core_plan::StyleColumn::Web,
    }
}

fn ack_and_apply(engine: &mut CoreEngine, snap: &mut exact_scene::Snapshot) {
    if let Some(rev) = engine.take_revision().unwrap() {
        let ack = Acknowledgement::new(
            rev.header.session,
            rev.header.revision,
            rev.header.generation,
        );
        snap.apply(&rev)
            .expect("incremental revision applies cleanly");
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    }
}

fn find(engine: &mut impl Engine, test_id: &str) -> u32 {
    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: test_id.into(),
        })
        .unwrap()
    else {
        panic!("missing testId {test_id}");
    };
    node
}

fn press_test_id(engine: &mut impl Engine, test_id: &str) {
    let node = find(engine, test_id);
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
}

#[test]
fn structural_edits_and_stacking_match_whole_projection() {
    let source = r##"
component App:
  state rows = ["r1", "r2", "r3", "r4"]
  state headerAccent = true
  state elevatedKey = "r1"

  action appendRows:
    rows = ["r1", "r2", "r3", "r4", "r5", "r6"]

  action reorderAndTrim:
    headerAccent = false
    elevatedKey = "r3"
    rows = ["r5", "r3", "r7", "r1"]

  action pureSwapSameLen:
    rows = ["s1", "s2", "s3", "s4"]

  action pureDeleteAll:
    rows = []

  action restoreTwo:
    headerAccent = true
    elevatedKey = "f1"
    rows = ["f1", "f2"]

  view:
    column width=800 height=600 padding=12 gap=8:
      row position="relative" z-index=5 background-color=(headerAccent ? "#1e293b" : "transparent") border-width=(headerAccent ? 1 : 0) border-color="#38bdf8":
        button "Append" testId="append" press=appendRows
        button "Reorder" testId="reorder" press=reorderAndTrim
        button "Swap" testId="swap" press=pureSwapSameLen
        button "Clear" testId="clear" press=pureDeleteAll
        button "Restore" testId="restore" press=restoreTwo
      column gap=4 position="relative" z-index=2:
        for item in rows key=item:
          row padding=6 position="relative" z-index=(item == elevatedKey ? 10 : 0) background-color=(item == elevatedKey ? "#0f172a" : "transparent") border-width=(item == elevatedKey ? 1 : 0) border-color="#475569":
            text `Row ${item}`
"##;

    let plan = contract::compile(source).unwrap();
    let mut live = CoreEngine::new(plan, 1, host_inputs()).unwrap();
    let mut live_snap = exact_scene::Snapshot::default();
    live.open("/").unwrap();
    ack_and_apply(&mut live, &mut live_snap);

    for action_id in ["append", "reorder", "swap", "clear", "restore"] {
        press_test_id(&mut live, action_id);
        ack_and_apply(&mut live, &mut live_snap);
        assert_eq!(
            live_snap.tables(),
            live.project_tables().unwrap().unwrap(),
            "after {action_id}"
        );
    }
}

#[cfg(feature = "development")]
mod style_snapshot_parity {
    use super::*;
    use exact_core_engine::style_snapshot::{
        project_static_snapshot, project_static_snapshot_indexed, DevStyleSnapshot, PlanIndex,
    };
    use exact_kernel_style::{Dimension, StyleId};
    use std::rc::Rc;
    use std::sync::Arc;

    fn compare_views(left: &DevStyleSnapshot, right: &DevStyleSnapshot) {
        assert_eq!(left.roots(), right.roots());
        assert_eq!(left.active_regions(), right.active_regions());
        assert!(left.journal().eq(right.journal()));
        let views = left.view_sites_all();
        assert_eq!(views, right.view_sites_all());
        for (view, ..) in views {
            let a = left.view_node(view).unwrap();
            let b = right.view_node(view).unwrap();
            assert_eq!(a.children(), b.children());
            assert_eq!(a.props, b.props);
            assert_eq!(a.style, b.style);
            assert_eq!(left.view_tuple_at(view), right.view_tuple_at(view));
            for style in StyleId::ALL {
                assert_eq!(
                    left.view_row_token(view, style),
                    right.view_row_token(view, style)
                );
            }
        }
    }

    #[test]
    fn selection_uses_the_evaluators_derive_body() {
        use exact_plan::{asm::Asm, builder::PlanBuilder, DerivesId, Value};
        let plan = contract::compile(
            "component App:\n  derive gap = 4\n  view:\n    column padding=gap\n",
        )
        .unwrap();
        let snapshot = project_static_snapshot(&plan, &[]).unwrap();
        let mut program = PlanBuilder::from_plan(plan);
        let mut body = Asm::new();
        body.number(12.);
        let body = program.code(body);
        let gap = DerivesId(0);
        program.set_derive_body(gap, body);
        program.set_derive_unsettled(gap, None);
        let mut load = Asm::new();
        load.load_derive(gap);
        let code = program.code(load);
        let program = program.finish().unwrap();
        assert_eq!(
            snapshot
                .eval_at(snapshot.roots()[0], &program, code)
                .unwrap(),
            Value::Number(12.)
        );
    }

    #[test]
    fn a_static_row_template_uses_its_inherited_mode() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("app.forma"),
            "forma palette\n\naxes\n  tone = soft | hard\n\ntheme\n  space = 4px\n    when tone=hard: 12px\n",
        ).unwrap();
        let plan = contract::compile_path_source(
            &dir.path().join("app.contract"),
            r#"component App:
  view:
    column:
      for item in ["a", "b", "c"] key=item:
        column -exact-mode=(item == "b" ? "tone=hard" : "tone=soft"):
          row testId=item padding="space"
"#,
        )
        .unwrap();
        let snap = project_static_snapshot(&plan, &[]).unwrap();
        for (name, tuple, points) in [("a", 0, 4.), ("b", 1, 12.), ("c", 0, 4.)] {
            let view = snap.find_by_test_id(name).unwrap();
            assert_eq!(snap.view_tuple_at(view), tuple);
            assert_eq!(
                snap.view_node(view).unwrap().style.padding_left,
                Dimension::Points(points)
            );
        }
    }

    #[test]
    fn repeated_rows_keep_their_styles_tokens_and_live_node_numbers() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("app.forma"),
            "forma palette\n\ntheme\n  surface = light-dark(#f8fafc, #0f172a)\n  ink = light-dark(#0f172a, #f8fafc)\n",
        )
        .unwrap();
        let plan = contract::compile_path_source(
            &dir.path().join("app.contract"),
            r##"component App:
  state hovered = "b"
  state items = ["a", "b", "c"]

  action hoverFirst:
    hovered = "a"

  action swapItems:
    items = ["x", "y"]

  view:
    column width=600 height=400 background-color="surface" padding=12:
      row:
        button "Hover" testId="hover" press=hoverFirst
        button "Swap" testId="swap" press=swapItems
      column padding=8 background-color="surface":
        for item in items key=item:
          row testId=item padding=(item == hovered ? 12 : 4) padding-left=10 background-color=(item == hovered ? "surface" : "#112233") color="ink":
            Badge(label=item, active=(item == hovered))

component Badge(label: string, active: bool):
  view:
    row padding=6 background-color=(active ? "surface" : "transparent"):
      text label color="ink"
"##,
        )
        .unwrap();

        let plan = Arc::new(plan);

        let direct = project_static_snapshot(&plan, &[]).unwrap();
        let index = Rc::new(PlanIndex::new(Arc::clone(&plan)));
        let indexed_1 = project_static_snapshot_indexed(&index, "/", None, &[]).unwrap();
        compare_views(&direct, &indexed_1);
        let overrides = [("hovered", exact_plan::Value::str("a"))];
        let hovered = project_static_snapshot_indexed(&index, "/", None, &overrides).unwrap();
        compare_views(
            &direct,
            &project_static_snapshot_indexed(&index, "/", None, &[]).unwrap(),
        );

        let mut engine = CoreEngine::new((*plan).clone(), 1, host_inputs()).unwrap();
        let mut scene = exact_scene::Snapshot::default();
        engine.open("/").unwrap();
        for (action, items, active) in [
            (None, "abc", "b"),
            (Some("hover"), "abc", "a"),
            (Some("swap"), "xy", "a"),
        ] {
            if let Some(action) = action {
                press_test_id(&mut engine, action);
            }
            ack_and_apply(&mut engine, &mut scene);
            let snap = engine.style_snapshot().unwrap();
            assert!(std::ptr::eq(engine.plan(), snap.plan()), "copied the plan");
            assert!(snap.journal().next().is_none());
            for item in items.chars() {
                let name = item.to_string();
                let node = find(&mut engine, &name);
                let row = snap.node(node).expect("mounted row");
                assert_eq!(snap.map_back(row.id), node);
                assert_eq!(snap.find_by_test_id(&name), Some(node));
                assert!(scene.item(node).is_some());
                let top = if name == active { 12. } else { 4. };
                assert_eq!(row.style.padding_top, Dimension::Points(top));
                assert_eq!(row.style.padding_left, Dimension::Points(10.));
                if action == Some("hover") {
                    assert_eq!(row.style, hovered.view_node(row.id).unwrap().style);
                }
                let token = snap.row_token(node, StyleId::BackgroundColor);
                assert_eq!(
                    token.map(|(_, text)| text).as_deref(),
                    (name == active).then_some("surface")
                );
            }
        }
    }
}

#[cfg(all(exact_canvas_draw, feature = "canvas-draw"))]
mod drawing_parity {
    use super::*;
    use exact_core_engine::CoreDrawing;
    use exact_engine_api::{DrawList, DrawSession, Draws, Reply};

    #[track_caller]
    fn present(engine: &mut CoreDrawing) -> exact_engine_api::CanvasPublication {
        let frame = engine
            .take_canvas_revision()
            .unwrap()
            .expect("canvas revision");
        assert_eq!(
            engine.acknowledge_canvas(&frame.acknowledgement),
            Verdict::Accepted
        );
        frame
    }

    fn empty_draw_reply() -> Reply {
        Reply::Drawn(Ok(DrawList {
            lists: Vec::new(),
            wants_frame: false,
        }))
    }

    #[test]
    fn canvas_observations_skip_hover_and_track_style_arguments_mounts_and_scale() {
        let source = r#"
component App:
  state hovered = 0
  state chartValue = 10
  state showExtra = false

  derive doubled = chartValue * 2

  action hover:
    hovered = hovered + 1

  action bumpChart:
    chartValue = chartValue + 5

  action toggleExtra:
    showExtra = !showExtra

  view:
    column width=600 height=400:
      row:
        button "Hover" testId="hover" press=hover
        button "Chart" testId="chart" press=bumpChart
        button "Extra" testId="extra" press=toggleExtra
      text `hovered=${hovered}`
      canvas surface=spark(doubled) width=120 height=60 color-space="display-p3" color="light-dark(#112233, #445566)"
      if showExtra:
        canvas surface=extra(chartValue) width=80 height=40
"#;
        let plan = contract::compile(source).unwrap();
        let core = CoreEngine::new(plan, 1, host_inputs()).unwrap();
        let mut draw_session = DrawSession::new(1);
        let mut engine =
            CoreDrawing::new(core, draw_session.advance(), &["spark", "extra"], 1.0).unwrap();
        engine.open("/").unwrap();

        present(&mut engine);
        let draws1 = engine.take_draws().unwrap();
        assert_eq!(draws1.len(), 1);
        assert!(
            draws1[0].environment.p3,
            "display-p3 canvas must set p3=true"
        );
        assert_eq!(
            draws1[0].args,
            exact_plan::Value::list(vec![exact_plan::Value::Number(20.0)]).to_bytes()
        );
        assert_eq!(
            engine.deliver(&draws1[0].capability, empty_draw_reply()),
            Verdict::Accepted
        );
        present(&mut engine);

        #[cfg(debug_assertions)]
        let observations = engine.draw_counts()[1];
        // Moving the wrapper cannot change a canvas input.
        let mut moved = Box::new(engine);
        let engine = moved.as_mut();
        for _ in 0..10 {
            press_test_id(engine, "hover");
            assert!(present(engine).drawings.is_empty());
            assert!(engine.take_draws().unwrap().is_empty());
        }

        #[cfg(debug_assertions)]
        assert_eq!(
            engine.draw_counts()[1] - observations,
            0,
            "unrelated canvas observations"
        );

        assert_eq!(draws1[0].environment.current_color, Some([17, 34, 51, 255]));
        assert!(engine.set_platform_dark(true).unwrap());
        let themed = engine.take_draws().unwrap();
        assert_eq!(themed.len(), 1);
        assert_eq!(
            themed[0].environment.current_color,
            Some([68, 85, 102, 255])
        );
        press_test_id(engine, "chart");
        assert_eq!(
            engine.deliver(&themed[0].capability, empty_draw_reply()),
            Verdict::StaleGeneration
        );
        let draws2 = engine.take_draws().unwrap();
        assert_eq!(draws2.len(), 1);
        assert_eq!(
            draws2[0].args,
            exact_plan::Value::list(vec![exact_plan::Value::Number(30.0)]).to_bytes()
        );
        assert_eq!(
            engine.deliver(&draws2[0].capability, empty_draw_reply()),
            Verdict::Accepted
        );
        present(engine);

        press_test_id(engine, "extra");
        present(engine);
        let draws_extra = engine.take_draws().unwrap();
        assert_eq!(draws_extra.len(), 1);
        assert_eq!(draws_extra[0].surface, "extra");
        assert_eq!(
            draws_extra[0].args,
            exact_plan::Value::list(vec![exact_plan::Value::Number(15.0)]).to_bytes()
        );
        assert_eq!(
            engine.deliver(&draws_extra[0].capability, empty_draw_reply()),
            Verdict::Accepted
        );
        present(engine);

        // Backing scale change must reschedule both live canvases.
        engine.set_backing_scale(2.0).unwrap();
        let rescaled = engine.take_draws().unwrap();
        assert_eq!(rescaled.len(), 2);
        for d in rescaled {
            assert_eq!(
                engine.deliver(&d.capability, empty_draw_reply()),
                Verdict::Accepted
            );
        }
        present(engine);

        press_test_id(engine, "extra");
        present(engine);
        assert!(engine.take_draws().unwrap().is_empty());
        assert!(!engine.take_draw_retirements().is_empty());
    }

    #[cfg(exact_app_calls)]
    #[test]
    fn take_cancelled_settles_canvas_resource_and_wakes_draws() {
        use exact_engine_api::Calls;
        let source = "\
type Reading = {
  value: number,
}
component App
  state k = 1
  resource r = readData(k) as shape Reading else empty()
  action bump
    k = k + 1
  view
    column width=200 height=200
      button \"Bump\" press=bump testId=\"bump\"
      canvas surface=chart(r.value) width=120 height=80
";
        let plan = contract::compile(source).unwrap();
        let core = CoreEngine::new(
            plan,
            1,
            HostInputs {
                viewport: Viewport {
                    width: 200.0,
                    height: 200.0,
                    font: 16.0,
                },
                platform: Box::new(FixedPlatform),
                column: exact_core_plan::StyleColumn::Web,
            },
        )
        .unwrap();
        let mut session = DrawSession::new(1);
        let mut engine = CoreDrawing::new(core, session.advance(), &["chart"], 1.0).unwrap();
        engine.open("/").unwrap();
        let pub1 = present(&mut engine);
        let calls1 = engine.take_calls();
        assert_eq!(calls1.len(), 1);
        assert!(
            engine.take_draws().unwrap().is_empty(),
            "canvas must wait while resource `r` has an in-flight call"
        );

        press_test_id(&mut engine, "bump");
        let cancelled = engine.take_cancelled();
        assert_eq!(cancelled.len(), 1, "previous ticket must be cancelled");
        let calls2 = engine.take_calls();
        assert_eq!(calls2.len(), 1, "replacement call must be issued");
        assert!(
            engine.take_draws().unwrap().is_empty(),
            "canvas waits for the replacement call"
        );

        assert_eq!(
            engine.deliver(
                &calls2[0].capability,
                Reply::Called(Ok(exact_plan::Value::record(vec![
                    exact_plan::Value::Number(42.0)
                ])
                .to_bytes()))
            ),
            Verdict::Accepted
        );
        let draws = engine.take_draws().unwrap();
        assert_eq!(
            draws.len(),
            1,
            "cancelled ticket must not wedge Canvas draws once replacement settles"
        );
        assert_eq!(
            engine.deliver(&draws[0].capability, empty_draw_reply()),
            Verdict::Accepted
        );
        let pub_draw = engine
            .take_canvas_revision()
            .unwrap()
            .expect("drawing-only revision");
        assert!(engine.drawing_only());
        let identity = &pub_draw.drawings[0].identity;
        let mounted = pub1
            .scene
            .nodes
            .iter()
            .find(|n| n.node == identity.node)
            .unwrap();
        assert_eq!(identity.generation, mounted.generation);
        assert!(mounted.y > 0.);
        let content = pub_draw.drawings[0].content;
        assert_eq!((content.x, content.y), (0., 0.));
        assert_eq!(
            (content.width, content.height),
            (mounted.width, mounted.height)
        );
        assert_eq!(
            engine.refuse_canvas(&pub_draw.acknowledgement),
            Verdict::Accepted
        );
        press_test_id(&mut engine, "bump");
        let pub_whole = engine
            .take_canvas_revision()
            .unwrap()
            .expect("whole resync revision after refuse_canvas + core scene change");
        assert_eq!(
            pub_whole.scene.header.whole, 1,
            "refused drawing-only revision + core scene change must publish a whole revision"
        );
        assert_eq!(
            engine.acknowledge_canvas(&pub_whole.acknowledgement),
            Verdict::Accepted
        );
    }
}
