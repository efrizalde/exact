//! One native menu item per displayed option (LLP 1231.000 D22).
use super::*;
pub(super) mod files;
pub(super) mod picker;
use exact_core_engine::forms::Choices;
use gtk4::{DropDown, ListItem, SignalListItemFactory, StringList};
use std::sync::Arc;

#[derive(Default)]
struct Display {
    frame: u64,
    choices: Option<Arc<Choices>>,
    applying: bool,
}

pub(super) struct Select {
    pub widget: DropDown,
    display: Rc<RefCell<Display>>,
}

impl Select {
    pub fn new(target: Target, tx: Sender<Action>) -> Self {
        let widget = DropDown::builder().build();
        let display = Rc::new(RefCell::new(Display::default()));
        let factory = SignalListItemFactory::new();
        factory.connect_setup(|_, object| {
            let row = object.downcast_ref::<ListItem>().unwrap();
            let label = Label::builder().xalign(0.).build();
            label.connect_map(|label| {
                if let Some(item) = label
                    .parent()
                    .filter(|w| w.accessible_role() == gtk4::AccessibleRole::ListItem)
                {
                    item.update_state(&[gtk4::accessible::State::Disabled(!label.is_sensitive())]);
                }
            });
            row.set_child(Some(&label));
        });
        let current = display.clone();
        factory.connect_bind(move |_, object| {
            let row = object.downcast_ref::<ListItem>().unwrap();
            let state = current.borrow();
            let Some(item) = state
                .choices
                .as_ref()
                .and_then(|c| c.options.get(row.position() as usize))
            else {
                return;
            };
            row.set_activatable(item.enabled);
            row.set_selectable(item.enabled);
            let label = row.child().and_downcast::<Label>().unwrap();
            row.set_accessible_label(&item.title);
            label.set_text(&item.title);
            label.set_sensitive(item.enabled);
        });
        widget.set_list_factory(Some(&factory));
        let current = display.clone();
        widget.connect_selected_notify(move |menu| {
            let state = current.borrow();
            if state.applying {
                return;
            }
            let Some(choices) = state.choices.as_ref() else {
                return;
            };
            let index = menu.selected() as usize;
            if Some(index) == choices.selected {
                return;
            }
            if let Some(choice) = choices
                .options
                .get(index)
                .filter(|c| c.enabled && menu.is_sensitive())
            {
                let _ = tx.send(Action::Choose(
                    target,
                    state.frame,
                    Box::new(choice.clone()),
                ));
            } else {
                let previous = choices.selected;
                drop(state);
                menu.set_selected(previous.map_or(gtk4::INVALID_LIST_POSITION, |i| i as u32));
            }
        });
        Self { widget, display }
    }

    pub fn update(&self, choices: Arc<Choices>, frame: u64, name: &str) {
        // The stock dropdown uses its current title as the accessible name.
        // Keep the authored name stable and expose the selection separately.
        if !name.is_empty() {
            self.widget
                .reset_relation(gtk4::AccessibleRelation::LabelledBy);
        }
        let title = choices
            .selected
            .map_or("", |i| choices.options[i].title.as_str());
        self.widget
            .update_property(&[Property::ValueText(title), Property::Description(title)]);
        let replace = self
            .display
            .borrow()
            .choices
            .as_ref()
            .is_none_or(|old| old.options != choices.options);
        let index = choices
            .selected
            .map_or(gtk4::INVALID_LIST_POSITION, |i| i as u32);
        let model = replace.then(|| {
            let titles = choices
                .options
                .iter()
                .map(|c| c.title.as_str())
                .collect::<Vec<_>>();
            StringList::new(&titles)
        });
        self.display.replace(Display {
            frame,
            choices: Some(choices),
            applying: true,
        });
        if let Some(model) = model {
            self.widget.set_model(Some(&model));
        }
        self.widget.set_selected(index);
        self.display.borrow_mut().applying = false;
    }
}

use exact_core_engine::forms::{ControlEdit, FormState};

pub(super) fn input(
    kind: Kind,
    target: Target,
    tx: Sender<Action>,
    applying: Rc<Cell<bool>>,
) -> Widget {
    match kind {
        Kind::Checkbox => {
            let button = gtk4::CheckButton::new();
            button.connect_toggled(move |_| {
                if !applying.get() {
                    let _ = tx.send(Action::Control(target, ControlEdit::Toggle));
                }
            });
            button.upcast()
        }
        Kind::Switch => {
            let switch = gtk4::Switch::new();
            switch.connect_state_set(move |_, _| {
                if applying.get() {
                    return glib::Propagation::Proceed;
                }
                let _ = tx.send(Action::Control(target, ControlEdit::Toggle));
                glib::Propagation::Stop
            });
            switch.upcast()
        }
        Kind::Range => scale(target, tx, applying).upcast(),
        _ => unreachable!(),
    }
}

fn scale(target: Target, tx: Sender<Action>, applying: Rc<Cell<bool>>) -> gtk4::Scale {
    let slider = gtk4::Scale::new(gtk4::Orientation::Horizontal, None::<&gtk4::Adjustment>);
    slider.set_draw_value(false);
    slider.set_round_digits(-1);
    // Leave scrolling to the list containing the range.
    for c in slider
        .observe_controllers()
        .iter::<glib::Object>()
        .flatten()
        .filter_map(|c| c.downcast::<gtk4::EventControllerScroll>().ok())
    {
        c.set_propagation_phase(gtk4::PropagationPhase::None);
    }
    let moving = Rc::new(Cell::new(false));
    let pending = Rc::new(Cell::new(None));
    let send = move |value, commit| {
        let _ = tx.send(Action::Control(
            target,
            ControlEdit::Adjust { value, commit },
        ));
    };
    {
        let moving = moving.clone();
        let pending = pending.clone();
        let send = send.clone();
        slider.connect_value_changed(move |scale| {
            if !applying.get() {
                let commit = !moving.get();
                pending.set((!commit).then(|| scale.value()));
                send(scale.value(), commit);
            }
        });
    }
    let events = gtk4::EventControllerLegacy::new();
    events.set_propagation_phase(gtk4::PropagationPhase::Capture);
    events.connect_event(move |_, event| {
        use gdk::EventType::*;
        match event.event_type() {
            ButtonPress | TouchBegin => {
                moving.set(true);
                pending.set(None);
            }
            ButtonRelease | TouchEnd | TouchCancel | GrabBroken => {
                moving.set(false);
                // A repaint can reconfigure the adjustment between motion and release.
                if let Some(value) = pending.take() {
                    if matches!(event.event_type(), ButtonRelease | TouchEnd) {
                        send(value, true);
                    }
                }
            }
            _ => {}
        }
        glib::Propagation::Proceed
    });
    slider.add_controller(events);
    slider
}

pub(super) fn apply(w: &Widget, form: &FormState) {
    match *form {
        FormState::Toggle { checked, mixed } => {
            if let Some(check) = w.downcast_ref::<gtk4::CheckButton>() {
                check.set_inconsistent(mixed);
                check.set_active(checked);
            } else if let Some(switch) = w.downcast_ref::<gtk4::Switch>() {
                switch.set_active(checked);
                switch.set_state(checked);
            }
        }
        FormState::Range {
            value,
            min,
            max,
            step,
        } => {
            let slider = w.downcast_ref::<gtk4::Scale>().unwrap();
            let step = step.unwrap_or_else(|| ((max - min) / 100.).max(f64::EPSILON));
            slider
                .adjustment()
                .configure(value, min, max, step, step * 10., 0.);
        }
    }
}
