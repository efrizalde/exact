use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use crate::plan::Plan;
use exact_diag::Diagnostic;
use exact_plan::bytecode::{instructions, Instruction};
use exact_plan::{ArmsId, Code, NodesId, Opcode, Operand, RegionKind, Stdlib, TypeKind, TypesId};

use crate::{
    diagnostic::{refusal, STATIC},
    provenance,
};

pub(crate) fn admit(
    plan: &Plan,
    map: &contract::SourceMap,
    app: &Path,
    query_snapshot: bool,
) -> Result<(), Box<Diagnostic>> {
    match first_read(plan, query_snapshot) {
        Some((input, site)) => Err(reject(input, site, map, app).into()),
        None => Ok(()),
    }
}

pub(crate) type Input = (&'static str, Option<usize>);

pub(crate) fn first_read(plan: &Plan, query_snapshot: bool) -> Option<Input> {
    *plan.facts.url_input[usize::from(query_snapshot)].get_or_init(|| {
        let mut analyzer = Analyzer::new(plan, query_snapshot);
        for (site, node) in plan.nodes.iter().enumerate() {
            let arm = crate::projection::enclosing_arm(plan, NodesId(site as u32));
            for binding in node.bindings.iter() {
                if let Some(input) = analyzer.reads(plan.binding(binding).expr, arm) {
                    return Some((input, Some(site)));
                }
            }
        }
        for (index, region) in plan.regions.iter().enumerate() {
            let arm = crate::projection::enclosing_region_arm(plan, region);
            for code in [region.subject, region.key] {
                if let Some(input) = analyzer.reads(code, arm) {
                    let dependent = plan.nodes.iter().position(|node| {
                        node.arm
                            .is_some_and(|arm| plan.arms[arm.0 as usize].region.0 as usize == index)
                    });
                    return Some((input, dependent));
                }
            }
        }
        None
    })
}

fn reject(input: &str, site: Option<usize>, map: &contract::SourceMap, app: &Path) -> Diagnostic {
    let owner = site.map_or_else(|| "A region".into(), |site| format!("Node {site}"));
    let mut d = refusal(
        STATIC,
        format!("{owner} needs URL {input} binding lowering"),
        "Remove the URL-dependent binding, or use an emitter with query and fragment lowering",
    );
    if let Some(site) = site {
        match provenance::range(map, site, app) {
            Ok(range) => d.range = Some(range),
            Err(e) => d.message.push_str(&format!("; {e}")),
        }
    }
    d
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AbsTy {
    Known(TypesId),
    OptKnown(TypesId),
    NonEntry,
    Unknown,
}

fn join_ty(a: AbsTy, b: AbsTy) -> AbsTy {
    if a == b {
        a
    } else {
        AbsTy::Unknown
    }
}

struct Analyzer<'a, 'b> {
    plan: &'a Plan<'b>,
    entry_types: BTreeSet<u32>,
    unique_entry: Option<TypesId>,
    location_fields: BTreeMap<u16, &'static str>,
    query_snapshot: bool,
    pending: Vec<(Code, Option<ArmsId>)>,
    visited: BTreeSet<(u32, u32, Option<ArmsId>)>,
}

impl<'a, 'b> Analyzer<'a, 'b> {
    fn new(plan: &'a Plan<'b>, query_snapshot: bool) -> Self {
        let entry_types: BTreeSet<u32> = plan
            .types
            .iter()
            .enumerate()
            .filter(|(_, ty)| plan.str(ty.name) == "Entry")
            .map(|(index, _)| index as u32)
            .collect();
        let unique_entry =
            (entry_types.len() == 1).then(|| TypesId(*entry_types.iter().next().unwrap()));
        let mut location_fields = BTreeMap::new();
        for ty in plan.types.iter().filter(|ty| plan.str(ty.name) == "Entry") {
            for (index, field) in ty.fields.iter().enumerate() {
                match plan.str(plan.fields[field.0 as usize].name) {
                    "fragment" => {
                        location_fields.insert(index as u16, "fragment");
                    }
                    "url" if !query_snapshot => {
                        location_fields.insert(index as u16, "url");
                    }
                    _ => {}
                }
            }
        }
        Self {
            plan,
            entry_types,
            unique_entry,
            location_fields,
            query_snapshot,
            pending: Vec::new(),
            visited: BTreeSet::new(),
        }
    }

    fn resolve_frame(&mut self, arm: Option<ArmsId>, depth: u64, expected: RegionKind) -> AbsTy {
        let mut row = arm;
        for _ in 0..depth {
            row = row.and_then(|arm| {
                crate::projection::enclosing_region_arm(
                    self.plan,
                    self.plan.region(self.plan.arm(arm).region),
                )
            });
        }
        let Some(region) = row
            .map(|arm| self.plan.region(self.plan.arm(arm).region))
            .filter(|region| region.kind == expected)
        else {
            return AbsTy::Unknown;
        };
        let outer = crate::projection::enclosing_region_arm(self.plan, region);
        let subject_ty = self.infer_code(region.subject, outer);
        match subject_ty {
            AbsTy::Known(ty) => {
                let row = self.plan.type_(ty);
                let ok = match expected {
                    RegionKind::Each => row.kind == TypeKind::List,
                    RegionKind::Match => row.kind == TypeKind::Option,
                    _ => false,
                };
                if ok {
                    row.elem.map_or(AbsTy::Unknown, AbsTy::Known)
                } else {
                    AbsTy::Unknown
                }
            }
            AbsTy::OptKnown(ty) if expected == RegionKind::Match => AbsTy::Known(ty),
            _ => AbsTy::Unknown,
        }
    }

    fn infer_code(&mut self, code: Code, arm: Option<ArmsId>) -> AbsTy {
        let Ok(insns) = instructions(self.plan.code(code)).collect::<Result<Vec<_>, _>>() else {
            return AbsTy::Unknown;
        };
        self.analyze_range(&insns, 0, insns.len(), &[], arm, false)
            .unwrap_or(AbsTy::Unknown)
    }

    // Stop at the first refusal. A fully visited body is safe to skip in the same arm.
    fn reads(&mut self, code: Code, arm: Option<ArmsId>) -> Option<&'static str> {
        self.pending.push((code, arm));
        while let Some((body, arm)) = self.pending.pop() {
            if self.visited.insert((body.offset, body.len, arm)) {
                if let Err(input) = self.analyze_body(body, arm) {
                    return Some(input);
                }
            }
        }
        None
    }

    fn analyze_body(&mut self, code: Code, arm: Option<ArmsId>) -> Result<(), &'static str> {
        let Ok(insns) = instructions(self.plan.code(code)).collect::<Result<Vec<_>, _>>() else {
            return Err("query or fragment");
        };
        self.analyze_range(&insns, 0, insns.len(), &[], arm, true)?;
        Ok(())
    }

    fn analyze_range(
        &mut self,
        insns: &[Instruction],
        start: usize,
        end: usize,
        init_locals: &[AbsTy],
        arm: Option<ArmsId>,
        check_reads: bool,
    ) -> Result<AbsTy, &'static str> {
        if start >= end {
            return Ok(AbsTy::Unknown);
        }
        let target = |pc: u64| insns.binary_search_by_key(&(pc as usize), |i| i.pc);
        let len = end - start;
        let mut states: Vec<Option<(Vec<AbsTy>, Vec<AbsTy>)>> = vec![None; len];
        states[0] = Some((Vec::new(), init_locals.to_vec()));
        // Each work item carries the lowest pending instruction index through that item.
        let mut worklist = vec![(start, start)];
        let mut result: Option<AbsTy> = None;

        let join_edge = |states: &mut Vec<Option<(Vec<AbsTy>, Vec<AbsTy>)>>,
                         worklist: &mut Vec<(usize, usize)>,
                         target: usize,
                         in_stack: Vec<AbsTy>,
                         in_locals: Vec<AbsTy>| {
            if target < start || target >= end {
                return;
            }
            let slot = &mut states[target - start];
            match slot {
                None => *slot = Some((in_stack, in_locals)),
                Some((cur_stack, cur_locals)) => {
                    let mut changed = false;
                    for (cur, incoming) in [(cur_stack, in_stack), (cur_locals, in_locals)] {
                        let aligned = cur.len() == incoming.len();
                        for (index, value) in cur.iter_mut().enumerate() {
                            if *value != AbsTy::Unknown && (!aligned || *value != incoming[index]) {
                                *value = AbsTy::Unknown;
                                changed = true;
                            }
                        }
                    }
                    if !changed {
                        return;
                    }
                }
            }
            let first = worklist
                .last()
                .map_or(target, |&(_, first)| first.min(target));
            worklist.push((target, first));
        };

        while let Some((idx, _)) = worklist.pop() {
            // Validated jumps go forward. Only pending predecessors can revisit this state.
            let state = &mut states[idx - start];
            let (mut stack, mut locals) =
                if worklist.last().is_some_and(|&(_, first)| first <= idx) {
                    state.clone()
                } else {
                    state.take()
                }
                .unwrap();
            let ins = insns[idx];
            let a0 = ins.args[0];
            let mut fallthrough = Some(idx + 1);

            match ins.op {
                Opcode::Number
                | Opcode::Bool
                | Opcode::Str
                | Opcode::None
                | Opcode::Unit
                | Opcode::LoadIndex
                | Opcode::PendingResource
                | Opcode::PendingMutation
                | Opcode::FailedResource
                | Opcode::FailedMutation
                | Opcode::CurrentResource
                | Opcode::HasMoreResource
                | Opcode::CappedResource
                | Opcode::FailedMoreResource
                | Opcode::FailureMoreResource
                | Opcode::PendingMoreResource
                | Opcode::FailureResource
                | Opcode::FailureMutation => stack.push(AbsTy::NonEntry),
                Opcode::Some => {
                    let v = stack.pop().unwrap_or(AbsTy::Unknown);
                    stack.push(match v {
                        AbsTy::Known(t) => AbsTy::OptKnown(t),
                        AbsTy::NonEntry => AbsTy::NonEntry,
                        _ => AbsTy::Unknown,
                    });
                }
                Opcode::Unwrap => {
                    let v = stack.pop().unwrap_or(AbsTy::Unknown);
                    stack.push(match v {
                        AbsTy::OptKnown(t) => AbsTy::Known(t),
                        AbsTy::Known(t) if self.plan.type_(t).kind == TypeKind::Option => {
                            self.plan.type_(t).elem.map_or(AbsTy::Unknown, AbsTy::Known)
                        }
                        AbsTy::NonEntry => AbsTy::NonEntry,
                        _ => AbsTy::Unknown,
                    });
                }
                Opcode::LoadSlot => stack.push(AbsTy::Known(self.plan.slots[a0 as usize].ty)),
                Opcode::LoadDerive => {
                    let derive = &self.plan.derives[a0 as usize];
                    if check_reads {
                        self.pending.push((derive.body, derive.owner));
                    }
                    stack.push(AbsTy::Known(derive.ty));
                }
                Opcode::LoadResource => {
                    stack.push(AbsTy::Known(self.plan.resources[a0 as usize].ty));
                }
                Opcode::LoadItem => {
                    let ty = self.resolve_frame(arm, a0, RegionKind::Each);
                    stack.push(ty);
                }
                Opcode::LoadBound => {
                    let ty = self.resolve_frame(arm, a0, RegionKind::Match);
                    stack.push(ty);
                }
                Opcode::LoadParam => stack.push(AbsTy::Unknown),
                Opcode::Record => {
                    let ty = TypesId(a0 as u32);
                    let count = self.plan.type_(ty).fields.len as usize;
                    for _ in 0..count {
                        stack.pop();
                    }
                    stack.push(AbsTy::Known(ty));
                }
                Opcode::List => {
                    for _ in 0..(a0 as usize) {
                        stack.pop();
                    }
                    stack.push(AbsTy::NonEntry);
                }
                Opcode::NativeProps => {
                    for _ in 0..(a0 as usize * 2) {
                        stack.pop();
                    }
                    stack.push(AbsTy::NonEntry);
                }
                Opcode::Field => {
                    let field_idx = a0 as u16;
                    let recv = stack.pop().unwrap_or(AbsTy::Unknown);
                    match recv {
                        AbsTy::Known(ty) if self.entry_types.contains(&ty.0) => {
                            let row = self.plan.type_(ty);
                            if let Some(field_id) = row.fields.iter().nth(field_idx as usize) {
                                let field = &self.plan.fields[field_id.0 as usize];
                                if check_reads && self.plan.router.is_some() {
                                    match self.plan.str(field.name) {
                                        "fragment" => return Err("fragment"),
                                        "url" if !self.query_snapshot => return Err("url"),
                                        _ => {}
                                    }
                                }
                                stack.push(AbsTy::Known(field.ty));
                            } else {
                                if check_reads
                                    && self.plan.router.is_some()
                                    && self.location_fields.contains_key(&field_idx)
                                {
                                    return Err("query or fragment");
                                }
                                stack.push(AbsTy::Unknown);
                            }
                        }
                        AbsTy::Known(ty) => {
                            let row = self.plan.type_(ty);
                            if let Some(field_id) = row.fields.iter().nth(field_idx as usize) {
                                stack.push(AbsTy::Known(self.plan.fields[field_id.0 as usize].ty));
                            } else {
                                stack.push(AbsTy::Unknown);
                            }
                        }
                        AbsTy::NonEntry | AbsTy::Unknown | AbsTy::OptKnown(_) => {
                            if check_reads
                                && self.plan.router.is_some()
                                && self.location_fields.contains_key(&field_idx)
                            {
                                return Err("query or fragment");
                            }
                            stack.push(AbsTy::Unknown);
                        }
                    }
                }
                Opcode::Add
                | Opcode::Sub
                | Opcode::Mul
                | Opcode::Div
                | Opcode::Rem
                | Opcode::Eq
                | Opcode::Ne
                | Opcode::Lt
                | Opcode::Le
                | Opcode::Gt
                | Opcode::Ge
                | Opcode::Concat => {
                    stack.pop();
                    stack.pop();
                    stack.push(AbsTy::NonEntry);
                }
                Opcode::Neg | Opcode::Not => {
                    stack.pop();
                    stack.push(AbsTy::NonEntry);
                }
                Opcode::Pop | Opcode::StoreSlot => {
                    stack.pop();
                }
                Opcode::BindLocal => {
                    locals.push(stack.pop().unwrap_or(AbsTy::Unknown));
                }
                Opcode::LoadLocal => {
                    stack.push(locals.get(a0 as usize).copied().unwrap_or(AbsTy::Unknown));
                }
                Opcode::DropLocal => {
                    locals.pop();
                }
                Opcode::Command => {
                    for _ in 0..(ins.args[1] as usize) {
                        stack.pop();
                    }
                }
                Opcode::Send => {
                    for _ in 0..(ins.args[2] as usize) {
                        stack.pop();
                    }
                }
                Opcode::Refresh | Opcode::MoreResource | Opcode::RetryResource => {}
                Opcode::Return => {
                    let top = stack.pop().unwrap_or(AbsTy::Unknown);
                    result = Some(result.map_or(top, |prev| join_ty(prev, top)));
                    fallthrough = None;
                }
                Opcode::Jump => {
                    if let Ok(target) = target(a0) {
                        join_edge(&mut states, &mut worklist, target, stack, locals);
                    }
                    continue;
                }
                Opcode::JumpIfFalse | Opcode::JumpIfNone => {
                    if ins.op == Opcode::JumpIfFalse {
                        stack.pop();
                    }
                    if let Ok(target) = target(a0) {
                        join_edge(
                            &mut states,
                            &mut worklist,
                            target,
                            stack.clone(),
                            locals.clone(),
                        );
                    }
                }
                Opcode::Map | Opcode::Filter => {
                    let list_ty = stack.pop().unwrap_or(AbsTy::Unknown);
                    let item_ty = match list_ty {
                        AbsTy::Known(t) if self.plan.type_(t).kind == TypeKind::List => {
                            self.plan.type_(t).elem.map_or(AbsTy::Unknown, AbsTy::Known)
                        }
                        _ => AbsTy::Unknown,
                    };
                    let cb_end = target(a0).unwrap_or(end);
                    let mut cb_locals = locals.clone();
                    cb_locals.push(item_ty);
                    cb_locals.push(AbsTy::NonEntry);
                    self.analyze_range(insns, idx + 1, cb_end, &cb_locals, arm, check_reads)?;
                    stack.push(if ins.op == Opcode::Filter {
                        list_ty
                    } else {
                        AbsTy::Unknown
                    });
                    fallthrough = Some(cb_end);
                }
                Opcode::Call => {
                    let Some(f) = Stdlib::from_wire(a0 as u8) else {
                        if check_reads {
                            return Err("query or fragment");
                        }
                        stack.push(AbsTy::Unknown);
                        continue;
                    };
                    if check_reads {
                        match f {
                            Stdlib::SearchParam if !self.query_snapshot => return Err("query"),
                            Stdlib::Fragment => return Err("fragment"),
                            _ => {}
                        }
                    }
                    let arity = f.arity();
                    let arg0 = if arity > 0 && stack.len() >= arity {
                        stack[stack.len() - arity]
                    } else {
                        AbsTy::Unknown
                    };
                    for _ in 0..arity {
                        stack.pop();
                    }
                    let ret = match f {
                        Stdlib::Top => self.unique_entry.map_or(AbsTy::Unknown, AbsTy::Known),
                        Stdlib::First | Stdlib::At => match arg0 {
                            AbsTy::Known(t) if self.plan.type_(t).kind == TypeKind::List => self
                                .plan
                                .type_(t)
                                .elem
                                .map_or(AbsTy::Unknown, AbsTy::OptKnown),
                            _ => AbsTy::Unknown,
                        },
                        Stdlib::Slice | Stdlib::Concat | Stdlib::SortBy => match arg0 {
                            AbsTy::Known(t) if self.plan.type_(t).kind == TypeKind::List => {
                                AbsTy::Known(t)
                            }
                            _ => AbsTy::Unknown,
                        },
                        Stdlib::Stack
                        | Stdlib::Flat
                        | Stdlib::SharedFiles
                        | Stdlib::Map
                        | Stdlib::Filter => AbsTy::Unknown,
                        _ => AbsTy::NonEntry,
                    };
                    stack.push(ret);
                }
            }

            if let Some(next) = fallthrough {
                if next < end {
                    join_edge(&mut states, &mut worklist, next, stack, locals);
                } else if let Some(top) = stack.last().copied() {
                    result = Some(result.map_or(top, |prev| join_ty(prev, top)));
                }
            }
        }

        Ok(result.unwrap_or(AbsTy::Unknown))
    }
}

pub(crate) fn reads(plan: &Plan, code: Code, query_snapshot: bool) -> Option<&'static str> {
    reads_in(plan, code, None, query_snapshot)
}

pub(crate) fn reads_in(
    plan: &Plan,
    code: Code,
    arm: Option<ArmsId>,
    query_snapshot: bool,
) -> Option<&'static str> {
    Analyzer::new(plan, query_snapshot).reads(code, arm)
}

pub(crate) fn needed(plan: &Plan) -> bool {
    first_read(plan, false).is_some()
}

/// A cold shared shell cannot expose a href based on its sample URL.
pub(crate) fn shared_hrefs(plan: &Plan) -> BTreeSet<exact_plan::NodesId> {
    use crate::projection::props;
    plan.view_nodes()
        .filter_map(|(site, _)| {
            let href = props::binding(plan, site, exact_kernel_style::PropId::Href)?;
            let site = NodesId(site as u32);
            shared_href(
                plan,
                href.expr,
                crate::projection::enclosing_arm(plan, site),
            )
            .then_some(site)
        })
        .collect()
}

fn shared_href(plan: &Plan, expression: Code, arm: Option<ArmsId>) -> bool {
    use crate::projection::enclosing_region_arm;
    let mut pending = vec![(expression, arm)];
    let mut visited = BTreeSet::new();
    while let Some((code, arm)) = pending.pop() {
        if !visited.insert((code.offset, code.len, arm)) {
            continue;
        }
        for op in instructions(plan.code(code)).map(Result::unwrap) {
            let id = op.args[0];
            match op.op {
                Opcode::LoadSlot if plan.router.is_some_and(|slot| u64::from(slot.0) == id) => {
                    return true;
                }
                Opcode::LoadItem | Opcode::LoadIndex => {
                    let mut row = arm;
                    for _ in 0..id {
                        row = row.and_then(|arm| {
                            enclosing_region_arm(plan, plan.region(plan.arm(arm).region))
                        });
                    }
                    let Some(region) = row
                        .map(|arm| plan.region(plan.arm(arm).region))
                        .filter(|region| region.kind == RegionKind::Each)
                    else {
                        return true;
                    };
                    pending.push((region.subject, enclosing_region_arm(plan, region)));
                }
                Opcode::LoadDerive => {
                    let derive = &plan.derives[id as usize];
                    pending.push((derive.body, derive.owner));
                }
                Opcode::LoadParam | Opcode::LoadBound => return true,
                Opcode::Call
                    if matches!(
                        Stdlib::from_wire(id as u8),
                        Some(Stdlib::SearchParam | Stdlib::Fragment)
                    ) =>
                {
                    return true;
                }
                _ => {}
            }
            for (operand, id) in op.op.operands().iter().zip(op.args) {
                if matches!(operand, Operand::Idx("resources")) {
                    pending.extend(
                        crate::active::resource_inputs(plan, &plan.resources[id as usize])
                            .map(|code| (code, None)),
                    );
                }
            }
        }
    }
    false
}
