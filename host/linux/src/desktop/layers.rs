//! GTK projects the worker's menu stack into the window overlay. Native
//! scroll offsets are known only after GTK allocates each anchor.
use super::*;
use exact_core_engine::terminal_menus::Binding;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Command {
    binding: Binding,
    serial: u64,
}

impl Command {
    pub fn opens(&self) -> bool {
        !self.binding.hide
    }
    pub fn read(surface: &backend::Surface<'_>, node: u32) -> Option<Box<Self>> {
        let scene = surface.view.snapshot;
        let binding = surface
            .view
            .companion
            .menu_binding(scene, node, |n| surface.nav.covered(scene, n))?;
        // An outside click can dismiss one menu and open its sibling.
        // Only an item inside a menu depends on that stack's lifetime.
        let serial = if binding.parent.is_some() {
            surface.view.menus?.serial
        } else {
            0
        };
        Some(Box::new(Self { binding, serial }))
    }
}

#[derive(Default)]
pub(super) struct Stack {
    active: u64,
    serial: u64,
    bindings: Vec<Binding>,
}

impl Stack {
    pub fn read(surface: &backend::Surface<'_>, active: u64) -> Self {
        let Some(menus) = surface.view.menus else {
            return Self::default();
        };
        Self {
            active,
            serial: menus.serial,
            bindings: menus.stack.clone(),
        }
    }
}

struct Layer {
    root: Widget,
    opener: Widget,
    items: Vec<(Widget, bool)>,
}

#[derive(Default)]
struct Shown {
    stack: Stack,
    layers: Vec<Layer>,
    outside: bool,
}

impl Shown {
    fn dismiss(&self, tx: &Sender<Action>, depth: usize) {
        let _ = tx.send(Action::Dismiss(self.stack.active, self.stack.serial, depth));
    }

    fn key(&self, tx: &Sender<Action>, key: gdk::Key) -> bool {
        let Some(top) = self.layers.last() else {
            return false;
        };
        let depth = self.layers.len() - 1;
        let at = top.items.iter().position(|(w, _)| w.has_focus());
        let len = top.items.len();
        use gdk::Key as K;
        match key {
            K::Left | K::Escape => self.dismiss(tx, depth),
            K::Right => {
                if let Some((widget, true)) = at.and_then(|i| top.items.get(i)) {
                    if let Some(button) = widget.downcast_ref::<Button>() {
                        button.emit_clicked();
                    }
                }
            }
            K::Tab | K::ISO_Left_Tab => self.dismiss(tx, 0),
            K::Down | K::Up | K::Home | K::End if len > 0 => {
                let next = match key {
                    K::Down => at.map_or(0, |i| (i + 1) % len),
                    K::Up => (at.unwrap_or(0) + len - 1) % len,
                    K::Home => 0,
                    _ => len - 1,
                };
                top.items[next].0.grab_focus();
            }
            _ => return false,
        }
        true
    }
}

pub(super) struct Display {
    pub root: gtk4::Overlay,
    shown: Rc<RefCell<Shown>>,
}

impl Display {
    pub fn new(root: &gtk4::Overlay, window: &Window, tx: Sender<Action>) -> Self {
        let shown = Rc::new(RefCell::new(Shown::default()));
        let state = shown.clone();
        root.connect_get_child_position(move |root, child| {
            let shown = state.borrow();
            let i = shown.layers.iter().position(|layer| &layer.root == child)?;
            let anchor = shown.layers[i].opener.compute_bounds(root)?;
            let rect =
                [anchor.x(), anchor.y(), anchor.width(), anchor.height()].map(|v| v.round() as i32);
            let w = child.width_request();
            let h = child.height_request();
            let size = (root.width() as u32, root.height() as u32);
            let (x, y) = shown.stack.bindings[i].place(rect, [w, h], size);
            Some(gdk::Rectangle::new(x, y, w, h))
        });
        let state = shown.clone();
        let send = tx.clone();
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, key, _, mods| {
            if !mods.intersects(gdk::ModifierType::ALT_MASK | gdk::ModifierType::CONTROL_MASK)
                && state.borrow().key(&send, key)
            {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        window.add_controller(keys);
        let state = shown.clone();
        let press = gtk4::GestureClick::new();
        press.set_button(0);
        press.set_propagation_phase(gtk4::PropagationPhase::Capture);
        press.connect_pressed(move |click, _, x, y| {
            let mut shown = state.borrow_mut();
            if shown.layers.is_empty() {
                return;
            }
            let hit = click
                .widget()
                .and_then(|w| w.pick(x, y, gtk4::PickFlags::DEFAULT));
            let inside = |w: &Widget| hit.as_ref().is_some_and(|h| h == w || h.is_ancestor(w));
            if !shown
                .layers
                .iter()
                .any(|l| inside(&l.root) || inside(&l.opener))
            {
                shown.outside = true;
                shown.dismiss(&tx, 0);
            }
        });
        window.add_controller(press);
        Self {
            root: root.clone(),
            shown,
        }
    }

    pub fn update(&self, stack: Stack, widgets: &HashMap<Target, Native>) -> Option<Widget> {
        let mut previous = self.shown.borrow_mut();
        if previous.layers.is_empty() && stack.bindings.is_empty() {
            return None;
        }
        let mut layers = Vec::new();
        let lookup = |o: exact_core_engine::terminal_menus::Occurrence| {
            widgets
                .get(&Target {
                    visit: stack.active,
                    node: o.node,
                    generation: o.generation,
                })
                .map(|n| n.widget.clone())
        };
        for b in &stack.bindings {
            let (Some(root), Some(opener)) = (lookup(b.root), lookup(b.opener)) else {
                *previous = Shown::default();
                return None;
            };
            let mut items = Vec::new();
            // Native button metrics reserve a minimum regardless of label length.
            // Measure unellipsized labels before the engine chooses a side.
            let mut width = root.width_request();
            let mut buttons = Vec::new();
            let mut child = root.first_child();
            while let Some(w) = child {
                child = w.next_sibling();
                let Some(button) = w.downcast_ref::<Button>() else {
                    continue;
                };
                if let Some(label) = button.child().and_downcast::<Label>() {
                    let layout = label.layout().copy();
                    layout.set_width(-1);
                    width = width.max(layout.pixel_size().0 + 24);
                }
                buttons.push(button.clone());
                if w.is_sensitive() {
                    items.push((
                        w.clone(),
                        w.accessible_role() == gtk4::AccessibleRole::MenuItem,
                    ));
                }
            }
            let extra = (width.min(self.root.width()) - root.width_request()).max(0);
            if extra > 0 {
                root.set_width_request(root.width_request() + extra);
                for button in buttons {
                    button.set_width_request(button.width_request() + extra);
                }
            }
            opener.update_state(&[gtk4::accessible::State::Expanded(Some(true))]);
            layers.push(Layer {
                root,
                opener,
                items,
            });
        }
        let old = &previous.stack.bindings;
        let focus = if old == &stack.bindings {
            None
        } else if old.starts_with(&stack.bindings) {
            let trigger = old[stack.bindings.len()].opener;
            let t = Target {
                visit: previous.stack.active,
                node: trigger.node,
                generation: trigger.generation,
            };
            widgets
                .get(&t)
                .filter(|_| !previous.outside)
                .map(|n| n.widget.clone())
        } else {
            layers
                .last()
                .and_then(|l| l.items.first())
                .map(|(w, _)| w.clone())
        };
        *previous = Shown {
            stack,
            layers,
            outside: false,
        };
        focus
    }
}
