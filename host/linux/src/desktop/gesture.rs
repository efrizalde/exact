//! The displayed row owns feedback. The app receives recognized holds and releases.
use super::*;
use exact_motion::{
    gesture::{
        GestureCommitKind as Commit, GestureProgramEvent as Event, GestureRuntime,
        PointerPhase as Phase, PointerSample,
    },
    Engine,
};
use gtk4::{EventSequenceState, GestureDrag};

// A claimed sequence stays with the sheet. Only the part of the gesture
// that the inner adjustment can consume is removed from the sheet's input.
struct Handoff {
    axis: gtk4::Adjustment,
    min: f64,
    last: f64,
    origin: f64,
    offset: f64,
}

impl Handoff {
    fn pick(widget: &Widget, x: f64, y: f64, min: f64, down: f64) -> Option<Self> {
        let mut hit = widget.pick(x, y, gtk4::PickFlags::DEFAULT)?;
        while hit != *widget {
            if let Some(window) = hit.downcast_ref::<gtk4::ScrolledWindow>() {
                let axis = window.vadjustment();
                let origin = axis.value();
                return Some(Self {
                    axis,
                    min,
                    last: down,
                    origin,
                    offset: origin,
                });
            }
            hit = hit.parent()?;
        }
        None
    }

    fn split(&mut self, point: &mut PointerSample, position: f64) {
        let travel = self.last - point.y;
        self.last = point.y;
        let scroll = if travel > 0. {
            (travel - (position - self.min).max(0.)).max(0.)
        } else {
            travel
        };
        let maximum = (self.axis.upper() - self.axis.page_size()).max(self.axis.lower());
        self.offset = (self.offset + scroll).clamp(self.axis.lower(), maximum);
        point.y += self.offset - self.origin;
    }
}

struct Drag {
    timer: Option<glib::SourceId>,
    claimed: bool,
    handoff: Option<Handoff>,
    height: Option<i32>,
    start: exact_motion::Value,
    position: Option<exact_motion::Value>,
    engine: Engine,
    runtime: GestureRuntime,
    start_ms: u32,
    receipt: u64,
    base: (f64, f64),
}

pub(super) fn history(event: &gdk::Event, start: u32) -> impl Iterator<Item = PointerSample> {
    use glib::translate::IntoGlib;
    // A whole swipe can arrive in one display update. Preserve the points
    // before the latest one so the recognizer sees travel past its slop.
    // GTK exposes coalesced coordinates on mouse motion, never touch updates.
    (event.event_type() == gdk::EventType::MotionNotify)
        .then(|| event.history())
        .into_iter()
        .flatten()
        .filter_map(move |coord| {
            if coord.time() == gdk::CURRENT_TIME
                || !coord
                    .flags()
                    .contains(gdk::AxisFlags::X | gdk::AxisFlags::Y)
            {
                return None;
            }
            let x = coord.axes()[gdk::AxisUse::X.into_glib() as usize];
            let y = coord.axes()[gdk::AxisUse::Y.into_glib() as usize];
            let t = f64::from(coord.time().wrapping_sub(start)) / 1000.;
            Some(PointerSample::new(1, Phase::Move, x, y, t))
        })
}

pub(super) fn sample(event: &gdk::Event, phase: Phase, start_ms: u32) -> Option<PointerSample> {
    // The widget moves under the contact. Measure in the stable surface space.
    let (x, y) = event.position()?;
    Some(PointerSample::new(
        1,
        phase,
        x,
        y,
        f64::from(event.time().wrapping_sub(start_ms)) / 1000.,
    ))
}

impl Drop for Drag {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }
}

impl Drag {
    fn restore(&self, parent: &Fixed, widget: &Widget) {
        if let Some(h) = self.height {
            widget.set_height_request(h);
        } else {
            parent.move_(widget, self.base.0, self.base.1);
        }
    }

    fn motion(&mut self, event: &gdk::Event) -> Option<(bool, bool)> {
        let start = self.start_ms;
        let history = history(event, start);
        let mut began = false;
        let mut lift = false;
        for mut point in history.chain(sample(event, Phase::Move, start)) {
            if let Some(transfer) = &mut self.handoff {
                if let Some(value) = self.position {
                    transfer.split(&mut point, value.y);
                } else {
                    transfer.last = point.y;
                }
            }
            point.time_s = point.time_s.max(self.runtime.arena().now());
            for change in self.runtime.step(point, &mut self.engine).ok()? {
                match change {
                    Event::Lifecycle {
                        kind: exact_motion::gesture::GestureEventKind::Began,
                        ..
                    } => began = true,
                    Event::Commit(c) if c.kind == Commit::LongPress => lift = true,
                    Event::Present { value, .. } => self.position = Some(value),
                    _ => {}
                }
            }
        }
        let claim = began && !self.claimed;
        self.claimed |= began;
        Some((claim, lift))
    }
}

pub(super) fn native_control(widget: &Widget, x: f64, y: f64) -> bool {
    let mut hit = widget.pick(x, y, gtk4::PickFlags::DEFAULT);
    while let Some(child) = hit.filter(|w| w != widget) {
        if child.is::<gtk4::Editable>()
            || child.is::<gtk4::TextView>()
            || child.is::<gtk4::Range>()
            || child.is::<gtk4::DropDown>()
            || child.is::<gtk4::CheckButton>()
            || child.is::<gtk4::Switch>()
        {
            return true;
        }
        hit = child.parent();
    }
    false
}

fn row(gesture: &GestureDrag) -> Option<(Fixed, Widget)> {
    let widget = gesture.widget()?;
    Some((widget.parent()?.downcast().ok()?, widget))
}

pub(super) fn attach(
    c: &Control,
    widget: &Widget,
    tx: Sender<Action>,
    receipt: Rc<Cell<Receipt>>,
) -> Result<Rc<Cell<photo::Pose>>, String> {
    let rest = Rc::new(Cell::new(photo::Pose::from_control(c)?));
    let rest_position = rest.clone();
    let (kind, spec) = c
        .meta
        .dataset
        .as_deref()
        .and_then(api::gesture_spec)
        .ok_or("unsupported mounted gesture")?;
    if c.kind != Kind::Box || !c.group {
        return Err("Linux gesture needs a container".into());
    }
    let target = c.target;
    if kind == api::Gesture::Photo {
        photo::attach(widget, spec, target, tx, receipt, rest_position);
        return Ok(rest);
    }
    let key = u64::from(target.node);
    let gesture = GestureDrag::new();
    gesture.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let active = Rc::new(RefCell::new(None::<Drag>));
    let begin = active.clone();
    let shown = receipt.clone();
    let lift_tx = tx.clone();
    gesture.connect_drag_begin(move |g, x, y| {
        let Some((parent, widget)) = row(g) else {
            return;
        };
        let Some(event) = g.current_event() else {
            return;
        };
        if native_control(&widget, x, y) {
            g.set_state(EventSequenceState::Denied);
            return;
        }
        let Some(down) = sample(&event, Phase::Down, event.time()) else {
            return;
        };
        let mut runtime = GestureRuntime::new();
        let mut engine = Engine::new();
        if runtime.register_dsl(key, &spec).is_err() {
            g.set_state(EventSequenceState::Denied);
            return;
        }
        let height = runtime
            .height_program_nodes()
            .contains(&key)
            .then(|| widget.height_request());
        let (property, start) = if let Some(h) = height {
            (
                exact_motion::Property::Height,
                exact_motion::Value::scalar(f64::from(h)),
            )
        } else {
            let [dx, dy] = rest_position.get().offset;
            (
                exact_motion::Property::Translate,
                exact_motion::Value::new(f64::from(dx), f64::from(dy)),
            )
        };
        let rest = exact_motion::Change {
            node: key,
            property,
            value: start,
            velocity: None,
        };
        if engine.observe(rest).is_err() || runtime.step_down(down, &[key], &mut engine).is_err() {
            g.set_state(EventSequenceState::Denied);
            return;
        }
        let handoff = runtime
            .handoff_detent_bounds(key)
            .and_then(|(min, _)| Handoff::pick(&widget, x, y, min, down.y));
        // A stationary finger produces no further GTK motion before the hold.
        let timer = runtime.next_deadline().map(|deadline| {
            let sequence = Rc::downgrade(&begin);
            let sender = lift_tx.clone();
            let gesture = g.downgrade();
            let display = shown.clone();
            let delay = std::time::Duration::from_millis((deadline * 1000.).ceil() as u64);
            glib::timeout_add_local_once(delay, move || {
                let Some(active) = sequence.upgrade() else {
                    return;
                };
                let mut held = active.borrow_mut();
                let Some(drag) = held.as_mut() else { return };
                drag.timer.take();
                let frame = drag.receipt;
                if drag.claimed || frame != display.get().id {
                    return;
                }
                let Ok(events) = drag.runtime.advance(deadline, &mut drag.engine) else {
                    return;
                };
                if !events
                    .iter()
                    .any(|e| matches!(e, Event::Commit(c) if c.kind == Commit::LongPress))
                {
                    return;
                }
                drag.claimed = true;
                drop(held);
                if let Some(g) = gesture.upgrade() {
                    if g.set_state(EventSequenceState::Claimed) {
                        let _ = sender.send(Action::Gesture(target, frame, Commit::LongPress));
                    } else {
                        active.borrow_mut().take();
                    }
                }
            })
        });
        *begin.borrow_mut() = Some(Drag {
            timer,
            claimed: false,
            handoff,
            height,
            start,
            position: None,
            runtime,
            engine,
            start_ms: event.time(),
            receipt: shown.get().id,
            base: parent.child_position(&widget),
        });
    });
    let moving = active.clone();
    let shown = receipt.clone();
    let motion_tx = tx.clone();
    gesture.connect_drag_update(move |g, _, _| {
        let Some((parent, widget)) = row(g) else {
            return;
        };
        let Some(event) = g.current_event() else {
            return;
        };
        // Moving a row can produce a synthetic motion with no timestamp.
        // Treating it as a clock wrap would put it after the real release.
        if event.time() == gdk::CURRENT_TIME {
            return;
        }
        let mut held = moving.borrow_mut();
        let Some(drag) = held.as_mut() else { return };
        if !shown.get().accepts(target, drag.receipt) {
            held.take();
            return;
        }
        let Some((claim, lift)) = drag.motion(&event) else {
            drag.restore(&parent, &widget);
            held.take();
            return;
        };
        let frame = drag.receipt;
        let position = drag.position.unwrap_or(drag.start);
        let x = drag.base.0 + position.x - drag.start.x;
        let y = drag.base.1 + position.y - drag.start.y;
        let resized = drag.height.is_some();
        let scroll = drag.handoff.as_ref().map(|h| (h.axis.clone(), h.offset));
        drop(held);
        if claim && !g.set_state(EventSequenceState::Claimed) {
            moving.borrow_mut().take();
            return;
        }
        if lift {
            let _ = motion_tx.send(Action::Gesture(target, frame, Commit::LongPress));
        }
        if resized {
            widget.set_height_request(position.x.round() as i32);
        } else {
            parent.move_(&widget, x, y);
        }
        if let Some((axis, offset)) = scroll {
            axis.set_value(offset);
        }
    });
    let cancelled = active.clone();
    let shown = receipt.clone();
    gesture.connect_cancel(move |g, _| {
        let Some(mut drag) = cancelled.borrow_mut().take() else {
            return;
        };
        drag.runtime.cancel_node(key, &mut drag.engine);
        if shown.get().accepts(target, drag.receipt) {
            if let Some((parent, widget)) = row(g) {
                drag.restore(&parent, &widget);
            }
        }
    });
    gesture.connect_drag_end(move |g, _, _| {
        let Some(mut drag) = active.borrow_mut().take() else {
            return;
        };
        if !receipt.get().accepts(target, drag.receipt) {
            return;
        }
        let Some((parent, widget)) = row(g) else {
            return;
        };
        drag.restore(&parent, &widget);
        let Some(event) = g.current_event() else {
            return;
        };
        if !matches!(
            event.event_type(),
            gdk::EventType::ButtonRelease | gdk::EventType::TouchEnd
        ) {
            return;
        }
        let Some(mut up) = sample(&event, Phase::Up, drag.start_ms) else {
            return;
        };
        up.time_s = up.time_s.max(drag.runtime.arena().now());
        if let Some(transfer) = &drag.handoff {
            up.y += transfer.offset - transfer.origin;
        }
        let Ok(events) = drag.runtime.step(up, &mut drag.engine) else {
            return;
        };
        for event in events {
            if let Event::Commit(commit) = event {
                let _ = tx.send(Action::Gesture(target, drag.receipt, commit.kind));
            }
        }
    });
    widget.add_controller(gesture);
    Ok(rest)
}
