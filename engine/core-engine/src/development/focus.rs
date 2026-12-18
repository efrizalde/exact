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
        let listens = |engine: &Self, slot, kind| {
            engine
                .session
                .as_ref()
                .is_some_and(|s| s.handler(slot, kind).is_some())
        };
        if let Some((old, _)) = self
            .live_focus()
            .filter(|t| listens(self, t.0, EventKind::Blur))
        {
            let verdict = self.deliver_action(old, EventKind::Blur, None, writes);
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
        if let Some((id, _)) = target.filter(|t| listens(self, t.0, EventKind::Focus)) {
            let verdict = self.deliver_action(id, EventKind::Focus, None, writes);
            if verdict != Verdict::Accepted {
                return verdict;
            }
        }
        self.inspect.dev.as_mut().unwrap().focused = target;
        Verdict::Accepted
    }

    // Remember every mount, including those superseded by an explicit command.
    // A later blur must not run the same autofocus request again.
    fn new_autofocus(&mut self) -> Option<Mount> {
        let previous = self.inspect.dev.as_ref()?.autofocus.as_ref()?;
        let session = self.session.as_ref()?;
        let reader = session.reader();
        let epoch = Some(reader.epoch());
        if previous.epoch == epoch {
            return None;
        }
        let style = session.style_reader();
        let mut mounted = BTreeSet::new();
        let mut first = None;
        for (row, _) in reader.preorder(&self.view.sites.roots).flatten() {
            if row.properties.flag(PropId::Autofocus as u16) != Some(true) {
                continue;
            }
            let target = mount(&row, &style);
            mounted.insert(target);
            if first.is_none() && !previous.mounted.contains(&target) {
                first = self.focus_mount(row.id);
            }
        }
        *self.inspect.dev.as_mut()?.autofocus.as_deref_mut()? = Autofocus { epoch, mounted };
        first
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
        if let Some(target) = self.new_autofocus() {
            if requests.is_empty() && self.live_focus().is_none() {
                requests.push(Some(target));
            }
        }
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
        Ok(work)
    }
}
