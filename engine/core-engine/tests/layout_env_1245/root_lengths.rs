use super::*;

#[test]
fn root_relative_box_math_tracks_the_body_through_both_resize_paths() {
    let plan = compile(
        r#"component App:
  view:
    column width="100%" font-size=11:
      view testId="reference" height="2rem"
      view testId="sum" height="calc(2rem + 3px)"
      view testId="mixed" width="calc(50% - 1rem)" height=10
      view testId="adaptive" margin-top="clamp(8px, calc(100vh - 16rem - 160px), 20px)" height=10
      view testId="cap" height="min(40px, 2rem)"
"#,
    );
    let mut sample = sample_at(390., 844.);
    sample.font = 17.;
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    for (step, size) in [17., 25.5, 53., 17.].into_iter().enumerate() {
        sample.font = size;
        if step != 0 {
            let result = if step == 2 {
                engine.resize_with_sample(sample)
            } else {
                engine.resize(sample.viewport())
            };
            assert_eq!(result, Verdict::Accepted);
        }
        sync_snapshot(&mut engine, &mut scene);
        let mut frame = |id| node_frame(&mut engine, &scene, id);
        let reference = frame("reference").3;
        assert_eq!(reference, size * 2.);
        assert_eq!(frame("sum").3, reference + 3.);
        let mixed = frame("mixed");
        assert_eq!(mixed.2, 195. - size);
        assert_eq!(
            frame("adaptive").1 - mixed.1 - mixed.3,
            (844. - 16. * size - 160.).clamp(8., 20.)
        );
        assert_eq!(frame("cap").3, reference.min(40.));
    }
}

fn open_intrinsic(src: &str) -> (CoreEngine, Snapshot) {
    use exact_core_plan::{AdmissionHost, StyleColumn};
    let plan = compile(src);
    for (host, column) in [
        (AdmissionHost::UIKit, StyleColumn::Ios),
        (AdmissionHost::AndroidCanvas, StyleColumn::Web),
    ] {
        let admission = exact_core_link::dynamic_images(column)
            .admit_on(host, &plan, |_, _| {})
            .unwrap();
        assert!(admission.missing.is_empty(), "{:?}", admission.missing);
    }
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390., 844.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    (engine, scene)
}

#[test]
fn intrinsic_root_row_sizes_to_its_label() {
    let (_, scene) = open_intrinsic(
        r#"component App:
  view:
    row width="max-content":
      text "Hello"
"#,
    );
    let row = scene.item(scene.roots()[0]).unwrap();
    let label = scene.item(row.children[0]).unwrap();
    assert!(label.node.width > 0. && label.node.width < 390.);
    assert_eq!(row.node.width, label.node.width);
}

#[test]
fn intrinsic_card_row_extends_beyond_its_scrollport() {
    let (mut engine, scene) = open_intrinsic(
        r#"component App:
  view:
    column padding="80px 0":
      scroll testId="port" overflow-x="auto" overflow-y="hidden" padding="0 24px":
        row testId="cards" width="max-content" gap=12:
          for label in ["One", "Two", "Three"] key=label:
            column width=240 height=100:
              text label
"#,
    );
    assert_eq!(node_frame(&mut engine, &scene, "port").2, 390.);
    assert_eq!(
        node_frame(&mut engine, &scene, "cards").2,
        3. * 240. + 2. * 12.
    );
}

#[test]
fn intrinsic_sizes_work_outside_flex_items() {
    for (keyword, width, height) in [
        ("max-content", 208., 37.),
        ("min-content", 120., 82.),
        ("fit-content", 150., 82.),
    ] {
        let (mut engine, scene) = open_intrinsic(&format!(
            r#"component App:
  view:
    view display="block" width=150:
      row testId="box" width="{keyword}" height="{keyword}" flex-wrap="wrap" gap=8:
        view width=80 height=37
        view width=120 height=37
"#,
        ));
        assert_eq!(
            node_frame(&mut engine, &scene, "box"),
            (0., 0., width, height),
            "{keyword}"
        );
    }
    for value in ["stretch", "content", "max-contents", "fit-content(10px)"] {
        assert!(
            contract::compile(&format!(
                "component App:\n  view:\n    row width=\"{value}\":\n      text \"Hello\"\n"
            ))
            .is_err(),
            "{value}"
        );
    }
}

fn label_sizes(src: &str) -> [(f32, f32); 2] {
    // At 8 points per character, the longest word takes 40 points and
    // "Alpha beta" fits on one line at 80 points.
    struct Words;
    impl exact_engine_api::StyledPlatform for Words {
        fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> exact_engine_api::Metrics {
            use exact_scene::text::AxisOffer;
            let (width, lines) = match r.width {
                AxisOffer::MinContent => (40., 3.),
                AxisOffer::Definite(w) if w < 80. => (40., 3.),
                AxisOffer::Definite(w) if w < 128. => (80., 2.),
                _ => (128., 1.),
            };
            exact_engine_api::Metrics::new(width, 16. * lines, 12.)
        }
    }
    let mut inputs = host(sample_at(390., 844.).viewport());
    inputs.platform = Box::new(Words);
    let plan = compile(src);
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    ["parent", "label"].map(|id| {
        let (_, _, w, h) = node_frame(&mut engine, &scene, id);
        (w, h)
    })
}

#[test]
fn intrinsic_block_text_wraps_at_its_preferred_width() {
    for (available, keyword, w, h) in [
        (390., "min-content", 40., 48.),
        (80., "fit-content", 80., 32.),
        (390., "fit-content", 128., 16.),
        (80., "max-content", 128., 16.),
    ] {
        let sizes = label_sizes(&format!(
            r#"component App:
  view:
    view display="block" width={available} testId="parent":
      text "Alpha beta gamma" width="{keyword}" testId="label"
"#
        ));
        assert_eq!(sizes, [(available, h), (w, h)], "{keyword} in {available}");
    }
}

#[test]
fn intrinsic_parent_uses_the_preferred_label_width() {
    for (parent, label, expected) in [
        ("max-content", "min-content", (40., 48.)),
        ("min-content", "max-content", (128., 16.)),
        ("min-content", "fit-content", (40., 48.)),
    ] {
        let sizes = label_sizes(&format!(
            r#"component App:
  view:
    view display="block" width="{parent}" testId="parent":
      text "Alpha beta gamma" width="{label}" testId="label"
"#,
        ));
        assert_eq!(sizes, [expected; 2], "{parent} around {label}");
    }
}

#[test]
fn intrinsic_text_controls_the_natural_width_of_a_flex_column() {
    let sizes = label_sizes(
        r#"component App:
  view:
    row width=390 height=200:
      column testId="parent":
        text "Alpha beta gamma" width="min-content" testId="label"
"#,
    );
    assert_eq!(sizes, [(40., 200.), (40., 48.)]);
}
