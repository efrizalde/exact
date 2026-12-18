//! Evaluate an action against the committed snapshot and stage its intents together.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    pub(super) fn press_invocation(
        &self,
        target: SlotId,
        mouse: Option<Value>,
    ) -> Result<(ActionsId, Vec<Value>, Context<Value>), ActionError> {
        let (action, mut args, context) = self.invocation(target, EventKind::Press, None)?;
        if args.len() < self.plan.action(action).params.len as usize {
            args.push(mouse.unwrap_or_else(|| mouse_record(0, 0., 0., 0.)));
        }
        Ok((action, args, context))
    }

    pub fn action(&mut self, id: ActionsId, params: &[Value]) -> Result<(), ActionError> {
        self.invoke(id, params, Context::default(), |_, _| Ok(()))
            .map(drop)
    }

    /// Sample live time for a multi-argument event delivery (`LLP 1215.003` D3).
    pub fn dispatch_at_args(
        &mut self,
        target: SlotId,
        kind: EventKind,
        extra_args: &[Value],
        now: Option<f64>,
    ) -> Result<Vec<SlotsId>, ActionError> {
        let missing = ActionError::Event(EventError::UnknownTarget(target));
        self.sampled(now, missing, |s| {
            let (action, mut args, context) = s.invocation(target, kind, None)?;
            if !crate::code::optional_record(kind)
                || args.len() < s.plan.action(action).params.len as usize
            {
                args.extend_from_slice(extra_args);
            }
            #[cfg(exact_host_appkit)]
            let before = s.commands().len();
            let changed = s.invoke(action, &args, context, |_, _| Ok(()))?;
            #[cfg(exact_host_appkit)]
            if kind == EventKind::Wheel {
                // AppKit applied the veto at hit testing. Only this turn's veto is spent.
                s.state
                    .as_mut()
                    .unwrap()
                    .commands
                    .extract_if(before.., |(name, _)| name == "preventDefault")
                    .for_each(drop);
            }
            Ok(changed)
        })
    }
    pub(super) fn invoke(
        &mut self,
        id: ActionsId,
        params: &[Value],
        context: Context<Value>,
        before_settlement: impl FnOnce(&mut Turn<'_>, &State) -> Result<(), CoreFault>,
    ) -> Result<Vec<SlotsId>, ActionError> {
        let writes = |plan: &Plan, state: &State| {
            let snapshot = BTreeMap::new();
            let mut scope = Image::<DATA>::new(state, &snapshot);
            scope.evaluate(plan, id, params, &context)?;
            scope.intents()
        };
        self.settle(&context, writes, before_settlement)
    }
}

impl<'a, const DATA: bool> Image<'a, DATA> {
    fn evaluate(
        &mut self,
        plan: &'a Plan,
        id: ActionsId,
        params: &'a [Value],
        context: &Context<Value>,
    ) -> Result<(), ActionError> {
        let state = self.state;
        let row = plan
            .actions
            .get(id.0 as usize)
            .ok_or(ActionError::UnknownAction(id))?;
        if params.len() != row.params.len as usize {
            return Err(ActionError::Arity {
                action: plan.str(row.name).into(),
                expected: row.params.len as usize,
                actual: params.len(),
            });
        }
        for (id, value) in row.params.iter().zip(params) {
            let param = plan.param(id);
            let name = plan.str(param.name);
            check_value(plan, param.ty, value, name.starts_with('@'))
                .map_err(|e| ActionError::argument(e, plan.str(row.name), name))?;
        }
        let body = state
            .bodies
            .resolve(plan, row.body)
            .map_err(|_| ActionError::Trap(Trap::Malformed { pc: 0 }))?;
        self.context = context.clone();
        self.params = params;
        self.allowed = Some((plan, row.writes));
        #[cfg(not(exact_core_no_std))]
        {
            if self.writes.is_empty() {
                state.last_write_pcs.borrow_mut().clear();
            }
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
            for (slot, value) in state.pending_direct_slots.iter().chain(&self.writes) {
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
                    self,
                    &slot_values,
                    &mut extra_writes,
                    &mut extra_journal,
                )
                .map_err(ActionError::Trap);
            if res.is_ok() {
                self.writes.extend(extra_writes);
                self.journal.extend(extra_journal);
            }
            res
        } else {
            eval(state.run, &body, plan, self)
                .map(drop)
                .map_err(ActionError::Trap)
        };
        #[cfg(not(exact_core_no_std))]
        {
            state.running_action.set(None);
            eval_result?;
        }
        #[cfg(exact_core_no_std)]
        eval(state.run, &body, plan, self).map_err(ActionError::Trap)?;
        Ok(())
    }

    fn intents(self) -> Result<ActionIntents, ActionError> {
        if DATA {
            for send in &self.sends {
                send.check_arguments().map_err(ActionError::Trap)?;
            }
        }
        Ok(ActionIntents {
            writes: self.writes,
            journal: self.journal,
            demands: self.demands,
            sends: self.sends,
            commands: self.commands,
            head: None,
            did_reset: self.did_reset,
        })
    }
}

#[cfg(exact_host_appkit)]
pub enum HistoryStep {
    Navigate(Value),
    Guard(SlotId),
    Route(Value),
}

#[cfg(exact_host_appkit)]
impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    /// Resolve both handlers against the displayed root. A router write by
    /// the swipe owns the step, including any refusal by router admission.
    pub fn dispatch_history(
        &mut self,
        root: SlotId,
        record: Value,
        step: HistoryStep,
        now: Option<f64>,
    ) -> Result<Vec<SlotsId>, ActionError> {
        self.sampled(now, ActionError::MissingRouter, |s| {
            let router = s.plan.router.ok_or(ActionError::MissingRouter)?;
            let (report, mut args, context) = s.invocation(root, EventKind::Historyswipe, None)?;
            if args.len() < s.plan.action(report).params.len as usize {
                args.push(record);
            }
            let next = match step {
                HistoryStep::Navigate(ref url) => {
                    Some(s.invocation(root, EventKind::Navigate, Some(url.clone()))?)
                }
                HistoryStep::Guard(id) => Some(s.press_invocation(id, None)?),
                HistoryStep::Route(_) => None,
            };
            let owner = next.as_ref().map_or(&context, |n| &n.2);
            s.settle(
                owner,
                |plan, state| {
                    let changes = BTreeMap::new();
                    let mut scope = Image::<DATA>::new(state, &changes);
                    scope.evaluate(plan, report, &args, &context)?;
                    if !scope.writes.iter().any(|(slot, _)| *slot == router) {
                        if let Some((action, params, frame)) = &next {
                            let staged = scope
                                .writes
                                .iter()
                                .map(|(slot, value)| (slot.0 as usize, value.clone()))
                                .collect();
                            scope.changes = &staged;
                            scope.evaluate(plan, *action, params, frame)?;
                            return scope.intents();
                        }
                        if let HistoryStep::Route(value) = step {
                            scope.writes.push((router, value));
                        }
                    }
                    scope.intents()
                },
                |_, _| Ok(()),
            )
        })
    }
}
