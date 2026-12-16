//! The GTK session owns camera permissions and the lifetime of each preview.
mod portal;
mod stream;

use super::views::Events;
use crate::providers::Json;
use futures_util::StreamExt;
use gtk4::{gdk, glib};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub struct RequestCamera<T>(pub fn(bool) -> T);

impl<T: Into<Json> + 'static> RequestCamera<T> {
    pub fn encode(self) -> super::editor::Action {
        super::editor::Action::Camera(Box::new(move |allowed| (self.0)(allowed).into()))
    }
}

#[derive(Default, Clone)]
pub(super) struct Device(Rc<RefCell<Option<portal::Permission>>>);

impl Device {
    pub async fn authorize(&self, eligible: impl Fn() -> bool, valid: impl Fn() -> bool) -> bool {
        self.0.take();
        let Some(permission) = portal::Permission::request(eligible).await else {
            return false;
        };
        if !valid() {
            return false;
        }
        self.0.replace(Some(permission));
        true
    }

    pub fn start(
        &self,
        mode: Mode,
        events: Events,
        mut receive: impl FnMut(Events, Update) + 'static,
    ) -> Stream {
        let alive = Arc::new(AtomicBool::new(true));
        let events = events.source(alive.clone());
        let permission = self.0.take();
        let task = glib::spawn_future_local(async move {
            if !events.active() {
                return;
            }
            let fd = match permission {
                Some(access) => access.open().await,
                None => None,
            };
            if !events.active() {
                return;
            }
            let Some(fd) = fd else {
                receive(events, Update::Unavailable);
                return;
            };
            let mut frames = stream::open(fd, mode);
            while let Some(item) = frames.next().await {
                if !events.active() {
                    return;
                }
                let terminal = matches!(item, stream::Item::Barcode(_));
                receive(events.clone(), item.update());
                if terminal {
                    return;
                }
            }
            if events.active() {
                receive(events, Update::Unavailable);
            }
        });
        Stream { alive, task }
    }
}

pub enum Mode {
    Preview,
    Scan,
}

pub enum Update {
    Frame(gdk::MemoryTexture),
    Barcode(String),
    Unavailable,
}

pub struct Stream {
    alive: Arc<AtomicBool>,
    task: glib::JoinHandle<()>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        self.task.abort();
    }
}
