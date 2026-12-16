use super::*;

/// Session-owned styled text measurement callback carrying an opaque context pointer
/// (allocated and freed strictly on the worker thread — zero global state, `P12`).
pub type WorkerStyledMeasure = unsafe extern "C" fn(
    *mut c_void,
    *const exact_scene::MeasureRun,
    usize,
    *const exact_scene::MeasureParagraph,
    *const u8,
    usize,
    f32,
    *mut Metrics,
);
pub type WorkerPlainMeasure =
    unsafe extern "C" fn(*mut c_void, *const u8, usize, f32, f32, *mut Metrics);
pub type WorkerCtxCreate = unsafe extern "C" fn() -> *mut c_void;
pub type WorkerCtxDrop = unsafe extern "C" fn(*mut c_void);

pub(super) struct ContextStyledMeasure {
    pub(super) ctx: *mut c_void,
    pub(super) measure: WorkerStyledMeasure,
    pub(super) drop_fn: WorkerCtxDrop,
}

impl Drop for ContextStyledMeasure {
    fn drop(&mut self) {
        if !self.ctx.is_null() {
            unsafe { (self.drop_fn)(self.ctx) };
            self.ctx = ptr::null_mut();
        }
    }
}

impl StyledPlatform for ContextStyledMeasure {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let mut arena = Vec::new();
        let push = |arena: &mut Vec<u8>, text: &str| -> (u32, u32) {
            let off = arena.len() as u32;
            let len = text.len() as u32;
            arena.extend_from_slice(text.as_bytes());
            (off, len)
        };
        let to_style = |s: exact_scene::text::ResolvedStyle, arena: &mut Vec<u8>| {
            let (vo, vc) = push(arena, &s.font_variations.css());
            let (fo, fc) = push(arena, &s.font_features.css());
            exact_scene::ResolvedStyle {
                size: s.font_size,
                weight: s.font_weight.into(),
                slant: s.font_style as u32,
                stretch: s.font_stretch,
                optical: s.font_optical_sizing as u32,
                family: s.font_family.into(),
                line_height_set: u32::from(s.line_height.is_some()),
                line_height: s.line_height.unwrap_or(0.),
                spacing: s.letter_spacing,
                numeric: s.font_variant_numeric.into(),
                ligatures: s.font_variant_ligatures.into(),
                bold: u32::from(s.bold_text),
                variations_offset: vo,
                variations_count: vc,
                features_offset: fo,
                features_count: fc,
            }
        };
        let runs: Vec<_> = r
            .runs
            .iter()
            .map(|run| {
                let (to, tc) = push(&mut arena, &run.text);
                exact_scene::MeasureRun {
                    style: to_style(run.style, &mut arena),
                    text_offset: to,
                    text_count: tc,
                }
            })
            .collect();
        let p = r.paragraph;
        let paragraph = exact_scene::MeasureParagraph {
            strut: to_style(p.strut, &mut arena),
            markup: p.markup as u32,
            direction: p.direction as u32,
            alignment: p.text_align as u32,
            clamp: p.line_clamp,
            overflow: p.text_overflow as u32,
            wrap: p.overflow_wrap as u32,
            whitespace: p.white_space as u32,
            wrap_style: p.text_wrap_style as u32,
            indent: p.text_indent,
            hyphens: p.hyphens as u32,
            trim: p.text_box_trim as u32,
            edge: p.text_box_edge as u32,
            #[cfg(exact_native)]
            single_line_field: 0,
        };
        let width = match r.width {
            exact_scene::text::AxisOffer::Definite(w) => w,
            exact_scene::text::AxisOffer::MinContent => 0.,
            exact_scene::text::AxisOffer::MaxContent => f32::INFINITY,
        };
        let mut result = Metrics {
            width: f32::NAN,
            height: f32::NAN,
            baseline: f32::NAN,
        };
        unsafe {
            (self.measure)(
                self.ctx,
                runs.as_ptr(),
                runs.len(),
                &paragraph,
                arena.as_ptr(),
                arena.len(),
                width,
                &mut result,
            )
        };
        result
    }
}
