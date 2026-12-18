//! A direct, stateless style leaf keeps the fields whose only inputs
//! are its unchanged item and position in the collection (LLP 1190 C9.2).
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

pub struct Styles<'a> {
    region: u32,
    fields: &'a [(Field, (BindingsId, Body))],
    dynamic: Vec<usize>,
    scratch: exact_core_eval::Scratch,
}

impl Forest {
    /// True if only the item and its ordinal can affect a field.
    pub fn invariant(body: &[u8]) -> bool {
        use Opcode::*;
        let mut r = exact_plan::bytes::Reader::new(body);
        while let Ok((op, arg)) = exact_core_eval::instruction(&mut r) {
            match op {
                Number | Str | Bool | None | Unit | Field | Add | Sub | Mul | Div | Neg | Rem => (),
                LoadItem | LoadIndex if arg[0] == 0 => (),
                Return => return r.is_empty(),
                _ => return false,
            }
        }
        false
    }

    pub fn retained_styles(&self, region: u32, p: &Plan) -> Option<Styles<'_>> {
        let arm = p.regions.get(region as usize)?.arms.iter().next()?.0;
        let [(_, Site::Node(id))] = self.tree.children(Group::Arm(arm)) else {
            return None;
        };
        if self.scoped(arm as usize)
            || !self.tree.children(Group::Node(*id)).is_empty()
            || !p.node(NodesId(*id)).handlers.is_empty()
            || !p.theme.is_empty()
        {
            return None;
        }
        let fields = self.nodes.fields(*id)?;
        let mut dynamic = Vec::new();
        let mut layout = false;
        for (i, (field, (bid, _))) in fields.iter().enumerate() {
            if !matches!(field, Field::Style(..) | Field::HostStyle(_)) {
                return None;
            }
            if !Self::invariant(p.code(p.binding(*bid).expr)) {
                layout |= matches!(field, Field::Style(..));
                dynamic.push(i);
            }
        }
        layout.then_some(Styles {
            region,
            fields,
            dynamic,
            scratch: exact_core_eval::Scratch::default(),
        })
    }
}

impl Styles<'_> {
    /// Prepare once when a presenter requests projected positions.
    pub fn row_numbers(&self, p: &Plan) -> Vec<(BindingsId, exact_core_eval::RowNumber)> {
        self.dynamic
            .iter()
            .filter_map(|&i| {
                let (id, body) = &self.fields[i].1;
                let number = exact_core_eval::row_number(p.code(p.binding(*id).expr), body)?;
                Some((*id, number))
            })
            .collect()
    }

    /// Projection setup preserves field order and skips unsupported bindings.
    pub fn prepared(&self, numbers: &[(BindingsId, exact_core_eval::RowNumber)]) -> bool {
        let bindings = self.dynamic.iter().map(|&i| (self.fields[i].1).0);
        !numbers.is_empty() && bindings.eq(numbers.iter().map(|n| n.0))
    }

    /// A complete projection has one prepared expression per binding, in order.
    pub fn refresh_numbers<'a>(
        &self,
        p: &Plan,
        scope: &mut dyn Scope,
        items: impl Iterator<Item = &'a Value>,
        numbers: &[(BindingsId, exact_core_eval::RowNumber)],
        values: &mut Vec<f64>,
    ) -> Result<bool, Trap> {
        let mut frame = super::super::Item::row(scope, Some(self.region), &Value::Unit, 0);
        for (index, item) in items.enumerate() {
            frame.index = Some(index);
            frame.value = Some(item);
            for (bid, number) in numbers {
                let value =
                    number(p, &mut frame, item).map_err(|e| e.at(ReadSite::Binding(*bid)))?;
                let Value::Number(n) = value else {
                    return Ok(false);
                };
                values.push(f64::from_bits(exact_core_eval::held_bits(n)));
            }
        }
        Ok(true)
    }

    /// Numeric changes preserve the receipt for the row's rendered bytes.
    /// A different representation needs the ordinary render and budget check.
    /// Only a projection with every binding prepared can omit the prior fields.
    pub fn refresh(
        &mut self,
        p: &Plan,
        scope: &mut dyn Scope,
        item: &Value,
        index: usize,
        fields: Option<&[(Field, Option<Value>)]>,
        values: &mut Vec<f64>,
        numbers: &[(BindingsId, exact_core_eval::RowNumber)],
    ) -> Result<bool, Trap> {
        if fields.is_some_and(|f| f.len() != self.fields.len()) {
            return Ok(false);
        }
        let mut frame = super::super::Item::row(scope, Some(self.region), item, index);
        for &i in &self.dynamic {
            let (field, (bid, body)) = &self.fields[i];
            if fields.is_some_and(|f| f[i].0 != *field || !matches!(f[i].1, Some(Value::Number(_))))
            {
                return Ok(false);
            }
            let value = match numbers.iter().find(|(id, _)| id == bid) {
                Some((_, number)) => number(p, &mut frame, item),
                None => self.scratch.run(body, p, &mut frame),
            }
            .map_err(|e| e.at(ReadSite::Binding(*bid)))?;
            let Value::Number(number) = exact_core_eval::one_nan(value) else {
                return Ok(false);
            };
            values.push(number);
        }
        Ok(true)
    }

    /// The order of the numbers appended by each successful refresh.
    pub fn bindings(&self) -> impl ExactSizeIterator<Item = (usize, Field)> + '_ {
        self.dynamic.iter().map(|&i| (i, self.fields[i].0))
    }
}

/// One dynamic host-style binding inside a [`LeafBindingPlan`].
#[derive(Clone, Copy)]
pub struct LeafBinding {
    decl_index: usize,
    /// Position of this binding in the row's stored `Instances::fields` slice.
    pub field_index: usize,
    pub field: Field,
    /// True when [`Forest::append`] reuses the immediately preceding binding's
    /// value without re-evaluating or charging `budget` again.
    pub reuses_previous: bool,
}

/// Pre-validated dynamic host-style bindings for a leaf declaration inside a keyed region.
pub struct LeafBindingPlan {
    declaration: u32,
    branch_regions: Vec<u32>,
    pub stored_len: usize,
    pub primary_count: usize,
    pub bindings: Vec<LeafBinding>,
}

impl Forest {
    /// Pre-validated leaf binding plan for a single declaration inside a keyed region.
    pub fn prepare_leaf_plan(
        &self,
        region: u32,
        declaration: u32,
        p: &Plan,
    ) -> Option<LeafBindingPlan> {
        if self.stateful
            || !p.theme.is_empty()
            || !self.tree.children(Group::Node(declaration)).is_empty()
        {
            return None;
        }
        let arm = p.regions.get(region as usize)?.arms.iter().next()?.0;
        if self.scoped(arm as usize) {
            return None;
        }
        let mut group = Group::Arm(arm);
        let mut branch_regions = Vec::new();
        loop {
            let [(_, site)] = self.tree.children(group) else {
                return None;
            };
            match *site {
                Site::Node(id) if id == declaration => break,
                Site::Branch(branch_region) => {
                    let r = &p.regions[branch_region as usize];
                    if r.kind != RegionKind::When || code_reads_external(p.code(r.subject)) {
                        return None;
                    }
                    let next = r
                        .arms
                        .iter()
                        .find(|a| self.arm_contains_node(p, Group::Arm(a.0), declaration))?
                        .0;
                    if self.scoped(next as usize) {
                        return None;
                    }
                    branch_regions.push(branch_region);
                    group = Group::Arm(next);
                }
                _ => return None,
            }
        }
        let fields = self.nodes.fields(declaration)?;
        let (mut bindings, mut stored_len, mut primary_count, mut last_expr) =
            (Vec::new(), 0usize, 0usize, None);
        for (decl_index, (field, (bid, _))) in fields.iter().enumerate() {
            let expr = p.binding(*bid).expr;
            let is_stored = !field.unsets_on_refusal();
            let reuses_previous = is_stored && last_expr == Some(expr);
            if is_stored && !reuses_previous {
                last_expr = Some(expr);
            }
            let field_index = stored_len;
            stored_len += usize::from(is_stored);
            if is_literal_code(p.code(expr)) {
                continue;
            }
            if !matches!(field, Field::HostStyle(_)) {
                return None;
            }
            primary_count += usize::from(!reuses_previous);
            bindings.push(LeafBinding {
                decl_index,
                field_index,
                field: *field,
                reuses_previous,
            });
        }
        Some(LeafBindingPlan {
            declaration,
            branch_regions,
            stored_len,
            primary_count,
            bindings,
        })
    }

    /// Evaluate a pre-validated [`LeafBindingPlan`] for one occurrence, appending one
    /// value per distinct dynamic expression to `out` and charging each evaluated
    /// expression against `base_budget`. Returns `Ok(None)` when the precharged budget
    /// exceeds `MAX_STRING` so the caller can fall back to ordinary declaration-order
    /// rendering for exact failing-binding attribution.
    #[allow(clippy::too_many_arguments)]
    pub fn run_leaf_plan(
        &self,
        region: u32,
        plan: &LeafBindingPlan,
        context: &Context<Value>,
        p: &Plan,
        scope: &mut dyn Scope,
        scratch: &mut exact_core_eval::Scratch,
        item: &Value,
        index: usize,
        base_budget: usize,
        out: &mut Vec<Value>,
    ) -> Result<Option<usize>, Trap> {
        let fields = self.nodes.fields(plan.declaration).unwrap();
        fn eval_nested_when(
            branches: &[u32],
            plan: (&[LeafBinding], &[(Field, (BindingsId, Body))], &Plan),
            scope: &mut dyn Scope,
            scratch: &mut exact_core_eval::Scratch,
            budget: &mut Budget,
            out: &mut Vec<Value>,
        ) -> Result<bool, Trap> {
            if let Some((&branch_region, rest)) = branches.split_first() {
                let mut inner = super::super::Item {
                    region: Some(branch_region),
                    value: None,
                    index: None,
                    outer: scope,
                    context: Default::default(),
                    initializing: Default::default(),
                    track_owned: false,
                    track: None,
                };
                return eval_nested_when(rest, plan, &mut inner, scratch, budget, out);
            }
            let (bindings, fields, p) = plan;
            for binding in bindings.iter().filter(|b| !b.reuses_previous) {
                let (_, (bid, body)) = &fields[binding.decl_index];
                let v = scratch
                    .run(body, p, scope)
                    .map_err(|e| e.at(ReadSite::Binding(*bid)))?;
                if budget.charge(v.text_len(), body).is_err() {
                    return Ok(false);
                }
                out.push(exact_core_eval::one_nan(v));
            }
            Ok(true)
        }
        let mut budget = Budget(base_budget);
        let mut frame = super::super::Item {
            context: context.clone(),
            ..super::super::Item::row(scope, Some(region), item, index)
        };
        let fits = eval_nested_when(
            &plan.branch_regions,
            (&plan.bindings, fields, p),
            &mut frame,
            scratch,
            &mut budget,
            out,
        )
        .map_err(|e| e.at(ReadSite::Region(region)))?;
        Ok(fits.then_some(budget.0))
    }

    fn arm_contains_node(&self, p: &Plan, group: Group, target: u32) -> bool {
        for (_, site) in self.tree.children(group) {
            match *site {
                Site::Node(id) if id == target => return true,
                Site::Branch(branch_region) => {
                    if let Some(r) = p.regions.get(branch_region as usize) {
                        for a in r.arms.iter() {
                            if self.arm_contains_node(p, Group::Arm(a.0), target) {
                                return true;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        false
    }
}

fn code_reads_external(code: &[u8]) -> bool {
    let mut r = exact_plan::bytes::Reader::new(code);
    while let Ok((op, _)) = exact_core_eval::instruction(&mut r) {
        if matches!(
            op,
            Opcode::LoadSlot
                | Opcode::LoadDerive
                | Opcode::LoadResource
                | Opcode::PendingResource
                | Opcode::FailedResource
                | Opcode::FailureResource
                | Opcode::CurrentResource
                | Opcode::HasMoreResource
                | Opcode::CappedResource
                | Opcode::PendingMoreResource
                | Opcode::FailedMoreResource
                | Opcode::FailureMoreResource
                | Opcode::PendingMutation
                | Opcode::FailedMutation
                | Opcode::FailureMutation
                | Opcode::Call
        ) {
            return true;
        }
        if op == Opcode::Return {
            break;
        }
    }
    false
}
