//! ActionHook bridge connecting `CoreEngine` marked-action execution to `OriginState`.
use exact_core_engine::ActionHook;
use exact_core_eval::{ResourcePart, Scope, Step, Trap};
use exact_engine_api::Ticket;
use exact_origin_state::OriginState;
use exact_plan::{ActionsId, Plan, SlotsId, StrId, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

pub(crate) type CaptureFn = fn(
    &mut OriginState,
    &Plan,
    ActionsId,
    &[Step],
    &mut dyn Scope,
    &[Value],
    &BTreeMap<(u32, u32), Vec<Step>>,
) -> Result<Vec<(SlotsId, Value)>, Trap>;

pub(crate) fn capture<const STAMPED: bool>(
    state: &mut OriginState,
    plan: &Plan,
    action: ActionsId,
    steps: &[Step],
    scope: &mut dyn Scope,
    slot_values: &[Value],
    args: &BTreeMap<(u32, u32), Vec<Step>>,
) -> Result<Vec<(SlotsId, Value)>, Trap> {
    let code = plan.code_at(plan.action(action).body);
    let eval_body = |offsets: &[u32],
                     at: &mut dyn FnMut(
        usize,
        &[Value],
        bool,
        &mut dyn FnMut(exact_plan::Code, &[(SlotsId, Value)], &[Value]) -> Result<Value, Trap>,
    ) -> Result<Option<Value>, Trap>| {
        exact_core_eval::run_marked(steps, &code, plan, scope, offsets, |i, s, l, b| {
            let mut eval_arg =
                |arg_code: exact_plan::Code, overrides: &[(SlotsId, Value)], locals: &[Value]| {
                    let arg_steps =
                        args.get(&(arg_code.offset, arg_code.len))
                            .ok_or(Trap::Malformed {
                                pc: arg_code.offset as usize,
                            })?;
                    let mut snap = SnapshotScope {
                        inner: s,
                        overrides,
                    };
                    exact_core_eval::run_with_locals(arg_steps, plan, &mut snap, locals)
                };
            at(i, l, b, &mut eval_arg)
        })
        .map(|_| ())
    };
    let on_refusal =
        |pc: usize, capability: &'static str| Trap::MissingCapability { pc, capability };
    state.capture_with::<STAMPED, Trap>(
        plan,
        action,
        code.len(),
        slot_values,
        eval_body,
        on_refusal,
    )
}

pub(crate) struct OriginHook {
    pub(crate) state: OriginState,
    capture: CaptureFn,
    pub(crate) owed_by: Ticket,
    pub(crate) due: bool,
    args: BTreeMap<(u32, u32), Vec<Step>>,
}

impl OriginHook {
    pub(crate) fn new(plan: &Plan, state: OriginState, capture: CaptureFn) -> Result<Self, String> {
        let mut args = BTreeMap::new();
        for site in &state.declaration().sites {
            let key = (site.argument.offset, site.argument.len);
            if !args.contains_key(&key) {
                let lowered = exact_core_eval::lower(&plan.code_at(site.argument))?;
                args.insert(key, lowered);
            }
        }
        Ok(Self {
            state,
            capture,
            owed_by: 0,
            due: false,
            args,
        })
    }
}

struct SnapshotScope<'a> {
    inner: &'a mut dyn Scope,
    overrides: &'a [(SlotsId, Value)],
}

impl Scope for SnapshotScope<'_> {
    fn routes(&self) -> Option<&exact_core_eval::routes::Routes> {
        self.inner.routes()
    }
    fn note_route_reset(&mut self) {
        self.inner.note_route_reset();
    }
    fn clock(&mut self) -> Option<f64> {
        self.inner.clock()
    }
    fn geometry(
        &mut self,
        op: exact_plan::Stdlib,
        args: &[Value],
        pc: usize,
    ) -> Result<Value, Trap> {
        self.inner.geometry(op, args, pc)
    }
    fn slot(&mut self, slot: SlotsId, pc: usize) -> Result<Value, Trap> {
        if let Some((_, val)) = self.overrides.iter().find(|(id, _)| *id == slot) {
            return Ok(val.clone());
        }
        self.inner.slot(slot, pc)
    }
    fn derive(&mut self, index: u32, pc: usize) -> Result<Value, Trap> {
        self.inner.derive(index, pc)
    }
    fn resource(&mut self, index: u32, part: ResourcePart, pc: usize) -> Result<Value, Trap> {
        self.inner.resource(index, part, pc)
    }
    fn executable(&self, id: u32) -> Option<Rc<[Step]>> {
        self.inner.executable(id)
    }
    fn cut(&self, region: Option<u32>) -> Option<u16> {
        self.inner.cut(region)
    }
    fn param(&self, index: u16, pc: usize) -> Result<Value, Trap> {
        self.inner.param(index, pc)
    }
    fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        self.inner.index(depth, pc)
    }
    fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        self.inner.bound(depth, pc)
    }
    fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        self.inner.item(depth, pc)
    }
    fn store(&mut self, slot: SlotsId, value: Value, pc: usize) -> Result<(), Trap> {
        self.inner.store(slot, value, pc)
    }
    fn demand(
        &mut self,
        resource: usize,
        demand: exact_core_eval::Demand,
        pc: usize,
    ) -> Result<(), Trap> {
        self.inner.demand(resource, demand, pc)
    }
    fn mutation(&mut self, index: usize, failed: bool, pc: usize) -> Result<Value, Trap> {
        self.inner.mutation(index, failed, pc)
    }
    fn resource_failure(&mut self, index: usize, pc: usize) -> Result<Value, Trap> {
        self.inner.resource_failure(index, pc)
    }
    fn mutation_failure(&mut self, index: usize, pc: usize) -> Result<Value, Trap> {
        self.inner.mutation_failure(index, pc)
    }
    fn send(
        &mut self,
        index: usize,
        source: StrId,
        args: Vec<Value>,
        pc: usize,
    ) -> Result<(), Trap> {
        self.inner.send(index, source, args, pc)
    }
    fn command(&mut self, name: StrId, args: Vec<Value>, pc: usize) -> Result<(), Trap> {
        self.inner.command(name, args, pc)
    }
    fn refuse(&mut self, intent: &str, message: &str) {
        self.inner.refuse(intent, message);
    }
    fn reads(&mut self) -> Option<&mut BTreeSet<usize>> {
        self.inner.reads()
    }
}

impl ActionHook for OriginHook {
    fn markers(&self, action: ActionsId) -> Option<&[u32]> {
        self.state.markers(action)
    }

    fn eval_marked(
        &mut self,
        plan: &Plan,
        action: ActionsId,
        steps: &[Step],
        scope: &mut dyn Scope,
        slot_values: &[Value],
        writes: &mut Vec<(SlotsId, Value)>,
        _journal: &mut Vec<String>,
    ) -> Result<(), Trap> {
        let extra = (self.capture)(
            &mut self.state,
            plan,
            action,
            steps,
            scope,
            slot_values,
            &self.args,
        )?;
        writes.extend(extra);
        Ok(())
    }

    fn commit_concluded(&mut self, refused: bool) {
        self.state.concluded(refused);
    }
}
