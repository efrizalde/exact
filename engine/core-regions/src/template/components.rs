//! Component argument capture and entry shared by ordinary and tabbed renders.
use super::*;

/// The frame holds the component's values. Only the outlet needs its caller's children.
#[derive(Clone, Copy, Default)]
pub struct ComponentScope {
    pub captured: bool,
    pub slot_arm: Option<exact_plan::ArmsId>,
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

struct Arguments {
    programs: Programs,
    ids: Box<[ProgramId]>,
}

#[derive(Clone)]
pub struct Call {
    scope: ComponentScope,
    start: u32,
    span: core::ops::Range<u32>,
    shared: Rc<Arguments>,
}

pub(super) fn lower_calls(
    p: &Plan,
    scopes: &[ComponentScope],
    args: Vec<ProgramId>,
    programs: &Programs,
) -> Result<Vec<Call>, String> {
    let shared = Rc::new(Arguments {
        programs: programs.clone(),
        ids: args.into_boxed_slice(),
    });
    let mut end = 0u32;
    p.component_uses
        .iter()
        .zip(scopes)
        .map(|(u, &scope)| {
            let start = end;
            end = start
                .checked_add(u.args.len)
                .ok_or("regions.arm-bindings")?;
            Ok(Call {
                scope,
                start: p.component_def(u.def).props.start,
                span: start..end,
                shared: shared.clone(),
            })
        })
        .collect()
}

impl Call {
    fn args(&self) -> &[ProgramId] {
        &self.shared.ids[self.span.start as usize..self.span.end as usize]
    }

    pub(super) fn frame<'a>(
        &'a self,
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
                    args: self.args(),
                    programs: &self.shared.programs,
                    cache: vec![None; self.args().len()],
                },
            },
            context: context.clone(),
            initializing: Default::default(),
            outer,
            track_owned,
        }
    }
}

impl Forest {
    pub(super) fn enter_component<'a>(
        &'a self,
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
        let path = address(path, &format!("u{id}"));
        let call = &self.calls[id as usize];
        let scope = &call.scope;
        // Handlers and fills retain the props captured before slot initialization.
        let captured = scope
            .captured
            .then(|| {
                call.args()
                    .iter()
                    .map(|body| run(&self.programs.steps(*body, p)?, p, caller.base))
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
                    for (slot, body) in self.initializers(def.arm.0) {
                        let value = self.initial(slot, body, p, &mut frame)?;
                        frame.initializing.insert(slot.0, value);
                    }
                    Ok(core::mem::take(&mut frame.initializing))
                },
            )?;
        }
        let lazy = !scope.captured && !call.span.is_empty();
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
        })
    }
}
