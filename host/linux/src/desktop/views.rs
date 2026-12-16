//! The GTK thread owns mounted children. The worker sees only their events.
use super::{Action, Sender, Target};
use crate::providers::{Address, Mounts, Services, ViewCommand};
pub use gtk4 as gtk;
use gtk4::prelude::*;
pub use qrcodegen;
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};

pub type Props = BTreeMap<String, String>;
pub type Factory = fn(Events) -> Box<dyn View>;

pub struct Bindings {
    pub package: &'static str,
    pub views: &'static [(&'static str, Factory)],
    pub present: Option<super::editor::Factory>,
}

pub trait View {
    fn child(&self) -> gtk::Widget;
    fn apply(&mut self, props: &Props) -> Result<(), String>;
    fn dispatch(&mut self, _name: &str, _fields: &crate::providers::Fields) -> Result<(), String> {
        Err("view has no commands".into())
    }
}

struct Lease {
    retired: Arc<AtomicBool>,
    mounted: AtomicBool,
    pending: AtomicUsize,
}

impl Lease {
    fn active(&self) -> bool {
        self.mounted.load(Ordering::Acquire) && !self.retired.load(Ordering::Acquire)
    }

    fn revoke(&self) {
        self.mounted.store(false, Ordering::Release);
    }
}

pub(super) struct Message {
    #[cfg(feature = "camera")]
    source: Option<Arc<AtomicBool>>,
    lease: Arc<Lease>,
    pub value: String,
}

impl Message {
    pub fn active(&self) -> bool {
        #[cfg(feature = "camera")]
        if self
            .source
            .as_ref()
            .is_some_and(|on| !on.load(Ordering::Acquire))
        {
            return false;
        }
        self.lease.active()
    }
}

impl Drop for Message {
    fn drop(&mut self) {
        self.lease.pending.fetch_sub(1, Ordering::AcqRel);
    }
}

struct Route {
    input: Sender<Action>,
    target: Target,
    lease: Arc<Lease>,
    session: Rc<str>,
}

#[derive(Clone)]
pub struct Events {
    route: Rc<Route>,
    #[cfg(feature = "camera")]
    camera: super::camera::Device,
    #[cfg(feature = "camera")]
    source: Option<Arc<AtomicBool>>,
}

#[cfg(feature = "camera")]
impl Events {
    pub(super) fn source(mut self, alive: Arc<AtomicBool>) -> Self {
        self.source = Some(alive);
        self
    }

    pub(super) fn active(&self) -> bool {
        self.route.lease.active()
            && self
                .source
                .as_ref()
                .is_none_or(|on| on.load(Ordering::Acquire))
    }

    pub fn camera(
        &self,
        mode: super::camera::Mode,
        receive: impl FnMut(Self, super::camera::Update) + 'static,
    ) -> super::camera::Stream {
        self.camera.start(mode, self.clone(), receive)
    }
}

impl Events {
    pub fn session(&self) -> &str {
        &self.route.session
    }

    fn new(
        input: Sender<Action>,
        target: Target,
        retired: Arc<AtomicBool>,
        session: Rc<str>,
        #[cfg(feature = "camera")] camera: super::camera::Device,
    ) -> Self {
        let lease = Arc::new(Lease {
            retired,
            mounted: AtomicBool::new(true),
            pending: AtomicUsize::new(0),
        });
        Self {
            route: Rc::new(Route {
                session,
                input,
                target,
                lease,
            }),
            #[cfg(feature = "camera")]
            camera,
            #[cfg(feature = "camera")]
            source: None,
        }
    }

    pub fn emit(&self, name: &str, arg: Option<serde_json::Value>) {
        let route = &self.route;
        let lease = &route.lease;
        if !lease.active()
            || lease
                .pending
                .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                    (n < 32).then_some(n + 1)
                })
                .is_err()
        {
            return;
        }
        let args: Vec<_> = arg.into_iter().collect();
        let message = Message {
            #[cfg(feature = "camera")]
            source: self.source.clone(),
            lease: lease.clone(),
            value: serde_json::json!({"exact:event":name,"args":args}).to_string(),
        };
        let _ = route.input.send(Action::Child(route.target, message));
    }
}

struct Entry {
    open: Factory,
    retired: Arc<AtomicBool>,
    #[cfg(feature = "camera")]
    device: super::camera::Device,
}

#[derive(Default)]
pub(super) struct Registry {
    mounts: Mounts,
    factories: BTreeMap<String, Entry>,
    #[cfg(feature = "camera")]
    pub cameras: BTreeMap<String, super::camera::Device>,
    pub session: Rc<str>,
}

impl Registry {
    pub fn bind(
        plan: &exact_plan::Plan,
        calls: &Services,
        factories: &[Bindings],
    ) -> Result<Self, String> {
        if !cfg!(exact_native) && !plan.views.is_empty() {
            return Err("Linux views require a native scene".into());
        }
        let mut registry = Self {
            mounts: calls.mounts.clone(),
            session: gtk::glib::uuid_string_random().as_str().into(),
            ..Self::default()
        };
        for row in &plan.views {
            let tag = plan.str(row.tag);
            let retired = calls.retirement(plan.str(row.package))?;
            let mut found = factories
                .iter()
                .filter(|binding| binding.package == plan.str(row.package))
                .flat_map(|binding| binding.views)
                .filter(|(key, _)| *key == tag);
            let (_, open) = found
                .next()
                .ok_or_else(|| format!("missing Linux view {tag}"))?;
            if found.next().is_some() {
                return Err(format!("ambiguous Linux view {tag}"));
            }
            let entry = Entry {
                open: *open,
                retired,
                #[cfg(feature = "camera")]
                device: registry
                    .cameras
                    .entry(plan.str(row.package).to_owned())
                    .or_default()
                    .clone(),
            };
            registry.factories.insert(tag.into(), entry);
        }
        Ok(registry)
    }

    pub fn mount(&self, tag: &str, target: Target, input: Sender<Action>) -> Result<Mount, String> {
        let entry = self
            .factories
            .get(tag)
            .ok_or_else(|| format!("unregistered GTK child {tag}"))?;
        let events = Events::new(
            input,
            target,
            entry.retired.clone(),
            self.session.clone(),
            #[cfg(feature = "camera")]
            entry.device.clone(),
        );
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
        frame.set_overflow(gtk::Overflow::Hidden);
        let mut mount = Mount {
            tag: tag.to_owned(),
            frame,
            previous: None,
            address: None,
            mounts: self.mounts.clone(),
            lease: events.route.lease.clone(),
            view: None,
        };
        if mount.lease.active() {
            match catch_unwind(AssertUnwindSafe(|| {
                let view = (entry.open)(events);
                let widget = view.child();
                widget.set_hexpand(true);
                widget.set_vexpand(true);
                mount.frame.append(&widget);
                view
            })) {
                Ok(view) => mount.view = Some(view),
                Err(_) => mount.failed(),
            }
        } else {
            mount.failed();
        }
        Ok(mount)
    }
}

pub(super) struct Mount {
    pub tag: String,
    pub frame: gtk::Box,
    lease: Arc<Lease>,
    previous: Option<String>,
    address: Option<Arc<Address>>,
    mounts: Mounts,
    view: Option<Box<dyn View>>,
}

impl Mount {
    pub fn apply(&mut self, raw: &str) -> Result<(), String> {
        let Some(view) = &mut self.view else {
            return Ok(());
        };
        if !self.lease.active() {
            self.failed();
        } else if self.previous.as_deref() != Some(raw) {
            let props: Props =
                serde_json::from_str(raw).map_err(|e| format!("invalid GTK properties: {e}"))?;
            let id = props.get("@exact:id");
            if self.address.as_ref().map(|a| &a.id) != id {
                self.address = id.map(|id| self.mounts.register(&self.tag, id));
            }
            match catch_unwind(AssertUnwindSafe(|| view.apply(&props))) {
                Ok(result) => result?,
                Err(_) => self.failed(),
            }
            self.previous = Some(raw.into());
        }
        Ok(())
    }

    pub fn dispatch(&mut self, command: &ViewCommand) -> bool {
        if !self.address.as_ref().is_some_and(|a| command.targets(a)) {
            return false;
        }
        if self.lease.active() && self.frame.is_mapped() && self.frame.is_sensitive() {
            if let Some(view) = &mut self.view {
                let sent = catch_unwind(AssertUnwindSafe(|| {
                    view.dispatch(&command.name, &command.fields)
                }));
                if !matches!(sent, Ok(Ok(()))) {
                    self.failed();
                }
            }
        }
        true
    }

    fn failed(&mut self) {
        self.lease.retired.store(true, Ordering::Release);
        self.disconnect();
        self.frame
            .append(&gtk::Label::new(Some("Native view unavailable")));
    }

    fn disconnect(&mut self) {
        self.address = None;
        self.lease.revoke();
        if let Some(view) = self.view.take() {
            if catch_unwind(AssertUnwindSafe(|| drop(view))).is_err() {
                self.lease.retired.store(true, Ordering::Release);
            }
        }
        if let Some(child) = self.frame.first_child() {
            self.frame.remove(&child);
        }
    }
}

impl Drop for Mount {
    fn drop(&mut self) {
        self.disconnect();
    }
}

#[test]
fn seeded_old_widget_cannot_answer_after_remount() {
    let (tx, rx) = std::sync::mpsc::channel();
    let target = Target {
        node: 5,
        visit: 1,
        generation: 3,
    };
    let retired = Arc::default();
    let old = Events::new(
        tx.clone(),
        target,
        Arc::clone(&retired),
        "owned".into(),
        #[cfg(feature = "camera")]
        Default::default(),
    );
    for _ in 0..33 {
        old.emit("entered", Some("old".into()));
    }
    let queued = rx.try_iter().collect::<Vec<_>>();
    assert_eq!(queued.len(), 32);
    old.route.lease.revoke();
    old.emit("entered", None);
    assert!(rx.try_recv().is_err());
    let new = Events::new(
        tx,
        target,
        retired.clone(),
        "owned".into(),
        #[cfg(feature = "camera")]
        Default::default(),
    );
    #[cfg(feature = "camera")]
    {
        let source = Arc::new(AtomicBool::new(true));
        let old_feed = new.clone().source(source.clone());
        old_feed.emit("scanned", Some("stale".into()));
        source.store(false, Ordering::Release);
        let Action::Child(_, stale) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert!(!stale.active());
        assert!(new.active());
    }
    new.emit("entered", Some("new".into()));
    let Action::Child(_, current) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(current.value, r#"{"args":["new"],"exact:event":"entered"}"#);
    assert!(current.active());
    for action in queued {
        assert!(matches!(action, Action::Child(_, message) if !message.active()));
    }
    retired.store(true, Ordering::Release);
    assert!(!current.active());
}
