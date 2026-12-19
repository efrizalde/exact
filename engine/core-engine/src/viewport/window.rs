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
        let env = exact_core::layout_seam::LayoutEnv {
            safe_area: inset_edges(insets),
            ..Default::default()
        };
        let Some(values) = env.safe_area_units() else {
            return Verdict::AppRefused;
        };
        self.resize_viewport::<true>(viewport, Some(values))
    }
}

impl WindowState {
    pub(crate) fn geometry(
        &self,
    ) -> (
        exact_core::layout_seam::LayoutEnv,
        Option<alloc::rc::Rc<[NativeBand]>>,
        bool,
    ) {
        (
            self.layout_env(),
            self.env.as_deref().and_then(|e| e.chain.clone()),
            self.env.as_deref().is_some_and(|e| e.keyboard_reported),
        )
    }
}

pub(super) fn band(relation: u32, rect: SegmentRect, insets: Option<[f32; 4]>) -> NativeBand {
    NativeBand {
        relation,
        kinds: 0,
        vertical_bar_edge: 0,
        sidebar_available: 0,
        available: u32::from(insets.is_some()),
        frame: [rect.x, rect.y, rect.width, rect.height],
        insets: insets.unwrap_or_default(),
    }
}

pub(super) fn appkit_bands(
    frames: WindowFrames,
    env: &exact_core::layout_seam::LayoutEnv,
) -> [NativeBand; 6] {
    // The session frame and logical viewport span the same width. Undo
    // the uniform bounds transform only for native hierarchy readers.
    let zoom = f64::from(frames.session.width) / f64::from(env.viewport[0]);
    let points = |edges: [f32; 4]| edges.map(|v| (f64::from(v) * zoom) as f32);
    let session = Some(points(env.safe_area));
    // The content view supplies its own raw safe area, independent of contentLayoutRect.
    let root = Some(inset_edges(frames.content_safe));
    [
        band(0, frames.session, session),
        band(2, frames.session, session),
        band(3, frames.content, root),
        band(4, frames.content, root),
        band(6, frames.content, env.window_content.map(points)),
        band(7, frames.display, env.screen.map(points)),
    ]
}
