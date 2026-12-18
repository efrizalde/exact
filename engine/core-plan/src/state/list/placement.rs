//! A windowed list's scroll placement (LLP 1172.002.001): the planner's inputs
//! from each turn and host report, and the request the scene publishes.
use super::*;
use exact_scroll_placement::{
    Ack, Geometry, Origin, Planner, Policy, Report, Request, Start, Turn,
};

/// Whether this build's host applies placement requests. AppKit keeps its own
/// placement bridge, and Android and the web do not consume the table.
pub const PLACES: bool =
    !cfg!(exact_host_appkit) && !cfg!(exact_android_canvas) && !cfg!(target_family = "wasm");

/// Points per physical pixel when the host does not say: a 2x display.
pub const PIXEL: f64 = 0.5;

#[derive(Clone)]
pub(super) struct Placement {
    pub(super) planner: Planner,
    /// The request the last projection carried.
    published: Option<Request>,
    /// A reveal ran since the planner's last turn.
    pub(super) revealed: bool,
    /// A reveal ran since the last host report. AppKit tracks only nearest alignment.
    directed: bool,
    /// An element reveal may leave a prepared window ahead of the clip.
    resume_at_clip: bool,
    /// The offset an acknowledgement observed: its echo starts nothing.
    echo: Option<f64>,
}

impl Placement {
    pub(super) fn new(options: &Options) -> Self {
        let start = if options.start_end {
            Start::End
        } else {
            Start::Start
        };
        Self {
            planner: Planner::new(
                Policy {
                    start,
                    follow_end: options.follow_end,
                },
                PIXEL,
            ),
            published: None,
            revealed: false,
            directed: false,
            resume_at_clip: false,
            echo: None,
        }
    }

    pub(super) fn reveal(&mut self, nearest: bool) {
        self.revealed = true;
        self.directed = !cfg!(exact_host_appkit) || nearest;
    }

    pub(super) fn take_mac_reveal(&mut self) -> bool {
        cfg!(exact_host_appkit) && core::mem::take(&mut self.directed)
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
    /// The host offset at which to settle the list's window before publication:
    /// its end, while the planner holds the end and the window there is unsettled.
    pub fn list_end_pending(&self, id: SlotId) -> Option<f64> {
        if const { !PLACES } {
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
        let index = list.index.borrow();
        let end = index.max_offset(height);
        let settled = list.port.is_some() && list.offset == end && end_measured(&index, height);
        (!settled).then(|| (end + index.leading()).max(0.))
    }

    /// A visible element can leave the clip still. Retire passive placement
    /// now, even when the command is the only change in this turn.
    pub fn reveal_list_ancestors(&mut self, mut target: SlotId, pixel: f64) {
        while let Some(id) = self.core.layout_output(target).and_then(|row| row.parent) {
            if let Some((list, _)) = self.window_mut(id) {
                let placement = &mut list.placement;
                placement.resume_at_clip |= placement.planner.gesture_epoch().is_some();
                placement.reveal(false);
                self.place_list(id, pixel);
            }
            target = id;
        }
    }

    /// Run the list's planner over this turn's geometry and the reading row's
    /// displacement since its last turn.
    pub fn place_list(&mut self, id: SlotId, pixel: f64) {
        if const { !PLACES } {
            return;
        }
        let Some(port) = self.core.scroll_port(id) else {
            return;
        };
        let height = f64::from(port.height);
        let Some((list, _)) = self.window_mut(id) else {
            return;
        };
        let geometry = {
            let index = list.index.borrow();
            Geometry {
                count: list.len(),
                extent: index.scroll_extent() + index.leading(),
                viewport: height,
                insets: [index.leading(), index.trailing()],
                end_measured: list.port.is_some() && end_measured(&index, height),
            }
        };
        let displacement = core::mem::take(&mut list.displacement);
        let reveal = core::mem::take(&mut list.placement.revealed);
        list.placement.planner.set_pixel(pixel);
        list.placement.planner.turn(Turn {
            geometry,
            displacement,
            reveal,
        });
    }

    /// Whether any list's request differs from the one the last projection carried.
    pub fn placements_moved(&self) -> bool {
        if const { !PLACES || SELECT & crate::WINDOWS == 0 } {
            return false;
        }
        self.virtualized_list_slots().into_iter().any(|id| {
            self.list(id)
                .is_some_and(|list| list.placement.planner.pending() != list.placement.published)
        })
    }

    /// Whether any list's request differs from the one the last projection
    /// carried. Each is marked as carried: the next projection reads it.
    pub fn take_moved_placements(&mut self) -> bool {
        if const { !PLACES || SELECT & crate::WINDOWS == 0 } {
            return false;
        }
        let mut moved = false;
        for id in self.virtualized_list_slots() {
            if let Some((list, _)) = self.window_mut(id) {
                let pending = list.placement.planner.pending();
                moved |= pending != list.placement.published;
                list.placement.published = pending;
            }
        }
        moved
    }

    pub fn list_request(&self, id: SlotId) -> Option<Request> {
        self.window_reader()?.request(id)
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
        if const { !PLACES } {
            return offset;
        }
        let Some((list, _)) = self.window_mut(id) else {
            return offset;
        };
        let placement = &mut list.placement;
        placement.planner.set_pixel(pixel);
        // A gesture's epoch notice marks its reports as the reader's, though the
        // host suppressed the live ones.
        let origin = if live || placement.planner.gesture_epoch().is_some() {
            Origin::User
        } else if placement.echo == Some(offset) {
            placement.echo = None;
            Origin::Placement
        } else if placement.directed {
            Origin::Directed
        } else {
            Origin::Layout
        };
        placement.directed = false;
        placement.resume_at_clip = false;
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
    /// a gesture began or ended in. Return whether the request changed and
    /// the window offset to prepare when the reveal left the clip still.
    pub fn acknowledge_list(&mut self, id: SlotId, ack: Ack) -> (bool, Option<f64>) {
        if const { !PLACES } {
            return (false, None);
        }
        let Some((list, _)) = self.window_mut(id) else {
            return (false, None);
        };
        let placement = &mut list.placement;
        let before = placement.planner.pending();
        if !placement.planner.accepts(&ack) {
            return (false, None);
        }
        let resume = (ack.sequence == 0
            && placement.planner.gesture_epoch() == Some(ack.epoch)
            && core::mem::take(&mut placement.resume_at_clip))
        .then(|| placement.planner.observed(ack.offset));
        if ack.sequence != 0 {
            placement.echo = Some(ack.offset);
        }
        placement.planner.acknowledge(ack);
        (placement.planner.pending() != before, resume)
    }
}
