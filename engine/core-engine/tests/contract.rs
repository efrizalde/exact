use exact_engine_api::{Acknowledgement, Engine, Event, Verdict, Viewport};
use exact_plan::Plan;
use exact_scene::{Snapshot, Text};

const VIEWPORT: Viewport = Viewport {
    width: 320.,
    height: 640.,
    font: 16.,
};

/// A grid measurer: half the size per character, one size a line.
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

#[cfg(all(exact_native, exact_button_metrics))]
#[path = "contract/button_metrics.rs"]
mod button_metrics;

#[path = "contract/text.rs"]
mod text;

#[cfg(exact_native)]
#[path = "contract/textarea_selection.rs"]
mod textarea_selection;

/// Twelve characters of 3 million points, a size inside the range of a font size: one
/// line where the offer holds them, and twelve lines, 36 million points and past the
/// solvers' range, where it holds one.
const TALL: &str = "component App\n  view\n    text \"abcdefghijkl\" font-size=3000000\n";

fn sample(width: f32) -> Viewport {
    Viewport { width, ..VIEWPORT }
}

fn hello() -> Plan {
    contract::compile(include_str!("../../../apps/hello/app.contract")).unwrap()
}

fn received(engine: &mut impl Engine, scene: &mut Snapshot) -> Acknowledgement {
    let revision = engine.take_revision().unwrap().unwrap();
    scene.apply(&revision).unwrap();
    receipt(revision.header)
}

#[test]
fn plain_text_with_selection_and_outline_disabled_keeps_its_scene() {
    let render = |style: &str| {
        let source =
            format!("component App:\n  view:\n    text \"Hello\" testId=\"hello\" {style}\n");
        let plan = contract::compile(&source).unwrap();
        let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        received(&mut engine, &mut scene);
        assert_eq!(
            scene.row::<Text>(scene.tables().roots[0]).unwrap().1,
            "Hello"
        );
        scene
    };
    let bare = render("");
    for style in ["outline-style=\"none\"", "user-select=\"none\""] {
        assert_eq!(render(style).tables(), bare.tables(), "{style}");
    }
}

#[cfg(exact_native)]
#[test]
fn content_sized_textarea_publishes_the_editors_height_in_the_edit_revision() {
    let source = r#"component App:
  state draft = "A\nB"
  action edit(v: string):
    draft = v
  view:
    column align-items="flex-start":
      textarea aria-label="Composer" width="100%" font-size=16 min-height=20 max-height=58 value=draft input=edit placeholder="One\nTwo\nThree" field-sizing="content"
      text "After" font-size=16
"#;
    let plan = contract::compile(source).unwrap();
    let mut inputs = host(sample(80.));
    inputs.column = exact_core_plan::StyleColumn::Ios;
    let mut engine = exact_core_engine::CoreEngine::new(plan, 1, inputs).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    for (height, edit) in [
        (32., Some("x")),
        (20., Some("x\n")),
        (32., Some("")),
        (48., Some("one\ntwo\nthree\nfour")),
        (58., Some("abcdefghijklmnop")),
        (32., None),
    ] {
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let kids = &scene.item(scene.tables().roots[0]).unwrap().children;
        let field = kids[0];
        assert_eq!(scene.item(field).unwrap().node.height, height);
        assert_eq!(scene.item(kids[1]).unwrap().node.y, height);
        if let Some(text) = edit {
            assert_eq!(
                engine.post(Event::Text {
                    node: field,
                    text: text.into()
                }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
        }
    }
    assert_eq!(engine.resize(sample(f32::NAN)), Verdict::AppRefused);
    assert_eq!(engine.resize(sample(40.)), Verdict::Accepted);
    let ack = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    let kids = &scene.item(scene.tables().roots[0]).unwrap().children;
    assert_eq!(scene.item(kids[0]).unwrap().node.height, 58.);
    assert_eq!(scene.item(kids[1]).unwrap().node.y, 58.);
}

#[cfg(exact_native)]
#[test]
fn content_sizing_measures_a_saved_value_when_a_region_opens() {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("app.contract");
    std::fs::write(
        dir.path().join("app.forma"),
        "forma palette\n\ntheme\n  content = light-dark(#FFFFFF, #222222)\n",
    )
    .unwrap();
    std::fs::write(&entry, r#"component App:
  state visible = false
  state draft = "A\nB"
  action open:
    visible = true
  action edit(v: string):
    draft = v
  view:
    column align-items="flex-start" background-color="content":
      button "Open" press=open
      if visible:
        textarea aria-label="Composer" value=draft input=edit field-sizing="content" rows=1 width="100%" padding=0 font-size=16
"#).unwrap();
    let plan = contract::compile_path(&entry).unwrap();
    let mut inputs = host(sample(80.));
    inputs.column = exact_core_plan::StyleColumn::Ios;
    let mut engine = exact_core_engine::CoreEngine::new(plan, 1, inputs).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let ack = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    let root = scene.tables().roots[0];
    let node = scene.item(root).unwrap().children[0];
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    received(&mut engine, &mut scene);
    let field = scene.item(root).unwrap().children[1];
    assert_eq!(scene.item(field).unwrap().node.height, 32.);
}

#[cfg(exact_native)]
#[test]
fn content_sizing_refuses_fields_without_a_controlled_multiline_edit() {
    for declaration in [
        r#"textarea aria-label="Draft" field-sizing="content" value=draft change=edit"#,
        r#"textarea aria-label="Draft" field-sizing="content" input=edit"#,
        r#"textarea aria-label="Draft" field-sizing=mode value=draft input=edit"#,
        r#"input aria-label="Draft" field-sizing="content" value=draft input=edit"#,
    ] {
        let source = format!(
            r#"component App:
  state draft = ""
  state mode = "content"
  action edit(v: string):
    draft = v
  view:
    {declaration}
"#
        );
        let mut inputs = host(VIEWPORT);
        inputs.column = exact_core_plan::StyleColumn::Ios;
        let plan = contract::compile(&source).unwrap();
        let error = exact_core_engine::CoreEngine::new(plan, 1, inputs)
            .err()
            .expect(declaration);
        assert!(
            error.contains("value.style.field_sizing"),
            "{declaration}: {error}"
        );
    }
}

fn receipt(h: exact_scene::Header) -> Acknowledgement {
    Acknowledgement::new(h.session, h.revision, h.generation)
}

#[path = "contract/conditional_layout.rs"]
mod conditional_layout;

#[test]
fn host_acknowledges_the_taken_image_and_gets_the_suffix_afterward() {
    let plan = hello();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    let mut scene = Snapshot::default();
    engine.open("/").unwrap();
    let first = received(&mut engine, &mut scene);
    assert_eq!(engine.resize(sample(20.)), Verdict::Accepted);
    assert_eq!(engine.resize(sample(40.)), Verdict::Accepted);
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(2, first.revision, 1)),
        Verdict::WrongSession
    );
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(
            1,
            first.revision,
            first.generation + 1
        )),
        Verdict::StaleGeneration
    );
    assert_eq!(engine.acknowledge(first), Verdict::Accepted);
    assert_eq!(engine.acknowledge(first), Verdict::Accepted);
    let next = engine.take_revision().unwrap().unwrap();
    assert_eq!(next.header.base, first.revision);
    assert_eq!(next.header.whole, 0);
    scene.apply(&next).unwrap();
    assert_eq!(engine.acknowledge(receipt(next.header)), Verdict::Accepted);
    assert_eq!(engine.acknowledge(first), Verdict::OutOfOrder);
    assert_eq!(engine.refuse(first), Verdict::OutOfOrder);
    assert!(engine.take_revision().unwrap().is_none());

    let mut cold = exact_core_engine::CoreEngine::new(&plan, 1, host(sample(40.))).unwrap();
    cold.open("/").unwrap();
    let mut fresh = Snapshot::default();
    received(&mut cold, &mut fresh);
    assert_eq!(scene.tables(), fresh.tables());
}

#[test]
fn host_refusal_after_a_later_turn_keeps_the_latest_committed_reader() {
    let plan = hello();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let first = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(first), Verdict::Accepted);
    assert_eq!(engine.resize(sample(20.)), Verdict::Accepted);
    let refused = receipt(engine.take_revision().unwrap().unwrap().header);
    assert_eq!(engine.resize(sample(32.)), Verdict::Accepted);
    assert_eq!(engine.resize(sample(f32::NAN)), Verdict::AppRefused);
    assert_eq!(engine.refuse(refused), Verdict::Accepted);
    assert_eq!(engine.acknowledge(first), Verdict::OutOfOrder);
    assert_eq!(engine.refuse(refused), Verdict::OutOfOrder);
    assert_eq!(engine.resize(sample(40.)), Verdict::Accepted);
    let whole = engine.take_revision().unwrap().unwrap();
    assert_eq!(whole.header.whole, 1);
    assert!(whole.header.revision > refused.revision);
    assert_eq!(engine.acknowledge(refused), Verdict::OutOfOrder);
    scene.apply(&whole).unwrap();
    assert_eq!(engine.acknowledge(receipt(whole.header)), Verdict::Accepted);
    assert!(engine.take_revision().unwrap().is_none());

    let mut cold = exact_core_engine::CoreEngine::new(&plan, 1, host(sample(40.))).unwrap();
    cold.open("/").unwrap();
    let mut fresh = Snapshot::default();
    received(&mut cold, &mut fresh);
    assert_eq!(scene.tables(), fresh.tables());
}

#[test]
fn display_prefix_suffix_distinguishes_both_ends_of_the_same_string() {
    check_display_swap(
        include_str!("../../core-plan/tests/fixtures/display-prefix-suffix.contract"),
        &[24., 0.],
        &[0., 36.],
    );
}

#[test]
fn display_includes_distinguishes_substrings_from_list_members() {
    check_display_swap(
        include_str!("../../core-plan/tests/fixtures/display-includes.contract"),
        &[24., 0.],
        &[0., 36.],
    );
}

#[test]
fn display_index_of_uses_the_first_utf16_offset_or_list_position() {
    check_display_swap(
        include_str!("../../core-plan/tests/fixtures/display-index-of.contract"),
        &[24., 0.],
        &[0., 36.],
    );
}

fn check_display_swap(source: &str, initial: &[f32], alternate: &[f32]) {
    let plan = contract::compile(source).unwrap();
    check_display_plan([&plan, &plan], initial, alternate);
}

fn check_display_plan(designs: [&Plan; 2], initial: &[f32], alternate: &[f32]) {
    let mut engine = exact_core_engine::CoreEngine::new(designs[0], 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut check = |engine: &mut exact_core_engine::CoreEngine, heights: &[f32]| {
        let ack = received(engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        let (&button, panels) = root.children.split_last().unwrap();
        assert_eq!(panels.len(), heights.len());
        for (&panel, &height) in panels.iter().zip(heights) {
            assert_eq!(scene.item(panel).unwrap().node.height, height);
        }
        assert_eq!(
            scene.item(button).unwrap().node.y,
            heights.iter().sum::<f32>()
        );
        root.children.clone()
    };
    let children = check(&mut engine, initial);
    let node = *children.last().unwrap();
    for (heights, _design) in [(alternate, designs[1]), (initial, designs[0])] {
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(check(&mut engine, heights), children);
        #[cfg(feature = "development")]
        {
            engine.replace_design_plan(&_design.encode()).unwrap();
            assert_eq!(check(&mut engine, heights), children);
        }
    }
}

#[test]
fn host_cold_route_refusal_keeps_the_session_unopened() {
    let source = "routes nav\n  tab home \"/\"\n    post \"/p/:id\"\n\ncomponent App\n  view\n    text \"home\"\n";
    let plan = contract::compile(source).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    assert_eq!(
        engine.open("/missing").unwrap_err().reason,
        exact_location::Reason::UnknownRoute
    );
    assert_eq!(engine.url(), "");
    assert!(engine.take_revision().unwrap().is_none());
    assert!(engine.turns(0).is_empty());

    assert_eq!(engine.open("/p/7").unwrap(), "/p/7");
    let mut scene = Snapshot::default();
    let shown = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    assert_eq!(
        scene
            .entries()
            .iter()
            .map(|(_, url)| url.as_str())
            .collect::<Vec<_>>(),
        ["/", "/p/7"]
    );
    assert!(engine.open("/missing").is_err());
    assert_eq!(engine.url(), "/p/7");
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(engine.open("/").unwrap(), "/");
    let update = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(update), Verdict::Accepted);
    assert_eq!(scene.entries().last().unwrap().1, "/");
    assert!(engine.take_revision().unwrap().is_none());
}

#[test]
fn host_bounded_input_drains_in_order_without_effects() {
    use exact_engine_api::{Answered, Deadlines, Question};
    let plan = hello();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    for step in 0..16 {
        assert_eq!(
            engine.post(Event::Clock {
                by_ms: Some(f64::from(step))
            }),
            Verdict::Queued
        );
    }
    assert_eq!(engine.post(Event::Back), Verdict::QueueFull);
    assert_eq!(
        engine.sync(Question::Find {
            test_id: "missing".into()
        }),
        Ok(Answered::Node(None))
    );
    let turns = engine.turns(1);
    assert_eq!(turns.len(), 16);
    for (step, turn) in turns.into_iter().enumerate() {
        assert_eq!(turn.index, step as u64 + 1);
        assert_eq!(
            turn.cause,
            exact_engine_api::Cause::Event(Event::Clock {
                by_ms: Some(step as f64)
            })
        );
        assert_eq!(turn.verdict, Verdict::Accepted);
    }
    assert_eq!(engine.run(), Verdict::Idle);
    assert_eq!(engine.deadline(), None);
    assert_eq!(engine.armed_deadline(), None);
    assert!(engine.take_work().is_empty());
    assert!(engine.take_cancelled().is_empty());
}

#[cfg(all(exact_canvas_draw, feature = "canvas-draw"))]
#[path = "contract/canvas_display.rs"]
mod canvas_display;

#[path = "contract/display_guards.rs"]
mod display_guards;

#[test]
fn host_resize_aborts_layout_overflow_and_retries_from_the_committed_viewport() {
    let plan = contract::compile(TALL).unwrap();
    let wide = sample(25_000_000.);
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(wide)).unwrap();
    engine.open("/").unwrap();

    let mut held = Snapshot::default();
    let first = received(&mut engine, &mut held);
    assert_eq!(engine.acknowledge(first), Verdict::Accepted);
    assert_eq!(engine.resize(sample(1.)), Verdict::CommitRefused);
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(engine.resize(wide), Verdict::Accepted);
    assert!(engine.take_revision().unwrap().is_none());

    let next = sample(21_000_000.);
    assert_eq!(engine.resize(next), Verdict::Accepted);
    let shown = received(&mut engine, &mut held);
    assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    assert_eq!(engine.url(), "/");

    let mut cold = exact_core_engine::CoreEngine::new(&plan, 1, host(next)).unwrap();
    cold.open("/").unwrap();
    let mut expected = Snapshot::default();
    received(&mut cold, &mut expected);
    assert_eq!(held.tables(), expected.tables());
}

#[test]
fn host_selected_session_uses_its_generated_bodies_and_rejects_a_foreign_plan() {
    let plan = contract::compile(include_str!(
        "../../core-link/tests/fixtures/state.contract"
    ))
    .unwrap();
    let mut selected = exact_core_engine::CoreEngine::selected(
        &plan,
        1,
        host(VIEWPORT),
        include!("../../core-link/tests/fixtures/body.expr"),
    )
    .unwrap();
    let mut dynamic = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    selected.open("/").unwrap();
    dynamic.open("/").unwrap();
    let mut a = Snapshot::default();
    let mut b = Snapshot::default();
    received(&mut selected, &mut a);
    received(&mut dynamic, &mut b);
    assert_eq!(a.tables(), b.tables());
    assert_eq!(selected.turns(0), dynamic.turns(0));

    let plan =
        contract::compile("component App\n  state n = 7\n  view\n    text n.toString()\n").unwrap();
    let refusal = exact_core_engine::CoreEngine::selected(
        &plan,
        1,
        host(VIEWPORT),
        include!("../../core-link/tests/fixtures/body.expr"),
    )
    .err()
    .unwrap();
    assert!(refusal.contains("evaluator.body-unlinked"), "{refusal}");
}

#[path = "contract/eager_lists.rs"]
mod eager_lists;

fn find(engine: &mut exact_core_engine::CoreEngine, id: &str) -> Option<u32> {
    use exact_engine_api::{Answered, Question};
    let Answered::Node(node) = engine.sync(Question::Find { test_id: id.into() }).unwrap() else {
        panic!("expected a node lookup");
    };
    node
}

#[test]
fn window_padding_keeps_only_the_rows_around_each_scroll_position() {
    use exact_core_engine::CoreEngine;
    use exact_engine_api::{Cause, ScrollMotion};

    let source = include_str!("../../core-plan/tests/fixtures/window-padding.contract");
    let rows = include_str!("../../core-plan/tests/fixtures/window-row-padding.contract");
    let plans =
        [source, &rows.replace(r#""0%""#, r#""0px""#), rows].map(|s| contract::compile(s).unwrap());
    for (plan, origin) in plans.iter().flat_map(|p| [(p, true), (p, false)]) {
        let mut engine = if origin {
            CoreEngine::new_origin(plan, 1, host(VIEWPORT), false)
        } else {
            CoreEngine::new(plan, 1, host(VIEWPORT))
        }
        .unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let node = find(&mut engine, "list").unwrap();
        assert!(find(&mut engine, "row-0").is_some());
        assert_eq!(find(&mut engine, "row-79"), None);
        for (motion, offset, mounted, absent) in [
            (ScrollMotion::Offset(600.), 600., "row-15", "row-79"),
            (ScrollMotion::End, 3000., "row-79", "row-15"),
        ] {
            assert_eq!(
                engine.post(Event::Scroll {
                    node,
                    motion,
                    position: None
                }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            let ack = received(&mut engine, &mut scene);
            assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
            let row = &scene
                .item(find(&mut engine, mounted).unwrap())
                .unwrap()
                .node;
            assert_eq!((row.x, row.width, row.height), (0., VIEWPORT.width, 40.));
            assert_eq!(find(&mut engine, absent), None);
            let Cause::Event(Event::Scroll {
                position: Some(pos),
                ..
            }) = engine.turns(0).last().unwrap().cause
            else {
                panic!("missing scroll position");
            };
            assert_eq!((pos.offset, pos.maximum), (offset, 3000.));
            if offset == 600. {
                let (lo, hi) = engine.scroll_quiet_interval(node).unwrap();
                assert!(lo.is_finite() && lo < offset && offset < hi && hi.is_finite());
            }
        }
    }

    let mixed = source.replace(r#"padding-right="0%""#, r#"padding-right="1%""#);
    let plan = contract::compile(&mixed).unwrap();
    let mut eager = CoreEngine::new_origin(&plan, 1, host(VIEWPORT), false).unwrap();
    eager.open("/").unwrap();
    assert!(find(&mut eager, "row-79").is_some());
}

#[path = "contract/eager_keyed.rs"]
mod eager_keyed;

#[test]
fn a_receipt_another_construction_issued_is_refused() {
    let plan = hello();
    let mut first = exact_core_engine::CoreEngine::new(&plan, 7, host(VIEWPORT)).unwrap();
    let mut second = exact_core_engine::CoreEngine::new(&plan, 7, host(VIEWPORT)).unwrap();
    let (mut a, mut b) = (Snapshot::default(), Snapshot::default());
    first.open("/").unwrap();
    second.open("/").unwrap();
    let from_first = received(&mut first, &mut a);
    let from_second = received(&mut second, &mut b);
    assert_eq!(from_first.session, from_second.session);
    assert_eq!(from_first.revision, from_second.revision);
    assert_ne!(from_first.generation, from_second.generation);
    assert_eq!(second.acknowledge(from_first), Verdict::StaleGeneration);
    assert_eq!(second.refuse(from_first), Verdict::StaleGeneration);
    assert_eq!(second.acknowledge(from_second), Verdict::Accepted);
    assert_eq!(first.acknowledge(from_first), Verdict::Accepted);
}

#[path = "contract/scroll_overflow.rs"]
mod scroll_overflow;

#[path = "contract/bound_display.rs"]
mod bound_display;

#[path = "contract/back_guards.rs"]
mod back_guards;

#[test]
fn a_refused_resize_runs_the_input_queued_before_it() {
    let plan = hello();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let before = engine.turns(0).len();
    assert_eq!(
        engine.post(exact_engine_api::Event::Clock { by_ms: Some(5.) }),
        Verdict::Queued
    );
    assert_eq!(engine.resize(sample(f32::NAN)), Verdict::AppRefused);
    assert_eq!(engine.turns(0).len(), before + 1, "the queued clock ran");
    assert_eq!(engine.run(), Verdict::Idle);
}

#[test]
fn recovery_right_after_a_refusal_presents_the_turn_committed_during_the_flight() {
    let plan = hello();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let first = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(first), Verdict::Accepted);
    assert_eq!(engine.resize(sample(20.)), Verdict::Accepted);
    let refused = receipt(engine.take_revision().unwrap().unwrap().header);
    assert_eq!(engine.resize(sample(32.)), Verdict::Accepted);
    assert_eq!(engine.refuse(refused), Verdict::Accepted);
    let whole = engine.take_revision().unwrap().unwrap();
    assert_eq!(whole.header.whole, 1);
    let mut recovered = Snapshot::default();
    recovered.apply(&whole).unwrap();
    let root = recovered.tables().roots[0];
    assert_eq!(recovered.item(root).unwrap().node.width, 32.);
}

#[test]
fn centered_caption_matches_a_centered_button_in_both_directions() {
    use exact_kernel_style::style::metrics::Column;
    use exact_scene::{flag, TextStyle};

    for direction in ["rtl", "ltr"] {
        let plan = |alignment: &str| {
            contract::compile(&format!(
                r#"component App:
  state saved = false
  action save:
    saved = true
  view:
    view direction="{direction}":
      button press=save{alignment}:
        text (saved ? "Saved" : "Save") text-align="center"
"#
            ))
            .unwrap()
        };
        let explicit = plan(r#" text-align="center""#);
        let inherited = plan("");
        for column in [
            Column::Web,
            Column::Ios,
            Column::Mac,
            Column::Neutral,
            Column::Material,
            Column::Terminal,
        ] {
            let show = |plan: &Plan| {
                let mut inputs = host(VIEWPORT);
                inputs.column = column;
                let mut engine = exact_core_engine::CoreEngine::new(plan, 1, inputs).unwrap();
                engine.open("/").unwrap();
                let mut scene = Snapshot::default();
                ["Save", "Saved"].map(|label| {
                    let ack = received(&mut engine, &mut scene);
                    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
                    let root = scene.item(scene.tables().roots[0]).unwrap();
                    let button = scene.item(root.children[0]).unwrap();
                    let node = button.node.node;
                    let caption = button.children[0];
                    assert_eq!(scene.name(node).as_deref(), Some(label));
                    assert_eq!(scene.row::<TextStyle>(caption).unwrap().0.alignment, 2);
                    let flags = scene.item(caption).unwrap().node.flags;
                    assert_eq!(flags & flag::LAYOUTRTL != 0, direction == "rtl");
                    if label == "Save" {
                        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                        assert_eq!(engine.run(), Verdict::Accepted);
                    }
                    (
                        button.node.x,
                        button.node.y,
                        button.node.width,
                        button.node.height,
                    )
                })
            };
            assert_eq!(show(&explicit), show(&inherited), "{column:?} {direction}");
        }
    }
}

/// The host's body font is the root's size; a change restyles what inherits it. A named
/// text style opens at the size its row gives at the host's body.
#[test]
fn the_hosts_body_font_sizes_hello_and_a_change_restyles_it() {
    let at = |font| Viewport { font, ..VIEWPORT };
    let height = |scene: &Snapshot| scene.item(scene.tables().roots[0]).unwrap().node.height;
    let plan = hello();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(at(17.))).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let first = received(&mut engine, &mut scene);
    assert_eq!(height(&scene), 17.);
    assert_eq!(engine.acknowledge(first), Verdict::Accepted);
    assert_eq!(engine.resize(at(20.)), Verdict::Accepted);
    let second = received(&mut engine, &mut scene);
    assert_eq!(height(&scene), 20.);
    assert_eq!(engine.acknowledge(second), Verdict::Accepted);
    assert_eq!(engine.resize(at(f32::NAN)), Verdict::AppRefused);
    let named = Plan::decode(&contract::compile(&titled("")).unwrap().encode()).unwrap();
    let mut opened = exact_core_engine::CoreEngine::new(&named, 1, host(at(17.))).unwrap();
    assert_eq!(opened.open("/").unwrap(), "/");
    let mut scene = Snapshot::default();
    received(&mut opened, &mut scene);
    assert_eq!(font(&scene, "x"), 28.);
}

#[test]
fn root_font_command_can_pin_the_current_size_from_a_key() {
    let plan = contract::compile(
        r#"component App:
  action pin(k: string):
    setRootFontSize(16)
  view:
    column keydown=pin:
      text "Sample"
"#,
    )
    .unwrap();
    let mut engine: exact_core_engine::CoreEngine = exact_core_engine::CoreEngine::open_terminal(
        plan,
        1,
        host(VIEWPORT).platform,
        VIEWPORT,
        exact_core_link::terminal(),
    )
    .unwrap();
    engine.open("/").unwrap();
    assert!(engine.dispatch_terminal_key(None, None, "p").unwrap());
    assert!(!engine.dispatch_terminal_key(None, None, "p").unwrap());
    assert!(engine.drain_terminal_commands().is_empty());
}

#[test]
fn root_font_command_resizes_inherited_text_and_relative_lengths_in_one_revision() {
    use exact_engine_api::{Answered, Question, ViewportSample};
    let plan = contract::compile(
        r#"component App:
  action larger:
    setRootFontSize("135%")
  action overflow:
    setRootFontSize(3000000)
  view:
    column:
      text "abcdefghijkl"
      column font-size=10:
        text "Fixed" width="2rem"
        text "Computed" width="calc(2rem + 3px)"
      button "Larger" testId="larger" press=larger
      button "Overflow" testId="overflow" press=overflow
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let check = |engine: &mut exact_core_engine::CoreEngine, scene: &mut Snapshot, body: f32| {
        let ack = received(engine, scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        assert_eq!(font(scene, "abcdefghijkl"), body);
        assert_eq!(font(scene, "Fixed"), 10.);
        let computed = text_row(scene, "Computed");
        assert!((computed.width - 2. * body - 3.).abs() < 1. / 64.);
        let row = text_row(scene, "Fixed");
        assert!(
            (row.width - 2. * body).abs() < 1. / 64.,
            "width {} for body {body}",
            row.width
        );
    };
    let press = |engine: &mut exact_core_engine::CoreEngine, id: &str| {
        let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find { test_id: id.into() })
        else {
            panic!("missing {id} button")
        };
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        engine.run()
    };
    check(&mut engine, &mut scene, 16.);
    assert_eq!(press(&mut engine, "larger"), Verdict::Accepted);
    check(&mut engine, &mut scene, 21.6);
    assert_eq!(press(&mut engine, "overflow"), Verdict::CommitRefused);
    assert!(engine.take_revision().unwrap().is_none());
    let next = ViewportSample::from_viewport(Viewport {
        font: 20.,
        ..VIEWPORT
    });
    assert_eq!(engine.resize_with_sample(next), Verdict::Accepted);
    check(&mut engine, &mut scene, 27.);
    assert_eq!(engine.resize_with_sample(next), Verdict::Idle);
    assert!(engine.take_revision().unwrap().is_none());
}

/// A plan whose text "x" is sized by the named style `-exact-title1`, alone or under the
/// `holder` lines. The kernel's row gives the style 27 points at the 16-point body and
/// 28 at 17: no other size of the plan is either.
fn titled(holder: &str) -> String {
    let indent = " ".repeat(4 + 2 * holder.lines().count());
    format!("component App\n  view\n{holder}{indent}text \"x\" font-size=\"-exact-title1\"\n")
}

fn text_row(scene: &Snapshot, text: &str) -> exact_scene::Node {
    let shows = |item: &&exact_scene::Item| {
        scene
            .row::<Text>(item.node.node)
            .is_some_and(|(_, shown)| shown == text)
    };
    let tables = scene.tables();
    tables.items.iter().find(shows).expect("the text").node
}

/// The size the scene holds for the text that reads `text`.
fn font(scene: &Snapshot, text: &str) -> f32 {
    let node = text_row(scene, text).node;
    scene
        .row::<exact_scene::Font>(node)
        .expect("its font")
        .0
        .size
}

/// A named style is a dependent of the session's body wherever it is mounted: a resize to
/// another body lays it out at the size the kernel's row gives there, at the root, below
/// a container, and below one that inherits nothing from the body because it declares
/// its own size. The sizes are the kernel's at every body: a row of the ramp, the line
/// between two, and the nearest row scaled off either end.
#[test]
fn a_named_style_follows_the_body_wherever_it_is_mounted() {
    use exact_kernel_style::style::relative::{text_style, text_style_size};
    let at = |font| Viewport { font, ..VIEWPORT };
    let title1 = text_style("-exact-title1").unwrap();
    assert_eq!(
        [16., 17., 18., 20., 53.].map(|body| text_style_size(title1, body)),
        [27., 28., 29., 31., 58.]
    );
    for holder in ["", "    column\n", "    column font-size=10\n"] {
        let source = titled(holder);
        let named = Plan::decode(&contract::compile(&source).unwrap().encode()).unwrap();
        let mut engine = exact_core_engine::CoreEngine::new(&named, 1, host(at(16.))).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        let first = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(first), Verdict::Accepted, "{source}");
        assert_eq!(font(&scene, "x"), 27., "{source}");
        for body in [17., 18., 20., 53., 106., 6.5, 17.515625, 16.] {
            assert_eq!(
                engine.resize(at(body)),
                Verdict::Accepted,
                "{source} at {body}"
            );
            assert_eq!(engine.resize_refusal(), None);
            let resized = received(&mut engine, &mut scene);
            assert_eq!(engine.acknowledge(resized), Verdict::Accepted, "{source}");
            let size = text_style_size(title1, body);
            assert_eq!(font(&scene, "x"), size, "{source} at {body}");
        }
    }
}

#[test]
fn window_start_matches_the_omitted_origin_on_open_and_scroll() {
    use exact_core_engine::CoreEngine;
    use exact_engine_api::{Cause, ScrollMotion};

    let explicit = include_str!("../../core-plan/tests/fixtures/window-start.contract");
    let default = explicit.replace(r#"scroll-start="start""#, "");
    for source in [explicit, &default] {
        let p = contract::compile(source).unwrap();
        for origin in [true, false] {
            let mut engine = if origin {
                CoreEngine::new_origin(&p, 1, host(VIEWPORT), false)
            } else {
                CoreEngine::new(&p, 1, host(VIEWPORT))
            }
            .unwrap();
            engine.open("/").unwrap();
            let mut scene = Snapshot::default();
            let ack = received(&mut engine, &mut scene);
            assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
            let node = find(&mut engine, "list").unwrap();
            assert!(find(&mut engine, "row-0").is_some());
            assert_eq!(find(&mut engine, "row-79"), None);
            for (motion, offset, present, absent) in [
                (ScrollMotion::By(600.), 600., "row-15", "row-79"),
                (ScrollMotion::End, 3000., "row-79", "row-0"),
                (ScrollMotion::Start, 0., "row-0", "row-79"),
            ] {
                assert_eq!(
                    engine.post(Event::Scroll {
                        node,
                        motion,
                        position: None
                    }),
                    Verdict::Queued
                );
                assert_eq!(engine.run(), Verdict::Accepted);
                let ack = received(&mut engine, &mut scene);
                assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
                let Cause::Event(Event::Scroll {
                    position: Some(pos),
                    ..
                }) = engine.turns(0).last().unwrap().cause
                else {
                    panic!("missing scroll position");
                };
                assert_eq!((pos.offset, pos.maximum), (offset, 3000.));
                assert!(scene.item(find(&mut engine, present).unwrap()).is_some());
                assert_eq!(find(&mut engine, absent), None);
            }
        }
    }

    let end = explicit.replace(r#"scroll-start="start""#, r#"scroll-start="end""#);
    let p = contract::compile(&end).unwrap();
    let mut eager = CoreEngine::new_origin(&p, 1, host(VIEWPORT), false).unwrap();
    eager.open("/").unwrap();
    assert!(find(&mut eager, "row-0").is_some());
    assert!(find(&mut eager, "row-79").is_some());
}

/// A host that forgets the turns it read keeps the newest, the count unchanged, and later
/// turns numbered on from it.
#[test]
fn forgotten_turns_are_dropped_and_the_newest_is_kept() {
    let plan = hello();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let clock = |e: &mut exact_core_engine::CoreEngine| {
        let tick = exact_engine_api::Event::Clock { by_ms: Some(5.) };
        assert_eq!(e.post(tick), Verdict::Queued);
        e.run();
    };
    clock(&mut engine);
    clock(&mut engine);
    let next = engine.next_turn_index();
    let indexes = |turns: Vec<exact_engine_api::Turn>| -> Vec<u64> {
        turns.iter().map(|t| t.index).collect()
    };
    assert!(next >= 2);
    engine.forget_turns(next);
    assert_eq!(engine.next_turn_index(), next);
    assert_eq!(indexes(engine.turns(0)), [next - 1]);
    clock(&mut engine);
    assert_eq!(indexes(engine.turns(next)), [next]);
    assert_eq!(engine.next_turn_index(), next + 1);
}

/// A named style that a region mounts takes its size at the body the session then has:
/// hidden at 16 points and shown again at 17, it is the 17-point row's, and a text beside
/// it that was mounted throughout is too.
#[test]
fn a_named_style_mounted_at_another_body_takes_its_size_there() {
    let at = |font| Viewport { font, ..VIEWPORT };
    let source = "component App\n  state shown = true\n  action flip\n    shown = !shown\n  view\n    column\n      button press=flip testId=\"flip\"\n        text \"Flip\"\n      text \"kept\" font-size=\"-exact-title2\"\n      if shown\n        text \"x\" font-size=\"-exact-title1\"\n";
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(at(16.))).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut shown = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    assert_eq!((font(&scene, "x"), font(&scene, "kept")), (27., 21.));
    let mut flip = |engine: &mut exact_core_engine::CoreEngine, scene: &mut Snapshot| {
        let root = scene.tables().roots[0];
        let button = scene.item(root).unwrap().children[0];
        let generation = scene.item(button).unwrap().node.generation;
        let press = Event::Shown {
            revision: shown.revision,
            generation,
            input: Box::new(Event::Press { node: button }),
        };
        assert_eq!(engine.post(press), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        shown = received(engine, scene);
        assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    };
    flip(&mut engine, &mut scene);
    assert_eq!(engine.resize(at(17.)), Verdict::Accepted);
    let resized = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(resized), Verdict::Accepted);
    assert_eq!(font(&scene, "kept"), 22.);
    flip(&mut engine, &mut scene);
    assert_eq!((font(&scene, "x"), font(&scene, "kept")), (28., 22.));
}

/// A resize a solver refuses is refused as a turn under the solver's name and with its
/// fix, and the revision in flight is kept and acknowledged as it was: the twelve lines
/// of `TALL` are past the solvers' range when the offer narrows to one point.
#[test]
fn a_resize_a_solver_refuses_names_its_refusal_and_keeps_the_revision_in_flight() {
    let plan = contract::compile(TALL).unwrap();
    let wide = sample(25_000_000.);
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(wide)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let in_flight = received(&mut engine, &mut scene);
    let shown = scene.tables();
    assert_eq!(engine.resize(sample(1.)), Verdict::CommitRefused);
    let refusal = engine.resize_refusal().expect("the resize's refusal");
    assert_eq!(
        (refusal.detail.as_str(), refusal.fix),
        (
            "layout.measured-leaf",
            "repair the plan or launch URL, or regenerate its evaluator links"
        )
    );
    assert_eq!(engine.acknowledge(in_flight), Verdict::Accepted);
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(scene.tables(), shown);
    assert_eq!(engine.resize(sample(21_000_000.)), Verdict::Accepted);
    assert_eq!(engine.resize_refusal(), None);
    let narrower = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(narrower), Verdict::Accepted);
}

#[test]
fn large_seek_clock_advance_is_bounded_and_refuses_invalid_targets() {
    use exact_engine_api::Deadlines;
    let source = "component App\n  state count = 0\n  action tick\n    count = count + 1\n  task pulse mount\n    every(10, tick)\n  view\n    text `${count}`\n";
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();

    // Non-finite, negative, and > MAX_CLOCK seeks must refuse cleanly without hanging or mutating.
    for bad in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -1.,
        exact_core_plan::MAX_CLOCK + 1.,
    ] {
        assert_eq!(
            engine.post(Event::Clock { by_ms: Some(bad) }),
            Verdict::Queued
        );
        assert_eq!(
            engine.run(),
            Verdict::AppRefused,
            "invalid clock delta {bad:?} must be refused"
        );
    }
    assert_eq!(engine.deadline().unwrap().at_ms, 10.);

    // A huge seek advance (`1e9` ms with `every(10, tick)` -> 1e8 fires) must stop at the
    // bounded commit budget rather than hanging across distinct timestamps.
    assert_eq!(
        engine.post(Event::Clock { by_ms: Some(1e9) }),
        Verdict::Queued
    );
    let verdict = engine.run();
    assert_eq!(
        verdict,
        Verdict::CommitRefused,
        "huge seek-clock advance must stop at the timer fire limit"
    );
    let fired = engine
        .turns(1)
        .iter()
        .filter(|t| t.verdict == Verdict::Accepted && !t.writes.is_empty())
        .count();
    assert_eq!(
        fired, 4096,
        "seek-clock advance must execute at most 4096 timer commits per call"
    );
    // The next timer remains resumable after the bounded chunk.
    assert_eq!(engine.deadline().unwrap().at_ms, 40_970.);
}

#[cfg(feature = "development")]
fn reindexed_grid(plan: &Plan) -> Plan {
    let mut edited = plan.clone();
    let id = |s| plan.strings.iter().position(|word| word == s).unwrap();
    let (a, b) = (id("40px 120px"), id("100px 60px"));
    edited.strings.set(a, &plan.strings[b]);
    edited.strings.set(b, &plan.strings[a]);
    let mut reader = exact_plan::bytes::Reader::new(&plan.code);
    while !reader.is_empty() {
        let start = reader.position() + 1;
        let (op, args) = exact_core_eval::instruction(&mut reader).unwrap();
        if op == exact_plan::Opcode::Str && [a, b].contains(&(args[0] as usize)) {
            let other = if args[0] as usize == a { b } else { a };
            edited.code.to_mut()[start..start + 4].copy_from_slice(&(other as u32).to_le_bytes());
        }
    }
    assert_eq!(edited.structure(), plan.structure());
    edited
}

#[test]
#[cfg(feature = "development")]
fn grid_column_choices_keep_handler_arguments_and_regions_after_reindexing() {
    let mut plan = contract::compile(r#"component App:
  state shown = true
  state mode = "off"
  action move(next: string):
    mode = next
  view:
    view:
      if shown:
        view display="grid" width=160 grid-template-columns=(mode == "40px 120px" ? "40px 120px" : "100px 60px"):
          view height=20
          view height=20
      button "Move" press=move("40px 120px")
      text mode
      view height="17px"
"#).unwrap();
    let height = plan.strings.iter().position(|s| s == "17px").unwrap();
    plan.strings.set(height, "box.height");
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
    let token = builder.theme_token("box.height", "", "17px", 1, &[]);
    let plan = builder.finish().unwrap();
    let mut edited = reindexed_grid(&plan);
    edited
        .strings
        .set(plan.theme[token.0 as usize].value.0 as usize, "29px");
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let ack = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    let root = scene.item(scene.tables().roots[0]).unwrap();
    let marker = root.children[3];
    assert_eq!(scene.item(marker).unwrap().node.height, 17.);
    let different = contract::compile("component App:\n  view:\n    text \"other\"\n").unwrap();
    assert!(engine.replace_design_plan(&different.encode()).is_err());
    engine.replace_design_plan(&edited.encode()).unwrap();
    assert_eq!(engine.plan().encode(), edited.encode());
    let ack = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    let root = scene.item(scene.tables().roots[0]).unwrap();
    let node = root.children[1];
    assert_eq!(
        engine.post(exact_engine_api::Event::Press { node }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let ack = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    let root = scene.item(scene.tables().roots[0]).unwrap();
    let grid = scene.item(root.children[0]).unwrap();
    assert_eq!(scene.item(marker).unwrap().node.height, 29.);
    assert_eq!(scene.item(grid.children[0]).unwrap().node.width, 40.);
    assert_eq!(scene.row::<Text>(root.children[2]).unwrap().1, "40px 120px");
}

#[test]
fn grid_column_choices_reflow_each_grid_on_a_press() {
    let source = include_str!("../../core-plan/tests/fixtures/grid-columns.contract");
    let plan = contract::compile(source).unwrap();
    #[cfg(feature = "development")]
    let replacement = reindexed_grid(&plan).encode();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let initial = [40., 100., 40.];
    for (turn, widths) in [initial, [100., 40., 40.], initial].into_iter().enumerate() {
        if turn > 0 {
            let root = scene.item(scene.tables().roots[0]).unwrap();
            let node = root.children[3];
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        #[cfg(feature = "development")]
        {
            engine.replace_design_plan(&replacement).unwrap();
            let ack = received(&mut engine, &mut scene);
            assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        }
        let root = scene.item(scene.tables().roots[0]).unwrap();
        for (i, width) in widths.into_iter().enumerate() {
            let grid = scene.item(root.children[i]).unwrap();
            let left = &scene.item(grid.children[0]).unwrap().node;
            let right = &scene.item(grid.children[1]).unwrap().node;
            assert_eq!(
                (left.width, right.x, right.width),
                (width, width, 160. - width)
            );
        }
    }
}

#[test]
fn numeric_grid_lines_keep_the_solver_track_limit() {
    let line = exact_core::layout_seam::GRID_TRACK_LIMIT + 1;
    for value in [format!(r#""{line}""#), line.to_string()] {
        let source = format!("component App\n  view\n    view display=\"grid\"\n      view grid-column={value} height=1\n");
        let plan = contract::compile(&source).unwrap();
        let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
        let refusal = engine.open("/").unwrap_err();
        assert_eq!(refusal.detail, "layout.grid-track-limit");
    }
}

#[test]
fn numeric_grid_lines_move_a_tile_across_both_axes() {
    let source = include_str!("../../core-plan/tests/fixtures/grid-lines.contract");
    let quoted = source
        .replace("grid-column=-2", r#"grid-column="-2""#)
        .replace("grid-row=1", r#"grid-row="1""#)
        .replace("grid-row=2", r#"grid-row="2""#)
        .replace("right ? 2 : 1", r#"right ? "2" : "1""#);
    for input in [quoted.as_str(), source] {
        let plan = contract::compile(input).unwrap();
        let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        for (turn, position) in [(0., 0.), (100., 30.), (0., 0.)].into_iter().enumerate() {
            if turn > 0 {
                let root = scene.item(scene.tables().roots[0]).unwrap();
                let node = root.children[1];
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
            }
            let ack = received(&mut engine, &mut scene);
            assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
            let root = scene.item(scene.tables().roots[0]).unwrap();
            let grid = scene.item(root.children[0]).unwrap();
            for (id, y) in grid.children.iter().zip([0., 30.]) {
                let anchor = scene.item(*id).unwrap();
                assert_eq!((anchor.node.x, anchor.node.y), (200., y));
            }
            let tile = scene.item(grid.children[2]).unwrap();
            assert_eq!((tile.node.x, tile.node.y), position);
            assert_eq!((tile.node.width, tile.node.height), (60., 20.));
        }
    }
}

#[test]
fn only_a_native_popup_sizes_a_flex_start_select_to_its_widest_option() {
    let plan = contract::compile(
        r#"component App:
  state short = false
  action shorten:
    short = true
  view:
    column:
      select align-self="flex-start" value="c" aria-label="Mood":
        option "Calm" value="c"
        option "Bright" value="b"
        option (short ? "Fun" : "Playful") value="p"
      select align-self="flex-start" width=60 aria-label="Fixed":
        option "Playful" value="p"
      button press=shorten:
        text "Shorten"
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.set_native_button_sizing(true);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let ack = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    let root = scene.item(scene.tables().roots[0]).unwrap();
    let (select, fixed, node) = (root.children[0], root.children[1], root.children[2]);
    assert_eq!(scene.item(fixed).unwrap().node.width, 60.);
    let face = scene.item(select).unwrap().node;
    // The Android host also opts into native button sizing, but paints its own select.
    if !cfg!(exact_select_control) {
        assert_eq!((face.width, face.height), (46., 36.));
        return;
    }
    // The host measures 8 pt per character. The menu adds 40 pt for its insets and indicator.
    assert_eq!((face.width, face.height), (7. * 8. + 40., 36.));
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    received(&mut engine, &mut scene);
    assert_eq!(scene.item(select).unwrap().node.width, 6. * 8. + 40.);
}

#[cfg(exact_select_control)]
#[test]
fn popup_titles_use_option_labels_then_values_and_unmatched_current_values() {
    let plan = contract::compile(
        r#"component App:
  state changed = false
  state title = ""
  action change:
    changed = true
  view:
    column:
      select align-self="flex-start" value=(changed ? "Unmatched" : "long-identifier") aria-label="Mood":
        option "Calm" value="long-identifier"
        option title value="Bright"
      button press=change:
        text "Change"
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.set_native_button_sizing(true);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let ack = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    let root = scene.item(scene.tables().roots[0]).unwrap();
    let (select, node) = (root.children[0], root.children[1]);
    assert_eq!(scene.item(select).unwrap().node.width, 6. * 8. + 40.);
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    received(&mut engine, &mut scene);
    assert_eq!(scene.item(select).unwrap().node.width, 9. * 8. + 40.);
}

#[test]
fn native_button_sizing_follows_the_label_from_open() {
    let plan = contract::compile(
        r#"component App:
  state saved = false
  action save:
    saved = true
  view:
    row:
      button press=save testId="save":
        text (saved ? "OK" : "Save Changes to Workspace")
"#,
    )
    .unwrap();
    for enabled in [false, true] {
        let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
        engine.set_native_button_sizing(enabled);
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let root = scene.tables().roots[0];
        let button = scene.item(root).unwrap().children[0];
        let before = scene.item(button).unwrap().node.width;
        engine.post(exact_engine_api::Event::Press { node: button });
        assert_eq!(engine.run(), Verdict::Accepted);
        received(&mut engine, &mut scene);
        let after = scene.item(button).unwrap().node.width;
        if enabled {
            assert!(before > 160. && after < before, "{before} -> {after}");
        } else {
            assert_eq!((before, after), (64., 64.));
        }
    }
}

#[path = "contract/positioned.rs"]
mod positioned;

#[cfg(all(exact_native, not(exact_core_no_std)))]
#[path = "contract/input_frames.rs"]
mod input_frames;

#[cfg(feature = "typed-drag")]
#[path = "contract/drag.rs"]
mod drag;

#[cfg(feature = "form-controls")]
#[path = "contract/forms.rs"]
mod forms;

#[path = "contract/reader.rs"]
mod reader;

#[test]
fn plain_overflow_clips_descendants_at_the_padding_edge_without_scrolling() {
    use exact_scene::{flag, ClipRect, ScrollExtent};
    for (overflow, clips) in [
        (r#"overflow="hidden""#, true),
        (r#"overflow="clip""#, true),
        (r#"overflow="visible""#, false),
        (r#"overflow-x="clip" overflow-y="visible""#, false),
    ] {
        let plan = contract::compile(&format!(
            r##"component App:
  view:
    column width=120 height=80 box-sizing="border-box" {overflow} border-radius=24 border-style="solid" border-top-width=2 border-right-width=4 border-bottom-width=6 border-left-width=8 border-color="#000000":
      column width=180 height=160 flex-shrink=0 background-color="#0000ff"
"##
        ))
        .unwrap();
        let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        received(&mut engine, &mut scene);
        let root = scene.tables().roots[0];
        let child = scene.tables().items[0].children[0];
        assert_eq!(scene.tables().items[0].node.flags & flag::SCROLLS, 0);
        assert!(scene.row::<ScrollExtent>(root).is_none());
        assert!(scene.scroll_clip(root).is_none());
        let clip = scene
            .row::<ClipRect>(root)
            .map(|(r, _)| (r.x, r.y, r.width, r.height));
        let expected = clips.then_some((8., 2., 108., 72.));
        assert_eq!(clip, expected, "{overflow}");
        assert_eq!(scene.scroll_clip(child), expected, "{overflow}");
    }
}

#[test]
fn text_box_trim_follows_the_paragraph_and_inherits_only_the_edge() {
    use exact_engine_api::{Metrics, StyledPlatform};
    use exact_schema::{TextBoxEdge, TextBoxTrim};
    struct Measure;
    impl StyledPlatform for Measure {
        fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
            let p = r.paragraph;
            let h = match (p.text_box_trim, p.text_box_edge) {
                (TextBoxTrim::TrimBoth, TextBoxEdge::CapAlphabetic) => 12.,
                (TextBoxTrim::TrimBoth, TextBoxEdge::Ex) => 10.,
                (TextBoxTrim::None, _) => 24.,
                _ => 16.,
            };
            Metrics::new(44., h, h - 2.)
        }
    }
    let plan = contract::compile(
        r#"component App:
  state small = false
  action swap:
    small = !small
  view:
    column text-box-edge=(small ? "ex text" : "cap alphabetic"):
      text "Badge" text-box-trim="trim-both" testId="badge"
      text "Plain" testId="plain"
      button "Swap" testId="swap" press=swap
"#,
    )
    .unwrap();
    let mut input = host(VIEWPORT);
    input.column = exact_core_plan::StyleColumn::Ios;
    input.platform = Box::new(Measure);
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, input).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    for h in [12., 10., 12.] {
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        for (name, expected) in [("badge", h), ("plain", 24.)] {
            let id = find(&mut engine, name).unwrap();
            assert_eq!(scene.item(id).unwrap().node.height, expected, "{name}");
            #[cfg(exact_typography)]
            {
                let row = scene.row::<exact_scene::TextStyle>(id).unwrap().0;
                let trim = if name == "badge" {
                    TextBoxTrim::TrimBoth
                } else {
                    TextBoxTrim::None
                };
                let edge = if h == 10. {
                    TextBoxEdge::Ex
                } else {
                    TextBoxEdge::CapAlphabetic
                };
                assert_eq!((row.trim, row.edge), (trim as u32, edge as u32));
            }
        }
        let node = find(&mut engine, "swap").unwrap();
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
    }
}
