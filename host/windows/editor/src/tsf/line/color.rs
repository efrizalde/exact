use std::mem::ManuallyDrop;
use windows::Win32::Graphics::DirectWrite::{IDWriteFontFace, DWRITE_GLYPH_RUN};
use windows_numerics::Vector2;

// DirectWrite owns the callback arrays. Keep only the glyphs needed
// for one contiguous draw, never pointers into an earlier callback.
#[derive(Default)]
pub(super) struct Batch {
    face: Option<IDWriteFontFace>,
    origin: Vector2,
    size: f32,
    end: f64,
    indices: Vec<u16>,
    advances: Vec<f32>,
}

impl Batch {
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
