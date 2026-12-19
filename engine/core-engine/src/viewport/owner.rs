use super::*;
use exact_engine_api::{ScrollMeasurement, SegmentRect};

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Requested UIKit view measurements. Bit zero selects layout regions,
    /// bit one selects the readable content guide.
    pub fn next_view_geometry(&self, cursor: &mut usize) -> Option<(ContentOwnerId, u8)> {
        if self.view.status.in_flight() || self.view.status.recovering() {
            return None;
        }
        let session = self.session.as_ref()?;
        let snapshot = self.view.scene.snapshot();
        while let Some((slot, fields)) = session.next_view_target(cursor) {
            let Some(node) = self.view.numbers.held(slot) else {
                continue;
            };
            let Some(item) = snapshot.item(node) else {
                continue;
            };
            let generation = item.node.generation;
            if session.shown_target(&self.view.numbers, node, generation) == Some(slot) {
                return Some((ContentOwnerId { node, generation }, fields));
            }
        }
        None
    }

    pub fn update_view_geometry(
        &mut self,
        revision: u64,
        owner: ContentOwnerId,
        regions: exact_engine_api::LayoutRegions,
        guide: Option<SafeAreaInsets>,
    ) -> Verdict {
        let bands = to_core_regions(regions).units();
        if regions.present && bands.is_none() {
            return Verdict::AppRefused;
        }
        let guide = if let Some(g) = guide {
            let env = exact_core::layout_seam::LayoutEnv {
                safe_area: [g.top, g.right, g.bottom, g.left],
                ..Default::default()
            };
            let Some(edges) = env.safe_area_units() else {
                return Verdict::AppRefused;
            };
            Some(edges)
        } else {
            None
        };
        self.report_geometry(revision, owner, 0, |session, slot| {
            session.set_view_geometry(slot, owner.generation, bands, guide)
        })
    }

    /// Return only mounted scroll ports requested by a geometry reader.
    pub fn next_scroll_geometry(&self, cursor: &mut usize) -> Option<(ContentOwnerId, u8)> {
        if !DATA || self.view.status.in_flight() || self.view.status.recovering() {
            return None;
        }
        self.next_projected_scroll_geometry(cursor)
            .map(|(id, fields, _)| (id, fields))
    }

    /// The worker pins these identities to its outgoing frame. Reports still
    /// require the matching revision to have been acknowledged.
    pub fn next_projected_scroll_geometry(
        &self,
        cursor: &mut usize,
    ) -> Option<(ContentOwnerId, u8, Option<ScrollMeasurement>)> {
        if !DATA {
            return None;
        }
        let session = self.session.as_ref()?;
        let snapshot = self.view.scene.snapshot();
        while let Some((slot, fields, measured)) = session.next_scroll_target(cursor) {
            let Some(node) = self.view.numbers.held(slot) else {
                continue;
            };
            let Some(item) = snapshot.item(node) else {
                continue;
            };
            let generation = item.node.generation;
            if item.node.flags & exact_scene::flag::SCROLLS != 0
                && session.shown_target(&self.view.numbers, node, generation) == Some(slot)
            {
                let prior = measured.filter(|(stamp, _)| *stamp == generation).map(
                    |(_, [edges, frame, content])| {
                        let rect = |[x, y, w, h]: [f32; 4]| SegmentRect::new(x, y, w, h);
                        ScrollMeasurement {
                            adjusted: insets(edges),
                            frame: rect(frame),
                            content: rect(content),
                        }
                    },
                );
                return Some((ContentOwnerId { node, generation }, fields, prior));
            }
        }
        None
    }

    /// Observe one native layout without changing the port's policy or position.
    pub fn update_scroll_geometry(
        &mut self,
        revision: u64,
        owner: ContentOwnerId,
        sample: Option<ScrollMeasurement>,
    ) -> Verdict {
        if !DATA {
            return Verdict::Idle;
        }
        let values = if let Some(sample) = sample {
            let edges = inset_edges(sample.adjusted);
            if !edges.into_iter().all(f32::is_finite)
                || !sample.frame.is_valid()
                || !sample.content.is_valid()
            {
                return Verdict::AppRefused;
            }
            let rect = |r: SegmentRect| [r.x, r.y, r.width, r.height];
            Some([edges, rect(sample.frame), rect(sample.content)])
        } else {
            None
        };
        self.report_geometry(
            revision,
            owner,
            exact_scene::flag::SCROLLS,
            |session, slot| session.set_scroll_geometry(slot, owner.generation, values),
        )
    }

    fn report_geometry(
        &mut self,
        revision: u64,
        owner: ContentOwnerId,
        flags: u32,
        apply: impl FnOnce(&mut exact_core_plan::Session<DATA, SELECT>, exact_core::SlotId) -> bool,
    ) -> Verdict {
        if revision == 0 || self.view.status.in_flight() || self.view.status.recovering() {
            return Verdict::Idle;
        }
        let snapshot = self.view.scene.snapshot();
        if revision != snapshot.header.revision
            || !snapshot.item(owner.node).is_some_and(|item| {
                item.node.flags & flags == flags && item.node.generation == owner.generation
            })
        {
            return Verdict::StaleGeneration;
        }
        let Some(session) = self.session.as_mut() else {
            return Verdict::Idle;
        };
        let Some(slot) = session.shown_target(&self.view.numbers, owner.node, owner.generation)
        else {
            return Verdict::StaleGeneration;
        };
        if !apply(session, slot) {
            return Verdict::Idle;
        }
        self.view.status.changed(false);
        Verdict::Accepted
    }

    /// Supply a mounted route's allocation, or withdraw it to resume projected sizing.
    pub fn update_owner(&mut self, owner: ContentOwnerId, report: Option<OwnerSample>) -> Verdict {
        self.report_owner(owner, report, None, None, None, &[])
    }

    /// Accept a sheet's allocation and its presentation hierarchy together.
    pub fn update_sheet(
        &mut self,
        owner: ContentOwnerId,
        report: OwnerSample,
        g: exact_engine_api::SheetGeometry,
    ) -> Verdict {
        use super::window::band;
        let edges = |s: SafeAreaInsets| [s.top, s.right, s.bottom, s.left];
        // The sheet's pane is also its content view and window root.
        let pane = Some(edges(report.safe_area));
        let chain = [
            band(0, g.pane, pane),
            band(1, g.presenter, Some(edges(g.presenter_safe))),
            band(2, g.session, Some(edges(g.session_safe))),
            band(3, g.pane, pane),
            band(4, g.pane, pane),
            band(6, g.pane, Some(edges(g.content))),
            band(7, g.display, (g.has_screen == 1).then_some(edges(g.screen))),
        ];
        if g.has_screen > 1 || !exact_core_plan::NativeBand::valid_chain(&chain) {
            return Verdict::AppRefused;
        }
        self.report_owner(owner, Some(report), None, None, None, &chain)
    }

    /// An embedded column has a split parent and shares the document window.
    #[cfg(exact_host_appkit)]
    pub fn update_column(
        &mut self,
        owner: ContentOwnerId,
        report: OwnerSample,
        g: exact_engine_api::SheetGeometry,
        frames: exact_engine_api::WindowFrames,
    ) -> Verdict {
        use super::window::band;
        let edges = |s: SafeAreaInsets| [s.top, s.right, s.bottom, s.left];
        let root = Some(edges(frames.content_safe));
        let mut chain = [
            band(0, g.pane, Some(edges(report.safe_area))),
            band(0, g.presenter, Some(edges(g.presenter_safe))),
            band(2, g.session, Some(edges(g.session_safe))),
            band(3, frames.content, root),
            band(4, frames.content, root),
            band(6, frames.content, Some(edges(g.content))),
            band(7, g.display, (g.has_screen == 1).then_some(edges(g.screen))),
        ];
        chain[0].kinds = 8;
        chain[1].kinds = 4;
        if g.has_screen > 1 {
            return Verdict::AppRefused;
        }
        self.update_controller_chain(owner, report, None, [0.; 2], Default::default(), &chain)
    }

    /// Report physical occupancy in the mounted controller's own coordinates.
    pub fn update_owner_with_keyboard(
        &mut self,
        owner: ContentOwnerId,
        report: Option<OwnerSample>,
        keyboard: f32,
    ) -> Verdict {
        self.report_owner(owner, report, Some(keyboard), None, None, &[])
    }

    /// Report one controller's allocation and physical minimum margins atomically.
    pub fn update_controller(
        &mut self,
        owner: ContentOwnerId,
        report: OwnerSample,
        keyboard: Option<f32>,
        minimum: [f32; 2],
    ) -> Verdict {
        self.report_owner(owner, Some(report), keyboard, Some(minimum), None, &[])
    }

    /// Submit the measured regions with the same allocation and keyboard sample.
    pub fn update_controller_regions(
        &mut self,
        owner: ContentOwnerId,
        report: OwnerSample,
        keyboard: Option<f32>,
        minimum: [f32; 2],
        regions: exact_engine_api::LayoutRegions,
    ) -> Verdict {
        self.update_controller_chain(owner, report, keyboard, minimum, regions, &[])
    }

    /// The chain and allocation describe the same mounted controller at the same instant.
    pub fn update_controller_chain(
        &mut self,
        owner: ContentOwnerId,
        report: OwnerSample,
        keyboard: Option<f32>,
        minimum: [f32; 2],
        regions: exact_engine_api::LayoutRegions,
        chain: &[exact_core_plan::NativeBand],
    ) -> Verdict {
        if !exact_core_plan::NativeBand::valid_chain(chain) {
            return Verdict::AppRefused;
        }
        let bands = to_core_regions(regions).units();
        if regions.present && bands.is_none() {
            return Verdict::AppRefused;
        }
        self.report_owner(owner, Some(report), keyboard, Some(minimum), bands, chain)
    }

    fn report_owner(
        &mut self,
        owner: ContentOwnerId,
        report: Option<OwnerSample>,
        keyboard: Option<f32>,
        minimum: Option<[f32; 2]>,
        regions: Option<[[i32; 4]; 5]>,
        chain: &[exact_core_plan::NativeBand],
    ) -> Verdict {
        let next = if let Some(sample) = report {
            if sample.cover > 1 {
                return Verdict::AppRefused;
            }
            let a = sample.safe_area;
            let Some(mut block) = exact_core_plan::OwnerBlock::from_points(
                sample.width,
                sample.height,
                [a.top, a.right, a.bottom, a.left],
                sample.cover == 1,
            ) else {
                return Verdict::AppRefused;
            };
            block.regions = regions;
            if let Some(widths) = chain.first().and_then(|b| b.bar_widths()) {
                block.bar = widths;
            }
            if let Some(height) = keyboard {
                if !height.is_finite() || height < 0. || height > sample.height {
                    return Verdict::AppRefused;
                }
                block.keyboard = Some((f64::from(height) * 64. + 0.5) as i32);
            }
            if let Some(sides) = minimum {
                if sides
                    .iter()
                    .any(|&v| !v.is_finite() || v < 0. || v > sample.width)
                {
                    return Verdict::AppRefused;
                }
                block.minimum_margins = Some(sides.map(|v| (f64::from(v) * 64. + 0.5) as i32));
            }
            Some(block)
        } else {
            None
        };
        let resize_content = keyboard.is_some()
            && matches!(
                self.keyboard_policy(),
                None | Some(KeyboardPolicy::ResizeContent)
            );
        self.drain();
        let Some(session) = &mut self.session else {
            return Verdict::Idle;
        };
        let Some(slot) = session.shown_target(&self.view.numbers, owner.node, owner.generation)
        else {
            return Verdict::AppRefused;
        };
        let reader = session.reader();
        let Some(row) = reader.get(slot) else {
            return Verdict::AppRefused;
        };
        let snapshot = self.view.scene.snapshot();
        let mounted = row
            .properties
            .string(exact_core::scene_delta::StringProperty::NavigationKey)
            .is_some();
        #[cfg(exact_native)]
        let mounted = mounted
            || (next.is_none() && session.has_content_owner(slot))
            || crate::carried::controller_child(snapshot, owner.node);
        if !mounted || row.layout.and_then(|l| l.parent).is_none() {
            return Verdict::AppRefused;
        }
        let epoch = reader.epoch();
        let modal_route = self.view.owner_modal_route(
            &snapshot,
            owner.node,
            #[cfg(all(test, not(exact_native)))]
            &self.tests.entries_read,
        );
        // A transparent bar releases only the top edge of a bound scroller.
        #[cfg(exact_native)]
        let scroll_bar = minimum.and_then(|_| {
            let (bar, _) = snapshot.row::<exact_scene::Chrome>(owner.node)?;
            crate::native::content_scroll_bar(bar)
        });
        #[cfg(not(exact_native))]
        let scroll_bar = None;
        let Ok(changed) = session.update_owner(slot, next, modal_route, resize_content, scroll_bar)
        else {
            return Verdict::CommitRefused;
        };
        let chain_changed = session.reads_native_chain() && session.set_native_chain(slot, chain);
        if chain_changed
            || (changed && (session.reader().epoch() != epoch || session.reads_geometry()))
        {
            self.view.status.changed(false);
            Verdict::Accepted
        } else {
            Verdict::Idle
        }
    }
}
