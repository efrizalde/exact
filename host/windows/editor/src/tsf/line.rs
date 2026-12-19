//! Render and publish the exact same DirectWrite geometry for local
//! editing, composition ranges and hit testing.
mod bounds;
mod caret;
mod color;
mod visible;
use super::{prepare::Preparation, require, viewport::Layout, Decoration, Motion, Store, VIEW};
use std::{
    cell::{Cell, RefCell},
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
use windows_core::Result;
use windows_numerics::Vector2;

#[derive(PartialEq)]
struct Composition {
    range: Range<usize>,
    target: Option<Range<usize>>,
}

// Without a selection the field bitmap already holds the normal pixels.
// Once highlighted, keep both sources so Shift can cross the anchor.
enum Reuse {
    Plain,
    Layers {
        normal: IDWriteBitmapRenderTarget,
        highlight: Highlight,
    },
}

struct Highlight {
    surface: IDWriteBitmapRenderTarget,
    covered: Vec<RECT>,
    foreground: u32,
    background: u32,
}

fn extent(right: i32, bottom: i32) -> RECT {
    RECT {
        right,
        bottom,
        ..Default::default()
    }
}

unsafe fn copy(source: HDC, dest: HDC, rect: RECT) -> Result<()> {
    let (x, y) = (rect.left, rect.top);
    BitBlt(
        dest,
        x,
        y,
        rect.right - x,
        rect.bottom - y,
        Some(source),
        x,
        y,
        SRCCOPY,
    )
}

struct Ink {
    #[cfg(feature = "gpu-fields")]
    hardware: Weak<Hardware>,
    reuse: Option<Reuse>,
    saved: Vec<(Weak<Layout>, IDWriteBitmapRenderTarget)>,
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

fn rgba(value: u32) -> D2D1_COLOR_F {
    let [r, g, b, a] = value.to_be_bytes().map(|v| v as f32 / 255.);
    D2D1_COLOR_F { r, g, b, a }
}

fn color(value: u32) -> D2D1_COLOR_F {
    let [r, g, b, _] = value.to_le_bytes().map(|n| n as f32 / 255.);
    D2D1_COLOR_F { r, g, b, a: 1. }
}

#[cfg(feature = "gpu-fields")]
mod device;

#[cfg(feature = "gpu-fields")]
struct Hardware {
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
}

/// One window thread can reuse the same drawing target across ordinary
/// fields. Each field retains its own bitmap, caret and layout.
#[cfg(feature = "gpu-fields")]
#[derive(Default, Clone)]
pub struct FieldDevice {
    state: Rc<RefCell<device::Device<Hardware>>>,
    idle: Rc<Cell<Option<ID2D1Factory>>>,
}

#[cfg(feature = "gpu-fields")]
impl FieldDevice {
    pub fn line(&self, hwnd: HWND) -> Result<Line> {
        let mut line = Line::interactive(hwnd)?;
        line.device = Some(self.clone());
        Ok(line)
    }

    pub fn active(&self) -> bool {
        self.state.borrow().current().is_some()
    }

    pub fn hidden(&self) {
        if self.active() {
            let old = self.state.take();
            let hardware = old.current().unwrap();
            self.idle.set(unsafe { hardware.target.GetFactory().ok() });
        }
    }

    pub fn display_changed(&self) {
        self.idle.take();
        self.state.borrow_mut().display_changed();
    }

    pub fn session_changed(&self, connected: bool) {
        self.idle.take();
        self.state.borrow_mut().session_changed(connected);
    }

    fn acquire(&self) -> Weak<Hardware> {
        self.state.borrow_mut().acquire(|| unsafe {
            let properties = Line::properties(D2D1_RENDER_TARGET_TYPE_HARDWARE);
            let factory: ID2D1Factory = self
                .idle
                .take()
                .or_else(|| D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok())?;
            let target = factory.CreateDCRenderTarget(&properties).ok()?;
            if !target.IsSupported(&properties).as_bool() {
                return None;
            }
            let brush = target.CreateSolidColorBrush(&color(0), None).ok()?;
            Some(Hardware { target, brush })
        })
    }
}

/// The window and window text colors of an active Windows contrast theme.
#[derive(Clone, Copy, PartialEq)]
pub struct Contrast {
    pub paper: COLORREF,
    pub text: COLORREF,
}

pub struct Line {
    contrast: Cell<Option<Contrast>>,
    clip: Cell<Option<(i32, i32)>>,
    #[cfg(feature = "gpu-fields")]
    device: Option<FieldDevice>,
    pub(super) factory: IDWriteFactory,
    pub(super) target: ID2D1DCRenderTarget,
    pub(super) decorate: fn(usize, &[u16]) -> Vec<Decoration>,
    pub(super) prepare: Option<Preparation>,
    ink: ID2D1SolidColorBrush,
    placeholder: Option<(Vec<u16>, ID2D1SolidColorBrush)>,
    bitmap: RefCell<IDWriteBitmapRenderTarget>,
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
    pub fn contrast(&self) -> Option<Contrast> {
        self.contrast.get()
    }

    fn paper(&self) -> u32 {
        self.contrast().map_or(0xffffff, |c| c.paper.0)
    }

    /// Return whether the visible slice in child coordinates changed.
    pub fn set_vertical_clip(&self, field: RECT, page_height: i32) -> bool {
        let height = field.bottom - field.top;
        let clip = (field.top < 0 || field.bottom > page_height).then(|| {
            (
                (-field.top).clamp(0, height),
                (page_height - field.top).clamp(0, height),
            )
        });
        self.clip.replace(clip) != clip
    }

    pub fn set_contrast(&self, colors: Option<Contrast>) {
        if self.contrast.replace(colors) != colors {
            // The layout and caret stay valid. No pixel from the old palette does.
            self.rendered.take();
        }
    }

    pub fn new() -> Result<Self> {
        Self::decorated(|_, _| Vec::new())
    }

    /// Editable text control. Drop before destroying its window.
    /// A pending draw returns TS_E_NOLAYOUT and schedules a repaint.
    pub fn interactive(hwnd: HWND) -> Result<Self> {
        require(!hwnd.is_invalid())?;
        Self::create(|_, _| Vec::new(), Some(Preparation::new(hwnd)))
    }

    /// Empty fields use the live layout's format. The hint has no text positions.
    pub fn with_placeholder(mut self, text: &str, rgba: u32) -> Result<Self> {
        let brush = self.brush(rgba)?;
        self.placeholder = Some((text.encode_utf16().collect(), brush));
        self.rendered.take();
        Ok(self)
    }

    pub(super) fn brush(&self, value: u32) -> Result<ID2D1SolidColorBrush> {
        unsafe { self.target.CreateSolidColorBrush(&rgba(value), None) }
    }

    /// Use the same software rasterizer for the form labels and the editor.
    pub fn software_target() -> Result<ID2D1DCRenderTarget> {
        Self::software(false)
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

    fn software(shared: bool) -> Result<ID2D1DCRenderTarget> {
        unsafe {
            // Worker layouts can hold brushes from this software target.
            let threading = if shared {
                D2D1_FACTORY_TYPE_MULTI_THREADED
            } else {
                D2D1_FACTORY_TYPE_SINGLE_THREADED
            };
            let d2d: ID2D1Factory = D2D1CreateFactory(threading, None)?;
            d2d.CreateDCRenderTarget(&Self::properties(D2D1_RENDER_TARGET_TYPE_SOFTWARE))
        }
    }

    pub fn decorated(decorate: fn(usize, &[u16]) -> Vec<Decoration>) -> Result<Self> {
        Self::create(decorate, None)
    }

    fn create(
        decorate: fn(usize, &[u16]) -> Vec<Decoration>,
        prepare: Option<Preparation>,
    ) -> Result<Self> {
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let bitmap = factory
                .GetGdiInterop()?
                .CreateBitmapRenderTarget(None, 1, 1)?;
            let shared = cfg!(feature = "markdown") && prepare.is_some();
            let target = Self::software(shared)?;
            let ink = target.CreateSolidColorBrush(&color(0), None)?;
            Ok(Self {
                contrast: Cell::default(),
                clip: Cell::default(),
                #[cfg(feature = "gpu-fields")]
                device: None,
                factory,
                target,
                decorate,
                prepare,
                ink,
                placeholder: None,
                bitmap: RefCell::new(bitmap),
                rendered: Cell::default(),
            })
        }
    }

    unsafe fn layer(&self, field: RECT) -> Result<IDWriteBitmapRenderTarget> {
        let gdi = self.factory.GetGdiInterop()?;
        gdi.CreateBitmapRenderTarget(None, field.right as u32, field.bottom as u32)
    }

    unsafe fn snapshot(&self, flush: bool) -> Result<IDWriteBitmapRenderTarget> {
        let dc = self.bitmap.borrow();
        let size = dc.GetSize()?;
        let field = extent(size.cx, size.cy);
        let copy_to = self.layer(field)?;
        copy(dc.GetMemoryDC(), copy_to.GetMemoryDC(), field)?;
        if flush {
            GdiFlush().ok()?;
        }
        Ok(copy_to)
    }

    // The two spare bitmaps can hold color text while no selection needs them.
    // A weak link lets history decide which views survive each edit or resize.
    unsafe fn revisit(
        &self,
        store: &Store,
        old: &Rc<Layout>,
        view: &Layout,
        frame: &mut Ink,
        save: bool,
    ) -> bool {
        let history = store.history.borrow();
        let Some(history) = history.as_ref() else {
            frame.saved.clear();
            return false;
        };
        let saved = &mut frame.saved;
        saved.retain(|(layout, _)| layout.strong_count() > 0);
        let hit = saved
            .iter()
            .position(|(layout, _)| layout.upgrade().is_some_and(|l| view.same_ink(&l)));
        let previous = hit.map(|i| self.bitmap.replace(saved.swap_remove(i).1));
        if save && old.can_save(view, history.reserved(old)) {
            if saved.len() == 2 {
                // Protect the starting width or undo view during a drag.
                let keep = history.saved[0].as_ref();
                let first = keep.is_some_and(|l| saved[0].0.as_ptr() == Rc::as_ptr(l));
                saved.swap_remove(usize::from(first));
            }
            if let Some(bitmap) = previous.or_else(|| self.snapshot(true).ok()) {
                saved.push((Rc::downgrade(old), bitmap));
            }
        }
        hit.is_some()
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
        let size = self.bitmap.borrow().GetSize()?;
        if (size.cx, size.cy) != (width, height) {
            local = field;
            self.bitmap.borrow().Resize(width as u32, height as u32)?;
        }
        let memory = self.bitmap.borrow().GetMemoryDC();
        let contrast = self.contrast();
        let foreground = contrast.map_or(COLORREF(0), |c| c.text);
        if let Some((text, brush)) = placeholder {
            let brush = if contrast.is_some() && brush.GetColor().a > 0. {
                self.ink.SetColor(&color(foreground.0));
                &self.ink
            } else {
                brush
            };
            self.target.BindDC(memory, &field)?;
            let row = view.paragraphs.front().ok_or(E_FAIL)?;
            let bounds = D2D_RECT_F {
                left: row.x,
                top: row.y,
                right: width as f32,
                bottom: height as f32,
            };
            self.target.BeginDraw();
            self.target.Clear(Some(&color(self.paper())));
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
        #[cfg(feature = "gpu-fields")]
        let hardware = self.device.as_ref().and_then(|device| {
            if frame.hardware.ptr_eq(&Weak::new()) {
                return None;
            }
            let result = frame.hardware.upgrade().and_then(|h| {
                self.paint_text(&h.target, &h.brush, view, field, local, frame)
                    .ok()
            });
            let painted = result.is_some();
            if device.state.borrow_mut().finish(&frame.hardware, painted) {
                return result;
            }
            // A failed draw may have overwritten only part of the bitmap.
            frame.hardware = Weak::new();
            frame.saved.clear();
            frame.reuse = None;
            local = field;
            None
        });
        #[cfg(not(feature = "gpu-fields"))]
        let hardware = None;
        let colored = match hardware {
            Some(colored) => colored,
            None => self.paint_text(&self.target, &self.ink, view, field, local, frame)?,
        };
        if let Some(mark) = &frame.marked {
            let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
            SetDCBrushColor(memory, foreground);
            let underline = |range: &Range<usize>, height| -> Result<()> {
                for mut b in view.boxes(range.clone())? {
                    b.top = b.bottom - height;
                    require(FillRect(memory, &b, brush) != 0)?;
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
        &self,
        target: &ID2D1DCRenderTarget,
        ink: &ID2D1SolidColorBrush,
        view: &Layout,
        field: RECT,
        local: RECT,
        frame: &mut Ink,
    ) -> Result<bool> {
        let (width, height) = (field.right, field.bottom);
        let interactive = self.prepare.is_some();
        let memory = self.bitmap.borrow().GetMemoryDC();
        let draw = |dc: HDC, selected: Option<&Selection>, local| -> Result<bool> {
            let (paper, tint) = match selected {
                Some(s) => (s.background, Some(s.foreground)),
                None => (self.paper(), self.contrast().map(|c| c.text.0)),
            };
            let tint = tint.map(color);
            ink.SetColor(&tint.unwrap_or_else(|| color(0)));
            target.BindDC(dc, &local)?;
            target.BeginDraw();
            let mut visible_only = interactive;
            let colored = 'paint: loop {
                // Retained pixels may still contain color glyphs.
                let mut colored = local != field;
                target.Clear(Some(&color(paper)));
                for row in &view.paragraphs {
                    if row.y + row.height <= 0. || row.y >= height as f32 {
                        continue;
                    }
                    // DirectWrite gives each span's brush precedence over the
                    // default ink. Restore its authored color on a normal pass.
                    for (span, brush) in row.effects() {
                        if span.rgba as u8 != 0 {
                            brush.SetColor(&tint.unwrap_or_else(|| rgba(span.rgba)));
                        }
                    }
                    // Ink can cross a narrow edit from either side or the row above.
                    if visible_only
                        && (local != field || row.height > height as f32 || row.x < -(width as f32))
                    {
                        match visible::draw(target, ink, row, local) {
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
                            ink,
                            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        );
                    }
                }
                break colored;
            };
            target.EndDraw(None, None)?;
            Ok(colored)
        };
        // Limit the two retained BGRA layers to 2 MiB in total.
        let cache = interactive
            && frame.marked.is_none()
            && i64::from(width) * i64::from(height) <= 262_144;
        let mut normal = None;
        let mut overlay = None;
        let colored = match frame.reuse.take() {
            // After painting one clip the rest of the bitmap can still be stale.
            Some(Reuse::Plain) if local == field => frame.colored,
            Some(Reuse::Layers {
                normal: base,
                highlight,
            }) if copy(base.GetMemoryDC(), memory, field).is_ok() => {
                normal = Some(base);
                if frame.selected.as_ref().is_none_or(|s| {
                    s.foreground == highlight.foreground && s.background == highlight.background
                }) {
                    overlay = Some(highlight);
                }
                frame.colored
            }
            _ => draw(memory, None, local)?,
        };
        if let Some(selection) = &frame.selected {
            let mut boxes = view.boxes(selection.range.clone())?;
            boxes.retain_mut(|b| {
                let original = *b;
                IntersectRect(b, &local, &original).as_bool()
            });
            if !boxes.is_empty() {
                // Retain plain pixels before overwriting any selected rectangles.
                if cache && normal.is_none() {
                    // Flush once below, after copying the highlights too.
                    normal = self.snapshot(false).ok();
                }
                let layer = match &mut overlay {
                    Some(layer) => layer,
                    None => overlay.insert(Highlight {
                        surface: self.layer(field)?,
                        covered: Vec::new(),
                        foreground: selection.foreground,
                        background: selection.background,
                    }),
                };
                // Repeated visits to long monochrome layouts cost more than one paint.
                let requested = if normal.is_some() && colored {
                    &boxes[..]
                } else {
                    std::slice::from_ref(&field)
                };
                let source = layer.surface.GetMemoryDC();
                if let Some(strip) = bounds::highlight(&mut layer.covered, requested, field) {
                    // Keep selected text grayscale without changing the next field.
                    let mode = target.GetTextAntialiasMode();
                    target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                    let result = draw(source, Some(selection), strip);
                    target.SetTextAntialiasMode(mode);
                    result?;
                }
                for b in boxes {
                    copy(source, memory, b)?;
                }
            }
        }
        if normal.is_some() || overlay.is_some() {
            GdiFlush().ok()?;
        }
        if cache {
            frame.reuse = match (normal, overlay) {
                (Some(normal), Some(highlight)) => Some(Reuse::Layers { normal, highlight }),
                _ if frame.selected.is_none() => Some(Reuse::Plain),
                _ => None,
            };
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
        self.draw_cost(store, rect, dpi, scroll).map(|v| v.0)
    }

    /// Return the new layout count and whether the pixels came from a saved view.
    pub fn draw_cost(
        &self,
        store: &Store,
        rect: RECT,
        dpi: u32,
        scroll: i32,
    ) -> Result<(usize, bool)> {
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
    ) -> Result<(usize, bool)> {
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
            let mut visible = bounds;
            if let Some((top, bottom)) = self.clip.get() {
                visible.top = visible.top.max(origin.y + top);
                visible.bottom = visible.bottom.min(origin.y + bottom);
                if visible.top >= visible.bottom {
                    visible = RECT::default();
                }
            }
            let cursor = caret_width(width)?;
            require(self.prepare.as_ref().is_none_or(|p| p.hwnd == store.hwnd))?;
            let mut turns = store.wheel.take();
            store.ready_rows.take();
            let view = match Layout::build(
                self,
                store,
                (bounds, visible),
                dpi,
                (&turns, scroll),
                cursor,
                navigation,
            ) {
                Err(e) if e.code() == TS_E_NOLAYOUT => {
                    if scroll != 0 {
                        turns.push(scroll);
                    }
                    store.wheel.set(turns);
                    store.waiting.set(true);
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
                self.keep_layout(store, &view, false);
                store.ready_rows.replace(Some(view.clone()));
                return Ok((view.shaped, false));
            }
            let pin = view.pin(store.reveal.get(), scroll != 0 || !turns.is_empty())?;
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
            #[cfg(feature = "gpu-fields")]
            let hardware = self
                .device
                .as_ref()
                .filter(|_| placeholder.is_none() && store.visible())
                .map(FieldDevice::acquire)
                .unwrap_or_default();
            let previous = self
                .rendered
                .take()
                .filter(|ink| ink.placeholder == placeholder.is_some() && ink.marked == marked);
            #[cfg(feature = "gpu-fields")]
            let previous = previous.filter(|ink| hardware.ptr_eq(&ink.hardware));
            let mut frame = Ink {
                #[cfg(feature = "gpu-fields")]
                hardware,
                layout: Rc::downgrade(&view),
                colored: false,
                placeholder: placeholder.is_some(),
                selected,
                marked,
                reuse: None,
                saved: Vec::new(),
            };
            let old = previous.and_then(|ink| Some((ink.layout.upgrade()?, ink)));
            let field = extent(width, height);
            let mut save = false;
            let mut restored = false;
            let empty = [RECT::default(); 2];
            let all = [field, RECT::default()];
            let areas = match old {
                Some((old, ink)) if view.same_ink(&old) => {
                    frame.colored = ink.colored;
                    if focused {
                        frame.reuse = ink.reuse;
                        if frame.selected.is_none() {
                            frame.saved = ink.saved;
                        }
                    }
                    if ink.selected == frame.selected {
                        empty
                    } else {
                        all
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
                    frame.saved = ink.saved;
                    save = ink.colored && matches!(ink.reuse, Some(Reuse::Plain));
                    restored = self.revisit(store, &old, &view, &mut frame, save);
                    if restored {
                        frame.colored = true;
                        frame.reuse = Some(Reuse::Plain);
                        empty
                    } else {
                        frame.colored = ink.colored;
                        view.repaint_pair(&old, ink.colored)
                            .and_then(|(a, b)| {
                                visible::retain(self.bitmap.borrow().GetMemoryDC(), a, b, field)
                                    .ok()
                            })
                            .unwrap_or(all)
                    }
                }
                _ => all,
            };
            for area in areas {
                if !IsRectEmpty(&area).as_bool() {
                    frame.colored = self.raster(&view, field, &mut frame, placeholder, area)?;
                }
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
            let position = position.and_then(|mut r| {
                r.top = r.top.max(visible.top - origin.y);
                r.bottom = r.bottom.min(visible.bottom - origin.y);
                (r.top < r.bottom).then_some(r)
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
                        Some(self.bitmap.borrow().GetMemoryDC()),
                        0,
                        0,
                        SRCCOPY,
                    ),
                }
                .and_then(|_| GdiFlush().ok());
                ReleaseDC(Some(store.hwnd), dc);
                result
            })?;
            store.reveal.set(pin);
            let resumed = store.waiting.take();
            store.moved.set(false);
            let previous = self.keep_layout(store, &view, save);
            if resumed || previous.is_none_or(|old| view.changed(&old)) {
                if let Some(sink) = store
                    .subscription()
                    .filter(|s| s.mask & TS_AS_LAYOUT_CHANGE != 0)
                {
                    sink.callback.OnLayoutChange(TS_LC_CHANGE, VIEW)?;
                }
            }
            Ok((view.shaped, restored))
        }
    }

    fn keep_layout(&self, store: &Store, view: &Rc<Layout>, save: bool) -> Option<Rc<Layout>> {
        let previous = store.layout.replace(Some(view.clone()));
        if let Some(old) = previous
            .as_ref()
            .filter(|old| self.prepare.is_some() && (save || !view.scrolled_from(old)))
        {
            if let Some(history) = store.history.borrow_mut().as_mut() {
                history.remember(old, view);
            }
        }
        previous
    }
}

fn visible_root(hwnd: HWND) -> Option<HWND> {
    unsafe {
        let root = GetAncestor(hwnd, GA_ROOT);
        (IsWindowVisible(hwnd).as_bool() && !IsIconic(root).as_bool()).then_some(root)
    }
}

/// Field visibility includes the border and padding, even before the
/// first text layout or when the only visible part contains no text.
pub fn field_offscreen(hwnd: HWND) -> Result<bool> {
    let Some(root) = visible_root(hwnd) else {
        return Ok(true);
    };
    unsafe {
        let mut field = RECT::default();
        GetWindowRect(hwnd, &mut field)?;
        let mut page = RECT::default();
        GetClientRect(root, &mut page)?;
        let mut origin = POINT::default();
        ClientToScreen(root, &mut origin).ok()?;
        OffsetRect(&mut page, origin.x, origin.y).ok()?;
        Ok(!IntersectRect(&mut RECT::default(), &page, &field).as_bool())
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
        self.waiting.get()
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
        visible_root(self.hwnd).is_some()
    }
}
