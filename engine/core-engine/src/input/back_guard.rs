//! Active `navigationBack` guard resolution and dispatch on [`CoreEngine`].
//! Compiled outside `exact_core_no_std` for native hosts and non-product builds.
use crate::{CoreEngine, DataPath};
use exact_core::scene_delta::{ReaderProjection, StringProperty};
use exact_engine_api::{Verdict, Write};

pub(crate) enum BackGuard {
    Disabled,
    Press(exact_core::SlotId),
}

pub(super) fn enabled(back_guards: bool, plan: &exact_plan::Plan) -> bool {
    #[cfg(exact_native)]
    {
        let _ = plan;
        back_guards
    }
    #[cfg(all(not(exact_native), not(exact_core_product)))]
    {
        back_guards || exact_core_plan::back_guards_required(plan)
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    pub(super) fn dispatch_back_guard(&mut self, writes: &mut Vec<Write>) -> Verdict {
        match self.find_active_back_guard() {
            Some(BackGuard::Disabled) => Verdict::Dropped,
            Some(BackGuard::Press(slot)) => {
                self.deliver_action(slot, exact_plan::EventKind::Press, None, writes)
            }
            None => self.back(writes),
        }
    }

    pub(crate) fn find_active_back_guard(&self) -> Option<BackGuard> {
        if !ROUTES {
            return None;
        }
        let session = self.session.as_ref()?;
        let (routes, value) = session.route()?;
        let router = routes.router(value)?;
        let top = exact_route::top(&router)?.id;
        let reader = session.reader();
        let (entry_slot, outlet_slot) = (!self.view.status.dirty())
            .then(|| self.view.last.as_ref())
            .flatten()
            .and_then(|p| p.tables.sides.entries.get(&top))
            .and_then(|(entry, _)| {
                let entry_slot = self.view.numbers.id(entry.node)?;
                let outlet_slot = self.view.numbers.id(entry.outlet)?;
                Some((entry_slot, outlet_slot))
            })
            .or_else(|| resolve_active_back_slots(&reader, top))?;
        let back_id = reader
            .get(outlet_slot)?
            .properties
            .owned(StringProperty::NavigationBack)
            .ok()??;
        if back_id.is_empty() {
            return None;
        }
        let disabled = exact_core_plan::vocab::PropId::Disabled as u16;
        let inert = exact_core_plan::vocab::PropId::Inert as u16;
        let entry_is_modal = self.view.is_active_modal_slot(Some(&reader), entry_slot);
        let entry_inert = !entry_is_modal
            && reader
                .get(entry_slot)
                .and_then(|r| r.layout)
                .and_then(|l| l.parent)
                .is_some_and(|p| self.view.slot_inert(&reader, p));
        // Back removes the attached pair. Give the front pane first refusal,
        // then the detail whose edits would also be lost.
        let detail = self.inspected_detail(top).and_then(|visit| {
            let (entry, _) = self.view.last.as_ref()?.tables.sides.entries.get(&visit)?;
            self.view.numbers.id(entry.node)
        });
        let mut roots = Vec::with_capacity(2 + usize::from(detail.is_some()));
        if !entry_inert {
            roots.push(entry_slot);
        }
        if let Some(slot) = detail.filter(|s| !self.view.slot_inert(&reader, *s)) {
            roots.push(slot);
        }
        if outlet_slot != entry_slot && !self.view.slot_inert(&reader, outlet_slot) {
            roots.push(outlet_slot);
        }
        for root in roots {
            let mut stack = vec![root];
            while let Some(slot) = stack.pop() {
                let Some(row) = reader.get(slot) else {
                    continue;
                };
                if slot != root
                    && row
                        .properties
                        .string(StringProperty::NavigationKey)
                        .is_some()
                {
                    continue;
                }
                if row.properties.flag(inert) == Some(true) {
                    continue;
                }
                if row
                    .properties
                    .string(StringProperty::Id)
                    .is_some_and(|id| id == back_id.as_str())
                    && session
                        .handler(slot, exact_plan::EventKind::Press)
                        .is_some()
                {
                    return Some(if row.properties.flag(disabled) == Some(true) {
                        BackGuard::Disabled
                    } else {
                        BackGuard::Press(slot)
                    });
                }
                let order = reader.child_order(slot);
                for i in (0..order.len()).rev() {
                    if let Some(child) = order.get(i) {
                        stack.push(child);
                    }
                }
            }
        }
        None
    }
}

/// Prefer a nested `navigationKey` entry under a `navigationBack` ancestor over an
/// outer outlet that also carries `navigationKey` itself.
fn resolve_active_back_slots(
    reader: &ReaderProjection,
    top: u64,
) -> Option<(exact_core::SlotId, exact_core::SlotId)> {
    let has_back = |slot| {
        reader.get(slot).is_some_and(|row| {
            row.properties
                .string(StringProperty::NavigationBack)
                .is_some_and(|t| t.with_str(|s| !s.is_empty()))
        })
    };
    let top_key = top.to_string();
    let mut self_match = None;
    for i in 0..reader.len() {
        let Some(node) = reader.node_at(i) else {
            continue;
        };
        if !node
            .properties
            .string(StringProperty::NavigationKey)
            .is_some_and(|k| k == top_key.as_str())
        {
            continue;
        }
        if let Some(outlet) = node
            .layout
            .and_then(|l| l.parent)
            .and_then(|p| reader.ancestor(p, has_back))
        {
            let outlet = if has_back(node.id) { node.id } else { outlet };
            return Some((node.id, outlet));
        }
        if has_back(node.id) {
            self_match.get_or_insert((node.id, node.id));
        }
    }
    self_match
}
