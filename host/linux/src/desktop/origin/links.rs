//! A queued click belongs to the destination and handler on the displayed control.
use super::*;
use exact_core_engine::TerminalNodeMeta;
use futures_channel::oneshot;
use std::sync::{Arc, Mutex};

#[derive(PartialEq, Eq)]
pub struct Link {
    href: String,
    handler_revision: Option<u64>,
}

type Addresses<'a> = std::cell::OnceCell<std::collections::HashSet<&'a str>>;

pub struct Request {
    link: Arc<Link>,
    answer: oneshot::Sender<Grant>,
}

impl Link {
    pub fn read(meta: &TerminalNodeMeta, revision: u64) -> Option<Arc<Self>> {
        Some(Arc::new(Self {
            href: meta.href.clone()?,
            handler_revision: meta.has_press.then_some(revision),
        }))
    }

    pub fn enabled<'a>(&self, plan: &'a exact_plan::Plan, addresses: &Addresses<'a>) -> bool {
        if self.href.starts_with('/') {
            return api::origin::local_path(&self.href)
                && (self.handler_revision.is_some() || plan.router.is_some());
        }
        addresses
            .get_or_init(|| api::origin::web_links(plan).collect())
            .contains(self.href.as_str())
    }

    pub fn request(self: &Arc<Self>, target: Target) -> (Action, oneshot::Receiver<Grant>) {
        let (answer, reply) = oneshot::channel();
        let request = Request {
            link: self.clone(),
            answer,
        };
        (Action::Link(target, request), reply)
    }

    pub fn activate(self: &Arc<Self>, button: &gtk4::Button, target: Target, tx: &Sender<Action>) {
        let (action, reply) = self.request(target);
        if tx.send(action).is_err() || self.handler_revision.is_some() || self.href.starts_with('/')
        {
            return;
        }
        let button = button.downgrade();
        glib::spawn_future_local(async move {
            let Ok(grant) = reply.await else { return };
            let Some(button) = button
                .upgrade()
                .filter(|b| b.is_mapped() && b.is_sensitive())
            else {
                return;
            };
            if let Some(window) = button.root().and_downcast::<Window>() {
                grant.submit(|url| entry::launch(url, Some(&window)));
            }
        });
    }
}

// A revision or account change can retire the display between approval and GTK submission.
// Serialize retirement with submission only. The desktop handles completion asynchronously.
#[derive(Default)]
pub(super) struct Launches(Option<Arc<Mutex<bool>>>);

impl Drop for Launches {
    fn drop(&mut self) {
        if let Some(live) = &self.0 {
            if let Ok(mut active) = live.lock() {
                *active = false;
            }
        }
    }
}

pub struct Grant {
    link: Arc<Link>,
    live: Arc<Mutex<bool>>,
}

impl Grant {
    pub fn submit(self, launch: impl FnOnce(&str)) {
        if let Ok(active) = self.live.try_lock() {
            if *active {
                launch(&self.link.href);
            }
        }
    }
}

impl Display {
    pub(super) fn follow(
        &mut self,
        engine: &mut Collecting,
        t: Target,
        request: Request,
    ) -> Result<(), String> {
        let Some(meta) = self.companion.nodes.get(&t.node) else {
            return Ok(());
        };
        let Request { link, answer } = request;
        if meta.href.as_deref() != Some(&link.href)
            || meta.has_press.then_some(self.scene.header.revision) != link.handler_revision
            || !engine.engine().posted_is_empty()
        {
            return Ok(());
        }
        if !link.enabled(engine.engine().plan(), &Default::default()) {
            return Ok(());
        }
        if meta.has_press || link.href.starts_with('/') {
            return self.shown(engine, t.generation, Event::Press { node: t.node });
        }
        let live = self
            .launches
            .0
            .get_or_insert_with(|| Arc::new(Mutex::new(true)));
        let _ = answer.send(Grant {
            link,
            live: live.clone(),
        });
        Ok(())
    }
}
