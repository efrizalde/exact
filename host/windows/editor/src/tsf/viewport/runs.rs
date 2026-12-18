use std::ops::Range;
use windows::Win32::{Foundation::ERROR_INSUFFICIENT_BUFFER, Graphics::DirectWrite::*};
use windows_core::{Result, BOOL, HRESULT};

pub(super) fn probe(
    layout: &IDWriteTextLayout,
    x: f32,
    y: f32,
) -> Result<(DWRITE_HIT_TEST_METRICS, bool, bool)> {
    let mut metrics = DWRITE_HIT_TEST_METRICS::default();
    let (mut trailing, mut inside) = (BOOL::default(), BOOL::default());
    unsafe {
        layout.HitTestPoint(x, y, &mut trailing, &mut inside, &mut metrics)?;
    }
    // On long lines HitTestPoint can miss by several clusters. Double
    // the distance from its answer until we pass the point, then bisect.
    let right = x > metrics.left + metrics.width;
    if inside.as_bool() && (right || x < metrics.left) {
        let rtl = metrics.bidiLevel % 2 != 0;
        let forward = right != rtl;
        let start = metrics.textPosition;
        let end = start + metrics.length;
        let mut near = 0u32;
        let mut far = if forward { u32::MAX - end } else { start + 1 };
        while far - near > 1 {
            let distance = near + near.max(1).min((far - near) / 2);
            let at = if forward {
                end + distance - 1
            } else {
                start - distance
            };
            let mut hit = DWRITE_HIT_TEST_METRICS::default();
            let (mut left, mut top) = (0., 0.);
            let result =
                unsafe { layout.HitTestTextPosition(at, false, &mut left, &mut top, &mut hit) };
            if result.is_err()
                || hit.top != metrics.top
                || hit.bidiLevel != metrics.bidiLevel
                || !(hit.textPosition..hit.textPosition + hit.length).contains(&at)
            {
                far = distance;
            } else if hit.left <= x
                && x <= hit.left + hit.width
                && hit.top <= y
                && y < hit.top + hit.height
            {
                return Ok((hit, (x >= hit.left + hit.width / 2.) != rtl, true));
            } else if (right && x > hit.left + hit.width) || (!right && x < hit.left) {
                near = distance;
            } else {
                far = distance;
            }
        }
    }
    Ok((metrics, trailing.as_bool(), inside.as_bool()))
}

// A hit at the left edge of a bidi row need not be its first character.
// Probe beyond the clip so even a partial row keeps all its runs.
fn nearby(
    layout: &IDWriteTextLayout,
    mut at: Range<u32>,
    y: &Range<f32>,
    height: f32,
    pitch: f32,
) -> Result<Range<u32>> {
    let margin = 2. * pitch;
    if y.start < -margin {
        let (hit, _, _) = probe(layout, 0., -margin - y.start)?;
        at.start = at.start.max(hit.textPosition);
    }
    if y.end > height + margin {
        let (hit, _, _) = probe(layout, 0., height + margin - y.start)?;
        at.end = at.end.min(hit.textPosition + hit.length);
    }
    Ok(at)
}

pub(super) fn query(
    layout: &IDWriteTextLayout,
    requested: Range<u32>,
    x: f32,
    y: Range<f32>,
    clip: Option<(f32, f32)>,
) -> Result<(Vec<DWRITE_HIT_TEST_METRICS>, bool)> {
    let at = clip
        .filter(|_| requested.len() >= 1024)
        .and_then(|(height, pitch)| nearby(layout, requested.clone(), &y, height, pitch).ok())
        .unwrap_or_else(|| requested.clone());
    let cut = at != requested;
    if at.is_empty() {
        return Ok((Vec::new(), cut));
    }
    let mut hits = vec![DWRITE_HIT_TEST_METRICS::default(); 4];
    let mut count = 0;
    let query = |hits: &mut [DWRITE_HIT_TEST_METRICS], count: &mut u32| unsafe {
        layout.HitTestTextRange(at.start, at.end - at.start, x, y.start, Some(hits), count)
    };
    if let Err(e) = query(&mut hits, &mut count) {
        if e.code() != HRESULT::from_win32(ERROR_INSUFFICIENT_BUFFER.0) {
            return Err(e);
        }
        hits.resize(count as usize, Default::default());
        query(&mut hits, &mut count)?;
    }
    hits.truncate(count as usize);
    Ok((hits, cut))
}
