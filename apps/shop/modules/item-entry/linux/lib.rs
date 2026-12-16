use super::api::item_entry::{Events, Implementation, Props};
use exact_linux::desktop::views::gtk::{self, prelude::*};

pub struct ItemEntry {
    entry: gtk::Entry,
    handler: Option<gtk::glib::SignalHandlerId>,
}

impl Implementation for ItemEntry {
    fn new(events: Events) -> Self {
        let entry = gtk::Entry::new();
        let handler = entry.connect_activate(move |field| {
            events.emit_entered(field.text().into());
        });
        Self {
            entry,
            handler: Some(handler),
        }
    }

    fn widget(&self) -> gtk::Widget {
        self.entry.clone().upcast()
    }

    fn update(&mut self, props: Props) {
        self.entry.set_placeholder_text(Some(&props.prompt));
        self.entry
            .update_property(&[gtk::accessible::Property::Label(&props.prompt)]);
    }
}

impl Drop for ItemEntry {
    fn drop(&mut self) {
        if let Some(handler) = self.handler.take() {
            self.entry.disconnect(handler);
        }
    }
}
