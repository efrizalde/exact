//! `Producer` implementations for rigid (`Solids<()>`) and animated (`Solids<M>`)
//! 3D solids producers.

use super::*;
use crate::cascade::NAMES;

fn max_tick(
    a: Option<exact_game_core::Tick>,
    b: Option<exact_game_core::Tick>,
) -> Option<exact_game_core::Tick> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if x.0 >= y.0 { x } else { y }),
        (x, y) => x.or(y),
    }
}

macro_rules! motion_until {
    (rigid) => {
        fn until(&self, view: ViewId) -> Option<exact_game_core::Tick> {
            let a = self
                .effects
                .as_ref()
                .and_then(|(fx, h)| (h.until)(fx, view));
            let b = self.cloud_shadow.as_ref().and_then(|(cs, h)| (h.until)(cs));
            max_tick(a, b)
        }
    };
    (moving) => {
        fn until(&self, view: ViewId) -> Option<exact_game_core::Tick> {
            let a = self.models.as_ref().and_then(|(m, _)| m.until(view));
            let b = self
                .effects
                .as_ref()
                .and_then(|(fx, h)| (h.until)(fx, view));
            let c = self.cloud_shadow.as_ref().and_then(|(cs, h)| (h.until)(cs));
            max_tick(max_tick(a, b), c)
        }
    };
}
macro_rules! motion_fit_local {
    (rigid, $this:ident, $local:ident, $hooks:ident, $lamps:ident, $at:ident, $shadows:ident, $out:ident) => {
        ($hooks.fit)($local, $lamps, $at, $shadows, None, $out)
    };
    (moving, $this:ident, $local:ident, $hooks:ident, $lamps:ident, $at:ident, $shadows:ident, $out:ident) => {
        if let Some((models, _)) = &$this.models {
            let mut lookup =
                |scope, owner: &Owner| models.light(scope, owner, ($at.tick, $at.phase));
            ($hooks.fit)($local, $lamps, $at, $shadows, Some(&mut lookup), $out);
        } else {
            ($hooks.fit)($local, $lamps, $at, $shadows, None, $out);
        }
    };
}
macro_rules! motion_lamps {
    (rigid, $this:ident, $lamps:ident, $hooks:ident, $at:ident, $out:ident, $splits:ident) => {
        ($hooks.frame)($lamps, $at, $out, $splits)
    };
    (moving, $this:ident, $lamps:ident, $hooks:ident, $at:ident, $out:ident, $splits:ident) => {
        if let Some((models, _)) = &$this.models {
            models.lamps($lamps, $hooks, $at, $out, $splits);
        } else {
            ($hooks.frame)($lamps, $at, $out, $splits);
        }
    };
}
macro_rules! motion_time {
    (rigid, $out:ident, $scope:ident, $time:ident) => {};
    (moving, $out:ident, $scope:ident, $time:ident) => {
        let $scope = $out.view();
        let $time = $out.frame_time();
    };
}
macro_rules! motion_report {
    (rigid, $this:ident, $posed:ident, $view:ident, $scope:ident, $time:ident) => {};
    (moving, $this:ident, $posed:ident, $view:ident, $scope:ident, $time:ident) => {
        if $posed.record.sort >> 56 == crate::lamps::CLASS {
            if let Some((models, _)) = &$this.models {
                if let Some(matrix) = models.light($scope, $posed.owner, $time) {
                    let [x, y, depth] = $view.project(matrix?.point(Vec3::ZERO))?;
                    return Some(Placed::new([x - 2.0, y - 2.0, x + 2.0, y + 2.0], depth));
                }
            }
        }
    };
}

macro_rules! motion_stand {
    (rigid, $this:ident, $out:ident, $owner:ident, $part:ident) => {};
    (moving, $this:ident, $out:ident, $owner:ident, $part:ident) => {
        if let Some((models, _)) = &$this.models {
            let blended = $out
                .record($owner, $part)
                .is_some_and(|r| r.sort >> 56 & BLENDED != 0);
            models.stand($out.view(), $owner, blended);
        }
        if let (Some(model), Some(stand)) = ($out.record($owner, 1), $out.record($owner, $part)) {
            let words = [
                model.payload.expect("model payload").index(),
                stand.words[1] & !(1 << 29) | model.words[1] & (1 << 29),
            ];
            if stand.words != words {
                $out.set(
                    $owner,
                    $part,
                    Draw::new(stand.sort)
                        .ordered_by_pose(true)
                        .payload(stand.payload.expect("stand payload"))
                        .words(words),
                );
            }
        }
    };
}

macro_rules! motion_stand_changes {
    (rigid, $this:ident, $changes:ident, $out:ident, $part:ident) => {};
    (moving, $this:ident, $changes:ident, $out:ident, $part:ident) => {
        for (owner, _) in $changes.of::<crate::AtJoint>() {
            motion_stand!(moving, $this, $out, owner, $part);
        }
    };
}

macro_rules! producer {
    ($kind:ident, $mode:ty; $($generic:tt)*) => {
impl $($generic)* Producer for Solids<$mode> {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("solids");
        let sockets = self.sockets();
        self.shape_order.install(r, &self.shapes, sockets);
        r.look::<Solid>();
        r.look::<Sun>();
        r.look::<Fill>();
        r.look::<Environment>();
        // The shader's selection: its cascades, panes and lamps, and a development
        // build's seeds; model registration records an attached catalogue.
        let cascades = self.shadows.map_or(0, |(s, _)| s.cascades);
        let chosen = [
            cascades,
            u32::from(self.panes.is_some()),
            u32::from(self.lamps.is_some()),
        ];
        r.shader_part(1, &chosen);
        if let Some((s, _)) = &self.shadows {
            if s.quality == crate::ShadowQuality::High {
                r.shader_part(17, &[1]);
            }
        }
        #[cfg(debug_assertions)]
        if let Some(fault) = self.shadow_quality_fault {
            r.shader_part(18, &[fault as u32]);
        }
        #[cfg(debug_assertions)]
        if self.faults != 0 {
            r.shader_part(9, &[self.faults as u32, (self.faults >> 32) as u32]);
        }
        #[cfg(debug_assertions)]
        if let Some(seed) = self.lamps.as_ref().and_then(|(lamps, _)| lamps.seed) {
            r.shader_part(10, &[seed as u32]);
        }
        r.payload(PAYLOAD);
        if let Some((_, hooks)) = &self.lamps {
            (hooks.register)(r);
        }
        if let Some((local, hooks)) = &self.local_shadows {
            let filter = match self.fault(SolidsFault::ShadowUnfiltered) {
                true => Filter::Nearest,
                false => Filter::Linear,
            };
            (hooks.register)(local, r, self.shadows.map(|(s, _)| s), filter);
        }
        if let Some(glows) = &self.glows {
            glows.register(r);
        }
        if let Some((mut models, hooks)) = self.models.take() {
            r.shader_part(2, &[]);
            if self.mip_grad_scale != 1.0 {
                r.shader_part(14, &[1]);
            }
            (hooks.register)(&mut models, self, r);
            self.models = Some((models, hooks));
        }
        let initial = self.lights();
        if let Some(bounce) = &mut self.bounce {
            bounce.register(r, &mut self.light, &initial);
        }
        if let Some((mut effects, hooks)) = self.effects.take() {
            use crate::SurfacePattern::{TimberX, TimberY, TimberZ};
            effects.timber = self.materials.iter().any(|(m, _)| matches!(m.pattern, TimberX | TimberY | TimberZ));
            (hooks.register)(&mut effects, r, &mut self.light, &initial);
            self.effects = Some((effects, hooks));
        }
        if let Some((mut cloud_shadow, hooks)) = self.cloud_shadow.take() {
            (hooks.register)(&mut cloud_shadow, r, &mut self.light, &initial);
            self.cloud_shadow = Some((cloud_shadow, hooks));
        }
        if let Some((mut ibl, hooks)) = self.ibl.take() {
            (hooks.register)(&mut ibl, r, &mut self.light, &initial);
            self.ibl = Some((ibl, hooks));
        }
        exact_game_render_core::shader_baked_or!(r, self.text());
        if self.fault(SolidsFault::RewriteEachSync) {
            r.poses();
        }
        let rule = match self.fault(SolidsFault::HandednessIgnored) {
            true => unhanded,
            false => handed,
        };
        r.pose_order(rule);
        assert!(
            !self.shapes.is_empty() || self.models.is_some(),
            "a `Solids` producer has no shape: give it one (`Solids::shape`) before it is added"
        );
        let forward: usize = self.shapes.iter().map(|(shape, _)| shape.indices.len()).sum();
        let (mut vertices, mut indices) = (Vec::new(), Vec::with_capacity(2 * forward));
        for (shape, held) in &mut self.shapes {
            held.reversed = forward as u32 + held.first_index;
            shape.bytes(&mut vertices);
            indices.extend_from_slice(&shape.indices);
        }
        // Mirrored owners draw the same ranges in a second, reversed copy.
        indices.extend_from_within(..);
        for triangle in indices[forward..].as_chunks_mut::<3>().0 {
            triangle.swap(1, 2);
        }
        if vertices.is_empty() {
            vertices.resize(28, 0);
            indices.extend([0; 3]);
        }
        let solids = r.geometry(&LAYOUT, vertices, Some(indices));
        let corners = [-1.0f32, -1.0, 3.0, -1.0, -1.0, 3.0];
        let corners = corners.iter().flat_map(|f| f.to_le_bytes()).collect();
        let triangle = r.geometry(&[VertexFormat::Float32x2], corners, None);
        assert!(
            self.panes.is_some() || !self.materials.iter().any(|(m, _)| m.alpha == AlphaMode::Blended),
            "a material is blended and the producer draws no panes: tell it it does \
             (`Solids::panes`) before it is added"
        );
        // Colour by kind, then depth by kind, without the sun's shadow; then
        // the cascades' and the panes', where given.
        let mut pipelines = Vec::new();
        for kind in 0..4 {
            let entry = ["lit_opaque", "lit_cutout"][kind / 2];
            pipelines.push(r.pipeline(self.colour(kind, entry)));
        }
        for kind in 0..4 {
            pipelines.push(self.view_depth(kind, |p| r.pipeline(p)));
        }
        let mut at = [[0, 4, 0]; 2];
        if let Some((shadows, parts)) = self.shadows {
            let filter = match self.fault(SolidsFault::ShadowUnfiltered) {
                true => Filter::Nearest,
                false => Filter::Linear,
            };
            at[1] = [pipelines.len(), pipelines.len() + 4, 0];
            (parts.declare)(self, r, (&shadows, filter), &mut pipelines);
        }
        if let Some(panes) = self.panes {
            (panes.declare)(self, r, &mut pipelines, &mut at);
        }
        let sky = Pipeline::new(Role::Color, "lit_sky_vertex", &[VertexFormat::Float32x2])
            .fragment("lit_sky_fragment")
            .depth_write(false)
            .linear();
        self.drawn = Some(Drawn {
            pipelines,
            at,
            sky: r.pipeline(sky),
            solids,
            triangle,
            rule,
        });
    }

    fn fit(&mut self, at: &FrameAt, out: &mut Fitted<'_>) {
        if let Some((_, parts)) = self.shadows {
            (parts.fit)(self, at, out);
        }
        let shadows = self.shadows.map(|(s, _)| s);
        if let (Some((local, hooks)), Some((lamps, _))) = (&mut self.local_shadows, &mut self.lamps) {
            motion_fit_local!($kind, self, local, hooks, lamps, at, shadows, out);
        }
    }

    fn frame(&mut self, at: &FrameAt, out: &mut exact_game_render_core::FrameData<'_>) {
        if let Some((models, _)) = &self.models {
            models.frame(at, out);
        }
        let splits = self.shadows.map(|s| s.0);
        if let Some((lamps, hooks)) = &mut self.lamps {
            motion_lamps!($kind, self, lamps, hooks, at, out, splits);
        }
        if let Some((local, hooks)) = &mut self.local_shadows {
            (hooks.frame)(local, at, out);
        }
    }

    motion_until!($kind);

    fn forget_view(&mut self, view: ViewId) {
        if let Some((models, _)) = &self.models {
            models.forget(view);
        }
        if let Some((lamps, hooks)) = &mut self.lamps {
            (hooks.forget)(lamps, view);
        }
        if let Some((local, hooks)) = &mut self.local_shadows {
            (hooks.forget)(local, view);
        }
        if let Some((effects, hooks)) = &mut self.effects {
            (hooks.forget_view)(effects, view);
        }
        if let Some((_, parts)) = self.shadows {
            (parts.forget)(self, view);
        }
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        let late = self.fault(SolidsFault::LightsCheckedLate);
        if !late {
            Self::check(changes, out, &self.sun, ("Sun", check_sun));
            Self::check(changes, out, &self.fill, ("Fill", check_fill));
            let environment = ("Environment", check_environment as fn(&Environment));
            Self::check(changes, out, &self.environment, environment);
        }
        let casts = changes
            .of::<Sun>()
            .any(|(_, sun)| sun.is_some_and(|sun| sun.shadows));
        assert!(
            !casts || self.shadows.is_some(),
            "a `Sun` casts shadows and the producer has no cascades: give it some \
             (`Solids::shadows`), or declare the sun with `shadows(false)`"
        );
        if let Some((lamps, hooks)) = &mut self.lamps {
            (hooks.sync)(lamps, changes, out);
        }
        if let Some((local, hooks)) = &mut self.local_shadows {
            (hooks.sync)(local, changes, out);
        }
        if let Some((effects, hooks)) = &mut self.effects {
            (hooks.sync)(effects, changes, out);
            if let Some((_, mhooks)) = &self.models {
                (mhooks.sync_effects)(effects, changes, out.view());
            }
        }
        if let Some((cloud_shadow, hooks)) = &mut self.cloud_shadow {
            (hooks.sync)(cloud_shadow, changes, out);
        }
        if let Some(bounce) = &mut self.bounce {
            bounce.sync(changes, out);
        }
        let initial = self.lights();
        let light = *self.light.get_or_insert_with(|| out.payload(&initial));
        assert_eq!(
            light.index(),
            0,
            "the lights' payload is the producer's first, which the shader reads at 0"
        );
        let sun = (check_sun as fn(&Sun), late);
        let mut lit = Self::light(changes, out, &mut self.sun, None, sun);
        let fill = (check_fill as fn(&Fill), late);
        lit |= Self::light(changes, out, &mut self.fill, None, fill);
        let environment = (check_environment as fn(&Environment), late);
        let sky = Some(light);
        lit |= Self::light(changes, out, &mut self.environment, sky, environment);
        if lit && !self.fault(SolidsFault::LightsUnwritten) {
            out.update_payload(light, &self.lights());
        }
        if self.fault(SolidsFault::RewriteEachSync) {
            for (material, payload) in &self.materials {
                if let Some(payload) = payload {
                    out.update_payload(*payload, &encode(material));
                }
            }
        }
        let rule = self.drawn.as_ref().expect("a registered producer").rule;
        let mut stand_ins = Vec::new();
        if let Some((models, hooks)) = &self.models {
            (hooks.sync)(models, changes, out, rule, &mut stand_ins);
        }
        let part = [STAND_PART, SPOT_PART][usize::from(self.fault(SolidsFault::StandInOnSpot))];
        let stand = |out: &Records<'_>, owner| out.record(owner, part).map(|r| r.sort);
        let stand = |out: &Records<'_>, owner| stand(out, owner).filter(|s| s >> 63 == 1);
        for (owner, solid, key) in &stand_ins {
            let old = stand(out, owner);
            self.put(changes, out, (owner, part), solid.as_ref(), *key);
            motion_stand!($kind, self, out, owner, part);
            if let Some((models, hooks)) = &self.models {
                (hooks.count)(models, old, stand(out, owner));
            }
        }
        if let Some((models, hooks)) = &self.models {
            // A move that turns a stand-in's handedness, which the core re-sorts after.
            for (owner, pose) in changes.changed_poses() {
                if let Some(old) = stand(out, owner) {
                    (hooks.count)(models, Some(old), Some(rule(old, pose)));
                }
            }
        }
        motion_stand_changes!($kind, self, changes, out, part);
        // A solid whose glow changed is put again as it was last put, before
        // the solids that changed, which a changed one's put then replaces.
        let again = self.glows.as_mut().map(|glows| glows.sync(changes));
        let again = again.iter().flatten().map(|(owner, solid)| (owner, Some(solid)));
        for (owner, solid) in again.chain(changes.of::<Solid>()) {
            self.put(changes, out, (owner, SOLID_PART), solid, 0);
            if let Some(glows) = &mut self.glows {
                glows.solid(owner, solid);
            }
        }
    }

    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        let drawn = self.drawn.as_ref().expect("a registered producer");
        let colour = role == Role::Color;
        if colour && !matches!(pass.target(), PassTarget::Linear(..)) {
            // Solids draw only into a lit view's float scene.
            return;
        }
        // In a shadow pass (sun cascades or local atlas when biased pipelines exist); in a scene pass that reads sun cascades.
        let sun = (NAMES.contains(&pass.name())
            || (self.shadows.is_some() && pass.name() == crate::local_shadows::ATLAS_NAME))
            as usize;
        let lit = (colour && pass.reads(NAMES[0])) as usize;
        if let Some((models, hooks)) = &self.models {
            (hooks.draw)(models, self, role, pass, [sun, lit]);
        }
        let occupied = pass.sort_key_prefixes()
            .take_while(|key| u64::from(*key >> 24) < SKY)
            .map(|key| (u64::from(key >> 24), (key & SHAPE) as usize));
        self.batches((role, pass), [sun, lit], 0, occupied);
        if colour && self.draw_sky {
            let sky = Batch::new(drawn.sky, drawn.triangle);
            pass.draw(sky.keys(SKY << 56..(SKY + 1) << 56));
        }
    }

    /// The rectangle around a solid's box where its owner's pose puts it, and its
    /// base colour as linear bytes. Neither the sky nor a light is reported.
    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        if let Some((models, hooks)) = &self.models {
            (hooks.report)(models, self, view, out);
        }
        motion_time!($kind, out, scope, time);
        out.each(|posed| {
            if let Some((_, hooks)) = &self.lamps {
                motion_report!($kind, self, posed, view, scope, time);
                if let Some(placed) = (hooks.report)(posed, view) {
                    return Some(placed);
                }
            }
            match posed.record.sort >> 56 >= SKY {
                true => None,
                false => self.place(view, posed),
            }
        });
    }

    fn layer(&mut self, binding: u32, layer: u32) -> &mut [u8] {
        let (models, hooks) = self.models.as_mut().expect("registered model pool");
        (hooks.layer)(models, binding, layer)
    }
}
    };
}
producer!(rigid, (););
producer!(moving, M; <M: models::Moving>);
