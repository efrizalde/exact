//! Only the GTK thread owns companion windows (LLP 1231.000 D30).
use super::{super::worker::Action, Event, Inbox, Output, Row};
use futures_util::StreamExt;
use gtk4::{glib, prelude::*, subclass::prelude::*, Fixed, Label, Window};
use std::{cell::Cell, collections::BTreeMap, rc::Rc, sync::mpsc::Sender};

pub(in crate::desktop) struct Display {
    inbox: Inbox,
}

impl Display {
    pub(super) fn new(inbox: Inbox) -> Self {
        Self { inbox }
    }

    pub(in crate::desktop) async fn serve(mut self, tx: Sender<Action>) {
        let mut windows = BTreeMap::<String, Companion>::new();
        while let Some(output) = self.inbox.next().await {
            match output {
                Output::Show(id, rev, title, rows) => {
                    if rev == 0 && !windows.contains_key(&id) {
                        continue;
                    }
                    let window = windows
                        .entry(id.clone())
                        .or_insert_with(|| Companion::new(&title, id, &tx));
                    window.display(rev, rows);
                }
                Output::Close(id) => {
                    if windows.remove(&id).is_some_and(|w| !w.dismissed.get()) {
                        let _ = tx.send(Action::Activity(Event::Closed(id)));
                    }
                }
            }
        }
    }
}

glib::wrapper! {
    struct Content(ObjectSubclass<ContentData>)
        @extends Fixed, gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

#[derive(Default)]
struct ContentData {
    revision: Cell<u64>,
    painted: Cell<u64>,
}

#[glib::object_subclass]
impl ObjectSubclass for ContentData {
    const NAME: &'static str = "ExactActivityContent";
    type Type = Content;
    type ParentType = Fixed;
}
impl ObjectImpl for ContentData {}
impl FixedImpl for ContentData {}
impl WidgetImpl for ContentData {
    fn snapshot(&self, snapshot: &gtk4::Snapshot) {
        self.parent_snapshot(snapshot);
        self.painted.set(self.revision.get());
    }
}

struct Companion {
    window: Window,
    layout: Content,
    labels: Vec<Label>,
    dismissed: Rc<Cell<bool>>,
}

impl Drop for Companion {
    fn drop(&mut self) {
        if !self.dismissed.get() {
            self.window.destroy();
        }
    }
}

impl Companion {
    fn new(title: &str, id: String, tx: &Sender<Action>) -> Self {
        let layout: Content = glib::Object::new();
        layout.set_size_request(380, 128);
        layout.set_margin_start(16);
        layout.set_margin_top(16);
        layout.set_margin_end(16);
        layout.set_margin_bottom(16);
        let window = Window::builder().title(title).child(&layout).build();
        let bar = gtk4::HeaderBar::new();
        let heading = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let label = Label::new(Some(title));
        label.add_css_class("title");
        heading.append(&label);
        let lifetime = Label::new(Some("Closes when the app session ends"));
        lifetime.add_css_class("subtitle");
        heading.append(&lifetime);
        bar.set_title_widget(Some(&heading));
        window.set_titlebar(Some(&bar));
        let dismissed = Rc::new(Cell::new(false));
        let closed = dismissed.clone();
        let close = tx.clone();
        let key = id.clone();
        window.connect_close_request(move |_| {
            closed.set(true);
            let _ = close.send(Action::Activity(Event::Closed(key.clone())));
            glib::Propagation::Proceed
        });
        let output = tx.clone();
        let content = layout.downgrade();
        let stopped = dismissed.clone();
        gtk4::prelude::WidgetExt::realize(&window);
        if let Some(clock) = window.frame_clock() {
            clock.connect_after_paint(move |_| {
                let Some(layout) = content.upgrade() else {
                    return;
                };
                let content = layout.imp();
                let painted = content.painted.replace(0);
                if painted != 0
                    && content.revision.get() == painted
                    && !stopped.get()
                    && layout.is_mapped()
                {
                    content.revision.set(0);
                    let _ = output.send(Action::Activity(Event::Drawn(id.clone(), painted)));
                }
            });
        }
        Self {
            window,
            layout,
            labels: Vec::new(),
            dismissed,
        }
    }
    fn display(&mut self, revision: u64, rows: Vec<Row>) {
        if self.dismissed.get() {
            return;
        }
        for old in self.labels.drain(rows.len().min(self.labels.len())..) {
            self.layout.remove(&old);
        }
        for (i, Row { text, rect }) in rows.into_iter().enumerate() {
            if i == self.labels.len() {
                let label = Label::new(None);
                label.set_xalign(0.);
                self.layout.put(&label, 0., 0.);
                self.labels.push(label);
            }
            let label = &self.labels[i];
            if label.label() != text {
                label.set_label(&text);
            }
            label.set_size_request(rect.w, rect.h);
            self.layout
                .move_(label, f64::from(rect.x), f64::from(rect.y));
        }
        self.layout.imp().revision.set(revision);
        self.layout.queue_draw();
        if !self.window.is_visible() {
            self.window.present();
        }
    }
}
