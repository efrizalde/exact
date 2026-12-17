//! Render and publish the exact same DirectWrite geometry for local
//! editing, composition ranges and hit testing.
mod bounds;
mod caret;
mod visible;
use super::{prepare::Preparation, require, viewport::Layout, Motion, Reveal, Store, VIEW};
use std::{
    cell::Cell,
    ops::Range,
    rc::{Rc, Weak},
};
use windows::Win32::{
    Foundation::*,
    Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        Gdi::*,
    },
    UI::{Input::KeyboardAndMouse::GetFocus, TextServices::*, WindowsAndMessaging::*},
};
use windows_core::{Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

/// The range is relative to a hard paragraph, in UTF-16 units.
#[derive(PartialEq)]
pub struct Decoration {
    pub range: Range<usize>,
    pub rgba: u32,
    pub italic: bool,
}

#[derive(PartialEq)]
struct Composition {
    range: Range<usize>,
    target: Option<Range<usize>>,
}

// Without a selection the field bitmap already holds the normal pixels.
// Once highlighted, keep both sources so Shift can cross the anchor.
enum Reuse {
    Plain(ID2D1DCRenderTarget),
    Layers {
        target: ID2D1DCRenderTarget,
        normal: ID2D1Bitmap,
        highlight: Highlight,
    },
}

struct Highlight {
    surface: ID2D1BitmapRenderTarget,
    covered: Vec<RECT>,
    foreground: u32,
    background: u32,
}

fn region(b: RECT) -> D2D_RECT_F {
    D2D_RECT_F {
        left: b.left as f32,
        top: b.top as f32,
        right: b.right as f32,
        bottom: b.bottom as f32,
    }
}

impl Highlight {
    unsafe fn new(target: &ID2D1DCRenderTarget, colors: &Selection) -> Result<Self> {
        let surface = target.CreateCompatibleRenderTarget(
            None,
            None,
            None,
            D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
        )?;
        Ok(Self {
            surface,
            covered: Vec::new(),
            foreground: colors.foreground,
            background: colors.background,
        })
    }
}

unsafe fn snapshot(
    target: &ID2D1DCRenderTarget,
    field: Option<&IDWriteBitmapRenderTarget>,
) -> Result<ID2D1Bitmap> {
    let size = target.GetPixelSize();
    let properties = D2D1_BITMAP_PROPERTIES {
        pixelFormat: target.GetPixelFormat(),
        dpiX: 96.,
        dpiY: 96.,
    };
    if let Some(field) = field {
        // The previous paint flushed GDI. Copy before drawing into this DC again.
        let data = field
            .cast::<IDWriteBitmapRenderTarget2>()?
            .GetBitmapData()?;
        require(!data.pixels.is_null() && (size.width, size.height) == (data.width, data.height))?;
        target.CreateBitmap(size, Some(data.pixels.cast()), data.width * 4, &properties)
    } else {
        let bitmap = target.CreateBitmap(size, None, 0, &properties)?;
        bitmap.CopyFromRenderTarget(None, target, None)?;
        Ok(bitmap)
    }
}

struct Ink {
    reuse: Option<Reuse>,
    colored: bool,
    placeholder: bool,
    layout: Weak<Layout>,
    selected: Option<Selection>,
    marked: Option<Composition>,
}

#[derive(Clone, Copy)]
pub(super) enum Navigation {
    Paint,
    Queued(Motion),
    Immediate(Motion),
}

#[derive(PartialEq)]
struct Selection {
    range: Range<usize>,
    background: u32,
    foreground: u32,
}

fn color(value: u32) -> D2D1_COLOR_F {
    let [r, g, b, _] = value.to_le_bytes().map(|n| n as f32 / 255.);
    D2D1_COLOR_F { r, g, b, a: 1. }
}

#[cfg(feature = "gpu-fields")]
#[derive(Default)]
enum Device {
    #[default]
    Cold,
    Ready(ID2D1DCRenderTarget, ID2D1SolidColorBrush),
    Software,
}

/// One window thread can reuse the same drawing target across ordinary
/// fields. Each field retains its own bitmap, caret and layout.
#[cfg(feature = "gpu-fields")]
#[derive(Default, Clone)]
pub struct FieldDevice(Rc<std::cell::RefCell<Device>>);

#[cfg(feature = "gpu-fields")]
impl FieldDevice {
    pub fn line(&self, hwnd: HWND) -> Result<Line> {
        let mut line = Line::interactive(hwnd)?;
        line.device = Some(self.clone());
        Ok(line)
    }

    pub fn active(&self) -> bool {
        self.0.try_borrow().is_ok_and(|state| match &*state {
            Device::Ready(target, _) => unsafe {
                target
                    .IsSupported(&Line::properties(D2D1_RENDER_TARGET_TYPE_HARDWARE))
                    .as_bool()
            },
            _ => false,
        })
    }

    fn paint(
        &self,
        draw: impl FnOnce(&ID2D1DCRenderTarget, &ID2D1SolidColorBrush) -> Result<bool>,
    ) -> Option<bool> {
        let mut state = self.0.try_borrow_mut().ok()?;
        if matches!(*state, Device::Cold) {
            let open = || -> Result<Device> {
                let target = Line::target(D2D1_RENDER_TARGET_TYPE_HARDWARE)?;
                let brush = unsafe { target.CreateSolidColorBrush(&color(0), None)? };
                Ok(Device::Ready(target, brush))
            };
            *state = open().unwrap_or(Device::Software);
        }
        let Device::Ready(target, brush) = &*state else {
            return None;
        };
        match draw(target, brush) {
            Ok(colored) => Some(colored),
            Err(_) => {
                *state = Device::Software;
                None
            }
        }
    }
}

pub struct Line {
    #[cfg(feature = "gpu-fields")]
    device: Option<FieldDevice>,
    pub(super) factory: IDWriteFactory,
    pub(super) target: ID2D1DCRenderTarget,
    pub(super) decorate: fn(usize, &[u16]) -> Vec<Decoration>,
    pub(super) prepare: Option<Preparation>,
    ink: ID2D1SolidColorBrush,
    placeholder: Option<(Vec<u16>, ID2D1SolidColorBrush)>,
    bitmap: IDWriteBitmapRenderTarget,
    rendered: Cell<Option<Ink>>,
}

unsafe fn caret_width(available: i32) -> Result<i32> {
    let mut width = 0u32;
    SystemParametersInfoW(
        SPI_GETCARETWIDTH,
        0,
        Some(std::ptr::from_mut(&mut width).cast()),
        Default::default(),
    )?;
    Ok((width as i32).clamp(1, available))
}

impl Line {
    pub fn new() -> Result<Self> {
        Self::decorated(|_, _| Vec::new())
    }

    /// Plain text control. Drop before destroying its window.
    /// A pending draw returns TS_E_NOLAYOUT and schedules a repaint.
    pub fn interactive(hwnd: HWND) -> Result<Self> {
        require(!hwnd.is_invalid())?;
        let mut line = Self::new()?;
        line.prepare = Some(Preparation::new(hwnd));
        Ok(line)
    }

    /// Empty fields use the live layout's format. The hint has no text positions.
    pub fn with_placeholder(mut self, text: &str, rgba: u32) -> Result<Self> {
        let [r, g, b, a] = rgba.to_be_bytes().map(|v| v as f32 / 255.);
        let brush = unsafe {
            self.target
                .CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a }, None)?
        };
        self.placeholder = Some((text.encode_utf16().collect(), brush));
        self.rendered.take();
        Ok(self)
    }

    /// Use the same software rasterizer for the form labels and the editor.
    pub fn software_target() -> Result<ID2D1DCRenderTarget> {
        Self::target(D2D1_RENDER_TARGET_TYPE_SOFTWARE)
    }

    fn properties(kind: D2D1_RENDER_TARGET_TYPE) -> D2D1_RENDER_TARGET_PROPERTIES {
        D2D1_RENDER_TARGET_PROPERTIES {
            r#type: kind,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.,
            dpiY: 96.,
            ..Default::default()
        }
    }

    fn target(kind: D2D1_RENDER_TARGET_TYPE) -> Result<ID2D1DCRenderTarget> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            d2d.CreateDCRenderTarget(&Self::properties(kind))
        }
    }

    pub fn decorated(decorate: fn(usize, &[u16]) -> Vec<Decoration>) -> Result<Self> {
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let bitmap = factory
                .GetGdiInterop()?
                .CreateBitmapRenderTarget(None, 1, 1)?;
            let target = Self::software_target()?;
            let ink = target.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    a: 1.,
                    ..Default::default()
                },
                None,
            )?;
            Ok(Self {
                #[cfg(feature = "gpu-fields")]
                device: None,
                factory,
                target,
                decorate,
                prepare: None,
                ink,
                placeholder: None,
                bitmap,
                rendered: Cell::default(),
            })
        }
    }

    unsafe fn raster(
        &self,
        view: &Layout,
        field: RECT,
        frame: &mut Ink,
        placeholder: Option<&(Vec<u16>, ID2D1SolidColorBrush)>,
        mut local: RECT,
    ) -> Result<bool> {
        let (width, height) = (field.right, field.bottom);
        let size = self.bitmap.GetSize()?;
        if (size.cx, size.cy) != (width, height) {
            local = field;
            self.bitmap.Resize(width as u32, height as u32)?;
        }
        let memory = self.bitmap.GetMemoryDC();
        if let Some((text, brush)) = placeholder {
            self.target.BindDC(memory, &field)?;
            let row = view.paragraphs.front().ok_or(E_FAIL)?;
            let bounds = D2D_RECT_F {
                left: row.x,
                top: row.y,
                right: width as f32,
                bottom: height as f32,
            };
            self.target.BeginDraw();
            self.target.Clear(Some(&color(0xffffff)));
            self.target.DrawText(
                text,
                &row.layout,
                &bounds,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.target.EndDraw(None, None)?;
            return Ok(false);
        }
        let mut paint =
            |target: &ID2D1DCRenderTarget, ink: &ID2D1SolidColorBrush| -> Result<bool> {
                target.BindDC(memory, &local)?;
                Self::paint_text(
                    target,
                    ink,
                    self.prepare.as_ref().map(|_| &self.bitmap),
                    view,
                    field,
                    local,
                    frame,
                )
            };
        #[cfg(feature = "gpu-fields")]
        let hardware = self
            .device
            .as_ref()
            .and_then(|device| device.paint(&mut paint));
        #[cfg(not(feature = "gpu-fields"))]
        let hardware = None;
        let colored = match hardware {
            Some(colored) => colored,
            None => paint(&self.target, &self.ink)?,
        };
        if let Some(mark) = &frame.marked {
            let underline = |range: &Range<usize>, height| -> Result<()> {
                for b in view.boxes(range.clone())? {
                    PatBlt(
                        memory,
                        b.left,
                        b.bottom - height,
                        b.right - b.left,
                        height,
                        BLACKNESS,
                    )
                    .ok()?;
                }
                Ok(())
            };
            underline(&mark.range, 1)?;
            if let Some(target) = &mark.target {
                underline(target, 2)?;
            }
        }
        Ok(colored)
    }

    unsafe fn paint_text(
        target: &ID2D1DCRenderTarget,
        ink: &ID2D1SolidColorBrush,
        interactive: Option<&IDWriteBitmapRenderTarget>,
        view: &Layout,
        field: RECT,
        local: RECT,
        frame: &mut Ink,
    ) -> Result<bool> {
        let (width, height) = (field.right, field.bottom);
        let draw = |target: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush, paper, local| {
            let mut visible_only = interactive.is_some();
            'paint: loop {
                // Retained pixels may still contain color glyphs.
                let mut colored = local != field;
                target.Clear(Some(&color(paper)));
                for row in &view.paragraphs {
                    if row.y + row.height <= 0. || row.y >= height as f32 {
                        continue;
                    }
                    // Ink can cross a narrow edit from either side or the row above.
                    if visible_only
                        && (local != field || row.height > height as f32 || row.x < -(width as f32))
                    {
                        match visible::draw(target, brush, row, local) {
                            Ok(color) => colored |= color,
                            Err(_) => {
                                // A callback can fail after drawing. Clear
                                // partial ink before retrying the rectangle.
                                visible_only = false;
                                continue 'paint;
                            }
                        }
                    } else {
                        // Only the run visitor can rule out color glyphs.
                        colored = true;
                        target.DrawTextLayout(
                            Vector2 {
                                X: row.x - local.left as f32,
                                Y: row.y - local.top as f32,
                            },
                            &row.layout,
                            brush,
                            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        );
                    }
                }
                break colored;
            }
        };
        // Use one selection layer even across many bidi runs.
        // Changing effects on the layout would also change saved undo views.
        // Limit the two retained BGRA layers to 2 MiB in total.
        let cache = interactive
            .filter(|_| frame.marked.is_none() && i64::from(width) * i64::from(height) <= 262_144);
        let mut normal = None;
        let mut overlay = None;
        match frame.reuse.take() {
            Some(Reuse::Plain(owner)) if owner == *target && frame.selected.is_some() => {
                normal = cache.and_then(|field| snapshot(target, Some(field)).ok());
            }
            Some(Reuse::Layers {
                target: owner,
                normal: base,
                highlight,
            }) if owner == *target => {
                normal = Some(base);
                if frame.selected.as_ref().is_none_or(|s| {
                    s.foreground == highlight.foreground && s.background == highlight.background
                }) {
                    overlay = Some(highlight);
                }
            }
            _ => {}
        }
        let mut boxes = Vec::new();
        if let Some(selection) = &frame.selected {
            boxes = view.boxes(selection.range.clone())?;
            boxes.retain_mut(|b| {
                let original = *b;
                IntersectRect(b, &local, &original).as_bool()
            });
            if !boxes.is_empty() {
                let layer = match &mut overlay {
                    Some(layer) => layer,
                    None => overlay.insert(Highlight::new(target, selection)?),
                };
                // Repeated visits to long monochrome layouts cost more than one paint.
                let requested = if normal.is_some() && frame.colored {
                    &boxes[..]
                } else {
                    std::slice::from_ref(&field)
                };
                if let Some(strip) = bounds::highlight(&mut layer.covered, requested, field) {
                    let surface = &layer.surface;
                    let brush =
                        surface.CreateSolidColorBrush(&color(selection.foreground), None)?;
                    surface.BeginDraw();
                    if strip == field {
                        draw(surface, &brush, selection.background, field);
                    } else {
                        // The existing damage painter draws relative to the damaged corner.
                        surface.PushAxisAlignedClip(&region(strip), D2D1_ANTIALIAS_MODE_ALIASED);
                        surface.SetTransform(&Matrix3x2::translation(
                            strip.left as f32,
                            strip.top as f32,
                        ));
                        draw(surface, &brush, selection.background, strip);
                        surface.SetTransform(&Matrix3x2::identity());
                        surface.PopAxisAlignedClip();
                    }
                    surface.EndDraw(None, None)?;
                }
            }
        }
        let bitmap = overlay
            .as_ref()
            .map(|layer| layer.surface.GetBitmap())
            .transpose()?;
        target.BeginDraw();
        let colored = if let Some(bitmap) = &normal {
            target.DrawBitmap(
                bitmap,
                None,
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                None,
            );
            frame.colored
        } else {
            draw(target, ink, 0xffffff, local)
        };
        if let (Some(highlight), Some(bitmap)) = (overlay, bitmap) {
            // Snapshot the normal text before applying any selection boxes.
            if cache.is_some() && normal.is_none() {
                normal = snapshot(target, None).ok();
            }
            for b in boxes {
                let dest = region(b);
                target.DrawBitmap(
                    &bitmap,
                    Some(&dest),
                    1.,
                    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    Some(&dest),
                );
            }
            if cache.is_some() {
                frame.reuse = normal.map(|normal| Reuse::Layers {
                    target: target.clone(),
                    normal,
                    highlight,
                });
            }
        }
        target.EndDraw(None, None)?;
        if cache.is_some() && frame.selected.is_none() && frame.reuse.is_none() {
            frame.reuse = Some(Reuse::Plain(target.clone()));
        }
        Ok(colored)
    }

    /// Paint in physical client coordinates. Publish geometry only after the
    /// pixels are committed. Call invalidate_geometry on a transform change.
    pub fn paint(&self, store: &Store, rect: RECT, dpi: u32) -> Result<()> {
        self.draw(store, rect, dpi, 0).map(|_| ())
    }

    /// Scroll by visual lines, returning the number of newly shaped paragraphs.
    pub fn draw(&self, store: &Store, rect: RECT, dpi: u32, scroll: i32) -> Result<usize> {
        self.render(store, rect, dpi, scroll, Navigation::Paint, false)
    }

    /// Request the missing rows for a queued key. If an edit follows,
    /// keep the old pixels until the edit is accepted or refused.
    pub fn prepare_for_key(
        &self,
        store: &Store,
        rect: RECT,
        dpi: u32,
        motion: Motion,
        before_edit: bool,
    ) -> Result<()> {
        require(!store.is_composing() && (!before_edit || store.preparing()))?;
        self.render(store, rect, dpi, 0, Navigation::Queued(motion), before_edit)
            .map(|_| ())
    }

    /// A pointer hit or visual motion must precede any following edit.
    /// A missing layout here requires the synchronous native reference.
    pub fn paint_for_navigation(
        &self,
        store: &Store,
        rect: RECT,
        dpi: u32,
        motion: Motion,
    ) -> Result<()> {
        self.render(store, rect, dpi, 0, Navigation::Immediate(motion), false)
            .map(|_| ())
    }

    fn render(
        &self,
        store: &Store,
        rect: RECT,
        dpi: u32,
        scroll: i32,
        navigation: Navigation,
        before_edit: bool,
    ) -> Result<usize> {
        require(
            rect.right > rect.left && rect.bottom > rect.top && dpi > 0 && !store.hwnd.is_invalid(),
        )?;
        store.finish_appends()?;
        if store.lock.get() != 0 {
            return Err(TS_E_SYNCHRONOUS.into());
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        unsafe {
            let mut origin = POINT::default();
            ClientToScreen(store.hwnd, &mut origin).ok()?;
            let mut bounds = rect;
            OffsetRect(&mut bounds, origin.x, origin.y).ok()?;
            let cursor = caret_width(width)?;
            require(self.prepare.as_ref().is_none_or(|p| p.hwnd == store.hwnd))?;
            let scroll = scroll.saturating_add(store.waiting.get().unwrap_or_default());
            store.ready_rows.take();
            let view = match Layout::build(self, store, bounds, dpi, scroll, cursor, navigation) {
                Err(e) if e.code() == TS_E_NOLAYOUT => {
                    store.waiting.set(Some(scroll));
                    store.clear_caret()?;
                    return Err(e);
                }
                result => Rc::new(result?),
            };
            if let Some(prepare) = &self.prepare {
                prepare.finished()?;
            }
            let (selection, marked, placeholder) = {
                let doc = store.document.borrow();
                let mark = doc.composition().map(|range| Composition {
                    range,
                    target: store.target.borrow().clone(),
                });
                let placeholder = self
                    .placeholder
                    .as_ref()
                    .filter(|_| doc.units() == 0 && mark.is_none());
                (doc.selection(), mark, placeholder)
            };
            if before_edit && view.caret(store.active_end(&selection))?.is_some() {
                // Retain the full view for undo. The outstanding paint keeps
                // pointer hits and text services from reading its coordinates.
                self.keep_layout(store, &view);
                store.ready_rows.replace(Some(view.clone()));
                return Ok(view.shaped);
            }
            let focused = GetFocus() == store.hwnd;
            let caret = if focused && selection.is_empty() {
                view.caret(store.active_end(&selection))?
            } else {
                None
            };
            let selected = (focused && !selection.is_empty()).then(|| Selection {
                range: selection,
                background: GetSysColor(COLOR_HIGHLIGHT),
                foreground: GetSysColor(COLOR_HIGHLIGHTTEXT),
            });
            let previous = self
                .rendered
                .take()
                .filter(|ink| ink.placeholder == placeholder.is_some() && ink.marked == marked);
            let mut frame = Ink {
                layout: Rc::downgrade(&view),
                colored: false,
                placeholder: placeholder.is_some(),
                selected,
                marked,
                reuse: None,
            };
            let old = previous.and_then(|ink| Some((ink.layout.upgrade()?, ink)));
            let field = RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            };
            let area = match old {
                Some((old, ink)) if view.same_ink(&old) => {
                    frame.colored = ink.colored;
                    if focused {
                        frame.reuse = ink.reuse;
                    }
                    if ink.selected == frame.selected {
                        RECT::default()
                    } else {
                        field
                    }
                }
                Some((old, ink))
                    if self.prepare.is_some()
                        && ink.selected.is_none()
                        && frame.selected.is_none()
                        && frame.marked.is_none()
                        && store
                            .layout
                            .borrow()
                            .as_ref()
                            .is_some_and(|l| Rc::ptr_eq(l, &old)) =>
                {
                    frame.colored = ink.colored;
                    view.edited_pair(&old, ink.colored)
                        .and_then(|(a, b)| {
                            visible::retain(self.bitmap.GetMemoryDC(), a, b, field).ok()
                        })
                        .unwrap_or(field)
                }
                _ => field,
            };
            if !IsRectEmpty(&area).as_bool() {
                frame.colored = self.raster(&view, field, &mut frame, placeholder, area)?;
            }
            self.rendered.set(Some(frame));
            if store.document.borrow().revision() != view.revision {
                return Err(TS_E_NOLAYOUT.into());
            }
            let position = caret.map(|(x, y, h)| {
                let left = (rect.left + x.round() as i32).clamp(rect.left, rect.right - cursor);
                let top = (rect.top + y.round() as i32).clamp(rect.top, rect.bottom - 1);
                RECT {
                    left,
                    top,
                    right: left + cursor,
                    bottom: (rect.top + (y + h).ceil() as i32).clamp(top + 1, rect.bottom),
                }
            });
            caret::paint(store.hwnd, position, || {
                let dc = GetDC(Some(store.hwnd));
                if dc.is_invalid() {
                    return Err(E_FAIL.into());
                }
                // BitBlt can fail on a private desktop when a hidden
                // window has an empty clip. Keep the bitmap for first show.
                let result = match GetClipBox(dc, &mut RECT::default()) {
                    NULLREGION => Ok(()),
                    _ => BitBlt(
                        dc,
                        rect.left,
                        rect.top,
                        width,
                        height,
                        Some(self.bitmap.GetMemoryDC()),
                        0,
                        0,
                        SRCCOPY,
                    ),
                }
                .and_then(|_| GdiFlush().ok());
                ReleaseDC(Some(store.hwnd), dc);
                result
            })?;
            store.reveal.set(Reveal::Pinned);
            let resumed = store.waiting.take().is_some();
            store.moved.set(false);
            let previous = self.keep_layout(store, &view);
            if resumed || previous.is_none_or(|old| view.changed(&old)) {
                if let Some(sink) = store
                    .subscription()
                    .filter(|s| s.mask & TS_AS_LAYOUT_CHANGE != 0)
                {
                    sink.callback.OnLayoutChange(TS_LC_CHANGE, VIEW)?;
                }
            }
            Ok(view.shaped)
        }
    }

    fn keep_layout(&self, store: &Store, view: &Rc<Layout>) -> Option<Rc<Layout>> {
        let previous = store.layout.replace(Some(view.clone()));
        if let Some(old) = previous.as_ref().filter(|_| self.prepare.is_some()) {
            if let Some(history) = store.history.borrow_mut().as_mut() {
                history.remember(old, view);
            }
        }
        previous
    }
}

impl Store {
    pub fn owned_caret(&self) -> Result<Option<RECT>> {
        caret::owned(self.hwnd)
    }

    pub fn clear_caret(&self) -> Result<()> {
        caret::clear(self.hwnd)
    }

    pub fn preparing(&self) -> bool {
        self.waiting.get().is_some()
    }

    /// Position and size changes retire screen coordinates immediately.
    /// Paragraphs at the same width and scale can still supply their glyphs.
    pub fn invalidate_geometry(&self) {
        self.ready_rows.take();
        self.moved.set(true);
    }

    /// A font change also retires layouts waiting on the worker.
    pub fn invalidate_layout(&self) {
        self.font_epoch.set(self.font_epoch.get().wrapping_add(1));
        if let Some(history) = self.history.borrow_mut().as_mut() {
            history.saved = [None, None];
        }
        self.waiting.take();
        self.ready_rows.take();
        self.layout.take();
    }

    pub(super) fn painted_layout(&self) -> Option<Rc<Layout>> {
        self.layout
            .borrow()
            .as_ref()
            .filter(|l| {
                !self.moved.get()
                    && !self.preparing()
                    && l.revision == self.document.borrow().revision()
            })
            .cloned()
    }

    pub(super) fn key_layout(&self) -> Option<Rc<Layout>> {
        if self.preparing() && !self.is_composing() {
            return self
                .ready_rows
                .borrow()
                .as_ref()
                .filter(|l| l.revision == self.document.borrow().revision())
                .cloned();
        }
        self.painted_layout()
    }

    pub(super) fn with_layout<T>(&self, read: impl FnOnce(&Layout) -> Result<T>) -> Result<T> {
        let current = self.painted_layout().ok_or(TS_E_NOLAYOUT)?;
        read(&current)
    }

    pub(super) fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() && !IsIconic(self.hwnd).as_bool() }
    }
}
