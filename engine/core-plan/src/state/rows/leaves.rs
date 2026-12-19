//! Update the fields of stationary leaf rows without replacing their frames.
//! Only the ordinary publisher touches the style cascade (LLP 1190 C9.2).
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;

pub(super) struct Refresh {
    bindings: Vec<(usize, Field)>,
    values: Vec<f64>,
    changed_reads: Vec<(usize, BTreeSet<usize>)>,
}

impl Rows {
    /// Prepare the complete candidate before the first write. If any field
    /// needs a new byte charge, all rows take the ordinary path together.
    pub(super) fn retained_styles(
        &self,
        forest: &Forest,
        p: &Plan,
        turn: &Turn<'_>,
        scope: &mut dyn Scope,
        previous: &Instances<Value>,
    ) -> Result<Option<Refresh>, Failure> {
        let Some(mut plan) = forest.retained_styles(self.region, p) else {
            return Ok(None);
        };
        let mut updates = Refresh {
            bindings: plan.bindings().collect(),
            values: Vec::with_capacity(self.kept.len() * plan.bindings().len()),
            changed_reads: Vec::new(),
        };
        let projection = self.projection.as_deref();
        let numbers = projection.map_or(&[][..], |p| &p.numbers);
        let values = &mut updates.values;
        let at_region = |e: Trap| e.at(exact_core_eval::ReadSite::Region(self.region));
        // Projection setup checked each row has a single leaf and one shared slot.
        if plan.prepared(numbers) {
            let items = self.kept.iter().map(|k| &k.item);
            if !plan
                .refresh_numbers(p, scope, items, numbers, values)
                .map_err(at_region)?
            {
                return Ok(None);
            }
        } else {
            let mut empty = BTreeSet::new();
            for (index, kept) in self.kept.iter().enumerate() {
                let ([slot], []) = (kept.slots.as_slice(), kept.nested.as_slice()) else {
                    return Ok(None);
                };
                let fields = Some(previous.fields(*slot));
                let refresh = |scope: &mut dyn Scope| {
                    plan.refresh(p, scope, &kept.item, index, fields, values, numbers)
                };
                let (ready, mut reads) =
                    reading_with(scope, core::mem::take(&mut empty), refresh).map_err(at_region)?;
                if !ready {
                    return Ok(None);
                }
                if reads != kept.reads {
                    updates.changed_reads.push((index, reads));
                } else if reads.len() <= 1 {
                    // Removing the single shared input keeps the root allocation.
                    reads.pop_first();
                    empty = reads;
                }
            }
        }
        turn.table_work().count(|c| {
            c.bindings_run += updates.values.len() as u64;
            c.rows_visited += self.kept.len() as u64;
        });
        Ok(Some(updates))
    }

    pub(super) fn publish_styles(
        &self,
        updates: Refresh,
        turn: &mut Turn<'_>,
        previous: &Instances<Value>,
        program: &Program<'_>,
        patch: &mut Patch,
    ) -> Result<(), Failure> {
        let mut changed = updates.changed_reads.into_iter().peekable();
        let rows = updates.values.chunks_exact(updates.bindings.len());
        for (index, (kept, values)) in self.kept.iter().zip(rows).enumerate() {
            let mut fields = previous.fields(kept.slots[0]).to_vec();
            for (&(i, _), &number) in updates.bindings.iter().zip(values) {
                fields[i].1 = Some(Value::Number(number));
            }
            exact_core::keyed::tree::publish_fields(
                turn,
                kept.slots[0],
                fields,
                previous,
                &mut patch.live,
                crate::held,
                program.publish,
            )?;
            if let Some((_, reads)) = changed.next_if(|&(i, _)| i == index) {
                patch.kept.push((
                    kept.identity.clone(),
                    Some(with_reads(kept, reads, kept.bytes)),
                ));
            }
        }
        Ok(())
    }

    /// Stage host-only leaf updates across all dirty occurrences before writing to `turn`.
    /// Tracks each distinct expression's byte-length delta, field values, and observed reads
    /// together so a refused turn leaves the prior charge and state intact.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn retained_host_styles(
        &self,
        forest: &Forest,
        p: &Plan,
        turn: &Turn<'_>,
        scope: &mut dyn Scope,
        previous: &Instances<Value>,
        all_readers_dirty: bool,
        dirty: &BTreeSet<&str>,
    ) -> Result<Option<HostRefresh>, Failure> {
        let all = all_readers_dirty || dirty.len() == self.kept.len();
        let dirty_indices = if all {
            Vec::new()
        } else {
            let mut indices: Vec<usize> = dirty.iter().map(|&id| self.at[id]).collect();
            indices.sort_unstable();
            indices
        };
        let count = if all {
            self.kept.len()
        } else {
            dirty_indices.len()
        };
        let mut plans: Vec<(u32, exact_core_regions::template::LeafBindingPlan)> = Vec::new();
        let mut rows = Vec::with_capacity(count);
        let mut total_primaries = 0usize;

        for pos in 0..count {
            let index = if all { pos } else { dirty_indices[pos] };
            let kept = &self.kept[index];
            let [slot] = kept.slots.as_slice() else {
                return Ok(None);
            };
            let Some(decl) = kept
                .nested
                .is_empty()
                .then(|| turn.declaration(*slot))
                .flatten()
            else {
                return Ok(None);
            };
            let plan_index = match plans.iter().position(|(d, _)| *d == decl) {
                Some(i) => i,
                None => {
                    let Some(plan) = forest.prepare_leaf_plan(self.region, decl, p) else {
                        return Ok(None);
                    };
                    plans.push((decl, plan));
                    plans.len() - 1
                }
            };
            let plan = &plans[plan_index].1;
            let prev_fields = previous.fields(*slot);
            if prev_fields.len() != plan.stored_len
                || plan
                    .bindings
                    .iter()
                    .any(|b| prev_fields[b.field_index].0 != b.field)
            {
                return Ok(None);
            }
            let old_dynamic =
                plan.bindings
                    .iter()
                    .filter(|b| !b.reuses_previous)
                    .fold(0usize, |acc, b| {
                        acc.saturating_add(
                            prev_fields[b.field_index]
                                .1
                                .as_ref()
                                .map_or(0, Value::text_len),
                        )
                    });
            let Some(base_budget) = kept
                .bytes
                .checked_sub(kept.key_bytes)
                .and_then(|b| b.checked_sub(old_dynamic))
            else {
                return Ok(None);
            };
            total_primaries += plan.primary_count;
            rows.push(StagedHostRow {
                index,
                plan_index,
                bytes: base_budget,
                fields_changed: false,
            });
        }

        let mut values = Vec::with_capacity(total_primaries);
        let mut changed_reads = Vec::new();
        let mut scratch = exact_core_eval::Scratch::default();
        let mut empty = BTreeSet::new();
        let (mut gone, mut fresh) = (0usize, 0usize);
        #[cfg(test)]
        let mut eager = self.bytes;

        for row in &mut rows {
            let kept = &self.kept[row.index];
            let slot = kept.slots[0];
            let plan = &plans[row.plan_index].1;
            let start = values.len();
            let (Some(budget_after), mut reads) = reading_with(scope, empty, |scope| {
                forest.run_leaf_plan(
                    self.region,
                    plan,
                    &self.context,
                    p,
                    scope,
                    &mut scratch,
                    &kept.item,
                    row.index,
                    row.bytes,
                    &mut values,
                )
            })?
            else {
                return Ok(None);
            };
            let new_bytes = budget_after
                .checked_add(kept.key_bytes)
                .ok_or(CoreFault::IntegerOverflow)?;
            #[cfg(test)]
            if self.eager {
                eager = eager
                    .checked_sub(kept.bytes)
                    .and_then(|b| b.checked_add(new_bytes))
                    .ok_or(CoreFault::IntegerOverflow)?;
                if eager > self.limit {
                    return Err(Trap::ValueTooLarge { pc: 0 }
                        .at(exact_core_eval::ReadSite::Region(self.region))
                        .into());
                }
            }
            gone = gone
                .checked_add(kept.bytes)
                .ok_or(CoreFault::IntegerOverflow)?;
            fresh = fresh
                .checked_add(new_bytes)
                .ok_or(CoreFault::IntegerOverflow)?;
            row.bytes = new_bytes;

            let prev_fields = previous.fields(slot);
            let (mut primary, mut current) = (values[start..].iter(), None);
            row.fields_changed = plan.bindings.iter().any(|b| {
                if !b.reuses_previous {
                    current = primary.next();
                }
                !prev_fields[b.field_index]
                    .1
                    .as_ref()
                    .is_some_and(|old| crate::held(old, current.unwrap()))
            });

            if reads != kept.reads {
                changed_reads.push((row.index, reads));
                empty = BTreeSet::new();
            } else if reads.len() <= 11 {
                // Emptying a single-leaf set keeps its root allocation for the next row.
                while reads.pop_first().is_some() {}
                empty = reads;
            } else {
                empty = BTreeSet::new();
            }
        }

        let total_bytes = self
            .bytes
            .checked_sub(gone)
            .and_then(|b| b.checked_add(fresh))
            .ok_or(CoreFault::IntegerOverflow)?;
        if total_bytes > self.limit {
            return Err(Trap::ValueTooLarge { pc: 0 }
                .at(exact_core_eval::ReadSite::Region(self.region))
                .into());
        }
        turn.table_work()
            .count(|c| c.bindings_run += values.len() as u64);
        Ok(Some(HostRefresh {
            plans,
            rows,
            values,
            changed_reads,
            total_bytes,
        }))
    }

    pub(super) fn publish_host_styles(
        &self,
        updates: HostRefresh,
        turn: &mut Turn<'_>,
        previous: &Instances<Value>,
        program: &Program<'_>,
        patch: &mut Patch,
    ) -> Result<(), Failure> {
        patch.bytes = updates.total_bytes;
        let mut changed_reads = updates.changed_reads.into_iter().peekable();
        let mut value_offset = 0usize;
        for row in updates.rows {
            let kept = &self.kept[row.index];
            let plan = &updates.plans[row.plan_index].1;
            let row_values = &updates.values[value_offset..value_offset + plan.primary_count];
            value_offset += plan.primary_count;

            if row.fields_changed {
                let slot = kept.slots[0];
                let mut fields = previous.fields(slot).to_vec();
                let (mut primary, mut current) = (row_values.iter(), None);
                for b in &plan.bindings {
                    if !b.reuses_previous {
                        current = primary.next();
                    }
                    fields[b.field_index].1 = Some(current.unwrap().clone());
                }
                exact_core::keyed::tree::publish_fields(
                    turn,
                    slot,
                    fields,
                    previous,
                    &mut patch.live,
                    crate::held,
                    program.publish,
                )?;
            }

            if let Some((_, reads)) = changed_reads.next_if(|&(i, _)| i == row.index) {
                patch.kept.push((
                    kept.identity.clone(),
                    Some(with_reads(kept, reads, row.bytes)),
                ));
            } else if row.bytes != kept.bytes {
                patch.staged.row_bytes.push((row.index, row.bytes));
            }
        }
        Ok(())
    }
}

fn with_reads(kept: &Kept, reads: BTreeSet<usize>, bytes: usize) -> Kept {
    Kept {
        reads,
        identity: kept.identity.clone(),
        key: kept.key.clone(),
        item: kept.item.clone(),
        first_else: kept.first_else,
        key_bytes: kept.key_bytes,
        own: kept.own,
        bytes,
        slots: kept.slots.clone(),
        nested: Vec::new(),
    }
}

struct StagedHostRow {
    index: usize,
    plan_index: usize,
    bytes: usize,
    fields_changed: bool,
}

pub(super) struct HostRefresh {
    plans: Vec<(u32, exact_core_regions::template::LeafBindingPlan)>,
    rows: Vec<StagedHostRow>,
    values: Vec<Value>,
    changed_reads: Vec<(usize, BTreeSet<usize>)>,
    total_bytes: usize,
}

use crate::vocab::{NodeType, StyleId};
use exact_core::style_ir::StylePropId as P;
use exact_plan::{BindingKind, RegionKind, Stdlib};

type Position = (u32, i16, i16);

/// A clipped, passive layer can leave the solver's rectangles at their
/// original positions. All movement is relative to those same rectangles.
pub(super) struct Projection {
    bases: Vec<Position>,
    numbers: Vec<(exact_plan::BindingsId, exact_core_eval::RowNumber)>,
    pub(super) offsets: Vec<Position>,
    pub(super) revision: u64,
}

fn constant_list(p: &Plan, subject: exact_plan::Code) -> bool {
    let body = p.code_at(subject);
    let bytes = crate::direct(&body, Opcode::LoadDerive)
        .map(|d| p.code_at(p.derive(DerivesId(d)).body))
        .unwrap_or(body);
    let mut r = exact_plan::bytes::Reader::new(&bytes);
    while let Ok((op, _)) = exact_core_eval::instruction(&mut r) {
        match op {
            Opcode::Number | Opcode::Str | Opcode::Neg | Opcode::Record | Opcode::List => (),
            Opcode::Return => return r.is_empty(),
            _ => return false,
        }
    }
    false
}

fn observes_geometry(p: &Plan) -> bool {
    let mut found = false;
    p.each_code(&mut |code| {
        let bytes = p.code_at(code);
        let mut r = exact_plan::bytes::Reader::new(&bytes);
        while !r.is_empty() && !found {
            let Ok((op, arg)) = exact_core_eval::instruction(&mut r) else {
                found = true;
                break;
            };
            found = op == Opcode::Call
                && matches!(
                    Stdlib::from_wire(arg[0] as u8),
                    Some(Stdlib::Frame | Stdlib::Measure | Stdlib::RangeFrame)
                );
        }
    });
    found
}

fn eligible(p: &Plan) -> Option<()> {
    use StyleId::*;
    let [region] = p.regions.as_slice() else {
        return None;
    };
    if region.kind != RegionKind::Each
        || region.arm.is_some()
        || region.arms.len != 1
        || !p.theme.is_empty()
        || !p.handlers.is_empty()
        || !p.component_uses.is_empty()
        || !p.resources.is_empty()
        || p.slots.len() != 1
        || p.timers.is_empty()
        || !constant_list(p, region.subject)
        || observes_geometry(p)
    {
        return None;
    }
    let parent = region.parent?;
    let mut container = [false; 3];
    let mut leaf = false;
    for (i, node) in p.nodes.iter().enumerate() {
        let child = node.arm.is_some();
        let owner = i == parent.0 as usize;
        if node.node_type != NodeType::View as u8
            || node.surface.is_some()
            || (child && (leaf || node.parent.is_some()))
        {
            return None;
        }
        leaf |= child;
        let mut absolute = false;
        let mut seen = BTreeSet::new();
        for b in node.bindings.iter().map(|id| p.binding(id)) {
            if b.kind != BindingKind::Style || !seen.insert(b.id) {
                return None;
            }
            let literal = || crate::literal_value(p, &b);
            let keyword = |k| literal().and_then(|v| v.as_str().map(|s| s == k)) == Some(true);
            let style = StyleId::from_bit(b.id.into())?;
            if child && !matches!(style, Top | Left) && !Forest::invariant(&p.code_at(b.expr)) {
                return None;
            }
            match style {
                PositionType if child => absolute = keyword("absolute"),
                PositionType if owner => container[0] = keyword("relative"),
                OverflowX if owner => container[1] = keyword("hidden"),
                OverflowY if owner => container[2] = keyword("hidden"),
                Top | Left if child && b.written => (),
                Width | Height if child => (),
                Display | FlexDirection | Width | Height if !child && literal().is_some() => (),
                BackgroundColor
                | BorderRadiusTopLeft
                | BorderRadiusTopRight
                | BorderRadiusBottomLeft
                | BorderRadiusBottomRight => (),
                _ => return None,
            }
        }
        if child && !absolute {
            return None;
        }
    }
    (leaf && container == [true; 3]).then_some(())
}

fn pixel(n: f64) -> Option<i16> {
    ((n as i16) as f64 == n).then_some(n as i16)
}

fn position(fields: &[(Field, Option<Value>)]) -> Option<(i16, i16)> {
    let mut x = None;
    let mut y = None;
    let mut size = 0;
    for (field, value) in fields {
        if let Field::Style(prop, true) = *field {
            if prop == P::POSITION {
                continue;
            }
            let n = value.as_ref()?.as_number()?;
            match prop {
                P::LEFT => x = pixel(n),
                P::TOP => y = pixel(n),
                P::WIDTH | P::HEIGHT if n > 0. && n <= i16::MAX as f64 => size += 1,
                _ => return None,
            }
        }
    }
    (size == 2).then_some((x?, y?))
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    /// Offer the current placement to an effect-aware presenter after boot.
    pub fn project_positions(&mut self, name: impl Fn(SlotId) -> Option<u32>) -> Option<()> {
        eligible(&self.plan)?;
        let region = self.state.as_mut()?.region.as_mut()?;
        let rows = region.rows.as_ref()?.1.downcast_ref::<Rows>()?;
        let reads = &rows.kept.first()?.reads;
        if rows.projection.is_some() || rows.width != Some(1) || reads.len() != 1 || rows.duplicates
        {
            return None;
        }
        let mut bases = Vec::with_capacity(rows.kept.len());
        for k in &rows.kept {
            let [slot] = k.slots.as_slice() else {
                return None;
            };
            if !k.own || !k.nested.is_empty() || k.reads != *reads {
                return None;
            }
            let (x, y) = position(region.live.fields(*slot))?;
            bases.push((name(*slot)?, x, y));
        }
        let numbers = crate::links::forest(region.program::<SELECT>())
            .ok()
            .and_then(|forest| forest.retained_styles(rows.region, &self.plan))
            .map(|plan| plan.row_numbers(&self.plan))
            .unwrap_or_default();
        let rows = region.rows.as_mut()?.1.downcast_mut::<Rows>()?;
        rows.projection = Some(Box::new(Projection {
            bases,
            numbers,
            offsets: Vec::new(),
            revision: 0,
        }));
        Some(())
    }

    pub fn presentation_offsets(&self) -> Option<(u64, &[Position])> {
        let region = self.state.as_ref()?.region.as_ref()?;
        let rows = region.rows.as_ref()?.1.downcast_ref::<Rows>()?;
        let p = rows.projection.as_deref()?;
        Some((p.revision, &p.offsets))
    }
}

impl Rows {
    pub(super) fn offsets(&self, updates: &Refresh) -> Option<Vec<Position>> {
        let projection = self.projection.as_ref()?;
        if !updates.changed_reads.is_empty() {
            return None;
        }
        let mut offsets = Vec::with_capacity(projection.bases.len());
        let rows = updates.values.chunks_exact(updates.bindings.len());
        for (&(id, x, y), values) in projection.bases.iter().zip(rows) {
            // Invariant axes stay at their original solver coordinates.
            let (mut dx, mut dy) = (0, 0);
            for (&(_, field), &n) in updates.bindings.iter().zip(values) {
                match field {
                    Field::Style(P::LEFT, true) => dx = pixel(n)?.checked_sub(x)?,
                    Field::Style(P::TOP, true) => dy = pixel(n)?.checked_sub(y)?,
                    _ => return None,
                }
            }
            offsets.push((id, dx, dy));
        }
        Some(offsets)
    }
}

#[cfg(test)]
mod tests;
