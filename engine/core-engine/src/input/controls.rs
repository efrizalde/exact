#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_core::{scene_delta::Properties, SlotId};
#[cfg(all(
    not(exact_core_product),
    any(not(exact_native), feature = "development")
))]
pub(crate) use exact_core_plan::input_record;
use exact_core_plan::vocab::PropId;
use exact_engine_api::{Verdict, Write};
use exact_plan::{EventKind, Value};
use exact_scene::Kind;

#[cfg(any(exact_native, all(feature = "form-controls", not(exact_core_no_std))))]
pub(crate) fn payload(
    node_kind: Option<Kind>,
    value: &str,
    properties: impl FnOnce() -> Option<Properties>,
) -> Option<(Value, String)> {
    Some(match node_kind {
        Some(Kind::Checkbox | Kind::Switch) => {
            let b = matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "on"
            );
            (Value::Bool(b), b.to_string())
        }
        #[cfg(any(
            not(exact_core_product),
            exact_file_input,
            all(feature = "form-controls", not(exact_core_no_std))
        ))]
        Some(Kind::File) => {
            let multiple =
                properties().is_some_and(|props| props.flag(PropId::Multiple as u16) == Some(true));
            let files = picked_files(value, multiple)?;
            (files, String::new())
        }
        Some(Kind::Range) => {
            let parsed = value.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
            let sanitized = properties()
                .map(|row| {
                    let (min, max, step) = crate::carried::range_bounds_from_props(&row);
                    crate::carried::sanitize_range_value(min, max, step, parsed)
                })
                .unwrap_or(parsed);
            (Value::Number(sanitized), format!("{sanitized}"))
        }
        _ => (Value::str(value), value.to_owned()),
    })
}

// Import URLs stay on the device. Each selected file contributes four UTF-8
// fields. A filename can include newlines but never a NUL. Picked fields
// follow contract/types/src/selection.rs, including absent media metrics.
#[cfg(any(
    all(
        not(exact_core_product),
        any(test, exact_native, feature = "development")
    ),
    exact_file_input,
    feature = "form-controls"
))]
fn picked_files(wire: &str, multiple: bool) -> Option<exact_plan::Value> {
    let mut fields = wire.split('\0');
    let mut files = Vec::new();
    while let Some(path) = fields.next() {
        let name = fields.next()?;
        let mime = fields.next()?;
        let size = fields.next()?.parse::<u64>().ok()?;
        let relative = path.strip_prefix("app:/tmp/picked/")?;
        if relative
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
            || name.is_empty()
            || name.contains('/')
            || mime.is_empty()
            || size > (1 << 53) - 1
            || (!multiple && !files.is_empty())
        {
            return None;
        }
        files.push(Value::record(vec![
            Value::str(path),
            Value::str(name),
            Value::str(mime),
            Value::Number(size as f64),
            Value::Option(None),
            Value::Option(None),
            Value::Option(None),
        ]));
    }
    Some(Value::list(files))
}

#[cfg(any(not(exact_core_product), exact_date_input))]
fn valid_date_or_time(kind: Kind, text: &str, properties: Option<&Properties>) -> bool {
    use exact_core::scene_delta::columns::Value as ColumnValue;
    let carried = properties.and_then(|p| p.carried());
    accepts_time(kind, text, |id| {
        let ColumnValue::Str(s) = carried.as_ref()?.get(id as u16)? else {
            return None;
        };
        s.with_str(|value| time_units(kind, value))
    })
}

#[cfg(any(
    not(exact_core_product),
    exact_date_input,
    all(feature = "form-controls", not(exact_core_no_std))
))]
pub(crate) fn time_units(kind: Kind, value: &str) -> Option<i64> {
    match kind {
        Kind::Date => exact_stdlib::time::iso_day(value),
        Kind::Time => exact_core_plan::clock_minutes(value).map(i64::from),
        _ => None,
    }
}

#[cfg(any(
    not(exact_core_product),
    exact_date_input,
    all(feature = "form-controls", not(exact_core_no_std))
))]
pub(crate) fn accepts_time(kind: Kind, text: &str, bound: impl Fn(PropId) -> Option<i64>) -> bool {
    use PropId::{Max, Min};
    if text.is_empty() {
        return true;
    }
    let Some(value) = time_units(kind, text) else {
        return false;
    };
    match (bound(Min), bound(Max)) {
        // Only a wall time can wrap through midnight.
        (Some(lo), Some(hi)) if lo > hi => value >= lo || kind == Kind::Time && value <= hi,
        (min, max) => min.is_none_or(|lo| value >= lo) && max.is_none_or(|hi| value <= hi),
    }
}

#[cfg(any(exact_native, not(exact_core_product), exact_date_input))]
impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    crate::CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: crate::DataPath,
{
    pub(crate) fn deliver_control_event(
        &mut self,
        id: SlotId,
        kind: EventKind,
        payload: Value,
        input_record: Value,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let sample = self.prepare_input();
        let session = self.session.as_mut().expect("mounted target");
        let result = session.dispatch_control_event(id, kind, payload, input_record, sample);
        self.finish_input(id, kind, result, writes)
    }

    #[cfg(any(not(exact_core_product), exact_date_input))]
    fn control_events(&self, id: SlotId, commit: bool) -> (bool, bool) {
        use EventKind::{Change, Input};
        let session = self.session.as_ref().expect("mounted target");
        let listens = |kind| session.handler(id, kind).is_some();
        (listens(Input), commit && listens(Change))
    }

    /// Deliver `input` then `change` in one turn, preserving an accepted `input` commit if a
    /// trailing `change` refuses (so checkpoint reopen stays aligned with committed writes).
    #[cfg(any(not(exact_core_product), exact_date_input))]
    fn deliver_input_then_change(
        &mut self,
        id: SlotId,
        events: (bool, bool),
        still_valid: impl FnOnce(&Self, &Properties) -> bool,
        payload: Value,
        record: Value,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        use EventKind::{Change, Input};
        let (has_input, has_change) = events;
        if !has_input && has_change {
            return self.deliver_control_event(id, Change, payload, record, writes);
        }
        #[cfg(all(
            feature = "form-controls",
            not(any(exact_core_no_std, exact_native, exact_core_product))
        ))]
        let modal = self
            .session
            .as_ref()
            .and_then(|s| s.open_modals()?.last())
            .cloned();
        let verdict =
            self.deliver_control_event(id, Input, payload.clone(), record.clone(), writes);
        if verdict != Verdict::Accepted || !has_change {
            return verdict;
        }
        let still_live = self.session.as_ref().is_some_and(|session| {
            let reader = session.reader();
            let Some(row) = reader.get(id) else {
                return false;
            };
            #[cfg(all(
                feature = "form-controls",
                not(any(exact_core_no_std, exact_native, exact_core_product))
            ))]
            if self.view.status.routed()
                || modal.as_ref() != session.open_modals().and_then(|m| m.last())
            {
                return false;
            }
            !self.view.slot_inert(&reader, id)
                && !self.view.slot_disabled(&reader, id)
                && still_valid(self, &row.properties)
                && session.handler(id, Change).is_some()
        });
        if still_live {
            let refused_before = self.log.refused.len();
            if self.deliver_control_event(id, Change, payload, record, writes) != Verdict::Accepted
            {
                self.log.refused.truncate(refused_before);
            }
        }
        Verdict::Accepted
    }

    #[cfg(not(any(exact_core_no_std, exact_native, exact_core_product)))]
    pub(super) fn dispatch_field(
        &mut self,
        node: u32,
        action: &exact_engine_api::FieldAction,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let session = self.session.as_ref().expect("mounted target");
        let reader = session.reader();
        let Some(id) = reader.resolve(node) else {
            return Verdict::Dropped;
        };
        if self.view.slot_inert(&reader, id) || self.view.slot_disabled(&reader, id) {
            return Verdict::Dropped;
        }
        drop(reader);
        use exact_engine_api::FieldAction::*;
        match action {
            Focus | Change(_) | Blur | Submit => {}
            #[cfg(feature = "form-controls")]
            Hover(entered) => {
                let kind = exact_plan::EventKind::Hover;
                if session.handler(id, kind).is_none()
                    || session
                        .core()
                        .computed_style(id)
                        .is_none_or(|style| style.interactive() == Some(false))
                {
                    return Verdict::Dropped;
                }
                return self.deliver_action(id, kind, Some(Value::Bool(*entered)), writes);
            }
            #[cfg(feature = "form-controls")]
            Dialog(input) => {
                return self.dispatch_dialog(id, input, writes, |e| e.view.status.routed())
            }
            #[cfg(feature = "form-controls")]
            _ => return self.dispatch_shown_control(node, id, action, writes),
            #[cfg(not(feature = "form-controls"))]
            _ => return Verdict::AppRefused,
        }
        let Some((Kind::Field, _)) = self.view.sites.site(session.core(), id) else {
            return Verdict::Dropped;
        };
        if matches!(action, Focus | Blur) {
            return self.dispatch_focus(id, matches!(action, Focus), writes, Verdict::Dropped);
        }
        let kind = super::field_kind(action);
        if session.handler(id, kind).is_none() {
            return Verdict::Dropped;
        }
        let value = match action {
            Change(text) => Some(Value::str(text)),
            _ => None,
        };
        self.deliver_action(id, kind, value, writes)
    }

    #[cfg(all(
        any(
            feature = "development",
            all(feature = "form-controls", not(exact_native))
        ),
        not(any(exact_core_no_std, exact_core_product))
    ))]
    pub(crate) fn dispatch_dialog(
        &mut self,
        invoker: SlotId,
        input: &exact_engine_api::DialogInput,
        writes: &mut Vec<Write>,
        stale: impl Fn(&Self) -> bool,
    ) -> Verdict {
        use exact_core::scene_delta::StringProperty::{Id, SemanticTag};
        use EventKind::{Cancel, Close, Press};
        use Verdict::{Accepted, Dropped};
        let command = input.command.as_deref().unwrap_or("request-close");
        let show = command == "show-modal";
        if !show
            && (input.top.as_ref() != Some(&input.name)
                || !matches!(command, "request-close" | "close"))
        {
            return Dropped;
        }
        // The button and its target can be replaced independently. A command can
        // also reopen the same dialog without changing its node or revision.
        let current = |engine: &Self| {
            let s = engine.session.as_ref()?;
            let dialog = s.shown_target(&engine.view.numbers, input.dialog, input.generation)?;
            let reader = s.reader();
            let props = reader.get(dialog)?.properties;
            if stale(engine)
                || s.open_modals()?.last() != input.top.as_ref()
                || s.commands()
                    .iter()
                    .any(|(k, _)| matches!(k.as_str(), "close" | "showModal"))
                || !props.string(SemanticTag).is_some_and(|v| v == "dialog")
                || !props.string(Id).is_some_and(|v| v == input.name.as_str())
                || engine.view.slot_inert(&reader, invoker)
                || engine.view.slot_disabled(&reader, invoker)
            {
                return None;
            }
            if let Some(expected) = &input.command {
                let (action, name) = crate::carried::dialog_command_of(s, invoker)?;
                if &action != expected || name != input.name {
                    return None;
                }
            } else if invoker != dialog {
                return None;
            }
            Some(dialog)
        };
        let Some(dialog) = current(self) else {
            return Dropped;
        };
        let mut committed = false;
        for (enabled, target, event) in [
            (input.command.is_some(), invoker, Press),
            (command == "request-close", dialog, Cancel),
            (!show, dialog, Close),
        ] {
            if !enabled {
                continue;
            }
            if event == Close {
                self.close_terminal_modal_silently(&input.name);
                committed = true;
            }
            let session = self.session.as_mut().unwrap();
            if session.handler(target, event).is_none() {
                continue;
            }
            session.drain_named_commands("preventDefault");
            let before = self.log.refused.len();
            let verdict = self.deliver_action(target, event, None, writes);
            if verdict != Accepted {
                // Match two-handler controls. Refusing a later handler cannot
                // roll back the preceding write or put a dismissed dialog back.
                if !committed {
                    return verdict;
                }
                self.log.refused.truncate(before);
                return Accepted;
            }
            committed = true;
            let prevented = !self
                .session
                .as_mut()
                .unwrap()
                .drain_named_commands("preventDefault")
                .is_empty();
            if prevented || event == Close || current(self) != Some(dialog) {
                return Accepted;
            }
        }
        if show {
            self.show_terminal_modal(&input.name);
        }
        Accepted
    }

    #[cfg(all(
        feature = "development",
        not(any(exact_core_no_std, exact_core_product))
    ))]
    pub(super) fn authored_pick(
        &mut self,
        node: u32,
        wire: Option<&str>,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        use EventKind::Cancel;
        use Verdict::{Accepted, AppRefused, Dropped};
        if !self.inspect.dev.as_ref().is_some_and(|dev| dev.authored) {
            return AppRefused;
        }
        let session = self.session.as_ref().expect("mounted target");
        let Some(id) = session.reader().resolve(node) else {
            return Dropped;
        };
        let site = self.view.sites.site(session.core(), id);
        let (Some((Kind::File, _)), Some(mount)) = (site, self.focusable_mount(id)) else {
            return Dropped;
        };
        let props = session.reader().get(id).expect("visible mount").properties;
        if props.flag(PropId::Editable as u16) == Some(false) {
            return Dropped;
        }
        let Some(wire) = wire else {
            return if session.handler(id, Cancel).is_some() {
                self.deliver_action(id, Cancel, None, writes)
            } else {
                Accepted
            };
        };
        let multiple = props.flag(PropId::Multiple as u16) == Some(true);
        let Some(files) = picked_files(wire, multiple) else {
            return AppRefused;
        };
        let events = self.control_events(id, true);
        if events == (false, false) {
            return Accepted;
        }
        self.deliver_input_then_change(
            id,
            events,
            |engine, props| {
                engine.focusable_mount(id) == Some(mount)
                    && props.flag(PropId::Editable as u16) != Some(false)
            },
            files,
            input_record(&Value::str(""), false, 0, "", None),
            writes,
        )
    }

    /// Deliver `Event::Text` to a `date` or `time` control, matching UIKit's `input` then
    /// `change` order while enforcing canonical syntax, `min`/`max` bounds, and `readonly`.
    #[cfg(any(not(exact_core_product), exact_date_input))]
    pub(super) fn dispatch_date_or_time_text(
        &mut self,
        id: SlotId,
        kind: Kind,
        text: &str,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let session = self.session.as_ref().expect("mounted target");
        let props = session.reader().get(id).map(|row| row.properties);
        let read_only = |p: &Properties| {
            SELECT & exact_core_plan::CARRIED != 0 && p.flag(PropId::Editable as u16) == Some(false)
        };
        if props.as_ref().is_some_and(read_only) {
            return Verdict::Dropped;
        }
        if !valid_date_or_time(kind, text, props.as_ref()) {
            return Verdict::CommitRefused;
        }
        let record = Value::record(vec![Value::str(text), Value::str(""), Value::Bool(false)]);
        self.deliver_input_then_change(
            id,
            self.control_events(id, true),
            |_, props| {
                !read_only(props)
                    && (!cfg!(feature = "form-controls")
                        || valid_date_or_time(kind, text, Some(props)))
            },
            Value::str(text),
            record,
            writes,
        )
    }

    #[cfg(all(
        feature = "form-controls",
        not(any(exact_core_no_std, exact_native, exact_core_product))
    ))]
    pub(super) fn dispatch_shown_control(
        &mut self,
        node: u32,
        id: SlotId,
        action: &exact_engine_api::FieldAction,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        use exact_engine_api::FieldAction::*;
        let Some(target) = self.form_target(node) else {
            return Verdict::Dropped;
        };
        let mut picker = None;
        let (value, commit) = match action {
            Control(edit) => match self.control_edit(node, *edit) {
                Some(value) => value,
                None => return Verdict::Dropped,
            },
            Choose(choice) if self.choice_target(node, choice) == Ok(Some(target)) => {
                (choice.value.clone(), true)
            }
            Files(selection) => {
                picker = self.picker(node);
                if !picker.as_ref().is_some_and(|p| {
                    !p.read_only
                        && p.file.as_ref().is_some_and(|file| {
                            file.accept == selection.accept && file.multiple == selection.multiple
                        })
                }) {
                    return Verdict::Dropped;
                }
                (selection.wire.clone(), true)
            }
            _ => return Verdict::Dropped,
        };
        let events = self.control_events(id, commit);
        let Some((payload, record)) = self.control_value(id, &value) else {
            return Verdict::Dropped;
        };
        if events == (false, false) {
            // A file button also owns a caption when the app has no handler.
            return if picker.is_some() {
                Verdict::Accepted
            } else {
                Verdict::Dropped
            };
        }
        self.deliver_input_then_change(
            id,
            events,
            |engine, _| {
                engine.live_native_slot(target, true) == Some(id)
                    && match action {
                        Choose(choice) => engine.choice_target(node, choice) == Ok(Some(target)),
                        Files(_) => engine.picker(node) == picker,
                        _ => true,
                    }
            },
            payload,
            record,
            writes,
        )
    }

    /// Deliver hostless `Event::Press` to a `checkbox` or `switch` without a `press=` handler,
    /// toggling its `checked` state and running `input` then `change` as native hosts do.
    /// Excluded from `exact_native` builds because UIKit's `UISwitch` posts a trailing `Press`
    /// from `.touchUpInside` after `.valueChanged` (`ControlInput`/`ControlChange`).
    #[cfg(all(not(exact_core_product), not(exact_native)))]
    pub(super) fn dispatch_toggle_press(
        &mut self,
        id: SlotId,
        writes: &mut Vec<Write>,
    ) -> Option<Verdict> {
        use exact_core::scene_delta::StringProperty;
        let session = self.session.as_ref()?;
        let (Kind::Checkbox | Kind::Switch, _) = self.view.sites.site(session.core(), id)? else {
            return None;
        };
        let events = self.control_events(id, true);
        if events == (false, false) {
            return None;
        }
        let props = session.reader().get(id)?.properties;
        let next = SELECT & exact_core_plan::CARRIED == 0
            || props.flag(PropId::Checked as u16) != Some(true);
        let raw = props.owned(StringProperty::Value).ok().flatten();
        let value = Value::str(raw.as_deref().unwrap_or("on"));
        let record = input_record(&value, next, 0, "", None);
        Some(self.deliver_input_then_change(
            id,
            events,
            |_, _| true,
            Value::Bool(next),
            record,
            writes,
        ))
    }
}

#[cfg(all(test, any(not(exact_core_product), exact_file_input)))]
#[test]
fn file_picker_rejects_incomplete_or_unexpected_selections() {
    let file = "app:/tmp/picked/key/0\0fruit.png\0image/png\x0012";
    assert!(picked_files(file, false).is_some());
    for wire in [
        "",
        "tmp\0a\0b",
        "app:/tmp/picked/../0\0n\0m\x000",
        "file:///tmp/a\0n\0m\x000",
    ] {
        assert!(picked_files(wire, true).is_none());
    }
    assert!(picked_files(&format!("{file}\0{file}"), false).is_none());
}
