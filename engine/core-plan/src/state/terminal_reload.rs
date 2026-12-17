//! Terminal-only state carry and pre-boot seeding for atomic Contract `Plan` live reload
//! (LLP 1211.003 D3).
//!
//! Kept outside `Admitted::boot` so non-terminal mobile and web builds compile zero bytes
//! of reload code (P9).

use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use alloc::collections::BTreeSet;
use exact_core_data::{cell, terminal_reload as data_reload, terminal_surface};
use exact_core_eval::{equivalent, ResourcePart};
use exact_plan::{BindingKind, Plan, SlotsId, TypeKind, TypesId, Value};
use exact_schema::PropId;

/// Carried state snapshot extracted from a live terminal `Session` before staging a reload.
#[derive(Clone)]
pub struct TerminalCarry {
    pub old_plan: crate::PlanRef,
    /// Mutated root `state` slots: `(name, old_ty, live_value)`.
    pub root_slots: Vec<(String, TypesId, Value)>,
    /// Ordered open modal dialog IDs.
    pub open_modals: Vec<String>,
    /// Settled non-family, non-sampled resource snapshots: `(source, args, old_ty, value)`.
    pub settled_resources: Vec<(String, Vec<Value>, TypesId, Value)>,
    /// Current synchronous `exactSurface("terminal")` sample.
    pub surface: terminal_surface::Sample,
}

/// Structured outcome of carrying state across a Contract `Plan` reload.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CarryReport {
    pub carried_slots: Vec<String>,
    pub reset_slots: Vec<String>,
    pub carried_resources: usize,
    pub route_reset: bool,
}

/// Internal mutable accumulator threaded into `mount::stateful_inner<_, _, true>`.
pub(super) struct CarrySeed<'a> {
    pub carry: &'a TerminalCarry,
    pub boot_inits: Vec<Option<Value>>,
    pub report: CarryReport,
}

/// Whether root slot `id` is ordinary user-authored state eligible for reload carry.
/// Excludes router, locale, format, late child slots, and mutation-backing slots (M1).
pub fn is_carryable_root_slot(plan: &Plan, id: SlotsId) -> bool {
    let Some(row) = plan.slots.get(id.0 as usize) else {
        return false;
    };
    if row.owner.is_some() || row.late {
        return false;
    }
    if Some(id) == plan.router || Some(id) == plan.locale || Some(id) == plan.format {
        return false;
    }
    !plan.mutations.iter().any(|m| m.slot == id)
}

/// Structural + field-name compatibility check between `old_ty` in `old_plan` and `new_ty`
/// in `new_plan` (LLP 1211.003 D3; guards against positional-only `Value::conforms`).
pub fn types_compatible(
    old_plan: &Plan,
    old_ty: TypesId,
    new_plan: &Plan,
    new_ty: TypesId,
) -> bool {
    types_compatible_inner(old_plan, old_ty, new_plan, new_ty, 0)
}

fn types_compatible_inner(
    old_plan: &Plan,
    old_ty: TypesId,
    new_plan: &Plan,
    new_ty: TypesId,
    depth: u32,
) -> bool {
    if depth > exact_core_data::TYPE_DEPTH {
        return false;
    }
    let (Some(o), Some(n)) = (
        old_plan.types.get(old_ty.0 as usize),
        new_plan.types.get(new_ty.0 as usize),
    ) else {
        return false;
    };
    if o.kind != n.kind {
        return false;
    }
    match o.kind {
        TypeKind::Number | TypeKind::Bool | TypeKind::Unit => true,
        TypeKind::String => {
            if o.fields.len != n.fields.len {
                return false;
            }
            o.fields.iter().zip(n.fields.iter()).all(|(of, nf)| {
                old_plan.str(old_plan.field(of).name) == new_plan.str(new_plan.field(nf).name)
            })
        }
        TypeKind::List | TypeKind::Option => match (o.elem, n.elem) {
            (Some(oe), Some(ne)) => types_compatible_inner(old_plan, oe, new_plan, ne, depth + 1),
            (None, None) => true,
            _ => false,
        },
        TypeKind::Record => {
            if o.fields.len != n.fields.len {
                return false;
            }
            o.fields.iter().zip(n.fields.iter()).all(|(of, nf)| {
                let ofr = old_plan.field(of);
                let nfr = new_plan.field(nf);
                old_plan.str(ofr.name) == new_plan.str(nfr.name)
                    && types_compatible_inner(old_plan, ofr.ty, new_plan, nfr.ty, depth + 1)
            })
        }
    }
}

/// Filter carried `open_modals` against dialog `id`s declared in `plan`.
pub(super) fn filter_open_modals(plan: &Plan, carried: &[String]) -> Vec<String> {
    if carried.is_empty() {
        return Vec::new();
    }
    let mut literal_ids: BTreeSet<&str> = BTreeSet::new();
    let mut has_dynamic_dialog = false;
    for node in plan.nodes.iter() {
        let mut is_dialog = false;
        let mut literal_id: Option<&str> = None;
        let mut has_id_binding = false;
        for b_id in node.bindings.iter() {
            let b = plan.binding(b_id);
            if b.kind != BindingKind::Prop {
                continue;
            }
            if b.id == PropId::SemanticTag as u16 {
                if let Some(Value::HeapStr(_) | Value::InlineStr(_)) =
                    crate::literal_value(plan, &b)
                {
                    if crate::literal_value(plan, &b)
                        .and_then(|v| v.as_str().map(|s| s == "dialog"))
                        .unwrap_or(false)
                    {
                        is_dialog = true;
                    }
                }
            } else if b.id == PropId::Id as u16 {
                has_id_binding = true;
                if let Some(val) = crate::literal_value(plan, &b) {
                    if let Some(s) = val.as_str() {
                        for &c in carried
                            .iter()
                            .map(String::as_str)
                            .collect::<Vec<_>>()
                            .iter()
                        {
                            if s == c {
                                literal_id = Some(c);
                            }
                        }
                    }
                }
            }
        }
        if is_dialog {
            if let Some(id) = literal_id {
                literal_ids.insert(id);
            } else if has_id_binding {
                has_dynamic_dialog = true;
            }
        }
    }
    if has_dynamic_dialog {
        carried.to_vec()
    } else {
        carried
            .iter()
            .filter(|id| literal_ids.contains(id.as_str()))
            .cloned()
            .collect()
    }
}

pub(super) fn match_carried_resource<'a>(
    carry: &'a TerminalCarry,
    new_plan: &Plan,
    res_idx: usize,
    args: &[Value],
) -> Option<&'a Value> {
    let row = new_plan.resources.get(res_idx)?;
    let source = new_plan.str(row.source);
    let (_, _, old_ty, val) = carry.settled_resources.iter().find(|(s, old_args, _, _)| {
        s == source
            && old_args.len() == args.len()
            && old_args
                .iter()
                .zip(args.iter())
                .all(|(a, b)| equivalent(a, b))
    })?;
    if types_compatible(&carry.old_plan, *old_ty, new_plan, row.ty)
        && val.conforms(new_plan, row.ty)
    {
        Some(val)
    } else {
        None
    }
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    /// Snapshot carryable root `state` slot values right after boot (used to distinguish
    /// runtime-mutated slots from untouched initializers on subsequent reloads).
    pub fn snapshot_root_slot_inits(&self) -> Vec<Option<Value>> {
        let Some(state) = self.state.as_ref() else {
            return Vec::new();
        };
        (0..self.plan.slots.len())
            .map(|i| {
                let id = SlotsId(i as u32);
                is_carryable_root_slot(&self.plan, id)
                    .then(|| state.graph.slots.get(i).map(|s| s.value.clone()))
                    .flatten()
            })
            .collect()
    }

    /// Extract a [`TerminalCarry`] snapshot from this live terminal session.
    pub fn extract_terminal_carry(
        &self,
        boot_inits: &[Option<Value>],
        surface: terminal_surface::Sample,
    ) -> TerminalCarry {
        let mut root_slots = Vec::new();
        let mut open_modals = Vec::new();
        let mut settled_resources = Vec::new();
        if let Some(state) = self.state.as_ref() {
            open_modals = state.open_modals.clone();
            for (i, row) in self.plan.slots.iter().enumerate() {
                let id = SlotsId(i as u32);
                if !is_carryable_root_slot(&self.plan, id) {
                    continue;
                }
                let Some(live) = state.graph.slots.get(i).map(|s| &s.value) else {
                    continue;
                };
                let untouched = boot_inits
                    .get(i)
                    .and_then(Option::as_ref)
                    .is_some_and(|init| equivalent(live, init));
                if !untouched {
                    root_slots.push((self.plan.str(row.name).to_owned(), row.ty, live.clone()));
                }
            }
            if DATA {
                if let Some(book) = state.data.as_deref() {
                    for settled in data_reload::extract_settled_resources(book) {
                        let p_idx = cell(&self.plan, settled.index, ResourcePart::Pending);
                        let f_idx = cell(&self.plan, settled.index, ResourcePart::Failed);
                        let v_idx = cell(&self.plan, settled.index, ResourcePart::Value);
                        let pending = state
                            .graph
                            .slots
                            .get(p_idx)
                            .is_none_or(|s| matches!(s.value, Value::Bool(true)));
                        let failed = state
                            .graph
                            .slots
                            .get(f_idx)
                            .is_none_or(|s| matches!(s.value, Value::Bool(true)));
                        if !pending && !failed {
                            if let (Some(row), Some(val)) = (
                                self.plan.resources.get(settled.index),
                                state.graph.slots.get(v_idx).map(|s| s.value.clone()),
                            ) {
                                settled_resources.push((settled.source, settled.args, row.ty, val));
                            }
                        }
                    }
                }
            }
        }
        TerminalCarry {
            old_plan: self.plan.clone(),
            root_slots,
            open_modals,
            settled_resources,
            surface,
        }
    }

    /// Return the number of queued app calls + HTTP requests currently buffered in `Data`.
    pub fn queued_terminal_work_count(&self) -> usize {
        if !DATA {
            return 0;
        }
        self.state
            .as_ref()
            .and_then(|s| s.data.as_deref())
            .map_or(0, data_reload::queued_work_count)
    }

    /// Return all currently live async ticket IDs in `Data.live` so the host can retire them
    /// cleanly via `CallHandler::on_cancelled` on reload commit (P14).
    pub fn drain_live_tickets(&self) -> Vec<u64> {
        if !DATA {
            return Vec::new();
        }
        self.state
            .as_ref()
            .and_then(|s| s.data.as_deref())
            .map(data_reload::drain_live_tickets)
            .unwrap_or_default()
    }
}

impl<const DATA: bool, const SELECT: u32> Admitted<DATA, SELECT> {
    /// Boot an admitted terminal plan seeded with [`TerminalCarry`] before derives and
    /// initial resource questions run (LLP 1211.003 D3).
    pub fn boot_terminal_with_carry(
        &self,
        id: impl Into<exact_core::layout_seam::SessionInputs>,
        space: Constraints,
        location: &str,
        now_ms: f64,
        carry: &TerminalCarry,
    ) -> Result<(Session<DATA, SELECT>, Vec<Option<Value>>, CarryReport), String> {
        let mut seed = CarrySeed {
            carry,
            boot_inits: Vec::new(),
            report: CarryReport::default(),
        };
        let session = mount::boot_admitted::<DATA, SELECT, true>(
            self,
            id.into(),
            space,
            location,
            now_ms,
            None,
            exact_core_eval::routes::ViewportGeometry::default(),
            None,
            None,
            Some(&mut seed),
        )?;
        Ok((session, seed.boot_inits, seed.report))
    }
}
