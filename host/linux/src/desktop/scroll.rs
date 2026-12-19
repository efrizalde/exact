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

// Publish a new passive list item as soon as its first button has a name and size.
pub(super) struct NewRow(Fixed, crate::Rect);

impl NewRow {
    pub fn put(
        parent: &Fixed,
        widget: &Widget,
        row: &Control,
        next: Option<&Control>,
        old: &HashMap<Target, Native>,
    ) -> Option<Self> {
        if row.passive
            && row.role == exact_scene::Role::Listitem
            && next.is_some_and(|child| {
                child.parent == Some(row.target)
                    && child.kind == Kind::Pressable
                    && child.role == exact_scene::Role::Button
                    && !child.group
                    && child.handle.is_none()
                    && child.sticky.is_none()
                    && !child.meta.has_gesture
                    && child.meta.popover.is_none()
                    && !old.contains_key(&row.target)
                    && !old.contains_key(&child.target)
            })
        {
            return Some(Self(parent.clone(), row.rect));
        }
        parent.put(widget, 0., 0.);
        None
    }

    pub fn show(self, row: &Fixed, button: &Widget, rect: crate::Rect) {
        // The fixed layout already starts a new child at the origin.
        if rect.x == 0 && rect.y == 0 {
            button.set_parent(row);
        } else {
            row.put(button, rect.x.into(), rect.y.into());
        }
        self.0.put(row, self.1.x.into(), self.1.y.into());
    }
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
        let layer = glib::Object::new::<Layer>();
        let rows = layer.imp().rows.clone();
        let content = layer.upcast::<Fixed>();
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
    fn inset(
        &self,
        field: &Widget,
        layer: &Layer,
        span: std::ops::Range<f32>,
        y: f32,
    ) -> Option<f32> {
        let header = self.widget.upgrade()?;
        if !header.is_mapped()
            || header.opacity() == 0.
            || *field == header
            || field.is_ancestor(&header)
        {
            return None;
        }
        let bounds = header.compute_bounds(layer)?;
        let h = bounds.height();
        // The heading can cover any part of the control or insertion point.
        let start = self.sticky.top + h;
        (span.end > bounds.x()
            && span.start < bounds.x() + bounds.width()
            && y >= start
            && y < start + self.sticky.travel)
            .then_some(h)
    }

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

// The control layer ties a native descendant to the live pins of its
// own scroll port, including after reparenting.
glib::wrapper! {
    struct Layer(ObjectSubclass<LayerData>)
        @extends Fixed, Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

#[derive(Default)]
struct LayerData {
    rows: Rc<Rows>,
}

#[glib::object_subclass]
impl ObjectSubclass for LayerData {
    const NAME: &'static str = "ExactDesktopScrollLayer";
    type Type = Layer;
    type ParentType = Fixed;
}
impl ObjectImpl for LayerData {}
impl FixedImpl for LayerData {}
impl WidgetImpl for LayerData {}

fn layers(field: &Widget) -> impl Iterator<Item = Layer> {
    let mut next = field.parent();
    std::iter::from_fn(move || {
        let layer = next
            .take()?
            .ancestor(Layer::static_type())?
            .downcast::<Layer>()
            .ok()?;
        next = layer.parent();
        Some(layer)
    })
}

// Otherwise GTK can reveal the first offscreen row on its next frame.
pub(super) fn retire_press(button: &Widget, parent: &Fixed) {
    let port = parent
        .downcast_ref::<Layer>()
        .filter(|l| !button.has_visible_focus() && l.imp().rows.bounds.get().is_some())
        .and_then(|l| l.ancestor(ScrolledWindow::static_type()));
    if let Some((root, port)) = button.root().zip(port) {
        root.set_focus(Some(&port));
    }
}

pub(super) fn watch_caret(field: &Widget, applying: Rc<Cell<bool>>) -> impl Fn(bool) {
    let weak = field.downgrade();
    let pending = Rc::new(Cell::new(false));
    let anchor = Rc::new(RefCell::new(None::<Candidate>));
    let composing = anchor.clone();
    let request = move || {
        let Some(field) = weak.upgrade() else { return };
        // A focus notification can precede the window's change of logical
        // focus. Check the settled owner again before moving any port.
        if pending.get()
            || applying.get()
            || !(field.is_focus() || field.has_focus())
            || field.ancestor(Layer::static_type()).is_none()
        {
            return;
        }
        pending.set(true);
        let pending = pending.clone();
        let weak = weak.clone();
        let composing = composing.clone();
        // GTK can move the insertion mark several times while replacing a
        // selection. Read its final position after the input signal returns.
        glib::idle_add_local_once(move || {
            pending.set(false);
            if let Some(field) = weak.upgrade().filter(|w| w.is_focus() && w.is_mapped()) {
                let context = composing
                    .borrow()
                    .as_ref()
                    .and_then(|c| c.context.upgrade());
                reveal_caret(&field, context.as_ref());
            }
        });
    };
    let active = anchor.clone();
    let focus = request.clone();
    field.connect_has_focus_notify(move |w| {
        if w.has_focus() {
            focus();
        } else {
            active.take();
        }
    });
    let changed = request.clone();
    if let Some(text) = field.downcast_ref::<gtk4::Text>() {
        text.connect_cursor_position_notify(move |_| changed());
    } else if let Some(view) = field.downcast_ref::<gtk4::TextView>() {
        view.buffer()
            .connect_cursor_position_notify(move |_| changed());
    }
    let field = field.downgrade();
    move |marked| {
        if marked {
            request();
            if anchor.borrow().is_none() {
                anchor.replace(field.upgrade().and_then(|w| Candidate::follow(&w)));
            }
        } else {
            anchor.take();
        }
    }
}

struct Candidate {
    context: glib::WeakRef<gtk4::IMContext>,
    clock: gdk::FrameClock,
    handler: Option<glib::SignalHandlerId>,
}

impl Drop for Candidate {
    fn drop(&mut self) {
        if let Some(id) = self.handler.take() {
            self.clock.disconnect(id);
        }
    }
}

pub(super) fn input_context(field: &Widget) -> Option<gtk4::IMContext> {
    field
        .observe_controllers()
        .iter::<glib::Object>()
        .flatten()
        .filter_map(|c| c.downcast::<gtk4::EventControllerKey>().ok())
        .find_map(|k| k.im_context())
}

impl Candidate {
    fn follow(field: &Widget) -> Option<Self> {
        if !field.has_focus() {
            return None;
        }
        let clock = field.frame_clock()?;
        let context = input_context(field)?.downgrade();
        let weak = field.downgrade();
        let input = context.clone();
        let last = Cell::new(None);
        // GTK owns changes within the editor. A scroll or layout can move
        // the whole editor without changing its local insertion rectangle.
        let handler = clock.connect_after_paint(move |_| {
            let Some(field) = weak.upgrade().filter(|w| w.has_focus() && w.is_mapped()) else {
                return;
            };
            let Some(origin) = field
                .root()
                .and_downcast::<Window>()
                .and_then(|root| field.compute_point(&root, &graphene::Point::new(0., 0.)))
                .map(|p| (p.x(), p.y()))
            else {
                return;
            };
            if last.replace(Some(origin)) == Some(origin) {
                return;
            }
            let Some(context) = input.upgrade() else {
                return;
            };
            let (x, y, height) = if let Some(view) = field.downcast_ref::<gtk4::TextView>() {
                insertion_line(view)
            } else if let Some(text) = field.downcast_ref::<gtk4::Text>() {
                let (_, _, preedit) = context.preedit_string();
                let position = text.position() + preedit;
                let (cursor, _) = text.compute_cursor_extents(position as usize);
                (
                    (cursor.x() as i32).clamp(0, field.width()),
                    0,
                    field.height(),
                )
            } else {
                return;
            };
            // Some input methods compare local rectangles before translating
            // to the surface. Report the caret pixel and then GTK's insertion
            // edge at the same point so even a cached edge gets translated.
            context.set_cursor_location(&gdk::Rectangle::new(x, y, 1, height));
            context.set_cursor_location(&gdk::Rectangle::new(x, y, 0, height));
        });
        Some(Self {
            context,
            clock,
            handler: Some(handler),
        })
    }
}

fn insertion_line(view: &gtk4::TextView) -> (i32, i32, i32) {
    // Passing no iterator includes the preedit cursor.
    let (rect, _) = view.cursor_locations(None);
    let (x, y) = view.buffer_to_window_coords(gtk4::TextWindowType::Widget, rect.x(), rect.y());
    (x, y, rect.height())
}

fn reveal_caret(field: &Widget, context: Option<&gtk4::IMContext>) {
    let mut marked = None;
    let area = if let Some(text) = field.downcast_ref::<gtk4::Text>() {
        let start = text.position() as usize;
        let at = |pos| text.compute_cursor_extents(pos).0;
        let cursor = if let Some(context) = context {
            // An input method can leave the cursor at the start of the word.
            let (word, _, offset) = context.preedit_string();
            let a = at(start).x();
            let b = at(start + word.chars().count()).x();
            marked = Some((a.min(b), a.max(b)));
            at(start + offset as usize)
        } else {
            at(start)
        };
        let x = cursor.x();
        let frame = text
            .parent()
            .and_downcast::<Entry>()
            .and_then(|entry| entry.compute_bounds(field))
            .unwrap_or(cursor);
        graphene::Rect::new(x, frame.y(), 1., frame.height())
    } else if let Some(view) = field.downcast_ref::<gtk4::TextView>() {
        // Keep the same clearance under the heading as at the start of the view.
        let (x, y, height) = insertion_line(view);
        let margin = view.top_margin().min(y).max(0);
        graphene::Rect::new(x as f32, (y - margin) as f32, 1., (height + margin) as f32)
    } else {
        return;
    };
    reveal_area(field, area, marked);
}

pub(super) fn reveal_keyboard_focus(window: &Window) {
    let Some(widget) = gtk4::prelude::GtkWindowExt::focus(window) else {
        return;
    };
    // Let GTK handle ordinary viewports. Wait for focus to settle so a
    // second move cannot pull a previous control back into view.
    if !layers(&widget).any(|layer| !layer.imp().rows.pins.borrow().is_empty()) {
        return;
    }
    let weak = widget.downgrade();
    glib::idle_add_local_once(move || {
        let Some(widget) = weak
            .upgrade()
            .filter(|w| w.has_visible_focus() && w.is_mapped())
        else {
            return;
        };
        if let Some(bounds) = widget.compute_bounds(&widget) {
            reveal_area(&widget, bounds, None);
        }
    });
}

fn reveal_area(field: &Widget, area: graphene::Rect, marked: Option<(f32, f32)>) {
    let at = area.top_left();
    let height = area.height();
    let mut child = field.clone();
    let mut cursor = at;
    for layer in layers(field) {
        let rows = &layer.imp().rows;
        let Some(point) = child.compute_point(&layer, &cursor) else {
            return;
        };
        let (x, y) = (point.x(), point.y());
        let inset = rows
            .pins
            .borrow()
            .iter()
            .filter_map(|pin| pin.inset(field, &layer, x..x + area.width(), y))
            .fold(0., f32::max);
        let Some(port) = layer
            .ancestor(Viewport::static_type())
            .and_downcast::<Viewport>()
        else {
            return;
        };
        let (Some(horizontal), Some(vertical)) = (port.hadjustment(), port.vadjustment()) else {
            return;
        };
        fit(&port, &vertical, y - inset, y + height);
        let left = x - at.x();
        let width = field.width() as f32;
        if f64::from(width) <= horizontal.page_size() {
            fit(&port, &horizontal, left, left + width);
        } else {
            // Leave room on both sides of the caret at fractional scales.
            let page = horizontal.page_size() as f32;
            let (a, b) = marked
                .map(|(a, b)| (left + a.min(at.x()), left + b.max(at.x())))
                .filter(|(a, b)| b - a + 1. <= page)
                .unwrap_or((x, x));
            let pad = ((page - (b - a) - 1.) / 2.).clamp(0., 8.);
            fit(&port, &horizontal, a - pad, b + 1. + pad);
        }

        // An adjustment can change before GTK allocates the new frame.
        // Carry the displayed point through each enclosing viewport,
        // including the shift that holds mounted rows during a refill.
        cursor = graphene::Point::new(
            x - horizontal.value().trunc() as f32,
            y - rows.visible(&vertical).trunc() as f32,
        );
        child = port.upcast();
    }
}

fn fit(port: &Viewport, axis: &Adjustment, start: f32, end: f32) {
    let scroll = axis.value();
    let next = scroll
        .min(f64::from(start).floor())
        .max(f64::from(end).ceil() - axis.page_size());
    if next != scroll {
        stop_kinetic(port);
    }
    // GTK can be animating a wide field towards its far edge.
    // Setting even the current value cancels that pending move.
    axis.set_value(next);
}

fn stop_kinetic(port: &Viewport) {
    if let Some(window) = port
        .parent()
        .and_downcast::<ScrolledWindow>()
        .filter(|w| w.is_kinetic_scrolling())
    {
        // Cancel overshoot. Its next tick would restore the old end of the document.
        window.set_kinetic_scrolling(false);
        window.set_kinetic_scrolling(true);
    }
}

pub(super) fn reveal(widget: &Widget, focus: bool) {
    // Asking an already focused entry for focus selects its entire value.
    if focus
        && !widget
            .downcast_ref::<gtk4::Entry>()
            .and_then(|entry| entry.delegate())
            .is_some_and(|text| text.is_focus())
    {
        // A text area's scroll container can take focus from its editor.
        if let Some(view) = native::editor(widget) {
            view.grab_focus();
        } else {
            widget.grab_focus();
        }
    }
    let mut child = widget.clone();
    let mut next = child.parent();
    while let Some(parent) = next {
        next = parent.parent();
        let Ok(port) = parent.downcast::<Viewport>() else {
            continue;
        };
        stop_kinetic(&port);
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
