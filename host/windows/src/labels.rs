//! DirectWrite layout for software and device painting (LLP 1197 D3–D4).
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
use std::{borrow::Cow, cell::Cell, collections::VecDeque, rc::Rc};
use windows::{
    core::{w, Result, HRESULT},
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
    failure: Rc<Cell<Option<HRESULT>>>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Style {
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    pub rtl: bool,
    pub space: WhiteSpace,
}

fn content(text: &str, space: WhiteSpace) -> Vec<u16> {
    if space.preserves() {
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

impl Style {
    pub fn format(&self, factory: &IDWriteFactory) -> Result<IDWriteTextFormat> {
        unsafe {
            let format = factory.CreateTextFormat(
                w!("Segoe UI"),
                None,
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
            format.SetWordWrapping(match self.space {
                WhiteSpace::Pre | WhiteSpace::Nowrap => DWRITE_WORD_WRAPPING_NO_WRAP,
                _ => DWRITE_WORD_WRAPPING_WHOLE_WORD,
            })?;
            Ok(format)
        }
    }
}

impl Measurer {
    pub fn new() -> Result<Self> {
        Ok(Self {
            factory: unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? },
            failure: Rc::default(),
        })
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
        let chars = content(text, style.space);
        unsafe {
            let format = style.format(&self.factory)?;
            self.factory
                .CreateTextLayout(&chars, &format, width.max(1.), height.max(1.))
        }
    }

    fn metrics(&self, request: &Measurement<'_>) -> Result<Metrics> {
        let runs = request.runs;
        let text = match runs {
            [only] => Cow::Borrowed(only.text.as_ref()),
            _ => Cow::Owned(runs.iter().map(|run| run.text.as_ref()).collect::<String>()),
        };
        let face = runs.first().map_or(request.paragraph.strut, |r| r.style);
        let style = Style {
            size: face.font_size,
            weight: face.font_weight,
            italic: face.font_style as u8 != 0,
            rtl: request.paragraph.direction as u8 != 0,
            space: request.paragraph.white_space,
        };
        let width = match request.width {
            AxisOffer::MinContent => 1.,
            AxisOffer::MaxContent => 16_777_216.,
            AxisOffer::Definite(width) => width.round(),
        };
        let layout = self.layout(&text, &style, (width, 16_777_216.))?;
        space_lines(&layout, face.line_height)
    }
}

// Split extra leading equally above and below the natural line.
fn space_lines(layout: &IDWriteTextLayout, height: Option<f32>) -> Result<Metrics> {
    let mut m = DWRITE_TEXT_METRICS::default();
    unsafe {
        layout.GetMetrics(&mut m)?;
        let mut lines = vec![DWRITE_LINE_METRICS::default(); m.lineCount as usize];
        layout.GetLineMetrics(Some(&mut lines), &mut m.lineCount)?;
        let line = lines.first().copied().unwrap_or_default();
        let mut baseline = line.baseline;
        if let Some(h) = height {
            baseline += (h - line.height) / 2.;
            layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, h, baseline)?;
            layout.GetMetrics(&mut m)?;
        }
        Ok(Metrics::new(m.width.ceil(), m.height.ceil(), baseline))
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
type Shape = (Style, Option<f32>, i32, i32, bool, u32);

/// Per-window DirectWrite metrics and drawing on the window's STA thread.
pub struct Labels {
    /// Map layout units to the client pixels of the next frame.
    pub grid: Grid,
    pub(super) shown: Grid,
    measure: Measurer,
    layouts: VecDeque<(Box<str>, Shape, IDWriteTextLayout)>,
    software: Option<Software>,
    pub(super) pending: Vec<Ink>,
    _apartment: Apartment,
}

impl Labels {
    pub fn new() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let apartment = Apartment;
            Ok(Self {
                grid: Grid::ONE,
                shown: Grid::ONE,
                measure: Measurer::new()?,
                layouts: VecDeque::new(),
                software: None,
                pending: Vec::new(),
                _apartment: apartment,
            })
        }
    }

    /// Use these metrics when creating the engine for this window.
    pub fn platform(&self) -> Box<dyn StyledPlatform> {
        Box::new(self.measure.clone())
    }

    /// Check both measurement and drawing before presenting the frame.
    pub fn check(&self) -> std::result::Result<(), String> {
        self.measure.check()
    }

    fn prepare(&mut self, view: &View<'_>, frame: &Frame, label: Label<'_>) -> Result<Option<Ink>> {
        let clip = self.grid.clip(label.clip).within(frame.bounds());
        if clip.rect.is_empty() || label.text.is_empty() || label.ink & 255 == 0 {
            return Ok(None);
        }
        let snapshot = view.snapshot;
        let id = match snapshot.item(label.id) {
            Some(item) if label.button && item.children.len() == 1 => item.children[0],
            _ => label.id,
        };
        let meta = view.companion.nodes.get(&id);
        let paragraph = meta.and_then(|m| m.paragraph);
        let style = Style {
            size: paragraph.filter(|p| p.size > 0.).map_or(16., |p| p.size),
            weight: paragraph.filter(|p| p.weight > 0).map_or(400, |p| p.weight),
            italic: meta.is_some_and(|m| m.font_slant != 0),
            rtl: paragraph.and_then(|p| p.rtl).unwrap_or(false),
            space: label.white_space,
        };
        let rect = label.rect;
        let alignment = if label.button {
            2
        } else {
            snapshot.row::<TextStyle>(id).map_or(0, |s| s.0.alignment)
        };
        let centered = label.button || label.field(view);
        let height = paragraph.and_then(|p| p.line_height);
        let key = (style, height, rect.w, rect.h, centered, alignment);
        // The same layout may still be in a displayed text layer. Set its
        // alignments only on a miss. Every paint recomputes origin and clip.
        let cached = self
            .layouts
            .iter()
            .find(|(s, k, _)| *k == key && s.as_ref() == label.text);
        let layout = if let Some((_, _, layout)) = cached {
            layout.clone()
        } else {
            let layout = self
                .measure
                .layout(label.text, &style, (rect.w as f32, rect.h as f32))?;
            if height.is_some() {
                space_lines(&layout, height)?;
            }
            unsafe {
                if alignment == 2 {
                    layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                } else if matches!(alignment, 1 | 3) && (alignment == 3) != style.rtl {
                    layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                }
                if centered {
                    layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                }
            }
            if label.text.len() <= 256 {
                self.layouts
                    .push_front((label.text.into(), key, layout.clone()));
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
            Ok(Some(Ink {
                layout,
                transform: Matrix3x2::scale(sx, sy)
                    * Matrix3x2::translation(rect.x as f32, rect.y as f32),
                color: color(label.ink | 255),
                opacity: label.ink & 255,
                clip,
                bounds: ink,
                at: 0,
            }))
        }
    }

    fn paint(&mut self, frame: &mut Frame, ink: &Ink) -> Result<()> {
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
        }
    }
}

fn color(rgba: u32) -> D2D1_COLOR_F {
    let [r, g, b, a] = rgba.to_be_bytes().map(|v| f32::from(v) / 255.);
    D2D1_COLOR_F { r, g, b, a }
}

const PREMULTIPLIED_BGRA: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT {
    format: DXGI_FORMAT_B8G8R8A8_UNORM,
    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
};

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
                    pixelFormat: PREMULTIPLIED_BGRA,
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
    *pixel = channel(3) | channel(2) | channel(1) | channel(0);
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
