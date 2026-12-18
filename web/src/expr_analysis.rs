use super::{lower_checked, Entry, Scope};
use crate::plan::Plan;
use exact_plan::{ArmsId, Code, Opcode, Value};
use std::collections::{BTreeMap, BTreeSet};

// Root writes already go through the turn journal. Private rows and the router write directly,
// so delay them when a later read (including an inlined let) can see the edit.
pub(super) fn defer_writes(
    plan: &Plan,
    ops: &[exact_plan::bytecode::Instruction],
    ordered: bool,
    transactional: bool,
) -> bool {
    let mut reads = false;
    let mut numeric = false;
    for i in ops.iter().rev() {
        match i.op {
            Opcode::LoadSlot | Opcode::LoadDerive | Opcode::LoadLocal => reads = true,
            Opcode::StoreSlot => {
                let slot = &plan.slots[i.args[0] as usize];
                if transactional
                    && reads
                    && (slot.owner.is_some()
                        || plan.router.is_some_and(|r| r.0 == i.args[0] as u32))
                {
                    return true;
                }
                numeric |= crate::active::numeric(plan, slot.ty);
            }
            _ => {}
        }
    }
    ordered
        && numeric
        && super::guarded(plan, None)
        && ops.iter().any(|i| super::printer::can_refuse(plan, i))
}

pub(crate) fn capture_thunk(plan: &Plan, derive: &exact_plan::DerivesRow) -> bool {
    derive.unsettled
        && crate::active::numeric(plan, derive.ty)
        && plan.str(derive.name).starts_with("@argument:")
}

/// Each region is a frame, including branches that bind no row index.
pub(crate) fn indexed(plan: &Plan) -> bool {
    *plan.facts.indexed.get_or_init(|| {
        let bindings = plan.bindings.iter().map(|b| b.expr);
        let regions = plan.regions.iter().flat_map(|r| [r.subject, r.key]);
        let handlers = plan
            .handlers
            .iter()
            .flat_map(|h| crate::active::handler_codes(plan, &h));
        let args = crate::active::component_args(plan);
        let codes = bindings.chain(regions).chain(handlers).chain(args);
        crate::active::walk(plan, codes.collect())
            .iter()
            .any(|i| i.op == Opcode::LoadIndex)
    })
}

pub(super) struct Navigation<'a> {
    pub(super) carried: u32,
    pub(super) hints: &'a mut BTreeSet<String>,
    pub(super) forwards: Option<bool>,
}

pub(crate) fn navigation_hints(
    plan: &Plan,
    code: Code,
    carried: u32,
    hints: &mut BTreeSet<String>,
) -> bool {
    let scope = Scope {
        alternatives: true,
        ..Scope::default()
    };
    let mut navigation = Navigation {
        carried,
        hints,
        forwards: None,
    };
    let mut errors = Vec::new();
    let result = lower_checked(
        plan,
        code,
        &scope,
        Some(&mut errors),
        &mut false,
        Some(&mut navigation),
    );
    result.is_ok() && errors.is_empty() && navigation.forwards == Some(true)
}

pub(super) fn hint_values(entry: &Entry, hints: &mut BTreeSet<String>) {
    if let Some((_, yes, no)) = entry.choice.as_deref() {
        hint_values(yes, hints);
        hint_values(no, hints);
    } else if let Some(address) = entry.value.as_ref().and_then(Value::as_str) {
        hints.insert(address.into());
    }
}

// Function arguments and lexical values are strict, kept values. A use inside
// a callback is repeated even when it occurs only once in the bytecode.
pub(super) fn reused(ops: &[exact_plan::bytecode::Instruction], id: usize) -> bool {
    let (mut depth, mut reads) = (0, 0);
    let mut callbacks = Vec::new();
    for i in ops {
        callbacks.retain(|end| *end > i.pc);
        match i.op {
            Opcode::BindLocal => depth += 1,
            Opcode::DropLocal if depth == 0 => break,
            Opcode::DropLocal => depth -= 1,
            Opcode::Map | Opcode::Filter => callbacks.push(i.args[0] as usize),
            Opcode::LoadLocal if i.args[0] as usize == id => {
                reads += 1;
                if reads > 1 || !callbacks.is_empty() {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

pub(crate) fn constant(plan: &Plan, code: Code, scope: &Scope) -> Option<Value> {
    let mut scope = scope.clone();
    scope.alternatives = true;
    scope.finite_items = true;
    // A row subject shares its caller’s budget. An unproved guard keeps both arms.
    scope.budget.get_or_insert_default();
    let lowered = lower_checked(plan, code, &scope, None, &mut false, None).ok()?;
    lowered.value
}

pub(crate) fn id_text(plan: &Plan, code: Code, scope: &Scope) -> Option<super::IdText> {
    let mut scope = scope.clone();
    scope.alternatives = true;
    scope.prove_id_text = true;
    scope.string_choices = false;
    scope.finite_items = false;
    lower_checked(plan, code, &scope, None, &mut false, None)
        .ok()?
        .id_text()
}

/// Classify each enclosing match once. The cache lives only until the caller
/// selects route arms, so a script emitter never skips effects of lowering.
pub(crate) fn constant_guards(plan: &Plan, arms: &mut BTreeMap<u32, usize>, preserve: bool) {
    let mut failures = vec![None; plan.regions.len()];
    for (id, region) in plan.regions.iter().enumerate() {
        if region.kind != exact_plan::RegionKind::When
            || (preserve && arms.contains_key(&(id as u32)))
        {
            continue;
        }
        let scope = crate::projection::enclosing_region_arm(plan, &region)
            .map(|a| Scope::with_arm_cache(plan, a, &mut failures))
            .unwrap_or_default();
        if let Some(Value::Bool(yes)) = constant(plan, region.subject, &scope) {
            arms.insert(id as u32, usize::from(!yes));
        }
    }
}

impl Scope {
    pub fn at_arm(plan: &Plan, arm: ArmsId) -> Self {
        Self::with_arm_cache(plan, arm, &mut [])
    }
    pub(crate) fn with_arm_cache(plan: &Plan, arm: ArmsId, failures: &mut [Option<bool>]) -> Self {
        let mut arms = vec![];
        let mut enclosing = Some(arm);
        while let Some(arm) = enclosing {
            let id = plan.arm(arm).region;
            arms.push((arm, id));
            enclosing = crate::projection::enclosing_region_arm(plan, &plan.region(id));
        }
        Self::default().with_arms(plan, arms, failures)
    }

    /// A slot fill runs in its caller's scope. Its carrier arm adds no
    /// frame, so row and match operands keep their original depths.
    pub(crate) fn at_use(plan: &Plan, caller: &exact_plan::ComponentUsesRow) -> Self {
        let site = |u: &exact_plan::ComponentUsesRow| {
            u.arm.or_else(|| {
                u.parent
                    .and_then(|n| crate::projection::enclosing_arm(plan, n))
            })
        };
        let mut enclosing = site(caller);
        let mut arms = Vec::new();
        let mut scope = Self::default();
        while let Some(arm) = enclosing {
            let id = plan.arm(arm).region;
            enclosing = crate::projection::enclosing_region_arm(plan, plan.region(id));
            if enclosing.is_none() {
                if let Some(fill) = plan
                    .component_use_frames
                    .iter()
                    .find(|f| f.slot_arm == Some(arm))
                {
                    enclosing = site(plan.component_use(fill.use_id));
                    continue;
                }
                if let Some((i, d)) = plan
                    .component_defs
                    .iter()
                    .enumerate()
                    .find(|(_, d)| d.arm == arm)
                {
                    scope.component_def = Some((i as u32, d.props.start, d.props.len, id.0));
                }
            }
            arms.push((arm, id));
        }
        scope.with_arms(plan, arms, &mut [])
    }

    fn with_arms(
        mut self,
        plan: &Plan,
        arms: Vec<(exact_plan::ArmsId, exact_plan::RegionsId)>,
        failures: &mut [Option<bool>],
    ) -> Self {
        for (arm, id) in arms.into_iter().rev() {
            let region = plan.region(id);
            // Only the first match arm can bind a failure record, as in resource::nested.
            let (value, index, failure) = match region.kind {
                exact_plan::RegionKind::Each => {
                    let v = self.next(self.uses_route_frames(plan));
                    let x = indexed(plan).then(|| format!("x{}", v.trim_start_matches('v')));
                    (Some(v), x, false)
                }
                exact_plan::RegionKind::Match if region.arms.iter().next() == Some(arm) => {
                    let v = self.next(self.uses_route_frames(plan));
                    let classify = || {
                        super::lower(plan, region.subject, &self)
                            .is_ok_and(|v| v.ends_with(".failure"))
                    };
                    let failure = match failures.get_mut(id.0 as usize) {
                        Some(entry) => *entry.get_or_insert_with(classify),
                        None => classify(),
                    };
                    (Some(v), None, failure)
                }
                _ => (None, None, false),
            };
            self.frames.push((value, index, failure, Some(id.0)));
        }
        self
    }
    pub(crate) fn frame_region(&self, depth: u64) -> Option<exact_plan::RegionsId> {
        self.frame(depth)?.3.map(exact_plan::RegionsId)
    }
    pub(crate) fn only_item_frame(&self, region: exact_plan::RegionsId) -> bool {
        self.shift == 0
            && self
                .frames
                .iter()
                .filter(|frame| frame.0.is_some())
                .map(|frame| frame.3)
                .eq([Some(region.0)])
    }
    pub(crate) fn in_region_scope(&self, region: exact_plan::RegionsId) -> bool {
        self.visible_frames()
            .iter()
            .any(|frame| frame.3 == Some(region.0))
    }
    pub(super) fn record_outer_item_read(&self, plan: &Plan, depth: u64) {
        if !plan.facts.flat_view.get() {
            return;
        }
        let Some(frame) = self.frame_region(depth) else {
            return;
        };
        plan.facts.outer_item_reads.borrow_mut().extend(
            self.frames
                .iter()
                .rev()
                .take(depth as usize + self.shift as usize)
                .filter_map(|child| Some((frame, exact_plan::RegionsId(child.3?)))),
        );
    }
    pub(crate) fn row_item(&self, plan: &Plan, depth: u64) -> Option<String> {
        self.record_outer_item_read(plan, depth);
        self.item(depth, self.uses_route_frames(plan))
    }
    pub(crate) fn item(&self, depth: u64, joined: bool) -> Option<String> {
        if joined && !self.fixed_fields {
            Some(format!("items[{}]", depth + u64::from(self.shift)))
        } else {
            self.frame(depth)?.0.clone()
        }
    }
}
