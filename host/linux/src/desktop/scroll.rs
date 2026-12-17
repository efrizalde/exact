//! The platform owns live offsets. Only a listener or a list window needs a report.
use super::*;
use exact_engine_api::ScrollPosition;
use gtk4::{Adjustment, Overlay, ScrolledWindow, Viewport};

// The ground can be as wide as an overflowing image. Feeding its
// allocation back into layout prevents the next page from shrinking.
pub(super) fn watch_size(
    port: &ScrolledWindow,
    notify: impl Fn(i32, i32) + 'static,
) -> Rc<dyn Fn()> {
    let viewport = port.downgrade();
    let report: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(port) = viewport.upgrade() {
            let w = port.hadjustment().page_size() as i32;
            let h = port.vadjustment().page_size() as i32;
            if w > 0 && h > 0 {
                notify(w, h);
            }
        }
    });
    for axis in [port.hadjustment(), port.vadjustment()] {
        let report = report.clone();
        axis.connect_page_size_notify(move |_| report());
    }
    report
}

// Each unmounted prefix or suffix is one spacer. At the real document
// edges keep the list's own padding available for scrolling.
pub(super) fn mounted_rows(scene: &exact_scene::Snapshot, children: &[u32]) -> Option<(i32, i32)> {
    let spacer = |node| {
        let item = scene.item(node)?;
        (scene.role(node) != Some(exact_scene::Role::Listitem)).then_some(item.node)
    };
    let start = spacer(*children.first()?).map_or(0, |n| (n.y + n.height).round() as i32);
    let end = spacer(*children.last()?).map_or(i32::MAX, |n| n.y.round() as i32);
    (start < end).then_some((start, end))
}

#[derive(Default)]
struct Rows {
    bounds: Cell<Option<(i32, i32)>>,
    shift: Cell<i32>,
    pins: RefCell<Vec<Pin>>,
}

impl Rows {
    // GTK keeps the full input and scrollbar position. Move the entire
    // control layer together until the worker delivers the missing rows.
    fn place(&self, axis: &Adjustment, document: &Overlay) {
        let shift = self.bounds.get().map_or(0, |(top, bottom)| {
            let y = axis.value() as i32;
            let last = (bottom - axis.page_size() as i32).max(top);
            y - y.clamp(top, last)
        });
        if self.shift.replace(shift) != shift {
            document.queue_allocate();
        }
    }

    fn visible(&self, axis: &Adjustment) -> f64 {
        axis.value() - f64::from(self.shift.get())
    }
}

pub(super) struct Scroll {
    rows: Rc<Rows>,
    pub window: ScrolledWindow,
    pub content: Fixed,
    document: Overlay,
    snap: Rc<RefCell<[Stops; 2]>>,
    quiet: Rc<Cell<Option<(f64, f64)>>>,
}

impl Scroll {
    pub fn new(target: Target, tx: Sender<Action>) -> Self {
        // Keep the document's measured size independent of the minimum size of
        // a GTK control and of which rows the engine has mounted.
        let content = Fixed::new();
        let document = Overlay::new();
        document.add_overlay(&content);
        let viewport = Viewport::builder()
            .scroll_to_focus(true)
            .child(&document)
            .build();
        let window = ScrolledWindow::builder().child(&viewport).build();
        let wheels: Rc<[_]> = window
            .observe_controllers()
            .iter::<glib::Object>()
            .flatten()
            .filter_map(|c| c.downcast::<gtk4::EventControllerScroll>().ok())
            .map(|c| c.downgrade())
            .collect();
        let rows = Rc::new(Rows::default());
        let placed = rows.clone();
        document.connect_get_child_position(move |view, _| {
            let y = placed.shift.get();
            (y != 0).then(|| gdk::Rectangle::new(0, y, view.width(), view.height()))
        });
        let live = rows.clone();
        let layer = document.downgrade();
        let place = move |axis: &Adjustment| {
            if live.bounds.get().is_some() {
                if let Some(doc) = layer.upgrade() {
                    live.place(axis, &doc);
                }
            }
            for pin in live.pins.borrow().iter() {
                pin.update(live.visible(axis));
            }
        };
        window.vadjustment().connect_value_changed(place.clone());
        window.vadjustment().connect_page_size_notify(place);
        let quiet = Rc::new(Cell::new(None));
        let snap = Rc::new(RefCell::new([Stops::default(), Stops::default()]));
        for (i, axis) in [window.hadjustment(), window.vadjustment()]
            .into_iter()
            .enumerate()
        {
            let snap = snap.clone();
            let timer = Rc::new(RefCell::new(None::<glib::SourceId>));
            let tx = tx.clone();
            let quiet = quiet.clone();
            let port = window.downgrade();
            let wheels = wheels.clone();
            let live = rows.clone();
            axis.connect_value_changed(move |axis: &Adjustment| {
                // Only the controller consuming this step has a current event.
                let events = wheels.iter().filter_map(|c| {
                    let event = c.upgrade()?.current_event()?;
                    let step = event.downcast_ref::<gdk::ScrollEvent>()?;
                    Some((step.unit(), step.is_stop()))
                });
                if native::wheel_step(live.shift.get(), events) {
                    if let Some(port) = port.upgrade() {
                        native::draw_input(port.upcast_ref());
                    }
                }
                let offset = axis.value();
                if let Some(source) = timer.take() {
                    source.remove();
                }
                if !snap.borrow()[i].areas.is_empty() {
                    // Discrete wheel events have no gesture-end signal. Settle after
                    // motion, including the platform's own deceleration, goes quiet.
                    let weak = axis.downgrade();
                    let held = timer.clone();
                    let stops = snap.clone();
                    let settle = glib::timeout_add_local_once(
                        std::time::Duration::from_millis(120),
                        move || {
                            held.take();
                            if let Some(axis) = weak.upgrade() {
                                let value = stops.borrow()[i].destination(&axis);
                                if (value - axis.value()).abs() >= 0.5 {
                                    axis.set_value(value);
                                }
                            }
                        },
                    );
                    timer.replace(Some(settle));
                }
                if quiet
                    .get()
                    .is_some_and(|(lo, hi)| lo <= offset && offset < hi)
                {
                    return;
                }
                // A reversal may enter the old interval before the new window
                // arrives. Report it too so the last row set always follows GTK.
                quiet.set(None);
                let maximum = (axis.upper() - axis.page_size()).max(0.);
                let position = ScrollPosition {
                    offset: offset.clamp(0., maximum),
                    maximum,
                };
                let _ = tx.send(Action::Scroll(target, position));
            });
        }
        Self {
            window,
            content,
            document,
            rows,
            quiet,
            snap,
        }
    }

    pub fn pin(&self, widget: &Widget, rect: crate::Rect, sticky: Sticky) {
        let pin = Pin {
            widget: widget.downgrade(),
            rect,
            sticky,
        };
        pin.update(self.rows.visible(&self.window.vadjustment()));
        self.rows.pins.borrow_mut().push(pin);
    }

    pub fn apply(&self, port: &worker::Port) {
        self.rows.pins.borrow_mut().clear();
        let policy = if port.hide_bars {
            gtk4::PolicyType::External
        } else {
            gtk4::PolicyType::Automatic
        };
        self.window.set_policy(policy, policy);
        let axis = self.window.vadjustment();
        self.rows.bounds.set(port.rows);
        self.rows.place(&axis, &self.document);
        let y = axis.value();
        self.quiet
            .set(port.quiet.filter(|&(lo, hi)| lo <= y && y < hi));
        self.snap.replace(port.snap.clone());
        self.document.set_size_request(port.extent.0, port.extent.1);
    }
}

pub(super) struct Sticky {
    pub owner: Target,
    pub top: f32,
    pub travel: f32,
}

struct Pin {
    widget: glib::WeakRef<Widget>,
    rect: crate::Rect,
    sticky: Sticky,
}

impl Pin {
    fn update(&self, scroll: f64) {
        let Some(widget) = self.widget.upgrade() else {
            return;
        };
        if let Some(parent) = widget.parent().and_downcast::<Fixed>() {
            let shift =
                (scroll - f64::from(self.sticky.top)).clamp(0., f64::from(self.sticky.travel));
            parent.move_(&widget, self.rect.x.into(), f64::from(self.rect.y) + shift);
        }
    }
}

pub(super) fn reveal(widget: &Widget, focus: bool) {
    if focus {
        widget.grab_focus();
    }
    let mut child = widget.clone();
    let mut next = child.parent();
    while let Some(parent) = next {
        next = parent.parent();
        let Ok(port) = parent.downcast::<Viewport>() else {
            continue;
        };
        if let Some(window) = port
            .parent()
            .and_downcast::<ScrolledWindow>()
            .filter(|w| w.is_kinetic_scrolling())
        {
            // Cancel overshoot. Its next tick would restore the old end of the document.
            window.set_kinetic_scrolling(false);
            window.set_kinetic_scrolling(true);
        }
        if let Some(rect) = port.child().and_then(|doc| child.compute_bounds(&doc)) {
            for (axis, start, len) in [
                (port.hadjustment(), rect.x(), rect.width()),
                (port.vadjustment(), rect.y(), rect.height()),
            ] {
                if let Some(axis) = axis {
                    let start = f64::from(start);
                    let end = start + f64::from(len);
                    let page = axis.page_size();
                    if !focus && f64::from(len) >= page {
                        axis.set_value(start);
                    } else if focus
                        && f64::from(len) < page
                        && (start < axis.value() || end > axis.value() + page)
                    {
                        // Leave context on both sides of a distant editor, including
                        // any submit action that follows the last field.
                        axis.set_value((start + end - page) / 2.);
                    } else {
                        axis.clamp_page(start, end);
                    }
                }
            }
        }
        child = port.upcast();
    }
}

#[derive(Clone, Default)]
pub(super) struct Stops {
    mandatory: bool,
    padding: [f64; 2],
    areas: Vec<(f64, f64, u8)>,
}

impl Stops {
    // Same range projection and tie break as the native SnapAreas reader.
    fn destination(&self, axis: &Adjustment) -> f64 {
        let (value, page) = (axis.value(), axis.page_size());
        let [before, after] = self.padding;
        let mut best = value;
        let mut distance = f64::INFINITY;
        for &(start, size, align) in &self.areas {
            let start = start - before;
            let excess = size - (page - before - after).max(0.);
            let candidate = if excess > 0. {
                value.clamp(start, start + excess)
            } else {
                match align {
                    1 => start,
                    2 => start + excess,
                    3 => start + excess / 2.,
                    _ => continue,
                }
            }
            .clamp(0., (axis.upper() - page).max(0.));
            let d = (candidate - value).abs();
            if d < distance || (d == distance && candidate < best) {
                best = candidate;
                distance = d;
            }
        }
        if self.mandatory || distance <= page / 3. {
            best
        } else {
            value
        }
    }
}

pub(super) fn stops(
    scene: &exact_scene::Snapshot,
    companion: &exact_core_engine::TerminalCompanion,
    node: u32,
) -> [Stops; 2] {
    let mut axes = [Stops::default(), Stops::default()];
    let Some(port) = companion.nodes.get(&node).and_then(|m| m.snap) else {
        return axes;
    };
    let (x, y, mandatory) = port.axes;
    if !x && !y {
        return axes;
    }
    let [top, right, bottom, left] = port.padding.map(|n| n as f64 / 64.);
    axes[0].padding = [left, right];
    axes[1].padding = [top, bottom];
    let mut queue = vec![(node, 0., 0.)];
    while let Some((id, dx, dy)) = queue.pop() {
        let Some(owner) = scene.item(id) else {
            continue;
        };
        for &child in &owner.children {
            let Some(item) = scene.item(child) else {
                continue;
            };
            let n = item.node;
            let (left, top) = (dx + n.x, dy + n.y);
            if let Some(snap) = companion.nodes.get(&child).and_then(|m| m.snap) {
                let [mt, mr, mb, ml] = snap.margin.map(|n| n as f32 / 64.);
                for (index, (on, start, len)) in [
                    (x, left - ml, (n.width + ml + mr).max(0.)),
                    (y, top - mt, (n.height + mt + mb).max(0.)),
                ]
                .into_iter()
                .enumerate()
                {
                    if on && snap.align[index] != 0 {
                        axes[index].mandatory = mandatory;
                        axes[index]
                            .areas
                            .push((start.into(), len.into(), snap.align[index]));
                    }
                }
            }
            if n.flags & exact_scene::flag::SCROLLS == 0 {
                queue.push((child, left, top));
            }
        }
    }
    axes
}
