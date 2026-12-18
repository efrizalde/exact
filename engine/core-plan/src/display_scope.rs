//! Inputs available to display choices at mount and during row replay.
use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};
use exact_core::demand::bindings::DependencyOrder;
use exact_core_regions::template::component_scopes;
use exact_plan::{ArmsId, BindingsRow, Opcode, Plan, RegionKind};

#[derive(Default)]
pub(super) struct FillCallers {
    callers: BTreeMap<ArmsId, Vec<Option<ArmsId>>>,
    bodies: Vec<bool>,
    regions: Vec<bool>,
}

impl FillCallers {
    fn caller(&self, id: ArmsId) -> Option<(bool, Option<ArmsId>, &[Option<ArmsId>])> {
        let (&first, others) = self.callers.get(&id)?.split_first()?;
        Some((self.bodies[id.0 as usize], first, others))
    }

    fn add(&mut self, p: &Plan, fill: ArmsId, caller: Option<ArmsId>) {
        if self.callers.is_empty() {
            self.bodies = p.component_bodies();
        }
        self.callers.entry(fill).or_default().push(caller);
    }
}

// A shared fill can re-enter itself even when its guard reads only root state.
// Resolve the caller paths once, including branches nested under each fill.
fn blocked_by_fill_cycle(p: &Plan, fills: &FillCallers) -> Vec<bool> {
    if fills.callers.is_empty() {
        return Vec::new();
    }
    let mut paths = DependencyOrder::new(p.arms.len());
    for (i, arm) in p.arms.iter().enumerate() {
        if let Some(parent) = p.region(arm.region).arm {
            paths.reads(i, parent.0 as usize);
        }
    }
    for (fill, callers) in &fills.callers {
        for caller in callers.iter().flatten() {
            paths.reads(fill.0 as usize, caller.0 as usize);
        }
    }
    let mut blocked = vec![true; p.arms.len()];
    for i in paths.resolvable() {
        blocked[i] = false;
    }
    blocked
}

// A fill enters its caller without adding a frame, as in core-regions' CallerScope.
// Sibling calls share no nesting budget. Coalesce paths with the same frame
// depth and remaining budget, and bound cycles along each path.
fn guard_frames<const SHARED: bool>(
    p: &Plan,
    fills: Option<&FillCallers>,
    mut arm: Option<ArmsId>,
    target: impl Fn(ArmsId, usize) -> bool,
    mut accepts: impl FnMut(ArmsId, bool) -> bool,
) -> bool {
    let mut pending = Vec::new();
    let mut queued = BTreeSet::new();
    let mut depth = 0;
    let mut steps = 0;
    let mut across_fill = false;
    while steps <= exact_plan::MAX_SITE_DEPTH {
        let Some(id) = arm else { return false };
        steps += 1;
        if let Some((body, first, others)) = fills.and_then(|f| f.caller(id)) {
            if body || !SHARED && !others.is_empty() {
                return false;
            }
            for &other in others {
                if other != first && queued.insert((other, depth, steps)) {
                    pending.push((other, depth, steps));
                }
            }
            arm = first;
            across_fill = true;
            continue;
        }
        if !target(id, depth) {
            arm = p.region(p.arm(id).region).arm;
            depth += 1;
            continue;
        }
        if !accepts(id, across_fill) {
            return false;
        }
        let Some(next) = pending.pop() else {
            return true;
        };
        (arm, depth, steps) = next;
    }
    false
}

pub(super) fn guard_in_scope(p: &Plan, arm: Option<ArmsId>, owner: ArmsId) -> bool {
    let mut fills = FillCallers::default();
    for (caller, scope) in p.component_uses.iter().zip(component_scopes(p)) {
        if p.component_def(caller.def).arm == owner && !scope.captured {
            return false;
        }
        if let Some(fill) = scope.slot_arm {
            fills.add(p, fill, caller.arm);
        }
    }
    guard_frames::<false>(p, Some(&fills), arm, |id, _| id == owner, |_, _| true)
}

fn payload_region<'p, const COMPONENTS: bool>(
    p: &'p Plan,
    id: ArmsId,
    op: Opcode,
    fills: Option<&FillCallers>,
) -> Option<&'p exact_plan::RegionsRow> {
    let region = p.arm(id).region;
    let row = p.region(region);
    if COMPONENTS
        && row.arm.is_none()
        && row.parent.is_none()
        && fills.map_or_else(
            || p.is_component_region(region),
            |f| f.regions.get(region.0 as usize) == Some(&true),
        )
    {
        return None;
    }
    let carries = if op == Opcode::LoadBound {
        row.kind == RegionKind::Match && row.arms.start == id.0
    } else {
        row.kind == RegionKind::Each
    };
    carries.then_some(row)
}

/// A scalar comparison needs one subject whose item or payload has a known type.
pub(super) fn guard_source<const COMPONENTS: bool>(
    p: &Plan,
    arm: Option<ArmsId>,
    depth: u64,
    op: Opcode,
) -> Option<&exact_plan::RegionsRow> {
    // Fill arms are roots. Most scalar reads resolve before reaching one.
    let mut current = arm;
    for level in 0..=depth.min(exact_plan::MAX_SITE_DEPTH as u64) {
        let id = current?;
        let region = p.region(p.arm(id).region);
        if COMPONENTS && region.arm.is_none() && region.parent.is_none() {
            break;
        }
        if level == depth {
            return payload_region::<false>(p, id, op, None);
        }
        current = region.arm;
    }
    if !COMPONENTS {
        return None;
    }
    let mut fills = FillCallers::default();
    for (caller, fill) in exact_core_regions::template::component_fills(p) {
        fills.add(p, fill, caller.arm);
    }
    let mut source = None;
    let found = guard_frames::<false>(
        p,
        Some(&fills),
        arm,
        |_, level| level as u64 == depth,
        |id, _| {
            source = payload_region::<true>(p, id, op, None);
            source.is_some()
        },
    );
    found.then_some(source).flatten()
}

pub(super) fn guard_payload<const COMPONENTS: bool>(
    p: &Plan,
    fills: Option<&FillCallers>,
    arm: Option<ArmsId>,
    depth: usize,
    op: Opcode,
) -> bool {
    guard_frames::<true>(
        p,
        fills,
        arm,
        |_, level| level == depth,
        |id, _| payload_region::<COMPONENTS>(p, id, op, fills).is_some(),
    )
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Readiness {
    /// Must wait until root setup has initialized the late slots.
    late: bool,
    /// The owner has no captured frame for use in a slot fill.
    caller_only: bool,
    /// The input cannot be evaluated where it is read.
    unavailable: bool,
}

impl Readiness {
    fn combine(self, other: Self) -> Self {
        Self {
            late: self.late || other.late,
            caller_only: self.caller_only || other.caller_only,
            unavailable: self.unavailable || other.unavailable,
        }
    }
}

/// Per-admission answers for derives and local initializers shared by display guards.
pub struct DisplayScope<'p> {
    pub(super) plan: &'p Plan,
    pub(super) order: &'p [usize],
    pub(super) inputs: Option<Inputs>,
}

pub(super) struct Inputs {
    ready: Vec<Readiness>,
    calls: Vec<BodyCalls>,
    blocked_arms: Vec<bool>,
    fills: FillCallers,
}

impl Inputs {
    fn calls(&self, owner: ArmsId) -> BodyCalls {
        self.calls
            .get(owner.0 as usize)
            .copied()
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Default)]
struct BodyCalls {
    count: usize,
    unframed: bool,
}

#[derive(Clone, Copy)]
struct Argument {
    arm: Option<ArmsId>,
    expr: exact_plan::Code,
}

// The ordinary derive order sees prop placeholders. Here the caller's
// arguments and local initializers can also supply a display input.
fn caller_inputs(
    p: &Plan,
    calls: &mut [BodyCalls],
    fills: &mut FillCallers,
) -> (Vec<Vec<Argument>>, Vec<usize>) {
    let mut inputs = vec![Vec::new(); p.derives.len()];
    for (caller, scope) in p.component_uses.iter().zip(component_scopes(p)) {
        if let Some(fill) = scope.slot_arm {
            fills.add(p, fill, caller.arm);
        }
        let def = p.component_def(caller.def);
        let body = &mut calls[def.arm.0 as usize];
        body.count += 1;
        body.unframed |= !scope.captured;
        for (prop, argument) in def.props.iter().zip(caller.args.iter()) {
            inputs[prop.0 as usize].push(Argument {
                arm: caller.arm,
                expr: p.arg(argument).expr,
            });
        }
    }
    // Definitions can share a body. Leave a prop unavailable if any call
    // to that body would fall through to its placeholder.
    let mut order = input_order(p, &inputs);
    order.retain(|&i| {
        i >= p.derives.len()
            || p.derives[i].owner.is_none_or(|owner| {
                (!inputs[i].is_empty() && inputs[i].len() == calls[owner.0 as usize].count)
                    || p.component_prop(i as u32).is_none()
            })
    });
    (inputs, order)
}

fn input_order(p: &Plan, inputs: &[Vec<Argument>]) -> Vec<usize> {
    let slot_base = p.derives.len();
    let mut order = DependencyOrder::new(slot_base + p.slots.len());
    let rank = |order: &mut DependencyOrder, i, expr| {
        crate::code::Scan::default().walk(&p.code_at(expr), |step| {
            let source = step.operand as usize;
            match step.op {
                Opcode::LoadDerive => order.reads(i, source),
                Opcode::LoadSlot => order.reads(i, slot_base + source),
                _ => {}
            }
        });
    };
    for (i, row) in p.derives.iter().enumerate() {
        let arguments = inputs.get(i).map_or(&[][..], Vec::as_slice);
        if arguments.is_empty() {
            rank(&mut order, i, row.body);
        } else {
            for argument in arguments {
                rank(&mut order, i, argument.expr);
            }
        }
    }
    // The renderer initializes each frame's slots in declaration order.
    let mut last = vec![None; p.arms.len()];
    for (i, slot) in p.slots.iter().enumerate() {
        if let Some(arm) = slot.owner {
            let id = slot_base + i;
            rank(&mut order, id, slot.init);
            if let Some(prev) = last[arm.0 as usize].replace(id) {
                order.reads(id, prev);
            }
        }
    }
    order.resolvable()
}

/// A binding reads in its node's frame. A derive reads in its own frame, even
/// when the node that uses it is deeper in the tree.
pub fn display_in_scope<const COMPONENTS: bool>(
    scope: &mut DisplayScope<'_>,
    node: &exact_plan::NodesRow,
    binding: &BindingsRow,
) -> bool {
    if !COMPONENTS && !scope.plan.component_defs.is_empty() {
        return false;
    }
    let check = |inputs: &Inputs| {
        if COMPONENTS
            && node
                .arm
                .is_some_and(|a| inputs.blocked_arms.get(a.0 as usize) == Some(&true))
        {
            return false;
        }
        !scope
            .reads::<COMPONENTS>(node.arm, binding.expr, inputs)
            .unavailable
    };
    if let Some(inputs) = &scope.inputs {
        return check(inputs);
    }
    let inputs = scope.input_readiness::<COMPONENTS>();
    let valid = check(&inputs);
    scope.inputs = Some(inputs);
    valid
}

impl DisplayScope<'_> {
    fn reads<const COMPONENTS: bool>(
        &self,
        arm: Option<ArmsId>,
        expr: exact_plan::Code,
        inputs: &Inputs,
    ) -> Readiness {
        let p = self.plan;
        let mut ready = Readiness::default();
        let code = p.code_at(expr);
        let mut check_flow = false;
        crate::code::Scan::default().walk(&code, |step| {
            let index = step.operand as usize;
            let owner = match step.op {
                Opcode::LoadSlot => {
                    let slot = &p.slots[index];
                    if slot.owner.is_some() {
                        ready.unavailable |= inputs.ready[p.derives.len() + index].unavailable;
                    }
                    ready.late |= slot.late;
                    slot.owner
                }
                Opcode::LoadDerive => {
                    ready = ready.combine(inputs.ready[index]);
                    p.derives[index].owner
                }
                Opcode::LoadItem | Opcode::LoadIndex | Opcode::LoadBound => {
                    if !guard_payload::<COMPONENTS>(
                        p,
                        COMPONENTS.then_some(&inputs.fills),
                        arm,
                        index,
                        step.op,
                    ) {
                        ready.unavailable = true;
                    }
                    return;
                }
                Opcode::LoadLocal
                | Opcode::BindLocal
                | Opcode::DropLocal
                | Opcode::Map
                | Opcode::Filter => {
                    check_flow = true;
                    return;
                }
                Opcode::Jump | Opcode::JumpIfNone | Opcode::JumpIfFalse => {
                    check_flow |= index == code.len();
                    return;
                }
                Opcode::LoadParam => {
                    ready.unavailable = true;
                    return;
                }
                _ => return,
            };
            if let Some(owner) = owner {
                let visible = if COMPONENTS {
                    let calls = inputs.calls(owner);
                    let derive = (step.op == Opcode::LoadDerive).then(|| inputs.ready[index]);
                    (derive.is_some() || !calls.unframed)
                        && guard_frames::<true>(
                            p,
                            Some(&inputs.fills),
                            arm,
                            |id, _| id == owner,
                            |_, across_fill| !across_fill || !derive.is_some_and(|d| d.caller_only),
                        )
                } else {
                    p.frame_cut(arm, Some(owner)).is_some()
                };
                if !visible {
                    ready.unavailable = true;
                }
            }
        });
        ready.unavailable |= check_flow && !crate::code::valid_guard_flow(&code);
        ready
    }

    fn input_readiness<const COMPONENTS: bool>(&self) -> Inputs {
        let p = self.plan;
        let unavailable = Readiness {
            unavailable: true,
            ..Readiness::default()
        };

        let mut calls = Vec::new();
        let mut fills = FillCallers::default();
        let callers = (COMPONENTS && !p.component_defs.is_empty()).then(|| {
            fills.regions = p.component_regions();
            calls.resize(p.arms.len(), BodyCalls::default());
            caller_inputs(p, &mut calls, &mut fills)
        });
        let locals = (callers.is_none() && p.slots.iter().any(|s| s.owner.is_some()))
            .then(|| input_order(p, &[]));
        let ordered = callers.as_ref().map(|(_, ids)| ids).or(locals.as_ref());
        let slots = if ordered.is_some() { p.slots.len() } else { 0 };
        let mut inputs = Inputs {
            ready: vec![unavailable; p.derives.len() + slots],
            calls,
            blocked_arms: if COMPONENTS {
                blocked_by_fill_cycle(p, &fills)
            } else {
                Vec::new()
            },
            fills,
        };
        let mut blocked = vec![false; if slots == 0 { 0 } else { p.arms.len() }];
        for &i in ordered.map_or(self.order, Vec::as_slice) {
            let Some(row) = p.derives.get(i) else {
                if ordered.is_some() {
                    let slot = &p.slots[i - p.derives.len()];
                    if let Some(arm) = slot.owner {
                        // An unavailable initializer stops this arm before the next slot.
                        let failed = &mut blocked[arm.0 as usize];
                        if *failed
                            || self
                                .reads::<COMPONENTS>(slot.owner, slot.init, &inputs)
                                .unavailable
                        {
                            *failed = true;
                            continue;
                        }
                    }
                    // A captured value no longer needs the initializer's frame.
                    inputs.ready[i] = Readiness::default();
                }
                continue;
            };
            let arguments = callers
                .as_ref()
                .map_or(&[][..], |(args, _)| args[i].as_slice());
            if let Some(mut input) = arguments
                .iter()
                .map(|arg| self.reads::<COMPONENTS>(arg.arm, arg.expr, &inputs))
                .reduce(Readiness::combine)
            {
                // A prop evaluates its argument in the caller. The fill reads
                // the resulting value without entering the argument's frame.
                input.late |= input.caller_only;
                input.caller_only = false;
                inputs.ready[i] = input;
                continue;
            }
            let mut input = self.reads::<COMPONENTS>(row.owner, row.body, &inputs);
            // state::mount installs a direct alias without reading the slot. Other settled
            // derives evaluate before late slot initialization.
            if row.unsettled
                || input == Readiness::default()
                || crate::direct(&p.code_at(row.body), Opcode::LoadSlot).is_some()
            {
                input.caller_only |=
                    COMPONENTS && row.owner.is_some_and(|id| inputs.calls(id).unframed);
                inputs.ready[i] = input;
            }
        }
        inputs
    }
}
