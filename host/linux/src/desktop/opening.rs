//! Only the collection worker can supply a frame that makes the window ready.
use super::*;
use std::time::Duration;

pub(super) enum Collection {
    Device,
    #[cfg(feature = "account")]
    Account(Rc<glib::WeakRef<Window>>),
}

#[derive(Clone, Default)]
pub(super) enum Screen {
    #[default]
    Fixed,
    Waiting,
    #[cfg(feature = "account")]
    Active(std::sync::Weak<()>),
}

impl Screen {
    pub(super) fn expired(&self) -> bool {
        match self {
            #[cfg(feature = "account")]
            Self::Active(screen) => screen.upgrade().is_none(),
            _ => false,
        }
    }
}

pub(super) struct Opening {
    status: gtk4::Box,
    message: &'static str,
    screen: RefCell<Screen>,
    delay: Cell<Option<glib::JoinHandle<()>>>,
}

impl Opening {
    fn new(root: &gtk4::Overlay, message: &'static str) -> Self {
        let status = gtk4::Box::builder()
            .accessible_role(gtk4::AccessibleRole::Status)
            .halign(gtk4::Align::Center)
            .valign(gtk4::Align::Center)
            .can_target(false)
            .visible(false)
            .build();
        // A label with the status role loses its accessible name on GTK 4.14.
        status.append(&Label::new(Some(message)));
        root.add_overlay(&status);
        let opening = Self {
            status,
            message,
            screen: RefCell::default(),
            delay: Cell::default(),
        };
        opening.mount(&Screen::Waiting);
        opening
    }

    fn mount(&self, screen: &Screen) -> bool {
        if screen.expired() {
            return false;
        }
        let previous = self.screen.replace(screen.clone());
        if matches!(screen, Screen::Waiting) {
            if !matches!(previous, Screen::Waiting) {
                self.start();
            }
        } else {
            self.stop();
        }
        true
    }

    fn start(&self) {
        let status = self.status.clone();
        let message = self.message;
        self.delay.set(Some(glib::spawn_future_local(async move {
            glib::timeout_future(Duration::from_millis(200)).await;
            // The status may still be absent from the accessibility tree on first show.
            if let Some(window) = status.root().and_downcast::<Window>() {
                status.set_visible(true);
                window.announce(message, gtk4::AccessibleAnnouncementPriority::Medium);
            }
        })));
    }

    fn stop(&self) {
        if let Some(delay) = self.delay.take() {
            delay.abort();
            self.status.set_visible(false);
        }
    }
}

impl GroundData {
    pub(super) fn start_collection(
        &self,
        collection: Option<Collection>,
        _window: &Window,
        root: &gtk4::Overlay,
    ) {
        let message = match collection {
            None => return,
            Some(Collection::Device) => "Opening collection…",
            #[cfg(feature = "account")]
            Some(Collection::Account(target)) => {
                target.set(Some(_window));
                "Opening account…"
            }
        };
        self.opening.get_or_init(|| Opening::new(root, message));
    }

    pub(super) fn stop_opening(&self) {
        if let Some(opening) = self.opening.get() {
            opening.stop();
        }
    }

    // An account can retire after projection but before the frame clock fires.
    pub(super) fn can_present(&self) -> bool {
        self.opening.get().is_none_or(|opening| {
            let screen = opening.screen.borrow();
            !matches!(*screen, Screen::Waiting) && !screen.expired()
        })
    }

    pub(super) async fn retry_opening(
        &self,
        choice: impl std::future::Future<Output = bool>,
    ) -> bool {
        self.stop_opening();
        if !choice.await {
            return false;
        }
        if let Some(opening) = self.opening.get() {
            opening.start();
        }
        true
    }
}

impl WindowState {
    pub(super) fn mount_collection(&mut self, _frame: &Frame) -> bool {
        #[cfg(feature = "account")]
        let screen = &_frame.screen;
        #[cfg(not(feature = "account"))]
        let screen = &Screen::Fixed;
        let ground = self.ground.imp();
        if let Some(opening) = ground.opening.get() {
            if !opening.mount(screen) {
                return false;
            }
        }
        if matches!(screen, Screen::Waiting) {
            ground.aim.take();
            ground.pending.take();
            ground.node.take();
            ground.shapes.borrow_mut().clear();
            self.return_to = None;
            gtk4::prelude::GtkWindowExt::set_focus(&self.window, None::<&Widget>);
        }
        true
    }
}

#[cfg(test)]
#[path = "opening_tests.rs"]
mod tests;
