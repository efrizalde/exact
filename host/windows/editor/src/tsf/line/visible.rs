use super::bounds;
use crate::tsf::viewport::Paragraph;
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
};
use windows::Win32::{
    Foundation::{E_INVALIDARG, E_UNEXPECTED, RECT},
    Graphics::{Direct2D::*, DirectWrite::*, Gdi::HDC},
    UI::WindowsAndMessaging::ScrollDC,
};
use windows_core::{implement, ComObject, IUnknown, Interface, Ref, Result, BOOL};
use windows_numerics::Vector2;

// Each decorated range owns its brush. Two equal glyphs can have different
// colors, and selection can temporarily change a brush's current color.
#[derive(PartialEq)]
enum Run {
    Strike(Common::D2D_RECT_F, Option<IUnknown>),
    Glyph {
        effect: Option<IUnknown>,
        face: IDWriteFontFace,
        origin: Vector2,
        size: f32,
        level: u32,
        mode: DWRITE_MEASURING_MODE,
        glyphs: Vec<(u16, f32, DWRITE_GLYPH_OFFSET)>,
    },
}

// A sample lives only until both layouts have been compared.
#[derive(Default)]
struct Sample {
    runs: Vec<(Run, RECT)>,
    glyphs: usize,
}

const MAX_RUNS: usize = 256;

enum Output {
    Paint(ID2D1DeviceContext7, ID2D1SolidColorBrush, f32),
    Sample(RefCell<Sample>, f32),
}

impl Output {
    // Translate the old baseline after DirectWrite snaps it.
    fn baseline(&self, y: f32) -> f32 {
        match self {
            Self::Sample(_, shift) => y - shift,
            Self::Paint(..) => y,
        }
    }
}

fn effect_brush(effect: Ref<IUnknown>) -> Result<Option<ID2D1SolidColorBrush>> {
    effect.as_ref().map(|e| e.cast()).transpose()
}

#[implement(IDWriteTextRenderer)]
struct Visible {
    output: Output,
    colored: Cell<bool>,
    incomplete: Cell<bool>,
    height: f32,
}

unsafe fn visit(row: &Paragraph, area: RECT, output: Output) -> Result<ComObject<Visible>> {
    let renderer = ComObject::new(Visible {
        output,
        height: (area.bottom - area.top) as f32,
        colored: Cell::default(),
        incomplete: Cell::default(),
    });
    row.layout.Draw(
        None,
        &renderer.to_interface::<IDWriteTextRenderer>(),
        row.x - area.left as f32,
        row.y - area.top as f32,
    )?;
    if renderer.incomplete.get() {
        return Err(E_UNEXPECTED.into());
    }
    Ok(renderer)
}

pub(super) unsafe fn draw(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    row: &Paragraph,
    area: RECT,
) -> Result<bool> {
    let output = Output::Paint(
        target.cast()?,
        brush.clone(),
        (area.right - area.left) as f32,
    );
    let renderer = visit(row, area, output)?;
    Ok(renderer.colored.get())
}

pub(super) unsafe fn retain(
    dc: HDC,
    old: &Paragraph,
    new: &Paragraph,
    field: RECT,
) -> Result<RECT> {
    let rise = old.y - new.y;
    if !(0.0..field.bottom as f32).contains(&rise) || rise.fract() != 0. {
        return Ok(field);
    }
    let up = rise as i32;
    let overlap = RECT {
        bottom: field.bottom - up,
        ..field
    };
    let sample = |row, shift| {
        let renderer = visit(row, overlap, Output::Sample(RefCell::default(), shift))?;
        match &renderer.output {
            Output::Sample(data, _) => Ok(data.take().runs),
            _ => Err(windows_core::Error::from(E_UNEXPECTED)),
        }
    };
    let area = bounds::first_change(&sample(old, rise)?, &sample(new, 0.)?, field, up);
    if up > 0 && area.top > 0 {
        ScrollDC(dc, 0, -up, Some(&field), Some(&field), None, None)?;
    }
    Ok(area)
}

// Both software surfaces use physical pixels and the identity transform.
impl IDWritePixelSnapping_Impl for Visible_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
        Ok(false.into())
    }

    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
        Ok(1.)
    }

    fn GetCurrentTransform(&self, _: *const c_void, matrix: *mut DWRITE_MATRIX) -> Result<()> {
        *unsafe { matrix.as_mut() }.ok_or(E_INVALIDARG)? = DWRITE_MATRIX {
            m11: 1.,
            m22: 1.,
            ..Default::default()
        };
        Ok(())
    }
}

impl IDWriteTextRenderer_Impl for Visible_Impl {
    fn DrawGlyphRun(
        &self,
        _: *const c_void,
        x: f32,
        y: f32,
        mode: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        _: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        effect: Ref<IUnknown>,
    ) -> Result<()> {
        unsafe {
            // Draw can succeed even after a callback error. A partial
            // sample must never establish that the remaining pixels match.
            if self.incomplete.replace(true) {
                return Err(E_UNEXPECTED.into());
            }
            let run = run.as_ref().ok_or(E_INVALIDARG)?;
            if run.isSideways.as_bool() {
                return Err(E_UNEXPECTED.into());
            }
            let face: IDWriteFontFace2 = run.fontFace.as_ref().ok_or(E_UNEXPECTED)?.cast()?;
            let mut metrics = DWRITE_FONT_METRICS1::default();
            face.GetMetrics(&mut metrics);
            let offsets = if run.glyphOffsets.is_null() {
                &[]
            } else {
                std::slice::from_raw_parts(run.glyphOffsets, run.glyphCount as usize)
            };
            let y = self.output.baseline(y);
            let Some(rows) = bounds::vertical(y, self.height, run.fontEmSize, &metrics, offsets)
            else {
                self.incomplete.set(false);
                return Ok(());
            };
            let origin = Vector2 { X: x, Y: y };
            let span = || {
                bounds::horizontal(
                    x,
                    run.fontEmSize,
                    &metrics,
                    std::slice::from_raw_parts(run.glyphAdvances, run.glyphCount as usize),
                    offsets,
                    run.bidiLevel % 2 != 0,
                )
            };
            match &self.output {
                Output::Paint(target, brush, width) => {
                    if (x < 0. || x > *width) && !run.glyphAdvances.is_null() {
                        let columns = span();
                        if columns.end < 0. || columns.start > f64::from(*width) {
                            self.incomplete.set(false);
                            return Ok(());
                        }
                    }
                    if !self.colored.get() && face.IsColorFont().as_bool() {
                        self.colored.set(true);
                    }
                    let effect = effect_brush(effect)?;
                    // Only the glyphs and positions enter the paint call. The
                    // optional text description is absent on both passes.
                    target.DrawGlyphRunWithColorSupport(
                        origin,
                        run,
                        None,
                        effect.as_ref().unwrap_or(brush),
                        None,
                        0,
                        mode,
                        D2D1_COLOR_BITMAP_GLYPH_SNAP_OPTION_DEFAULT,
                    );
                }
                Output::Sample(data, _) => {
                    let mut data = data.try_borrow_mut().map_err(|_| E_UNEXPECTED)?;
                    let n = run.glyphCount as usize;
                    if n > 2048 - data.glyphs
                        || data.runs.len() >= MAX_RUNS
                        || run.glyphIndices.is_null()
                        || run.glyphAdvances.is_null()
                    {
                        return Err(E_UNEXPECTED.into());
                    }
                    let glyphs = (0..n)
                        .map(|i| {
                            (
                                *run.glyphIndices.add(i),
                                *run.glyphAdvances.add(i),
                                offsets.get(i).copied().unwrap_or_default(),
                            )
                        })
                        .collect();
                    let saved = Run::Glyph {
                        effect: effect.as_ref().cloned(),
                        face: run.fontFace.as_ref().ok_or(E_UNEXPECTED)?.clone(),
                        origin,
                        size: run.fontEmSize,
                        level: run.bidiLevel,
                        mode,
                        glyphs,
                    };
                    let span = span();
                    let area = RECT {
                        left: span.start.floor() as i32,
                        right: span.end.ceil() as i32,
                        top: rows.start,
                        bottom: rows.end,
                    };
                    data.runs.push((saved, area));
                    data.glyphs += n;
                }
            }
        }
        self.incomplete.set(false);
        Ok(())
    }

    fn DrawUnderline(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_UNDERLINE,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        self.incomplete.set(true);
        Err(E_UNEXPECTED.into())
    }

    fn DrawStrikethrough(
        &self,
        _: *const c_void,
        x: f32,
        y: f32,
        strike: *const DWRITE_STRIKETHROUGH,
        effect: Ref<IUnknown>,
    ) -> Result<()> {
        if self.incomplete.replace(true) {
            return Err(E_UNEXPECTED.into());
        }
        let strike = unsafe { strike.as_ref() }.ok_or(E_INVALIDARG)?;
        if strike.flowDirection != DWRITE_FLOW_DIRECTION_TOP_TO_BOTTOM {
            return Err(E_UNEXPECTED.into());
        }
        // DirectWrite supplies the left edge even for right-to-left text.
        let top = self.output.baseline(y) + strike.offset;
        let rect = Common::D2D_RECT_F {
            left: x,
            right: x + strike.width,
            top,
            bottom: top + strike.thickness,
        };
        match &self.output {
            Output::Paint(target, brush, _) => {
                let effect = effect_brush(effect)?;
                unsafe { target.FillRectangle(&rect, effect.as_ref().unwrap_or(brush)) };
            }
            Output::Sample(data, _) if rect.bottom >= -2. && rect.top <= self.height + 2. => {
                let mut data = data.try_borrow_mut().map_err(|_| E_UNEXPECTED)?;
                if data.runs.len() >= MAX_RUNS {
                    return Err(E_UNEXPECTED.into());
                }
                let area = RECT {
                    left: (x - 2.).floor() as i32,
                    top: (rect.top - 2.).floor().max(0.) as i32,
                    right: (rect.right + 2.).ceil() as i32,
                    bottom: (rect.bottom + 2.).ceil().min(self.height) as i32,
                };
                data.runs
                    .push((Run::Strike(rect, effect.as_ref().cloned()), area));
            }
            Output::Sample(..) => {}
        }
        self.incomplete.set(false);
        Ok(())
    }

    fn DrawInlineObject(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: Ref<IDWriteInlineObject>,
        _: BOOL,
        _: BOOL,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        self.incomplete.set(true);
        Err(E_UNEXPECTED.into())
    }
}
