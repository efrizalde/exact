//! Track the pointer in surface coordinates. The handle itself moves on every layout.
use super::*;
use crate::host::height::{Binding, Input};
use exact_motion::{Value, VelocityTracker};
use gtk4::{EventSequenceState, GestureDrag};

pub(super) struct Event {
    pub binding: Binding,
    pub sequence: u64,
    pub deliveries: u64,
    pub input: Input,
}

impl Event {
    pub fn follows(&self, next: &Self) -> bool {
        self.sequence == next.sequence
            && self.binding == next.binding
            && matches!((self.input, next.input), (Input::Drag(_), Input::Drag(_)))
    }
}

pub(super) struct Handle {
    pub binding: Binding,
    pub height: f64,
    pub deliveries: u64,
}

pub(super) fn resolve(surface: &backend::Surface<'_>, node: u32) -> Option<Box<Handle>> {
    let scene = surface.view.snapshot;
    let binding =
        surface
            .engine
            .terminal_height_binding(scene, surface.view.companion, node, |n| surface.inert(n))?;
    let height = scene.item(binding.owner.node)?.node.height.into();
    Some(Box::new(Handle {
        binding,
        height,
        deliveries: 0,
    }))
}

pub(super) struct Mount {
    pub binding: Binding,
    pub displayed: Rc<Cell<(f64, u64)>>,
}

struct Drag {
    sequence: u64,
    deliveries: u64,
    start: u32,
    origin: f64,
    height: f64,
    speed: VelocityTracker,
    claimed: bool,
}

impl Drag {
    fn sample(&mut self, event: &gdk::Event) -> Option<(f64, f64)> {
        let y = event.position()?.1;
        let t = event.time().wrapping_sub(self.start) as f64 / 1000.;
        let h = (self.height + self.origin - y).max(0.);
        self.speed.push(t, Value::scalar(h));
        Some((h, self.speed.estimate(t).x))
    }
}

pub(super) fn attach(
    widget: &Widget,
    handle: &Handle,
    target: Target,
    (tx, serial): (Sender<Action>, Rc<Cell<u64>>),
) -> Box<Mount> {
    let displayed = Rc::new(Cell::new((handle.height, handle.deliveries)));
    let mount = Box::new(Mount {
        binding: handle.binding.clone(),
        displayed: displayed.clone(),
    });
    let binding = handle.binding.clone();
    let send = move |drag: &Drag, input| {
        let _ = tx.send(Action::Height(
            target,
            Box::new(Event {
                binding: binding.clone(),
                sequence: drag.sequence,
                deliveries: drag.deliveries,
                input,
            }),
        ));
    };
    let gesture = GestureDrag::new();
    gesture.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let state = Rc::new(RefCell::new(None::<Drag>));
    let begin = state.clone();
    gesture.connect_drag_begin(move |g, _, _| {
        let Some(event) = g.current_event() else {
            return;
        };
        let Some((_, origin)) = event.position() else {
            return;
        };
        let sequence = serial.get() + 1;
        serial.set(sequence);
        let (height, deliveries) = displayed.get();
        let mut speed = VelocityTracker::new();
        speed.push(0., Value::scalar(height));
        begin.replace(Some(Drag {
            sequence,
            deliveries,
            start: event.time(),
            origin,
            height,
            speed,
            claimed: false,
        }));
    });
    let update = state.clone();
    let push = send.clone();
    gesture.connect_drag_update(move |g, _, _| {
        let Some(event) = g.current_event() else {
            return;
        };
        let Some(mut drag) = update.take() else {
            return;
        };
        if !drag.claimed
            && event
                .position()
                .is_some_and(|(_, y)| (drag.origin - y).abs() >= 4.)
        {
            if !g.set_state(EventSequenceState::Claimed) {
                return;
            }
            drag.claimed = true;
            push(&drag, Input::Begin);
        }
        if let Some((height, _)) = drag.sample(&event).filter(|_| drag.claimed) {
            push(&drag, Input::Drag(height));
        }
        update.replace(Some(drag));
    });
    let cancel = state.clone();
    let abort = send.clone();
    let stop = move || {
        if let Some(drag) = cancel.take().filter(|d| d.claimed) {
            abort(&drag, Input::Cancel);
        }
    };
    let hide = stop.clone();
    widget.connect_unmap(move |_| hide());
    gesture.connect_cancel(move |_, _| stop());
    gesture.connect_drag_end(move |g, _, _| {
        let Some(mut drag) = state.take().filter(|d| d.claimed) else {
            return;
        };
        let release = g
            .current_event()
            .filter(|e| {
                matches!(
                    e.event_type(),
                    gdk::EventType::ButtonRelease | gdk::EventType::TouchEnd
                )
            })
            .and_then(|e| drag.sample(&e))
            .map(|(height, velocity)| Input::Release {
                height,
                velocity,
                reduced: g
                    .widget()
                    .is_some_and(|w| !w.settings().is_gtk_enable_animations()),
            })
            .unwrap_or(Input::Cancel);
        send(&drag, release);
    });
    widget.add_controller(gesture);
    mount
}
