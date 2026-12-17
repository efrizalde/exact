use super::*;
use exact_scene::text::{Paragraph, ResolvedStyle, TextRun};

#[test]
fn seeded_letter_spacing_fits_at_the_reported_width() {
    let font = Font {
        row: 36.,
        round: true,
        description: "Sans 10".into(),
    }
    .measurer();
    for spacing in [0.0, 0.8, 1., 2.5] {
        let style = ResolvedStyle {
            font_size: 12.,
            font_weight: 700,
            letter_spacing: spacing,
            ..ResolvedStyle::initial()
        };
        let runs = [TextRun::new("Matches", style)];
        let measure = |width| {
            font.measure(&Measurement {
                runs: &runs,
                paragraph: Paragraph::initial(style),
                width,
                height: AxisOffer::MaxContent,
                exclusions: &[],
                atoms: Default::default(),
            })
        };
        let natural = measure(AxisOffer::MaxContent);
        let roomy = measure(AxisOffer::Definite(300.));
        assert_eq!(roomy.width, natural.width);
        let offered = measure(AxisOffer::Definite(natural.width));
        assert_eq!(
            offered.height, natural.height,
            "spacing {spacing}, width {}",
            natural.width
        );
        assert!(measure(AxisOffer::Definite(natural.width / 2.)).height > natural.height);
    }
}
