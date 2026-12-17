//! Session-local GTK drag and drop (LLP 1231.000 D21).
mod provider;
use super::*;
use exact_core_engine::{
    drag::{DragSource, DropReceiver, LocalDrag},
    CoreEngine,
};
use futures_channel::oneshot;
use gtk4::{gdk::DragAction, graphene::Point};
use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc,
};

#[derive(Clone)]
pub(super) struct Site {
    pub(super) source: Option<DragSource>,
    receiver: Option<DropReceiver>,
}
impl Site {
    pub fn read(engine: &CoreEngine, node: u32, kind: Kind) -> Option<Box<Self>> {
        if !matches!(
            kind,
            Kind::Pressable | Kind::Button | Kind::Box | Kind::Scroll
        ) {
            return None;
        }
        let source = engine.drag_source(node);
        let receiver = engine.drop_receiver(node);
        (source.is_some() || receiver.is_some()).then(|| Box::new(Self { source, receiver }))
    }
}

pub(super) enum Event {
    Begin {
        id: u64,
        frame: u64,
        target: Target,
        source: DragSource,
        answer: oneshot::Sender<bool>,
    },
    Release {
        id: u64,
        frame: u64,
        target: Target,
        receiver: DropReceiver,
        point: [f64; 4],
        open: Arc<Permission>,
        answer: oneshot::Sender<bool>,
    },
    Preview {
        id: u64,
        frame: u64,
        target: Target,
        path: Vec<(DropReceiver, [f64; 4])>,
    },
    Exit(u64),
    End(u64),
    Close,
}

impl Event {
    pub fn current(&self, receipt: u64, live: impl Fn(Target) -> bool) -> bool {
        match self {
            Self::Begin { frame, target, .. }
            | Self::Preview { frame, target, .. }
            | Self::Release { frame, target, .. } => *frame == receipt && live(*target),
            Self::Exit(_) | Self::End(_) | Self::Close => true,
        }
    }
}

#[derive(Default)]
pub(super) struct Session(Option<(u64, LocalDrag)>);
impl Session {
    pub fn active(&self) -> bool {
        self.0.is_some()
    }
    pub fn apply(&mut self, engine: &mut CoreEngine, event: Event) -> Result<(), String> {
        match event {
            Event::Begin {
                id, source, answer, ..
            } => {
                if !self.active() {
                    self.0 = engine.begin_drag(&source)?.map(|drag| (id, drag));
                    let _ = answer.send(self.active());
                }
            }
            Event::Release {
                id,
                receiver,
                point,
                open,
                answer,
                ..
            } => {
                if let Some((_, drag)) = self.0.as_mut().filter(|(key, _)| *key == id) {
                    let accepted = engine.drop_item_if(drag, &receiver, point, || {
                        !answer.is_canceled() && open.claim()
                    })?;
                    let _ = answer.send(accepted);
                }
            }
            Event::Preview { id, path, .. } => {
                if let Some((_, drag)) = self.0.as_mut().filter(|(key, _)| *key == id) {
                    engine.preview_drag(drag, &path)?;
                }
            }
            Event::Exit(id) => {
                if let Some((_, drag)) = self.0.as_mut().filter(|(key, _)| *key == id) {
                    engine.preview_drag(drag, &[])?;
                }
            }
            Event::End(id) if self.0.as_ref().is_none_or(|(key, _)| *key != id) => {}
            Event::Close | Event::End(_) => {
                if let Some((_, drag)) = self.0.take() {
                    engine.end_drag(drag)?;
                }
            }
        }
        Ok(())
    }
}

struct Hit {
    target: Target,
    widget: glib::WeakRef<Widget>,
    site: Site,
    enabled: bool,
}
struct Aim {
    id: u64,
    target: Target,
    receiver: DropReceiver,
    point: [f64; 4],
    path: Vec<(DropReceiver, [f64; 4])>,
}

struct Held {
    pending: Option<Arc<Permission>>,
    hover: Option<(gdk::Drop, f64, f64)>,
    preview: Option<(u64, Vec<(DropReceiver, [f64; 4])>)>,
    id: u64,
    drag: gdk::Drag,
    source: DragSource,
}
struct Display {
    photos: api::photos::Photos,
    frame: Cell<u64>,
    serial: Cell<u64>,
    sites: RefCell<Vec<Hit>>,
    held: RefCell<Option<Held>>,
    tx: Sender<Action>,
}
pub(super) struct Controller(Rc<Display>);

impl Display {
    fn send(&self, event: Event) {
        let _ = self.tx.send(Action::Transfer(Box::new(event)));
    }

    fn hits(sites: &[Hit], root: &Widget, x: f64, y: f64) -> Vec<(usize, Widget)> {
        let picked = root.pick(x, y, gtk4::PickFlags::INSENSITIVE);
        std::iter::successors(picked, |w| w.parent())
            .filter_map(|w| {
                let i = sites
                    .iter()
                    .position(|site| site.widget.upgrade().as_ref() == Some(&w))?;
                Some((i, w))
            })
            .collect()
    }

    fn owns(&self, drop: &gdk::Drop) -> bool {
        self.held
            .borrow()
            .as_ref()
            .is_some_and(|h| drop.drag().as_ref() == Some(&h.drag))
    }

    fn aim(&self, root: &Widget, drop: &gdk::Drop, x: f64, y: f64) -> Option<Aim> {
        if !self.owns(drop) || !drop.actions().contains(DragAction::COPY) {
            return None;
        }
        let held = self.held.borrow();
        let held = held.as_ref()?;
        let mut path = Vec::new();
        let mut chosen = None;
        let sites = self.sites.borrow();
        for (i, w) in Self::hits(&sites, root, x, y) {
            let hit = &sites[i];
            let Some(receiver) = &hit.site.receiver else {
                continue;
            };
            let p = root.compute_point(&w, &Point::new(x as f32, y as f32))?;
            let point = [x, y, f64::from(p.x()), f64::from(p.y())];
            let inside = hit.enabled && w.contains(point[2], point[3]);
            if receiver.declared() && chosen.is_none() {
                if !inside || !receiver.accepts(&held.source) {
                    return None;
                }
                chosen = Some((hit.target, receiver.clone(), point));
            }
            if inside {
                path.push((receiver.clone(), point));
            }
        }
        let (target, receiver, point) = chosen?;
        Some(Aim {
            id: held.id,
            target,
            receiver,
            point,
            path,
        })
    }

    fn status(&self, root: &Widget, drop: &gdk::Drop, x: f64, y: f64) -> DragAction {
        let aim = self.aim(root, drop, x, y);
        let mut held = self.held.borrow_mut();
        let Some(h) = held
            .as_mut()
            .filter(|h| h.pending.is_none() && drop.drag().as_ref() == Some(&h.drag))
        else {
            return DragAction::empty();
        };
        h.hover = Some((drop.clone(), x, y));
        let action = if aim.is_some() {
            DragAction::COPY
        } else {
            DragAction::empty()
        };
        if let Some(aim) = aim.filter(|a| a.path.iter().any(|(site, _)| site.observes())) {
            let frame = self.frame.get();
            if h.preview
                .as_ref()
                .is_none_or(|(f, p)| *f != frame || *p != aim.path)
            {
                h.preview = Some((frame, aim.path.clone()));
                self.send(Event::Preview {
                    id: h.id,
                    frame,
                    target: aim.target,
                    path: aim.path,
                });
            }
        } else if h.preview.take().is_some() {
            self.send(Event::Exit(h.id));
        }
        action
    }

    // Scrolling and a listener's own writes can move or revoke a target
    // without another native motion event.
    fn watch(self: &Rc<Self>, root: &Widget, id: u64) {
        let ui = self.clone();
        root.add_tick_callback(move |root, _| {
            let hover = {
                let held = ui.held.borrow();
                let Some(h) = held.as_ref().filter(|h| h.id == id && h.pending.is_none()) else {
                    return glib::ControlFlow::Break;
                };
                h.hover.clone()
            };
            if let Some((drop, x, y)) = hover {
                let action = ui.status(root, &drop, x, y);
                if action
                    != drop
                        .drag()
                        .map_or(DragAction::empty(), |d| d.selected_action())
                {
                    drop.status(action, action);
                }
            }
            glib::ControlFlow::Continue
        });
    }

    fn lift(self: &Rc<Self>, root: &gtk4::Overlay) {
        let controller = gtk4::DragSource::new();
        controller.set_actions(DragAction::COPY);
        controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let ready = Rc::new(RefCell::new(None));
        let ui = self.clone();
        let preparing = ready.clone();
        controller.connect_prepare(move |controller, x, y| {
            if ui.held.borrow().is_some() {
                return None;
            }
            let sites = ui.sites.borrow();
            let (i, _) = Self::hits(&sites, &controller.widget()?, x, y)
                .into_iter()
                .find(|(i, _)| sites[*i].site.source.is_some())?;
            let hit = &sites[i];
            if !hit.enabled {
                return None;
            }
            let source = hit.site.source.clone()?;
            let public = provider::prepare(source.public(), &ui.photos)?;
            preparing.replace(Some((ui.frame.get(), hit.target, source)));
            Some(public)
        });
        let ui = self.clone();
        controller.connect_drag_begin(move |controller, drag| {
            let Some((frame, target, source)) = ready.take() else {
                controller.drag_cancel();
                return;
            };
            let id = ui.serial.get() + 1;
            ui.serial.set(id);
            ui.held.replace(Some(Held {
                pending: None,
                hover: None,
                preview: None,
                id,
                drag: drag.clone(),
                source: source.clone(),
            }));
            let (answer, result) = oneshot::channel();
            if let Some(root) = controller.widget() {
                ui.watch(&root, id);
            }
            ui.send(Event::Begin {
                id,
                frame,
                target,
                source,
                answer,
            });
            let current = controller.downgrade();
            let drag = drag.clone();
            glib::spawn_future_local(async move {
                if !result.await.unwrap_or(false) {
                    if let Some(c) = current
                        .upgrade()
                        .filter(|c| c.drag().as_ref() == Some(&drag))
                    {
                        c.drag_cancel();
                    }
                }
            });
        });
        let ui = self.clone();
        controller.connect_drag_end(move |_, drag, _| {
            if let Some(held) = ui.held.borrow_mut().take_if(|held| &held.drag == drag) {
                if let Some(open) = held.pending {
                    open.cancel();
                }
                ui.send(Event::End(held.id));
            }
        });
        root.add_controller(controller);
    }

    fn destination(self: &Rc<Self>, root: &gtk4::Overlay) {
        let target = gtk4::DropTargetAsync::new(None, DragAction::COPY);
        let ui = self.clone();
        target.connect_accept(move |_, drop| ui.owns(drop));
        let ui = self.clone();
        let status = move |controller: &gtk4::DropTargetAsync, drop: &gdk::Drop, x, y| {
            controller
                .widget()
                .map_or(DragAction::empty(), |w| ui.status(&w, drop, x, y))
        };
        target.connect_drag_enter(status.clone());
        target.connect_drag_motion(status);
        let ui = self.clone();
        target.connect_drag_leave(move |_, drop| {
            if let Some(h) = ui
                .held
                .borrow_mut()
                .as_mut()
                .filter(|h| drop.drag().as_ref() == Some(&h.drag))
            {
                h.hover = None;
                if h.preview.take().is_some() {
                    ui.send(Event::Exit(h.id));
                }
            }
        });
        let ui = self.clone();
        target.connect_drop(move |controller, drop, x, y| {
            let Some(Aim {
                id,
                target,
                receiver,
                point,
                ..
            }) = controller.widget().and_then(|w| ui.aim(&w, drop, x, y))
            else {
                return false;
            };
            let (answer, result) = oneshot::channel();
            let open = Arc::new(Permission::default());
            {
                let mut current = ui.held.borrow_mut();
                let Some(held) = current
                    .as_mut()
                    .filter(|h| h.id == id && h.pending.is_none())
                else {
                    return false;
                };
                held.pending = Some(open.clone());
            }
            ui.send(Event::Release {
                id,
                frame: ui.frame.get(),
                target,
                receiver,
                point,
                open: open.clone(),
                answer,
            });
            let drop = drop.clone();
            glib::spawn_future_local(async move {
                let limit = glib::timeout_future(
                    open.deadline
                        .saturating_duration_since(std::time::Instant::now()),
                );
                let accepted = match select(result, limit).await {
                    Either::Left((verdict, _)) => verdict.unwrap_or(false),
                    Either::Right(((), pending)) => {
                        !open.cancel() && pending.await.unwrap_or(false)
                    }
                };
                drop.finish(if accepted {
                    DragAction::COPY
                } else {
                    DragAction::empty()
                });
            });
            true
        });
        root.add_controller(target);
    }
}

impl Controller {
    pub fn new(root: &gtk4::Overlay, tx: Sender<Action>, photos: api::photos::Photos) -> Self {
        let ui = Rc::new(Display {
            photos,
            frame: Cell::new(0),
            serial: Cell::new(0),
            sites: RefCell::default(),
            held: RefCell::default(),
            tx,
        });
        ui.lift(root);
        ui.destination(root);
        Self(ui)
    }
    pub fn reset(&self, frame: u64) {
        self.0.frame.set(frame);
        self.0.sites.borrow_mut().clear();
    }
    pub fn mount(&self, widget: &Widget, c: &Control) {
        if let Some(site) = c.transfer.as_deref() {
            self.0.sites.borrow_mut().push(Hit {
                target: c.target,
                widget: widget.downgrade(),
                site: site.clone(),
                enabled: c.enabled && !c.hidden,
            });
        }
    }
}

pub(super) struct Permission {
    state: AtomicU8,
    deadline: std::time::Instant,
}

impl Default for Permission {
    fn default() -> Self {
        Self {
            state: AtomicU8::new(Self::PENDING),
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(3),
        }
    }
}

impl Permission {
    const PENDING: u8 = 0;
    const CLAIMED: u8 = 1;
    const CANCELLED: u8 = 2;

    fn claim(&self) -> bool {
        // A busy GTK loop can deliver its timeout after the worker resumes.
        if std::time::Instant::now() >= self.deadline {
            self.cancel();
            return false;
        }
        self.state
            .compare_exchange(
                Self::PENDING,
                Self::CLAIMED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }

    // Once the worker owns the release, only its result may finish the drop.
    fn cancel(&self) -> bool {
        self.state.compare_exchange(
            Self::PENDING,
            Self::CANCELLED,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) != Err(Self::CLAIMED)
    }
}

#[test]
fn seeded_transfer_withdraws_pending_authority_before_a_late_worker() {
    let expired = Permission {
        deadline: std::time::Instant::now(),
        ..Default::default()
    };
    assert!(!expired.claim());
    let before = Permission::default();
    assert!(before.cancel());
    assert!(!before.claim());
    assert!(before.cancel());
    let after = Permission::default();
    assert!(after.claim());
    assert!(!after.cancel());
    assert!(!after.claim());
}

#[test]
fn seeded_transfer_rejects_a_proposal_after_the_frame_or_visit_changes() {
    let target = Target {
        node: 1,
        generation: 1,
        visit: 3,
    };
    let proposal = Event::Preview {
        id: 1,
        frame: 4,
        target,
        path: vec![],
    };
    assert!(proposal.current(4, |t| t == target));
    assert!(!proposal.current(5, |_| true));
    assert!(!proposal.current(4, |t| t.visit == 4));
}
