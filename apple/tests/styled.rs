//! The C boundary carries each resolved run and the paragraph strut.
use exact_apple_session::PlatformStyledMeasure;
use exact_engine_api::{Measurement, Metrics, StyledPlatform};
use exact_scene::{MeasureParagraph, MeasureRun};
use exact_schema::{AxisOffer, Paragraph, TextRun, TextStyle};
use std::{borrow::Cow, slice};
unsafe extern "C" fn capture(
    runs: *const MeasureRun,
    count: usize,
    paragraph: *const MeasureParagraph,
    bytes: *const u8,
    len: usize,
    width: f32,
    out: *mut Metrics,
) {
    let runs = slice::from_raw_parts(runs, count);
    let bytes = slice::from_raw_parts(bytes, len);
    let text =
        |r: &MeasureRun| &bytes[r.text_offset as usize..(r.text_offset + r.text_count) as usize];
    let good = count == 2
        && text(&runs[0]) == b"small"
        && text(&runs[1]) == b"large"
        && runs[0].style.size == 12.
        && runs[1].style.size == 28.
        && runs[1].style.weight == 700
        && runs[1].style.spacing == 2.
        && runs[1].style.line_height_set == 1
        && runs[1].style.line_height == 35.
        && (*paragraph).strut.size == 17.
        && width == 0.;
    *out = Metrics {
        width: if good { 93. } else { f32::NAN },
        height: 34.,
        baseline: 24.,
    };
}
#[test]
fn every_run_reaches_the_c_callback() {
    let base = TextStyle::initial();
    let runs = [
        TextRun {
            text: Cow::Borrowed("small"),
            style: TextStyle {
                font_size: 12.,
                ..base
            },
            inline: None,
            edges: Default::default(),
        },
        TextRun {
            text: Cow::Borrowed("large"),
            style: TextStyle {
                font_size: 28.,
                font_weight: 700,
                letter_spacing: 2.,
                line_height: Some(35.),
                ..base
            },
            inline: None,
            edges: Default::default(),
        },
    ];
    let mut paragraph = Paragraph::initial(base);
    paragraph.strut.font_size = 17.;
    let request = Measurement {
        runs: &runs,
        paragraph,
        width: AxisOffer::MinContent,
        height: AxisOffer::MaxContent,
        exclusions: &[],
        atoms: Default::default(),
    };
    assert_eq!(
        PlatformStyledMeasure(capture).measure(&request),
        Metrics {
            width: 93.,
            height: 34.,
            baseline: 24.
        }
    );
}

// Mirror the Swift cache key. A callback that loses the sign of zero cannot
// tell the narrow probe from the unbounded proposal UIKit gives zero.
unsafe extern "C" fn offer(
    _: *const MeasureRun,
    _: usize,
    _paragraph: *const MeasureParagraph,
    _: *const u8,
    _: usize,
    width: f32,
    out: *mut Metrics,
) {
    (*out).width = width;
    #[cfg(exact_native)]
    {
        (*out).height = (*_paragraph).single_line_field as f32;
    }
}

#[test]
fn intrinsic_offers_survive_the_styled_callback() {
    use exact_schema::WhiteSpace;
    let base = TextStyle::initial();
    let runs = [TextRun::new("one two", base)];
    let mut request = Measurement {
        runs: &runs,
        paragraph: Paragraph::initial(base),
        width: AxisOffer::MinContent,
        height: AxisOffer::MaxContent,
        exclusions: &[],
        atoms: Default::default(),
    };
    let mut check = |white, width, expected: f32| {
        request.paragraph.white_space = white;
        request.width = width;
        let actual = PlatformStyledMeasure(offer).measure(&request).width;
        assert_eq!(actual.to_bits(), expected.to_bits(), "{white:?} {width:?}");
    };
    for white in [WhiteSpace::Normal, WhiteSpace::PreLine, WhiteSpace::PreWrap] {
        check(white, AxisOffer::MinContent, -0.);
        check(white, AxisOffer::Definite(-0.), 0.);
        check(white, AxisOffer::Definite(80.), 80.);
        check(white, AxisOffer::MaxContent, f32::INFINITY);
    }
    for white in [WhiteSpace::Nowrap, WhiteSpace::Pre] {
        check(white, AxisOffer::MinContent, f32::INFINITY);
    }
}

#[cfg(exact_native)]
#[test]
fn only_a_single_line_editor_requests_field_height() {
    let base = TextStyle::initial();
    let runs = [TextRun::new("same sample", base)];
    let request = Measurement {
        runs: &runs,
        paragraph: Paragraph::initial(base),
        width: AxisOffer::MaxContent,
        height: AxisOffer::MaxContent,
        exclusions: &[],
        atoms: Default::default(),
    };
    let platform = PlatformStyledMeasure(offer);
    assert_eq!(platform.measure(&request).height, 0.);
    assert_eq!(platform.measure_single_line_field(&request).height, 1.);
    assert_eq!(platform.measure_field(&request).height, 0.);
}
