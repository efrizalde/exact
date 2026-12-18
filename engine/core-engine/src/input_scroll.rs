//! Scroll and observation handling for `CoreEngine` (split from `input.rs` to stay under the
//! 1,500-line source cap).
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

enum WindowTarget {
    Prepare,
    /// The end, measured before publication without consuming an edge report.
    #[cfg_attr(not(exact_native), allow(dead_code))]
    PrepareEnd,
    Anchor,
    End,
    NativeClip,
}

#[derive(Clone, Copy)]
struct ScrollOutcome {
    position: ScrollPosition,
    #[cfg(not(exact_native))]
    prior_action: bool,
    #[cfg(not(exact_native))]
    scrollend_generation: Option<u32>,
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Settle an initial or resized virtualized viewport on its engine owner,
    /// before freezing the revision. No additional host input or action fires.
    pub fn prepare_list_viewports(&mut self) -> Result<(), Verdict> {
        if const { SELECT & exact_core_plan::WINDOWS == 0 } {
            return Ok(());
        }
        let Some(session) = self.session.as_ref() else {
            return Ok(());
        };
        if !self.view.status.has_scene(session.core()) {
            return Ok(());
        }
        for id in session.virtualized_list_slots() {
            let Some(offset) = self
                .session
                .as_ref()
                .and_then(|s| s.unmeasured_window_offset(id))
            else {
                continue;
            };
            self.scroll_window(id, WindowTarget::Prepare, offset, &mut Vec::new())?;
        }
        Ok(())
    }

    /// Publish the logical count, keyed displacement and end policy from the same list.
    pub fn list_placement(&self, node: u32) -> Option<exact_core_plan::ListPlacement> {
        if const { SELECT & exact_core_plan::WINDOWS == 0 } {
            return None;
        }
        let session = self.session.as_ref()?;
        let id = self.view.numbers.resolve(&session.reader(), node)?;
        session.list_placement(id)
    }

    /// Mark whether subsequent scroll reports come from active user interaction.
    pub fn set_scroll_interactive(&mut self, _active: bool) {
        #[cfg(exact_native)]
        {
            self.view.scroll_live = _active;
        }
    }

    /// Settle each list the planner holds at its end, then run every planner
    /// before publication (LLP 1172.002.001). Returns whether a request moved
    /// since the last projection, which then projects every node again.
    #[cfg(exact_native)]
    pub(crate) fn place_lists(&mut self) -> bool {
        if const { !exact_core_plan::PLACES || SELECT & exact_core_plan::WINDOWS == 0 } {
            return false;
        }
        let (Some(session), Some(pixel)) = (self.session.as_ref(), self.view.places_lists) else {
            return false;
        };
        for id in session.virtualized_list_slots() {
            if let Some(end) = self.session.as_ref().and_then(|s| s.list_end_pending(id)) {
                // A refusal is recorded; the planner then waits for a measured end.
                let _ = self.scroll_window(id, WindowTarget::PrepareEnd, end, &mut Vec::new());
            }
            if let Some(session) = self.session.as_mut() {
                session.place_list(id, pixel);
            }
        }
        self.session
            .as_mut()
            .is_some_and(|session| session.take_moved_placements())
    }

    /// Apply placement requests to the session's windowed lists: the host consumes
    /// them (LLP 1172.002.001), and `pixel` is its points per physical pixel, or
    /// zero when unknown. A host that does not leaves every list as it reports.
    #[cfg(exact_native)]
    pub fn set_list_placement(&mut self, on: bool, pixel: f64) {
        let pixel = if pixel.is_finite() && pixel > 0. {
            pixel
        } else {
            exact_core_plan::PLACEMENT_PIXEL
        };
        self.view.places_lists = on.then_some(pixel);
    }

    /// A host report of a list's position, in core's frame: the host has not yet
    /// applied every displacement core published.
    #[cfg(exact_native)]
    fn report_list(&mut self, node: u32, offset: f64, maximum: Option<f64>) -> f64 {
        if const { !exact_core_plan::PLACES || SELECT & exact_core_plan::WINDOWS == 0 } {
            return offset;
        }
        let live = self.view.scroll_live;
        if let (Some(pixel), Some(maximum), Some(session)) =
            (self.view.places_lists, maximum, self.session.as_mut())
        {
            if let Some(id) = self.view.numbers.resolve(&session.reader(), node) {
                return session.report_list(id, offset, maximum, live, pixel);
            }
        }
        offset
    }

    /// A host's answer to a list's placement request, as
    /// `sequence epoch run applied offset cancelled` (LLP 1172.002.001 D2).
    #[cfg(exact_native)]
    fn placed(&mut self, record: Observation, text: &str) -> Verdict {
        if const { !exact_core_plan::PLACES || SELECT & exact_core_plan::WINDOWS == 0 } {
            return Verdict::Dropped;
        }
        if self.view.places_lists.is_none() {
            return Verdict::Dropped;
        }
        let mut fields = text.split(' ');
        let mut next = || {
            fields
                .next()
                .and_then(|f| f.parse::<f64>().ok())
                .filter(|f| f.is_finite())
        };
        let (Some(sequence), Some(epoch), Some(run), Some(applied), Some(offset), Some(cancelled)) =
            (next(), next(), next(), next(), next(), next())
        else {
            return Verdict::Dropped;
        };
        let whole = |n: f64| (0. ..=f64::from(u32::MAX)).contains(&n) && f64::from(n as u32) == n;
        if !whole(sequence) || !whole(epoch) || !whole(run) || !matches!(cancelled, 0. | 1.) {
            return Verdict::Dropped;
        }
        let ack = exact_core_plan::PlacementAck {
            sequence: sequence as u32,
            epoch: epoch as u32,
            run: run as u32,
            applied,
            offset,
            cancelled: cancelled == 1.,
        };
        let Some(session) = self.session.as_mut() else {
            return Verdict::Ended;
        };
        let Some(id) =
            session.shown_target(&self.view.numbers, record.node, record.node_generation)
        else {
            return Verdict::Dropped;
        };
        let ack = ack.restore_scene_total(session.list_request(id));
        let (changed, resume) = session.acknowledge_list(id, ack);
        if changed || resume.is_some() {
            self.view.status.changed(false);
        }
        if let Some(offset) = resume {
            if let Err(verdict) =
                self.scroll_window(id, WindowTarget::Prepare, offset, &mut Vec::new())
            {
                return verdict;
            }
        }
        Verdict::Accepted
    }

    /// The axis of a scalar host observation (LLP 1172.002 E7). A measured
    /// list reports its vertical window even when a row overflows sideways.
    pub fn reports_scroll_x(&self, node: u32) -> bool {
        let listener = || {
            let session = self.session.as_ref()?;
            let id = self.view.numbers.resolve(&session.reader(), node)?;
            session.handler(id, exact_plan::EventKind::Scroll)?;
            if SELECT & exact_core_plan::WINDOWS != 0 && session.window_position(id).is_some() {
                return None;
            }
            session.core().computed_style(id)
        };
        SELECT & exact_core_plan::SCROLL_ACTIONS != 0
            && listener().is_some_and(|s| s.horizontal_scroll())
    }

    pub(crate) fn scroll_event(
        &mut self,
        node: u32,
        motion: ScrollMotion,
        writes: &mut Vec<Write>,
    ) -> Result<Option<ScrollPosition>, Verdict> {
        #[cfg(not(exact_native))]
        let writes_before = writes.len();
        let Some(outcome) = self.scroll(node, motion, None, writes)? else {
            return Ok(None);
        };
        #[cfg(not(exact_native))]
        if const { SELECT & exact_core_plan::SCROLL_ACTIONS != 0 } {
            if let Some(generation) = outcome.scrollend_generation {
                let kind = exact_plan::EventKind::Scrollend;
                let target = self
                    .session
                    .as_ref()
                    .and_then(|session| {
                        let id = session.shown_target(&self.view.numbers, node, generation)?;
                        let reader = session.reader();
                        if self.view.slot_inert(&reader, id) {
                            return None;
                        }
                        session.handler(id, kind).map(|_| id)
                    })
                    .filter(|&id| !self.covers(id, node));
                if let Some(id) = target {
                    let refused_before = self.log.refused.len();
                    let verdict = self.deliver_action(id, kind, None, writes);
                    if verdict != Verdict::Accepted {
                        // A prior `scroll` or list edge handler already committed in this turn, so
                        // a refused `scrollend` must not downgrade the turn verdict and drop the
                        // committed writes from checkpoint replay.
                        if outcome.prior_action || writes.len() > writes_before {
                            self.log.refused.truncate(refused_before);
                        } else {
                            return Err(verdict);
                        }
                    }
                }
            }
        }
        Ok(Some(outcome.position))
    }

    fn scroll(
        &mut self,
        node: u32,
        motion: ScrollMotion,
        native_range: Option<(f64, bool)>,
        writes: &mut Vec<Write>,
    ) -> Result<Option<ScrollOutcome>, Verdict> {
        let session = self.session.as_ref().ok_or(Verdict::Ended)?;
        let native_maximum = native_range.map(|(maximum, _)| maximum);
        let reader = session.reader();
        let id = self
            .view
            .numbers
            .resolve(&reader, node)
            .ok_or(Verdict::AppRefused)?;
        if !matches!(
            self.view.sites.site(session.core(), id),
            Some((Kind::Scroll, _))
        ) {
            return Err(Verdict::AppRefused);
        }
        if self.covers(id, node) {
            return Err(Verdict::Dropped);
        }
        #[cfg(exact_native)]
        if !self.view.covered_headers.is_empty() {
            let mut leaving = Vec::new();
            let mut cur = Some(id);
            while let Some(slot) = cur {
                if self.view.covered_headers.contains(&slot) {
                    leaving.push(slot);
                }
                cur = reader
                    .get(slot)
                    .and_then(|n| n.layout)
                    .and_then(|l| l.parent);
            }
            if !leaving.is_empty() {
                for &slot in &leaving {
                    self.view.covered_headers.remove(&slot);
                }
                if let Some(session) = self.session.as_mut() {
                    let _ = session.set_covered_headers(&leaving, &[]);
                }
            }
        }
        let session = self.session.as_ref().ok_or(Verdict::Ended)?;
        #[cfg(not(exact_native))]
        // Handlers are site-static per mounted generation, so skip reader lookups without scrollend.
        let scrollend_generation = if const { SELECT & exact_core_plan::SCROLL_ACTIONS != 0 }
            && session
                .handler(id, exact_plan::EventKind::Scrollend)
                .is_some()
        {
            let style_reader = session.style_reader();
            let row = style_reader.reader().get(id).ok_or(Verdict::AppRefused)?;
            Some(if const { SELECT & exact_core_plan::WINDOWS != 0 } {
                style_reader
                    .list_generation(id)
                    .unwrap_or(row.mount_generation)
            } else {
                row.mount_generation
            })
        } else {
            None
        };
        #[cfg(test)]
        if self.tests.seed == Seed::ChildWalk {
            let _ = self.texts(node);
        }
        let apply = |old, max| match motion {
            ScrollMotion::Start => 0.,
            ScrollMotion::End => max,
            ScrollMotion::By(by) => old + by,
            ScrollMotion::Offset(at) => at,
        };
        if const { SELECT & exact_core_plan::WINDOWS != 0 } {
            let remeasures = session.window_remeasures(id);
            if let Some((offset, maximum)) = session.observed_window_position(id) {
                let mut at: f64 = apply(offset, maximum);
                if !at.is_finite() {
                    return Err(Verdict::AppRefused);
                }
                // A window with no scroll listeners may be reporting a prefetch hint.
                let native = native_maximum
                    .filter(|_| {
                        use exact_plan::EventKind::{Scroll, Scrollend};
                        (const { SELECT & exact_core_plan::SCROLL_ACTIONS != 0 })
                            && (session.handler(id, Scroll).is_some()
                                || session.handler(id, Scrollend).is_some())
                    })
                    .map(|maximum| ScrollPosition {
                        offset: at.clamp(0., maximum),
                        maximum,
                    });
                if let Some(position) = native {
                    at = position.offset;
                }
                let reaches = at > maximum && !matches!(motion, ScrollMotion::End);
                // AppKit owns the clip while a gesture runs. A settled jump to
                // the end can instead follow the final measurement, provided
                // the landing cannot request another page.
                let target = match native_range {
                    Some((limit, completed)) if cfg!(exact_host_appkit) => {
                        if completed
                            && limit > 0.
                            && at == limit
                            && session
                                .handler(id, exact_plan::EventKind::Reachend)
                                .is_none()
                            && session
                                .handler(id, exact_plan::EventKind::Reachstart)
                                .is_none()
                        {
                            WindowTarget::End
                        } else {
                            WindowTarget::NativeClip
                        }
                    }
                    _ if matches!(motion, ScrollMotion::End) => WindowTarget::End,
                    _ => WindowTarget::Anchor,
                };
                let placement = native.and_then(|_| session.list_placement(id));
                let mut maximum = maximum;
                if remeasures && reaches {
                    // Measure the current rows before clamping a jump to a stale extent.
                    let (window, _) = session.window_position(id).ok_or(Verdict::AppRefused)?;
                    self.scroll_window(id, WindowTarget::Anchor, window, writes)?;
                    let session = self.session.as_ref().ok_or(Verdict::Ended)?;
                    let (offset, measured) = session
                        .observed_window_position(id)
                        .ok_or(Verdict::AppRefused)?;
                    maximum = measured;
                    at = native.map_or_else(|| apply(offset, maximum), |p| p.offset);
                    if !at.is_finite() {
                        return Err(Verdict::AppRefused);
                    }
                }
                let position = self.scroll_window(id, target, at.clamp(0., maximum), writes)?;
                #[cfg(not(exact_native))]
                let (mut moved, mut prior_action) = (false, false);
                if let Some(current) = position {
                    // The index settles a window of real rows. The host can travel
                    // farther when it reserves space below the last one.
                    let shown = native.unwrap_or(current);
                    // A reach action can move the reading row before the scroll
                    // listener runs. Preserve the host's extra trailing travel.
                    let shown = match placement.and_then(|before| {
                        let after = self.session.as_ref()?.list_placement(id)?;
                        (after.shift != before.shift).then_some(after.shift - before.shift)
                    }) {
                        Some(shift) => {
                            let maximum = (shown.maximum + current.maximum - maximum).max(0.);
                            ScrollPosition {
                                offset: (shown.offset + shift).clamp(0., maximum),
                                maximum,
                            }
                        }
                        None => shown,
                    };
                    if shown.offset != current.offset {
                        self.session
                            .as_mut()
                            .unwrap()
                            .observe_native_offset(id, shown.offset);
                        self.view.forget_frames();
                    }
                    let dispatched = self.scroll_action(id, offset, shown, false, writes)?;
                    #[cfg(not(exact_native))]
                    {
                        moved = shown.offset != offset;
                        prior_action = dispatched;
                    }
                    #[cfg(exact_native)]
                    let _ = dispatched;
                }
                return Ok(position.map(|position| ScrollOutcome {
                    position,
                    #[cfg(not(exact_native))]
                    prior_action,
                    #[cfg(not(exact_native))]
                    scrollend_generation: scrollend_generation.filter(|_| moved),
                }));
            }
        }
        let core = session.core();
        let layout = core.layout_output(id).ok_or(Verdict::AppRefused)?;
        let extended = core.layout_extended(id);
        let port = layout.scroll_port(extended);
        let style = core.computed_style(id).ok_or(Verdict::AppRefused)?;
        let horizontal = style.horizontal_scroll();
        // A host reports its adjusted range. For a command or an offset alone,
        // use the reachable overflow and end padding in the published document.
        let maximum = if let Some(maximum) = native_maximum {
            maximum
        } else if extended.and_then(|e| e.scroll()).is_some() {
            if horizontal {
                port.horizontal_maximum
            } else {
                port.maximum
            }
        } else {
            let (origin, client, side) = if horizontal {
                (port.left, port.width, 1)
            } else {
                (port.top, port.height, 2)
            };
            let padding = match style.padding[side] {
                exact_core::style_ir::StyleValue::Length(units) => f64::from(units) / 64.,
                _ => 0.,
            };
            let order = session.reader().child_order(id);
            let mut extent = 0.0_f64;
            for child in (0..order.len()).filter_map(|i| core.layout_output(order.get(i)?)) {
                let r = child.rect;
                let edge = if horizontal {
                    r.x + r.width
                } else {
                    r.y + r.height
                };
                extent = extent.max(f64::from(edge) / 64. - f64::from(origin));
            }
            (extent + padding - f64::from(client)).max(0.)
        };
        drop(style);
        let previous = self.view.numbers.reported_scroll_offset(id);
        let next = apply(previous.max(0.), maximum);
        if !next.is_finite() {
            return Err(Verdict::AppRefused);
        }
        let offset = next.clamp(0.0, maximum);
        let reported = if const { SELECT & exact_core_plan::SCROLL_ACTIONS != 0 }
            && native_maximum.is_some()
            && !horizontal
            && next < 0.
            && session.handler(id, exact_plan::EventKind::Scroll).is_some()
        {
            next
        } else {
            offset
        };
        self.view.numbers.remember_offset(id, reported);
        if previous != reported {
            self.view.forget_frames();
        }
        let observed = ScrollPosition {
            offset: reported,
            maximum,
        };
        let prior_action = self.scroll_action(id, previous, observed, horizontal, writes)?;
        #[cfg(exact_native)]
        let _ = prior_action;
        Ok(Some(ScrollOutcome {
            position: ScrollPosition { offset, maximum },
            #[cfg(not(exact_native))]
            prior_action,
            #[cfg(not(exact_native))]
            scrollend_generation: scrollend_generation.filter(|_| previous.max(0.) != offset),
        }))
    }

    fn scroll_action(
        &mut self,
        id: exact_core::SlotId,
        previous: f64,
        position: ScrollPosition,
        horizontal: bool,
        writes: &mut Vec<Write>,
    ) -> Result<bool, Verdict> {
        if const { SELECT & exact_core_plan::SCROLL_ACTIONS == 0 } || previous == position.offset {
            return Ok(false);
        }
        let session = self.session.as_ref().ok_or(Verdict::Ended)?;
        let kind = exact_plan::EventKind::Scroll;
        let Some(handler) = session.handler_row(id, kind) else {
            return Ok(false);
        };
        let (left, top) = if horizontal {
            (position.offset, 0.)
        } else {
            (0., position.offset)
        };
        let (x, y) = (Value::Number(left), Value::Number(top));
        // Contract accepts the two offsets and an optional trailing ScrollEvent.
        let params = self.plan.action(handler.action).params.len;
        let record = if params.checked_sub(handler.args.len) == Some(3) {
            let port = session.core().scroll_port(id).ok_or(Verdict::Dropped)?;
            let (w, h) = (f64::from(port.width), f64::from(port.height));
            let (key, within) = session
                .first_visible_row(id, top, h)
                .unwrap_or((Value::NONE, 0.));
            Some(Value::record(alloc::vec![
                Value::Number(left),
                Value::Number(top),
                Value::Number(if horizontal { w + position.maximum } else { w }),
                Value::Number(if horizontal { h } else { h + position.maximum }),
                Value::Number(w),
                Value::Number(h),
                key,
                Value::Number(within),
            ]))
        } else {
            None
        };
        let verdict = match record {
            Some(record) => self.deliver_action_args(id, kind, &[x, y, record], writes),
            None => self.deliver_action_args(id, kind, &[x, y], writes),
        };
        match verdict {
            Verdict::Accepted => Ok(true),
            other => Err(other),
        }
    }

    #[inline(never)]
    fn scroll_window(
        &mut self,
        id: exact_core::SlotId,
        mut target: WindowTarget,
        mut offset: f64,
        writes: &mut Vec<Write>,
    ) -> Result<Option<ScrollPosition>, Verdict> {
        let first_write = writes.len();
        let mut initial = None;
        for _ in 0..10_000 {
            let frame = self
                .session
                .as_mut()
                .unwrap()
                .measure_window(
                    id,
                    offset,
                    !matches!(target, WindowTarget::Prepare | WindowTarget::PrepareEnd),
                )
                .map_err(|error| {
                    use exact_core::{CoreFault, CoreVerdict, RefusalCause};
                    use exact_core_plan::ActionError;
                    let reason = match error {
                        ActionError::Core(
                            CoreVerdict::Refused(RefusalCause::Fault(f))
                            | CoreVerdict::InvalidPlan(f),
                        ) => refusal::Reason::Named(match f {
                            CoreFault::IntegerOverflow => "list.extent-range",
                            CoreFault::LayoutRefused(k) => k.key(),
                            _ => "list.window-layout",
                        }),
                        ActionError::Core(_) => refusal::Reason::Named("list.window-layout"),
                        _ => refusal::Reason::delivery(None, error).0,
                    };
                    self.log.refused.push((self.recorded(), reason));
                    Verdict::CommitRefused
                })?;
            // A window can move within the mounted rows without a scene edit.
            self.view.forget_frames();
            self.view
                .status
                .scrolled(self.session.as_ref().unwrap().core());
            let reached_kind = if frame.reached_start {
                Some(exact_plan::EventKind::Reachstart)
            } else if frame.reached {
                Some(exact_plan::EventKind::Reachend)
            } else {
                None
            };
            if let Some(kind) = reached_kind {
                if matches!(target, WindowTarget::NativeClip) {
                    target = WindowTarget::Anchor;
                }
                let repeated = initial.is_some();
                let before = initial.get_or_insert_with(|| {
                    let session = self.session.as_ref().unwrap();
                    let action = session.handler(id, kind).expect("edge receiver");
                    self.plan
                        .action(action)
                        .writes
                        .iter()
                        .filter_map(|row| {
                            let slot = self.plan.write(row).slot;
                            Some((slot, session.slot(slot)?.clone()))
                        })
                        .collect::<alloc::collections::BTreeMap<_, _>>()
                });
                let verdict = self.deliver_action(id, kind, None, writes);
                if repeated {
                    writes.truncate(first_write);
                    let session = self.session.as_ref().unwrap();
                    for (&slot, old) in before.iter() {
                        let current = session.slot(slot).expect("live root slot");
                        if old != current {
                            let after = journal::write(&self.plan, slot, current);
                            if after.value != journal::write(&self.plan, slot, old).value {
                                writes.push(after);
                            }
                        }
                    }
                }
                if verdict != Verdict::Accepted {
                    let session = self.session.as_mut().unwrap();
                    if kind == exact_plan::EventKind::Reachstart {
                        session.rearm_window_start(id);
                    } else {
                        session.rearm_window_end(id);
                    }
                    return Err(verdict);
                }
            }
            let Some((corrected, maximum)) = self.session.as_ref().unwrap().window_position(id)
            else {
                return Ok(None);
            };
            let next = match target {
                WindowTarget::End | WindowTarget::PrepareEnd => maximum,
                // Once measured, accept the anchor's subpixel end adjustment.
                WindowTarget::NativeClip if !frame.measured => offset.min(maximum),
                WindowTarget::Prepare | WindowTarget::NativeClip | WindowTarget::Anchor => {
                    corrected.clamp(0., maximum)
                }
            };
            if reached_kind.is_none()
                && frame.measured
                && next == frame.offset
                && maximum == frame.maximum
            {
                return Ok(Some(ScrollPosition {
                    offset: next,
                    maximum,
                }));
            }
            offset = next;
        }
        self.log.refused.push((
            self.recorded(),
            refusal::Reason::Named("list.window-settlement"),
        ));
        Err(Verdict::AppRefused)
    }

    // Both the image companion and the normal scene validate the displayed target
    // before arriving here. The final scroll action can itself retire that target.
    pub(crate) fn report_scroll(
        &mut self,
        record: Observation,
        text: &str,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let finite = |s: &str| s.parse::<f64>().ok().filter(|x| x.is_finite());
        let (offset, maximum) = match text.split_once('/') {
            Some((value, range)) => {
                let Some(maximum) = finite(range).filter(|m| *m >= 0.) else {
                    return Verdict::Dropped;
                };
                (value, Some(maximum))
            }
            None => (text, None),
        };
        let Some(offset) = finite(offset) else {
            return Verdict::Dropped;
        };
        let completed = record.phase == exact_scene::Phase::Completed as u32;
        #[cfg(exact_native)]
        let offset = self.report_list(record.node, offset, maximum);
        let range = maximum.map(|limit| (limit, completed));
        match self.scroll(record.node, ScrollMotion::Offset(offset), range, writes) {
            Ok(Some(_)) => {}
            Ok(None) => return Verdict::Accepted,
            Err(Verdict::CommitRefused) => return Verdict::CommitRefused,
            Err(_) => return Verdict::Dropped,
        }
        if const { SELECT & exact_core_plan::SCROLL_ACTIONS != 0 } {
            if completed {
                let kind = exact_plan::EventKind::Scrollend;
                let target = self.session.as_ref().and_then(|session| {
                    let id = session.shown_target(
                        &self.view.numbers,
                        record.node,
                        record.node_generation,
                    )?;
                    session.handler(id, kind).map(|_| id)
                });
                if let Some(id) = target {
                    return self.deliver_action(id, kind, None, writes);
                }
            }
        }
        Verdict::Accepted
    }

    pub(super) fn observed(
        &mut self,
        record: Observation,
        value: &[u8],
        writes: &mut Vec<Write>,
    ) -> Verdict {
        use exact_scene::{Observed, Phase};
        let is_scroll = Observed::of(record.kind) == Some(Observed::Scroll);
        // A placement answer can follow the publication the host still shows.
        #[cfg(exact_native)]
        let is_scroll = is_scroll
            || (SELECT & exact_core_plan::WINDOWS != 0
                && Observed::of(record.kind) == Some(Observed::Placement));
        let shown = {
            let scene = self.view.scene.snapshot();
            // While the worker prepares a new publication the host can still
            // scroll the acknowledged one. Earlier revisions have been retired.
            let rev_ok = record.revision == scene.header.revision
                || (is_scroll
                    && record.revision != 0
                    && record.revision == self.view.status.acknowledged_revision());
            rev_ok
                && scene
                    .item(record.node)
                    .is_some_and(|item| item.node.generation == record.node_generation)
        };
        if !shown || self.view.status.recovering() {
            return Verdict::Dropped;
        }
        let Ok(text) = exact_engine_api::observation_text(record, value) else {
            return Verdict::Dropped;
        };
        match (Observed::of(record.kind), Phase::of(record.phase)) {
            #[cfg(exact_native)]
            (Some(Observed::Composition | Observed::Value), Some(phase))
                if self.receiver.captured || self.view.sites.field_policy =>
            {
                self.field_observation(record, phase, text, value, writes)
            }
            (Some(Observed::Composition | Observed::Value), Some(phase)) => {
                if !self
                    .view
                    .scene
                    .snapshot()
                    .item(record.node)
                    .is_some_and(|item| item.node.flags & exact_scene::flag::EDITABLE != 0)
                {
                    return Verdict::Dropped;
                }
                if (Observed::of(record.kind) == Some(Observed::Composition)
                    && matches!(phase, Phase::Began | Phase::Changed))
                    || phase == Phase::Cancelled
                {
                    Verdict::Accepted
                } else {
                    self.dispatch(
                        &mut Event::Text {
                            node: record.node,
                            text: text.into(),
                        },
                        writes,
                    )
                }
            }
            (Some(Observed::Focus), Some(_))
            | (Some(Observed::Navigation | Observed::Scroll), Some(Phase::Cancelled)) => {
                Verdict::Accepted
            }
            (Some(Observed::Navigation), Some(Phase::Completed)) if self.plan.router.is_some() => {
                self.back(writes)
            }
            (Some(Observed::Navigation), Some(_)) => Verdict::Accepted,
            (Some(Observed::Scroll), Some(_)) => self.report_scroll(record, text, writes),
            #[cfg(exact_native)]
            (Some(Observed::Placement), Some(_)) if SELECT & exact_core_plan::WINDOWS != 0 => {
                self.placed(record, text)
            }
            _ => Verdict::Dropped,
        }
    }
}

/// A list's outstanding placement request as its scene row (LLP 1172.002.001).
#[cfg(exact_native)]
pub(crate) fn placement_row<const SELECT: u32>(
    sides: &mut exact_scene::Sides,
    node: u32,
    kind: Kind,
    core: &exact_core_plan::paint::Reader<'_>,
    id: exact_core::SlotId,
) {
    if const { !exact_core_plan::PLACES || SELECT & exact_core_plan::WINDOWS == 0 } {
        return;
    }
    let Some(request) = (kind == Kind::Scroll)
        .then(|| core.list_request(id))
        .flatten()
    else {
        return;
    };
    let (kind, run, total) = match request.payload {
        exact_core_plan::PlacementPayload::End => (0, 0, 0.),
        exact_core_plan::PlacementPayload::Delta { run, total } => (1, run, total as f32),
    };
    crate::publication::side(
        sides,
        exact_scene::ScrollPlacement::new(
            node,
            request.sequence,
            request.input_epoch,
            kind,
            run,
            total,
        ),
    );
}

#[cfg(all(test, exact_native))]
#[path = "scroll_input_tests.rs"]
mod tests;
