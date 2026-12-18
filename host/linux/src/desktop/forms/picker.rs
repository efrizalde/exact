//! Keep a date or wall time local to the dialog until the user confirms it.
use super::*;
use exact_core_engine::forms::Picker;
use gtk4::{Calendar, Orientation};

#[derive(Default)]
struct Display {
    field: Option<Arc<Picker>>,
    dialog: glib::WeakRef<Window>,
    chooser: Option<Rc<files::Chooser>>,
}

impl Display {
    fn close(&self) {
        if let Some(chooser) = &self.chooser {
            chooser.cancel();
        }
        if let Some(window) = self.dialog.upgrade() {
            window.destroy();
        }
        self.dialog.set(None);
    }
}

pub(in crate::desktop) struct Field {
    pub button: Button,
    display: Rc<RefCell<Display>>,
}

impl Field {
    pub(in crate::desktop) fn new(target: Target, tx: Sender<Action>) -> Self {
        let button = Button::new();
        let display = Rc::new(RefCell::new(Display::default()));
        let owner = display.clone();
        button.connect_unmap(move |_| owner.borrow().close());
        let owner = display.clone();
        button.connect_clicked(move |button| {
            if !button.is_sensitive() || !button.is_mapped() {
                return;
            }
            let Some(parent) = button.root().and_downcast::<Window>() else {
                return;
            };
            if owner
                .borrow()
                .dialog
                .upgrade()
                .is_some_and(|d| d.is_visible())
            {
                return;
            }
            let Some(field) = owner.borrow().field.clone() else {
                return;
            };
            if let Some(chooser) = owner.borrow().chooser.clone() {
                chooser.open(&parent, field, target, tx.clone());
                return;
            }
            let dialog = draft(&parent, field, target, tx.clone());
            owner.borrow().dialog.set(Some(&dialog));
            dialog.present();
        });
        Self { button, display }
    }

    pub(in crate::desktop) fn update(&self, control: &Control, field: &Arc<Picker>) {
        let mut current = self.display.borrow_mut();
        if !control.enabled
            || !current
                .field
                .as_ref()
                .is_some_and(|old| Arc::ptr_eq(old, field))
        {
            current.close();
            current.field = control.enabled.then(|| field.clone());
            current.chooser = field
                .file
                .as_ref()
                .map(|_| Rc::new(files::Chooser::new(&self.button)));
        }
        if let Some(chooser) = &current.chooser {
            chooser.update(&control.name);
            return;
        }
        drop(current);
        let hint = if field.kind == Kind::Date {
            "Choose date"
        } else {
            "Choose time"
        };
        let caption = if field.value.is_empty() {
            hint
        } else {
            &field.value
        };
        let name = if control.name.is_empty() {
            hint
        } else {
            &control.name
        };
        if self.button.label().as_deref() != Some(caption) {
            self.button.set_label(caption);
            self.button
                .reset_relation(gtk4::AccessibleRelation::LabelledBy);
        }
        self.button.update_property(&[
            Property::Label(name),
            Property::Description(caption),
            Property::HasPopup(true),
        ]);
    }
}

fn limits(field: &Picker) -> String {
    match (field.min.as_deref(), field.max.as_deref()) {
        (Some(lo), Some(hi)) if lo > hi => format!("From {lo} through midnight to {hi}"),
        (Some(lo), Some(hi)) => format!("From {lo} to {hi}"),
        (Some(lo), None) => format!("From {lo}"),
        (None, Some(hi)) => format!("Up to {hi}"),
        _ => String::new(),
    }
}

fn draft(parent: &Window, field: Arc<Picker>, target: Target, tx: Sender<Action>) -> Window {
    let date = field.kind == Kind::Date;
    let (title, format) = if date {
        ("Choose date", "YYYY-MM-DD")
    } else {
        ("Choose time", "HH:mm")
    };
    let body = gtk4::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();
    let window = Window::builder()
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .title(title)
        .child(&body)
        .build();
    let input = Entry::builder()
        .text(&field.value)
        .placeholder_text(format)
        .activates_default(true)
        .build();
    let help = limits(&field);
    let label = if help.is_empty() {
        format.to_owned()
    } else {
        format!("{format}   {help}")
    };
    body.append(&Label::new(Some(&label)));
    input.update_property(&[Property::Label(if date { "Date" } else { "Time" })]);
    input.update_property(&[Property::Description(&label)]);
    body.append(&input);

    let confirm = Button::with_label("Apply");
    let update = {
        let field = field.clone();
        let confirm = confirm.clone();
        move |input: &Entry| {
            let value = input.text();
            let invalid = !value.is_empty() && !field.accepts(&value);
            if invalid {
                input.add_css_class("error");
            } else {
                input.remove_css_class("error");
            }
            input.update_state(&[gtk4::accessible::State::Invalid(if invalid {
                gtk4::AccessibleInvalidState::True
            } else {
                gtk4::AccessibleInvalidState::False
            })]);
            confirm.set_sensitive(!value.is_empty() && !invalid);
        }
    };
    update(&input);
    input.connect_changed(update);
    if date {
        body.append(&calendar(&input));
    } else {
        body.append(&clock(&input));
    }

    let buttons = gtk4::Box::new(Orientation::Horizontal, 8);
    let now = Button::with_label(if date { "Today" } else { "Now" });
    let value = input.clone();
    now.connect_clicked(move |_| {
        if let Ok(t) = glib::DateTime::now_local() {
            value.set_text(&if date {
                format!("{:04}-{:02}-{:02}", t.year(), t.month(), t.day_of_month())
            } else {
                format!("{:02}:{:02}", t.hour(), t.minute())
            });
        }
    });
    let clear = Button::with_label("Clear");
    clear.set_sensitive(!field.value.is_empty());
    let cancel = Button::with_label("Cancel");
    cancel.set_hexpand(true);
    cancel.set_halign(gtk4::Align::End);
    confirm.add_css_class("suggested-action");
    for button in [&now, &clear, &cancel, &confirm] {
        buttons.append(button);
    }
    body.append(&buttons);
    let dialog = window.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(dialog) = dialog.upgrade() {
            dialog.close();
        }
    });
    let keys = gtk4::EventControllerKey::new();
    let dialog = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key != gdk::Key::Escape {
            return glib::Propagation::Proceed;
        }
        if let Some(dialog) = dialog.upgrade() {
            dialog.close();
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
    for (button, clear) in [(&confirm, false), (&clear, true)] {
        let dialog = window.downgrade();
        let input = input.downgrade();
        let tx = tx.clone();
        let field = field.clone();
        button.connect_clicked(move |_| {
            let Some(dialog) = dialog.upgrade().filter(|w| w.is_visible()) else {
                return;
            };
            let Some(input) = input.upgrade() else { return };
            let value = if clear {
                String::new()
            } else {
                input.text().to_string()
            };
            if !clear && (value.is_empty() || !field.accepts(&value)) {
                return;
            }
            dialog.close();
            if value != field.value {
                let _ = tx.send(Action::Pick(target, field.clone(), value));
            }
        });
    }
    window.set_default_widget(Some(&confirm));
    input.grab_focus();
    window
}

fn calendar(input: &Entry) -> Calendar {
    let calendar = Calendar::new();
    let syncing = Rc::new(Cell::new(false));
    let writing = syncing.clone();
    let show = {
        let cal = calendar.downgrade();
        move |input: &Entry| {
            let text = input.text();
            if writing.get() || text.len() != 10 {
                return;
            }
            // Noon UTC is only a carrier for the civil components. Never
            // turn local midnight into an instant, even on a skipped day.
            if let (Some(cal), Ok(day)) = (
                cal.upgrade(),
                glib::DateTime::from_iso8601(&format!("{text}T12:00:00Z"), None),
            ) {
                writing.set(true);
                cal.select_day(&day);
                writing.set(false);
            }
        }
    };
    show(input);
    input.connect_changed(show);
    let input = input.downgrade();
    calendar.connect_day_selected(move |cal| {
        if !syncing.get() {
            if let Some(input) = input.upgrade() {
                syncing.set(true);
                input.set_text(&format!(
                    "{:04}-{:02}-{:02}",
                    cal.year(),
                    cal.month() + 1,
                    cal.day()
                ));
                syncing.set(false);
            }
        }
    });
    calendar
}

fn clock(input: &Entry) -> gtk4::Box {
    let choices = |count, name| {
        let labels = (0..count).map(|n| format!("{n:02}")).collect::<Vec<_>>();
        let list = DropDown::from_strings(&labels.iter().map(String::as_str).collect::<Vec<_>>());
        list.update_property(&[Property::Label(name)]);
        list.set_hexpand(true);
        list
    };
    let hours = choices(24, "Hour");
    let minutes = choices(60, "Minute");
    let row = gtk4::Box::new(Orientation::Horizontal, 6);
    row.append(&hours);
    row.append(&Label::new(Some(":")));
    row.append(&minutes);
    let syncing = Rc::new(Cell::new(false));
    let writing = syncing.clone();
    let show = {
        let (h, m) = (hours.clone(), minutes.clone());
        move |input: &Entry| {
            if writing.get() {
                return;
            }
            let n = exact_core_plan::clock_minutes(&input.text()).map(u32::from);
            writing.set(true);
            h.set_selected(n.map_or(gtk4::INVALID_LIST_POSITION, |v| v / 60));
            m.set_selected(n.map_or(gtk4::INVALID_LIST_POSITION, |v| v % 60));
            writing.set(false);
        }
    };
    show(input);
    input.connect_changed(show);
    let input = input.downgrade();
    let changed = {
        let (h, m) = (hours.downgrade(), minutes.downgrade());
        move |_: &DropDown| {
            if syncing.get() {
                return;
            }
            if let (Some(input), Some(h), Some(m)) = (input.upgrade(), h.upgrade(), m.upgrade()) {
                let (hh, mm) = (h.selected(), m.selected());
                if hh < 24 && mm < 60 {
                    syncing.set(true);
                    input.set_text(&format!("{hh:02}:{mm:02}"));
                    syncing.set(false);
                }
            }
        }
    };
    hours.connect_selected_notify(changed.clone());
    minutes.connect_selected_notify(changed);
    row
}
