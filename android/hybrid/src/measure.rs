//! Android Tier-1 styled text measurement trait, session-local cache, and fallback double (`P12`).
use exact_engine_api::{Measurement, Metrics, StyledPlatform};
use exact_scene::text::{AxisOffer, ResolvedStyle, WhiteSpace};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// Maximum cached styled text measurement entries per session.
const MEASURE_CACHE_CAP: usize = 4096;
// The requests kept at capacity leave at least three quarters of the table free.
const RECENT: u32 = MEASURE_CACHE_CAP as u32 / 4;

/// Platform text measurer passed from Android (or a hostless test double).
pub trait AndroidMeasure: 'static {
    fn measure(
        &self,
        text: &str,
        font_size: f32,
        font_weight: u16,
        line_height: f32,
        tabular_nums: bool,
        max_width: f32,
    ) -> Metrics;

    /// Extended measurement including `font_family` stack ordinal and `italic` flag.
    /// Defaults to delegating to [`AndroidMeasure::measure`] for hostless doubles.
    #[allow(clippy::too_many_arguments)]
    fn measure_styled(
        &self,
        text: &str,
        size: f32,
        weight: u16,
        _font_family: u16,
        _italic: bool,
        line_height: f32,
        tabular: bool,
        max_width: f32,
    ) -> Metrics {
        self.measure(text, size, weight, line_height, tabular, max_width)
    }

    /// The on-device measurer uses every run. Hostless adapters keep their single-style fallback.
    fn measure_paragraph(
        &self,
        text: &str,
        style: ResolvedStyle,
        _runs: &[u8],
        max_width: f32,
    ) -> Metrics {
        self.measure_styled(
            text,
            style.font_size,
            style.font_weight,
            style.font_family,
            style.font_style as u8 != 0,
            style.line_height.unwrap_or(0.0),
            style.font_variant_numeric & 1 != 0,
            max_width,
        )
    }

    /// Device layouts apply the limit while shaping. Hostless adapters use one line of the same style.
    fn measure_lines(
        &self,
        text: &str,
        style: ResolvedStyle,
        runs: &[u8],
        max_width: f32,
        max_lines: u32,
    ) -> Metrics {
        let mut metrics = self.measure_paragraph(text, style, runs, max_width);
        if max_lines > 1 {
            let line = self.measure_paragraph("M", style, &[], f32::INFINITY);
            metrics.height = metrics.height.min(line.height * max_lines as f32);
            metrics.baseline = metrics.baseline.min(metrics.height);
        }
        metrics
    }
}

/// Deterministic fallback measurer for hostless unit tests.
pub struct FixedMeasure;

impl AndroidMeasure for FixedMeasure {
    fn measure(
        &self,
        text: &str,
        font_size: f32,
        _font_weight: u16,
        line_height: f32,
        _tabular_nums: bool,
        max_width: f32,
    ) -> Metrics {
        let natural = text.chars().count() as f32 * font_size * 0.55;
        let explicit = line_height.is_finite() && line_height > 0.0;
        let line_h = explicit.then_some(line_height).unwrap_or(font_size * 1.25);
        let (width, height) = if max_width.is_finite() && max_width > 0.0 && natural > max_width {
            (max_width, (natural / max_width).ceil().max(1.0) * line_h)
        } else if max_width.is_finite() {
            (natural.min(max_width.max(0.0)), line_h)
        } else {
            (natural, line_h)
        };
        let raw = font_size
            + if explicit {
                (line_h - font_size * 1.25) * 0.5
            } else {
                0.0
            };
        let baseline = if raw.is_finite() && height.is_finite() && height > 0.0 {
            raw.clamp(0.0, height)
        } else {
            0.0
        };
        Metrics::new(width, height, baseline)
    }
}

pub(crate) fn line_limit(whitespace: u32, clamp: u32) -> u32 {
    if whitespace == WhiteSpace::Nowrap as u32 {
        1
    } else {
        clamp.min(i32::MAX as u32)
    }
}

#[derive(PartialEq, Eq)]
struct MeasureKey<'a> {
    text: Cow<'a, str>,
    #[cfg(any(feature = "inline-text", not(exact_native)))]
    runs: Vec<u8>,
    size_bits: u32,
    weight: u16,
    family: u16,
    italic: bool,
    line_bits: u32,
    tabular: bool,
    width_bits: u32,
    max_lines: u32,
}

impl Hash for MeasureKey<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        // The line limit fits 31 bits. Hash every text byte even when the length exceeds 31 bits.
        state.write_u64(u64::from(self.size_bits) << 32 | u64::from(self.width_bits));
        state.write_u64(
            u64::from(self.line_bits) << 32 | u64::from(self.family) << 16 | u64::from(self.weight),
        );
        let counts = (self.text.len() as u64) << 33 | u64::from(self.max_lines) << 2;
        state.write_u64(counts | u64::from(self.italic) << 1 | u64::from(self.tabular));
        state.write(self.text.as_bytes());
        #[cfg(any(feature = "inline-text", not(exact_native)))]
        self.runs.hash(state);
    }
}

pub(crate) struct CachedMeasure<M: AndroidMeasure> {
    inner: M,
    cache: RefCell<HashMap<MeasureKey<'static>, (Metrics, Cell<u32>)>>,
    clock: Cell<u32>,
    last_hit: Cell<u32>,
}

impl<M: AndroidMeasure> CachedMeasure<M> {
    pub(crate) fn new(inner: M) -> Self {
        Self {
            inner,
            cache: RefCell::new(HashMap::new()),
            clock: Cell::new(0),
            last_hit: Cell::new(0),
        }
    }

    fn cached(&self, r: &Measurement<'_>, max_width: f32, max_lines: u32) -> Metrics {
        let mut runs = Vec::new();
        let (mut combined, style) =
            if cfg!(any(feature = "inline-text", not(exact_native))) && r.runs.len() > 1 {
                let mut combined = String::new();
                let mut end = 0u32;
                for run in r.runs {
                    combined.push_str(&run.text);
                    // Android spans index UTF-16 code units. The same bytes key the cache
                    // and reach TextMeasurer, so changing a later run invalidates the measure.
                    end += run.text.encode_utf16().count() as u32;
                    let style = run.style;
                    runs.extend_from_slice(&end.to_le_bytes());
                    runs.extend_from_slice(&style.font_size.to_le_bytes());
                    runs.extend_from_slice(&style.font_weight.to_le_bytes());
                    runs.extend_from_slice(&style.font_family.to_le_bytes());
                    runs.push(style.font_style as u8);
                    runs.push(style.font_variant_numeric & 1);
                }
                (Cow::Owned(combined), r.paragraph.strut)
            } else {
                r.runs.first().map_or_else(
                    || (Cow::Borrowed(""), r.paragraph.strut),
                    |run| (Cow::Borrowed(run.text.as_ref()), run.style),
                )
            };
        // Preserve the UTF-16 offsets already recorded for inline runs.
        if max_lines == 1 && combined.contains(['\n', '\r']) {
            combined = Cow::Owned(combined.replace(['\n', '\r'], " "));
        }
        let key = MeasureKey {
            text: combined,
            #[cfg(any(feature = "inline-text", not(exact_native)))]
            runs,
            size_bits: style.font_size.to_bits(),
            weight: style.font_weight,
            family: style.font_family,
            italic: style.font_style as u8 != 0,
            line_bits: style.line_height.unwrap_or(0.0).to_bits(),
            tabular: style.font_variant_numeric & 1 != 0,
            width_bits: max_width.to_bits(),
            max_lines,
        };
        let now = self.clock.get().checked_add(1).unwrap_or_else(|| {
            // Rebase the last window without making old entries look recent.
            let offset = u32::MAX - RECENT;
            self.last_hit
                .set(self.last_hit.get().saturating_sub(offset));
            for (_, used) in self.cache.borrow().values() {
                used.set(used.get().saturating_sub(offset));
            }
            RECENT + 1
        });
        self.clock.set(now);
        if let Some((cached, used)) = self.cache.borrow().get(&key) {
            used.set(now);
            self.last_hit.set(now);
            return *cached;
        }
        #[cfg(any(feature = "inline-text", not(exact_native)))]
        let runs = &key.runs;
        let metrics =
            self.inner
                .measure_lines(&key.text, style, runs.as_slice(), max_width, max_lines);
        // An adapter may have requested other measurements in the meantime.
        let now = self.clock.get();
        let mut map = self.cache.borrow_mut();
        if map.len() >= MEASURE_CACHE_CAP {
            if now - self.last_hit.get() <= RECENT {
                map.retain(|_, (_, used)| now - used.get() <= RECENT);
            } else {
                map.clear();
            }
        }
        let owned = MeasureKey {
            text: Cow::Owned(key.text.into_owned()),
            ..key
        };
        map.insert(owned, (metrics, Cell::new(now)));
        metrics
    }
}

impl<M: AndroidMeasure> StyledPlatform for CachedMeasure<M> {
    fn measure(&self, r: &Measurement<'_>) -> Metrics {
        // A clamp limits the displayed lines but leaves min-content breakable.
        let p = &r.paragraph;
        let limit = line_limit(p.white_space as u32, p.line_clamp);
        let nowrap = p.white_space == WhiteSpace::Nowrap;
        match r.width {
            AxisOffer::MinContent if !nowrap => self.cached(r, 0., 0),
            AxisOffer::Definite(w) if limit != 1 => self.cached(r, w, limit),
            AxisOffer::Definite(w) => {
                let mut line = self.cached(r, f32::INFINITY, 1);
                line.width = line.width.min(w.max(0.0));
                line
            }
            _ => self.cached(r, f32::INFINITY, limit),
        }
    }
}

#[cfg(test)]
mod tests;
