//! AppKit wheel and swipe samples in Contract field order.
use super::back_guard::BackGuard;
use crate::{CoreEngine, DataPath};
use exact_core::scene_delta::{columns, ReaderProjection};
use exact_engine_api::{Verdict, Write};
use exact_plan::{EventKind, Value};
use exact_scene::wheel_payload::{HistorySwipePayload, WheelPayload};
use exact_scene::{NativeEvent, Target};

const BACK: u32 = 1;
const FORWARD: u32 = 2;

pub(super) fn parse(kind: NativeEvent, value: &str) -> Option<(EventKind, Vec<Value>)> {
    let (event, record) = match kind {
        NativeEvent::Wheel => {
            let w = WheelPayload::parse(value)?;
            let mut fields: Vec<Value> = [w.x, w.y, w.dx, w.dy, w.mode.into()]
                .into_iter()
                .map(Value::Number)
                .collect();
            fields.extend((0..4).map(|b| Value::Bool(w.flags & (1 << b) != 0)));
            fields.extend([Value::str(w.phase), Value::Bool(w.momentum)]);
            (EventKind::Wheel, fields)
        }
        NativeEvent::HistorySwipe => {
            let s = HistorySwipePayload::parse(value)?;
            let mut fields = vec![Value::str(s.phase), Value::str(s.direction)];
            fields.extend([s.amount, s.x, s.y].into_iter().map(Value::Number));
            (EventKind::Historyswipe, fields)
        }
        _ => return None,
    };
    Some((event, vec![Value::record(record)]))
}

/// Only Core sees every committed stack change. The last location ahead
/// is the next Forward destination, including after a multi-visit pop.
pub(crate) struct History {
    stack: Vec<(u64, String)>,
    ahead: Vec<String>,
    active: Option<(Target, u32)>,
}

impl History {
    pub(crate) fn new(router: &exact_route::Router) -> Self {
        Self {
            stack: exact_route::stack(router)
                .iter()
                .map(|e| (e.id, e.location()))
                .collect(),
            ahead: Vec::new(),
            active: None,
        }
    }

    pub(crate) fn follow(&mut self, mut before: Self) {
        if self
            .stack
            .iter()
            .zip(&before.stack)
            .any(|(a, b)| a.0 != b.0)
        {
            return;
        }
        let n = self.stack.len();
        if n == before.stack.len() {
            self.active = before.active;
        } else if n < before.stack.len() {
            before
                .ahead
                .extend(before.stack.drain(n..).rev().map(|(_, url)| url));
        } else if n == before.stack.len() + 1
            && before.ahead.last() == self.stack.last().map(|e| &e.1)
        {
            before.ahead.pop();
        } else {
            return;
        }
        self.ahead = before.ahead;
    }

    fn allowed(reader: &ReaderProjection, id: exact_core::SlotId) -> u32 {
        let Some(root) = reader.get(id) else { return 0 };
        let columns = root.properties.carried();
        match columns
            .as_ref()
            .and_then(|c| c.get(exact_schema::PropId::NavigationHistory as u16))
        {
            Some(columns::Value::Str(word)) => word.with_str(|s| match s {
                "back" => BACK,
                "forward" => FORWARD,
                "back forward" => BACK | FORWARD,
                _ => 0,
            }),
            _ => BACK | FORWARD,
        }
    }

    fn offered(&self, allowed: u32) -> u32 {
        allowed
            & (u32::from(self.stack.len() > 1) * BACK | u32::from(!self.ahead.is_empty()) * FORWARD)
    }

    fn publish<const DATA: bool, const SELECT: u32>(
        &self,
        tables: &mut exact_scene::Tables,
        numbers: &exact_core::scene_names::NodeNumbers,
        session: &exact_core_plan::Session<DATA, SELECT>,
        allowed: u32,
    ) {
        let Some(&node) = tables.roots.first() else {
            return;
        };
        let Some(id) = numbers.id(node) else { return };
        let Some((target, _)) = tables.sides.pointer_targets.get_mut(&u64::from(node)) else {
            return;
        };
        let follows_router = session.handler(id, EventKind::Navigate).is_some()
            || tables.sides.entries.values().any(|(e, _)| e.outlet != 0);
        target.history = if follows_router {
            self.offered(allowed)
        } else {
            0
        };
        target.history_visit = self.stack.last().map_or(0, |e| e.0);
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    fn history_directions(&self) -> u32 {
        match (self.view.sites.roots.first(), &self.session) {
            (Some(&root), Some(session)) => History::allowed(&session.reader(), root),
            _ => 0,
        }
    }

    pub(crate) fn back_withheld(&self) -> bool {
        self.history_directions() & BACK == 0
    }

    pub(crate) fn publish_history(
        &self,
        tables: &mut exact_scene::Tables,
        numbers: &exact_core::scene_names::NodeNumbers,
    ) {
        let mut allowed = self.history_directions();
        if self.view.sites.history_policy {
            for (entry, _) in tables.sides.entries.values_mut() {
                entry.back_withheld = u32::from(allowed & BACK == 0);
            }
        }
        if let Some(history) = &self.view.entries.history {
            if matches!(self.find_active_back_guard(), Some(BackGuard::Disabled)) {
                allowed &= !BACK;
            }
            history.publish(tables, numbers, self.session.as_ref().unwrap(), allowed);
        }
    }

    pub(crate) fn retire_swipe(&mut self) {
        if let Some((target, _)) = self.view.entries.history.as_ref().and_then(|h| h.active) {
            if self.live_native_slot(target, true).is_none() {
                self.view.entries.history.as_mut().unwrap().active = None;
            }
        }
    }

    pub(super) fn history_swipe(
        &mut self,
        target: Target,
        visit: u64,
        value: &str,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let Some((event, args)) = parse(NativeEvent::HistorySwipe, value) else {
            return Verdict::AppRefused;
        };
        let Some(id) = self.live_native_slot(target, true) else {
            return Verdict::Dropped;
        };
        use exact_core_plan::HistoryStep;
        let session = self.session.as_ref().expect("mounted root");
        let Some(history) = &self.view.entries.history else {
            return Verdict::Dropped;
        };
        if session.handler(id, event).is_none() || history.stack.last().map(|e| e.0) != Some(visit)
        {
            return Verdict::Dropped;
        }
        let Value::Record(fields) = &args[0] else {
            unreachable!()
        };
        let back = fields[1].as_str() == Some("back");
        let direction = if back { BACK } else { FORWARD };
        let phase = fields[0].as_str().unwrap();
        // A surviving view can report the next phase on a newer revision.
        let owner = Some((Target::new(0, target.node, target.generation), direction));
        let active = match phase {
            "began" => owner,
            "changed" if history.active == owner => owner,
            "cancelled" | "ended" if history.active == owner => None,
            _ => return Verdict::Dropped,
        };
        let guard = if matches!(phase, "began" | "ended") {
            let guard = back.then(|| self.find_active_back_guard()).flatten();
            if history.offered(self.history_directions()) & direction == 0
                || matches!(guard, Some(BackGuard::Disabled))
            {
                self.view.entries.history.as_mut().unwrap().active = None;
                return Verdict::Dropped;
            }
            guard
        } else {
            None
        };
        let result = if phase == "ended" {
            let url = if back {
                &history.stack[history.stack.len() - 2].1
            } else {
                history.ahead.last().unwrap()
            };
            let step = if let Some(BackGuard::Press(slot)) = guard {
                HistoryStep::Guard(slot)
            } else if session.handler(id, EventKind::Navigate).is_some() {
                HistoryStep::Navigate(Value::str(url))
            } else {
                let (routes, current) = session.route().unwrap();
                let router = routes.router(current).unwrap();
                let next = if back {
                    self.back_step()(&routes.table, router)
                } else {
                    // A previous visit or another tab can have the same URL.
                    exact_route::push(&routes.table, router, &routes.resolve_redirect(url)).0
                };
                HistoryStep::Route(routes.value(&next))
            };
            let sample = self.prepare_input();
            let result = self.session.as_mut().unwrap().dispatch_history(
                id,
                args.into_iter().next().unwrap(),
                step,
                sample,
            );
            self.finish_input(id, event, result, writes)
        } else {
            // A refused release can still be cancelled until the next begin,
            // even when that replacement also fails.
            if phase == "began" {
                self.view.entries.history.as_mut().unwrap().active = None;
            }
            self.deliver_action_args(id, event, &args, writes)
        };
        if result == Verdict::Accepted {
            if let Some(history) = &mut self.view.entries.history {
                if history.stack.last().map(|e| e.0) == Some(visit) {
                    history.active = active;
                }
            }
        }
        result
    }
}

#[cfg(test)]
#[path = "wheel_tests.rs"]
mod tests;
