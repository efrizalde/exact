//! The scroll offsets an authored test engine holds in place of a platform. No host
//! presents its scene, so the engine applies `scrollLeft` and `scrollTop` itself and
//! answers how far each scroller's content has travelled.
use super::*;
use exact_core::scene_delta::columns::Value as Column;
use exact_schema::PropId;

/// Each mounted scroller's last `scrollLeft` and `scrollTop` requests, as their bits. A
/// request is kept apart from the offset, so a scroll away from it stays until the
/// request itself changes.
pub(super) type Requests = BTreeMap<exact_core::SlotId, [Option<u64>; 2]>;

/// Whether a plan binds either offset. An engine for one that binds neither keeps no
/// requests and walks no scrollers.
pub(super) fn bound(plan: &Plan) -> bool {
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && [PropId::ScrollLeft as u16, PropId::ScrollTop as u16].contains(&b.id)
    })
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// End a recorded turn on the development state, and answer whether it keeps a detail
    /// for the turn. A clock step ends each of its turns here while it still holds the
    /// session, so a replay, which runs one turn at a time, ends them at the same places.
    pub(crate) fn dev_turn(
        inspect: &mut InspectionState,
        session: &mut Session<DATA, SELECT>,
        view: &mut PublicationState<SELECT>,
        admitted: &Admitted<DATA, SELECT>,
    ) -> bool {
        let Some(dev) = inspect.dev.as_mut() else {
            return false;
        };
        if let Some(held) = dev.scroll_requests.take() {
            let (requests, moved) = Self::settle_scrollers(held, session, view);
            dev.scroll_requests = Some(requests);
            if moved {
                Self::refresh_frames(session, view, inspect.dev.as_deref(), admitted);
            }
        }
        true
    }

    pub(crate) fn apply_authored_offsets(&mut self) {
        if let Some(session) = self.session.as_mut() {
            Self::dev_turn(&mut self.inspect, session, &mut self.view, &self.admitted);
        }
    }

    /// Give the session the frames `sync_geometry_frames` gives it, after an offset moved.
    /// A clock step reads its frames once before its first turn and a replay before each
    /// turn, so a later turn of the step would otherwise read a moved scroller's content
    /// where the step began.
    fn refresh_frames(
        session: &mut Session<DATA, SELECT>,
        view: &PublicationState<SELECT>,
        dev: Option<&DevState>,
        admitted: &Admitted<DATA, SELECT>,
    ) {
        if !session.needs_geometry(admitted.used()) {
            return;
        }
        let walked;
        let tables = match &view.last {
            Some(last) => &last.tables,
            None => match Self::walked(session, view, dev) {
                Ok(tables) => {
                    walked = tables;
                    &walked
                }
                Err(_) => return,
            },
        };
        Self::read_action_frames(session, &view.numbers, tables);
    }

    /// Move each scroller to a `scrollLeft` or `scrollTop` request that is new since it
    /// was last applied, and keep every offset inside its scroller's settled range, as a
    /// platform does when content shrinks. A scroller has one scrolling axis here, and
    /// only that axis's request moves it. A request that keeps its value moves nothing,
    /// no move reports a `scroll`, and a request is forgotten with its scroller.
    ///
    /// A scroller with no settled scroll bounds, such as one that is not displayed, keeps
    /// its offset and the request last applied to it, so its request is applied once it
    /// is laid out. A windowed list keeps the offset its window was measured at.
    fn settle_scrollers(
        held: Requests,
        session: &Session<DATA, SELECT>,
        view: &mut PublicationState<SELECT>,
    ) -> (Requests, bool) {
        let (core, reader) = (session.core(), session.reader());
        let (mut requests, mut moved) = (Requests::new(), false);
        for (row, _) in reader.preorder(&view.sites.roots).flatten() {
            let id = row.id;
            if !matches!(view.sites.site(core, id), Some((Kind::Scroll, _))) {
                continue;
            }
            let applied = held.get(&id).copied();
            let bounds = core
                .layout_extended(id)
                .and_then(|extended| extended.scroll());
            let Some(bounds) = bounds.filter(|_| session.observed_window_position(id).is_none())
            else {
                requests.extend(applied.map(|applied| (id, applied)));
                continue;
            };
            let carried = row.properties.carried();
            let request = |prop: PropId| match carried.as_ref()?.get(prop as u16)? {
                Column::Float(bits) => Some(*bits),
                _ => None,
            };
            let asked = [request(PropId::ScrollLeft), request(PropId::ScrollTop)];
            if asked != [None; 2] {
                requests.insert(id, asked);
            }
            let horizontal = core
                .computed_style(id)
                .is_some_and(|style| Self::horizontal_scroll(&style));
            let (axis, maximum) = match (horizontal, bounds.travel()) {
                (true, (across, _)) => (0, across),
                (false, (_, down)) => (1, down),
            };
            let offset = view.numbers.scroll_offset(id);
            let requested = asked[axis]
                .filter(|bits| applied.is_none_or(|applied| applied[axis] != Some(*bits)))
                .map(f64::from_bits)
                .filter(|request| request.is_finite());
            let next = requested.unwrap_or(offset).clamp(0., maximum);
            if next != offset {
                view.numbers.remember_offset(id, next);
                moved = true;
            }
        }
        (requests, moved)
    }

    /// How far each scrolled container's content has travelled across and down, by host
    /// node. An action's geometry read moves its frames by the same offsets
    /// (`sync_geometry_frames`).
    pub fn scroll_offsets(&self) -> Vec<(u32, [f64; 2])> {
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        let reader = session.reader();
        let scrolled = |node: u32| {
            let id = self.view.numbers.resolve(&reader, node)?;
            let travelled = Self::travel(session, &self.view.numbers, id);
            (travelled != [0.; 2]).then_some((node, travelled))
        };
        self.scrollable().into_iter().filter_map(scrolled).collect()
    }
}

#[cfg(test)]
#[path = "authored_scroll_tests.rs"]
mod tests;
