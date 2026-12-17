//! Render a scene below the view's resolution, then draw its HUD.
use super::*;
use exact_game_core::ViewId;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct SceneScale(u8);
components! { looks: [SceneScale], }

/// Scale each world dimension by a percentage of the view's pixels, rounding
/// down to at least one pixel. Omit the call or use 100 for direct rendering.
///
/// # Panics
/// A percentage outside 1 through 100 is invalid.
pub fn scene_scale(view: &mut ViewTick<'_>, percent: u8) {
    validate(percent);
    if percent < 100 {
        view.instance("exact.scene_scale").look(SceneScale(percent));
    }
}

/// The post producer for an encoded `color` pass and a full-density `post.hud`.
/// Register [`crate::scene_scale_list`] and call [`scene_scale`] from `Game::view`.
/// This takes the renderer's single post slot. A custom producer drawing both
/// passes must name them with [`Registrar::passes`] and split batches by [`Pass::name`].
#[derive(Default)]
pub struct ScaledScene {
    batch: Option<Batch>,
    scales: KeyMap<u32, u8>,
    scheduled: KeyMap<u32, (Option<[u32; 2]>, bool)>,
}

impl Producer for ScaledScene {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("scaled-scene");
        r.post();
        r.named_look::<SceneScale>("scene_scale");
        r.shader_part(1, &[1]);
        exact_game_render_core::shader_baked_or!(r, include_str!("scale.wgsl"));
        let triangle = r.geometry(&[VertexFormat::Float32], vec![0; 12], None);
        self.batch = Some(filter(r, triangle, "scene"));
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        let Some(view) = out.view() else { return };
        for (owner, value) in changes.of::<SceneScale>() {
            if let Some(&SceneScale(percent)) = value {
                self.scales.set(view.0, percent);
                out.set(owner, 0, Draw::new(u64::from(percent)));
            } else {
                self.scales.remove(view.0);
                out.remove(owner, 0);
            }
        }
    }

    fn forget_view(&mut self, view: ViewId) {
        self.scales.remove(view.0);
        self.scheduled.remove(view.0);
    }

    fn schedule(
        &mut self,
        view: ViewId,
        pixels: [u32; 2],
        _: bool,
        skipped: bool,
        has_hud: bool,
    ) -> Option<Vec<ScheduledPass>> {
        let size = self
            .scales
            .get(view.0)
            .map(|&percent| extent(pixels, percent))
            .filter(|&size| !skipped && size != pixels);
        let next = (size, has_hud);
        if self.scheduled.get(view.0) == Some(&next) {
            return None;
        }
        self.scheduled.set(view.0, next);
        let mut passes = Vec::with_capacity(1 + usize::from(size.is_some()) + usize::from(has_hud));
        passes.push(ScheduledPass::color());
        if let Some(size) = size {
            passes[0].target = PassTarget::Color("scene", size);
            passes.push(stretch(&["scene"]));
        }
        if has_hud {
            passes.push(schedule::hud_pass());
        }
        Some(passes)
    }

    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        pass.draw(self.batch.clone().expect("registered scene triangle"));
    }
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

fn validate(percent: u8) {
    assert!(
        (1..=100).contains(&percent),
        "scene scale must be 1 to 100 percent"
    );
}

pub(super) fn extent(pixels: [u32; 2], percent: u8) -> [u32; 2] {
    pixels.map(|n| (u64::from(n) * u64::from(percent) / 100).max(1) as u32)
}

pub(super) fn filter(r: &mut Registrar<'_>, triangle: GeometryId, source: &'static str) -> Batch {
    r.sampler(1, exact_game_render_core::Filter::Linear);
    let pipeline = Pipeline::new(Role::Color, "vertex", &[VertexFormat::Float32])
        .fragment("upscale")
        .samples(0, source, Sampled::Color)
        .depth_write(false)
        .lazy();
    Batch::new(r.pipeline(pipeline), triangle)
}

fn stretch(source: &'static [&'static str]) -> ScheduledPass {
    ScheduledPass::color()
        .named("post")
        .color_only()
        .reads(source)
        .effect(0)
}

pub(super) const RESOLVED: &str = "post.scaled";

impl<const MULTI: bool> RegisteredPost<MULTI, true> {
    /// Run the lit scene and its effects at this percentage of each dimension.
    /// The HUD stays at display resolution. Omit this call or use 100 for full size.
    ///
    /// # Panics
    /// A percentage outside 1 through 100 is invalid.
    pub fn scaled(self, percent: u8) -> impl Producer {
        validate(percent);
        let stretch = Stretch {
            percent,
            batch: None,
        };
        RegisteredPost::<MULTI, true, 1>(self.0, [stretch])
    }
}

pub(super) struct Stretch {
    pub percent: u8,
    pub batch: Option<Batch>,
}

pub(super) fn resolve(passes: &mut Vec<ScheduledPass>, size: [u32; 2], hud: bool) {
    // The last effect and encoded geometry share colour and scene depth.
    let end = passes.len() - usize::from(hud);
    for pass in &mut passes[..end] {
        if pass.target == PassTarget::View {
            pass.target = PassTarget::Color(RESOLVED, size);
        }
    }
    passes.insert(end, stretch(&[RESOLVED]));
}
