//! Native dialog command carrier (`showModal` / `close`) on [`CoreEngine`].
//! Compiled only under `#[cfg(all(exact_native, not(exact_core_no_std)))]`.
use super::*;
use exact_core::scene_delta::StringProperty;

#[derive(Default)]
pub(super) struct DialogState {
    pub(super) selected: bool,
    pending_ids: Vec<(DialogAction, String)>,
    pending: Vec<DialogCommand>,
    in_flight: Option<(Acknowledgement, Vec<DialogCommand>)>,
    pub(super) presented: Vec<Node>,
}

enum BackGuard {
    Disabled,
    Press(exact_core::SlotId),
}

impl DialogState {
    pub(super) fn clear_open(&mut self) {
        self.pending_ids.clear();
        self.pending.clear();
        self.in_flight = None;
        self.presented.clear();
    }

    pub(super) fn discard_replay(&mut self) -> bool {
        if !self.selected {
            return false;
        }
        self.pending_ids.clear();
        self.pending.clear();
        self.in_flight = None;
        true
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Select native dialog command presentation (`showModal` / `close`) when the plan uses it,
    /// and enable `navigationBack` guard dispatch whenever the plan declares back guards.
    pub fn select_dialog_commands(&mut self) -> Result<bool, String> {
        let required = exact_core_plan::dialog_commands_required(&self.plan);
        self.view.dialogs.selected = required;
        // An attached window has already selected its guards in attach_app.
        if self.window.app.is_none() {
            self.select_declared_back_guards();
        }
        if required {
            if let Some(session) = self.session.as_mut() {
                session.set_validate_dialog_commands(true);
            }
        }
        Ok(required)
    }

    pub(super) fn select_declared_back_guards(&mut self) {
        if !self.view.sites.back_guards {
            self.view.sites.back_guards = exact_core_plan::back_guards_required(&self.plan);
        }
    }

    pub(super) fn sync_dialog_open(&mut self) {
        self.view.dialogs.clear_open();
        if self.view.dialogs.selected {
            if let Some(session) = self.session.as_mut() {
                session.set_validate_dialog_commands(true);
            }
        }
    }

    pub(super) fn collect_dialog_commands(&mut self) {
        if !self.view.dialogs.selected {
            return;
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let commands =
            session.drain_matching_commands(|name| matches!(name, "showModal" | "close"));
        for (name, args) in commands {
            if let Some(id) = args.first().and_then(exact_plan::Value::as_str) {
                let action = if name == "showModal" {
                    DialogAction::ShowModal
                } else {
                    DialogAction::Close
                };
                self.view.dialogs.pending_ids.push((action, id.to_owned()));
            }
        }
    }

    pub(super) fn resolve_dialog_commands(
        &mut self,
        staged: Option<&exact_core::scene_names::NodeNumbers>,
    ) {
        if !self.view.dialogs.selected {
            return;
        }
        self.collect_dialog_commands();
        let commands = core::mem::take(&mut self.view.dialogs.pending_ids);
        if commands.is_empty() {
            return;
        }
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let numbers = staged.unwrap_or(&self.view.numbers);
        let mut by_id = std::collections::BTreeMap::new();
        for (id, node, _) in self.command_targets(&session.reader(), numbers) {
            by_id.insert(id, node);
        }
        let dialogs = &mut self.view.dialogs;
        for (action, id) in commands {
            if let Some(&target) = by_id.get(&id) {
                dialogs.pending.push(DialogCommand { target, action });
            }
        }
        // The host reports its stack after acknowledgement. A close in this
        // batch already sees the effect of every preceding command.
        let mut open: std::collections::BTreeSet<_> = dialogs.presented.iter().copied().collect();
        dialogs.pending.retain(|command| {
            if command.action == DialogAction::Close {
                open.remove(&command.target)
            } else {
                open.insert(command.target);
                true
            }
        });
    }

    /// Resolve and take any queued native dialog commands for a companion publisher.
    pub fn take_companion_dialog_commands(&mut self) -> Vec<DialogCommand> {
        self.resolve_dialog_commands(None);
        core::mem::take(&mut self.view.dialogs.pending)
    }

    pub(super) fn pending_dialog_command_count(&self) -> usize {
        self.view.dialogs.pending_ids.len() + self.view.dialogs.pending.len()
    }

    pub(super) fn has_pending_dialog_commands(&self) -> bool {
        self.view.dialogs.selected
            && (!self.view.dialogs.pending_ids.is_empty() || !self.view.dialogs.pending.is_empty())
    }

    pub(super) fn has_resolved_dialog_commands(&self) -> bool {
        self.view.dialogs.selected && !self.view.dialogs.pending.is_empty()
    }

    pub(super) fn dispatch_dialog_back(&mut self, writes: &mut Vec<Write>) -> Verdict {
        match self.find_active_back_guard() {
            Some(BackGuard::Disabled) => Verdict::Dropped,
            Some(BackGuard::Press(slot)) => {
                self.deliver_action(slot, exact_plan::EventKind::Press, None, writes)
            }
            None => self.back(writes),
        }
    }

    fn find_active_back_guard(&self) -> Option<BackGuard> {
        let session = self.session.as_ref()?;
        let (routes, value) = session.route()?;
        let router = routes.router(value)?;
        let top = exact_route::top(&router)?.id;
        let reader = session.reader();
        let (entry_slot, outlet_slot) = self
            .view
            .last
            .as_ref()
            .and_then(|p| p.tables.sides.entries.get(&top))
            .and_then(|(entry, _)| {
                let entry_slot = self.view.numbers.id(entry.node)?;
                let outlet_slot = self.view.numbers.id(entry.outlet)?;
                Some((entry_slot, outlet_slot))
            })
            .or_else(|| {
                let top_key = top.to_string();
                let mut entry_slot = None;
                for i in 0..reader.len() {
                    let Some(node) = reader.node_at(i) else {
                        continue;
                    };
                    if node
                        .properties
                        .string(StringProperty::NavigationKey)
                        .is_some_and(|k| k == top_key.as_str())
                    {
                        entry_slot = Some(node.id);
                        break;
                    }
                }
                let entry_slot = entry_slot?;
                let outlet_slot = reader.ancestor(entry_slot, |slot| {
                    reader.get(slot).is_some_and(|row| {
                        row.properties
                            .owned(StringProperty::NavigationBack)
                            .ok()
                            .flatten()
                            .is_some_and(|s| !s.is_empty())
                    })
                })?;
                Some((entry_slot, outlet_slot))
            })?;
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
                if root == outlet_slot && slot == entry_slot {
                    continue;
                }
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

    pub(super) fn bind_dialog_revision(&mut self, revision: Option<&Revision>) {
        if !self.view.dialogs.selected {
            return;
        }
        if let Some(rev) = revision {
            let h = rev.header;
            let ack = Acknowledgement::new(h.session, h.revision, h.generation);
            let commands = core::mem::take(&mut self.view.dialogs.pending);
            self.view.dialogs.in_flight = Some((ack, commands));
        }
    }

    /// True when an imperative `showModal` command is staged or in flight to the host.
    pub fn has_pending_dialog_show(&self) -> bool {
        let (d, s) = (&self.view.dialogs, DialogAction::ShowModal);
        let fl = d.in_flight.as_ref().map_or(&[][..], |(_, c)| c);
        d.pending_ids.iter().any(|(a, _)| *a == s)
            || d.pending.iter().chain(fl).any(|c| c.action == s)
    }

    /// True when `Event::Back` on the live stack top will intercept through an active back guard.
    pub fn back_top_is_guarded(&self) -> bool {
        self.view.sites.back_guards && self.find_active_back_guard().is_some()
    }

    pub(super) fn clear_dialog_flight(&mut self, shown: Acknowledgement) {
        if self
            .view
            .dialogs
            .in_flight
            .as_ref()
            .is_some_and(|(ack, _)| *ack == shown)
        {
            self.view.dialogs.in_flight = None;
        }
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> DialogCommands
    for CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    fn acknowledge_dialogs(
        &mut self,
        shown: Acknowledgement,
    ) -> Result<Vec<DialogCommand>, Verdict> {
        let verdict = self.acknowledge(shown);
        if verdict != Verdict::Accepted {
            return Err(verdict);
        }
        let commands = match self.view.dialogs.in_flight.take() {
            Some((ack, commands)) if ack == shown => commands,
            Some(other) => {
                self.view.dialogs.in_flight = Some(other);
                Vec::new()
            }
            None => Vec::new(),
        };
        Ok(commands)
    }

    fn set_presented_dialogs(&mut self, open: &[Node]) {
        self.view.dialogs.presented = open.to_vec();
    }
}
