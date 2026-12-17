//! A drag belongs to the window, so scrolling can retire the original grip.
use super::*;
use exact_core_engine::ReorderPart as Part;
use exact_motion::{
    gesture::{
        GestureProgramEvent as Event, PointerPhase as Contact, ReorderHandleDesc,
        ReorderKeyDir as Direction, ReorderListDesc, ReorderPhase as Phase, ReorderSession,
        ReorderSlot, ReorderStepAction as Step, REORDER_AUTOSCROLL_MAX_DT, REORDER_SLOP_MIN,
    },
    Engine,
};
use gtk4::Overlay;

pub(super) struct Mount {
    pub target: Target,
    pub rect: crate::Rect,
    pub name: String,
    pub opacity: f64,
    pub widget: Widget,
    pub part: Part,
}

pub(super) type Update = Box<dyn Fn(Vec<Mount>, Vec<(u64, Widget)>, Receipt)>;
type State = Rc<RefCell<Board>>;

struct Board {
    root: Overlay,
    layer: Fixed,
    copy: gtk4::Picture,
    last: f64,
    ticking: bool,
    dirty: bool,
    tx: Sender<Action>,
    receipt: Receipt,
    mounts: HashMap<u64, Mount>,
    buttons: HashMap<u64, Button>,
    order: Vec<Widget>,
    session: ReorderSession,
    engine: Engine,
    origin: std::time::Instant,
}

impl Board {
    fn now(&self) -> f64 {
        self.origin.elapsed().as_secs_f64()
    }

    fn lists(&self) -> (Vec<ReorderListDesc>, Vec<ReorderHandleDesc>) {
        let mut lists = Vec::new();
        let mut handles = Vec::new();
        let mut rows: HashMap<u64, Vec<ReorderSlot>> = HashMap::new();
        for (&node, m) in &self.mounts {
            match &m.part {
                Part::List {
                    id,
                    count,
                    first_y,
                    group,
                    ..
                } => {
                    let Some(port) = m.widget.downcast_ref::<gtk4::ScrolledWindow>() else {
                        continue;
                    };
                    let Some(rect) = port.compute_bounds(&self.root) else {
                        continue;
                    };
                    let axis = port.vadjustment();
                    let mut left = rect.x();
                    let mut top = rect.y();
                    let mut bottom = top + rect.height();
                    let mut right = left + rect.width();
                    let mut cur = port.parent();
                    while let Some(parent) = cur {
                        if parent.is::<gtk4::ScrolledWindow>() || parent == self.root {
                            if let Some(clip) = parent.compute_bounds(&self.root) {
                                left = left.max(clip.x());
                                top = top.max(clip.y());
                                right = right.min(clip.x() + clip.width());
                                bottom = bottom.min(clip.y() + clip.height());
                            }
                        }
                        if parent == self.root {
                            break;
                        }
                        cur = parent.parent();
                    }
                    lists.push(ReorderListDesc {
                        list_node: node,
                        list_id: id.clone(),
                        group: (!group.is_empty()).then(|| group.clone()),
                        document_x: rect.x().into(),
                        top_clip: (top - rect.y()).into(),
                        viewport_origin: [left.into(), top.into()],
                        viewport_size: [
                            (right - left).max(0.).into(),
                            (bottom - top).max(0.).into(),
                        ],
                        scroll_y: axis.value(),
                        max_scroll_y: (axis.upper() - axis.page_size()).max(0.),
                        content_extent: axis.upper(),
                        total_count: *count as usize,
                        first_y: (*first_y).into(),
                        slots: Vec::new(),
                    });
                }
                Part::Handle {
                    list,
                    row,
                    disabled,
                    ..
                } => handles.push(ReorderHandleDesc {
                    handle_node: node,
                    row_node: u64::from(*row),
                    list_node: u64::from(*list),
                    disabled: *disabled || !m.widget.is_sensitive(),
                }),
                Part::Row {
                    list, index, key, ..
                } => {
                    rows.entry(u64::from(*list)).or_default().push(ReorderSlot {
                        row_node: node,
                        logical_index: *index as usize,
                        key: key.clone(),
                        y: m.rect.y.into(),
                        height: m.rect.h.into(),
                    });
                }
            }
        }
        // Left and right visit columns in screen order. Scene numbers follow allocation.
        lists.sort_by(|a, b| {
            a.document_x
                .total_cmp(&b.document_x)
                .then(a.viewport_origin[1].total_cmp(&b.viewport_origin[1]))
                .then(a.list_node.cmp(&b.list_node))
        });
        for list in &mut lists {
            list.slots = rows.remove(&list.list_node).unwrap_or_default();
            list.slots.sort_by_key(|slot| slot.logical_index);
        }
        (lists, handles)
    }

    fn sync(&mut self) {
        self.dirty = false;
        let (lists, handles) = self.lists();
        let now = self.now();
        self.session
            .sync_lists(lists, handles, &mut self.engine, now);
    }

    fn send(&self, events: impl IntoIterator<Item = Event>) {
        for event in events {
            if let Event::Commit(c) = event {
                if let Some(dest) = self.mounts.get(&c.node) {
                    let _ = self
                        .tx
                        .send(Action::Gesture(dest.target, self.receipt.id, c.kind));
                }
            }
        }
    }

    fn key(&mut self, node: u64, key: gdk::Key) -> glib::Propagation {
        use gdk::Key as K;
        self.sync();
        let now = self.now();
        let events = if self.session.phase() != Phase::KeyActive {
            if key != K::space {
                return glib::Propagation::Proceed;
            }
            self.session.key_begin(node, now, &mut self.engine)
        } else if key == K::Escape {
            self.session.key_cancel(now, &mut self.engine)
        } else if matches!(key, K::space | K::Return | K::KP_Enter) {
            self.session.key_drop(now, &mut self.engine)
        } else {
            let direction = match key {
                K::Up => Direction::Up,
                K::Down => Direction::Down,
                K::Left => Direction::PrevList,
                K::Right => Direction::NextList,
                _ => return glib::Propagation::Proceed,
            };
            self.session.key_step(direction, now, &mut self.engine)
        };
        self.send(events);
        glib::Propagation::Stop
    }

    fn pointer(&mut self, phase: Contact, x: f64, y: f64) -> bool {
        let hit = if phase == Contact::Down {
            let Some(hit) = self.root.pick(x, y, gtk4::PickFlags::DEFAULT) else {
                return false;
            };
            let Some((&node, _)) = self
                .buttons
                .iter()
                .find(|(_, b)| hit == **b || hit.is_ancestor(*b))
            else {
                return false;
            };
            self.sync();
            vec![node]
        } else {
            Vec::new()
        };
        let phase = if phase == Contact::Up
            && (x < 0. || y < 0. || x >= self.root.width() as f64 || y >= self.root.height() as f64)
        {
            Contact::Cancel
        } else {
            phase
        };
        let now = self.now();
        let (claimed, events) = self.session.step_pointer_root(
            1,
            phase,
            x,
            y,
            now,
            &hit,
            REORDER_SLOP_MIN,
            &mut self.engine,
        );
        self.send(events);
        if phase == Contact::Down {
            return self.session.phase() == Phase::Armed;
        }
        claimed
    }

    fn animate(&mut self) {
        if self.dirty {
            self.sync();
        }
        let now = self.now();
        let dt = (now - self.last).clamp(0., REORDER_AUTOSCROLL_MAX_DT);
        self.last = now;
        if let Some(hint) = self.session.autoscroll_hint() {
            if let Some(port) = self
                .mounts
                .get(&hint.list_node)
                .and_then(|m| m.widget.downcast_ref::<gtk4::ScrolledWindow>())
            {
                let axis = port.vadjustment();
                axis.set_value(axis.value() + hint.velocity_dp_s * dt);
                self.session
                    .step_scroll(hint.list_node, axis.value(), now, &mut self.engine);
            }
        }
        let events = self.session.advance(now, &mut self.engine);
        self.send(events);
        if let Some(lift) = self.session.lifted_visual(&self.engine) {
            if !self.copy.is_visible() {
                if let Some(row) = self.mounts.get(&lift.origin_row_node) {
                    let snapshot = gtk4::WidgetPaintable::new(Some(&row.widget)).current_image();
                    self.copy.set_paintable(Some(&snapshot));
                    self.copy.set_visible(true);
                }
            }
            let [left, top, w, h] = lift.origin_rect;
            self.copy
                .set_size_request(w.round() as i32, h.round() as i32);
            self.copy.set_opacity(lift.opacity);
            let transform = gtk4::gsk::Transform::new()
                .translate(&gtk4::graphene::Point::new(
                    (left + lift.dx + w * 0.5) as f32,
                    (top + lift.dy + h * 0.5) as f32,
                ))
                .scale(lift.scale as f32, lift.scale as f32)
                .translate(&gtk4::graphene::Point::new(
                    (-w * 0.5) as f32,
                    (-h * 0.5) as f32,
                ));
            self.layer.set_child_transform(&self.copy, Some(&transform));
        } else if self.copy.is_visible() {
            self.copy.set_visible(false);
            self.copy.set_paintable(None::<&gdk::Paintable>);
        }
        for (&node, m) in &self.mounts {
            if !matches!(m.part, Part::Row { .. }) {
                continue;
            }
            let hidden = self.session.is_row_hidden(node, &self.engine);
            m.widget.set_opacity(if hidden { 0. } else { m.opacity });
            let shift = self.session.sibling_offset(node, &self.engine);
            if let Some(parent) = m.widget.parent().and_downcast::<Fixed>() {
                parent.move_(&m.widget, m.rect.x.into(), f64::from(m.rect.y) + shift);
            }
        }
    }
}

fn schedule(state: &State) {
    let mut board = state.borrow_mut();
    if board.ticking || !board.session.is_active() && board.engine.is_still() {
        return;
    }
    board.ticking = true;
    board.last = board.now();
    let weak = Rc::downgrade(state);
    board.root.add_tick_callback(move |_, _| {
        let Some(state) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let mut board = state.borrow_mut();
        board.animate();
        if !matches!(board.session.phase(), Phase::Idle | Phase::KeyActive)
            || !board.engine.is_still()
        {
            glib::ControlFlow::Continue
        } else {
            board.ticking = false;
            glib::ControlFlow::Break
        }
    });
}

fn pointer_input(root: &Overlay, state: &State) {
    use gtk4::EventSequenceState::{Claimed, Denied};
    let gesture = gtk4::GestureDrag::new();
    gesture.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let weak = Rc::downgrade(state);
    gesture.connect_drag_begin(move |g, x, y| {
        let Some(state) = weak.upgrade() else { return };
        let armed = state.borrow_mut().pointer(Contact::Down, x, y);
        if !armed {
            g.set_state(Denied);
        }
    });
    let weak = Rc::downgrade(state);
    gesture.connect_drag_update(move |g, dx, dy| {
        let Some(state) = weak.upgrade() else { return };
        let Some((x, y)) = g.start_point() else {
            return;
        };
        let claim = state.borrow_mut().pointer(Contact::Move, x + dx, y + dy);
        if claim {
            g.set_state(Claimed);
            schedule(&state);
        }
    });
    let weak = Rc::downgrade(state);
    gesture.connect_cancel(move |_, _| {
        if let Some(state) = weak.upgrade() {
            state.borrow_mut().pointer(Contact::Cancel, 0., 0.);
            schedule(&state);
        }
    });
    let weak = Rc::downgrade(state);
    gesture.connect_drag_end(move |g, dx, dy| {
        let Some(state) = weak.upgrade() else { return };
        let (x, y) = g.start_point().unwrap_or_default();
        let phase = if g.current_event().is_some_and(|e| {
            matches!(
                e.event_type(),
                gdk::EventType::ButtonRelease | gdk::EventType::TouchEnd
            )
        }) {
            Contact::Up
        } else {
            Contact::Cancel
        };
        state.borrow_mut().pointer(phase, x + dx, y + dy);
        schedule(&state);
    });
    root.add_controller(gesture);
}

fn menu(state: &State, node: u64, button: &Button) {
    let mut board = state.borrow_mut();
    board.sync();
    let actions = board.session.available_actions(node);
    let mut options = Vec::new();
    if actions.can_move_up {
        options.push(("Move up".to_string(), Step::MoveUp));
    }
    if actions.can_move_down {
        options.push(("Move down".to_string(), Step::MoveDown));
    }
    for (target, id) in actions.target_lists {
        options.push((format!("Move to {id}"), Step::MoveToList(target)));
    }
    if options.is_empty() {
        return;
    }
    let frame = board.receipt.id;
    let root = board.root.clone();
    drop(board);
    // Assistive technology can activate a mounted grip outside the viewport.
    scroll::reveal(button.upcast_ref(), true);
    let items = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    let pop = gtk4::Popover::new();
    pop.set_child(Some(&items));
    pop.set_parent(&root);
    if let Some(rect) = button.compute_bounds(&root) {
        let p = rect.center();
        let x = (p.x() as i32).clamp(0, (root.width() - 1).max(0));
        let y = (p.y() as i32).clamp(0, (root.height() - 1).max(0));
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x, y, 1, 1)));
    }
    for (label, action) in options {
        let option = Button::with_label(&label);
        let weak = Rc::downgrade(state);
        let menu = pop.downgrade();
        option.connect_clicked(move |_| {
            if let Some(p) = menu.upgrade() {
                p.popdown();
            }
            let Some(state) = weak.upgrade() else { return };
            let mut board = state.borrow_mut();
            if board.receipt.id != frame {
                return;
            }
            board.sync();
            let board = &mut *board;
            let event = board
                .session
                .step_action(node, action, board.now(), &mut board.engine);
            board.send(event);
        });
        items.append(&option);
    }
    pop.connect_closed(|p| p.unparent());
    pop.popup();
}

fn grip(state: &State, m: &Mount, node: u64) -> Button {
    let button = Button::builder().has_frame(false).build();
    // The authored grip supplies the drawing and the entire hit box.
    let css = gtk4::CssProvider::new();
    css.load_from_string("button { padding: 0; border: 0; min-width: 0; min-height: 0; }");
    #[allow(deprecated)]
    button
        .style_context()
        .add_provider(&css, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let weak = Rc::downgrade(state);
    keys.connect_key_pressed(move |_, key, _, _| {
        let Some(board) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let result = board.borrow_mut().key(node, key);
        schedule(&board);
        result
    });
    button.add_controller(keys);
    let weak = Rc::downgrade(state);
    button.connect_clicked(move |button| {
        if let Some(state) = weak.upgrade() {
            menu(&state, node, button);
        }
    });
    if let Some(group) = m.widget.downcast_ref::<Fixed>() {
        group.put(&button, 0., 0.);
    }
    button
}

pub(super) fn install(root: &Overlay, tx: Sender<Action>) -> Update {
    let layer = Fixed::new();
    layer.set_can_target(false);
    layer.set_accessible_role(gtk4::AccessibleRole::Presentation);
    root.add_overlay(&layer);
    let copy = gtk4::Picture::new();
    copy.set_visible(false);
    layer.put(&copy, 0., 0.);
    let state = Rc::new(RefCell::new(Board {
        layer,
        copy,
        last: 0.,
        ticking: false,
        dirty: false,
        root: root.clone(),
        tx,
        receipt: Receipt::default(),
        mounts: HashMap::new(),
        buttons: HashMap::new(),
        order: Vec::new(),
        session: ReorderSession::new(),
        engine: Engine::new(),
        origin: std::time::Instant::now(),
    }));
    pointer_input(root, &state);
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let weak = Rc::downgrade(&state);
    keys.connect_key_pressed(move |_, key, _, mods| {
        use glib::Propagation::{Proceed, Stop};
        if !matches!(key, gdk::Key::Tab | gdk::Key::ISO_Left_Tab)
            || mods.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK)
        {
            return Proceed;
        }
        let Some(state) = weak.upgrade() else {
            return Proceed;
        };
        let mut board = state.borrow_mut();
        let mut order = board.order.clone();
        if mods.contains(gdk::ModifierType::SHIFT_MASK) {
            order.reverse();
        }
        let start = order
            .iter()
            .position(|w| w.has_focus())
            .map_or(0, |i| i + 1);
        if board.session.phase() == Phase::KeyActive {
            let board = &mut *board;
            board.session.key_cancel(board.now(), &mut board.engine);
        }
        drop(board);
        schedule(&state);
        for widget in &order[start..] {
            if widget.is_sensitive() && widget.grab_focus() {
                scroll::reveal(widget, false);
                return Stop;
            }
        }
        Proceed
    });
    root.add_controller(keys);
    Box::new(move |mounts, order, receipt| {
        let mut board = state.borrow_mut();
        if board.receipt.deliveries != receipt.deliveries {
            let board = &mut *board;
            if board.session.phase() == Phase::KeyActive {
                board.session.key_cancel(board.now(), &mut board.engine);
            } else {
                board.pointer(Contact::Cancel, 0., 0.);
            }
        }
        board.receipt = receipt;
        board.dirty = true;
        let mut buttons = std::mem::take(&mut board.buttons);
        board.mounts.clear();
        for m in mounts {
            let node = u64::from(m.target.node);
            if let Part::Handle { disabled, .. } = m.part {
                let button = buttons
                    .remove(&node)
                    .filter(|b| b.parent().as_ref() == Some(&m.widget))
                    .unwrap_or_else(|| grip(&state, &m, node));
                button.set_size_request(m.rect.w, m.rect.h);
                button.set_sensitive(!disabled);
                button.update_property(&[Property::Label(&m.name)]);
                board.buttons.insert(node, button);
            }
            board.mounts.insert(node, m);
        }
        board.order = order
            .into_iter()
            .map(|(id, w)| board.buttons.get(&id).map_or(w, |b| b.clone().upcast()))
            .collect();
    })
}
