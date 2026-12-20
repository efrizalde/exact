//! A field offered to a native painter in its authored face.

use crate::frame::{Clip, Rect};
use exact_core_engine::TerminalNodeMeta;

/// A field's authored face, as the companion resolved it. The
/// defaults are the plain field's: 16px regular in the generic
/// stack, natural pitch, no extra spacing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldStyle {
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    pub rtl: bool,
    /// Plan font stack index (0 = system-ui).
    pub family: u16,
    /// Authored line pitch in points; `None` is the face's natural
    /// line height.
    pub line_height: Option<f32>,
    /// Authored letter-spacing, extra advance per glyph in points.
    pub spacing: f32,
}

impl Default for FieldStyle {
    fn default() -> Self {
        Self {
            size: 16.,
            weight: 400,
            italic: false,
            rtl: false,
            family: 0,
            line_height: None,
            spacing: 0.,
        }
    }
}

impl FieldStyle {
    pub(crate) fn of(meta: Option<&TerminalNodeMeta>) -> Self {
        let paragraph = meta.and_then(|m| m.paragraph);
        Self {
            size: paragraph.map(|p| p.size).filter(|&s| s > 0.).unwrap_or(16.),
            weight: paragraph
                .map(|p| p.weight)
                .filter(|&w| w > 0)
                .unwrap_or(400),
            italic: meta.is_some_and(|m| m.font_slant != 0),
            rtl: paragraph.and_then(|p| p.rtl).unwrap_or(false),
            family: paragraph.map(|p| p.family).unwrap_or(0),
            line_height: paragraph.and_then(|p| p.line_height),
            spacing: paragraph.map_or(0., |p| p.spacing),
        }
    }
}

/// One decoration span over a field's shown text, colours already
/// resolved to the scheme side its ground took. Offsets are UTF-16
/// units into the shown text.
#[derive(Clone, Copy, Debug)]
pub struct FieldSpan {
    pub start: u32,
    pub end: u32,
    pub background: Option<u32>,
    pub color: Option<u32>,
    pub underline: bool,
    pub strike: bool,
}

/// A field's text in paint order, after its ground and frame: the
/// shown value (placeholder or secure mask where those stand), its
/// caret, selection, IME composition, and decoration spans. Offsets
/// are character offsets into `text`. A native painter that takes
/// the field measures and paints all of it in the authored face, so
/// caret, selection, and composition follow the painted glyphs;
/// declining leaves the bitmap strike and its fixed pitch.
#[derive(Clone, Copy)]
pub struct Field<'a> {
    pub id: u32,
    pub text: &'a str,
    pub rect: Rect,
    pub clip: Clip,
    pub ink: u32,
    pub style: FieldStyle,
    /// The caret's character offset, where this field holds it.
    pub caret: Option<usize>,
    pub caret_ink: u32,
    /// The selection's character range, highlighted under the text.
    pub selection: Option<(usize, usize)>,
    pub selection_ink: u32,
    /// The IME composition's character range, underlined.
    pub composition: Option<(usize, usize)>,
    pub spans: &'a [FieldSpan],
}

/// The caret's place in a field's authored face: the text, the
/// caret's character offset, and the face give its x from the
/// text's left edge, its line's top, and its line height, in
/// layout pixels. `None` leaves the bitmap strike's measure, as a
/// declined field paint does.
pub type FieldAdvance = Box<dyn Fn(&str, usize, FieldStyle) -> Option<(f32, f32, f32)>>;

