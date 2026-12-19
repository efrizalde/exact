//! A windowed list's scroll placement (LLP 1172.002.001): the planner's inputs
//! from each turn and host report, and the request the scene publishes.
use super::*;
use exact_scroll_placement::{
    Ack, Geometry, Origin, Planner, Policy, Report, Request, Start, Turn,
};

/// UIKit and AppKit consume scene requests. Android links the consumer for windowed products.
pub const PLACES: bool = !cfg!(target_family = "wasm")
    && (!cfg!(exact_android_canvas) || cfg!(all(exact_native, exact_android_placement)));

/// Points per physical pixel when the host does not say: a 2x display.
pub const PIXEL: f64 = 0.5;

#[derive(Clone)]
pub(super) struct Placement {
    pub(super) planner: Planner,
    /// The request the last projection carried.
    published: Option<Request>,
    /// A reveal ran since the planner's last turn.
    pub(super) revealed: bool,
    /// A reveal ran since the last host report.
    directed: bool,
    /// AppKit can reuse mounted rows when it measures the next nearest reveal.
    pub(super) nearest: bool,
    #[cfg(exact_host_appkit)]
    top: Option<f32>,
    /// The offset an acknowledgement observed: its echo starts nothing.
    echo: Option<f64>,
    #[cfg(all(exact_android_canvas, exact_android_placement))]
    // The first value is a baseline. An absent value can later become a write.
    requested_top: Option<Option<u32>>,
}

impl Placement {
    pub(super) fn new(options: &Options) -> Self {
        let policy = Policy {
            start: if options.start_end {
                Start::End
            } else {
                Start::Start
            },
            follow_end: options.follow_end,
        };
        Self {
            planner: Planner::new(policy, PIXEL),
            published: None,
            revealed: false,
            directed: false,
            nearest: false,
            #[cfg(exact_host_appkit)]
            top: None,
            echo: None,
            #[cfg(all(exact_android_canvas, exact_android_placement))]
            requested_top: None,
        }
    }

    #[cfg(all(exact_android_canvas, exact_android_placement))]
    fn writes_top(&self, top: Option<u32>) -> bool {
        top.is_some() && self.requested_top.is_some_and(|last| last != top)
    }

    pub(super) fn reveal(&mut self, nearest: bool) {
        self.revealed = true;
        self.directed = true;
        self.nearest = cfg!(exact_host_appkit) && nearest;
    }
}

impl List {
    /// Subscribe separately from the keys. A policy-only change must not walk
    /// the membership, and an append must capture its anchor under the new policy.
    pub(super) fn read_follow(&mut self, p: &Plan, scope: &mut dyn Scope) -> Result<(), Trap> {
        let Some(reader) = &self.options.follow_reader else {
            return Ok(());
        };
        let earlier = scope.reads().map(core::mem::take);
        let value = window_inputs(&self.site.context, scope, &|_| {}, |scope| {
            exact_core_eval::run(&reader.body, p, scope)
        })?;
        let follow = value.as_bool().ok_or(Trap::Malformed { pc: 0 })?;
        if let (Some(earlier), Some(cells)) = (earlier, scope.reads()) {
            let reads = core::mem::replace(cells, earlier);
            self.options.follow_reader = Some(Rc::new(crate::lists::FollowReader {
                body: reader.body.clone(),
                reads,
            }));
        }
        if follow != self.options.follow_end {
            self.options.follow_end = follow;
            if const { PLACES } {
                let gap = self
                    .port
                    .map(|(h, ..)| self.index.borrow().max_offset(h) - self.offset);
                self.placement.planner.set_follow_end(follow, gap);
            }
        }
        Ok(())
    }
}

/// Whether every row a port of `viewport` shows at the end has a measured extent.
fn end_measured(index: &SizeIndex, viewport: f64) -> bool {
    let first = index.row_at(index.max_offset(viewport).max(0.));
    first.is_ok_and(|first| first.is_none_or(|first| index.range_measured(first..index.len())))
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    /// A top that AppKit will write after placement supersedes a competing end.
    #[cfg(exact_host_appkit)]
    pub fn note_list_top(&mut self, id: SlotId) {
        let top = self.reader().get(id).and_then(|row| {
            crate::lists::scroll_offset(&row.properties, exact_schema::PropId::ScrollTop)
        });
        if let Some((list, _)) = self.window_mut(id) {
            let p = &mut list.placement;
            if core::mem::replace(&mut p.top, top) != top && top.is_some() && !p.revealed {
                p.reveal(false);
            }
        }
    }

    // Compare the authored coordinates at wire precision. A repeated top
    // must not take control again after the reader moves away.
    #[cfg(all(exact_android_canvas, exact_android_placement))]
    fn requested_top(&self, id: SlotId) -> Option<u32> {
        let row = self.reader().get(id)?;
        crate::lists::scroll_offset(&row.properties, exact_schema::PropId::ScrollTop)
            .map(f32::to_bits)
    }

    /// The host offset at which to settle the list's window before publication:
    /// its end, while the planner holds the end and the window there is unsettled.
    pub fn list_end_pending(&self, id: SlotId) -> Option<f64> {
        if !PLACES && !self.hostless_lists() {
            return None;
        }
        let list = self.list(id)?;
        let height = f64::from(self.core.scroll_port(id)?.height);
        // A reveal moved the window this turn; it supersedes the end.
        if !list.placement.planner.from_end()
            || list.placement.revealed
            || list.len() == 0
            || height <= 0.
        {
            return None;
        }
        #[cfg(all(exact_android_canvas, exact_android_placement))]
        if list.placement.writes_top(self.requested_top(id)) {
            return None;
        }
        let index = list.index.borrow();
        let end = index.max_offset(height);
        let settled = list.port.is_some() && list.offset == end && end_measured(&index, height);
        (!settled).then(|| (end + index.leading()).max(0.))
    }

    /// Run the planner and record the request this projection carries.
    /// Return whether it changed since the previous projection.
    pub fn publish_list(&mut self, id: SlotId, pixel: f64, offer_end: bool) -> bool {
        if const { !PLACES || SELECT & crate::WINDOWS == 0 } {
            return false;
        }
        let port = self.core.scroll_port(id);
        #[cfg(all(exact_android_canvas, exact_android_placement))]
        let top = self.requested_top(id);
        let Some((list, _)) = self.window_mut(id) else {
            return false;
        };
        if let Some(port) = port {
            let height = f64::from(port.height);
            #[cfg(all(exact_android_canvas, exact_android_placement))]
            {
                let placement = &mut list.placement;
                if placement.writes_top(top) {
                    placement.echo = None;
                    placement.reveal(false);
                }
                placement.requested_top = Some(top);
            }
            let index = list.index.borrow();
            let geometry = Geometry {
                count: list.len(),
                extent: index.scroll_extent() + index.leading(),
                viewport: height,
                insets: [index.leading(), index.trailing()],
                // The first fill can precede a report of the empty viewport.
                end_measured: list.len() == 0
                    || (list.port.is_some() && end_measured(&index, height)),
            };
            list.placement.planner.set_pixel(pixel);
            list.placement.planner.turn(Turn {
                geometry,
                displacement: core::mem::take(&mut list.displacement),
                reveal: core::mem::take(&mut list.placement.revealed),
            });
            if offer_end {
                list.placement.planner.publish_end(true);
            }
        }
        // An acknowledgement can clear the request even without a measured port.
        let pending = list.placement.planner.pending();
        core::mem::replace(&mut list.placement.published, pending) != pending
    }

    /// Whether a request changed or AppKit needs one to resolve an element reveal.
    pub fn placements_moved(&self, offer_end: bool) -> bool {
        if const { !PLACES || SELECT & crate::WINDOWS == 0 } {
            return false;
        }
        self.virtualized_list_slots().into_iter().any(|id| {
            self.list(id).is_some_and(|list| {
                let p = &list.placement;
                p.planner.pending() != p.published || (offer_end && p.planner.measured_end_wanted())
            })
        })
    }

    pub fn list_request(&self, id: SlotId) -> Option<Request> {
        self.window_reader()?.request(id)
    }

    fn placement_mut(&mut self, id: SlotId) -> Option<&mut Placement> {
        if const { !PLACES } {
            return None;
        }
        self.window_mut(id).map(|(list, _)| &mut list.placement)
    }

    /// Record a host's report of a list's position and return that offset in
    /// core's frame, which already holds every published displacement.
    pub fn report_list(
        &mut self,
        id: SlotId,
        offset: f64,
        maximum: f64,
        live: bool,
        pixel: f64,
    ) -> f64 {
        let Some(placement) = self.placement_mut(id) else {
            return offset;
        };
        placement.planner.set_pixel(pixel);
        // A gesture's epoch notice marks its reports as the reader's, though the
        // host suppressed the live ones.
        let origin = if live || placement.planner.gesture() {
            Origin::User
        } else if placement.echo == Some(offset) {
            placement.echo = None;
            Origin::Placement
        } else if placement.directed {
            Origin::Directed
        } else {
            Origin::Layout
        };
        placement.nearest &= origin == Origin::Directed;
        placement.directed = false;
        placement.planner.report(Report {
            epoch: 0,
            offset,
            maximum,
            live,
            origin,
        });
        placement.planner.observed(offset)
    }

    /// Record a host's answer to a request, or with sequence 0 the input epoch
    /// a gesture began or ended in. Returns whether the outstanding request changed.
    pub fn acknowledge_list(&mut self, id: SlotId, ack: Ack) -> bool {
        let Some(placement) = self.placement_mut(id) else {
            return false;
        };
        let before = placement.planner.pending();
        // Only an answer core records sets the offset its echo will carry.
        if ack.sequence != 0 && placement.planner.accepts(&ack) {
            placement.echo = Some(ack.offset);
        }
        placement.planner.acknowledge(ack);
        placement.planner.pending() != before
    }
}
