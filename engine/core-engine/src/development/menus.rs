//! An authored test presents button-invoked auto menus (LLP 1021).
//! The menu stays mounted while closed.
use super::{CoreEngine, DataPath, EventKind, Kind, StringProperty, Verdict, Write};
use exact_core::scene_delta::{columns::Value, Properties, ReaderProjection, Text, TextNode};
use exact_core::SlotId;
use exact_core_plan::native_tables::{is_alertdialog_role, is_popover_hide_action};
use exact_core_plan::vocab::PropId;

fn auto_menu(props: &Properties) -> bool {
    props.string(StringProperty::RoleTokens).is_some_and(|role| role == "menu")
        && props.carried().is_some_and(|set| {
            matches!(set.get(PropId::Popover as u16), Some(Value::Str(mode)) if *mode == "auto")
        })
}

fn nonempty(value: Option<&Value>) -> Option<&Text> {
    match value {
        Some(Value::Str(name)) if !name.with_str(str::is_empty) => Some(name),
        _ => None,
    }
}

// An authored id can repeat in another visit or behind the active dialog.
struct Surface<'a> {
    reader: &'a ReaderProjection,
    modal: Option<&'a str>,
    visit: Option<SlotId>,
    dialog: Option<SlotId>,
    menu: Option<(SlotId, u32)>,
}

impl<'a> Surface<'a> {
    fn at(reader: &'a ReaderProjection, id: SlotId, modal: Option<&'a str>) -> Self {
        let mut surface = Self {
            reader,
            modal,
            visit: None,
            dialog: None,
            menu: None,
        };
        let mut at = Some(id);
        while let Some(row) = at.and_then(|slot| reader.get(slot)) {
            let props = &row.properties;
            if props.string(StringProperty::NavigationKey).is_some() {
                surface.visit.get_or_insert(row.id);
            }
            if props
                .string(StringProperty::SemanticTag)
                .is_some_and(|tag| tag == "dialog")
                || modal.is_some_and(|top| {
                    props
                        .string(StringProperty::RoleTokens)
                        .is_some_and(|role| role.with_str(is_alertdialog_role))
                        && props
                            .string(StringProperty::Id)
                            .is_some_and(|name| name == top)
                })
            {
                surface.dialog.get_or_insert(row.id);
            }
            if auto_menu(props) {
                surface.menu.get_or_insert((row.id, row.mount_generation));
            }
            at = row.layout.and_then(|layout| layout.parent);
        }
        surface
    }

    fn contains(&self, slot: SlotId) -> bool {
        let other = Self::at(self.reader, slot, self.modal);
        self.visit == other.visit && self.dialog == other.dialog
    }

    fn active(&self) -> bool {
        match (self.dialog, self.modal) {
            (None, None) => true,
            (Some(dialog), Some(top)) => self
                .reader
                .get(dialog)
                .and_then(|row| row.properties.string(StringProperty::Id))
                .is_some_and(|name| name == top),
            _ => false,
        }
    }

    // An authored test holds the menu closed until a tap it tracks opens it.
    fn closed(&self, open: Option<(SlotId, u32)>) -> bool {
        self.menu
            .is_some_and(|menu| Some(menu) != open && !self.has_other_invoker(menu.0))
    }

    // Authored taps track popovertarget openings. Allow direct item presses
    // when a context gesture or popover command can also open this menu.
    fn has_other_invoker(&self, menu: SlotId) -> bool {
        let Some(name) = self
            .reader
            .get(menu)
            .and_then(|row| row.properties.string(StringProperty::Id))
        else {
            return false;
        };
        (0..self.reader.len())
            .filter_map(|i| self.reader.node_at(i))
            .any(|row| {
                row.properties.carried().is_some_and(|set| {
                    nonempty(set.get(PropId::ContextPopover as u16)) == Some(&name)
                        || (nonempty(set.get(PropId::Commandfor as u16)) == Some(&name)
                            && nonempty(set.get(PropId::Command as u16)).is_some_and(|command| {
                                command.with_str(|s| {
                                    s.eq_ignore_ascii_case("show-popover")
                                        || s.eq_ignore_ascii_case("toggle-popover")
                                })
                            }))
                }) && self.contains(row.id)
            })
    }

    fn target(&self, name: &Text) -> Option<TextNode> {
        let mut matches = (0..self.reader.len())
            .filter_map(|i| self.reader.node_at(i))
            .filter(|row| {
                row.properties.string(StringProperty::Id).as_ref() == Some(name)
                    && self.contains(row.id)
            });
        let root = matches.next()?;
        (matches.next().is_none() && auto_menu(&root.properties)).then_some(root)
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Whether the node is on a surface a person can press now: the open dialog when one
    /// is open, else outside every dialog, and in no menu an authored test holds closed.
    pub(super) fn on_open_surface(&self, reader: &ReaderProjection, id: SlotId) -> bool {
        let session = self.session.as_ref();
        let modal = session
            .and_then(|session| session.open_modals())
            .and_then(|stack| stack.last())
            .map(String::as_str);
        let from = Surface::at(reader, id, modal);
        let dev = self.inspect.dev.as_ref().filter(|dev| dev.authored);
        from.active() && !dev.is_some_and(|dev| from.closed(dev.open_menu))
    }

    pub(crate) fn authored_menu_press(
        &mut self,
        id: SlotId,
        writes: &mut Vec<Write>,
    ) -> Option<Verdict> {
        if const { SELECT & exact_core_plan::CARRIED == 0 } {
            return None;
        }
        let dev = self.inspect.dev.as_ref()?;
        if !dev.authored {
            return None;
        }
        let session = self.session.as_ref()?;
        let reader = session.reader();
        let button = reader.get(id)?;
        let modal = session
            .open_modals()
            .and_then(|stack| stack.last())
            .map(String::as_str);
        let from = Surface::at(&reader, id, modal);
        if from.closed(dev.open_menu) {
            return Some(Verdict::Dropped);
        }
        let columns = button.properties.carried();
        let invocation = columns.as_ref().and_then(|set| {
            if nonempty(set.get(PropId::Commandfor as u16)).is_some() {
                return None;
            }
            nonempty(set.get(PropId::Popovertarget as u16))
        });
        let root = invocation.and_then(|name| from.target(name));
        // Outside a menu, ordinary dispatch runs the handler or refuses
        // a button with no action. Only a live auto menu needs a presenter.
        if from.menu.is_none() && root.is_none() {
            return None;
        }
        if !from.active() || self.covers(id, button.number) {
            return Some(Verdict::Dropped);
        }
        let root = root?;
        let set = columns.as_ref()?;
        let has_press = session.handler(id, EventKind::Press).is_some();
        if !matches!(
            self.view.sites.site(session.core(), id),
            Some((Kind::Button, _))
        ) || self.view.slot_inert(&reader, root.id)
        {
            return (!has_press).then_some(Verdict::CommitRefused);
        }
        let menu = (root.id, root.mount_generation);
        let next = match set.get(PropId::Popovertargetaction as u16) {
            Some(Value::Str(a)) if a.with_str(|s| s.eq_ignore_ascii_case("show")) => Some(menu),
            Some(Value::Str(a)) if a.with_str(is_popover_hide_action) => {
                dev.open_menu.filter(|open| *open != menu)
            }
            _ => (dev.open_menu != Some(menu)).then_some(menu),
        };
        if has_press {
            let verdict = self.deliver_action(id, EventKind::Press, None, writes);
            if verdict != Verdict::Accepted {
                return Some(verdict);
            }
        }
        self.inspect.dev.as_mut().expect("authored test").open_menu = next;
        Some(Verdict::Accepted)
    }
}
