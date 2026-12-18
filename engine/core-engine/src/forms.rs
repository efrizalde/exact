//! Shared form controls for desktop presenters (LLP 1258.001 D1, LLP 1231.000 D22).
use super::*;
#[cfg(exact_core_no_std)]
use crate::no_std_prelude::*;
use exact_plan::Value;

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    pub(super) fn control_value(
        &self,
        id: exact_core::SlotId,
        value: &str,
    ) -> Option<(Value, Value)> {
        let session = self.session.as_ref()?;
        let node_kind = self.view.sites.site(session.core(), id).map(|(k, _)| k);
        let (payload, raw_str) = crate::input::controls::payload(node_kind, value, || {
            session.reader().get(id).map(|row| row.properties)
        })?;
        let record = Value::record(vec![
            Value::str(&raw_str),
            Value::str(""),
            Value::Bool(false),
        ]);
        Some((payload, record))
    }
}

#[cfg(all(feature = "form-controls", not(exact_core_no_std)))]
mod desktop {
    use super::*;
    use exact_scene::Snapshot;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct FileInput {
        pub accept: String,
        pub multiple: bool,
    }

    /// The binding and constraints that must survive while a desktop picker is open.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Picker {
        pub kind: Kind,
        pub value: String,
        pub min: Option<String>,
        pub max: Option<String>,
        pub read_only: bool,
        pub file: Option<FileInput>,
        site: u32,
        row: Option<exact_core::keyed::Scalar>,
    }

    impl Picker {
        pub fn accepts(&self, text: &str) -> bool {
            use crate::input::controls::{accepts_time, time_units};
            use exact_core_plan::vocab::PropId;
            accepts_time(self.kind, text, |id| {
                let limit = if id == PropId::Min {
                    &self.min
                } else {
                    &self.max
                };
                time_units(self.kind, limit.as_deref()?)
            })
        }
    }

    impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
        CoreEngine<DATA, EDITS, ROUTES, SELECT>
    where
        Self: DataPath,
    {
        pub fn picker(&self, node: u32) -> Option<Picker> {
            use crate::input::controls::time_units;
            use exact_core::scene_delta::{columns::Value, StringProperty};
            use exact_core_plan::vocab::PropId;
            let target = self.form_target(node)?;
            let session = self.session.as_ref()?;
            let slot = session.shown_target(&self.view.numbers, node, target.generation)?;
            let (kind @ (Kind::Date | Kind::Time | Kind::File), _) =
                self.view.sites.site(session.core(), slot)?
            else {
                return None;
            };
            let reader = session.reader();
            let properties = reader.get(slot)?.properties;
            let carried = properties.carried();
            let bound = |id: PropId| {
                let Value::Str(value) = carried.as_ref()?.get(id as u16)? else {
                    return None;
                };
                value.with_str(|s| time_units(kind, s).map(|_| s.to_owned()))
            };
            let file = (kind == Kind::File).then(|| FileInput {
                accept: match carried.as_ref().and_then(|v| v.get(PropId::Accept as u16)) {
                    Some(Value::Str(s)) => s.with_str(str::to_owned),
                    _ => String::new(),
                },
                multiple: properties.flag(PropId::Multiple as u16) == Some(true),
            });
            let min = bound(PropId::Min);
            let max = bound(PropId::Max)
                .filter(|hi| kind == Kind::Time || min.as_ref().is_none_or(|lo| hi >= lo));
            Some(Picker {
                kind,
                file,
                value: properties
                    .owned(StringProperty::Value)
                    .ok()?
                    .unwrap_or_default(),
                min,
                max,
                read_only: properties.flag(PropId::Editable as u16) == Some(false),
                site: session.node_site(slot)?.0,
                row: session
                    .core()
                    .repeated_row(slot)
                    .and_then(|row| row.fields().first())
                    .cloned(),
            })
        }
    }

    pub use exact_engine_api::FieldChoice as Choice;
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Choices {
        pub options: Vec<Choice>,
        pub selected: Option<usize>,
    }
    impl Choices {
        pub fn read(scene: &Snapshot, node: u32) -> Option<Self> {
            let control = scene.item(node)?;
            if Kind::of(control.node.kind) != Some(Kind::Select) {
                return None;
            }
            let text = |id| {
                scene
                    .row::<exact_scene::Text>(id)
                    .map_or("", |(_, text)| text)
            };
            let mut options = Vec::new();
            for &child in &control.children {
                let item = scene.item(child)?;
                let title = text(child).to_owned();
                let value = scene
                    .row::<exact_scene::Label>(child)
                    .map_or_else(|| title.clone(), |(_, label)| label.to_owned());
                options.push(Choice {
                    node: child,
                    generation: item.node.generation,
                    title,
                    value,
                    enabled: item.node.flags & exact_scene::flag::DISABLED == 0
                        && !scene.authored_inert(child),
                });
            }
            let selected = options
                .iter()
                .position(|c| c.value == text(node))
                .or_else(|| options.iter().position(|c| c.enabled))
                .or_else(|| (!options.is_empty()).then_some(0));
            Some(Self { options, selected })
        }
    }
    impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
        CoreEngine<DATA, EDITS, ROUTES, SELECT>
    where
        Self: DataPath,
    {
        pub(crate) fn choice_target(
            &self,
            node: u32,
            choice: &Choice,
        ) -> Result<Option<Target>, String> {
            let scene = self.view.scene.snapshot();
            if !choice.enabled
                || scene.parent(choice.node) != Some(node)
                || scene.item(node).and_then(|i| Kind::of(i.node.kind)) != Some(Kind::Select)
            {
                return Ok(None);
            }
            let option = Target::new(scene.header.revision, choice.node, choice.generation);
            let Some(slot) = self.live_native_slot(option, true) else {
                return Ok(None);
            };
            // The engine retains topology. The displayed text lives in
            // the presenter's scene, so compare it to the live option.
            use exact_core::scene_delta::StringProperty;
            let reader = self.session.as_ref().unwrap().reader();
            let Some(row) = reader.get(slot) else {
                return Ok(None);
            };
            let prop = |key| {
                row.properties
                    .owned(key)
                    .map_err(|e| format!("option value: {e:?}"))
            };
            let value = prop(StringProperty::Label)?.or(prop(StringProperty::Value)?);
            if row.text != choice.title.as_str()
                || value.as_deref().unwrap_or(&choice.title) != choice.value
            {
                return Ok(None);
            }
            Ok(Some(Target::new(
                scene.header.revision,
                node,
                scene.item(node).unwrap().node.generation,
            )))
        }
    }
    impl CoreEngine {
        /// Import metadata travels through the same Picked decoder as native control events.
        pub fn pick_files(&mut self, node: u32, value: &str) -> Result<bool, String> {
            let Some(target) = self.form_target(node) else {
                return Ok(false);
            };
            if !self
                .picker(node)
                .is_some_and(|p| p.kind == Kind::File && !p.read_only)
            {
                return Ok(false);
            }
            if self.change_control(target, value, true)? {
                return Ok(true);
            }
            // A file button can display its selection without an app handler.
            Ok(self
                .live_native_slot(target, true)
                .is_some_and(|slot| self.control_value(slot, value).is_some()))
        }

        pub fn choose(&mut self, node: u32, choice: &Choice) -> Result<bool, String> {
            let Some(target) = self.choice_target(node, choice)? else {
                return Ok(false);
            };
            self.change_control(target, &choice.value, true)
        }

        pub(super) fn change_control(
            &mut self,
            target: Target,
            value: &str,
            commit: bool,
        ) -> Result<bool, String> {
            let mut delivered = false;
            for kind in [exact_plan::EventKind::Input, exact_plan::EventKind::Change] {
                if !commit && kind == exact_plan::EventKind::Change {
                    break;
                }
                let Some(id) = self.live_native_slot(target, true) else {
                    break;
                };
                if self
                    .session
                    .as_ref()
                    .and_then(|s| s.handler(id, kind))
                    .is_none()
                {
                    continue;
                }
                let Some((payload, record)) = self.control_value(id, value) else {
                    break;
                };
                let sample = self.sample_turn_clock();
                let changed = self
                    .session
                    .as_mut()
                    .unwrap()
                    .dispatch_control_event(id, kind, payload, record, sample)
                    .map_err(|e| format!("control dispatch failed: {e:?}"))?;
                self.after_companion_event(&changed);
                delivered = true;
            }
            Ok(delivered)
        }
    }
}
#[cfg(all(feature = "form-controls", not(exact_core_no_std)))]
pub use desktop::{Choice, Choices, FileInput, Picker};
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FormState {
    Toggle {
        checked: bool,
        mixed: bool,
    },
    Range {
        value: f64,
        min: f64,
        max: f64,
        step: Option<f64>,
    },
}

#[cfg(all(feature = "form-controls", not(exact_core_no_std)))]
pub use exact_engine_api::ControlEdit;

#[cfg(all(feature = "form-controls", not(exact_core_no_std)))]
impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    pub(super) fn form_target(&self, node: u32) -> Option<Target> {
        let scene = self.view.scene.snapshot();
        Some(Target::new(
            scene.header.revision,
            node,
            scene.item(node)?.node.generation,
        ))
    }

    pub fn form_state(&self, node: u32) -> Option<FormState> {
        let target = self.form_target(node)?;
        let session = self.session.as_ref()?;
        let slot = session.shown_target(&self.view.numbers, node, target.generation)?;
        let (kind, _) = self.view.sites.site(session.core(), slot)?;
        let reader = session.reader();
        FormState::read(kind, &reader.get(slot)?.properties)
    }
    pub(super) fn control_edit(&self, node: u32, edit: ControlEdit) -> Option<(String, bool)> {
        match (self.form_state(node)?, edit) {
            (FormState::Toggle { checked, .. }, ControlEdit::Toggle) => {
                Some(((!checked).to_string(), true))
            }
            (FormState::Range { .. }, ControlEdit::Adjust { value, commit })
                if value.is_finite() =>
            {
                Some((value.to_string(), commit))
            }
            _ => None,
        }
    }
}

#[cfg(all(feature = "form-controls", not(exact_core_no_std)))]
impl CoreEngine {
    pub fn edit_control(&mut self, node: u32, edit: ControlEdit) -> Result<bool, String> {
        let Some(target) = self.form_target(node) else {
            return Ok(false);
        };
        let Some((value, commit)) = self.control_edit(node, edit) else {
            return Ok(false);
        };
        self.change_control(target, &value, commit)
    }
}

impl FormState {
    pub(super) fn read(
        kind: Kind,
        properties: &exact_core::scene_delta::Properties,
    ) -> Option<Self> {
        use exact_core::scene_delta::{columns::Value, StringProperty};
        use exact_core_plan::vocab::PropId;
        match kind {
            exact_scene::Kind::Checkbox | exact_scene::Kind::Switch => {
                let set = properties.carried();
                let checked = set.as_ref().is_some_and(|c| {
                    matches!(c.get(PropId::Checked as u16), Some(Value::Bool(true)))
                });
                let mixed = kind == exact_scene::Kind::Checkbox
                    && set.as_ref().is_some_and(|c| {
                        matches!(
                            c.get(PropId::AccessibilityChecked as u16),
                            Some(Value::Str(text)) if *text == "mixed"
                        )
                    });

                Some(Self::Toggle { checked, mixed })
            }
            exact_scene::Kind::Range => {
                let (min, max, step) = crate::carried::range_bounds_from_props(properties);
                let raw_val = properties
                    .owned(StringProperty::Value)
                    .ok()
                    .flatten()
                    .and_then(|t| t.trim().parse::<f64>().ok())
                    .filter(|n| n.is_finite())
                    .unwrap_or(min + (max - min) / 2.0);
                let shown = crate::carried::sanitize_range_value(min, max, step, raw_val);

                Some(Self::Range {
                    value: shown,
                    min,
                    max,
                    step,
                })
            }
            _ => None,
        }
    }
}
