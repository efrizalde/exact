use super::measure_points;
use exact_core::layout_seam::{TextRequest, TextRunSpan};
use exact_core::style_ir::{TextFace, TypographyRows};
use exact_scene::text::{Measurement, StyledPlatform};
use exact_scene::Metrics;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct Recorded {
    runs: Vec<(String, f32, u16, f32, u16, bool)>,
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
                run.style.font_family,
                run.style.font_style as u8 != 0,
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
    assert_eq!(
        log.borrow().runs,
        vec![("Hello".into(), 16.0, 400, 0.0, 0, false)]
    );

    let markup = TextRequest {
        text: "**Hello**",
        markdown: true,
        ..single
    };
    f(&markup);
    assert_eq!(log.borrow().runs[0].0, "Hello");
    // Inline code measures as its own mono run at the reader scale.
    let code = TextRequest {
        text: "run `cargo test` now",
        markdown: true,
        ..single
    };
    f(&code);
    assert_eq!(
        log.borrow().runs,
        vec![
            ("run ".into(), 16.0, 400, 0.0, 0, false),
            ("cargo test".into(), 16.0 * 0.92, 400, 0.0, 6, false),
            (" now".into(), 16.0, 400, 0.0, 0, false),
        ]
    );
    // Bold and italic measure in their own face; a link alone
    // keeps the paragraph face, and nested styles combine.
    let styled = TextRequest {
        text: "**bold** and *italic* and [link](https://e.dev)",
        markdown: true,
        ..single
    };
    f(&styled);
    assert_eq!(
        log.borrow().runs,
        vec![
            ("bold".into(), 16.0, 700, 0.0, 0, false),
            (" and ".into(), 16.0, 400, 0.0, 0, false),
            ("italic".into(), 16.0, 400, 0.0, 0, true),
            (" and ".into(), 16.0, 400, 0.0, 0, false),
            ("link".into(), 16.0, 400, 0.0, 0, false),
        ]
    );
    let nested = TextRequest {
        text: "***both*** **[bold link](https://e.dev)** [`code`](https://e.dev)",
        markdown: true,
        ..single
    };
    f(&nested);
    assert_eq!(
        log.borrow().runs,
        vec![
            ("both".into(), 16.0, 700, 0.0, 0, true),
            (" ".into(), 16.0, 400, 0.0, 0, false),
            ("bold link".into(), 16.0, 700, 0.0, 0, false),
            (" ".into(), 16.0, 400, 0.0, 0, false),
            ("code".into(), 16.0 * 0.92, 400, 0.0, 6, false),
        ]
    );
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
            ("Bold ".into(), 24.0, 700, 1.5, 0, false),
            ("plain".into(), 12.0, 400, 0.0, 0, false),
        ]
    );
}
