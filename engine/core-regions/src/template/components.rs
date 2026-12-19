//! Component argument capture and entry shared by ordinary and tabbed renders.
use super::*;

/// The frame holds the component's values. Only the outlet needs its caller's children.
#[derive(Clone, Copy, Default)]
pub struct ComponentScope {
    pub captured: bool,
    pub slot_arm: Option<exact_plan::ArmsId>,
}

impl ComponentScope {
    // The low bit marks a captured frame. Zero in the upper bits means no fill.
    pub(super) fn pack(self) -> u32 {
        self.slot_arm.map_or(0, |a| (a.0 + 1) << 1) | u32::from(self.captured)
    }

    fn unpack(bits: u32) -> Self {
        Self {
            captured: bits & 1 != 0,
            slot_arm: (bits >> 1).checked_sub(1).map(exact_plan::ArmsId),
        }
    }
}

/// Classify all calls in plan order without searching both frame tables per call.
pub fn component_scopes(p: &Plan) -> Vec<ComponentScope> {
    let mut scopes = use_frames(p);
    if p.component_def_frames.is_empty() {
        return scopes;
    }
    let mut defs = vec![false; p.component_defs.len()];
    for frame in &p.component_def_frames {
        defs[frame.def.0 as usize] = true;
    }
    for (scope, caller) in scopes.iter_mut().zip(&p.component_uses) {
        scope.captured |= defs[caller.def.0 as usize];
    }
    scopes
}

fn use_frames(p: &Plan) -> Vec<ComponentScope> {
    let mut uses = vec![ComponentScope::default(); p.component_uses.len()];
    // Plan::use_frame takes the first matching row.
    for frame in p.component_use_frames.iter().rev() {
        uses[frame.use_id.0 as usize] = ComponentScope {
            captured: true,
            slot_arm: frame.slot_arm,
        };
    }
    if uses.iter().any(|u| u.slot_arm.is_some()) {
        let outlets = reachable_outlets(p, &uses);
        for (scope, caller) in uses.iter_mut().zip(&p.component_uses) {
            if !outlets[caller.def.0 as usize] {
                scope.slot_arm = None;
            }
        }
    }
    uses
}

// An outlet inside a fill can reach its definition only through a component
// that renders that fill. Resume those paths when its own outlet becomes reachable.
fn reachable_outlets(p: &Plan, uses: &[ComponentScope]) -> Vec<bool> {
    let mut open = vec![false; p.component_defs.len()];
    let mut pending = Vec::new();
    for slot in &p.component_slots {
        if p.frame_cut(slot.arm, Some(p.component_def(slot.def).arm))
            .is_some()
        {
            open[slot.def.0 as usize] = true;
        } else if let Some(arm) = slot.arm {
            pending.push((slot.def, arm));
        }
    }
    if pending.is_empty() {
        return open;
    }
    let mut callers = vec![Vec::new(); p.arms.len()];
    for (scope, caller) in uses.iter().zip(&p.component_uses) {
        if let (Some(fill), Some(parent)) = (scope.slot_arm, caller.arm) {
            callers[fill.0 as usize].push((caller.def.0 as usize, parent));
        }
    }
    let mut waiting = vec![Vec::new(); open.len()];
    let mut seen = alloc::collections::BTreeSet::new();
    while let Some((def, arm)) = pending.pop() {
        let i = def.0 as usize;
        if open[i] || !seen.insert((def, arm)) {
            continue;
        }
        if arm == p.component_def(def).arm {
            open[i] = true;
            pending.append(&mut waiting[i]);
        } else if let Some(parent) = p.region(p.arm(arm).region).arm {
            pending.push((def, parent));
        } else {
            for &(through, parent) in &callers[arm.0 as usize] {
                if open[through] {
                    pending.push((def, parent));
                } else {
                    waiting[through].push((def, parent));
                }
            }
        }
    }
    open
}

/// Only the first frame of a call can supply its children.
pub fn component_fills(
    p: &Plan,
) -> impl Iterator<Item = (&exact_plan::ComponentUsesRow, exact_plan::ArmsId)> {
    let frames = if !p.component_slots.is_empty()
        && p.component_use_frames.iter().any(|f| f.slot_arm.is_some())
    {
        use_frames(p)
    } else {
        Vec::new()
    };
    frames
        .into_iter()
        .zip(&p.component_uses)
        .filter_map(|(frame, caller)| Some((caller, frame.slot_arm?)))
}

/// Lowered once per visited call site and shared by the frames a window keeps.
pub struct Call {
    scope: ComponentScope,
    start: u32,
    args: Rc<[ExecBody]>,
}

impl Call {
    pub(super) fn frame<'a>(
        &self,
        region: u32,
        context: &Context<Value>,
        outer: &'a mut dyn Scope,
        track_owned: bool,
        captured: Option<Rc<[Value]>>,
    ) -> crate::ComponentFrame<'a> {
        crate::ComponentFrame {
            carrier_region: region,
            props_start: self.start,
            props: match captured {
                Some(values) => crate::Props::Captured(values),
                None => crate::Props::Lazy {
                    args: self.args.clone(),
                    cache: vec![None; self.args.len()],
                },
            },
            context: context.clone(),
            initializing: Default::default(),
            outer,
            track_owned,
            forward_siblings: false,
        }
    }
}

impl Forest {
    /// Check each reachable arm once, following the same definitions and fills as rendering.
    pub fn any_binding_under(
        &self,
        p: &Plan,
        nodes: &[u32],
        test: impl Fn(BindingsId) -> bool,
    ) -> bool {
        let mut stack: Vec<_> = nodes.iter().copied().map(Group::Node).collect();
        let mut seen = Vec::new();
        while let Some(group) = stack.pop() {
            match group {
                Group::Node(id) if p.node(NodesId(id)).bindings.iter().any(&test) => return true,
                Group::Arm(id) if !store::mark_bit(&mut seen, p.arms.len(), id as usize) => {
                    continue
                }
                _ => {}
            }
            for child in self.tree.children(group) {
                match child.unpack() {
                    Site::Node(id) => stack.push(Group::Node(id)),
                    Site::Branch(id) => {
                        stack.extend(p.regions[id as usize].arms.iter().map(|a| Group::Arm(a.0)))
                    }
                    Site::Use(id) => {
                        let caller = &p.component_uses[id as usize];
                        stack.push(Group::Arm(p.component_def(caller.def).arm.0));
                        if let Some(fill) =
                            ComponentScope::unpack(self.scopes[id as usize]).slot_arm
                        {
                            stack.push(Group::Arm(fill.0));
                        }
                    }
                    Site::Slot(_) => {}
                }
            }
        }
        false
    }

    pub(super) fn ensure_call(&self, p: &Plan, id: u32) -> Result<Rc<Call>, Trap> {
        self.calls
            .borrow_mut()
            .get_or_try_insert(id, || {
                let u = p.component_use(exact_plan::ComponentUsesId(id));
                let mut bodies = self.bodies.borrow_mut();
                let args = u
                    .args
                    .iter()
                    .map(|arg| bodies.program(p, p.arg(arg).expr))
                    .collect::<Result<_, _>>()?;
                Ok(Rc::new(Call {
                    scope: ComponentScope::unpack(self.scopes[id as usize]),
                    start: p.component_def(u.def).props.start,
                    args,
                }))
            })
            .cloned()
    }

    pub(super) fn enter_component<'a>(
        &self,
        p: &Plan,
        (id, path, slots): (u32, &str, ScopePath<'a>),
        caller: CallerScope<'a>,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        live: &mut Instances<Value>,
    ) -> Result<ComponentCall<'a>, Trap> {
        let use_id = exact_plan::ComponentUsesId(id);
        let u = p.component_use(use_id);
        let def = p.component_def(u.def);
        let path = address_tag(path, b'u', id);
        let call = self.ensure_call(p, id)?;
        let scope = call.scope;
        let can_split =
            !scope.captured || (call.args.is_empty() && self.arm_slots(def.arm.0).is_empty());
        // Handlers and fills retain the props captured before slot initialization.
        let captured = scope
            .captured
            .then(|| {
                call.args
                    .iter()
                    .map(|body| body.run(p, caller.base))
                    .collect::<Result<Rc<[Value]>, _>>()
            })
            .transpose()?;
        let mut frame = call.frame(
            p.arm(def.arm).region.0,
            caller.context,
            caller.base,
            caller.track_owned,
            captured.clone(),
        );
        if let Some(props) = captured {
            frame.context = live.enter_component(
                previous,
                writes,
                caller.context,
                path.clone(),
                frame.carrier_region,
                id,
                def.props.start,
                props,
                || {
                    for &(_, slot) in self.arm_slots(def.arm.0) {
                        let value = self.initial_slot(slot, p, &mut frame)?;
                        frame.initializing.insert(slot.0, value);
                    }
                    Ok(core::mem::take(&mut frame.initializing))
                },
            )?;
        }
        let lazy = !scope.captured && !call.args.is_empty();
        let link = ComponentLink {
            frame: Link {
                frame: Enclosing {
                    region: frame.carrier_region,
                    value: None,
                    index: None,
                    context: frame.context.clone(),
                    lazy: lazy.then(|| call.clone()),
                },
                up: slots.chain,
            },
            call: (lazy || scope.slot_arm.is_some()).then_some(SlotLink {
                def: u.def.0,
                use_id,
                slot_arm: scope.slot_arm.map(|a| a.0),
                context: caller.context,
                caller: slots,
            }),
        };
        Ok(ComponentCall {
            body: Group::Arm(def.arm.0),
            path,
            frame,
            link,
            can_split,
        })
    }
}
