//! The face a field is authored in. Without one the editor keeps
//! its plain Segoe UI 16px on a 22px pitch; with one, layout,
//! caret, selection, and composition all measure in that face at
//! its authored size and line-height.

use std::{any::Any, rc::Rc};
use windows::Win32::Graphics::DirectWrite::*;
use windows_core::{w, PCWSTR};

#[derive(Clone)]
pub struct Font {
    family: Vec<u16>,
    collection: Option<IDWriteFontCollection>,
    // The shipped files behind a custom collection, held for as
    // long as layouts measured from it live.
    #[allow(dead_code)]
    keepalive: Option<Rc<dyn Any>>,
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    /// Authored line pitch in points; `None` is the face's natural
    /// line height.
    pub line_height: Option<f32>,
    /// Authored letter-spacing, extra advance per glyph in points.
    pub spacing: f32,
}

impl PartialEq for Font {
    fn eq(&self, other: &Self) -> bool {
        self.family == other.family
            && self.collection == other.collection
            && self.size == other.size
            && self.weight == other.weight
            && self.italic == other.italic
            && self.line_height == other.line_height
            && self.spacing == other.spacing
    }
}

impl Font {
    /// A resolved family: its name, the custom collection it shipped
    /// in where it did, and that collection's keepalive. A family
    /// that neither shipped nor is installed arrives already
    /// resolved to its Windows fallback face.
    pub fn new(
        family: &str,
        collection: Option<IDWriteFontCollection>,
        keepalive: Option<Rc<dyn Any>>,
        size: f32,
        weight: u16,
        italic: bool,
        line_height: Option<f32>,
        spacing: f32,
    ) -> Self {
        Self {
            family: family.encode_utf16().chain([0]).collect(),
            collection,
            keepalive,
            size: if size.is_finite() && size > 0. {
                size
            } else {
                16.
            },
            weight: if weight == 0 { 400 } else { weight },
            italic,
            line_height: line_height.filter(|h| h.is_finite() && *h > 0.),
            spacing: if spacing.is_finite() { spacing } else { 0. },
        }
    }

    /// The line pitch in points before scaling: the authored
    /// line-height, else the plain editor's ratio. The layout
    /// itself measures the face's natural pitch where no
    /// line-height stands; this is for fitting a row in its box.
    pub fn pitch(&self) -> f32 {
        self.line_height.unwrap_or(self.size * 22. / 16.)
    }

    pub(super) fn format(
        &self,
        factory: &IDWriteFactory,
        scale: f32,
    ) -> windows_core::Result<IDWriteTextFormat> {
        unsafe {
            factory.CreateTextFormat(
                PCWSTR(self.family.as_ptr()),
                self.collection.as_ref(),
                DWRITE_FONT_WEIGHT(i32::from(self.weight)),
                if self.italic {
                    DWRITE_FONT_STYLE_ITALIC
                } else {
                    DWRITE_FONT_STYLE_NORMAL
                },
                DWRITE_FONT_STRETCH_NORMAL,
                self.size * scale,
                w!(""),
            )
        }
    }
}
