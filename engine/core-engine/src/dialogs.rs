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
        let reader = session.reader();
        let mut by_id = std::collections::BTreeMap::new();
        let mut stack: Vec<_> = self.view.sites.roots.iter().copied().rev().collect();
        while let Some(slot) = stack.pop() {
            if let Some(row) = reader.get(slot) {
                if let Ok(Some(id)) = row.properties.owned(StringProperty::Id) {
                    if let Some(node) = numbers.held(slot).or_else(|| reader.number(slot)) {
                        by_id.insert(id, node);
                    }
                }
            }
            let order = reader.child_order(slot);
            for i in (0..order.len()).rev() {
                if let Some(child) = order.get(i) {
                    stack.push(child);
                }
            }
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
