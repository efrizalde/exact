//! Evaluate an action against the committed snapshot and stage its intents together.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    pub fn action(&mut self, id: ActionsId, params: &[Value]) -> Result<(), ActionError> {
        self.invoke(id, params, Context::default(), |_, _| Ok(()))
            .map(drop)
    }
    pub(super) fn invoke(
        &mut self,
        id: ActionsId,
        params: &[Value],
        context: Context<Value>,
        before_settlement: impl FnOnce(&mut Turn<'_>, &State) -> Result<(), CoreFault>,
    ) -> Result<Vec<SlotsId>, ActionError> {
        // The row outlives this borrow of the session: the settlement below takes it whole.
        let plan = self.plan.clone();
        let row = plan
            .actions
            .get(id.0 as usize)
            .ok_or(ActionError::UnknownAction(id))?;
        if params.len() != row.params.len as usize {
            return Err(ActionError::Arity {
                action: self.plan.str(row.name).into(),
                expected: row.params.len as usize,
                actual: params.len(),
            });
        }
        for (id, value) in row.params.iter().zip(params) {
            let param = self.plan.param(id);
            let name = self.plan.str(param.name);
            check_value(&self.plan, param.ty, value, name.starts_with('@'))
                .map_err(|e| ActionError::argument(e, self.plan.str(row.name), name))?;
        }
        let writes = |plan: &Plan, state: &State| {
            let body = state
                .bodies
                .resolve(plan, row.body)
                .map_err(|_| ActionError::Trap(Trap::Malformed { pc: 0 }))?;
            let snapshot = BTreeMap::new();
            let mut scope = Image::<DATA>::new(state, &snapshot);
            scope.context = context.clone();
            scope.params = params;
            scope.allowed = Some((plan, row.writes));
            #[cfg(not(exact_core_no_std))]
            {
                state.last_write_pcs.borrow_mut().clear();
                state.running_action.set(Some(id.0));
            }
            #[cfg(not(exact_core_no_std))]
            let hooked = state
                .action_hook
                .as_ref()
                .filter(|h| h.borrow().markers(id).is_some())
                .cloned();
            #[cfg(not(exact_core_no_std))]
            let eval_result = if let Some(hook) = hooked {
                let mut slot_values: Vec<Value> = state
                    .graph
                    .slots
                    .iter()
                    .take(plan.slots.len())
                    .map(|cell| cell.value.clone())
                    .collect();
                for (slot, value) in &state.pending_direct_slots {
                    if let Some(cell) = slot_values.get_mut(slot.0 as usize) {
                        *cell = value.clone();
                    }
                }
                let mut extra_writes = Vec::new();
                let mut extra_journal = Vec::new();
                let res = hook
                    .borrow_mut()
                    .eval_marked(
                        plan,
                        id,
                        &body,
                        &mut scope,
                        &slot_values,
                        &mut extra_writes,
                        &mut extra_journal,
                    )
                    .map_err(ActionError::Trap);
                if res.is_ok() {
                    scope.writes.extend(extra_writes);
                    scope.journal.extend(extra_journal);
                }
                res
            } else {
                eval(state.run, &body, plan, &mut scope)
                    .map(drop)
                    .map_err(ActionError::Trap)
            };
            #[cfg(not(exact_core_no_std))]
            {
                state.running_action.set(None);
                eval_result?;
            }
            #[cfg(exact_core_no_std)]
            eval(state.run, &body, plan, &mut scope).map_err(ActionError::Trap)?;
            if DATA {
                for send in &scope.sends {
                    send.check_arguments().map_err(ActionError::Trap)?;
                }
            }
            Ok(ActionIntents {
                writes: scope.writes,
                journal: scope.journal,
                demands: scope.demands,
                sends: scope.sends,
                commands: scope.commands,
                head: None,
                did_reset: scope.did_reset,
            })
        };
        self.settle(&context, writes, before_settlement)
    }
}
