//! Styled measurement is linked only by the styled session constructor.
use super::*;
use exact_scene::{MeasureParagraph, MeasureRun, ResolvedStyle};
pub type StyledMeasure = unsafe extern "C" fn(
    *const MeasureRun,
    usize,
    *const MeasureParagraph,
    *const u8,
    usize,
    f32,
    *mut Metrics,
);
pub struct PlatformStyledMeasure(pub StyledMeasure);
fn bytes(arena: &mut Vec<u8>, text: &str) -> (u32, u32) {
    let range = (
        u32::try_from(arena.len()).expect("measurement arena exceeds u32"),
        u32::try_from(text.len()).expect("measurement string exceeds u32"),
    );
    arena.extend_from_slice(text.as_bytes());
    range
}
fn style(s: exact_scene::text::ResolvedStyle, arena: &mut Vec<u8>) -> ResolvedStyle {
    let (variations_offset, variations_count) = bytes(arena, &s.font_variations.css());
    let (features_offset, features_count) = bytes(arena, &s.font_features.css());
    ResolvedStyle {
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
        variations_offset,
        variations_count,
        features_offset,
        features_count,
    }
}
impl StyledPlatform for PlatformStyledMeasure {
    fn measure(&self, r: &Measurement<'_>) -> Metrics {
        self.request(r, false)
    }
    #[cfg(exact_native)]
    fn measure_single_line_field(&self, r: &Measurement<'_>) -> Metrics {
        self.request(r, true)
    }
}
/// Build the run and paragraph records for a synchronous Apple text callback.
/// The returned byte arena backs the ranges in both records.
pub fn styled_measurement(
    r: &Measurement<'_>,
    _single_line: bool,
) -> (Vec<MeasureRun>, MeasureParagraph, Vec<u8>, f32) {
    let mut arena = vec![];
    let runs: Vec<_> = r
        .runs
        .iter()
        .map(|run| {
            let (text_offset, text_count) = bytes(&mut arena, &run.text);
            MeasureRun {
                style: style(run.style, &mut arena),
                text_offset,
                text_count,
            }
        })
        .collect();
    let p = r.paragraph;
    let paragraph = MeasureParagraph {
        strut: style(p.strut, &mut arena),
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
        single_line_field: u32::from(_single_line),
    };
    use exact_scene::text::AxisOffer::{Definite, MaxContent, MinContent};
    use exact_schema::WhiteSpace::{Nowrap, Pre};
    let width = match r.width {
        Definite(0.) => 0.,
        Definite(w) => w,
        MinContent if matches!(p.white_space, Nowrap | Pre) => f32::INFINITY,
        // Existing callbacks see zero. UIKit uses the sign to distinguish
        // min-content from a definite zero without changing the callback.
        MinContent => -0.,
        MaxContent => f32::INFINITY,
    };
    (runs, paragraph, arena, width)
}

impl PlatformStyledMeasure {
    fn request(&self, r: &Measurement<'_>, single_line: bool) -> Metrics {
        let (runs, paragraph, arena, width) = styled_measurement(r, single_line);
        #[cfg(exact_apple_canvas)]
        let width = if r.width == exact_scene::text::AxisOffer::MinContent {
            let mut unwrapped = paragraph;
            unwrapped.whitespace = exact_schema::WhiteSpace::Pre as u32;
            unwrapped.clamp = 0;
            min_content::width(r, &runs, &arena, |parts, bytes| {
                min_content::advance(self.0, parts, &unwrapped, bytes)
            })
        } else {
            width
        };
        let mut result = Metrics {
            width: f32::NAN,
            height: f32::NAN,
            baseline: f32::NAN,
        };
        #[cfg(exact_apple_canvas)]
        if width.is_nan() {
            return result;
        }
        // The callback borrows all arrays only for this call.
        unsafe {
            (self.0)(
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
#[cfg(not(exact_core_product))]
impl Session {
    pub fn boot_styled<const OPEN: bool>(
        bytes: &[u8],
        id: u64,
        width: f32,
        height: f32,
        font: f32,
        measure: Box<dyn StyledPlatform>,
    ) -> Result<Self, String> {
        Self::boot_styled_inputs::<OPEN, true>(bytes, id, width, height, font, measure)
    }
    pub fn boot_styled_inputs<const OPEN: bool, const INPUTS: bool>(
        bytes: &[u8],
        id: u64,
        width: f32,
        height: f32,
        font: f32,
        measure: Box<dyn StyledPlatform>,
    ) -> Result<Self, String> {
        #[cfg(exact_apple_canvas)]
        {
            let _ = (bytes, id, width, height, font, measure);
            Err("create this product with its selected canvas constructor".into())
        }
        #[cfg(not(exact_apple_canvas))]
        Self::boot_core_styled(
            bytes,
            id,
            Viewport {
                width,
                height,
                font,
            },
            measure,
            OPEN,
        )
    }
    pub(crate) fn boot_styled_selected<const INPUTS: bool>(
        bytes: &[u8],
        id: u64,
        viewport: Viewport,
        measure: Box<dyn StyledPlatform>,
        links: crate::links::Registry,
    ) -> Result<Self, String> {
        #[cfg(exact_apple_canvas)]
        {
            let _ = (bytes, id, viewport, measure, links);
            Err("create this product with its selected canvas constructor".into())
        }
        #[cfg(not(exact_apple_canvas))]
        {
            #[cfg(not(exact_core_no_std))]
            links.check_session_bytes(bytes)?;
            let column = crate::core_product::COLUMN;
            #[allow(unused_mut)]
            let mut engine =
                crate::core_product::engine_styled(bytes, id, measure, viewport, column)?;
            #[cfg(not(target_os = "android"))]
            links.configure::<true>(&mut engine);
            Self::prepare(engine, links.open_at_creation)
        }
    }
}
/// # Safety
/// Same ownership as exact_session_create; the styled callback borrows its inputs.
pub unsafe fn create_styled<const INPUTS: bool>(
    (bytes, len): (*const u8, usize),
    id: u64,
    width: f32,
    height: f32,
    font: f32,
    measure: StyledMeasure,
    links: *mut c_void,
) -> *mut c_void {
    #[cfg(exact_core_product)]
    let open = links.is_null();
    #[cfg(not(exact_core_product))]
    let links = super::links::Registry::take(links);
    let result = if bytes.is_null() || len == 0 {
        Err("empty plan; embed a compiled plan".into())
    } else {
        let viewport = Viewport {
            width,
            height,
            font,
        };
        #[cfg(exact_core_product)]
        {
            Session::boot_core_styled(
                slice::from_raw_parts(bytes, len),
                id,
                viewport,
                Box::new(PlatformStyledMeasure(measure)),
                open,
            )
        }
        #[cfg(not(exact_core_product))]
        Session::boot_styled_selected::<INPUTS>(
            slice::from_raw_parts(bytes, len),
            id,
            viewport,
            Box::new(PlatformStyledMeasure(measure)),
            links,
        )
    };
    Box::into_raw(Box::new(result.unwrap_or_else(Session::failed))).cast()
}
#[macro_export]
macro_rules! styled_input_constructors {
    ($name:ident, $inputs:literal) => {
        /// # Safety
        /// Plan, callback and links have the ownership required by exact_session_create.
        #[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
        pub unsafe extern "C" fn $name(
            bytes: *const u8,
            len: usize,
            id: u64,
            width: f32,
            height: f32,
            font: f32,
            measure: $crate::StyledMeasure,
            links: *mut ::std::ffi::c_void,
        ) -> *mut ::std::ffi::c_void {
            $crate::create_styled::<$inputs>((bytes, len), id, width, height, font, measure, links)
        }
    };
}
styled_input_constructors!(exact_session_create_styled, false);

#[cfg(exact_apple_canvas)]
#[path = "../canvas/min_content.rs"]
mod min_content;
