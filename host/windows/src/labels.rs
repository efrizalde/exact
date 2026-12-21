//! DirectWrite layout for software and device painting (LLP 1197 D3–D4).
mod field;
mod fonts;
#[cfg(feature = "quads")]
pub mod hardware;
use display::{
    frame::{Clip, Grid},
    paint::{finish, Label, Native, Quad, View},
    Frame, Rect,
};
use exact_scene::{
    text::{AxisOffer, Measurement, StyledPlatform, WhiteSpace},
    Metrics, TextStyle,
};
use fonts::Fonts;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
};
use windows::{
    core::{w, Interface, Result, HRESULT, PCWSTR},
    Win32::{
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::*,
        },
        System::Com::*,
    },
};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone)]
pub struct Measurer {
    factory: IDWriteFactory,
    fonts: Rc<Fonts>,
    failure: Rc<Cell<Option<HRESULT>>>,
    /// The last field layout a caret was measured in.
    caret_cache: Rc<RefCell<Option<(String, display::paint::FieldStyle, IDWriteTextLayout)>>>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Style {
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    /// A Markdown link's underline, set on its range in the layout.
    pub underline: bool,
    /// A Markdown strikethrough, set on its range in the layout.
    pub strike: bool,
    pub rtl: bool,
    pub space: WhiteSpace,
    /// Plan font stack index (0 = system-ui); see `fonts`.
    pub family: u16,
    /// Authored line pitch in points; `None` is the face's natural
    /// line height.
    pub line_height: Option<f32>,
    /// Authored letter-spacing: extra advance after each glyph, in
    /// points. Zero is natural spacing.
    pub spacing: f32,
    /// Extra advance before each glyph, in points. Only the first
    /// glyph of an inline-code span carries it: the chip's left
    /// padding, in the advance so wrap and paint agree.
    pub leading: f32,
    /// `line-clamp`: at most this many lines, the last ellipsized.
    /// Zero is unclamped.
    pub clamp: u32,
}

fn content(text: &str, space: WhiteSpace) -> Vec<u16> {
    if matches!(space, WhiteSpace::Pre | WhiteSpace::PreWrap) {
        return text.encode_utf16().collect();
    }
    let mut chars = Vec::with_capacity(text.len());
    let lines = text.split(|ch| space == WhiteSpace::PreLine && ch == '\n');
    for (i, line) in lines.enumerate() {
        if i != 0 {
            chars.push(10);
        }
        for (j, word) in line.split_ascii_whitespace().enumerate() {
            if j != 0 {
                chars.push(32);
            }
            chars.extend(word.encode_utf16());
        }
    }
    chars
}

/// `content` over styled runs: the same whitespace collapsing, with
/// each run's surviving UTF-16 range kept so its face can be set on
/// exactly its glyphs, tagged with the run it came from. A collapsed
/// separator space keeps the face of the run that supplied the
/// whitespace, so a styled run after it starts at its first glyph.
fn content_runs(
    runs: &[(&str, Style)],
    space: WhiteSpace,
) -> (Vec<u16>, Vec<(u32, u32, Style, usize)>) {
    let mut chars = Vec::new();
    let mut ranges = Vec::with_capacity(runs.len());
    if matches!(space, WhiteSpace::Pre | WhiteSpace::PreWrap) {
        for (index, (text, style)) in runs.iter().enumerate() {
            let start = chars.len() as u32;
            chars.extend(text.encode_utf16());
            ranges.push((start, chars.len() as u32 - start, *style, index));
        }
        return (chars, ranges);
    }
    let mut started = false;
    let mut pending: Option<(Style, usize)> = None;
    for (index, (text, style)) in runs.iter().enumerate() {
        let mut start = None;
        for ch in text.chars() {
            if space == WhiteSpace::PreLine && ch == '\n' {
                chars.push(10);
                started = false;
                pending = None;
            } else if ch.is_ascii_whitespace() {
                if started && pending.is_none() {
                    pending = Some((*style, index));
                }
            } else {
                if let Some((supplier, from)) = pending.take() {
                    let at = chars.len() as u32;
                    chars.push(32);
                    if start.is_none() {
                        // The separator itself is never underlined
                        // or struck, even where its run is a link or
                        // struck text.
                        let supplier = Style {
                            underline: false,
                            strike: false,
                            ..supplier
                        };
                        ranges.push((at, 1, supplier, from));
                    }
                }
                if start.is_none() {
                    start = Some(chars.len() as u32);
                }
                started = true;
                let mut units = [0; 2];
                chars.extend_from_slice(ch.encode_utf16(&mut units));
            }
        }
        if let Some(start) = start {
            ranges.push((start, chars.len() as u32 - start, *style, index));
        }
    }
    (chars, ranges)
}

/// Split displayed text at its styled Markdown spans (UTF-16
/// ranges), marking each part with its span or none for prose.
/// Spans outside the text, ending inside a surrogate pair, or
/// overlapping an earlier span are dropped; a later valid span
/// still applies.
fn split_markdown_spans<'a>(
    text: &'a str,
    spans: &[exact_core_engine::MarkdownSpan],
) -> Vec<(&'a str, Option<exact_core_engine::MarkdownSpan>)> {
    let byte_at = |units: u32| {
        let mut at = 0u32;
        for (byte, ch) in text.char_indices() {
            if at == units {
                return Some(byte);
            }
            at += ch.len_utf16() as u32;
        }
        (at == units).then_some(text.len())
    };
    let mut parts = Vec::new();
    let mut from = 0u32;
    for span in spans {
        if span.start < from || span.end <= span.start {
            continue;
        }
        let (Some(a), Some(b), Some(c)) = (byte_at(from), byte_at(span.start), byte_at(span.end))
        else {
            continue;
        };
        if a < b {
            parts.push((&text[a..b], None));
        }
        parts.push((&text[b..c], Some(span.clone())));
        from = span.end;
    }
    if let Some(a) = byte_at(from) {
        if a < text.len() {
            parts.push((&text[a..], None));
        }
    }
    parts
}

/// The link colour for ink of the given packed RGBA. A strongly
/// coloured ink is the node's authored colour and stands; neutral
/// ink takes the reader's light or dark link blue, chosen by the
/// ink's luminance so a dark scheme's pale ink takes the pale blue.
fn link_colour(ink: u32) -> D2D1_COLOR_F {
    let [r, g, b, _] = ink.to_be_bytes().map(u32::from);
    let spread = r.max(g).max(b) - r.min(g).min(b);
    let [r, g, b] = if spread > 40 {
        [r, g, b]
    } else if (r * 299 + g * 587 + b * 114) / 1000 > 128 {
        [0x40, 0x9c, 0xff]
    } else {
        [0x00, 0x66, 0xcc]
    };
    D2D1_COLOR_F {
        r: r as f32 / 255.,
        g: g as f32 / 255.,
        b: b as f32 / 255.,
        a: 1.,
    }
}

/// The muted colour for quoted text and marker glyphs, from the
/// ink as `link_colour` reads it: neutral ink takes the scheme's
/// grey (pale ink on a dark scheme the paler grey), and a strongly
/// coloured ink is mixed halfway to that grey so an authored colour
/// stays itself, quieter.
fn muted_colour(ink: u32) -> D2D1_COLOR_F {
    let [r, g, b, _] = ink.to_be_bytes().map(u32::from);
    let spread = r.max(g).max(b) - r.min(g).min(b);
    let grey = if (r * 299 + g * 587 + b * 114) / 1000 > 128 {
        0x9c
    } else {
        0x6b
    };
    let mix = |v: u32| {
        if spread > 40 {
            (v + grey) / 2
        } else {
            grey
        }
    };
    D2D1_COLOR_F {
        r: mix(r) as f32 / 255.,
        g: mix(g) as f32 / 255.,
        b: mix(b) as f32 / 255.,
        a: 1.,
    }
}

impl Style {
    /// A format in the Windows face for the style's generic stack,
    /// for callers without the plan's shipped fonts.
    pub fn format(&self, factory: &IDWriteFactory) -> Result<IDWriteTextFormat> {
        let name = match self.family {
            3 => w!("Georgia"),
            4 => w!("Times New Roman"),
            5 | 6 => w!("Consolas"),
            _ => w!("Segoe UI"),
        };
        self.format_with(factory, name, None)
    }

    fn format_with(
        &self,
        factory: &IDWriteFactory,
        name: PCWSTR,
        collection: Option<&IDWriteFontCollection>,
    ) -> Result<IDWriteTextFormat> {
        unsafe {
            let format = factory.CreateTextFormat(
                name,
                collection,
                DWRITE_FONT_WEIGHT(i32::from(self.weight)),
                if self.italic {
                    DWRITE_FONT_STYLE_ITALIC
                } else {
                    DWRITE_FONT_STYLE_NORMAL
                },
                DWRITE_FONT_STRETCH_NORMAL,
                self.size.max(0.01),
                w!(""),
            )?;
            if self.rtl {
                format.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)?;
            }
            format.SetWordWrapping(
                if matches!(self.space, WhiteSpace::Pre | WhiteSpace::Nowrap) {
                    DWRITE_WORD_WRAPPING_NO_WRAP
                } else {
                    DWRITE_WORD_WRAPPING_WHOLE_WORD
                },
            )?;
            Ok(format)
        }
    }
}

impl Measurer {
    pub fn new() -> Result<Self> {
        Ok(Self {
            factory: unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? },
            fonts: Rc::new(Fonts::system()),
            failure: Rc::default(),
            caret_cache: Rc::default(),
        })
    }

    /// Measure in the plan's families, loading shipped font files
    /// from `EXACT_WINDOWS_FONTS` or a `fonts` directory beside the
    /// executable.
    pub fn with_plan(plan: &exact_plan::Plan) -> Result<Self> {
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        Ok(Self {
            fonts: Rc::new(Fonts::load(&factory, plan)),
            factory,
            failure: Rc::default(),
            caret_cache: Rc::default(),
        })
    }

    #[cfg(test)]
    fn with_font_dirs(plan: &exact_plan::Plan, dirs: &[std::path::PathBuf]) -> Result<Self> {
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        Ok(Self {
            fonts: Rc::new(Fonts::from_dirs(&factory, Some(plan), dirs)),
            factory,
            failure: Rc::default(),
            caret_cache: Rc::default(),
        })
    }

    fn format(&self, style: &Style) -> Result<IDWriteTextFormat> {
        let choice = self.fonts.choice(style.family);
        let collection = choice.custom().then(|| self.fonts.collection()).flatten();
        style.format_with(&self.factory, choice.pcwstr(), collection)
    }

    pub fn check(&self) -> std::result::Result<(), String> {
        match self.failure.get() {
            Some(code) => Err(format!("Windows label failed: {code:?}")),
            None => Ok(()),
        }
    }

    fn layout(
        &self,
        text: &str,
        style: &Style,
        (width, height): (f32, f32),
    ) -> Result<IDWriteTextLayout> {
        self.layout_chars(&content(text, style.space), style, (width, height), &[])
    }

    /// A layout in `style`'s face, with each run range re-faced to
    /// its own size, weight, slant, family, and letter-spacing: a
    /// multi-run paragraph measures its runs, not its first run.
    fn layout_chars(
        &self,
        chars: &[u16],
        style: &Style,
        (width, height): (f32, f32),
        runs: &[(u32, u32, Style, usize)],
    ) -> Result<IDWriteTextLayout> {
        unsafe {
            let format = self.format(style)?;
            let layout =
                self.factory
                    .CreateTextLayout(chars, &format, width.max(1.), height.max(1.))?;
            for &(start, length, run, _) in runs {
                if length == 0 {
                    continue;
                }
                let range = DWRITE_TEXT_RANGE {
                    startPosition: start,
                    length,
                };
                let choice = self.fonts.choice(run.family);
                layout.SetFontFamilyName(choice.pcwstr(), range)?;
                if choice.custom() {
                    if let Some(collection) = self.fonts.collection() {
                        layout.SetFontCollection(collection, range)?;
                    }
                }
                layout.SetFontSize(run.size.max(0.01), range)?;
                layout.SetFontWeight(DWRITE_FONT_WEIGHT(i32::from(run.weight)), range)?;
                layout.SetFontStyle(
                    if run.italic {
                        DWRITE_FONT_STYLE_ITALIC
                    } else {
                        DWRITE_FONT_STYLE_NORMAL
                    },
                    range,
                )?;
                if run.underline {
                    layout.SetUnderline(true, range)?;
                }
                if run.strike {
                    layout.SetStrikethrough(true, range)?;
                }
                if run.spacing != 0. || run.leading != 0. {
                    layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(
                        run.leading,
                        run.spacing,
                        0.,
                        range,
                    )?;
                }
            }
            if runs.is_empty() && style.spacing != 0. {
                // Letter-spacing is extra advance after each glyph
                // cluster, as in CSS and the Pango host.
                layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(
                    0.,
                    style.spacing,
                    0.,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: chars.len() as u32,
                    },
                )?;
            }
            if let Some(pitch) = style.line_height.filter(|h| h.is_finite() && *h > 0.) {
                // Uniform authored pitch. The baseline shifts by half
                // the leading over the natural line box (CSS
                // half-leading), so the glyphs stay centred in the
                // authored pitch instead of hanging from its top.
                let mut metrics = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut metrics)?;
                let mut lines =
                    vec![DWRITE_LINE_METRICS::default(); (metrics.lineCount as usize).max(1)];
                let mut count = lines.len() as u32;
                layout.GetLineMetrics(Some(&mut lines), &mut count)?;
                if let Some(line) = lines.first() {
                    let baseline = (line.baseline + (pitch - line.height) / 2.).max(0.);
                    layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, pitch, baseline)?;
                }
            }
            if style.clamp > 0 {
                // Ellipsize the last clamped line instead of
                // painting past the measured box.
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let sign = self.factory.CreateEllipsisTrimmingSign(&format)?;
                layout.SetTrimming(&trimming, &sign)?;
            }
            Ok(layout)
        }
    }

    fn metrics(&self, request: &Measurement<'_>) -> Result<Metrics> {
        let face = request
            .runs
            .first()
            .map_or(request.paragraph.strut, |run| run.style);
        let style = Style {
            size: face.font_size,
            weight: face.font_weight,
            italic: face.font_style as u8 != 0,
            underline: false,
            strike: false,
            rtl: request.paragraph.direction as u8 != 0,
            space: request.paragraph.white_space,
            family: face.font_family,
            // The line box is at least the tallest authored pitch
            // among the runs and the paragraph strut.
            line_height: request
                .runs
                .iter()
                .filter_map(|run| run.style.line_height)
                .chain(request.paragraph.strut.line_height)
                .reduce(f32::max),
            spacing: face.letter_spacing,
            leading: 0.,
            clamp: request.paragraph.line_clamp,
        };
        let width = match request.width {
            AxisOffer::MinContent => 1.,
            AxisOffer::MaxContent => 16_777_216.,
            AxisOffer::Definite(width) => width.round(),
        };
        let runs: Vec<(&str, Style)> = request
            .runs
            .iter()
            .map(|run| {
                (
                    run.text.as_ref(),
                    Style {
                        size: run.style.font_size,
                        weight: run.style.font_weight,
                        italic: run.style.font_style as u8 != 0,
                        spacing: run.style.letter_spacing,
                        family: run.style.font_family,
                        ..style
                    },
                )
            })
            .collect();
        let (chars, ranges) = content_runs(&runs, style.space);
        let layout = self.layout_chars(&chars, &style, (width, 16_777_216.), &ranges)?;
        unsafe {
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            let mut lines = vec![DWRITE_LINE_METRICS::default(); m.lineCount as usize];
            layout.GetLineMetrics(Some(&mut lines), &mut m.lineCount)?;
            // A clamped paragraph measures at most its clamp of
            // lines, like the bitmap measurer and Pango host.
            // Height ceils to whole pixels, but the baseline stays
            // the line's own (natural, or half-leading under an
            // authored pitch): paint draws the same layout from the
            // measured box's top, so shifting the baseline by the
            // ceil excess would move ink off the measured baseline
            // and double-count the centring layout does with the box.
            let (width, mut height) = (m.width.ceil(), m.height.ceil());
            if style.clamp > 0 && (lines.len() as u32) > style.clamp {
                height = lines[..style.clamp as usize]
                    .iter()
                    .map(|l| l.height)
                    .sum::<f32>()
                    .ceil();
            }
            Ok(Metrics::new(
                width,
                height,
                lines.first().map_or(0., |l| l.baseline),
            ))
        }
    }
}

impl StyledPlatform for Measurer {
    fn measure(&self, request: &Measurement<'_>) -> Metrics {
        self.metrics(request).unwrap_or_else(|e| {
            // Measurement is infallible. Refuse the entire frame before publication.
            self.failure.set(Some(e.code()));
            Metrics::new(0., 0., 0.)
        })
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

// Bound scratch space even for a paragraph much larger than the viewport.
const TILE_WIDTH: i32 = 1024;
const TILE_HEIGHT: i32 = 64;
type Shape = (Style, i32, i32, bool, u32);
pub(super) struct Labels {
    pub(super) grid: Grid,
    pub(super) shown: Grid,
    pub(super) measure: Measurer,
    layouts: VecDeque<(
        Box<str>,
        Shape,
        Box<[exact_core_engine::MarkdownSpan]>,
        IDWriteTextLayout,
    )>,
    software: Option<Software>,
    pub(super) pending: Vec<Ink>,
    /// The displayed frame's Markdown link rects in device
    /// pixels, with their targets: a click that lands on one
    /// opens it. Rebuilt by every paint pass; the frame on
    /// screen is the one a click is aimed at.
    pub(super) link_hits: Vec<(Rect, Box<str>)>,
    _apartment: Apartment,
}

impl Labels {
    pub(super) fn new(plan: &exact_plan::Plan) -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let apartment = Apartment;
            Ok(Self {
                grid: Grid::ONE,
                shown: Grid::ONE,
                measure: Measurer::with_plan(plan)?,
                layouts: VecDeque::new(),
                software: None,
                pending: Vec::new(),
                link_hits: Vec::new(),
                _apartment: apartment,
            })
        }
    }

    /// A paint pass starts: the previous frame's link targets
    /// retire, and this pass's labels record their own.
    pub(super) fn begin_frame(&mut self) {
        self.link_hits.clear();
    }

    /// The Markdown link target at a device point of the
    /// displayed frame, topmost last-painted first.
    pub(super) fn link_at(&self, x: i32, y: i32) -> Option<Box<str>> {
        self.link_hits
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, href)| href.clone())
    }

    fn prepare(&mut self, view: &View<'_>, frame: &Frame, label: Label<'_>) -> Result<Option<Ink>> {
        let clip = self.grid.clip(label.clip).within(frame.bounds());
        if clip.rect.is_empty() || label.text.is_empty() || label.ink & 255 == 0 {
            return Ok(None);
        }
        let id = match view
            .snapshot
            .item(label.id)
            .map(|item| item.children.as_slice())
        {
            Some([child]) if label.button => *child,
            _ => label.id,
        };
        let meta = view.companion.nodes.get(&id);
        let paragraph = meta.and_then(|m| m.paragraph);
        let style = Style {
            size: paragraph.map(|p| p.size).filter(|&s| s > 0.).unwrap_or(16.),
            weight: paragraph
                .map(|p| p.weight)
                .filter(|&w| w > 0)
                .unwrap_or(400),
            italic: meta.is_some_and(|m| m.font_slant != 0),
            underline: false,
            strike: false,
            rtl: paragraph.and_then(|p| p.rtl).unwrap_or(false),
            space: label.white_space,
            family: paragraph.map(|p| p.family).unwrap_or(0),
            line_height: paragraph.and_then(|p| p.line_height),
            spacing: paragraph.map_or(0., |p| p.spacing),
            leading: 0.,
            clamp: paragraph.map_or(0, |p| p.clamp),
        };
        let rect = label.rect;
        let alignment = view
            .snapshot
            .row::<TextStyle>(id)
            .map_or(0, |(s, _)| s.alignment);
        let key = (style, rect.w, rect.h, label.button, alignment);
        // Styled spans in a Markdown label measure and paint in
        // their own face (fork slice, koko-windows-host): a
        // heading at its scale, code mono inside its chip, bold
        // at 700, italic slanted, struck text struck in the
        // layout, a link underlined in the link colour, quoted
        // text and markers muted. Measure splits the same spans
        // at the same scale, so the wrap it chose is the wrap
        // painted here.
        let spans: &[exact_core_engine::MarkdownSpan] = meta.map_or(&[], |m| &m.markdown_spans);
        let parts = split_markdown_spans(label.text, spans);
        // The inline-code chip's side padding (6pt at a 14pt prose
        // size, the reader's) rides in the advance: leading on the
        // span's first glyph, trailing on its last, so the wrap
        // measure chose is the wrap painted and following prose
        // clears the chip. Measure adds the same total as
        // letter-spacing over the span (core-engine viewport).
        let chip_pad = style.size * 3. / 7.;
        let mut runs: Vec<(&str, Style)> = Vec::new();
        let mut run_parts: Vec<usize> = Vec::new();
        for (index, (text, span)) in parts.iter().enumerate() {
            let run = span.as_ref().map_or(style, |span| Style {
                size: style.size * span.scale,
                weight: if span.bold { 700 } else { style.weight },
                italic: style.italic || span.italic,
                underline: span.link,
                strike: span.strike,
                family: if span.mono { 6 } else { style.family },
                ..style
            });
            let code = span.as_ref().is_some_and(|span| span.code);
            let mut bounds = text.char_indices().map(|(at, _)| at);
            let first_end = bounds.nth(1).unwrap_or(text.len());
            let last_start = text.char_indices().last().map_or(0, |(at, _)| at);
            if code && !text.is_empty() && first_end <= last_start {
                if first_end == text.len() {
                    // One glyph carries both pads.
                    runs.push((
                        text,
                        Style {
                            leading: chip_pad,
                            spacing: run.spacing + chip_pad,
                            ..run
                        },
                    ));
                    run_parts.push(index);
                } else {
                    runs.push((
                        &text[..first_end],
                        Style {
                            leading: chip_pad,
                            ..run
                        },
                    ));
                    run_parts.push(index);
                    if first_end < last_start {
                        runs.push((&text[first_end..last_start], run));
                        run_parts.push(index);
                    }
                    runs.push((
                        &text[last_start..],
                        Style {
                            spacing: run.spacing + chip_pad,
                            ..run
                        },
                    ));
                    run_parts.push(index);
                }
            } else {
                runs.push((text, run));
                run_parts.push(index);
            }
        }
        let (chars, ranges) = content_runs(&runs, style.space);
        // The same layout may still be in a displayed text layer. Set its
        // alignments only on a miss. Every paint recomputes origin and clip.
        let cached = self.layouts.iter().find(|(s, k, cached_spans, _)| {
            *k == key && s.as_ref() == label.text && cached_spans.as_ref() == spans
        });
        let layout = if let Some((_, _, _, layout)) = cached {
            layout.clone()
        } else {
            let layout = self.measure.layout_chars(
                &chars,
                &style,
                (rect.w as f32, rect.h as f32),
                &ranges,
            )?;
            unsafe {
                if label.button || alignment == 2 {
                    layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                } else if matches!(alignment, 1 | 3) && (alignment == 3) != style.rtl {
                    layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                }
                if label.button {
                    layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                }
            }
            if label.text.len() <= 256 {
                self.layouts
                    .push_front((label.text.into(), key, spans.into(), layout.clone()));
                self.layouts.truncate(32);
            }
            layout
        };
        unsafe {
            let edges = layout.GetOverhangMetrics()?;
            let (sx, sy) = self.grid.scale();
            let rect = self.grid.rect(rect);
            let edge = |v: f32| -(v.ceil() as i32) - 2;
            let ink = rect
                .inset([
                    edge(edges.top * sy),
                    edge(edges.right * sx),
                    edge(edges.bottom * sy),
                    edge(edges.left * sx),
                ])
                .intersect(clip.rect);
            if ink.is_empty() {
                return Ok(None);
            }
            // One chip per visual line a code span covers: the ink
            // at a whisper of alpha for the ground, a hairline of
            // it for the border, padded past the glyphs and centred
            // in the line box. A link or muted span's lines are
            // kept as device rects so `Ink::draw` can repaint
            // exactly those glyphs in their colour, over the ink
            // pass; a link's rects also stand as its click target
            // where the scheme may open.
            let mut chips = Vec::new();
            let mut links = Vec::new();
            let mut muted = Vec::new();
            if !spans.is_empty() {
                // A code span's runs split for its chip padding;
                // its chip is one rect over the whole span extent.
                let mut code_extents: Vec<(usize, u32, u32)> = Vec::new();
                for &(start, length, _, run) in &ranges {
                    let part = run_parts[run];
                    if parts
                        .get(part)
                        .and_then(|(_, span)| span.as_ref())
                        .is_some_and(|span| span.code)
                    {
                        match code_extents.iter_mut().find(|(at, _, _)| *at == part) {
                            Some((_, from, to)) => {
                                *from = (*from).min(start);
                                *to = (*to).max(start + length);
                            }
                            None => code_extents.push((part, start, start + length)),
                        }
                    }
                }
                for &(_, from, to) in &code_extents {
                    for hit in field::range(&layout, from, to)? {
                        // The hit extent carries the chip padding
                        // advance; the ground is borderless in the
                        // reader, 19pt tall at a 14pt prose size,
                        // centred in the line box.
                        let height = (style.size * 19. / 14.).min(hit.height);
                        let chip = Rect {
                            x: rect.x + (hit.left * sx).round() as i32,
                            y: rect.y
                                + ((hit.top + (hit.height - height) / 2.) * sy).round() as i32,
                            w: (hit.width * sx).round() as i32,
                            h: (height * sy).round() as i32,
                        };
                        let alpha = |a: u32| (label.ink & !255) | (a * (label.ink & 255) / 255);
                        chips.push((chip, alpha(10), alpha(0)));
                    }
                }
                for &(start, length, _, run) in &ranges {
                    let part = run_parts[run];
                    let Some(span) = parts.get(part).and_then(|(_, span)| span.as_ref()) else {
                        continue;
                    };
                    if !(span.code || span.link || span.quote || span.marker) {
                        continue;
                    }
                    // A collapsed separator space carries its
                    // supplier's part; it is not chip or link ink.
                    let text = &chars[start as usize..(start + length) as usize];
                    if !matches!(style.space, WhiteSpace::Pre | WhiteSpace::PreWrap)
                        && text.iter().all(|unit| *unit == 32)
                    {
                        continue;
                    }
                    for hit in field::range(&layout, start, start + length)? {
                        let line = Rect {
                            x: rect.x + ((hit.left - 1.) * sx).round() as i32,
                            y: rect.y + (hit.top * sy).round() as i32,
                            w: ((hit.width + 2.) * sx).round() as i32,
                            h: (hit.height * sy).round() as i32,
                        };
                        if span.link {
                            links.push(line);
                            if crate::links::openable(&span.href) {
                                let target = line.intersect(clip.rect);
                                if !target.is_empty() {
                                    self.link_hits.push((target, span.href.clone()));
                                }
                            }
                        } else if span.quote || span.marker {
                            muted.push(line);
                        }
                    }
                }
            }
            let [r, g, b, _] = label.ink.to_be_bytes().map(|v| f32::from(v) / 255.);
            Ok(Some(Ink {
                chips,
                links,
                link_colour: link_colour(label.ink),
                muted,
                muted_colour: muted_colour(label.ink),
                layout,
                transform: Matrix3x2::scale(sx, sy)
                    * Matrix3x2::translation(rect.x as f32, rect.y as f32),
                color: D2D1_COLOR_F { r, g, b, a: 1. },
                opacity: label.ink & 255,
                clip,
                bounds: ink,
                at: 0,
            }))
        }
    }

    fn paint(&mut self, frame: &mut Frame, ink: &Ink) -> Result<()> {
        for &(chip, ground, border) in &ink.chips {
            let radii = [(3, 3); 4];
            frame.fill(chip, radii, ink.clip, ground);
            if border & 255 != 0 {
                frame.border(chip, radii, [1; 4], [border; 4], ink.clip);
            }
        }
        if self.software.is_none() {
            self.software = Some(Software::new()?);
        }
        self.software.as_mut().unwrap().paint(frame, ink)
    }

    fn draw(
        &mut self,
        view: &View<'_>,
        frame: &mut Frame,
        label: Label<'_>,
        batch: &mut Option<&mut Vec<Quad>>,
    ) -> Result<()> {
        let Some(mut ink) = self.prepare(view, frame, label)? else {
            return Ok(());
        };
        if ink.clip.round.is_some() || ink.opacity != 255 || self.pending.len() == 4096 {
            finish::<true>(frame, batch, self);
        }
        if let Some(quads) = batch {
            ink.at = quads.len();
            self.pending.push(ink);
            Ok(())
        } else {
            self.paint(frame, &ink)
        }
    }
}

pub(super) struct Ink {
    /// Inline-code chips under the glyphs: device rect, ground,
    /// border.
    chips: Vec<(Rect, u32, u32)>,
    /// Link spans' device rects, repainted in `link_colour`.
    links: Vec<Rect>,
    link_colour: D2D1_COLOR_F,
    /// Quote and marker spans' device rects, repainted muted.
    muted: Vec<Rect>,
    muted_colour: D2D1_COLOR_F,
    layout: IDWriteTextLayout,
    transform: Matrix3x2,
    color: D2D1_COLOR_F,
    opacity: u32,
    clip: Clip,
    bounds: Rect,
    at: usize,
}

impl Ink {
    fn draw(&self, target: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush, x: i32, y: i32) {
        // Translate a tile without changing the logical line breaks.
        unsafe {
            target.SetTransform(&Matrix3x2 {
                M31: self.transform.M31 - x as f32,
                M32: self.transform.M32 - y as f32,
                ..self.transform
            });
            brush.SetColor(&self.color);
            target.DrawTextLayout(
                Vector2::default(),
                &self.layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
            // Repaint each link span's glyphs in the link colour
            // and each quote or marker span's muted, clipped to
            // their visual lines; a link's underline, which the
            // layout carries, takes the same brush. The clip is
            // pushed under an identity transform so its device
            // rect means the same on the software tile and the
            // device context.
            for (link, colour) in self
                .links
                .iter()
                .map(|rect| (rect, &self.link_colour))
                .chain(self.muted.iter().map(|rect| (rect, &self.muted_colour)))
            {
                target.SetTransform(&Matrix3x2::identity());
                target.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: (link.x - x) as f32,
                        top: (link.y - y) as f32,
                        right: (link.x - x + link.w) as f32,
                        bottom: (link.y - y + link.h) as f32,
                    },
                    D2D1_ANTIALIAS_MODE_ALIASED,
                );
                target.SetTransform(&Matrix3x2 {
                    M31: self.transform.M31 - x as f32,
                    M32: self.transform.M32 - y as f32,
                    ..self.transform
                });
                brush.SetColor(colour);
                target.DrawTextLayout(
                    Vector2::default(),
                    &self.layout,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
                target.SetTransform(&Matrix3x2::identity());
                target.PopAxisAlignedClip();
            }
        }
    }
}

struct Software {
    target: ID2D1RenderTarget,
    bitmap: IWICBitmap,
    pixels: Vec<u8>,
    brush: ID2D1SolidColorBrush,
}

impl Software {
    fn new() -> Result<Self> {
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let bitmap = wic.CreateBitmap(
                TILE_WIDTH as u32,
                TILE_HEIGHT as u32,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )?;
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = d2d.CreateWicBitmapRenderTarget(
                &bitmap,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                    ..Default::default()
                },
            )?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(Self {
                brush: target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?,
                target,
                bitmap,
                pixels: vec![0; (TILE_WIDTH * TILE_HEIGHT * 4) as usize],
            })
        }
    }

    fn paint(&mut self, frame: &mut Frame, label: &Ink) -> Result<()> {
        let ink = label.bounds;
        unsafe {
            for y in (ink.y..ink.y + ink.h).step_by(TILE_HEIGHT as usize) {
                // A changing clip must not shift the subpixel origin of a glyph.
                let first = ink.x / TILE_WIDTH * TILE_WIDTH;
                for origin in (first..ink.x + ink.w).step_by(TILE_WIDTH as usize) {
                    let x = origin.max(ink.x);
                    let w = (ink.x + ink.w).min(origin + TILE_WIDTH) - x;
                    let h = (ink.y + ink.h - y).min(TILE_HEIGHT);
                    self.target.BeginDraw();
                    self.target.Clear(None);
                    label.draw(&self.target, &self.brush, origin, y);
                    self.target.EndDraw(None, None)?;
                    self.bitmap.CopyPixels(
                        &WICRect {
                            X: x - origin,
                            Y: 0,
                            Width: w,
                            Height: h,
                        },
                        w as u32 * 4,
                        &mut self.pixels,
                    )?;
                    for dy in 0..h {
                        let (a, b) = label.clip.columns(y + dy, x, x + w);
                        for col in a..b {
                            let pixel = &mut frame.pixels
                                [(y + dy) as usize * frame.width as usize + col as usize];
                            let start = ((dy * w + col - x) * 4) as usize;
                            blend(pixel, &self.pixels[start..start + 4], label.opacity);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn blend(pixel: &mut u32, bgra: &[u8], opacity: u32) {
    let alpha = u32::from(bgra[3]) * opacity;
    if alpha == 0 {
        return;
    }
    let channel = |i: usize| {
        let shift = i * 8;
        let sum = u32::from(bgra[i]) * opacity * 255 + (*pixel >> shift & 255) * (65025 - alpha);
        ((sum + 32512) / 65025).min(255) << shift
    };
    *pixel = 0xff000000 | channel(0) | channel(1) | channel(2);
}

impl Native for Labels {
    fn grid(&self) -> Grid {
        self.grid
    }

    fn label(
        &mut self,
        view: &View<'_>,
        frame: &mut Frame,
        label: Label<'_>,
        batch: &mut Option<&mut Vec<Quad>>,
    ) -> bool {
        if let Err(e) = self.draw(view, frame, label, batch) {
            self.measure.failure.set(Some(e.code()));
        }
        true
    }

    fn field(
        &mut self,
        _view: &View<'_>,
        frame: &mut Frame,
        field: display::paint::Field<'_>,
        batch: &mut Option<&mut Vec<Quad>>,
    ) -> bool {
        // The shared painter finishes the batch before a field's
        // ground, so the field paints into the frame in order. A
        // layout that cannot be made declines to the bitmap field
        // rather than refusing the frame.
        batch.is_none() && self.paint_field(frame, field).is_ok()
    }

    fn pending(&self) -> bool {
        !self.pending.is_empty()
    }

    fn replay(&mut self, frame: &mut Frame, quads: &[Quad]) {
        let mut start = 0;
        for ink in std::mem::take(&mut self.pending) {
            for quad in &quads[start..ink.at] {
                quad.rasterize(frame);
            }
            if let Err(e) = self.paint(frame, &ink) {
                self.measure.failure.set(Some(e.code()));
                return;
            }
            start = ink.at;
        }
        for quad in &quads[start..] {
            quad.rasterize(frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_scene::text::{Paragraph, ResolvedStyle, TextRun};

    fn style(line_height: Option<f32>, spacing: f32) -> Style {
        Style {
            size: 14.,
            weight: 400,
            italic: false,
            underline: false,
            strike: false,
            rtl: false,
            space: WhiteSpace::PreWrap,
            family: 0,
            line_height,
            spacing,
            leading: 0.,
            clamp: 0,
        }
    }

    fn lines(measure: &Measurer, text: &str, style: &Style) -> Vec<DWRITE_LINE_METRICS> {
        let layout = measure.layout(text, style, (400., 400.)).unwrap();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics).unwrap() };
        let mut lines = vec![DWRITE_LINE_METRICS::default(); metrics.lineCount as usize];
        let mut count = lines.len() as u32;
        unsafe { layout.GetLineMetrics(Some(&mut lines), &mut count).unwrap() };
        lines
    }

    /// Ink top below the layout box's top, from the overhang
    /// metrics paint uses to bound a label: a negative top overhang
    /// is ink sitting that far inside the box.
    fn ink_top(measure: &Measurer, text: &str, style: &Style, height: f32) -> f32 {
        let layout = measure.layout(text, style, (400., height)).unwrap();
        let edges = unsafe { layout.GetOverhangMetrics().unwrap() };
        -edges.top
    }

    fn measured(measure: &Measurer, text: &str, line_height: Option<f32>, spacing: f32) -> Metrics {
        let mut face = ResolvedStyle::initial();
        face.font_size = 14.;
        face.line_height = line_height;
        face.letter_spacing = spacing;
        let runs = [TextRun::new(text, face)];
        let mut paragraph = Paragraph::initial(face);
        paragraph.white_space = WhiteSpace::PreWrap;
        measure
            .metrics(&Measurement {
                runs: &runs,
                paragraph,
                width: AxisOffer::Definite(400.),
                height: AxisOffer::MaxContent,
                exclusions: &[],
                atoms: Default::default(),
            })
            .unwrap()
    }

    #[test]
    fn authored_line_height_sets_pitch_and_measure_height() {
        let measure = Measurer::new().unwrap();
        let text = "one\ntwo\nthree";
        let natural = lines(&measure, text, &style(None, 0.));
        assert_eq!(natural.len(), 3);
        // 14px natural pitch is well under the authored 23px.
        assert!(natural[0].height < 21., "natural {:?}", natural[0].height);

        let authored = lines(&measure, text, &style(Some(23.), 0.));
        assert_eq!(authored.len(), 3);
        for line in &authored {
            assert!((line.height - 23.).abs() < 0.01, "pitch {}", line.height);
        }
        // Half-leading: the baseline moves down by half the extra pitch.
        let shift = authored[0].baseline - natural[0].baseline;
        let half = (23. - natural[0].height) / 2.;
        assert!((shift - half).abs() < 0.6, "shift {shift} half {half}");

        // Measurement agrees with paint: three authored lines are 69px,
        // not three natural pitches.
        assert_eq!(measured(&measure, text, Some(23.), 0.).height, 69.);
        assert!(measured(&measure, text, None, 0.).height < 64.);
        assert_eq!(measured(&measure, "one", Some(23.), 0.).height, 23.);
    }

    #[test]
    fn single_line_baseline_and_ink_top_match_measure_and_paint() {
        let measure = Measurer::new().unwrap();
        // A cap-height glyph, so ink top tracks the baseline.
        let text = "H";
        let natural = lines(&measure, text, &style(None, 0.));
        assert_eq!(natural.len(), 1);
        let (line_height, baseline) = (natural[0].height, natural[0].baseline);
        let ink = ink_top(&measure, text, &style(None, 0.), line_height);
        assert!(0. < ink && ink < baseline, "ink {ink} baseline {baseline}");

        // Natural: the measured box ceils the line height, but the
        // measured baseline is the paint layout's baseline, unshifted
        // by the ceil excess.
        let metrics = measured(&measure, text, None, 0.);
        assert_eq!(metrics.height, line_height.ceil());
        assert!(
            (metrics.baseline - baseline).abs() < 0.01,
            "measured baseline {} paint baseline {baseline}",
            metrics.baseline
        );
        // Painted from the measured box's top, ink sits at the same
        // offset as in the natural line box.
        let painted = ink_top(&measure, text, &style(None, 0.), metrics.height);
        assert!((painted - ink).abs() < 0.01, "painted {painted} ink {ink}");

        // Centred in a 28px row, the snapped measured box puts ink
        // within half a pixel of the ideal centred natural line box:
        // ceil and snap rounding cannot move ink a whole row.
        let snapped_top = ((28. - metrics.height) / 2.).round();
        let ideal = (28. - line_height) / 2. + ink;
        assert!(
            (snapped_top + painted - ideal).abs() <= 0.51,
            "row ink {} ideal {ideal}",
            snapped_top + painted
        );

        // Authored pitch, single line: height is the pitch, the
        // baseline and ink move by half-leading, and measure and
        // paint still agree. Centred in the same row, ink lands
        // where the natural line box centred it: pitch alone does
        // not move centred ink.
        for pitch in [20., 23.] {
            let authored = lines(&measure, text, &style(Some(pitch), 0.));
            assert_eq!(authored.len(), 1);
            assert!((authored[0].height - pitch).abs() < 0.01);
            let shift = (pitch - line_height) / 2.;
            assert!(
                (authored[0].baseline - baseline - shift).abs() < 0.6,
                "pitch {pitch} baseline {} natural {baseline} shift {shift}",
                authored[0].baseline
            );
            let metrics = measured(&measure, text, Some(pitch), 0.);
            assert_eq!(metrics.height, pitch);
            assert!((metrics.baseline - authored[0].baseline).abs() < 0.01);
            let painted = ink_top(&measure, text, &style(Some(pitch), 0.), pitch);
            assert!(
                (painted - ink - shift).abs() < 0.6,
                "pitch {pitch} ink {painted} natural {ink} shift {shift}"
            );
            let row_ink = (28. - pitch) / 2. + painted;
            assert!(
                (row_ink - ideal).abs() < 0.6,
                "pitch {pitch} row ink {row_ink} ideal {ideal}"
            );
        }
    }

    #[test]
    fn a_multi_run_paragraph_measures_each_runs_face() {
        let measure = Measurer::new().unwrap();
        let face = |size: f32, weight: u16, spacing: f32| {
            let mut face = ResolvedStyle::initial();
            face.font_size = size;
            face.font_weight = weight;
            face.letter_spacing = spacing;
            face
        };
        let width = |runs: &[TextRun<'_>]| {
            let mut paragraph = Paragraph::initial(face(14., 400, 0.));
            paragraph.white_space = WhiteSpace::PreWrap;
            measure
                .metrics(&Measurement {
                    runs,
                    paragraph,
                    width: AxisOffer::Definite(400.),
                    height: AxisOffer::MaxContent,
                    exclusions: &[],
                    atoms: Default::default(),
                })
                .unwrap()
                .width
        };
        let small = width(&[TextRun::new("mmmmmmmm", face(14., 400, 0.))]);
        // The second run is double-size bold: the paragraph is wider
        // than eight small glyphs, near four small plus four large.
        let mixed = width(&[
            TextRun::new("mmmm", face(14., 400, 0.)),
            TextRun::new("mmmm", face(28., 700, 0.)),
        ]);
        let large = width(&[TextRun::new("mmmm", face(28., 700, 0.))]);
        assert!(mixed > small + 20., "mixed {mixed} small {small}");
        assert!(
            (mixed - (small / 2. + large)).abs() < 3.,
            "mixed {mixed} halves {} + {large}",
            small / 2.
        );
        // Letter-spacing is the run's own, not the first run's.
        let spaced = width(&[
            TextRun::new("mmmm", face(14., 400, 0.)),
            TextRun::new("mmmm", face(14., 400, 4.)),
        ]);
        assert!(spaced > small + 10., "spaced {spaced} small {small}");
    }

    #[test]
    fn letter_spacing_widens_advance() {
        let measure = Measurer::new().unwrap();
        let text = "mmmmmmmmmm";
        let plain = measured(&measure, text, None, 0.).width;
        let spaced = measured(&measure, text, None, 2.).width;
        // Ten glyphs at 2px of extra advance each, give or take the
        // trailing cluster and whole-pixel rounding.
        let extra = spaced - plain;
        assert!((15. ..=21.).contains(&extra), "extra {extra}");
    }
    #[test]
    fn inline_styled_spans_split_the_displayed_text() {
        use exact_core_engine::MarkdownSpan;
        let span = |start, end, code, bold, italic, link| MarkdownSpan {
            start,
            end,
            code,
            bold,
            italic,
            link,
            ..MarkdownSpan::default()
        };
        // UTF-16 ranges, as the companion carries them: the emoji
        // before the span counts two units. Nested styles ride one
        // span with every flag set.
        let code = span(9, 19, true, false, false, false);
        let parts = split_markdown_spans(
            "a \u{1f600} run cargo test now",
            std::slice::from_ref(&code),
        );
        assert_eq!(
            parts,
            [
                ("a \u{1f600} run ", None),
                ("cargo test", Some(code)),
                (" now", None)
            ]
        );
        let nested = span(0, 4, false, true, true, true);
        assert_eq!(
            split_markdown_spans("both rest", std::slice::from_ref(&nested)),
            [("both", Some(nested)), (" rest", None)]
        );
        // A span past the text is dropped; a later valid span still
        // applies, and one overlapping an applied span is dropped.
        let valid = span(1, 3, false, true, false, false);
        assert_eq!(
            split_markdown_spans(
                "plain",
                &[
                    span(0, 99, true, false, false, false),
                    valid.clone(),
                    span(2, 4, false, false, true, false),
                ],
            ),
            [("p", None), ("la", Some(valid)), ("in", None)]
        );
        // A span ending inside a surrogate pair is dropped, and the
        // valid span after it still applies.
        let after = span(3, 4, false, false, false, true);
        assert_eq!(
            split_markdown_spans(
                "\u{1f600} x",
                &[span(0, 1, false, true, false, false), after.clone()],
            ),
            [("\u{1f600} ", None), ("x", Some(after))]
        );
        // Adjacent spans both apply, with no prose between them.
        let first = span(0, 1, false, true, false, false);
        let second = span(1, 2, false, false, true, false);
        assert_eq!(
            split_markdown_spans("ab", &[first.clone(), second.clone()]),
            [("a", Some(first)), ("b", Some(second))]
        );
        assert_eq!(split_markdown_spans("plain", &[]), [("plain", None)]);
    }

    #[test]
    fn inline_separator_space_keeps_the_supplying_runs_face() {
        // The space before a link is prose, not link ink: the link
        // range starts at its first glyph and carries the underline,
        // and the separator range is not underlined.
        let plain = style(None, 0.);
        let link = Style {
            underline: true,
            ..plain
        };
        let (chars, ranges) = content_runs(
            &[("see ", plain), ("docs", link), (" now", plain)],
            WhiteSpace::Normal,
        );
        assert_eq!(String::from_utf16(&chars).unwrap(), "see docs now");
        let summary: Vec<(u32, u32, bool, usize)> = ranges
            .iter()
            .map(|(start, length, run, part)| (*start, *length, run.underline, *part))
            .collect();
        assert_eq!(
            summary,
            [
                (0, 3, false, 0),
                (3, 1, false, 0),
                (4, 4, true, 1),
                (8, 1, false, 2),
                (9, 3, false, 2)
            ]
        );
    }

    #[test]
    fn heading_scale_and_strike_reach_the_layout() {
        // The runs prepare builds for a heading span and a struck
        // span: the heading glyphs stand at the reader's scale in
        // the layout itself, and the strike is the layout's, so
        // paint and the measured wrap cannot disagree.
        let measure = Measurer::new().unwrap();
        let plain = style(None, 0.);
        let heading = Style {
            size: plain.size * 1.6,
            weight: 700,
            ..plain
        };
        let struck = Style {
            strike: true,
            ..plain
        };
        let (chars, ranges) = content_runs(
            &[("Title ", heading), ("gone", struck), (" kept", plain)],
            WhiteSpace::PreWrap,
        );
        let layout = measure
            .layout_chars(&chars, &plain, (400., 400.), &ranges)
            .unwrap();
        unsafe {
            let mut range = DWRITE_TEXT_RANGE::default();
            let mut size = 0f32;
            layout
                .GetFontSize(0, &mut size, Some(&mut range))
                .unwrap();
            assert!((size - 22.4).abs() < 0.01, "heading size {size}");
            assert_eq!((range.startPosition, range.length), (0, 6));
            let struck_at = |at: u32, range: &mut DWRITE_TEXT_RANGE| {
                let mut has = windows::core::BOOL(0);
                layout.GetStrikethrough(at, &mut has, Some(range)).unwrap();
                has.as_bool()
            };
            assert!(!struck_at(0, &mut range));
            assert!(struck_at(6, &mut range));
            assert_eq!((range.startPosition, range.length), (6, 4));
            assert!(!struck_at(11, &mut range));
            // The heading line stands taller than a body line.
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics).unwrap();
            let body = lines(&measure, "Title gone kept", &plain);
            assert!(
                metrics.height > body[0].height + 4.,
                "heading height {} body {}",
                metrics.height,
                body[0].height
            );
        }
        // A collapsed separator after struck text is not struck:
        // the strike ends at the last glyph, as the underline does.
        let (chars, ranges) =
            content_runs(&[("gone ", struck), ("kept", plain)], WhiteSpace::Normal);
        assert_eq!(String::from_utf16(&chars).unwrap(), "gone kept");
        let flags: Vec<(u32, u32, bool)> = ranges
            .iter()
            .map(|(start, length, run, _)| (*start, *length, run.strike))
            .collect();
        assert_eq!(flags, [(0, 4, true), (4, 1, false), (5, 4, false)]);
    }

    #[test]
    fn inline_code_chip_padding_rides_in_the_advance() {
        // The runs prepare builds for a code span: leading pad on
        // the first glyph, trailing on the last (6pt each at a
        // 14pt prose size). The line widens by both pads, and the
        // span's hit extent is the chip rect: it starts where the
        // preceding prose ends and covers pads and glyphs.
        let measure = Measurer::new().unwrap();
        let plain = style(None, 0.);
        let code = Style {
            size: plain.size * 0.92,
            family: 6,
            ..plain
        };
        let pad = plain.size * 3. / 7.;
        let width = |runs: &[(&str, Style)]| {
            let (chars, ranges) = content_runs(runs, WhiteSpace::PreWrap);
            let layout = measure
                .layout_chars(&chars, &plain, (400., 400.), &ranges)
                .unwrap();
            let mut metrics = DWRITE_TEXT_METRICS::default();
            unsafe { layout.GetMetrics(&mut metrics).unwrap() };
            (layout, metrics.width)
        };
        let (bare_layout, bare) = width(&[("a ", plain), ("code", code), (" b", plain)]);
        let (layout, padded) = width(&[
            ("a ", plain),
            (
                "c",
                Style {
                    leading: pad,
                    ..code
                },
            ),
            ("od", code),
            (
                "e",
                Style {
                    spacing: pad,
                    ..code
                },
            ),
            (" b", plain),
        ]);
        let extra = padded - bare;
        assert!((extra - 2. * pad).abs() < 1.5, "extra {extra} pads {}", 2. * pad);
        let hits = field::range(&layout, 2, 6).unwrap();
        assert_eq!(hits.len(), 1);
        let bare_hits = field::range(&bare_layout, 2, 6).unwrap();
        assert_eq!(bare_hits.len(), 1);
        // The hit extent is the chip rect: same left as the bare
        // span (the leading pad is inside it), wider by both pads.
        assert!(
            (hits[0].left - bare_hits[0].left).abs() < 1.5,
            "chip left {} bare left {}",
            hits[0].left,
            bare_hits[0].left
        );
        assert!(
            (hits[0].width - bare_hits[0].width - 2. * pad).abs() < 1.5,
            "chip width {} bare width {}",
            hits[0].width,
            bare_hits[0].width
        );
    }

    #[test]
    fn quote_and_marker_muted_colour_follows_the_ink_scheme() {
        // Dark ink on a light scheme mutes to the deep grey; pale
        // ink on a dark scheme to the pale grey; an authored
        // colour mixes halfway instead of flattening to grey.
        let light = muted_colour(0x1a1a1aff);
        assert_eq!(
            (light.r, light.g, light.b),
            (0x6b as f32 / 255., 0x6b as f32 / 255., 0x6b as f32 / 255.)
        );
        let dark = muted_colour(0xf2f2f2ff);
        assert_eq!(
            (dark.r, dark.g, dark.b),
            (0x9c as f32 / 255., 0x9c as f32 / 255., 0x9c as f32 / 255.)
        );
        let authored = muted_colour(0x7c3aedff);
        assert!(authored.r > authored.g && authored.b > authored.r);
        assert!(authored.b < 0xed as f32 / 255.);
    }

    #[test]
    fn link_hits_answer_the_topmost_target_and_retire() {
        let mut labels = Labels {
            grid: Grid::ONE,
            shown: Grid::ONE,
            measure: Measurer::new().unwrap(),
            layouts: VecDeque::new(),
            software: None,
            pending: Vec::new(),
            link_hits: vec![
                (
                    Rect {
                        x: 0,
                        y: 0,
                        w: 100,
                        h: 20,
                    },
                    "https://under.example/".into(),
                ),
                (
                    Rect {
                        x: 10,
                        y: 0,
                        w: 50,
                        h: 20,
                    },
                    "https://over.example/".into(),
                ),
            ],
            _apartment: Apartment,
        };
        assert_eq!(
            labels.link_at(20, 10).as_deref(),
            Some("https://over.example/")
        );
        assert_eq!(
            labels.link_at(80, 10).as_deref(),
            Some("https://under.example/")
        );
        assert_eq!(labels.link_at(20, 20), None);
        // A new paint pass retires the displayed frame's targets.
        labels.begin_frame();
        assert_eq!(labels.link_at(20, 10), None);
    }

    #[test]
    fn inline_link_colour_follows_the_ink_scheme() {
        // Dark ink on a light scheme takes the deep blue; pale ink
        // on a dark scheme takes the pale blue.
        let light = link_colour(0x1a1a1aff);
        assert_eq!(
            (light.r, light.g, light.b),
            (0., 0x66 as f32 / 255., 0xcc as f32 / 255.)
        );
        // An authored colour stands over the theme blue.
        let authored = link_colour(0x7c3aedff);
        assert_eq!(
            (authored.r, authored.g, authored.b),
            (0x7c as f32 / 255., 0x3a as f32 / 255., 0xed as f32 / 255.)
        );
        let dark = link_colour(0xf2f2f2ff);
        assert_eq!(
            (dark.r, dark.g, dark.b),
            (0x40 as f32 / 255., 0x9c as f32 / 255., 1.)
        );
    }
}
