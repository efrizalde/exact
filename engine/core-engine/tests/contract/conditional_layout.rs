use super::{font, host, received, Engine, Event, Snapshot, Text, Verdict, VIEWPORT};

#[test]
fn optional_display_reflows_the_panel_on_show_and_hide() {
    let plan = contract::compile(include_str!(
        "../../../core-plan/tests/fixtures/optional-display.contract"
    ))
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut check = |engine: &mut exact_core_engine::CoreEngine, y, label: &str| {
        let ack = received(engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        assert_eq!(scene.item(root.children[1]).unwrap().node.y, y);
        assert_eq!(scene.row::<Text>(root.children[3]).unwrap().1, label);
        [root.children[1], root.children[2]]
    };
    let buttons = check(&mut engine, 0., "hidden");
    for (node, y, label) in [(buttons[0], 24., "shown"), (buttons[1], 0., "hidden")] {
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(check(&mut engine, y, label), buttons);
    }
}

#[test]
fn conditional_description_margins_match_static_layout_after_remount() {
    for (direction, font, list, description, top, bottom, left, right) in [
        ("ltr", 16, "", "", 16., 16., 40., 0.),
        ("rtl", 20, "", "", 20., 20., 0., 40.),
        (
            "ltr",
            16,
            r#" margin-top="unset" margin-bottom="""#,
            r#" margin-left="unset""#,
            16.,
            16.,
            40.,
            0.,
        ),
        (
            "rtl",
            16,
            " margin-top=4 margin-bottom=6",
            " margin-left=12 margin-right=8",
            4.,
            6.,
            12.,
            8.,
        ),
    ] {
        let fixed = format!(
            r#"dl{list}:
  dt:
    text "Day" height=16
  dd{description}:
    text "24 h" height=16"#
        );
        let indent = |body: &str| body.replace('\n', "\n  ");
        let conditional = format!("if shown:\n  {}", indent(&fixed));
        let nested = format!("for entry in [1] key=entry:\n  {}", indent(&conditional));
        let matched = format!(
            "match picked:\n  some(day):\n    {}\n  none:\n    view height=8",
            indent(&indent(&conditional))
        );
        for (body, presses) in [
            (fixed, &[][..]),
            (conditional, &[1, 1]),
            (nested, &[1, 1]),
            (matched, &[1, 1, 2, 3]),
        ] {
            let input = format!(
                r#"component App:
  state shown = true
  state picked = some(1)
  action toggle:
    shown = !shown
  action clear:
    picked = none
  action pick:
    picked = some(1)
  view:
    view:
      view width=200 direction="{direction}" font-size={font}:
        view height=8
        {}
        view height=8
      button "Toggle" press=toggle
      button "Clear" press=clear
      button "Pick" press=pick
"#,
                body.replace('\n', "\n        ")
            );
            let plan = contract::compile(&input).unwrap();
            let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
            engine.open("/").unwrap();
            let mut scene = Snapshot::default();
            for turn in 0..=presses.len() {
                let ack = received(&mut engine, &mut scene);
                assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
                let root = scene.item(scene.tables().roots[0]).unwrap();
                let container = scene.item(root.children[0]).unwrap();
                if turn == 1 {
                    assert_eq!(container.children.len(), 2);
                    assert_eq!(container.node.height, 16.);
                } else if turn == 3 {
                    assert_eq!(container.children.len(), 3);
                    assert_eq!(container.node.height, 24.);
                } else {
                    assert_eq!(container.node.height, 48. + top + bottom);
                    let dl = scene.item(container.children[1]).unwrap();
                    let dd = &scene.item(dl.children[1]).unwrap().node;
                    assert_eq!((dl.node.y, dl.node.height), (8. + top, 32.));
                    assert_eq!((dd.x, dd.width), (left, 200. - left - right));
                }
                if let Some(&index) = presses.get(turn) {
                    let node = root.children[index];
                    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                    assert_eq!(engine.run(), Verdict::Accepted);
                }
            }
        }
    }
}

#[test]
fn conditional_description_tracks_font_changes_and_replaced_rows() {
    let plan = contract::compile(
        r#"component App:
  state large = false
  state both = true
  action resize:
    large = !large
  action toggle:
    both = !both
  view:
    view:
      view width=200 font-size=(large ? 20 : 16):
        for day in [1, 2] key=day:
          view:
            view height=8
            if both || day == 1:
              dl:
                dt:
                  text "Day" height=16
                dd margin-left=(large ? "12px" : "unset"):
                  text "24 h" height=16
            else:
              view height=32
            view height=8
      button "Size" press=resize
      button "Details" press=toggle
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    for (press, margins, indent) in [
        (None, [16., 16.], 40.),
        (Some(1), [20., 20.], 12.),
        (Some(2), [20., 0.], 12.),
        (Some(1), [16., 0.], 40.),
        (Some(2), [16., 16.], 40.),
    ] {
        if let Some(index) = press {
            let node = scene.item(scene.tables().roots[0]).unwrap().children[index];
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        let days = scene.item(root.children[0]).unwrap();
        assert_eq!(days.children.len(), 2);
        for (&id, margin) in days.children.iter().zip(margins) {
            let row = scene.item(id).unwrap();
            let body = scene.item(row.children[1]).unwrap();
            assert_eq!(body.node.y, 8. + margin);
            assert_eq!(row.node.height, 48. + 2. * margin);
            if margin == 0. {
                assert!(body.children.is_empty());
            } else {
                let detail = scene.item(body.children[1]).unwrap();
                assert_eq!((detail.node.x, detail.node.width), (indent, 200. - indent));
            }
        }
    }
}

#[test]
fn fractional_font_sizes_commit_with_the_state_that_changed_them() {
    let plan = contract::compile(
        r#"component App:
  state side = 50
  action resize:
    side = 72
  view:
    column:
      button "Resize" press=resize
      text "Direct" font-size=(side * 0.36)
      column font-size=max(12, side * 0.32):
        text "Inherited"
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    for side in [50., 72.] {
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        assert_eq!(font(&scene, "Direct"), (side * 0.36_f64) as f32);
        assert_eq!(font(&scene, "Inherited"), (side * 0.32_f64) as f32);
        if side == 50. {
            let root = scene.item(scene.tables().roots[0]).unwrap();
            assert_eq!(
                engine.post(Event::Press {
                    node: root.children[0]
                }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
        }
    }
}

#[test]
fn reversing_flex_layout_preserves_the_scene_child_order() {
    let source = r#"component App:
  state reverse = true
  action toggle:
    reverse = !reverse
  view:
    column:
      row width=100 gap=5 direction="ltr" flex-direction=(reverse ? "row-reverse" : "row"):
        view width=20 height=12
        view width=30 height=12
      column height=100 gap=5 flex-direction="column-reverse":
        view width=12 height=20
        view width=12 height=30
      button "Toggle" press=toggle
"#;
    for rtl in [false, true] {
        let input = if rtl {
            source.replace("ltr", "rtl")
        } else {
            source.to_owned()
        };
        let plan = contract::compile(&input).unwrap();
        let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        let mut first = None;
        for turn in 0..3 {
            let ack = received(&mut engine, &mut scene);
            assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
            let root = scene.item(scene.tables().roots[0]).unwrap();
            let row = scene.item(root.children[0]).unwrap();
            let column = scene.item(root.children[1]).unwrap();
            let ids = [row.children[0], row.children[1]];
            assert_eq!(ids, *first.get_or_insert(ids));
            let xs = ids.map(|id| scene.item(id).unwrap().node.x);
            assert_eq!(
                xs,
                if (turn != 1) ^ rtl {
                    [80., 45.]
                } else {
                    [0., 25.]
                }
            );
            assert_eq!(scene.item(column.children[0]).unwrap().node.y, 80.);
            assert_eq!(scene.item(column.children[1]).unwrap().node.y, 45.);
            if turn < 2 {
                let node = root.children[2];
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
            }
        }
    }
}
