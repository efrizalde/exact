use super::*;

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> InsetViewport
    for CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    fn resize_with_window_insets(
        &mut self,
        viewport: Viewport,
        insets: SafeAreaInsets,
        window: exact_engine_api::WindowInsets,
    ) -> Verdict {
        let mut next = self.viewport_sample();
        next.width = viewport.width;
        next.height = viewport.height;
        next.font = viewport.font;
        next.safe_area = insets;
        if let Some(dark) = window.system_dark {
            next.preferences = (next.preferences & !16) | (u32::from(dark) << 4);
        }
        let gap = self.window.layout_env().keyboard_gap;
        self.resize_placed_at::<true>(next, gap, Some(window), None, false)
    }

    fn resize_with_insets(&mut self, viewport: Viewport, insets: SafeAreaInsets) -> Verdict {
        // An exactViewport resource can read the edges without any linked inset style.
        if self.window.env.is_some() || self.window.points.is_some() {
            let mut next = self.viewport_sample();
            next.width = viewport.width;
            next.height = viewport.height;
            next.font = viewport.font;
            next.safe_area = insets;
            let gap = self.window.layout_env().keyboard_gap;
            return self.resize_placed_at::<true>(next, gap, None, None, false);
        }
        self.log.resize_refused = None;
        let mut values = [0; 4];
        for (out, points) in
            values
                .iter_mut()
                .zip([insets.top, insets.right, insets.bottom, insets.left])
        {
            #[cfg(not(exact_core_no_std))]
            let units = (f64::from(points) * 64.).round();
            #[cfg(exact_core_no_std)]
            let units = libm::round(f64::from(points) * 64.);
            if points < 0. || !(0. ..=f64::from(i32::MAX)).contains(&units) {
                return Verdict::AppRefused;
            }
            *out = units as i32;
        }
        self.resize_viewport::<true>(viewport, Some(values))
    }
}

pub(super) fn valid_frames(f: WindowFrames) -> bool {
    let s = f.content_safe;
    [f.session, f.content, f.display].iter().all(|r| {
        r.x.is_finite()
            && r.y.is_finite()
            && r.width.is_finite()
            && r.width >= 0.
            && r.height.is_finite()
            && r.height >= 0.
    }) && [s.top, s.right, s.bottom, s.left]
        .iter()
        .all(|n| n.is_finite() && *n >= 0.)
}

impl WindowState {
    pub(crate) fn geometry(
        &self,
    ) -> (
        exact_core::layout_seam::LayoutEnv,
        Option<alloc::rc::Rc<[exact_core_plan::NativeBand]>>,
        bool,
    ) {
        (
            self.layout_env(),
            self.env.as_deref().and_then(|e| e.chain.clone()),
            self.env.as_deref().is_some_and(|e| e.keyboard_reported),
        )
    }
}

pub(super) fn band(
    relation: u32,
    rect: SegmentRect,
    insets: Option<[f32; 4]>,
) -> exact_core_plan::NativeBand {
    exact_core_plan::NativeBand {
        relation,
        kinds: 0,
        vertical_bar_edge: 0,
        available: u32::from(insets.is_some()),
        frame: [rect.x, rect.y, rect.width, rect.height],
        insets: insets.unwrap_or_default(),
    }
}

pub(super) fn appkit_bands(
    frames: WindowFrames,
    env: &exact_core::layout_seam::LayoutEnv,
) -> [exact_core_plan::NativeBand; 6] {
    // The content view is the AppKit window's root. Its own safe area
    // may differ from the clearance supplied by contentLayoutRect.
    let s = frames.content_safe;
    let root = Some([s.top, s.right, s.bottom, s.left]);
    [
        band(0, frames.session, Some(env.safe_area)),
        band(2, frames.session, Some(env.safe_area)),
        band(3, frames.content, root),
        band(4, frames.content, root),
        band(6, frames.content, env.window_content),
        band(7, frames.display, env.screen),
    ]
}
