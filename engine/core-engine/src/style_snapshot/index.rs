//! Immutable per-plan index shared across route/document snapshot projections (`LLP 1243.001` D3).
//!
//! Pre-sorts parent/arm children adjacency lists, indexes owned slots, caches decoded
//! `exact-core-eval` `Step` sequences per `Code` slice, and builds a string-field
//! lookup index for immutable static-data `List<Record>` derives.

use exact_core_eval::Step;
use exact_plan::bytecode::{instructions, Instruction};
use exact_plan::{
    ArmsId, Code, ComponentSlotsId, ComponentUsesId, NodesId, Opcode, Plan, RegionKind, RegionsId,
    SlotsId, Stdlib, Value,
};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) enum ChildItem {
    Node(NodesId),
    Region(RegionsId),
    Use(ComponentUsesId),
    Slot(ComponentSlotsId),
}

/// Flat CSR storage for sorted child lists per parent node or arm.
pub(super) struct ChildLists {
    offsets: Vec<u32>,
    items: Vec<ChildItem>,
}

impl ChildLists {
    fn from_entries(count: usize, mut entries: Vec<(u32, u32, ChildItem)>) -> Self {
        entries.sort_unstable_by_key(|&(owner, order, _)| (owner, order));
        let mut offsets = vec![0u32; count + 1];
        for &(owner, _, _) in &entries {
            offsets[owner as usize + 1] += 1;
        }
        for i in 1..=count {
            offsets[i] += offsets[i - 1];
        }
        let items = entries.into_iter().map(|(_, _, item)| item).collect();
        Self { offsets, items }
    }

    #[inline]
    pub(super) fn get(&self, idx: usize) -> &[ChildItem] {
        if idx + 1 >= self.offsets.len() {
            return &[];
        }
        &self.items[self.offsets[idx] as usize..self.offsets[idx + 1] as usize]
    }
}

/// Equality lookup in an immutable list of records.
#[derive(Clone)]
pub(super) struct Lookup {
    pub(super) list_derive_id: u32,
    field_idx: u32,
    first: bool,
    pub(super) key_steps: Rc<[Step]>,
}

#[inline]
pub(super) fn eval_literal(plan: &Plan, code: Code) -> Option<Value> {
    let raw = (1..=10).contains(&code.len).then(|| plan.code_at(code))?;
    let [op, rest @ .., ret] = &*raw else {
        return None;
    };
    if *ret != Opcode::Return as u8 {
        return None;
    }
    match (*op, rest) {
        (o, &[]) if o == Opcode::Unit as u8 => Some(Value::Unit),
        (o, &[]) if o == Opcode::None as u8 => Some(Value::NONE),
        (o, &[b]) if o == Opcode::Bool as u8 && b <= 1 => Some(Value::Bool(b != 0)),
        (o, &[a, b, c, d]) if o == Opcode::Str as u8 => plan
            .strings
            .get(u32::from_le_bytes([a, b, c, d]) as usize)
            .map(Value::str),
        (o, &[b0, b1, b2, b3, b4, b5, b6, b7]) if o == Opcode::Number as u8 => {
            Some(Value::Number(f64::from_le_bytes([
                b0, b1, b2, b3, b4, b5, b6, b7,
            ])))
        }
        _ => None,
    }
}

/// Shared immutable index over one compiled [`Plan`] for O(1) snapshot traversal and evaluation.
pub struct PlanIndex {
    pub(super) plan: Arc<Plan>,
    pub(super) root_children: Vec<ChildItem>,
    pub(super) children_by_parent: ChildLists,
    pub(super) children_by_arm: ChildLists,
    pub(super) each_by_parent: Vec<Option<RegionsId>>,
    pub(super) slots_by_owner: HashMap<ArmsId, Vec<SlotsId>>,
    derives: Vec<OnceCell<Option<Rc<[Step]>>>>,
    steps_by_code: RefCell<HashMap<(u32, u32), Rc<[Step]>>>,
    /// Immutable root derives (read no slots, resources, mutations, frames, or clock).
    pub(super) is_const_derive: Vec<bool>,
    /// Precomputed constant root derive values (populated lazily on first eval).
    pub(super) const_derives: RefCell<Vec<Option<Value>>>,
    /// Equality lookups keyed by `(code.offset, code.len)`.
    pub(super) lookups: HashMap<(u32, u32), Lookup>,
    #[cfg(test)]
    pub(super) groups: RefCell<HashMap<(u32, u32), Option<HashMap<String, Vec<usize>>>>>,
    #[cfg(not(test))]
    groups: RefCell<HashMap<(u32, u32), Option<HashMap<String, Vec<usize>>>>>,
}

impl PlanIndex {
    pub fn new(plan: Arc<Plan>) -> Self {
        let mut root_items = Vec::new();
        let mut parent_entries = Vec::with_capacity(plan.nodes.len());
        let mut arm_entries = Vec::new();
        let mut each_by_parent = vec![None; plan.nodes.len()];
        let mut push = |parent: Option<NodesId>, arm: Option<ArmsId>, order: u32, item| {
            if let Some(p) = parent {
                parent_entries.push((p.0, order, item));
            } else if let Some(a) = arm {
                arm_entries.push((a.0, order, item));
            } else {
                root_items.push((order, item));
            }
        };
        for (i, n) in plan.nodes.iter().enumerate() {
            push(n.parent, n.arm, n.order, ChildItem::Node(NodesId(i as u32)));
        }
        for (i, r) in plan.regions.iter().enumerate() {
            let rid = RegionsId(i as u32);
            if plan.is_component_region(rid) {
                continue;
            }
            if r.kind == RegionKind::Each {
                if let Some(p) = r.parent {
                    each_by_parent[p.0 as usize].get_or_insert(rid);
                }
            }
            push(r.parent, r.arm, r.order, ChildItem::Region(rid));
        }
        for (i, u) in plan.component_uses.iter().enumerate() {
            let item = ChildItem::Use(ComponentUsesId(i as u32));
            push(u.parent, u.arm, u.order, item);
        }
        for (i, sl) in plan.component_slots.iter().enumerate() {
            let item = ChildItem::Slot(ComponentSlotsId(i as u32));
            push(sl.parent, sl.arm, sl.order, item);
        }
        root_items.sort_unstable_by_key(|&(order, _)| order);
        let root_children = root_items.into_iter().map(|(_, item)| item).collect();
        let children_by_parent = ChildLists::from_entries(plan.nodes.len(), parent_entries);
        let children_by_arm = ChildLists::from_entries(plan.arms.len(), arm_entries);

        let mut slots_by_owner: HashMap<ArmsId, Vec<SlotsId>> = HashMap::new();
        for (i, s) in plan.slots.iter().enumerate() {
            if let Some(owner) = s.owner.filter(|_| s.init.len > 0) {
                slots_by_owner
                    .entry(owner)
                    .or_default()
                    .push(SlotsId(i as u32));
            }
        }

        let n = plan.derives.len();
        let mut derives = Vec::with_capacity(n);
        derives.resize_with(n, OnceCell::new);
        let mut is_const_derive = vec![false; n];
        let mut visit_state = vec![0u8; n];
        for i in 0..n {
            compute_const_derive(&plan, i, &mut is_const_derive, &mut visit_state);
        }
        let has_const = is_const_derive.iter().any(|&c| c);
        let lookups = if has_const {
            plan.derives
                .iter()
                .map(|d| d.body)
                .chain(plan.bindings.iter().map(|b| b.expr))
                .chain(plan.regions.iter().map(|r| r.subject))
                .filter_map(|c| {
                    Some((
                        (c.offset, c.len),
                        detect_lookup(&plan, c, &is_const_derive)?,
                    ))
                })
                .collect()
        } else {
            HashMap::new()
        };
        let const_derives_vec = if has_const { vec![None; n] } else { Vec::new() };
        Self {
            plan,
            root_children,
            children_by_parent,
            children_by_arm,
            each_by_parent,
            slots_by_owner,
            derives,
            steps_by_code: RefCell::new(HashMap::new()),
            is_const_derive,
            const_derives: RefCell::new(const_derives_vec),
            lookups,
            groups: RefCell::new(HashMap::new()),
        }
    }

    #[inline]
    pub(super) fn children(&self, parent: Option<NodesId>, arm: Option<ArmsId>) -> &[ChildItem] {
        if let Some(p) = parent {
            self.children_by_parent.get(p.0 as usize)
        } else if let Some(a) = arm {
            self.children_by_arm.get(a.0 as usize)
        } else {
            &self.root_children
        }
    }

    pub(super) fn derive_steps(&self, idx: usize) -> Option<Rc<[Step]>> {
        self.derives
            .get(idx)?
            .get_or_init(|| {
                let code = self.plan.derives.get(idx)?.body;
                (code.len > 0).then(|| self.steps(code).ok()).flatten()
            })
            .clone()
    }

    pub(super) fn steps(&self, code: Code) -> Result<Rc<[Step]>, String> {
        let key = (code.offset, code.len);
        if let Some(steps) = self.steps_by_code.borrow().get(&key) {
            return Ok(steps.clone());
        }
        let lowered: Rc<[Step]> = exact_core_eval::lower(&self.plan.code_at(code))?.into();
        self.steps_by_code.borrow_mut().insert(key, lowered.clone());
        Ok(lowered)
    }

    /// Both first-match and grouped lookups share the same ordered index (LLP 1243.001 D3).
    pub(super) fn lookup(&self, query: &Lookup, list: &Value, key: &str) -> Option<Value> {
        let Value::List(items) = list else {
            return None;
        };
        if !query.first && items.len() > exact_plan::bytecode::MAX_LIST_STEPS as usize {
            return None;
        }
        let mut cache = self.groups.borrow_mut();
        let entry = cache
            .entry((query.list_derive_id, query.field_idx))
            .or_insert_with(|| {
                let mut map = HashMap::<_, Vec<_>>::new();
                for (i, item) in items.iter().enumerate() {
                    let Value::Record(fields) = item else {
                        return None;
                    };
                    let name = fields.get(query.field_idx as usize)?.as_str()?;
                    map.entry(name.to_owned()).or_default().push(i);
                }
                Some(map)
            });
        let group = entry.as_ref()?.get(key).map_or(&[][..], Vec::as_slice);
        let mut matches = group.iter().map(|&i| items[i].clone());
        Some(if query.first {
            matches.next().map_or(Value::NONE, Value::some)
        } else if group.len() == items.len() {
            list.clone()
        } else {
            Value::list(matches.collect())
        })
    }
}

fn compute_const_derive(plan: &Plan, id: usize, memo: &mut [bool], state: &mut [u8]) -> bool {
    use Opcode as Op;
    if state[id] != 0 {
        return state[id] == 2 && memo[id];
    }
    state[id] = 1;
    let d = &plan.derives[id];
    let is_const = d.owner.is_none()
        && instructions(&plan.code_at(d.body)).all(|op| {
            op.is_ok_and(|inst| match inst.op {
                Op::LoadSlot | Op::LoadItem | Op::LoadIndex | Op::LoadBound | Op::LoadParam => {
                    false
                }
                Op::LoadResource
                | Op::PendingResource
                | Op::FailedResource
                | Op::FailureResource
                | Op::CurrentResource => false,
                Op::HasMoreResource
                | Op::CappedResource
                | Op::PendingMoreResource
                | Op::FailedMoreResource
                | Op::FailureMoreResource => false,
                Op::PendingMutation
                | Op::FailedMutation
                | Op::FailureMutation
                | Op::Command
                | Op::NativeProps => false,
                Op::Call => inst.args[0] as u32 != Stdlib::PerformanceNow as u32,
                Op::LoadDerive => {
                    let child = inst.args[0] as usize;
                    child < memo.len() && compute_const_derive(plan, child, memo, state)
                }
                _ => true,
            })
        });
    memo[id] = is_const;
    state[id] = 2;
    is_const
}

/// Recognize an equality filter with an optional First on its result.
fn detect_lookup(plan: &Plan, code: Code, is_const_derive: &[bool]) -> Option<Lookup> {
    if code.len < 6 {
        return None;
    }
    let raw = plan.code_at(code);
    if raw.first() != Some(&(Opcode::LoadDerive as u8)) {
        return None;
    }
    // Only a load followed by a filter can be a lookup. Leave literal data in the plan.
    let mut body = instructions(&raw);
    let load = body.next()?.ok().filter(|i| i.op == Opcode::LoadDerive)?;
    let list_derive_id = load.args[0] as u32;
    let filter = body.next()?.ok().filter(|i| {
        i.op == Opcode::Filter
            && *is_const_derive
                .get(list_derive_id as usize)
                .unwrap_or(&false)
    })?;
    let ops = body.collect::<Result<Vec<_>, _>>().ok()?;
    let (predicate, tail) =
        ops.split_at(ops.iter().position(|op| op.pc == filter.args[0] as usize)?);
    fn strip_ret(s: &[Instruction]) -> &[Instruction] {
        match s {
            [b @ .., last] if last.op == Opcode::Return => b,
            _ => s,
        }
    }
    let first = match strip_ret(tail) {
        [] if !tail.is_empty() => false,
        [call] if call.op == Opcode::Call && call.args[0] == Stdlib::First as u64 => true,
        _ => return None,
    };
    let (eq, operands) = strip_ret(predicate).split_last()?;
    if eq.op != Opcode::Eq {
        return None;
    }
    let item_field = |local: &Instruction, field: &Instruction| {
        local.op == Opcode::LoadLocal && local.args[0] == 0 && field.op == Opcode::Field
    };
    let (field, key_slice, end_pc) = match operands {
        [local, field, key @ ..] if item_field(local, field) => (field, key, eq.pc),
        [key @ .., local, field] if item_field(local, field) => (field, key, local.pc),
        _ => return None,
    };
    let start_pc = key_slice.first()?.pc;
    // A grouped lookup needs a row key that consumes no nested list fuel.
    use Opcode as Op;
    if !key_slice.iter().all(|i| match i.op {
        Op::LoadItem | Op::Field => true,
        Op::LoadLocal | Op::BindLocal | Op::DropLocal | Op::Return => false,
        Op::Jump | Op::JumpIfFalse | Op::JumpIfNone | Op::Map | Op::Filter => false,
        _ => first,
    }) {
        return None;
    }
    let mut key_bytes = raw[start_pc..end_pc].to_vec();
    key_bytes.push(Opcode::Return as u8);
    Some(Lookup {
        first,
        list_derive_id,
        field_idx: field.args[0] as u32,
        key_steps: exact_core_eval::lower(&key_bytes).ok()?.into(),
    })
}
