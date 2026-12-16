use windows::Win32::{
    Foundation::RECT,
    Graphics::DirectWrite::{DWRITE_FONT_METRICS1, DWRITE_GLYPH_OFFSET},
};

/// First pixel the run can touch. None means all its ink is outside.
pub(super) fn top(
    baseline: f32,
    height: f32,
    size: f32,
    metrics: &DWRITE_FONT_METRICS1,
    offsets: &[DWRITE_GLYPH_OFFSET],
) -> Option<i32> {
    let em = metrics.Base.designUnitsPerEm;
    if em == 0 || metrics.glyphBoxTop <= metrics.glyphBoxBottom {
        return Some(0);
    }
    let scale = size / em as f32;
    // Positive ascender offsets move ink up. Keep two pixels for
    // rounding the baseline and the rasterizer's antialiased fringe.
    let (mut low, mut high) = (0f32, 0f32);
    for offset in offsets {
        low = low.min(offset.ascenderOffset);
        high = high.max(offset.ascenderOffset);
    }
    let top = baseline - scale * metrics.glyphBoxTop as f32 - high - 2.;
    let bottom = baseline - scale * metrics.glyphBoxBottom as f32 - low + 2.;
    (bottom >= 0. && top <= height).then(|| top.floor().max(0.) as i32)
}

// A later run in either layout can reach beyond the first change.
// Repaint every affected column from the highest changed pixel down.
pub(super) fn first_change<T: PartialEq>(
    old: &[(T, RECT)],
    new: &[(T, RECT)],
    field: RECT,
    rise: i32,
) -> RECT {
    let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    // Scrolling exposes the entire bottom strip even if all runs match.
    let mut area = if rise > 0 {
        RECT {
            top: field.bottom - rise,
            ..field
        }
    } else {
        RECT {
            left: field.right,
            top: field.bottom,
            right: field.left,
            bottom: field.bottom,
        }
    };
    for (_, run) in old[same..].iter().chain(&new[same..]) {
        area.left = area.left.min(run.left);
        area.right = area.right.max(run.right);
        area.top = area.top.min(run.top);
    }
    area.left = area.left.max(field.left);
    area.right = area.right.min(field.right);
    area
}

// Bound every pen position, including both ends of each advance.
// Combining marks can sit beyond either end of the run.
pub(super) fn horizontal(
    x: f32,
    size: f32,
    metrics: &DWRITE_FONT_METRICS1,
    advances: &[f32],
    offsets: &[DWRITE_GLYPH_OFFSET],
    rtl: bool,
) -> std::ops::Range<f64> {
    let em = metrics.Base.designUnitsPerEm;
    if em == 0 || metrics.glyphBoxLeft >= metrics.glyphBoxRight {
        return f64::NEG_INFINITY..f64::INFINITY;
    }
    let scale = f64::from(size) / f64::from(em);
    let mark = offsets
        .iter()
        .map(|o| o.advanceOffset.abs())
        .fold(0., f32::max);
    let pad = f64::from(mark) + 2.;
    let mut left = f64::from(x) + scale * f64::from(metrics.glyphBoxLeft.min(0)) - pad;
    let mut right = f64::from(x) + scale * f64::from(metrics.glyphBoxRight.max(0)) + pad;
    for &advance in advances {
        let step = f64::from(if rtl { -advance } else { advance });
        left += step.min(0.);
        right += step.max(0.);
    }
    left..right
}
