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
use std::cell::RefCell;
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

/// Equality lookup in an immutable list of records.
#[derive(Clone)]
pub(super) struct Lookup {
    pub(super) list_derive_id: u32,
    field_idx: u32,
    first: bool,
    pub(super) key_steps: Rc<[Step]>,
}

/// Shared immutable index over one compiled [`Plan`] for O(1) snapshot traversal and evaluation.
pub struct PlanIndex {
    pub(super) plan: Arc<Plan>,
    pub(super) root_children: Vec<ChildItem>,
    pub(super) children_by_parent: Vec<Vec<ChildItem>>,
    pub(super) children_by_arm: Vec<Vec<ChildItem>>,
    pub(super) each_by_parent: Vec<Option<RegionsId>>,
    pub(super) slots_by_owner: HashMap<ArmsId, Vec<SlotsId>>,
    pub(super) derives: Vec<Option<Rc<[Step]>>>,
    pub(super) steps_by_code: HashMap<(u32, u32), Rc<[Step]>>,
    /// Immutable root derives (read no slots, resources, mutations, frames, or clock).
    pub(super) is_const_derive: Vec<bool>,
    /// Precomputed constant root derive values (populated lazily on first eval).
    pub(super) const_derives: RefCell<Vec<Option<Value>>>,
    /// Equality lookups keyed by `(code.offset, code.len)`.
    pub(super) lookups: HashMap<(u32, u32), Lookup>,
    /// Source positions in each group keep duplicates in declaration order.
    groups: RefCell<HashMap<(u32, u32), Option<HashMap<String, Vec<usize>>>>>,
}

impl PlanIndex {
    pub fn new(plan: Arc<Plan>) -> Self {
        let mut root_items: Vec<(u32, ChildItem)> = Vec::new();
        let mut by_parent: Vec<Vec<(u32, ChildItem)>> = vec![Vec::new(); plan.nodes.len()];
        let mut by_arm: Vec<Vec<(u32, ChildItem)>> = vec![Vec::new(); plan.arms.len()];
        let mut each_by_parent: Vec<Option<RegionsId>> = vec![None; plan.nodes.len()];

        for (i, n) in plan.nodes.iter().enumerate() {
            let item = (n.order, ChildItem::Node(NodesId(i as u32)));
            if let Some(p) = n.parent {
                by_parent[p.0 as usize].push(item);
            } else if let Some(a) = n.arm {
                by_arm[a.0 as usize].push(item);
            } else {
                root_items.push(item);
            }
        }
        for (i, r) in plan.regions.iter().enumerate() {
            let rid = RegionsId(i as u32);
            if plan.is_component_region(rid) {
                continue;
            }
            if r.kind == RegionKind::Each {
                if let Some(p) = r.parent {
                    if each_by_parent[p.0 as usize].is_none() {
                        each_by_parent[p.0 as usize] = Some(rid);
                    }
                }
            }
            let item = (r.order, ChildItem::Region(rid));
            if let Some(p) = r.parent {
                by_parent[p.0 as usize].push(item);
            } else if let Some(a) = r.arm {
                by_arm[a.0 as usize].push(item);
            } else {
                root_items.push(item);
            }
        }
        for (i, u) in plan.component_uses.iter().enumerate() {
            let item = (u.order, ChildItem::Use(ComponentUsesId(i as u32)));
            if let Some(p) = u.parent {
                by_parent[p.0 as usize].push(item);
            } else if let Some(a) = u.arm {
                by_arm[a.0 as usize].push(item);
            } else {
                root_items.push(item);
            }
        }
        for (i, sl) in plan.component_slots.iter().enumerate() {
            let item = (sl.order, ChildItem::Slot(ComponentSlotsId(i as u32)));
            if let Some(p) = sl.parent {
                by_parent[p.0 as usize].push(item);
            } else if let Some(a) = sl.arm {
                by_arm[a.0 as usize].push(item);
            } else {
                root_items.push(item);
            }
        }

        let finish = |mut items: Vec<(u32, ChildItem)>| -> Vec<ChildItem> {
            items.sort_by_key(|(order, _)| *order);
            items.into_iter().map(|(_, item)| item).collect()
        };
        let root_children = finish(root_items);
        let children_by_parent = by_parent.into_iter().map(finish).collect();
        let children_by_arm = by_arm.into_iter().map(finish).collect();

        let mut slots_by_owner: HashMap<ArmsId, Vec<SlotsId>> = HashMap::new();
        for (i, s) in plan.slots.iter().enumerate() {
            if let Some(owner) = s.owner {
                if s.init.len > 0 {
                    slots_by_owner
                        .entry(owner)
                        .or_default()
                        .push(SlotsId(i as u32));
                }
            }
        }

        let mut steps_by_code: HashMap<(u32, u32), Rc<[Step]>> = HashMap::new();
        let mut cache_code = |code: Code| -> Option<Rc<[Step]>> {
            if code.len == 0 {
                return None;
            }
            let key = (code.offset, code.len);
            if let Some(existing) = steps_by_code.get(&key) {
                return Some(existing.clone());
            }
            let lowered: Rc<[Step]> = exact_core_eval::lower(&plan.code_at(code)).ok()?.into();
            steps_by_code.insert(key, lowered.clone());
            Some(lowered)
        };

        let derives: Vec<Option<Rc<[Step]>>> = plan
            .derives
            .iter()
            .map(|row| cache_code(row.body))
            .collect();
        for s in &plan.slots {
            cache_code(s.init);
        }
        for r in &plan.regions {
            cache_code(r.subject);
            cache_code(r.key);
        }
        for b in plan.bindings.iter() {
            cache_code(b.expr);
        }
        for a in &plan.args {
            cache_code(a.expr);
        }

        let n = plan.derives.len();
        let mut is_const_derive = vec![false; n];
        let mut visit_state = vec![0u8; n];
        for i in 0..n {
            compute_const_derive(&plan, i, &mut is_const_derive, &mut visit_state);
        }
        let lookups = plan
            .derives
            .iter()
            .map(|d| d.body)
            .chain(plan.bindings.iter().map(|b| b.expr))
            .chain(plan.regions.iter().map(|r| r.subject))
            .filter_map(|code| {
                let query = detect_lookup(&plan, code, &is_const_derive)?;
                Some(((code.offset, code.len), query))
            })
            .collect();
        let const_derives = RefCell::new(vec![None; n]);
        Self {
            plan,
            root_children,
            children_by_parent,
            children_by_arm,
            each_by_parent,
            slots_by_owner,
            derives,
            steps_by_code,
            is_const_derive,
            const_derives,
            lookups,
            groups: RefCell::new(HashMap::new()),
        }
    }

    pub(super) fn children(&self, parent: Option<NodesId>, arm: Option<ArmsId>) -> &[ChildItem] {
        if let Some(p) = parent {
            self.children_by_parent
                .get(p.0 as usize)
                .map_or(&[], Vec::as_slice)
        } else if let Some(a) = arm {
            self.children_by_arm
                .get(a.0 as usize)
                .map_or(&[], Vec::as_slice)
        } else {
            &self.root_children
        }
    }

    pub(super) fn steps(&self, code: Code) -> Result<Rc<[Step]>, String> {
        if let Some(steps) = self.steps_by_code.get(&(code.offset, code.len)) {
            return Ok(steps.clone());
        }
        Ok(exact_core_eval::lower(&self.plan.code_at(code))?.into())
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
    if state[id] == 2 {
        return memo[id];
    }
    if state[id] == 1 {
        return false;
    }
    state[id] = 1;
    let d = &plan.derives[id];
    if d.owner.is_some() {
        memo[id] = false;
        state[id] = 2;
        return false;
    }
    let mut is_const = true;
    for op in instructions(&plan.code_at(d.body)) {
        let Ok(inst) = op else {
            is_const = false;
            break;
        };
        match inst.op {
            Opcode::LoadSlot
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
            | Opcode::LoadItem
            | Opcode::LoadIndex
            | Opcode::LoadBound
            | Opcode::LoadParam
            | Opcode::Command
            | Opcode::NativeProps => {
                is_const = false;
                break;
            }
            Opcode::Call if inst.args[0] as u32 == Stdlib::PerformanceNow as u32 => {
                is_const = false;
                break;
            }
            Opcode::LoadDerive => {
                let child = inst.args[0] as usize;
                if child >= memo.len() || !compute_const_derive(plan, child, memo, state) {
                    is_const = false;
                    break;
                }
            }
            _ => {}
        }
    }
    memo[id] = is_const;
    state[id] = 2;
    is_const
}

/// Recognize an equality filter with an optional First on its result.
fn detect_lookup(plan: &Plan, code: Code, is_const_derive: &[bool]) -> Option<Lookup> {
    let raw = plan.code_at(code);
    // Only a load followed by a filter can be a lookup. Leave literal data in the plan.
    let mut body = instructions(&raw);
    let load = body.next()?.ok()?;
    if load.op != Opcode::LoadDerive {
        return None;
    }
    let list_derive_id = load.args[0] as u32;
    let filter = body.next()?.ok()?;
    if filter.op != Opcode::Filter || !*is_const_derive.get(list_derive_id as usize)? {
        return None;
    }
    let ops = body.collect::<Result<Vec<_>, _>>().ok()?;
    let end = ops.iter().position(|op| op.pc == filter.args[0] as usize)?;
    let (predicate, tail) = ops.split_at(end);
    let first = match without_return(tail) {
        [] if !tail.is_empty() => false,
        [call] if call.op == Opcode::Call && call.args[0] == Stdlib::First as u64 => true,
        _ => return None,
    };
    fn without_return(ops: &[Instruction]) -> &[Instruction] {
        match ops {
            [body @ .., last] if last.op == Opcode::Return => body,
            _ => ops,
        }
    }
    let predicate = without_return(predicate);
    let (eq, operands) = predicate.split_last()?;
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
    let field_idx = field.args[0] as u32;
    let start_pc = key_slice.first()?.pc;
    // A grouped lookup needs a row key that consumes no nested list fuel.
    if !key_slice.iter().all(|i| match i.op {
        Opcode::LoadItem | Opcode::Field => true,
        Opcode::LoadLocal
        | Opcode::BindLocal
        | Opcode::DropLocal
        | Opcode::Jump
        | Opcode::JumpIfFalse
        | Opcode::JumpIfNone
        | Opcode::Map
        | Opcode::Filter
        | Opcode::Return => false,
        _ => first,
    }) {
        return None;
    }
    let mut key_bytes = raw[start_pc..end_pc].to_vec();
    key_bytes.push(Opcode::Return as u8);
    let key_steps: Rc<[Step]> = exact_core_eval::lower(&key_bytes).ok()?.into();
    Some(Lookup {
        first,
        list_derive_id,
        field_idx,
        key_steps,
    })
}

#[test]
fn blog_lookup_uses_the_article_slug() {
    let path = std::path::Path::new("../../apps/web-fixture/static-blog/app.contract");
    let (plan, _) = contract::compile_path_mapped(path).unwrap();
    let index = Rc::new(PlanIndex::new(Arc::new(plan)));
    let view =
        super::project_static_snapshot_indexed(&index, "/articles/layout-solvers", None, &[])
            .unwrap();
    assert!(view.journal().next().is_none());
    assert!(index.groups.borrow().values().any(|rows| {
        rows.as_ref()
            .is_some_and(|m| m.contains_key("layout-solvers"))
    }));
}

#[test]
fn filtering_by_outer_key_keeps_equal_rows_in_source_order() {
    let source = r#"type Ticket = {
  id: number,
  team: string,
}
component App:
  derive tickets = range(3).map(i => Ticket(id=i, team=`team-${i % 2}`))
  view:
    column:
      for team in ["team-0", "missing"] key=team:
        for t in tickets.filter(t => t.team == team) key=t.id:
          text t.team testId=`ticket-${t.id}`
"#;
    let index = Rc::new(PlanIndex::new(Arc::new(contract::compile(source).unwrap())));
    let view = super::project_static_snapshot_indexed(&index, "/", None, &[]).unwrap();
    assert!(!index.groups.borrow().is_empty());
    let tickets = ["ticket-0", "ticket-2"].map(|id| view.find_views_by_test_id(id)[0]);
    assert_eq!(view.view_node(view.roots()[0]).unwrap().children(), tickets);
}
