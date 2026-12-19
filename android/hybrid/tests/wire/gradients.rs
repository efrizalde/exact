//! Independent reader for the Android gradient table.

/// 4-byte magic (`"EXGR"`) identifying the trailing `Table::LinearGradient` table in a delta frame.
pub const GRADIENT_TAIL_MAGIC: u32 = 0x4558_4752;

/// Maximum stops carried by one `EXGR` linear gradient (matching `exact_scene::GradientRamp`).
pub const MAX_GRADIENT_STOPS: usize = 16;

const MIN_UPSERT_BYTES: usize = 4 + 16 + 1 + 2 * 8;

/// One resolved linear gradient row encoded in an `EXGR` delta tail.
#[derive(Clone, Debug, PartialEq)]
pub struct GradientTailRow {
    pub node: u32,
    pub start_x: f32,
    pub start_y: f32,
    pub end_x: f32,
    pub end_y: f32,
    /// Ordered `(position, argb)` stops with `position` in `0.0..=1.0`.
    pub stops: Vec<(f32, u32)>,
}

/// Decoded `EXGR` gradient delta wire tail.
#[derive(Clone, Debug, PartialEq)]
pub struct GradientTail {
    pub whole: bool,
    pub removals: Vec<u32>,
    pub upserts: Vec<GradientTailRow>,
}

/// Decode an `EXGR` tail prefix starting at its 4-byte magic, returning the decoded tail and the
/// exact number of bytes consumed. Returns `None` on mismatch, truncation, or invalid values.
pub fn decode_gradient_tail_prefix(bytes: &[u8]) -> Option<(GradientTail, usize)> {
    if bytes.len() < 13 {
        return None;
    }
    let mut at = 0usize;
    let take_u8 = |at: &mut usize| -> Option<u8> {
        let b = *bytes.get(*at)?;
        *at += 1;
        Some(b)
    };
    let take_u32 = |at: &mut usize| -> Option<u32> {
        let slice: [u8; 4] = bytes.get(*at..*at + 4)?.try_into().ok()?;
        *at += 4;
        Some(u32::from_le_bytes(slice))
    };
    let take_f32 = |at: &mut usize| -> Option<f32> { Some(f32::from_bits(take_u32(at)?)) };
    if take_u32(&mut at)? != GRADIENT_TAIL_MAGIC {
        return None;
    }
    let flags = take_u8(&mut at)?;
    if flags > 1 {
        return None;
    }
    let whole = flags != 0;
    let rem_count = take_u32(&mut at)? as usize;
    if rem_count > (bytes.len() - at) / 4 {
        return None;
    }
    let mut removals = Vec::with_capacity(rem_count);
    for _ in 0..rem_count {
        removals.push(take_u32(&mut at)?);
    }
    let upsert_count = take_u32(&mut at)? as usize;
    if upsert_count > (bytes.len() - at) / MIN_UPSERT_BYTES {
        return None;
    }
    let mut upserts = Vec::with_capacity(upsert_count);
    for _ in 0..upsert_count {
        let node = take_u32(&mut at)?;
        let start_x = take_f32(&mut at)?;
        let start_y = take_f32(&mut at)?;
        let end_x = take_f32(&mut at)?;
        let end_y = take_f32(&mut at)?;
        if ![start_x, start_y, end_x, end_y]
            .iter()
            .all(|v| v.is_finite())
        {
            return None;
        }
        let stop_count = take_u8(&mut at)? as usize;
        if !(2..=MAX_GRADIENT_STOPS).contains(&stop_count) || stop_count > (bytes.len() - at) / 8 {
            return None;
        }
        let mut stops = Vec::with_capacity(stop_count);
        let mut prev = 0.0f32;
        for _ in 0..stop_count {
            let pos = take_f32(&mut at)?;
            let argb = take_u32(&mut at)?;
            if !pos.is_finite() || !(0.0..=1.0).contains(&pos) || pos < prev {
                return None;
            }
            prev = pos;
            stops.push((pos, argb));
        }
        upserts.push(GradientTailRow {
            node,
            start_x,
            start_y,
            end_x,
            end_y,
            stops,
        });
    }
    Some((
        GradientTail {
            whole,
            removals,
            upserts,
        },
        at,
    ))
}

/// Decode an `EXGR` tail starting at its 4-byte magic. Returns `None` on mismatch or truncation.
pub fn decode_gradient_tail(bytes: &[u8]) -> Option<GradientTail> {
    decode_gradient_tail_prefix(bytes).map(|(tail, _)| tail)
}
