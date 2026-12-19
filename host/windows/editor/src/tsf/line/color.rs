use std::{cell::OnceCell, mem::ManuallyDrop};
use windows::Win32::Graphics::{Direct2D::Common::D2D_RECT_F, DirectWrite::*};
use windows_core::Interface;
use windows_numerics::Vector2;

// A color glyph may sit well inside the font box. Its clip is in ems
// from the baseline. Keep the same two-pixel margin as the font box.
pub(super) fn outside(clip: D2D_RECT_F, y: f32, height: f32, size: f32) -> bool {
    clip.left < clip.right
        && clip.top < clip.bottom
        && (y + clip.bottom * size < -2. || y + clip.top * size > height + 2.)
}

// DirectWrite owns the callback arrays. Keep only the glyphs needed
// for one contiguous draw, never pointers into an earlier callback.
#[derive(Default)]
pub(super) struct Batch {
    reader: OnceCell<Option<(IDWriteFontFace2, IDWritePaintReader)>>,
    face: Option<IDWriteFontFace>,
    origin: Vector2,
    size: f32,
    end: f64,
    indices: Vec<u16>,
    advances: Vec<f32>,
}

impl Batch {
    // Keep one reader for the whole paint. A second face or a bitmap
    // representation may have different bounds and keeps the original draw.
    pub(super) unsafe fn clipped(
        &self,
        face: &IDWriteFontFace2,
        y: f32,
        height: f32,
        size: f32,
        glyphs: &[u16],
    ) -> windows_core::Result<bool> {
        let cached = self.reader.get_or_init(|| {
            let font: IDWriteFontFace7 = face.cast().ok()?;
            let tree = DWRITE_GLYPH_IMAGE_FORMATS_COLR_PAINT_TREE;
            let formats =
                DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE | DWRITE_GLYPH_IMAGE_FORMATS_COLR | tree;
            if font.GetGlyphImageFormats2() != formats {
                return None;
            }
            let reader = font
                .CreatePaintReader(tree, DWRITE_PAINT_FEATURE_LEVEL_COLR_V1)
                .ok()?;
            Some((face.clone(), reader))
        });
        let Some((_, reader)) = cached.as_ref().filter(|(f, _)| f == face) else {
            return Ok(false);
        };
        let mut root = DWRITE_PAINT_ELEMENT::default();
        let bytes = std::mem::size_of_val(&root) as u32;
        for &id in glyphs {
            let mut clip = D2D_RECT_F::default();
            reader.SetCurrentGlyph(id.into(), &mut root, bytes, &mut clip, None)?;
            if root.paintType == DWRITE_PAINT_TYPE_NONE || !outside(clip, y, height, size) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn push(
        &mut self,
        face: &IDWriteFontFace,
        origin: Vector2,
        size: f32,
        indices: &[u16],
        advances: &[f32],
        draw: impl FnOnce(Vector2, &DWRITE_GLYPH_RUN),
    ) -> bool {
        const LIMIT: usize = 128;
        if indices.len() != advances.len() || !(1..=LIMIT).contains(&indices.len()) {
            return false;
        }
        // A fractional advance can round differently when measured
        // from an earlier origin. Accept only exactly representable pens.
        let mut end = f64::from(origin.X);
        for &step in advances {
            end += f64::from(step);
            if !step.is_finite() || step <= 0. || f64::from(end as f32) != end {
                return false;
            }
        }
        if self.face.as_ref() != Some(face)
            || self.origin.Y != origin.Y
            || self.end != f64::from(origin.X)
            || self.size != size
            || self.indices.len() + indices.len() > LIMIT
        {
            self.flush(draw);
            self.face = Some(face.clone());
            self.origin = origin;
            self.size = size;
        }
        self.end = end;
        self.indices.extend_from_slice(indices);
        self.advances.extend_from_slice(advances);
        true
    }

    pub(super) fn flush(&mut self, draw: impl FnOnce(Vector2, &DWRITE_GLYPH_RUN)) {
        let Some(face) = self.face.take() else { return };
        let mut run = DWRITE_GLYPH_RUN {
            fontFace: ManuallyDrop::new(Some(face)),
            fontEmSize: self.size,
            glyphCount: self.indices.len() as u32,
            glyphIndices: self.indices.as_ptr(),
            glyphAdvances: self.advances.as_ptr(),
            ..Default::default()
        };
        draw(self.origin, &run);
        unsafe { ManuallyDrop::drop(&mut run.fontFace) };
        self.indices.clear();
        self.advances.clear();
    }
}
