//! Curated post-processing presets for lit 3D scenes.
//!
//! Each [`LookPreset`] orders effects for linear-light HDR scenes:
//! `AmbientOcclusion` (linear scene depth) -> `Grade` (linear exposure + gentle
//! contrast/saturation with a non-negative black floor) -> `Bloom` (selective
//! halo above exposed threshold) -> `ToneMap` (filmic roll-off) -> `Vignette`.
//!
//! Pair with `exact_game_3d::Lighting::exposure` so exposure matches the
//! scene's physical sun and sky radiance automatically.

use crate::{
    AmbientOcclusion, Bloom, ContactShadows, Grade, ToneCurve, ToneMap, ViewPost, Vignette,
};
use exact_game_core::ViewTick;

impl Grade {
    /// Linear exposure in EV stops with neutral contrast, saturation, lift, and gain.
    pub fn exposed(exposure: f32) -> Self {
        Self {
            exposure,
            ..Self::default()
        }
    }

    /// Clean sunlit grading: subtle contrast and vibrant natural saturation with
    /// a non-negative shadow floor.
    pub fn daylight(exposure: f32) -> Self {
        Self {
            exposure,
            contrast: 1.04,
            saturation: 1.08,
            lift: 0.02,
            gain: 1.0,
        }
    }

    /// Warm golden-hour grading: rich sunlit contrast, warm saturation, and a
    /// gentle shadow lift.
    pub fn golden_hour(exposure: f32) -> Self {
        Self {
            exposure,
            contrast: 1.06,
            saturation: 1.14,
            lift: 0.032,
            gain: 1.02,
        }
    }

    /// Atmospheric twilight grading with lifted shadows and vivid dusk colour.
    pub fn twilight(exposure: f32) -> Self {
        Self {
            exposure,
            contrast: 1.06,
            saturation: 1.12,
            lift: 0.034,
            gain: 1.0,
        }
    }

    /// Crisp moonlit grading that preserves dark shadow depth while letting
    /// warm light sources stand out.
    pub fn night(exposure: f32) -> Self {
        Self {
            exposure,
            contrast: 1.08,
            saturation: 1.06,
            lift: 0.042,
            gain: 1.02,
        }
    }
}

impl ToneMap {
    /// Fitted filmic tone curve (ACES-like shoulder and toe).
    pub fn filmic() -> Self {
        Self {
            curve: ToneCurve::Filmic,
        }
    }

    /// Smooth `x / (1 + x)` Reinhard tone curve.
    pub fn reinhard() -> Self {
        Self {
            curve: ToneCurve::Reinhard,
        }
    }
}

impl Bloom {
    /// Soft halo for bright specular highlights and emissive beacons in
    /// exposed daylight or golden-hour views.
    pub fn subtle() -> Self {
        Self {
            threshold: 1.05,
            intensity: 0.16,
            radius: 1.6,
        }
    }

    /// Broader, warmer glow tuned for lanterns, lamps, and beacons in twilight
    /// or night views.
    pub fn lanterns() -> Self {
        Self {
            threshold: 0.85,
            intensity: 0.28,
            radius: 2.3,
        }
    }
}

impl Vignette {
    /// Gentle dark edge framing that draws focus to the scene centre.
    pub fn subtle() -> Self {
        Self {
            strength: 0.20,
            radius: 0.90,
            softness: 0.42,
            colour: [10, 12, 18, 255],
        }
    }

    /// Deeper edge framing for twilight, interior, or moonlit views.
    pub fn cinematic() -> Self {
        Self {
            strength: 0.34,
            radius: 0.84,
            softness: 0.45,
            colour: [8, 10, 16, 255],
        }
    }
}

/// Complete post-processing look for a lit view: ambient occlusion, colour
/// grade, selective bloom, filmic tone map, and framing vignette.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LookPreset {
    pub ao: Option<AmbientOcclusion>,
    pub contact_shadows: Option<ContactShadows>,
    pub grade: Grade,
    pub bloom: Option<Bloom>,
    pub tone_map: ToneMap,
    pub vignette: Vignette,
}

impl LookPreset {
    /// Crisp sunlit look: medium AO, daylight grade, subtle highlight bloom,
    /// filmic tone map, and subtle vignette.
    pub fn daylight(exposure: f32) -> Self {
        Self {
            ao: Some(AmbientOcclusion::medium()),
            contact_shadows: None,
            grade: Grade::daylight(exposure),
            bloom: Some(Bloom::subtle()),
            tone_map: ToneMap::filmic(),
            vignette: Vignette::subtle(),
        }
    }

    /// Warm golden-hour look: medium AO, golden-hour grade, subtle highlight
    /// bloom, filmic tone map, and subtle vignette.
    pub fn golden_hour(exposure: f32) -> Self {
        Self {
            grade: Grade::golden_hour(exposure),
            ..Self::daylight(exposure)
        }
    }

    /// Evening twilight look: medium AO, twilight grade, lantern bloom,
    /// filmic tone map, and cinematic vignette.
    pub fn twilight(exposure: f32) -> Self {
        Self {
            ao: Some(AmbientOcclusion::medium()),
            contact_shadows: None,
            grade: Grade::twilight(exposure),
            bloom: Some(Bloom::lanterns()),
            tone_map: ToneMap::filmic(),
            vignette: Vignette::cinematic(),
        }
    }

    /// Moonlit night look: medium AO, night grade, lantern bloom, filmic tone
    /// map, and cinematic vignette.
    pub fn night(exposure: f32) -> Self {
        Self {
            grade: Grade::night(exposure),
            ..Self::twilight(exposure)
        }
    }

    pub fn ao(mut self, ao: AmbientOcclusion) -> Self {
        self.ao = Some(ao);
        self
    }

    pub fn without_ao(mut self) -> Self {
        self.ao = None;
        self
    }

    /// Enables screen-space contact shadows ahead of grading. Register
    /// [`ContactShadows`] on the `Post` producer and list
    /// [`crate::contact_shadows_list`] when enabled.
    pub fn contact_shadows(mut self, shadows: ContactShadows) -> Self {
        self.contact_shadows = Some(shadows);
        self
    }

    pub fn without_contact_shadows(mut self) -> Self {
        self.contact_shadows = None;
        self
    }

    pub fn bloom(mut self, bloom: Bloom) -> Self {
        self.bloom = Some(bloom);
        self
    }

    pub fn without_bloom(mut self) -> Self {
        self.bloom = None;
        self
    }

    pub fn without_vignette(mut self) -> Self {
        self.vignette.strength = 0.0;
        self
    }

    /// Appends only the built-in effects (`Grade`, `ToneMap`, and `Vignette`
    /// when non-zero). Works with `post!(lit; builtins)` and links neither
    /// [`AmbientOcclusion`] nor [`Bloom`].
    pub fn apply_builtins(&self, view: &mut ViewTick<'_>) {
        view.post(self.grade);
        view.post(self.tone_map);
        if self.vignette.strength > 0.0 {
            view.post(self.vignette);
        }
    }

    /// Appends the full ordered stack (`AmbientOcclusion` -> `ContactShadows` ->
    /// `Grade` -> `Bloom` -> `ToneMap` -> `Vignette`) to a lit view. Register
    /// each enabled optional effect on the `Post` producer.
    pub fn apply(&self, view: &mut ViewTick<'_>) {
        if let Some(ao) = self.ao {
            view.post(ao);
        }
        if let Some(shadows) = self.contact_shadows {
            view.post(shadows);
        }
        view.post(self.grade);
        if let Some(bloom) = self.bloom {
            view.post(bloom);
        }
        view.post(self.tone_map);
        if self.vignette.strength > 0.0 {
            view.post(self.vignette);
        }
    }
}

#[cfg(test)]
mod tests;
