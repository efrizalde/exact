//! The host's text receipt in points.
use super::*;
use alloc::rc::Rc;

/// Round a nonnegative point length to the signed layout grid, checking its range.
pub fn point_units(v: f32) -> Result<i32, CoreFault> {
    let scaled = f64::from(v) * 64. + 0.5;
    (v >= 0. && scaled < f64::from(i32::MAX) + 1.)
        .then_some(scaled as i32)
        .ok_or(CoreFault::OutOfBounds)
}

/// Resolve a node's host text measurement inputs from its kind and computed style.
pub fn font_size(kind: LayoutKind, style: &ComputedStyle) -> FontSize {
    let points = style.text.size(style.font_size);
    let start = style.text.start;
    let field = matches!(kind, LayoutKind::Field | LayoutKind::TextArea);
    let ws = style.white_space().min(4);
    let to = style.text_overflow().min(1);
    FontSize {
        units: style.font_size,
        point_bits: points.to_bits(),
        direction: style.direction,
        alignment: style.text.alignment,
        flags: u8::from(field) | (ws << 1) | (to << 4) | (u8::from(kind == LayoutKind::Field) << 5),
        weight: match (style.text.weight, start.weight) {
            (0, 0) => 400,
            (0, start) => start,
            (own, _) => own,
        },
        leading_bits: start.line_height(points).map_or(u32::MAX, f32::to_bits),
        face: style.text.face,
    }
}

/// One styled run inside a multi-run Tier-1 `TextRequest` (LLP 1186.005 D1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextRunSpan<'a> {
    pub text: &'a str,
    pub size: f32,
    pub weight: u16,
    pub face: crate::style_ir::TextFace,
    pub leading: Option<f32>,
    pub letter_spacing: f32,
    /// Optional packed `0xRRGGBBAA` ink color (`0` = inherit paragraph ink).
    pub color_rgba: u32,
    /// Optional decoration bitmask (`1` = underline, `2` = line-through).
    pub decorations: u8,
}

/// Owned styled run stored on a multi-run Tier-1 measured leaf (LLP 1186.005 D1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OwnedTextRun {
    /// Resolved wire code, before the paragraph chooses where to wrap.
    pub whitespace: u8,
    pub text: alloc::string::String,
    pub size: f32,
    pub weight: u16,
    pub face: crate::style_ir::TextFace,
    pub leading: Option<f32>,
    pub letter_spacing: f32,
    /// Optional packed `0xRRGGBBAA` ink color (`0` = inherit paragraph ink).
    pub color_rgba: u32,
    /// Optional decoration bitmask (`1` = underline, `2` = line-through).
    pub decorations: u8,
}

/// What a point-space host measures: the text, its resolved style and the offered width,
/// infinite for an unwrapped measurement. When `runs` is non-empty, each entry carries an
/// inline run's text and style override over the paragraph defaults.
pub struct TextRequest<'a> {
    pub text: &'a str,
    pub runs: &'a [TextRunSpan<'a>],
    pub size: f32,
    pub weight: u16,
    pub direction: Direction,
    /// One plus the format-6 text alignment, or zero for the initial value.
    pub alignment: u8,
    pub field: bool,
    pub single_line_field: bool,
    pub markdown: bool,
    pub white_space: u8,
    pub text_overflow: u8,
    pub face: crate::style_ir::TextFace,
    pub typography: crate::style_ir::TypographyRows,
    pub leading: Option<f32>,
    pub width: f32,
    pub min_content: bool,
}
pub type MeasurePoints = Rc<dyn Fn(&TextRequest<'_>) -> [f32; 3]>;

pub(super) struct PlatformText(pub MeasurePoints);
impl TextMeasurer for PlatformText {
    fn min_content(&self, text: &str, font: MeasureFont<'_>) -> Result<Measurement, CoreFault> {
        self.read(text, font, 0., true).map(|m| m.0)
    }
    fn point_geometry(&self) -> bool {
        true
    }
    fn receipt(
        &self,
        text: &str,
        font: MeasureFont<'_>,
        width: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        self.read(text, font, points(width), false)
    }
    fn unwrapped(
        &self,
        text: &str,
        font: MeasureFont<'_>,
        _: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        self.read(text, font, f32::INFINITY, false)
    }
    fn field_receipt(
        &self,
        multiline: bool,
        font: MeasureFont<'_>,
        width: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        self.unwrapped(FIELD_SAMPLES[usize::from(multiline)], font, width)
    }
}
impl PlatformText {
    fn read(
        &self,
        text: &str,
        font: MeasureFont<'_>,
        offer: f32,
        min_content: bool,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        let size = font.size;
        let typography = font.typography.copied().unwrap_or_default();
        #[cfg(exact_host_appkit)]
        let (typography, displayed) =
            runs::mac_measure_text(font.runs.unwrap_or_default(), typography);
        let run_spans: alloc::vec::Vec<TextRunSpan<'_>> = match font.runs {
            Some(runs) if !runs.is_empty() => runs
                .iter()
                .enumerate()
                .map(|(_index, r)| TextRunSpan {
                    #[cfg(not(exact_host_appkit))]
                    text: r.text.as_str(),
                    #[cfg(exact_host_appkit)]
                    text: displayed.get(_index).unwrap_or(&r.text).as_str(),
                    size: r.size,
                    weight: r.weight,
                    face: r.face,
                    leading: r.leading,
                    letter_spacing: r.letter_spacing,
                    color_rgba: r.color_rgba,
                    decorations: r.decorations,
                })
                .collect(),
            _ => alloc::vec::Vec::new(),
        };
        let p = (self.0)(&TextRequest {
            text,
            runs: &run_spans,
            size: size.points(),
            weight: size.weight,
            direction: size.direction,
            alignment: size.alignment,
            field: size.field(),
            single_line_field: size.flags & 32 != 0,
            markdown: size.flags & 64 != 0,
            white_space: size.white_space(),
            text_overflow: size.text_overflow(),
            leading: size.leading(),
            face: size.face,
            typography,
            width: offer,
            min_content,
        });
        if p[2] > p[1] {
            return Err(CoreFault::OutOfBounds);
        }
        Ok((
            Measurement {
                width: point_units(p[0])?,
                height: point_units(p[1])?,
                baseline: point_units(p[2])?,
            },
            Some(p),
        ))
    }
}

pub(super) fn points(n: i32) -> f32 {
    n as f32 / 64.
}

/// Point-space frame and first baseline. Retained for scene wire compatibility;
/// the delegated 1/64 px solvers always emit exact grid frames (`None`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointFrame([u32; 4], core::num::NonZeroU32);
impl PointFrame {
    // A finite baseline cannot have all bits set. Its complement leaves zero
    // available for an absent point-space frame without an extra word per row.
    pub(crate) fn bits(self) -> [u32; 5] {
        let [x, y, w, h] = self.0;
        [x, y, w, h, !self.1.get()]
    }
    fn fixed(rect: Rect, baseline: i32) -> [f32; 5] {
        [rect.x, rect.y, rect.width, rect.height, baseline].map(points)
    }
    pub(super) fn unpack(precise: Option<Self>, rect: Rect, baseline: i32) -> [f32; 5] {
        precise.map_or_else(
            || Self::fixed(rect, baseline),
            |v| v.bits().map(f32::from_bits),
        )
    }
}
impl LayoutOutput {
    pub fn points(&self) -> [f32; 5] {
        PointFrame::unpack(self.precise, self.rect, self.baseline)
    }
}

/// Hosts read local frames in points.
impl crate::CoreSession {
    pub fn host_frame(&self, row: &crate::scene_delta::TextNode) -> [f32; 4] {
        row.frame()
    }
}

/// A text's length as `white-space: nowrap` joins it into one line: each run of spaces,
/// tabs and line breaks is one space, and white space at the line's ends is dropped.
/// Text can be pushed in parts split at character boundaries.
#[derive(Clone, Copy, Debug, Default)]
pub struct Collapsed {
    chars: usize,
    words: usize,
    in_word: bool,
}
impl Collapsed {
    pub fn push(&mut self, part: &str) {
        for c in part.chars() {
            if matches!(c, ' ' | '\t' | '\n' | '\r') {
                self.in_word = false;
            } else {
                self.chars += 1;
                self.words += usize::from(!self.in_word);
                self.in_word = true;
            }
        }
    }

    pub fn length(&self) -> usize {
        self.chars + self.words.saturating_sub(1)
    }
}

/// The grid's lines at one offered width: each line is `advance` per character, wrapped at
/// `wrap` characters, and clamped to the typography's line count.
pub(super) struct GridLines {
    font_size: i32,
    advance: i32,
    width: i32,
    wrap: Option<usize>,
    pub(super) nowrap: bool,
    clamp: u32,
    widest: usize,
    lines: usize,
}
impl GridLines {
    pub(super) fn new(font: MeasureFont<'_>, width: i32) -> Self {
        let font_size = font.size.units;
        let rows = font.typography.copied().unwrap_or_default();
        // Letter spacing follows every character, in pixels; the grid is in sixty-fourths.
        let spacing = (f32::from_bits(rows.spacing) * 64.) as i32;
        let advance = (font_size / 2).saturating_add(spacing).max(1);
        // `nowrap` and `pre` have no soft wrap opportunity; `nowrap` also joins its lines.
        let wraps = !matches!(rows.whitespace, WHITE_SPACE_NOWRAP | WHITE_SPACE_PRE);
        Self {
            font_size,
            advance,
            width,
            wrap: wraps.then(|| (width / advance).max(1) as usize),
            nowrap: rows.whitespace == WHITE_SPACE_NOWRAP,
            clamp: rows.clamp,
            widest: 0,
            lines: 0,
        }
    }

    /// `count` lines of `length` characters each.
    pub(super) fn line(&mut self, length: usize, count: usize) -> Result<(), CoreFault> {
        let wrap = self.wrap.unwrap_or(usize::MAX);
        self.widest = self.widest.max(length.min(wrap));
        self.lines = (length.max(1).div_ceil(wrap))
            .checked_mul(count)
            .and_then(|n| self.lines.checked_add(n))
            .ok_or(CoreFault::IntegerOverflow)?;
        Ok(())
    }

    pub(super) fn finish(self) -> Result<Measurement, CoreFault> {
        let lines = match self.clamp {
            0 => self.lines,
            clamp => self.lines.min(clamp as usize),
        };
        let widest = mul(usize_i32(self.widest)?, self.advance)?;
        Ok(Measurement {
            width: match self.wrap {
                Some(_) => widest.min(self.width),
                None => widest,
            },
            height: mul(usize_i32(lines)?, self.font_size)?,
            baseline: self.font_size - self.font_size / 4,
        })
    }
}

fn usize_i32(n: usize) -> Result<i32, CoreFault> {
    i32::try_from(n).map_err(|_| CoreFault::IntegerOverflow)
}
