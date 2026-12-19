use super::measure_points;
use exact_core::layout_seam::{TextRequest, TextRunSpan};
use exact_core::style_ir::{TextFace, TypographyRows};
use exact_scene::text::{Measurement, StyledPlatform};
use exact_scene::Metrics;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct Recorded {
    runs: Vec<(String, f32, u16, f32)>,
}

struct SpyPlatform(Rc<RefCell<Recorded>>);

impl StyledPlatform for SpyPlatform {
    fn measure(&self, request: &Measurement<'_>) -> Metrics {
        let mut rec = self.0.borrow_mut();
        rec.runs.clear();
        let mut width = 0.0f32;
        let mut max_size = 0.0f32;
        for run in request.runs {
            rec.runs.push((
                run.text.to_string(),
                run.style.font_size,
                run.style.font_weight,
                run.style.letter_spacing,
            ));
            width += run.text.len() as f32 * run.style.font_size * 0.5;
            max_size = max_size.max(run.style.font_size);
        }
        Metrics {
            width,
            height: max_size * 1.2,
            baseline: max_size,
        }
    }
}

#[test]
fn measure_points_forwards_multi_run_styled_spans_to_styled_platform() {
    let log = Rc::new(RefCell::new(Recorded::default()));
    let f = measure_points::<{ exact_core_plan::CARRIED }>(Box::new(SpyPlatform(Rc::clone(&log))));

    let single = TextRequest {
        text: "Hello",
        runs: &[],
        size: 16.0,
        weight: 400,
        direction: exact_core_plan::Direction::Ltr,
        alignment: 0,
        field: false,
        single_line_field: false,
        markdown: false,
        white_space: 0,
        text_overflow: 0,
        face: TextFace::default(),
        typography: TypographyRows::default(),
        leading: None,
        width: f32::INFINITY,
        min_content: false,
    };
    let [w_single, _, _] = f(&single);
    assert_eq!(w_single, 40.0);
    assert_eq!(log.borrow().runs, vec![("Hello".into(), 16.0, 400, 0.0)]);

    let markup = TextRequest {
        text: "**Hello**",
        markdown: true,
        ..single
    };
    f(&markup);
    assert_eq!(log.borrow().runs[0].0, "Hello");
    let plain = measure_points::<0>(Box::new(SpyPlatform(Rc::clone(&log))));
    plain(&markup);
    assert_eq!(log.borrow().runs[0].0, markup.text);

    let spans = [
        TextRunSpan {
            text: "Bold ",
            size: 24.0,
            weight: 700,
            face: TextFace::default(),
            leading: None,
            letter_spacing: 1.5,
            ..Default::default()
        },
        TextRunSpan {
            text: "plain",
            size: 12.0,
            weight: 400,
            face: TextFace::default(),
            leading: Some(18.0),
            letter_spacing: 0.0,
            ..Default::default()
        },
    ];
    let multi = TextRequest {
        runs: &spans,
        ..single
    };
    let [w_multi, h_multi, _] = f(&multi);
    assert_eq!(w_multi, 5.0 * 12.0 + 5.0 * 6.0);
    assert!((h_multi - 24.0 * 1.2).abs() < 1e-4);
    assert_eq!(
        log.borrow().runs,
        vec![
            ("Bold ".into(), 24.0, 700, 1.5),
            ("plain".into(), 12.0, 400, 0.0),
        ]
    );
}

#[cfg(exact_host_appkit)]
#[test]
fn page_zoom_drains_in_order_and_repeated_geometry_is_idle() {
    use crate::failure_tests::grid_engine;
    use crate::{Acknowledgement, DataPath, Engine, HostCommand, Verdict, Viewport};
    let plan = contract::compile(
        r#"component App
  action zoom
    setPageZoom(1.25)
    setPageZoom(0.75)
    setPageZoom(1)
  task ready mount
    after(10, zoom)
  view
    text "Zoom"
"#,
    )
    .unwrap();
    let mut host = grid_engine(&plan, 7, 180.);
    host.open("/").unwrap();
    let h = host.take_revision().unwrap().unwrap().header;
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(host.acknowledge(ack), Verdict::Accepted);
    assert_eq!(host.clock_due(Some(10.)), Some(Verdict::Accepted));
    assert!(host.take_revision().unwrap().is_none());
    assert_eq!(
        host.take_host_commands(),
        [1.25_f64, 0.75, 1.0].map(|z| HostCommand::SetPageZoom(z.to_bits()))
    );
    let logical = Viewport {
        width: 256.,
        height: 144.,
        font: 16.,
    };
    assert_eq!(host.set_text_scale(2.5), Verdict::Accepted);
    assert_eq!(host.resize(logical), Verdict::Accepted);
    let h = host.take_revision().unwrap().unwrap().header;
    assert_eq!(
        host.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    assert_eq!(host.set_text_scale(2.5), Verdict::Idle);
    assert_eq!(host.resize_viewport::<false>(logical, None), Verdict::Idle);
    assert!(host.take_revision().unwrap().is_none());
}

#[test]
fn page_zoom_keeps_native_chain_edges_in_window_points() {
    use exact_core::layout_seam::LayoutEnv;
    use exact_engine_api::{SafeAreaInsets, SegmentRect, WindowFrames};

    for zoom in [0.25, 0.5, 1., 1.25, 2., 5.] {
        let session = SegmentRect::new(0., 0., 800., 600.);
        let mut frames = WindowFrames {
            session,
            content: session,
            content_safe: SafeAreaInsets {
                top: 48.,
                ..Default::default()
            },
            ..Default::default()
        };
        let env = LayoutEnv {
            viewport: [800. / zoom, 600. / zoom],
            safe_area: [48. / zoom, 0., 0., 0.],
            window_content: Some([32. / zoom, 0., 0., 0.]),
            screen: Some([24. / zoom, 0., 0., 0.]),
            ..Default::default()
        };
        for root in [48., 64.] {
            frames.content_safe.top = root;
            let bands = super::window::appkit_bands(frames, &env);
            assert_eq!(bands.map(|b| b.insets[0]), [48., 48., root, root, 32., 24.]);
        }
    }
}
