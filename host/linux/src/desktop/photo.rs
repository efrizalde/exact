//! A photo keeps the runtime between taps. Each touch sequence has its own contact.
use super::*;
use exact_motion::{
    gesture::{GestureProgramEvent as Event, GestureRuntime, PointerPhase as Phase, PointerSample},
    Change, Engine, Property as Slot, Value,
};
use gtk4::{graphene::Point, gsk::Transform, EventControllerLegacy};

#[derive(Clone, Copy)]
pub(super) struct Pose {
    rect: crate::Rect,
    pub offset: [f32; 2],
    scale: f32,
}

impl Pose {
    pub fn from_control(c: &Control) -> Result<Self, String> {
        let scale = c.meta.scale.unwrap_or(1.);
        if scale <= 0. || !scale.is_finite() {
            return Err("Linux gestures need a positive scale".into());
        }
        Ok(Self {
            rect: c.rect,
            offset: c
                .meta
                .translation
                .ok_or("Linux gestures need pixel translations")?,
            scale,
        })
    }

    fn center(self) -> Point {
        Point::new(
            self.rect.x as f32 + self.rect.w as f32 / 2.,
            self.rect.y as f32 + self.rect.h as f32 / 2.,
        )
    }

    pub fn apply(self, parent: &Fixed, widget: &Widget) {
        let [x, y] = self.offset;
        let center = self.center();
        let transform = Transform::new()
            .translate(&Point::new(center.x() + x, center.y() + y))
            .scale(self.scale, self.scale)
            .translate(&Point::new(
                -(self.rect.w as f32) / 2.,
                -(self.rect.h as f32) / 2.,
            ));
        parent.set_child_transform(widget, Some(&transform));
    }
}

struct Photo {
    frame: u64,
    start: u32,
    center: [f64; 2],
    runtime: GestureRuntime,
    engine: Engine,
    contacts: HashMap<Option<gdk::EventSequence>, u32>,
    committed: bool,
    next: u32,
    pose: Pose,
}

impl Photo {
    fn new(
        frame: u64,
        start: u32,
        parent: &Fixed,
        pose: Pose,
        key: u64,
        spec: &str,
    ) -> Option<Self> {
        let window = parent.native()?.downcast::<Window>().ok()?;
        let origin = window.surface_transform();
        let center = parent.compute_point(&window, &pose.center())?;
        let center = [
            f64::from(center.x()) + origin.0,
            f64::from(center.y()) + origin.1,
        ];
        let mut runtime = GestureRuntime::new();
        runtime.register_dsl(key, spec).ok()?;
        let mut engine = Engine::new();
        let [x, y] = pose.offset;
        for (property, value) in [
            (Slot::Translate, Value::new(f64::from(x), f64::from(y))),
            (Slot::Scale, Value::scalar(f64::from(pose.scale))),
        ] {
            engine
                .observe(Change {
                    node: key,
                    property,
                    value,
                    velocity: None,
                })
                .ok()?;
        }
        Some(Self {
            frame,
            start,
            center,
            runtime,
            engine,
            contacts: HashMap::new(),
            committed: false,
            next: 0,
            pose,
        })
    }

    fn step(
        &mut self,
        mut point: PointerSample,
        target: Target,
        tx: &Sender<Action>,
    ) -> Option<()> {
        let key = u64::from(target.node);
        point.x -= self.center[0];
        point.y -= self.center[1];
        point.time_s = point.time_s.max(self.runtime.arena().now());
        let events = if point.phase == Phase::Down {
            self.runtime.step_down(point, &[key], &mut self.engine)
        } else {
            self.runtime.step(point, &mut self.engine)
        }
        .ok()?;
        for event in events {
            match event {
                Event::Present {
                    property: Slot::Translate,
                    value,
                    ..
                } => self.pose.offset = [value.x as f32, value.y as f32],
                Event::Present {
                    property: Slot::Scale,
                    value,
                    ..
                } => self.pose.scale = value.x as f32,
                Event::Commit(c) => {
                    self.committed = true;
                    let _ = tx.send(Action::Gesture(target, self.frame, c.kind));
                }
                _ => {}
            }
        }
        Some(())
    }

    fn feed(
        &mut self,
        event: &gdk::Event,
        sequence: Option<gdk::EventSequence>,
        phase: Phase,
        target: Target,
        tx: &Sender<Action>,
    ) -> Option<()> {
        if phase == Phase::Down {
            if self.contacts.len() >= 2 || self.contacts.contains_key(&sequence) {
                return None;
            }
            self.next = self.next.checked_add(1)?;
            self.contacts.insert(sequence.clone(), self.next);
        }
        let id = *self.contacts.get(&sequence)?;
        if phase == Phase::Move {
            for mut point in gesture::history(event, self.start) {
                point.pointer_id = id;
                self.step(point, target, tx)?;
            }
        }
        let mut point = gesture::sample(event, phase, self.start)?;
        point.pointer_id = id;
        self.step(point, target, tx)?;
        if phase == Phase::Up {
            self.contacts.remove(&sequence);
        }
        Some(())
    }
}

pub(super) fn attach(
    widget: &Widget,
    spec: String,
    target: Target,
    tx: Sender<Action>,
    receipt: Rc<Cell<Receipt>>,
    rest: Rc<Cell<Pose>>,
) {
    let controller = EventControllerLegacy::new();
    controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let state = Rc::new(RefCell::new(None::<Photo>));
    let tracker = state.clone();
    controller.connect_event(move |controller, event| {
        use gdk::EventType::*;
        use glib::Propagation::{Proceed, Stop};
        let kind = event.event_type();
        let (phase, sequence) = match kind {
            ButtonPress | ButtonRelease
                if event
                    .downcast_ref::<gdk::ButtonEvent>()
                    .is_some_and(|e| e.button() == 1) =>
            {
                (
                    if kind == ButtonPress {
                        Phase::Down
                    } else {
                        Phase::Up
                    },
                    None,
                )
            }
            MotionNotify => (Phase::Move, None),
            TouchBegin => (Phase::Down, Some(event.event_sequence())),
            TouchUpdate => (Phase::Move, Some(event.event_sequence())),
            TouchEnd => (Phase::Up, Some(event.event_sequence())),
            TouchCancel | GrabBroken => (Phase::Cancel, None),
            _ => return Proceed,
        };
        if phase == Phase::Move && event.time() == gdk::CURRENT_TIME {
            return Proceed;
        }
        let Some(widget) = controller.widget() else {
            return Proceed;
        };
        let Some(parent) = widget.parent().and_downcast::<Fixed>() else {
            return Proceed;
        };
        if phase == Phase::Down {
            let Some(window) = widget.native().and_downcast::<Window>() else {
                return Proceed;
            };
            let Some((x, y)) = event.position() else {
                return Proceed;
            };
            let (dx, dy) = window.surface_transform();
            let point = Point::new((x - dx) as f32, (y - dy) as f32);
            if window
                .compute_point(&widget, &point)
                .is_none_or(|p| gesture::native_control(&widget, p.x().into(), p.y().into()))
            {
                return Proceed;
            }
        }
        let mut state = tracker.borrow_mut();
        let frame = receipt.get().id;
        if state.as_ref().is_some_and(|s| s.frame != frame) {
            state.take();
        }
        if phase == Phase::Down && state.is_none() {
            *state = Photo::new(
                frame,
                event.time(),
                &parent,
                rest.get(),
                u64::from(target.node),
                &spec,
            );
        }
        let Some(photo) = state.as_mut() else {
            return Proceed;
        };
        if phase != Phase::Down && phase != Phase::Cancel && !photo.contacts.contains_key(&sequence)
        {
            return Proceed;
        }
        if phase == Phase::Cancel || photo.feed(event, sequence, phase, target, &tx).is_none() {
            state.take();
            rest.get().apply(&parent, &widget);
            return Stop;
        }
        if photo.contacts.is_empty() && !photo.committed {
            rest.get().apply(&parent, &widget);
        } else {
            photo.pose.apply(&parent, &widget);
        }
        if photo.contacts.is_empty() && (photo.committed || photo.runtime.next_deadline().is_none())
        {
            state.take();
        }
        Stop
    });
    widget.connect_unmap(move |_| {
        state.borrow_mut().take();
    });
    widget.add_controller(controller);
}
