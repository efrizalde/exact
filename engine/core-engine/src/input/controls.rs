#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_plan::Value;
use exact_scene::Kind;

#[cfg(any(exact_native, all(feature = "form-controls", not(exact_core_no_std))))]
pub(crate) fn payload(
    node_kind: Option<Kind>,
    value: &str,
    properties: impl FnOnce() -> Option<exact_core::scene_delta::Properties>,
) -> Option<(Value, String)> {
    Some(match node_kind {
        Some(Kind::Checkbox | Kind::Switch) => {
            let b = matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "on"
            );
            (
                Value::Bool(b),
                if b {
                    "true".to_owned()
                } else {
                    "false".to_owned()
                },
            )
        }
        #[cfg(any(not(exact_core_product), exact_file_input))]
        Some(Kind::File) => {
            let multiple = properties().is_some_and(|props| {
                props.flag(exact_core_plan::vocab::PropId::Multiple as u16) == Some(true)
            });
            let files = picked_files(value, multiple)?;
            (files, String::new())
        }
        Some(Kind::Range) => {
            let Ok(parsed) = value.trim().parse::<f64>() else {
                return None;
            };
            if !parsed.is_finite() {
                return None;
            }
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
#[cfg(all(
    any(exact_native, all(feature = "form-controls", not(exact_core_no_std))),
    any(not(exact_core_product), exact_file_input)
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
fn valid_date_or_time(
    kind: Kind,
    text: &str,
    properties: Option<&exact_core::scene_delta::Properties>,
) -> bool {
    if text.is_empty() {
        return true;
    }
    use exact_core::scene_delta::columns::Value as ColumnValue;
    use exact_core_plan::vocab::PropId;
    let carried = properties.and_then(|p| p.carried());
    match kind {
        Kind::Date => {
            let Some(day) = exact_stdlib::time::iso_day(text) else {
                return false;
            };
            let bound = |id: PropId| {
                let ColumnValue::Str(s) = carried.as_ref()?.get(id as u16)? else {
                    return None;
                };
                s.with_str(exact_stdlib::time::iso_day)
            };
            let (min, max) = (bound(PropId::Min), bound(PropId::Max));
            if min.is_some_and(|lo| day < lo) {
                return false;
            }
            let effective_max = max.filter(|hi| min.is_none_or(|lo| *hi >= lo));
            !effective_max.is_some_and(|hi| day > hi)
        }
        Kind::Time => {
            let Some(minutes) = exact_core_plan::clock_minutes(text) else {
                return false;
            };
            let bound = |id: PropId| {
                let ColumnValue::Str(s) = carried.as_ref()?.get(id as u16)? else {
                    return None;
                };
                s.with_str(exact_core_plan::clock_minutes)
            };
            match (bound(PropId::Min), bound(PropId::Max)) {
                (Some(lo), Some(hi)) if lo > hi => minutes >= lo || minutes <= hi,
                (min, max) => {
                    min.is_none_or(|lo| minutes >= lo) && max.is_none_or(|hi| minutes <= hi)
                }
            }
        }
        _ => false,
    }
}

#[cfg(any(exact_native, not(exact_core_product), exact_date_input))]
impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    crate::CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: crate::DataPath,
{
    pub(super) fn deliver_control_event(
        &mut self,
        id: exact_core::SlotId,
        kind: exact_plan::EventKind,
        payload: Value,
        input_record: Value,
        writes: &mut Vec<exact_engine_api::Write>,
    ) -> exact_engine_api::Verdict {
        use exact_engine_api::Verdict;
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
                    crate::refusal::Reason::Action(crate::ActionRefusal::new(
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
            writes.push(crate::journal::write(
                &self.plan,
                slot,
                session.slot(slot).unwrap(),
            ));
            if Some(slot) == self.plan.router {
                crate::routing::reproject::<DATA, ROUTES, SELECT>(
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

    /// Deliver `input` then `change` in one turn, preserving an accepted `input` commit if a
    /// trailing `change` refuses (so checkpoint reopen stays aligned with committed writes).
    #[cfg(any(not(exact_core_product), exact_date_input))]
    fn deliver_input_then_change(
        &mut self,
        id: exact_core::SlotId,
        events: (bool, bool),
        check_editable: bool,
        payload: Value,
        record: Value,
        writes: &mut Vec<exact_engine_api::Write>,
    ) -> exact_engine_api::Verdict {
        use exact_engine_api::Verdict;
        use exact_plan::EventKind::{Change, Input};
        let (has_input, has_change) = events;
        if !has_input && has_change {
            return self.deliver_control_event(id, Change, payload, record, writes);
        }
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
            !self.view.slot_inert(&reader, id)
                && !self.view.slot_disabled(&reader, id)
                && !(check_editable
                    && const { SELECT & exact_core_plan::CARRIED != 0 }
                    && row
                        .properties
                        .flag(exact_core_plan::vocab::PropId::Editable as u16)
                        == Some(false))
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

    /// Deliver `Event::Text` to a `date` or `time` control, matching UIKit's `input` then
    /// `change` order while enforcing canonical syntax, `min`/`max` bounds, and `readonly`.
    #[cfg(any(not(exact_core_product), exact_date_input))]
    pub(super) fn dispatch_date_or_time_text(
        &mut self,
        id: exact_core::SlotId,
        kind: Kind,
        text: &str,
        writes: &mut Vec<exact_engine_api::Write>,
    ) -> exact_engine_api::Verdict {
        use exact_engine_api::Verdict;
        use exact_plan::EventKind::{Change, Input};
        let events = {
            let session = self.session.as_ref().expect("mounted target");
            let reader = session.reader();
            let row = reader.get(id);
            if const { SELECT & exact_core_plan::CARRIED != 0 }
                && row.as_ref().is_some_and(|r| {
                    r.properties
                        .flag(exact_core_plan::vocab::PropId::Editable as u16)
                        == Some(false)
                })
            {
                return Verdict::Dropped;
            }
            if !valid_date_or_time(kind, text, row.as_ref().map(|r| &r.properties)) {
                return Verdict::CommitRefused;
            }
            (
                session.handler(id, Input).is_some(),
                session.handler(id, Change).is_some(),
            )
        };
        let record = Value::record(vec![Value::str(text), Value::str(""), Value::Bool(false)]);
        self.deliver_input_then_change(id, events, true, Value::str(text), record, writes)
    }

    /// Deliver hostless `Event::Press` to a `checkbox` or `switch` without a `press=` handler,
    /// toggling its `checked` state and running `input` then `change` as native hosts do.
    /// Excluded from `exact_native` builds because UIKit's `UISwitch` posts a trailing `Press`
    /// from `.touchUpInside` after `.valueChanged` (`ControlInput`/`ControlChange`).
    #[cfg(all(not(exact_core_product), not(exact_native)))]
    pub(super) fn dispatch_toggle_press(
        &mut self,
        id: exact_core::SlotId,
        writes: &mut Vec<exact_engine_api::Write>,
    ) -> Option<exact_engine_api::Verdict> {
        use exact_core::scene_delta::{columns::Value as ColumnValue, StringProperty};
        use exact_core_plan::vocab::PropId;
        use exact_plan::EventKind::{Change, Input};

        let (events, next, raw_value) = {
            let session = self.session.as_ref().expect("mounted target");
            let kind = self.view.sites.site(session.core(), id).map(|(k, _)| k);
            if !matches!(kind, Some(Kind::Checkbox | Kind::Switch)) {
                return None;
            }
            let events = (
                session.handler(id, Input).is_some(),
                session.handler(id, Change).is_some(),
            );
            if events == (false, false) {
                return None;
            }
            let reader = session.reader();
            let row = reader.get(id);
            let checked = const { SELECT & exact_core_plan::CARRIED != 0 }
                && row.as_ref().is_some_and(|r| {
                    r.properties.carried().is_some_and(|c| {
                        matches!(c.get(PropId::Checked as u16), Some(ColumnValue::Bool(true)))
                    })
                });
            let raw_value = row
                .as_ref()
                .and_then(|r| r.properties.owned(StringProperty::Value).ok().flatten())
                .unwrap_or_else(|| "on".to_owned());
            (events, !checked, raw_value)
        };
        // Match `InputEvent` field order in `contract/types/src/selection.rs`.
        let record = Value::record(vec![
            Value::str(&raw_value),
            Value::Bool(next),
            Value::Number(0.0),
            Value::Number(0.0),
            Value::str("none"),
            Value::str(""),
            Value::Option(None),
            Value::Bool(false),
            Value::Bool(false),
        ]);
        Some(self.deliver_input_then_change(id, events, false, Value::Bool(next), record, writes))
    }
}

#[cfg(all(test, exact_native, any(not(exact_core_product), exact_file_input)))]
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
