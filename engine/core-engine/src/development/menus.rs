//! The active surface for authored taps and auto menus (LLP 1021).
//! The menu stays mounted while closed.
use super::{CoreEngine, DataPath, Event, EventKind, Kind, StringProperty, Verdict, Write};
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
    fn closed(&self, dev: &super::DevState) -> bool {
        self.menu.is_some_and(|menu| {
            Some(menu) != dev.open_menu
                && (dev.open_menu.is_some() || !self.has_other_invoker(menu.0, dev.tracks_context))
        })
    }

    // Direct item tests can omit the gesture. Once a test uses it, dismissal
    // must keep the item closed until the next opening.
    fn has_other_invoker(&self, menu: SlotId, tracks_context: bool) -> bool {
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
                    (!tracks_context
                        && nonempty(set.get(PropId::ContextPopover as u16)) == Some(&name))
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
    fn surface<'a>(&'a self, reader: &'a ReaderProjection, id: SlotId) -> Surface<'a> {
        let modal = self
            .session
            .as_ref()
            .and_then(|session| session.open_modals())
            .and_then(|stack| stack.last())
            .map(String::as_str);
        Surface::at(reader, id, modal)
    }

    /// Names and focus both require a displayed node on the open dialog or page.
    pub(super) fn shown_mount(
        &self,
        reader: &ReaderProjection,
        shown: &crate::wake::Shown,
        id: SlotId,
    ) -> Option<u32> {
        let row = self.judge_wake(reader, shown, id)?;
        let from = self.surface(reader, id);
        let dev = self.inspect.dev.as_ref().filter(|dev| dev.authored);
        (row.eligible && from.active() && !dev.is_some_and(|dev| from.closed(dev)))
            .then_some(row.mount)
    }

    /// A visible control can still be disabled. Dispatch checks that separately.
    pub(crate) fn visible_mount(&self, id: SlotId) -> Option<u32> {
        let session = self.session.as_ref()?;
        let reader = session.reader();
        let shown = crate::wake::Shown::new(session.open_modals().unwrap_or(&[]));
        let mount = self.shown_mount(&reader, &shown, id)?;
        (!self.covers(id, reader.get(id)?.number)).then_some(mount)
    }

    pub(crate) fn focusable_mount(&self, id: SlotId) -> Option<u32> {
        let reader = self.session.as_ref()?.reader();
        if self.view.slot_inert(&reader, id) || self.view.slot_disabled(&reader, id) {
            return None;
        }
        self.visible_mount(id)
    }

    /// A field mounted again in the same slot has a new focus lifetime.
    pub fn authored_focus(&self) -> Option<u32> {
        let (id, generation) = self.inspect.dev.as_ref()?.focused_field?;
        if self.focusable_mount(id) != Some(generation) {
            return None;
        }
        self.view
            .numbers
            .held(id)
            .or_else(|| self.session.as_ref()?.reader().number(id))
    }

    fn focus_field(&mut self, id: SlotId, writes: &mut Vec<Write>) -> Verdict {
        let Some(mount) = self.focusable_mount(id) else {
            return Verdict::Dropped;
        };
        let target = (id, mount);
        let previous = self.inspect.dev.as_ref().unwrap().focused_field;
        if previous == Some(target) {
            return Verdict::Accepted;
        }
        let listens = |engine: &Self, slot, kind| {
            engine
                .session
                .as_ref()
                .is_some_and(|s| s.handler(slot, kind).is_some())
        };
        if let Some((old, generation)) = previous {
            if self.focusable_mount(old) == Some(generation) && listens(self, old, EventKind::Blur)
            {
                let verdict = self.deliver_action(old, EventKind::Blur, None, writes);
                if verdict != Verdict::Accepted {
                    return verdict;
                }
            }
            self.inspect.dev.as_mut().unwrap().focused_field = None;
            // Blur can remove or cover the field that was tapped.
            if self.focusable_mount(id) != Some(mount) {
                return Verdict::Accepted;
            }
        }
        if listens(self, id, EventKind::Focus) {
            let verdict = self.deliver_action(id, EventKind::Focus, None, writes);
            if verdict != Verdict::Accepted {
                return verdict;
            }
        }
        self.inspect.dev.as_mut().unwrap().focused_field = Some(target);
        Verdict::Accepted
    }

    pub(crate) fn authored_activation(
        &mut self,
        id: SlotId,
        event: &Event,
        writes: &mut Vec<Write>,
    ) -> Option<Verdict> {
        if const { SELECT & exact_core_plan::CARRIED == 0 } {
            return None;
        }
        let dev = self.inspect.dev.as_ref().filter(|dev| dev.authored)?;
        let session = self.session.as_ref()?;
        if matches!(event, Event::Enter { .. }) {
            let site = self.view.sites.site(session.core(), id);
            if !matches!(site, Some((Kind::Field, _)))
                || session.handler(id, EventKind::Submit).is_none()
                || session.handler(id, EventKind::Key).is_some()
                || self.focusable_mount(id).is_none()
            {
                return Some(Verdict::Dropped);
            }
            return Some(self.deliver_action(id, EventKind::Submit, None, writes));
        }
        let context = matches!(event, Event::ContextMenu { .. });
        if !context && self.authored_kind(id, EventKind::Press) == EventKind::Focus {
            return Some(self.focus_field(id, writes));
        }
        if self.visible_mount(id).is_none() {
            return Some(Verdict::Dropped);
        }
        let reader = session.reader();
        let button = reader.get(id)?;
        let columns = button.properties.carried();
        if context {
            let target = columns
                .as_ref()
                .and_then(|set| nonempty(set.get(PropId::ContextPopover as u16)));
            let menu = match target {
                Some(name) => {
                    let root = self.surface(&reader, id).target(name)?;
                    if self.view.slot_inert(&reader, root.id) {
                        return Some(Verdict::Dropped);
                    }
                    Some((root.id, root.mount_generation))
                }
                None => None,
            };
            let kind = EventKind::Contextmenu;
            if session.handler(id, kind).is_some() {
                let verdict = self.deliver_action(id, kind, None, writes);
                if verdict != Verdict::Accepted {
                    return Some(verdict);
                }
            } else if menu.is_none() {
                return Some(Verdict::CommitRefused);
            }
            let dev = self.inspect.dev.as_mut().expect("authored test");
            dev.tracks_context = true;
            dev.open_menu = menu;
            return Some(Verdict::Accepted);
        }
        let set = columns.as_ref()?;
        if nonempty(set.get(PropId::Commandfor as u16)).is_some() {
            return None;
        }
        let name = nonempty(set.get(PropId::Popovertarget as u16))?;
        let root = self.surface(&reader, id).target(name)?;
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
