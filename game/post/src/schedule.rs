//! Post-chain pass schedule construction, `Producer` dispatch, and optional
//! lit-scene and time-liveness hook tables.

use super::*;

/// A fixed effect chain created by [`crate::post!`].
/// It has zero or one final filter. The default stores and registers none.
pub struct RegisteredPost<const MULTI: bool, const LIT: bool, const N: usize = 0>(
    pub(super) Post,
    pub(super) [scale::Stretch; N],
);

impl<const MULTI: bool, const LIT: bool, const N: usize> Producer
    for RegisteredPost<MULTI, LIT, N>
{
    fn step_pipelines(&self) -> Option<&exact_game_render_core::StepPipelines> {
        self.0.step_pipelines()
    }
    fn scene(&mut self, view: exact_game_core::ViewId, linear: bool) {
        if LIT {
            self.0.scene(view, linear);
        }
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        self.0.sync_with::<LIT>(changes, out);
    }
    fn view_moving(&self, view: exact_game_core::ViewId) -> bool {
        self.0.view_moving(view)
    }
    fn until(&self, view: exact_game_core::ViewId) -> Option<Tick> {
        self.0.until(view)
    }
    fn forget_view(&mut self, view: exact_game_core::ViewId) {
        self.0.forget_view(view);
    }
    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        self.0.report(view, out);
    }
    fn register(&mut self, r: &mut Registrar<'_>) {
        if let Some(stretch) = self.1.first_mut().filter(|s| s.percent < 100) {
            self.0.register_with::<MULTI, LIT, true>(r);
            let triangle = self.0.geometry.expect("registered post geometry");
            let batch = scale::filter(r, triangle, scale::RESOLVED);
            stretch.batch = Some(batch.range(0, 3).keys(0..1));
        } else {
            self.0.register_with::<MULTI, LIT, false>(r);
        }
    }
    fn schedule(
        &mut self,
        view: exact_game_core::ViewId,
        pixels: [u32; 2],
        reversed: bool,
        skipped: bool,
        has_hud: bool,
    ) -> Option<Vec<ScheduledPass>> {
        self.0
            .schedule_with::<MULTI, LIT, N>(view, pixels, reversed, skipped, has_hud, &self.1)
    }
    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        if let Some(stretch) = self.1.first().filter(|_| pass.reads(scale::RESOLVED)) {
            pass.draw(stretch.batch.clone().unwrap());
        } else {
            self.0.draw_with::<MULTI, LIT>(role, pass);
        }
    }
}

impl Producer for Post {
    fn step_pipelines(&self) -> Option<&exact_game_render_core::StepPipelines> {
        self.multi.as_deref()
    }
    #[inline]
    fn into_boxed(self) -> Box<dyn Producer> {
        match self.box_steps.or(self.box_lit) {
            Some(boxed) => boxed(self),
            None => Box::new(RegisteredPost::<false, false>(self, [])),
        }
    }
    fn register(&mut self, r: &mut Registrar<'_>) {
        match (self.multi.is_some(), self.lit.is_some()) {
            (true, true) => self.register_with::<true, true, false>(r),
            (true, false) => self.register_with::<true, false, false>(r),
            (false, true) => self.register_with::<false, true, false>(r),
            (false, false) => self.register_with::<false, false, false>(r),
        }
    }
    fn schedule(
        &mut self,
        view: exact_game_core::ViewId,
        pixels: [u32; 2],
        reversed: bool,
        skipped: bool,
        has_hud: bool,
    ) -> Option<Vec<ScheduledPass>> {
        self.schedule_with::<true, true, 0>(view, pixels, reversed, skipped, has_hud, &[])
    }
    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        self.draw_with::<true, true>(role, pass);
    }
    fn scene(&mut self, view: exact_game_core::ViewId, linear: bool) {
        if let Some(hooks) = self.lit {
            (hooks.scene)(self, view, linear);
        }
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        self.sync_with::<true>(changes, out);
    }
    fn view_moving(&self, view: exact_game_core::ViewId) -> bool {
        self.views
            .get(view.0)
            .is_some_and(|state| state.active.iter().any(|active| active.transitioning))
    }

    fn until(&self, view: exact_game_core::ViewId) -> Option<Tick> {
        self.time.and_then(|hooks| (hooks.until)(self, view))
    }

    fn forget_view(&mut self, view: exact_game_core::ViewId) {
        if let Some(state) = self.views.get_mut(view.0) {
            state.retiring = true;
        }
    }

    fn report(&self, _: &ViewMath, out: &mut Reported<'_>) {
        out.each_effect(|record, payload, phase| {
            self.entries[record.words[0] as usize].report(payload, phase)
        });
    }
}

pub(super) fn hud_pass() -> ScheduledPass {
    ScheduledPass::color()
        .named("post.hud")
        .screen()
        .color_only()
        .clear(None, false)
}

pub(super) fn post_schedule<const LIT: bool>(
    (count, pixels, reversed, skipped, has_hud): Schedule,
    narrow: bool,
    linear: bool,
    depth: bool,
    coverage: bool,
) -> Vec<ScheduledPass> {
    const READS: [&[&str]; 3] = [
        &["post.scene", "post.depth"],
        &["post.a", "post.depth"],
        &["post.b", "post.depth"],
    ];
    let linear = LIT && linear;
    let depth = !LIT || depth;
    if count == 0 || skipped {
        return if has_hud {
            vec![ScheduledPass::color(), hud_pass()]
        } else {
            Vec::new()
        };
    }
    let mut passes = Vec::with_capacity(count + 3 + usize::from(has_hud));
    if depth {
        passes.push(
            ScheduledPass::depth_only()
                .named("post.depth")
                .target(PassTarget::Depth("post.depth", pixels)),
        );
    }
    let scene = if linear {
        PassTarget::Linear("post.scene", pixels)
    } else {
        PassTarget::Color("post.scene", pixels)
    };
    let mut colour = ScheduledPass::color().named("post.scene").target(scene);
    if linear && coverage {
        colour.clear_color = Some([0.; 4]);
    }
    passes.push(colour);
    let mut source = 0;
    for n in 0..count {
        // Effect n reads what effect n - 1 wrote, and writes `post.a` or `post.b`
        // in turn; the last writes the view.
        let into = SOURCES[1 + n % 2];
        let pass = ScheduledPass::color()
            .named("post")
            .target(match n + 1 == count {
                true => PassTarget::View,
                false if narrow => PassTarget::Color(into, pixels),
                false => PassTarget::Linear(into, pixels),
            })
            .clear(None, true)
            .reads(&READS[source][..1 + usize::from(depth)])
            .effect(if reversed {
                (count - n - 1) as u32
            } else {
                n as u32
            });
        passes.push(pass);
        source = 1 + n % 2;
    }
    if linear {
        passes.push(
            ScheduledPass::color()
                .named("post.encoded")
                .encoded_only()
                .clear(None, false)
                .depth_from(scene),
        );
    }
    if has_hud {
        passes.push(hud_pass());
    }
    passes
}

pub(super) struct LitHooks {
    pub(super) scene: fn(&mut Post, exact_game_core::ViewId, bool),
    pub(super) sync: fn(&mut ViewState, &[Entry], &mut Records<'_>),
}

pub(super) const LIT: LitHooks = LitHooks {
    scene: |post, view, linear| {
        let state = post.state(view);
        if state.linear != linear {
            state.linear = linear;
            state.scheduled = None;
        }
    },
    sync: |state, entries, out| {
        let automatic = state
            .active
            .iter()
            .position(|a| a.owner.ordered_ordinal("exact.post") == Some(u32::MAX));
        if let Some(at) = automatic.filter(|_| !state.linear || state.active.len() > 1) {
            let active = state.active.remove(at);
            out.remove(&active.owner, active.entry as u32);
            out.free_payload(active.payload);
        }
        if state.linear && state.active.is_empty() {
            let entry = entries.iter().position(|e| e.id == ToneMap::ID).unwrap();
            let bytes = encoded(
                &entries[entry].snippet,
                &ToneMap::default(),
                &ToneMap::default(),
            );
            state.active.push(Active {
                owner: Owner::Instance {
                    scope: (u32::MAX, u32::MAX),
                    key: b"\x0a\0\0\0exact.post\xff\xff\xff\xff".as_slice().into(),
                },
                entry,
                payload: out.payload(&bytes),
                bytes,
                transitioning: false,
            });
        }
    },
};

pub(super) struct TimeHooks {
    pub(super) register: fn(&mut Registrar<'_>),
    pub(super) until: fn(&Post, exact_game_core::ViewId) -> Option<Tick>,
}

pub(super) const TIME: TimeHooks = TimeHooks {
    register: |r| {
        r.displayed_tick();
        r.deadline();
    },
    until: |post, view| {
        if post.seeded_with(PostSeed::TimeDeadlineDropped) {
            return None;
        }
        let state = post.views.get(view.0)?;
        state
            .active
            .iter()
            .any(|active| post.entries[active.entry].time)
            .then_some(Tick(u64::MAX))
    },
};
