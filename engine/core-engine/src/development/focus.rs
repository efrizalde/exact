//! Keyboard focus in an authored test (LLP 1172.025.000).
use super::*;
use exact_core::{scene_delta::TextNode, SlotId};
use exact_core_plan::paint::Reader;
use exact_scene::flag::{DISABLED, FOCUSABLE};
use exact_schema::PropId;

pub(super) type Mount = (SlotId, u32);

fn mount(row: &TextNode, style: &Reader<'_>) -> Mount {
    let generation = style
        .list_generation(row.id)
        .unwrap_or(row.mount_generation);
    (row.id, generation)
}

#[derive(Clone, Default)]
pub(super) struct Autofocus {
    epoch: Option<u64>,
    mounted: BTreeSet<Mount>,
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    pub(super) fn focus_mount(&self, id: SlotId) -> Option<Mount> {
        let session = self.session.as_ref()?;
        let (kind, _) = self.view.sites.site(session.core(), id)?;
        self.focusable_mount(id)?;
        let row = session.reader().get(id)?;
        let props = &row.properties;
        let mut flags = kind.flags();
        if props
            .string(StringProperty::Href)
            .is_some_and(|s| !s.with_str(str::is_empty))
        {
            flags |= FOCUSABLE;
        }
        if let Some(columns) = self.links.columns {
            flags = (columns.flags)(props, flags, [FOCUSABLE, DISABLED]);
        }
        (flags & FOCUSABLE != 0).then(|| mount(&row, &session.style_reader()))
    }

    fn live_focus(&self) -> Option<Mount> {
        let target = self.inspect.dev.as_ref()?.focused?;
        (self.focus_mount(target.0) == Some(target)).then_some(target)
    }

    /// A replacement in the same slot cannot inherit the previous node's focus.
    pub fn authored_focus(&self) -> Option<u32> {
        let (id, _) = self.live_focus()?;
        self.view
            .numbers
            .held(id)
            .or_else(|| self.session.as_ref()?.reader().number(id))
    }

    pub(super) fn transfer_focus(
        &mut self,
        target: Option<Mount>,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        if self.inspect.dev.as_ref().unwrap().focused == target {
            return Verdict::Accepted;
        }
        if let Some((old, _)) = self.live_focus() {
            let verdict = self.dispatch_focus(old, false, writes, Verdict::Accepted);
            if verdict != Verdict::Accepted {
                return verdict;
            }
            // Blur can remove or disable the requested destination.
            if target.is_some_and(|t| self.focus_mount(t.0) != Some(t)) {
                self.inspect.dev.as_mut().unwrap().focused = None;
                return Verdict::Accepted;
            }
        }
        self.inspect.dev.as_mut().unwrap().focused = None;
        if let Some((id, _)) = target {
            let verdict = self.dispatch_focus(id, true, writes, Verdict::Accepted);
            if verdict != Verdict::Accepted {
                return verdict;
            }
        }
        self.inspect.dev.as_mut().unwrap().focused = target;
        Verdict::Accepted
    }

    fn autofocus_candidates(&mut self) -> Vec<Mount> {
        let mut candidates = Vec::new();
        let Some(seen) = self.inspect.dev.as_mut().unwrap().autofocus.as_mut() else {
            return candidates;
        };
        let session = self.session.as_ref().unwrap();
        if seen.epoch == Some(session.core().scene_base().head) {
            return candidates;
        }
        let reader = session.reader();
        let style = session.style_reader();
        seen.epoch = Some(reader.epoch());
        // A retained field cannot retry when its flag changes or it loses focus.
        let previous = core::mem::take(&mut seen.mounted);
        for (row, _) in reader.preorder(&self.view.sites.roots).flatten() {
            let wants_focus = row.properties.flag(PropId::Autofocus as u16) == Some(true);
            if !wants_focus
                && !matches!(
                    self.view.sites.site(session.core(), row.id),
                    Some((Kind::Field, _))
                )
            {
                continue;
            }
            let target = mount(&row, &style);
            seen.mounted.insert(target);
            if wants_focus && !previous.contains(&target) {
                candidates.push(target);
            }
        }
        candidates
    }

    pub(super) fn settle_focus(&mut self, writes: &mut Vec<Write>) -> Result<bool, Verdict> {
        self.resolve_host_commands();
        let mut requests = Vec::new();
        if !self.window.resolved_host_commands.is_empty() {
            // Bind the whole batch before a handler can replace a later target.
            let session = self.session.as_ref().unwrap();
            let reader = session.reader();
            let style = session.style_reader();
            self.window.resolved_host_commands.retain(|command| {
                match command {
                    HostCommand::Focus(node) => {
                        if let Some(row) = reader.resolve(*node).and_then(|id| reader.get(id)) {
                            requests.push(Some(mount(&row, &style)));
                        }
                    }
                    HostCommand::Blur => requests.push(None),
                    _ => return true,
                }
                false
            });
        }
        let candidates = self.autofocus_candidates();
        // A blur dismisses the old editor without consuming the next page's autofocus.
        let named = requests.iter().any(Option::is_some);
        let work = !requests.is_empty();
        for target in requests {
            if target.is_some_and(|t| self.focus_mount(t.0) != Some(t)) {
                continue;
            }
            let verdict = self.transfer_focus(target, writes);
            if verdict != Verdict::Accepted {
                return Err(verdict);
            }
        }
        if !candidates.is_empty() && !named && self.live_focus().is_none() {
            if let Some(target) = candidates
                .into_iter()
                .find(|t| self.focus_mount(t.0) == Some(*t))
            {
                return match self.transfer_focus(Some(target), writes) {
                    Verdict::Accepted => Ok(true),
                    other => Err(other),
                };
            }
        }
        Ok(work)
    }
}
