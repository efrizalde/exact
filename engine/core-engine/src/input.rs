use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_plan::Value;

/// What a secure field's typed value is recorded as.
const MASKED: &str = "•••";

/// Bound the key before decoding it, even in a session without a key receiver.
#[cfg(exact_native)]
fn check_key_bytes(kind: exact_scene::NativeEvent, len: usize) -> Result<(), &'static str> {
    if kind == exact_scene::NativeEvent::Key && len > MAX_NATIVE_KEY_BYTES {
        return Err("key input exceeds 256 UTF-8 bytes; send one keyboard record");
    }
    Ok(())
}

/// Clear a secure field's captured value from the recorded cause and its turn's writes.
#[cfg(exact_native)]
pub(super) fn mask(event: &mut Event, writes: &mut [Write]) {
    match event {
        Event::Text { text, .. } => text.clear(),
        Event::Shown { input, .. } => mask(input, &mut []),
        Event::Observed { record, value } => {
            record.value_offset = 0;
            record.value_count = 0;
            value.clear();
        }
        #[cfg(exact_native)]
        Event::Native { value, .. } => value.clear(),
        _ => {}
    }
    for write in writes {
        write.value = format!("\"{MASKED}\"");
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    pub(super) fn refused_at_posting(&self, event: &Event) -> Option<Verdict> {
        match event {
            Event::Shown { input, .. } => self.refused_at_posting(input),
            #[cfg(exact_native)]
            Event::Native {
                kind: exact_scene::NativeEvent::Key,
                value,
                ..
            } => {
                if value.len() > MAX_NATIVE_KEY_BYTES {
                    Some(Verdict::AppRefused)
                } else if !self.view.key_receiver_installed {
                    Some(Verdict::WrongSession)
                } else {
                    None
                }
            }
            #[cfg(exact_native)]
            Event::Native {
                kind: exact_scene::NativeEvent::HoverEnter | exact_scene::NativeEvent::HoverLeave,
                ..
            } if !self.view.sites.hover => Some(Verdict::WrongSession),
            #[cfg(exact_native)]
            Event::Native {
                kind: exact_scene::NativeEvent::ReorderDrop,
                value,
                ..
            } if exact_scene::parse_reorder_drop_payload(value).is_none() => {
                Some(Verdict::AppRefused)
            }
            #[cfg(exact_native)]
            Event::Native {
                kind: exact_scene::NativeEvent::Refresh,
                request,
                value,
                ..
            } => self.validate_refresh_input(None, *request, value),
            #[cfg(exact_native)]
            Event::Submit { .. } => Some(Verdict::AppRefused),
            _ => None,
        }
    }

    pub(super) fn is_secure_slot(
        &self,
        session: &Session<DATA, SELECT>,
        id: exact_core::SlotId,
        site: exact_core_plan::Site,
    ) -> bool {
        let row = session.reader().get(id);
        let textarea = row.as_ref().is_some_and(|row| {
            row.properties
                .string(exact_core::scene_delta::StringProperty::SemanticTag)
                .is_some_and(|tag| tag == "textarea")
        }) || (site.declaration != exact_core_plan::lists::VIEW
            && self
                .plan
                .node(exact_plan::NodesId(site.declaration))
                .bindings
                .iter()
                .any(|b_id| {
                    let b = self.plan.binding(b_id);
                    b.kind == exact_plan::BindingKind::Prop
                        && b.id == exact_core_plan::vocab::PropId::SemanticTag as u16
                        && exact_core_plan::literal_value(&self.plan, &b)
                            .is_some_and(|v| v.as_str() == Some("textarea"))
                }));
        if textarea {
            return false;
        }
        if let Some(dynamic) = row.and_then(|row| {
            row.properties.carried().and_then(|set| {
                match set.get(exact_core_plan::vocab::PropId::Type as u16) {
                    Some(exact_core::scene_delta::columns::Value::Str(text)) => {
                        text.try_string().ok()
                    }
                    _ => None,
                }
            })
        }) {
            return secure(Some(&dynamic));
        }
        secure(self.view.sites.control(site))
    }

    /// The event types into a password field.
    #[cfg(exact_native)]
    pub(super) fn secure(&self, event: &Event) -> bool {
        let node = match event {
            Event::Text { node, .. } => *node,
            Event::Shown { input, .. } => return self.secure(input),
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind: exact_scene::NativeEvent::Key,
                ..
            } => target.node,
            #[cfg(exact_native)]
            Event::Observed { record, .. }
                if matches!(
                    exact_scene::Observed::of(record.kind),
                    Some(exact_scene::Observed::Value | exact_scene::Observed::Composition)
                ) =>
            {
                let mounted = self.session.as_ref().and_then(|s| {
                    s.shown_target(&self.view.numbers, record.node, record.node_generation)
                });
                if mounted.is_none() {
                    return true;
                }
                record.node
            }
            _ => return false,
        };
        let Some(session) = &self.session else {
            return false;
        };
        let id = self.view.numbers.resolve(&session.reader(), node);
        id.and_then(|id| {
            self.view
                .sites
                .site(session.core(), id)
                .map(|(_, s)| (id, s))
        })
        .is_some_and(|(id, site)| self.is_secure_slot(session, id, site))
    }

    /// Each text and input value in the node's subtree, in displayed order. A text node
    /// without a text binding contributes nothing; a password field's value is masked.
    pub(super) fn texts(&self, node: u32) -> Result<Vec<String>, Verdict> {
        let session = self.session.as_ref().ok_or(Verdict::Ended)?;
        let reader = session.reader();
        let root = self.view.numbers.resolve(&reader, node);
        use exact_core::scene_delta::TextQuery;
        reader
            .shown_texts(root, |id| match self.view.sites.site(session.core(), id) {
                Some((Kind::Text, _)) => session.role(id)?.0.then_some(TextQuery::Text),
                Some((Kind::Field, site)) => Some(TextQuery::Field {
                    mask: self.is_secure_slot(session, id, site).then_some(MASKED),
                }),
                Some((Kind::Progress | Kind::Select, _)) => Some(TextQuery::Field { mask: None }),
                #[cfg(any(not(exact_core_product), exact_date_input))]
                Some((Kind::Date | Kind::Time, _)) => Some(TextQuery::Field { mask: None }),
                _ => None,
            })
            .map_err(|_| Verdict::AppRefused)
    }

    pub(super) fn drain(&mut self) {
        while self.run() != Verdict::Idle {}
    }

    /// A navigation's target: as a shown input's, but a link need not take input.
    #[cfg(exact_native)]
    pub(super) fn navigable(
        &self,
        target: Target,
        kind: exact_scene::NativeEvent,
    ) -> Option<exact_core::SlotId> {
        // Finishing an existing drag needs the original mount, even under a modal.
        if matches!(
            kind,
            exact_scene::NativeEvent::DragEnd | exact_scene::NativeEvent::LocalLeave
        ) {
            let id = self.displayed(target, |scene, t| {
                t.revision != 0
                    && t.revision <= scene.header.revision
                    && scene
                        .item(t.node)
                        .is_some_and(|i| i.node.generation == t.generation)
            })?;
            self.session.as_ref()?.handler(
                id,
                if kind == exact_scene::NativeEvent::DragEnd {
                    exact_plan::EventKind::Dragend
                } else {
                    exact_plan::EventKind::Dragleave
                },
            )?;
            return Some(id);
        }
        self.displayed(target, |scene, t| {
            let held = scene.header.revision;
            t.revision != 0
                && t.revision <= held
                && scene.item(t.node).is_some_and(|i| {
                    i.node.generation == t.generation
                        && i.node.flags & exact_scene::flag::DISABLED == 0
                        && (i.node.kind != Kind::NativeView as u32
                            || self
                                .receiver
                                .refused
                                .binary_search(&target.revision)
                                .is_err())
                })
                && (!scene.inert(t.node)
                    || matches!(
                        kind,
                        exact_scene::NativeEvent::Focus
                            | exact_scene::NativeEvent::Blur
                            | exact_scene::NativeEvent::Key
                            | exact_scene::NativeEvent::RequestClose
                    ) && scene
                        .item(t.node)
                        .is_some_and(|item| item.node.kind == exact_scene::Kind::Field as u32)
                        && scene.accepts_target(t))
        })
    }

    pub(super) fn displayed(
        &self,
        mut target: Target,
        accepts: impl Fn(&exact_scene::Snapshot, &Target) -> bool,
    ) -> Option<exact_core::SlotId> {
        let s = self.session.as_ref()?;
        let id = s.shown_target(&self.view.numbers, target.node, target.generation)?;
        if self.view.status.recovering() || !accepts(&self.view.scene.snapshot(), &target) {
            return None;
        }
        if self.view.status.dirty() && self.plan.router.is_some() {
            let tables = self.view.sites.project::<EDITS>(
                &s.style_reader(),
                &self.view.entries,
                &mut self.view.numbers.clone(),
            );
            #[cfg(exact_native)]
            {
                let mut producer =
                    Producer::new(self.view.scene.session(), self.view.generation).ok()?;
                producer.walked(tables.ok()?.tables).ok()?;
                target.revision = producer.snapshot().header.revision;
                return accepts(producer.snapshot(), &target).then_some(id);
            }
            #[cfg(not(exact_native))]
            {
                let mut fresh = Scene::new(self.view.scene.session(), self.view.generation).ok()?;
                fresh.make(None, &tables.ok()?.tables).ok()?;
                let shown = fresh.snapshot();
                target.revision = shown.header.revision;
                return accepts(&shown, &target).then_some(id);
            }
        }
        Some(id)
    }

    pub(super) fn dispatch(&mut self, event: &mut Event, writes: &mut Vec<Write>) -> Verdict {
        let Some(session) = &mut self.session else {
            return if matches!(event, Event::Observed { .. }) {
                Verdict::Dropped
            } else {
                Verdict::Ended
            };
        };
        match event {
            Event::Clock { by_ms } => {
                if by_ms.is_none() && self.timing.clock.is_some() {
                    return Verdict::AppRefused;
                }
                let delta = by_ms.unwrap_or(0.);
                let before = session.now();
                if !delta.is_finite() || delta < 0. || session.advance(delta).is_err() {
                    return Verdict::AppRefused;
                }
                // The record names the advance the clock settled, after rounding.
                *by_ms = Some(session.now() - before);
                Verdict::Accepted
            }
            Event::Press { node } | Event::Text { node, .. } => {
                use exact_plan::EventKind::{Input, Press};
                let Some(id) = self.view.numbers.resolve(&session.reader(), *node) else {
                    return Verdict::CommitRefused;
                };
                {
                    let reader = session.reader();
                    if self.view.slot_inert(&reader, id) || self.view.slot_disabled(&reader, id) {
                        return Verdict::Dropped;
                    }
                }
                let (kind, payload) = if let Event::Text { text, .. } = event {
                    #[cfg(any(not(exact_core_product), exact_date_input))]
                    let date_or_time = self
                        .view
                        .sites
                        .site(session.core(), id)
                        .map(|(k, _)| k)
                        .filter(|k| matches!(k, Kind::Date | Kind::Time));
                    #[cfg(any(not(exact_core_product), exact_date_input))]
                    if let Some(node_kind) = date_or_time {
                        return self.dispatch_date_or_time_text(id, node_kind, text, writes);
                    }
                    #[cfg(any(not(exact_core_product), exact_date_input))]
                    let session = self.session.as_ref().expect("mounted target");
                    let has_input = session.handler(id, Input).is_some();
                    let has_change = session.handler(id, exact_plan::EventKind::Change).is_some();
                    let kind = if !has_input && has_change {
                        exact_plan::EventKind::Change
                    } else {
                        Input
                    };
                    let value = if crate::carried::control_type_of(
                        &self.plan,
                        &self.view.sites,
                        session,
                        id,
                    )
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("range"))
                    {
                        match text.trim().parse::<f64>() {
                            Ok(n) if n.is_finite() => Value::Number(n),
                            _ => return Verdict::CommitRefused,
                        }
                    } else {
                        Value::str(text)
                    };
                    (kind, Some(value))
                } else {
                    #[cfg(all(
                        feature = "development",
                        not(exact_core_no_std),
                        not(exact_core_product)
                    ))]
                    let session = match self.authored_menu_press(id, writes) {
                        Some(verdict) => return verdict,
                        None => self.session.as_ref().expect("mounted target"),
                    };
                    if session.handler(id, Press).is_none() {
                        let href_and_target = session.reader().get(id).and_then(|row| {
                            let target = carried::target_prop(&row.properties).unwrap_or_default();
                            let href = row
                                .properties
                                .owned(exact_core::scene_delta::StringProperty::Href)
                                .ok()
                                .flatten()?;
                            Some((href, target))
                        });
                        #[cfg(not(exact_core_no_std))]
                        let dialog_cmd = if SELECT & exact_core_plan::CARRIED != 0 {
                            crate::carried::dialog_command_of(session, id)
                        } else {
                            None
                        };
                        if let Some((href, link_target)) = href_and_target {
                            if let Some(verdict) = self.open_link_target(&href, &link_target) {
                                return verdict;
                            }
                            if href.starts_with('/')
                                && !href.starts_with("//")
                                && (link_target.is_empty()
                                    || link_target.eq_ignore_ascii_case("_self"))
                            {
                                return self.navigate_link(id, &href, None, writes);
                            }
                        }
                        #[cfg(not(exact_core_no_std))]
                        if let Some((cmd, target_id)) = dialog_cmd {
                            let session = self.session.as_mut().expect("mounted target");
                            return crate::carried::run_dialog_command_button(
                                session, &cmd, &target_id,
                            );
                        }
                    }
                    (Press, None)
                };
                self.deliver_action(id, kind, payload, writes)
            }
            Event::Back if self.plan.router.is_none() => Verdict::Accepted,
            #[cfg(all(not(exact_core_no_std), any(exact_native, not(exact_core_product))))]
            Event::Back if back_guard::enabled(self.view.sites.back_guards, &self.plan) => {
                self.dispatch_back_guard(writes)
            }
            Event::Back => self.back(writes),
            Event::DismissModal { .. } if self.plan.router.is_none() => Verdict::Accepted,
            Event::DismissModal { modal_root_visit } => {
                self.dismiss_modal_writes(*modal_root_visit, writes)
            }
            Event::Scroll {
                node,
                motion,
                position,
            } => {
                let result = self.scroll_event(*node, *motion, writes);
                *position = result.ok().flatten();
                result.map_or_else(|v| v, |_| Verdict::Accepted)
            }
            Event::Shown { .. } => Verdict::Dropped,
            Event::Observed { record, .. } if record.session != self.view.scene.session() => {
                Verdict::WrongSession
            }
            Event::Observed { record, .. } if record.generation != self.view.generation => {
                Verdict::StaleGeneration
            }
            Event::Observed { record, value } => self.observed(*record, value, writes),
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind: exact_scene::NativeEvent::Navigate,
                request,
                value,
                ..
            } => {
                let Some(id) = self.live_native_slot(*target, true) else {
                    return Verdict::Dropped;
                };
                let session = self.session.as_ref().expect("displayed document");
                let reader = session.reader();
                let link_target = reader
                    .get(id)
                    .and_then(|row| carried::target_prop(&row.properties));
                let verdict = self.navigate_link(id, value, link_target.as_deref(), writes);
                if verdict == Verdict::Accepted {
                    self.view.native_decision = exact_scene::NativeDecision::new(
                        *request,
                        target.node,
                        target.generation,
                        0,
                    );
                }
                verdict
            }
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind:
                    kind @ (exact_scene::NativeEvent::Activate
                    | exact_scene::NativeEvent::Close
                    | exact_scene::NativeEvent::RequestClose),
                request,
                value,
            } => self.dispatch_native_dialog(*target, *kind, *request, value, writes),
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind: kind @ (exact_scene::NativeEvent::Focus | exact_scene::NativeEvent::Blur),
                ..
            } => {
                let check = *kind == exact_scene::NativeEvent::Focus;
                let Some(id) = self.live_native_slot(*target, check) else {
                    return Verdict::Dropped;
                };
                let session = self.session.as_ref().expect("displayed document");
                let kind = if *kind == exact_scene::NativeEvent::Focus {
                    exact_plan::EventKind::Focus
                } else {
                    exact_plan::EventKind::Blur
                };
                if session.handler(id, kind).is_none() {
                    return Verdict::Accepted;
                }
                self.deliver_action(id, kind, None, writes)
            }
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind:
                    kind @ (exact_scene::NativeEvent::LocalDrop
                    | exact_scene::NativeEvent::LocalDropPreviewed
                    | exact_scene::NativeEvent::LocalEnter
                    | exact_scene::NativeEvent::LocalOver
                    | exact_scene::NativeEvent::LocalLeave),
                request,
                value,
            } => {
                if *request != 0 {
                    return Verdict::AppRefused;
                }
                use exact_plan::EventKind;
                let event = match kind {
                    exact_scene::NativeEvent::LocalEnter => EventKind::Dragenter,
                    exact_scene::NativeEvent::LocalOver => EventKind::Dragover,
                    exact_scene::NativeEvent::LocalLeave => EventKind::Dragleave,
                    _ => EventKind::Drop,
                };
                let session = self.session.as_ref().expect("mounted target");
                let delivery = |event| {
                    let id = if event == EventKind::Dragleave {
                        session.shown_target(&self.view.numbers, target.node, target.generation)?
                    } else {
                        self.live_native_slot(*target, true)?
                    };
                    session.handler(id, event)?;
                    let reader = session.reader();
                    let row = reader.get(id)?;
                    let payload = crate::native::local_drop(&row.properties, value, event)?;
                    Some((id, event, payload))
                };
                // A queued edit can disable the target or add the same member.
                // Only a receiver with an open preview still needs its leave.
                let Some((id, event, payload)) = delivery(event).or_else(|| {
                    if *kind == exact_scene::NativeEvent::LocalDropPreviewed {
                        delivery(EventKind::Dragleave)
                    } else {
                        None
                    }
                }) else {
                    return Verdict::Dropped;
                };
                self.deliver_action(id, event, Some(payload), writes)
            }
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind:
                    kind @ (exact_scene::NativeEvent::DragStart | exact_scene::NativeEvent::DragEnd),
                request,
                value,
            } => {
                if *request != 0 || !value.is_empty() {
                    return Verdict::AppRefused;
                }
                let (slot, event) = if *kind == exact_scene::NativeEvent::DragStart {
                    (
                        self.live_native_slot(*target, true),
                        exact_plan::EventKind::Dragstart,
                    )
                } else {
                    (
                        session.shown_target(&self.view.numbers, target.node, target.generation),
                        exact_plan::EventKind::Dragend,
                    )
                };
                let Some(id) = slot else {
                    return Verdict::Dropped;
                };
                if self.session.as_ref().unwrap().handler(id, event).is_none() {
                    return Verdict::Dropped;
                }
                self.deliver_action(id, event, None, writes)
            }
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind: exact_scene::NativeEvent::Contextmenu,
                ..
            } => {
                let Some(id) = self.live_native_slot(*target, true) else {
                    return Verdict::Dropped;
                };
                let session = self.session.as_ref().expect("displayed document");
                let event = exact_plan::EventKind::Contextmenu;
                if session.handler(id, event).is_none() {
                    return Verdict::Accepted;
                }
                self.deliver_action(id, event, None, writes)
            }
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind:
                    kind @ (exact_scene::NativeEvent::Load
                    | exact_scene::NativeEvent::ImageError
                    | exact_scene::NativeEvent::Message
                    | exact_scene::NativeEvent::Submit),
                value,
                ..
            } => {
                let Some(id) = self.live_native_slot(*target, true) else {
                    return Verdict::Dropped;
                };
                let event_kind = match *kind {
                    exact_scene::NativeEvent::Load => exact_plan::EventKind::Load,
                    exact_scene::NativeEvent::ImageError => exact_plan::EventKind::Error,
                    exact_scene::NativeEvent::Message => exact_plan::EventKind::Message,
                    exact_scene::NativeEvent::Submit => exact_plan::EventKind::Submit,
                    _ => unreachable!(),
                };
                // Field Return goes through submit_field. A native view
                // supplies its own Submit. Only images can signal an image error.
                let session = self.session.as_ref().expect("displayed document");
                let site = self.view.sites.site(session.core(), id);
                if *kind == exact_scene::NativeEvent::ImageError
                    && !site.is_some_and(|(_, n)| {
                        n.node_type == exact_core_plan::vocab::NodeType::Image as u8
                    })
                {
                    return Verdict::Dropped;
                }
                let node = site.map(|(kind, _)| kind);
                if node == Some(Kind::Field)
                    || (*kind == exact_scene::NativeEvent::Submit && node != Some(Kind::NativeView))
                {
                    return Verdict::Dropped;
                }
                if session.handler(id, event_kind).is_none() {
                    return Verdict::Accepted;
                }
                let payload = match event_kind {
                    exact_plan::EventKind::Message => Some(Value::str(value)),
                    exact_plan::EventKind::Error => Some(Value::str("error")),
                    _ => None,
                };
                self.deliver_action(id, event_kind, payload, writes)
            }
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind: exact_scene::NativeEvent::FieldSelection,
                request,
                value,
            } => self.dispatch_field_selection(*target, *request, value, writes),
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind: exact_scene::NativeEvent::IntrinsicSize,
                request,
                value,
            } => self.dispatch_native_size(*target, *request, value),
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind: exact_scene::NativeEvent::Refresh,
                request,
                value,
            } => self.dispatch_native_refresh(*target, *request, value, writes),
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind:
                    kind @ (exact_scene::NativeEvent::ControlInput
                    | exact_scene::NativeEvent::ControlChange),
                value,
                ..
            } => {
                let Some(id) = self.live_native_slot(*target, true) else {
                    return Verdict::Dropped;
                };
                let event_kind = if *kind == exact_scene::NativeEvent::ControlInput {
                    exact_plan::EventKind::Input
                } else {
                    exact_plan::EventKind::Change
                };
                if self
                    .session
                    .as_ref()
                    .and_then(|session| session.handler(id, event_kind))
                    .is_none()
                {
                    return Verdict::Accepted;
                }
                let Some((payload, input_record)) = self.control_value(id, value) else {
                    return Verdict::CommitRefused;
                };
                self.deliver_control_event(id, event_kind, payload, input_record, writes)
            }
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind:
                    kind @ (exact_scene::NativeEvent::SwipeRight
                    | exact_scene::NativeEvent::SwipeLeft
                    | exact_scene::NativeEvent::PointerDown
                    | exact_scene::NativeEvent::PointerMove
                    | exact_scene::NativeEvent::PointerUp
                    | exact_scene::NativeEvent::DetentRelease
                    | exact_scene::NativeEvent::HeightRelease
                    | exact_scene::NativeEvent::TransformRelease
                    | exact_scene::NativeEvent::TransformGeometry
                    | exact_scene::NativeEvent::DoubleTap
                    | exact_scene::NativeEvent::LongPress
                    | exact_scene::NativeEvent::Pan
                    | exact_scene::NativeEvent::PanCancel
                    | exact_scene::NativeEvent::PanRelease),
                value,
                ..
            } => {
                let Some((event_kind, args)) =
                    gesture_commit::parse_core_gesture_commit(*kind, value)
                else {
                    return Verdict::AppRefused;
                };
                let Some(id) = self.live_native_slot(*target, true) else {
                    return Verdict::Dropped;
                };
                let session = self.session.as_ref().expect("displayed document");
                if session.handler(id, event_kind).is_none()
                    || (*kind == exact_scene::NativeEvent::HeightRelease
                        && !gesture_commit::height_release_allowed(session, id))
                {
                    return Verdict::Dropped;
                }
                self.deliver_action_args(id, event_kind, &args, writes)
            }
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind: exact_scene::NativeEvent::Key,
                value,
                ..
            } => {
                if !self.view.key_receiver_installed {
                    return Verdict::AppRefused;
                }
                let Some(id) = self.live_native_slot(*target, true) else {
                    return Verdict::Dropped;
                };
                let Some(event) = crate::carried::parse_keyboard_event(value) else {
                    return Verdict::AppRefused;
                };
                value.clear();
                #[cfg(exact_host_appkit)]
                if self.view.sites.key_capture || !self.view.sites.bubbling_keys.is_empty() {
                    return self.dispatch_routed_key(*target, id, event, writes);
                }
                self.deliver_key(id, exact_plan::EventKind::Key, event, writes)
            }
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind:
                    kind @ (exact_scene::NativeEvent::HoverEnter | exact_scene::NativeEvent::HoverLeave),
                ..
            } => {
                if !self.view.sites.hover {
                    return Verdict::AppRefused;
                }
                let Some(id) = self.live_native_slot(*target, true) else {
                    return Verdict::Dropped;
                };
                if self
                    .session
                    .as_ref()
                    .and_then(|s| s.handler(id, exact_plan::EventKind::Hover))
                    .is_none()
                {
                    return Verdict::Dropped;
                }
                let entered = *kind == exact_scene::NativeEvent::HoverEnter;
                self.deliver_action(
                    id,
                    exact_plan::EventKind::Hover,
                    Some(Value::Bool(entered)),
                    writes,
                )
            }
            #[cfg(exact_native)]
            Event::Native {
                target,
                kind: exact_scene::NativeEvent::ReorderDrop,
                value,
                ..
            } => self.dispatch_native_reorder_drop(*target, value, writes),
            #[cfg(exact_native)]
            #[allow(unreachable_patterns)]
            Event::Native { .. } => Verdict::Dropped,
            #[cfg(exact_native)]
            Event::Submit { target } => self.submit_field(*target, writes),
        }
    }

    pub(super) fn sample_turn_clock(&mut self) -> Option<f64> {
        #[cfg(not(exact_core_no_std))]
        if let Some(sample) = self.timing.arm.turn_sample {
            return Some(sample);
        }
        self.timing.clock.as_mut().map(|clock| clock())
    }

    #[cfg(any(exact_native, not(exact_core_product), exact_date_input))]
    fn deliver_control_event(
        &mut self,
        id: exact_core::SlotId,
        kind: exact_plan::EventKind,
        payload: Value,
        input_record: Value,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        #[cfg(not(exact_core_no_std))]
        self.sync_geometry_frames();
        let sample = self.sample_turn_clock();
        let session = self.session.as_mut().expect("mounted target");
        let changed = match session.dispatch_control_event(id, kind, payload, input_record, sample)
        {
            Ok(changed) => changed,
            Err(error) => {
                self.log.refused.push((
                    self.log.forgotten + self.log.turns.len() as u64,
                    refusal::Reason::Action(ActionRefusal::new(
                        session.handler(id, kind),
                        error,
                        false,
                    )),
                ));
                return Verdict::CommitRefused;
            }
        };
        let mut did_route_change = false;
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        let start_write = writes.len();
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        let mut write_pcs = Vec::with_capacity(changed.len());
        for slot in changed {
            #[cfg(all(
                feature = "development",
                not(exact_core_no_std),
                not(exact_core_product)
            ))]
            write_pcs.push(session.last_write_pc(slot));
            writes.push(journal::write(
                &self.plan,
                slot,
                session.slot(slot).unwrap(),
            ));
            if Some(slot) == self.plan.router {
                routing::reproject::<DATA, ROUTES, SELECT>(
                    &self.plan,
                    session,
                    self.window.split_geometry(),
                    &mut self.url,
                    &mut self.view.entries,
                    &self.view.covered,
                );
                self.view.status.changed(true);
                did_route_change = true;
            }
        }
        let (did_reset, opened_windows) =
            Self::collect_window_commit(session, self.window.webpage_origin.as_deref());
        let surface_messages = Self::collect_surface_messages(session);
        self.view.status.changed(false);
        #[cfg(not(exact_core_no_std))]
        self.collect_host_commands(Some(id));
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        self.attach_write_sources(&mut writes[start_write..], &write_pcs);
        self.apply_window_commit(did_route_change, did_reset, opened_windows);
        self.window.surface_messages.extend(surface_messages);
        Verdict::Accepted
    }

    #[cfg(exact_native)]
    pub(super) fn deliver_key(
        &mut self,
        id: exact_core::SlotId,
        kind: exact_plan::EventKind,
        (key, record): (String, Value),
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let Some(handler) = self.session.as_ref().and_then(|s| s.handler_row(id, kind)) else {
            return Verdict::Dropped;
        };
        let mut params = self
            .plan
            .action(handler.action)
            .params
            .iter()
            .skip(handler.args.len as usize);
        let mut record_arg = || {
            params.next().is_some_and(|p| {
                self.plan.type_(self.plan.param(p).ty).kind == exact_plan::TypeKind::Record
            })
        };
        if record_arg() {
            self.deliver_action(id, kind, Some(record), writes)
        } else if record_arg() {
            self.deliver_action_args(id, kind, &[Value::str(&key), record], writes)
        } else {
            self.deliver_action(id, kind, Some(Value::str(&key)), writes)
        }
    }

    fn deliver_action_args(
        &mut self,
        id: exact_core::SlotId,
        kind: exact_plan::EventKind,
        extra_args: &[Value],
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let sample = self.sample_turn_clock();
        let session = self.session.as_mut().expect("mounted target");
        let changed = match session.dispatch_at_args(id, kind, extra_args, sample) {
            Ok(changed) => changed,
            Err(error) => {
                self.log.refused.push((
                    self.log.forgotten + self.log.turns.len() as u64,
                    refusal::Reason::Action(ActionRefusal::new(
                        session.handler(id, kind),
                        error,
                        false,
                    )),
                ));
                return Verdict::CommitRefused;
            }
        };
        let mut did_route_change = false;
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        let start_write = writes.len();
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        let mut write_pcs = Vec::with_capacity(changed.len());
        for slot in changed {
            #[cfg(all(
                feature = "development",
                not(exact_core_no_std),
                not(exact_core_product)
            ))]
            write_pcs.push(session.last_write_pc(slot));
            writes.push(journal::write(
                &self.plan,
                slot,
                session.slot(slot).unwrap(),
            ));
            if Some(slot) == self.plan.router {
                routing::reproject::<DATA, ROUTES, SELECT>(
                    &self.plan,
                    session,
                    self.window.split_geometry(),
                    &mut self.url,
                    &mut self.view.entries,
                    &self.view.covered,
                );
                self.view.status.changed(true);
                did_route_change = true;
            }
        }
        let (did_reset, opened_windows) =
            Self::collect_window_commit(session, self.window.webpage_origin.as_deref());
        let surface_messages = Self::collect_surface_messages(session);
        self.view.status.changed(false);
        #[cfg(not(exact_core_no_std))]
        self.collect_host_commands(Some(id));
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        self.attach_write_sources(&mut writes[start_write..], &write_pcs);
        self.apply_window_commit(did_route_change, did_reset, opened_windows);
        self.window.surface_messages.extend(surface_messages);
        Verdict::Accepted
    }

    #[cfg(exact_native)]
    fn dispatch_native_dialog(
        &mut self,
        target: Target,
        kind: exact_scene::NativeEvent,
        request: u64,
        value: &str,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let Some(id) = self.live_native_slot(target, kind == exact_scene::NativeEvent::Activate)
        else {
            return Verdict::Dropped;
        };
        let (verdict, allowed) = match kind {
            exact_scene::NativeEvent::Activate => {
                let mouse = if cfg!(exact_host_appkit) && !value.is_empty() {
                    let Some(record) = gesture_commit::mouse(value) else {
                        return Verdict::AppRefused;
                    };
                    Some(record)
                } else {
                    None
                };
                let event = exact_plan::EventKind::Press;
                let has = self
                    .session
                    .as_ref()
                    .expect("displayed document")
                    .handler(id, event)
                    .is_some();
                let verdict = if has {
                    self.deliver_action(id, event, mouse, writes)
                } else {
                    Verdict::Accepted
                };
                (verdict, false)
            }
            exact_scene::NativeEvent::Close => {
                let event = exact_plan::EventKind::Close;
                let has = self
                    .session
                    .as_ref()
                    .expect("displayed document")
                    .handler(id, event)
                    .is_some();
                let verdict = if has {
                    self.deliver_action(id, event, None, writes)
                } else {
                    Verdict::Accepted
                };
                (verdict, false)
            }
            exact_scene::NativeEvent::RequestClose => {
                let session = self.session.as_mut().expect("displayed document");
                let event = exact_plan::EventKind::Cancel;
                let has = session.handler(id, event).is_some();
                let mut prior_commands = session.drain_commands();
                #[cfg(not(exact_core_no_std))]
                let dialog_cmds_before = self.pending_dialog_command_count();
                let verdict = if has {
                    self.deliver_action(id, event, None, writes)
                } else {
                    Verdict::Accepted
                };
                #[cfg(not(exact_core_no_std))]
                let dialog_cmds_added = self.pending_dialog_command_count() > dialog_cmds_before;
                #[cfg(exact_core_no_std)]
                let dialog_cmds_added = false;
                let session = self.session.as_mut().expect("displayed document");
                let mut allowed = !dialog_cmds_added;
                for command in session.drain_commands() {
                    if command.0 == "haptic" {
                        prior_commands.push(command);
                    } else {
                        allowed = false;
                    }
                }
                if !prior_commands.is_empty() {
                    session.restore_commands(prior_commands);
                }
                (verdict, allowed)
            }
            _ => return Verdict::Dropped,
        };
        if verdict == Verdict::Accepted {
            self.view.native_decision = exact_scene::NativeDecision::new(
                request,
                target.node,
                target.generation,
                u32::from(allowed),
            );
        }
        verdict
    }

    pub(super) fn deliver_action(
        &mut self,
        id: exact_core::SlotId,
        kind: exact_plan::EventKind,
        payload: Option<Value>,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        #[cfg(not(exact_core_no_std))]
        self.sync_geometry_frames();
        let sample = self.sample_turn_clock();
        let session = self.session.as_mut().expect("mounted target");
        let changed = match session.dispatch_at(id, kind, payload, sample) {
            Ok(changed) => changed,
            Err(error) => {
                self.log.refused.push((
                    self.log.forgotten + self.log.turns.len() as u64,
                    refusal::Reason::Action(ActionRefusal::new(
                        session.handler(id, kind),
                        error,
                        false,
                    )),
                ));
                return Verdict::CommitRefused;
            }
        };
        let mut did_route_change = false;
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        let start_write = writes.len();
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        let mut write_pcs = Vec::with_capacity(changed.len());
        for slot in changed {
            #[cfg(all(
                feature = "development",
                not(exact_core_no_std),
                not(exact_core_product)
            ))]
            write_pcs.push(session.last_write_pc(slot));
            writes.push(journal::write(
                &self.plan,
                slot,
                session.slot(slot).unwrap(),
            ));
            if Some(slot) == self.plan.router {
                routing::reproject::<DATA, ROUTES, SELECT>(
                    &self.plan,
                    session,
                    self.window.split_geometry(),
                    &mut self.url,
                    &mut self.view.entries,
                    &self.view.covered,
                );
                self.view.status.changed(true);
                did_route_change = true;
            }
        }
        let (did_reset, opened_windows) =
            Self::collect_window_commit(session, self.window.webpage_origin.as_deref());
        let surface_messages = Self::collect_surface_messages(session);
        self.view.status.changed(false);
        #[cfg(not(exact_core_no_std))]
        self.collect_host_commands(Some(id));
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        self.attach_write_sources(&mut writes[start_write..], &write_pcs);
        self.apply_window_commit(did_route_change, did_reset, opened_windows);
        self.window.surface_messages.extend(surface_messages);
        Verdict::Accepted
    }

    /// Emit the link's window intent before committing a local route (LLP 1212.002 D3).
    pub(super) fn open_link_target(&mut self, url: &str, link_target: &str) -> Option<Verdict> {
        let named = cfg!(exact_host_appkit)
            && exact_core_plan::native_tables::appkit_window_name(link_target)
            && url.starts_with('/')
            && !url.starts_with("//");
        if !named
            && !link_target.eq_ignore_ascii_case("_blank")
            && !link_target.starts_with("_exact_")
        {
            return None;
        }
        let session = self.session.as_ref()?;
        let reuse_override = match link_target {
            "_exact_reuse" => Some(true),
            "_exact_auto" => None,
            _ => Some(false),
        };
        let resolved = if named {
            Some((Some(format!("exact:window:{link_target}")), true))
        } else if link_target.starts_with("_exact_") {
            session.route().and_then(|(routes, _)| {
                routes
                    .entity_key(url, reuse_override, self.window.webpage_origin.as_deref())
                    .ok()
                    .map(|key| {
                        let reuse = reuse_override.unwrap_or_else(|| key.is_some());
                        (key, reuse)
                    })
            })
        } else {
            Some((None, false))
        };
        if let Some((target_id, reuse)) = resolved {
            #[cfg(not(exact_core_no_std))]
            let issued_epoch = self.window.seen_auth_epoch;
            #[cfg(exact_core_no_std)]
            let issued_epoch = 0u64;
            self.window.intents.push(WindowIntent::Open {
                url: url.to_owned(),
                target_id,
                reuse,
                issued_epoch,
            });
            Some(Verdict::Accepted)
        } else {
            Some(Verdict::AppRefused)
        }
    }

    /// Current shared app-level scheme preference (`0 = system`, `1 = light`, `2 = dark`).
    #[cfg(not(exact_core_no_std))]
    pub fn app_scheme(&self) -> u8 {
        if let Some(app) = self.window.app.as_ref() {
            app.app_scheme()
        } else {
            self.window.local_app_scheme
        }
    }

    /// Drain resolved host commands on command-only turns (when `take_revision` returned `None`)
    /// or after revision acknowledgement (`LLP 1258.001` D3).
    #[cfg(not(exact_core_no_std))]
    pub fn take_host_commands(&mut self) -> Vec<HostCommand> {
        if const { SELECT & exact_core_plan::HOST_COMMANDS == 0 } {
            return Vec::new();
        }
        // A blocked take also returns None. Keep later commands for the next projection.
        if self.view.status.in_flight() {
            return Vec::new();
        }
        self.resolve_host_commands();
        core::mem::take(&mut self.window.resolved_host_commands)
    }

    /// Drain host commands bound to an acknowledged revision (in exact post-apply order).
    #[cfg(not(exact_core_no_std))]
    pub fn take_acknowledged_host_commands(
        &mut self,
        shown: exact_scene::Acknowledgement,
    ) -> Vec<HostCommand> {
        if const { SELECT & exact_core_plan::HOST_COMMANDS == 0 } {
            return Vec::new();
        }
        let mut out = match self.window.in_flight_host_commands.take() {
            Some((ack, cmds)) if ack == shown => cmds,
            Some(other) => {
                self.window.in_flight_host_commands = Some(other);
                Vec::new()
            }
            None => Vec::new(),
        };
        if !self.window.resolved_host_commands.is_empty() {
            out.append(&mut self.window.resolved_host_commands);
        }
        out
    }

    /// Collect and deliver any host commands on action turns.
    pub(super) fn collect_window_commit(
        session: &mut exact_core_plan::Session<DATA, SELECT>,
        webpage_origin: Option<&str>,
    ) -> (bool, Vec<(String, Option<String>, bool)>) {
        if const { SELECT & exact_core_plan::WINDOWS != 0 && !Self::HOST_REVEALS } {
            for (_, args) in
                session.drain_command_overloads(|name, n| name == "scrollIntoView" && n == 7)
            {
                if let [id, key, _, _, _, _, _] = args.as_slice() {
                    let Some(list_id) = id.as_str() else { continue };
                    let _ = session.seek_window_by_id(list_id, key);
                }
            }
        }
        let did_reset = session.take_did_reset();
        let commands = session.drain_named_commands("openWindow");
        let mut opened_windows = Vec::new();
        for args in commands {
            if let Some(url) = args.first().and_then(Value::as_str) {
                let reuse_override = match args.get(1) {
                    Some(Value::Bool(b)) => Some(*b),
                    _ => None,
                };
                let (target_id, reuse) = session
                    .route()
                    .map(|(routes, _)| {
                        let key = routes
                            .entity_key(url, reuse_override, webpage_origin)
                            .ok()
                            .flatten();
                        let reuse = reuse_override.unwrap_or_else(|| key.is_some());
                        (key, reuse)
                    })
                    .unwrap_or((None, reuse_override.unwrap_or(false)));
                opened_windows.push((url.to_owned(), target_id, reuse));
            }
        }
        (did_reset, opened_windows)
    }

    pub(super) fn collect_surface_messages(
        session: &mut exact_core_plan::Session<DATA, SELECT>,
    ) -> Vec<crate::SurfaceMessage> {
        let mut out = Vec::new();
        for args in session.drain_named_commands("postMessage") {
            if let (Some(text), Some(target)) = (
                args.first().and_then(Value::as_str),
                args.get(1).and_then(Value::as_str),
            ) {
                out.push(crate::SurfaceMessage {
                    target: target.to_owned(),
                    text: text.to_owned(),
                });
            }
        }
        out
    }

    pub(super) fn apply_window_commit(
        &mut self,
        did_route_change: bool,
        did_reset: bool,
        opened_windows: Vec<(String, Option<String>, bool)>,
    ) {
        if did_route_change {
            self.sync_window_target();
        }
        if did_reset && !self.plan.route_guards.is_empty() {
            self.broadcast_auth_fence_if_attached();
        }
        #[cfg(not(exact_core_no_std))]
        let issued_epoch = self.window.seen_auth_epoch;
        #[cfg(exact_core_no_std)]
        let issued_epoch = 0u64;
        for (url, target_id, reuse) in opened_windows {
            self.window.intents.push(WindowIntent::Open {
                url,
                target_id,
                reuse,
                issued_epoch,
            });
        }
        #[cfg(all(exact_native, not(exact_core_no_std)))]
        self.collect_dialog_commands();
    }

    /// Read the retained host offset after a refused scroll without sending another input.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn probe_window_position(&self, node: u32) -> Option<ScrollPosition> {
        let session = self.session.as_ref()?;
        let id = self.view.numbers.resolve(&session.reader(), node)?;
        let (offset, maximum) = session.observed_window_position(id)?;
        Some(ScrollPosition { offset, maximum })
    }

    /// Safe scroll-offset interval over which active drag/deceleration frames
    /// need not wake the engine.
    pub fn scroll_quiet_interval(&self, node: u32) -> Option<(f64, f64)> {
        let session = self.session.as_ref()?;
        let id = self.view.numbers.resolve(&session.reader(), node)?;
        if !matches!(
            self.view.sites.site(session.core(), id),
            Some((Kind::Scroll, _))
        ) {
            return None;
        }
        if session.handler(id, exact_plan::EventKind::Scroll).is_some() {
            return None;
        }
        if const { SELECT & exact_core_plan::WINDOWS != 0 } {
            if session.window_position(id).is_some() {
                return session.window_quiet_interval(id);
            }
        }
        Some((f64::NEG_INFINITY, f64::INFINITY))
    }

    /// Live views renewed in place by row rebinding since the previous read.
    /// The incremental core retires and creates row slots rather than rebinding in place.
    pub fn take_renewed_views(&mut self) -> Vec<u32> {
        Vec::new()
    }

    #[cfg(exact_native)]
    pub fn install_field_policy(&mut self) {
        self.view.sites.field_policy = true;
    }

    #[cfg(exact_native)]
    pub fn install_field_submit(&mut self) {
        self.view.sites.submit = true;
    }

    #[cfg(exact_native)]
    pub fn install_key_receiver(&mut self) {
        self.view.key_receiver_installed = true;
    }

    #[cfg(exact_native)]
    pub fn install_hover_receiver(&mut self) {
        self.view.sites.hover = true;
    }

    #[cfg(exact_native)]
    pub fn install_gesture_receiver(&mut self) {}

    #[cfg(exact_native)]
    pub fn key_payload_bound(
        &self,
    ) -> Option<fn(exact_scene::NativeEvent, usize) -> Result<(), &'static str>> {
        Some(check_key_bytes)
    }

    #[cfg(exact_native)]
    pub fn native_decision(&self) -> exact_scene::NativeDecision {
        self.view.native_decision
    }

    #[cfg(exact_native)]
    pub fn live_alert_target(&self, target: Target) -> bool {
        self.view
            .scene
            .snapshot()
            .item(target.node)
            .is_some_and(|item| item.node.generation == target.generation)
    }

    /// Update or clear a replaced image node's host-reported natural size in points.
    pub fn set_image_intrinsic(&mut self, node: u32, size: Option<(f32, f32)>) -> Verdict {
        let Some(session) = &mut self.session else {
            return Verdict::Ended;
        };
        let Some(id) = self.view.numbers.resolve(&session.reader(), node) else {
            return Verdict::Dropped;
        };
        let is_image = self
            .view
            .sites
            .site(session.core(), id)
            .is_some_and(|(_, site)| {
                site.node_type == exact_core_plan::vocab::NodeType::Image as u8
            });
        if !is_image {
            return Verdict::AppRefused;
        }
        if let Some((w, h)) = size {
            if !(w.is_finite() && h.is_finite() && w > 0. && h > 0.) {
                return Verdict::AppRefused;
            }
        }
        if session.set_intrinsic_size(id, size).is_err() {
            return Verdict::AppRefused;
        }
        #[cfg(not(exact_core_no_std))]
        {
            match size {
                Some(dim) => {
                    self.host
                        .image_intrinsics
                        .insert(node, (id.generation, dim));
                }
                None => {
                    self.host.image_intrinsics.remove(&node);
                }
            }
        }
        self.view.status.changed(false);
        Verdict::Accepted
    }
}

fn secure(control: Option<&str>) -> bool {
    control.is_some_and(|c| c.eq_ignore_ascii_case("password"))
}

#[path = "input_scroll.rs"]
pub(crate) mod input_scroll;

#[cfg(exact_native)]
#[path = "gesture_commit.rs"]
mod gesture_commit;

#[cfg(any(
    exact_native,
    not(exact_core_product),
    exact_date_input,
    all(feature = "form-controls", not(exact_core_no_std))
))]
pub(super) mod controls;

#[cfg(all(not(exact_core_no_std), any(exact_native, not(exact_core_product))))]
mod back_guard;
