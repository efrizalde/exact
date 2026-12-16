//! Resolved measurement facts, shared by the scene and the engine interface.
#[cfg(not(exact_core_no_std))]
pub use exact_schema::{
    AxisOffer, Markup, MarkupAtoms, Paragraph, TextMeasureRequest as Measurement, TextRun,
    TextStyle as ResolvedStyle, WhiteSpace,
};

#[cfg(exact_core_no_std)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AxisOffer {
    Definite(f32),
    MinContent,
    MaxContent,
}

#[cfg(exact_core_no_std)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ResolvedStyle {
    pub font_size: f32,
}

#[cfg(exact_core_no_std)]
#[derive(Clone, Copy, Debug)]
pub struct TextRun<'a> {
    pub text: &'a str,
    pub style: ResolvedStyle,
}

#[cfg(exact_core_no_std)]
impl<'a> TextRun<'a> {
    pub fn new(text: &'a str, style: ResolvedStyle) -> Self {
        Self { text, style }
    }
}

#[cfg(exact_core_no_std)]
#[derive(Clone, Copy, Debug)]
pub struct Measurement<'a> {
    pub runs: &'a [TextRun<'a>],
    pub width: AxisOffer,
}

/// A platform that measures ordered, resolved runs and paragraph.
pub trait StyledPlatform {
    fn measure(&self, request: &Measurement<'_>) -> crate::Metrics;

    /// Single-line editors may use a different control from a text area.
    fn measure_single_line_field(&self, request: &Measurement<'_>) -> crate::Metrics {
        self.measure_field(request)
    }

    /// The native editor may reserve more height than its text.
    fn measure_field(&self, request: &Measurement<'_>) -> crate::Metrics {
        self.measure(request)
    }
}
