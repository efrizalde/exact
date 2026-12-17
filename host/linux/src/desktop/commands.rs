//! One native menu bar per window. Keyboard and menu activation share
//! the worker's displayed command owners (LLP 1231.000 D15).
use super::*;
use exact_core_engine::DesktopCommand;
use gtk4::{gio, PopoverMenuBar};

type Item = DesktopCommand<Chord>;
const RESET_PANES: u32 = u32::MAX - 1;
const FOCUS_EDITOR: u32 = u32::MAX - 2;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Chord {
    control: bool,
    shift: bool,
    alt: bool,
    key: String,
}

#[test]
fn seeded_shortcut_help_changes_only_a_matching_suffix() {
    let key = Chord::authored("Meta+Shift+P").unwrap();
    assert_eq!(key.help("Preview (⇧⌘P)"), "Preview (Ctrl+Shift+P)");
    assert_eq!(key.help("Help (⌘P)"), "Help (⌘P)");
    assert_eq!(key.help("Press ⇧⌘P here"), "Press ⇧⌘P here");
}

impl Chord {
    fn help(&self, text: &str) -> String {
        if self.control && !self.alt {
            let shift = if self.shift { "⇧" } else { "" };
            let suffix = format!(" ({shift}⌘{})", self.key.to_uppercase());
            if let Some(stem) = text.strip_suffix(&suffix) {
                return format!("{stem} ({})", self.label());
            }
        }
        text.to_owned()
    }

    fn authored(text: &str) -> Option<Self> {
        let (key, held) = crate::keys::parse_chord(text)?;
        Some(Self {
            control: held.control || held.meta,
            shift: held.shift,
            alt: held.alt,
            key: key.to_lowercase(),
        })
    }

    fn event(key: gdk::Key, mods: gdk::ModifierType) -> Option<Self> {
        use gdk::{Key, ModifierType as M};
        if mods.intersects(M::SUPER_MASK | M::META_MASK | M::HYPER_MASK) {
            return None;
        }
        let named = match key {
            Key::Return | Key::KP_Enter => "Enter",
            Key::BackSpace => "Backspace",
            Key::Up => "ArrowUp",
            Key::Down => "ArrowDown",
            Key::Left => "ArrowLeft",
            Key::Right => "ArrowRight",
            Key::Page_Up => "PageUp",
            Key::Page_Down => "PageDown",
            Key::ISO_Left_Tab => "Tab",
            _ => "",
        };
        let shift = mods.contains(M::SHIFT_MASK);
        let key = if !named.is_empty() {
            named.to_lowercase()
        } else if let Some(c) = key.to_unicode().filter(|c| !c.is_control()) {
            c.to_lowercase().collect()
        } else {
            key.name()?.to_lowercase()
        };
        Some(Self {
            control: mods.contains(M::CONTROL_MASK),
            shift,
            alt: mods.contains(M::ALT_MASK),
            key,
        })
    }

    fn label(&self) -> String {
        let mut keys = Vec::new();
        if self.control {
            keys.push("Ctrl");
        }
        if self.alt {
            keys.push("Alt");
        }
        if self.shift {
            keys.push("Shift");
        }
        let last = match self.key.as_str() {
            "arrowup" => "Up".into(),
            "arrowdown" => "Down".into(),
            "arrowleft" => "Left".into(),
            "arrowright" => "Right".into(),
            " " => "Space".into(),
            key => {
                let mut chars = key.chars();
                chars.next().unwrap().to_uppercase().collect::<String>() + chars.as_str()
            }
        };
        keys.push(&last);
        keys.join("+")
    }

    fn editing(&self) -> bool {
        if self
            .key
            .strip_prefix('f')
            .is_some_and(|s| s.parse::<u8>().is_ok())
        {
            return false;
        }
        !self.alt
            && (!self.control
                || matches!(
                    self.key.as_str(),
                    "a" | "c"
                        | "v"
                        | "x"
                        | "z"
                        | "y"
                        | "insert"
                        | "delete"
                        | "backspace"
                        | "arrowleft"
                        | "arrowright"
                        | "arrowup"
                        | "arrowdown"
                        | "home"
                        | "end"
                ))
    }
}

pub(super) struct Policy {
    close: Option<Chord>,
    menu: bool,
}

impl Policy {
    pub fn read(plan: &exact_plan::Plan) -> Self {
        use exact_core_plan::vocab::PropId;
        let mut close = Chord::authored("Control+w");
        let mut menu = false;
        for b in plan
            .bindings
            .iter()
            .filter(|b| b.kind == exact_plan::BindingKind::Prop)
        {
            match PropId::from_wire(b.id) {
                Some(PropId::MenuKeys) => {
                    menu = true;
                    let id = exact_core_plan::direct(plan.code(b.expr), exact_plan::Opcode::Str)
                        .unwrap();
                    for word in plan.str(exact_plan::StrId(id)).split_whitespace() {
                        if let Some(key) = word.strip_prefix("close-window=") {
                            close = Chord::authored(key);
                        }
                    }
                }
                Some(PropId::MenuPlacement | PropId::MenuRemove) => menu = true,
                _ => {}
            }
        }
        Self { close, menu }
    }
}

#[derive(Default, Clone, PartialEq)]
pub(super) struct Bindings {
    visit: u64,
    items: Vec<Item>,
}

impl Bindings {
    pub fn read(surface: &backend::Surface<'_>, visit: u64) -> Self {
        if !surface.view.companion.open_modals.is_empty() {
            return Self::default();
        }
        let mut items = surface.engine.desktop_commands(
            surface.view.snapshot,
            |node| !surface.inert(node),
            Chord::authored,
        );
        for item in &mut items {
            if let Some(key) = item.keys.first().filter(|_| item.help.ends_with(')')) {
                item.help = key.help(&item.help);
            }
        }
        Self { visit, items }
    }

    fn target(&self, item: &Item) -> Target {
        Target {
            visit: self.visit,
            node: item.node,
            generation: item.generation,
        }
    }

    pub fn owns(&self, target: Target, key: Option<&Chord>) -> bool {
        self.items.iter().any(|i| {
            self.target(i) == target && i.enabled && key.is_none_or(|k| i.keys.contains(k))
        })
    }
}

// Keep a name with spaces intact while stripping placement modifiers.
fn placement(spec: &str) -> Option<(String, bool)> {
    let (dest, rest) = if let Some((prefix, suffix)) = spec.split_once("menu(") {
        let (title, tail) = suffix.split_once(')')?;
        (Some(title.to_owned()), format!("{prefix} {tail}"))
    } else {
        (None, spec.to_owned())
    };
    let mut title = dest;
    let mut dock = false;
    let mut separate = false;
    for part in rest.split_whitespace() {
        match part {
            "dock" => dock = true,
            "separator" => separate = true,
            "none" => {}
            "app" | "about" => title = Some("Application".into()),
            name => {
                let mut chars = name.chars();
                title = Some(chars.next()?.to_uppercase().collect::<String>() + chars.as_str());
            }
        }
    }
    if title.is_none() && dock {
        title = Some("Application".into());
    }
    Some((title?, separate))
}

struct Slot {
    button: Button,
    mark: Label,
    title: Label,
    hint: Label,
}

impl Slot {
    fn new(section: &gio::Menu, key: &str, activate: impl Fn() + 'static) -> Self {
        let row = gio::MenuItem::new(None, None);
        row.set_attribute_value("custom", Some(&key.to_variant()));
        section.append_item(&row);
        let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let mark = Label::new(None);
        mark.set_width_chars(1);
        let title = Label::builder().xalign(0.).hexpand(true).build();
        let hint = Label::new(None);
        hint.add_css_class("dim-label");
        line.append(&mark);
        line.append(&title);
        line.append(&hint);
        let button = Button::builder()
            .accessible_role(gtk4::AccessibleRole::MenuItem)
            .has_frame(false)
            .child(&line)
            .build();
        button.connect_clicked(move |button| {
            if let Some(popover) = button
                .ancestor(gtk4::Popover::static_type())
                .and_downcast::<gtk4::Popover>()
            {
                popover.popdown();
            }
            activate();
        });
        Self {
            button,
            mark,
            title,
            hint,
        }
    }

    fn label(&self, name: &str, key: Option<&Chord>) {
        self.title.set_text(name);
        let label = key.map(Chord::label).unwrap_or_default();
        self.hint.set_text(&label);
        self.button
            .update_property(&[Property::Label(name), Property::KeyShortcuts(&label)]);
    }

    fn update(&self, item: &Item) {
        self.label(&item.title, item.keys.first());
        self.button.set_sensitive(item.enabled);
        self.mark.set_text(if item.checked { "✓" } else { "" });
        self.button
            .set_tooltip_text((!item.help.is_empty()).then_some(item.help.as_str()));
        self.button
            .update_state(&[gtk4::accessible::State::Checked(if item.checked {
                gtk4::AccessibleTristate::True
            } else {
                gtk4::AccessibleTristate::False
            })]);
    }
}

pub(super) struct Menus {
    window: Window,
    bar: PopoverMenuBar,
    shown: Rc<RefCell<Bindings>>,
    input: Sender<Action>,
    composing: Rc<Cell<bool>>,
    policy: Policy,
    workspace: Option<workspace::Actions>,
    slots: HashMap<u32, Slot>,
}

impl Menus {
    pub fn attach(
        window: &Window,
        root: &gtk4::Overlay,
        policy: Policy,
        input: Sender<Action>,
        workspace: Option<workspace::Actions>,
    ) -> Self {
        let column = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let bar = PopoverMenuBar::from_model(Some(&gio::Menu::new()));
        bar.set_visible(false);
        root.set_vexpand(true);
        column.append(&bar);
        column.append(root);
        window.set_child(Some(&column));
        let shown = Rc::new(RefCell::new(Bindings::default()));
        let composing = Rc::new(Cell::new(false));
        let controller = gtk4::EventControllerKey::new();
        controller.set_propagation_phase(gtk4::PropagationPhase::Bubble);
        let tx = input.clone();
        let weak = window.downgrade();
        let current = shown.clone();
        let ime = composing.clone();
        let close = policy.close.clone();
        let actions = workspace.clone();
        let focus = Chord::authored("Control+3").filter(|key| close.as_ref() != Some(key));
        controller.connect_key_pressed(move |controller, key, code, mods| {
            use glib::Propagation::{Proceed, Stop};
            let Some(window) = weak.upgrade() else {
                return Proceed;
            };
            // Read the unshifted logical key in the active layout. The
            // authored chord already names Shift separately.
            let key = controller
                .current_event()
                .and_then(|e| e.downcast::<gdk::KeyEvent>().ok())
                .and_then(|e| {
                    gtk4::prelude::WidgetExt::display(&window).translate_key(
                        code,
                        mods - gdk::ModifierType::SHIFT_MASK,
                        e.layout() as i32,
                    )
                })
                .map_or(key, |(base, ..)| base);
            let Some(chord) = Chord::event(key, mods) else {
                return Proceed;
            };
            let editing = gtk4::prelude::GtkWindowExt::focus(&window).is_some_and(|w| {
                w.is::<gtk4::Text>() || w.is::<Entry>() || w.is::<gtk4::TextView>()
            });
            if editing && (ime.get() || chord.editing()) {
                return Proceed;
            }
            let list = current.borrow();
            if list.visit == 0 {
                return Proceed;
            }
            if let Some(item) = list.items.iter().find(|i| i.keys.contains(&chord)) {
                let _ = tx.send(Action::Command(list.target(item), Some(chord)));
                return Stop;
            }
            if focus.as_ref() == Some(&chord)
                && actions.as_ref().is_some_and(workspace::Actions::focus)
            {
                return Stop;
            }
            if close.as_ref() == Some(&chord) {
                drop(list);
                window.close();
                return Stop;
            }
            Proceed
        });
        window.add_controller(controller);
        Self {
            window: window.clone(),
            bar,
            shown,
            input,
            composing,
            policy,
            workspace,
            slots: HashMap::new(),
        }
    }

    pub fn watch(&self, widget: &Widget) {
        let state = self.composing.clone();
        if let Some(field) = widget.downcast_ref::<gtk4::TextView>() {
            field.connect_preedit_changed(move |_, text| state.set(!text.is_empty()));
        } else if let Some(field) = widget.downcast_ref::<gtk4::Text>() {
            field.connect_preedit_changed(move |_, text| state.set(!text.is_empty()));
        } else {
            let mut next = widget.first_child();
            while let Some(child) = next {
                self.watch(&child);
                next = child.next_sibling();
            }
        }
    }

    fn rebuild(&mut self, next: &Bindings) {
        for slot in self.slots.values() {
            self.bar.remove_child(&slot.button);
        }
        let model = gio::Menu::new();
        let mut sections = HashMap::<String, (gio::Menu, gio::Menu)>::new();
        let mut order = Vec::new();
        self.slots.clear();
        let mut section = |title: String, separate: bool| {
            let (menu, part) = sections.entry(title.clone()).or_insert_with(|| {
                let menu = gio::Menu::new();
                order.push(title);
                let part = gio::Menu::new();
                menu.append_section(None, &part);
                (menu, part)
            });
            if separate && part.n_items() != 0 {
                *part = gio::Menu::new();
                menu.append_section(None, &*part);
            }
            part.clone()
        };
        for item in &next.items {
            let Some((title, separate)) = placement(&item.placement) else {
                continue;
            };
            let part = section(title, separate);
            let target = next.target(item);
            let tx = self.input.clone();
            let slot = Slot::new(&part, &item.node.to_string(), move || {
                let _ = tx.send(Action::Command(target, None));
            });
            slot.update(item);
            self.slots.insert(item.node, slot);
        }
        if self.policy.menu {
            let weak = self.window.downgrade();
            let id = u32::MAX;
            let slot = Slot::new(&section("File".into(), true), &id.to_string(), move || {
                if let Some(window) = weak.upgrade() {
                    window.close();
                }
            });
            slot.label("Close Window", self.policy.close.as_ref());
            self.slots.insert(id, slot);
        }
        if let Some(actions) = &self.workspace {
            let part = section("View".into(), true);
            let reset = actions.clone();
            let slot = Slot::new(&part, &RESET_PANES.to_string(), move || reset.reset());
            slot.label("Reset Pane Widths", None);
            slot.button.set_sensitive(actions.active());
            self.slots.insert(RESET_PANES, slot);
            let editor = actions.clone();
            let slot = Slot::new(&part, &FOCUS_EDITOR.to_string(), move || {
                editor.focus();
            });
            slot.button.set_sensitive(actions.available());
            let key = Chord::authored("Control+3")
                .filter(|key| self.policy.close.as_ref() != Some(key))
                .filter(|key| !next.items.iter().any(|item| item.keys.contains(key)));
            slot.label("Focus Editor", key.as_ref());
            self.slots.insert(FOCUS_EDITOR, slot);
        }
        order.sort_by_key(|title| match title.as_str() {
            "Application" => 0,
            "File" => 1,
            "Edit" => 2,
            "View" => 3,
            "Go" => 4,
            "Window" => 6,
            "Help" => 7,
            _ => 5,
        });
        for title in order {
            model.append_submenu(Some(&title), &sections[&title].0);
        }
        self.bar.set_menu_model(Some(&model));
        for (id, slot) in &self.slots {
            if !self.bar.add_child(&slot.button, &id.to_string()) {
                eprintln!("Could not attach a desktop menu item");
            }
        }
        self.bar.set_visible(model.n_items() != 0);
    }

    pub fn update(&mut self, next: Bindings, widgets: &HashMap<Target, Native>, modal: bool) {
        self.bar.set_sensitive(!modal);
        for item in &next.items {
            if let Some(n) = widgets.get(&next.target(item)) {
                let hints = item
                    .keys
                    .iter()
                    .map(Chord::label)
                    .collect::<Vec<_>>()
                    .join(" ");
                n.widget.update_property(&[Property::KeyShortcuts(&hints)]);
                n.widget
                    .set_tooltip_text((!item.help.is_empty()).then_some(item.help.as_str()));
            }
        }
        if let Some(actions) = &self.workspace {
            if let Some(slot) = self.slots.get(&RESET_PANES) {
                slot.button.set_sensitive(actions.active());
            }
            if let Some(slot) = self.slots.get(&FOCUS_EDITOR) {
                slot.button.set_sensitive(actions.available());
            }
        }
        if *self.shown.borrow() == next {
            return;
        }
        let previous = self.shown.replace(next.clone());
        if modal {
            self.bar.set_visible(false);
            return;
        }
        if previous.visit != next.visit
            || previous.items.len() != next.items.len()
            || previous
                .items
                .iter()
                .zip(&next.items)
                .any(|(a, b)| previous.target(a) != next.target(b) || a.placement != b.placement)
        {
            self.rebuild(&next);
        } else {
            for (old, item) in previous.items.iter().zip(&next.items) {
                if old == item {
                    continue;
                }
                if let Some(slot) = self.slots.get(&item.node) {
                    slot.update(item);
                }
            }
        }
    }
}
