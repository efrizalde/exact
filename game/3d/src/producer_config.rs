//! Configuration builders, shape/material registration, and cascade fitting on [`Solids`].

use super::*;

macro_rules! solids_config {
    ($mode:ty, $parts:path, $parts_high:path, $panes:path; $($generic:tt)*) => {
impl $($generic)* Solids<$mode> {
    /// Cascades fitted: each a view's at a frame whose camera, view size or sun
    /// differed from its last.
    #[doc(hidden)]
    pub fn fitted(&self) -> u64 {
        self.fitted
    }

    /// Gives the producer the sun's cascades, before it is added to a renderer.
    ///
    /// # Panics
    /// When the producer is in a renderer already, or the cascades are not one
    /// to three, of a side of 16 texels or more, reaching a positive distance.
    #[inline]
    pub fn shadows(&mut self, shadows: Shadows) {
        self.unregistered("shadows", 0);
        let valid_radius = shadows.quality == crate::ShadowQuality::Standard
            || (shadows.filter_radius.is_finite()
                && (crate::MIN_FILTER_RADIUS..=crate::MAX_FILTER_RADIUS)
                    .contains(&shadows.filter_radius)
                && 2.0 * crate::cascade_room(&shadows) < shadows.size as f32);
        assert!(
            (1..=3).contains(&shadows.cascades)
                && shadows.size >= 16
                && shadows.distance.is_finite()
                && shadows.distance > 0.0
                && valid_radius,
            "A-shadow-cascades"
        );
        let parts = match shadows.quality {
            crate::ShadowQuality::Standard => &$parts,
            crate::ShadowQuality::High => &$parts_high,
        };
        self.shadows = Some((shadows, parts));
    }

    /// Injects a debug-only `ShadowQualityFault` for W1 testing (`LLP 1232.000 D5`).
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn inject_shadow_quality(&mut self, fault: crate::ShadowQualityFault) {
        self.unregistered("shadow_quality_fault", 0);
        self.shadow_quality_fault = Some(fault);
    }

    /// Lets the producer draw panes, before it is added to a renderer: solids of
    /// a blended material ([`AlphaMode::Blended`]), in the view's blended phase.
    /// A producer not told refuses a blended material; it links neither.
    ///
    /// # Panics
    /// When the producer is in a renderer already.
    pub fn panes(&mut self) {
        self.unregistered("panes", 0);
        self.panes = Some(&$panes);
    }

    /// Lets the producer draw [`crate::Glow`]s, before it is added to a renderer:
    /// a solid's emission that follows a track, which its shader evaluates at
    /// each frame. A producer not told draws none and links none of it.
    ///
    /// # Panics
    /// When the producer is in a renderer already.
    pub fn glows(&mut self) {
        self.unregistered("glows", 0);
        self.glows = Some(crate::glow::glows());
    }

    /// Enables GPU growth tracks, wind sway, animated surface FX, dithered opacity,
    /// world-space grid, clearcoat, Fresnel rim, linear fog, and dusk horizon glow.
    pub fn effects(&mut self) {
        self.unregistered("effects", 0);
        self.select_effects(crate::effects::hooks::<true>());
    }

    /// Like [`Self::effects`], but leaves procedural pattern code out of the page.
    /// Registration refuses a material with any [`SurfacePattern`] other than `None`.
    pub fn effects_without_patterns(&mut self) {
        self.unregistered("effects_without_patterns", 0);
        self.select_effects(crate::effects::hooks::<false>());
    }

    fn select_effects(&mut self, hooks: &'static crate::effects::Hooks) {
        let (_, current) = self.effects.get_or_insert_with(|| (Default::default(), hooks));
        *current = hooks;
    }

    fn surface_effects(&mut self) -> &mut crate::effects::Effects {
        &mut self.effects
            .get_or_insert_with(|| (Default::default(), crate::effects::hooks::<true>()))
            .0
    }

    /// Suppresses the far-plane procedural sky draw while keeping [`Environment`]
    /// ambient lighting synced for solids (LLP 1228.001 D2).
    pub fn no_sky(&mut self) {
        self.unregistered("no_sky", 0);
        self.draw_sky = false;
    }

    /// Integrate one global [`crate::DiffuseBounce`] look on diffuse surfaces.
    /// Register [`crate::bounce_list`] with the game.
    pub fn diffuse_bounce(&mut self) {
        self.unregistered("diffuse_bounce", 0);
        self.bounce.get_or_insert_with(|| Box::<crate::bounce::State>::default());
    }

    /// Enables opt-in analytical cloud-shadow attenuation of direct sunlight
    /// via [`crate::CloudShadow`] (`0 B` and identical shader when unused).
    pub fn cloud_shadow(&mut self) {
        self.unregistered("cloud_shadow", 0);
        self.cloud_shadow.get_or_insert_with(|| {
            (
                crate::cloud_shadow::CloudShadows::default(),
                &crate::cloud_shadow::HOOKS,
            )
        });
    }

    /// Enables backlit foliage subsurface translucency ([`crate::ModelLook::translucency`]),
    /// automatically enabling [`Self::effects`] if not already enabled.
    pub fn translucency(&mut self) {
        self.unregistered("translucency", 0);
        self.surface_effects().translucency = true;
    }

    /// Controls whether [`Self::effects`] emits per-fragment Bayer dither `discard`
    /// inside opaque lit fragment shaders (default `true`).
    ///
    /// Disabling dither discard (`false`) omits `discard` from `lit_shade`, allowing
    /// tile-based GPUs (such as Apple Silicon TBDR) to retain hardware Hidden Surface
    /// Removal (HSR) and early-Z rejection on opaque pipelines while keeping wind sway,
    /// surface FX, clearcoat, rim lighting, translucency, and linear fog.
    pub fn dither_discard(&mut self, enabled: bool) {
        self.unregistered("dither_discard", 0);
        self.surface_effects().no_dither_discard = !enabled;
    }

    /// Enables image-based lighting from an HDRI [`crate::EnvironmentMap`].
    /// Panics if already registered or `map` is invalid.
    pub fn ibl(&mut self, map: crate::EnvironmentMap) {
        self.unregistered("ibl", 0);
        self.ibl = Some((crate::ibl::Ibl::new(map), &crate::ibl::HOOKS));
    }

    /// Applies a negative mip LOD bias (in `-4.0..=0.0`) to model texture sampling.
    /// Panics if already registered or `bias` is outside `-4.0..=0.0`.
    pub fn mip_lod_bias(&mut self, bias: f32) {
        self.unregistered("mip_lod_bias", 0);
        assert!(
            bias.is_finite() && (-4.0..=0.0).contains(&bias),
            "mip_lod_bias must be finite and in -4.0..=0.0"
        );
        self.mip_grad_scale = exact_game_core::math::powf(2.0, bias);
    }

    /// The cascades, and what draws them, when given.
    pub(crate) fn shadowed(&self) -> Option<(Shadows, &'static Parts<$mode>)> {
        self.shadows
    }

    /// Views whose cascades the producer keeps a fit of.
    #[doc(hidden)]
    pub fn kept(&self) -> usize {
        self.fits.len()
    }

    /// Drops a forgotten view's fit.
    pub(crate) fn forget_fit(&mut self, view: ViewId) {
        if !self.fault(SolidsFault::FitsKept) {
            self.fits.retain(|fit| fit.view != view);
        }
    }

    /// Fits the cascades to a view's camera at a frame, when the sun casts.
    pub(crate) fn fit_cascades(&mut self, at: &FrameAt, out: &mut Fitted<'_>) {
        let Some((shadows, _)) = self.shadows else {
            return;
        };
        let Some((_, sun)) = self.sun.as_ref().filter(|(_, sun)| sun.shadows) else {
            return;
        };
        let to = (at.camera, at.pixels, (-sun.direction).normalize_or_zero());
        let seeds = (
            !self.fault(SolidsFault::CascadeUnsnapped),
            !self.fault(SolidsFault::CascadeAtTheView),
            !self.fault(SolidsFault::CascadeFixedPadding),
        );
        let again = self.fault(SolidsFault::RefitEachFrame);
        let fit = match self.fits.iter().position(|fit| fit.view == at.view) {
            Some(n) => &mut self.fits[n],
            None => {
                self.fits.push(Fit {
                    view: at.view,
                    to,
                    matrices: None,
                });
                self.fitted += 1;
                let fit = self.fits.last_mut().expect("pushed");
                let aspect = at.pixels[0] as f32 / at.pixels[1] as f32;
                fit.matrices = crate::cascade::fit(&at.camera, aspect, to.2, &shadows, seeds);
                fit
            }
        };
        if fit.to != to || again {
            let aspect = at.pixels[0] as f32 / at.pixels[1] as f32;
            fit.matrices = crate::cascade::fit(&at.camera, aspect, to.2, &shadows, seeds);
            fit.to = to;
            self.fitted += 1;
        }
        for (n, matrix) in fit
            .matrices
            .iter()
            .flatten()
            .take(shadows.cascades as usize)
            .enumerate()
        {
            out.camera(n, *matrix);
        }
    }

    /// Material rows read to sync changed solids.
    #[doc(hidden)]
    pub fn visits(&self) -> u64 {
        self.visits
    }

    /// Gives the producer a shape, before it is added to a renderer. Shapes are
    /// numbered from zero in the order given.
    ///
    /// # Panics
    /// When the producer is in a renderer already, the shape has no triangle, an
    /// index is past its vertices, its indices are not whole triangles, a
    /// position or normal is not finite, or a normal's length is not one within
    /// a thousandth.
    pub fn shape(&mut self, shape: Shape) -> ShapeId {
        let id = self.shapes.len() as u32;
        self.unregistered("shape", id);
        assert!(
            id < 1 << 24,
            "shape {id} is past the 2^24 a producer draws: share shapes"
        );
        let vertices = shape.vertices.len() as u32;
        assert!(
            !shape.indices.is_empty() && shape.indices.len().is_multiple_of(3),
            "shape {id} has {} indices: give whole triangles, at least one",
            shape.indices.len()
        );
        assert!(
            shape.indices.iter().all(|index| *index < vertices),
            "shape {id} has an index past its {vertices} vertices: index the vertices given"
        );
        let finite = |v: Vec3| v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
        assert!(
            shape
                .vertices
                .iter()
                .all(|v| finite(v.position) && finite(v.normal)),
            "shape {id} has a position or a normal that is not finite: give finite ones"
        );
        let (low, high) = ((1.0 - UNIT) * (1.0 - UNIT), (1.0 + UNIT) * (1.0 + UNIT));
        for (n, vertex) in shape.vertices.iter().enumerate() {
            let length = vertex.normal.length_squared();
            assert!(
                low <= length && length <= high,
                "shape {id}'s vertex {n} has a normal not of unit length (to a thousandth): \
                 give unit normals"
            );
        }
        let (indices, vertices) = self.shapes.iter().fold((0, 0), |(i, v), (shape, _)| {
            (i + shape.indices.len(), v + shape.vertices.len())
        });
        let held = Held {
            first_index: indices as u32,
            reversed: 0,
            count: shape.indices.len() as u32,
            base_vertex: vertices as i32,
            bounds: shape.bounds(),
        };
        self.shapes.push((shape, held));
        ShapeId(id)
    }

    /// Gives the producer a material, before it is added to a renderer.
    ///
    /// # Panics
    /// When the producer is in a renderer already, or a parameter is outside its
    /// range or not finite.
    pub fn material(&mut self, material: Material) -> MaterialId {
        let id = self.materials.len() as u32;
        self.unregistered("material", id);
        let cutoff = match material.alpha {
            AlphaMode::CutOut(cutoff) => cutoff,
            _ => 0.0,
        };
        check(&material, cutoff);
        self.materials.push((material, None));
        MaterialId(id)
    }

    /// Breaks a behaviour on purpose, for a check to refuse. A release build
    /// breaks nothing.
    #[doc(hidden)]
    pub fn inject(&mut self, fault: SolidsFault) {
        self.faults |= 1 << fault as u64;
    }
}
    };
}
solids_config!((), crate::cascade::PARTS, crate::cascade::PARTS_HIGH, crate::panes::PANES;);
solids_config!(
    M,
    Parts::<M>::VALUE,
    Parts::<M>::VALUE_HIGH,
    Panes::<M>::VALUE
; <M: models::Moving>);
