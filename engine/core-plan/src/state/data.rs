use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use exact_core_data::{
    cell, Capability, Events, Issued, IssuedHttp, MutationEffects, Question, TicketState,
};
use exact_core_eval::ResourcePart::{self, Current, Failed, Pending};

// The graph retains the dependency cell when its decoded payload is released.
// Only an expression read pins a second decode (LLP 1027 D11).
#[derive(Default)]
pub(super) struct Baked {
    pub(super) cell: usize,
    decoded: core::cell::OnceCell<Value>,
    pub(super) kept: core::cell::Cell<bool>,
}

impl Baked {
    pub(super) fn read(&self, state: &State, index: usize, expression: bool) -> &Value {
        if expression {
            self.kept.set(true);
        }
        self.decoded.get_or_init(|| {
            let plan = state.plan.as_ref().expect("mounted plan");
            Value::from_bytes(plan.bytes(plan.resources[index].initial))
                .expect("validated at mount")
        })
    }

    fn release(&mut self, slot: &mut Value) {
        if self.kept.get() {
            return;
        }
        let value = self.decoded.get().unwrap_or(slot);
        let sole = match value {
            Value::List(items) | Value::Record(items) => {
                exact_plan::Items::strong_count(items) == 1
            }
            Value::Option(Some(inner)) => alloc::rc::Rc::strong_count(inner) == 1,
            _ => value.str_strong_count() == Some(1),
        };
        if sole {
            self.decoded.take();
            *slot = Value::Unit;
        }
    }
}

impl State {
    pub(super) fn released_baked(&self, i: usize) -> Option<&Baked> {
        self.baked
            .get(&i)
            .filter(|b| matches!(self.graph.slots[b.cell].value, Value::Unit))
    }

    // An equal write, including a revert in the same turn, keeps the cell empty.
    pub(super) fn resource_write(&self, i: usize, value: Value) -> Value {
        match self.released_baked(i) {
            Some(b) if exact_core_eval::equivalent(b.read(self, i, false), &value) => Value::Unit,
            _ => value,
        }
    }

    pub(super) fn resource_cell(&self, i: usize) -> &Value {
        if let Some(baked) = self.released_baked(i) {
            return baked.read(self, i, false);
        }
        let index = self.data.as_ref().unwrap().cell(i, ResourcePart::Value);
        &self.graph.slots[index].value
    }
}

pub(super) fn root_reads<'a>(
    graph: &'a Bindings<Value, (), Destination>,
    candidate: Option<&'a Candidate<Value>>,
    index: usize,
) -> Option<exact_core_data::RootReads<'a>> {
    let binding = graph.bindings.get(index)?;
    let derive = match binding.target {
        Destination::Derive(slot, _, id) => Some((slot.0 as usize, id.0 as usize)),
        Destination::Resource(_) => None,
        _ => return None,
    };
    let cells = candidate.map_or(&binding.reads, |c| c.reads(graph, index));
    let clock = graph.clock_source();
    Some(exact_core_data::RootReads {
        cells,
        derive,
        after_alias: derive.is_some() && graph.slots.len() < clock && cells.contains(&(clock - 1)),
    })
}

pub(super) fn failure_readers(plan: &Plan) -> Vec<usize> {
    let mut readers = BTreeSet::new();
    plan.each_code(&mut |row| {
        crate::code::Scan::default().walk(&plan.code_at(row), |step| {
            if step.op == Opcode::FailureResource {
                readers.insert(step.operand as usize);
            }
        });
    });
    readers.into_iter().collect()
}

impl State {
    // Failure readers occupy the last resource cells before the mutation rows.
    pub(super) fn failure_cell(&self, index: usize) -> Option<usize> {
        let readers = self.data.as_ref()?.failure_readers();
        let offset = readers.binary_search(&index).ok()?;
        Some(self.mutation_start - readers.len() + offset)
    }
}

pub(super) fn sources<const SELECT: u32>(
    state: &mut State,
    core: &mut CoreSession,
    pages: usize,
    mutations: usize,
) -> Result<(), String> {
    let mut source = |value| {
        state
            .graph
            .source(core, value)
            .map_err(|e| format!("{e:?}"))
    };
    if let Some(data) = &state.data {
        for stand_in in data.resources().stand_ins() {
            source(stand_in.clone())?;
            for _ in [Pending, Failed, Current] {
                source(Value::Bool(false))?;
            }
        }
        if SELECT & crate::PAGINATED != 0 {
            for _ in 0..pages {
                for _ in 1..exact_core_data::PAGE_CELLS {
                    source(Value::Bool(false))?;
                }
                source(Value::NONE)?;
            }
        }
        for _ in data.failure_readers() {
            source(Value::NONE)?;
        }
    }
    for _ in 0..mutations {
        source(Value::Bool(false))?;
        source(Value::NONE)?;
    }
    Ok(())
}

pub(super) fn mutation_cell(start: usize, index: usize, failed: bool) -> usize {
    start + index * 2 + usize::from(failed)
}

pub(super) fn stage_mutations(
    state: &State,
    turn: &mut Turn<'_>,
    candidate: &mut Candidate<Value>,
    affected: &mut BTreeSet<usize>,
    mutations: &MutationEffects,
) -> Result<(), CoreFault> {
    for (index, pending, failure) in &mutations.flags {
        for (is_failed, value) in [
            (false, Value::Bool(*pending)),
            (true, exact_core_data::Failure::option(failure.as_ref())),
        ] {
            candidate.stage(
                &state.graph,
                turn,
                mutation_cell(state.mutation_start, *index, is_failed),
                value,
                affected,
                exact_core_eval::equivalent,
            )?;
        }
    }
    Ok(())
}

pub(super) fn ask(
    plan: &Plan,
    state: &State,
    resource: usize,
    scope: &mut dyn Scope,
    demand: Demand,
    prior: Option<&Question>,
) -> Result<Option<Question>, Trap> {
    let data = state.data.as_ref().ok_or(Trap::Malformed { pc: 0 })?;
    data.ask(
        resource,
        plan,
        state.run.ok_or(Trap::Malformed { pc: 0 })?,
        scope,
        demand,
        prior,
        state.geometry.as_ref().and_then(|g| g.answer(resource)),
    )
}

fn tail_flags<const SELECT: u32>(
    question: &Question,
) -> Option<[Value; exact_core_data::PAGE_CELLS]> {
    if SELECT & crate::PAGINATED != 0 {
        question.page_flags()
    } else {
        None
    }
}

pub(super) fn boot_question<const SELECT: u32>(
    plan: &Plan,
    state: &mut State,
    changes: &BTreeMap<usize, Value>,
    questions: &mut BTreeMap<usize, Question>,
    resource: usize,
) -> Result<(), String> {
    let mut scope = Image::<true>::new(state, changes);
    scope.questions = Some(questions);
    let question = ask(plan, state, resource, &mut scope, Demand::Observe, None)
        .map_err(|e| format!("resource {resource}: {e:?}"))?;
    let reads = scope.reads;
    if let Some(question) = question {
        if let Question::Sample(value) | Question::Baked { value, .. } | Question::Unmount(value) =
            &question
        {
            state.graph.slots[cell(plan, resource, ResourcePart::Value)].value = value.clone();
        }
        let data = state.data.as_ref().expect("selected resource");
        state.graph.slots[cell(plan, resource, Pending)].value = Value::Bool(question.pending());
        state.graph.slots[cell(plan, resource, Failed)].value = Value::Bool(question.failed());
        state.graph.slots[cell(plan, resource, Current)].value =
            Value::Bool(data.question_current(resource, &question));
        if let Some(flags) = tail_flags::<SELECT>(&question) {
            let start = data.cell(resource, ResourcePart::HasMore);
            for (offset, value) in flags.into_iter().enumerate() {
                state.graph.slots[start + offset].value = value;
            }
        }
        if let Some(index) = state.failure_cell(resource) {
            state.graph.slots[index].value =
                exact_core_data::Failure::option(data.cause(resource, &question));
        }
        if !state.route_guards.is_empty()
            && matches!(
                question,
                Question::Sample(_) | Question::Baked { .. } | Question::Rejected { .. }
            )
        {
            state.settled_guard_resources.insert(resource);
        }
        questions.insert(resource, question);
    }
    state
        .data
        .as_mut()
        .expect("selected resources")
        .bind(resource, state.graph.bindings.len());
    state.graph.subscribe(Binding {
        target: Destination::Resource(resource),
        body: (),
        reads,
    });
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn stage_flags(
    plan: &Plan,
    state: &State,
    turn: &mut Turn<'_>,
    candidate: &mut Candidate<Value>,
    affected: &mut BTreeSet<usize>,
    resource: usize,
    pending: bool,
    failed: bool,
    current: bool,
) -> Result<(), CoreFault> {
    for (part, value) in [(Pending, pending), (Failed, failed), (Current, current)] {
        candidate.stage(
            &state.graph,
            turn,
            cell(plan, resource, part),
            Value::Bool(value),
            affected,
            exact_core_eval::equivalent,
        )?;
    }
    Ok(())
}

pub(super) fn stage_question<const SELECT: u32>(
    plan: &Plan,
    state: &State,
    turn: &mut Turn<'_>,
    candidate: &mut Candidate<Value>,
    affected: &mut BTreeSet<usize>,
    resource: usize,
    question: &Question,
) -> Result<(), CoreFault> {
    let data = state.data.as_ref().ok_or(CoreFault::InvalidPlan)?;
    stage_flags(
        plan,
        state,
        turn,
        candidate,
        affected,
        resource,
        question.pending(),
        question.failed(),
        data.question_current(resource, question),
    )?;
    let mut stage = |index, value| {
        candidate.stage(
            &state.graph,
            turn,
            index,
            value,
            affected,
            exact_core_eval::equivalent,
        )
    };
    if let Some(flags) = tail_flags::<SELECT>(question) {
        let start = data.cell(resource, ResourcePart::HasMore);
        for (offset, value) in flags.into_iter().enumerate() {
            stage(start + offset, value)?;
        }
    }
    if let Some(index) = state.failure_cell(resource) {
        let cause = data.cause(resource, question);
        stage(index, exact_core_data::Failure::option(cause))?;
    }
    let value = match question {
        Question::Sample(value) | Question::Baked { value, .. } | Question::Unmount(value) => {
            Some(value.clone())
        }
        Question::Ask { args, .. } if !data.is_current(resource) => state
            .kept_seed
            .as_deref()
            .and_then(|kept| kept.match_resource(plan, resource, args)),
        _ => None,
    };
    if let Some(value) = value {
        let next = state.resource_write(resource, value);
        stage(cell(plan, resource, ResourcePart::Value), next)?;
    }
    if question.list_changed() {
        let index = cell(plan, resource, ResourcePart::Value);
        if const { SELECT & crate::PAGINATED != 0 } {
            if let Some(lengths) = question.page_lengths() {
                // An empty append and an equal-length refresh also replace
                // the page chain. Each landing owns a fresh set of lengths.
                return candidate.stage(
                    &state.graph,
                    turn,
                    index,
                    lengths,
                    affected,
                    exact_core_eval::same,
                );
            }
        }
        let turn_value = Value::Bool(state.graph.slots[index].value != Value::Bool(true));
        stage(index, turn_value)?;
    }
    Ok(())
}

pub(super) fn stage_reply(
    plan: &Plan,
    state: &State,
    turn: &mut Turn<'_>,
    candidate: &mut Candidate<Value>,
    affected: &mut BTreeSet<usize>,
    resource: usize,
    answer: exact_core_data::Answer,
) -> Result<(), CoreFault> {
    let current = answer.is_ok() || state.data.as_ref().is_some_and(|d| d.is_current(resource));
    stage_flags(
        plan,
        state,
        turn,
        candidate,
        affected,
        resource,
        false,
        answer.is_err(),
        current,
    )?;
    if let Some(index) = state.failure_cell(resource) {
        candidate.stage(
            &state.graph,
            turn,
            index,
            exact_core_data::Failure::option(answer.as_ref().err()),
            affected,
            exact_core_eval::equivalent,
        )?;
    }
    if let Ok(value) = answer {
        candidate.stage(
            &state.graph,
            turn,
            cell(plan, resource, ResourcePart::Value),
            state.resource_write(resource, value),
            affected,
            exact_core_eval::equivalent,
        )?;
    }
    Ok(())
}

/// The committed writes at the carrier boundary. A continuation is a second turn and can
/// refuse after the mutation result has committed.
#[derive(Debug)]
pub struct Delivered {
    /// Whether the answer itself committed, before any follow-up turns.
    pub answer_committed: bool,
    pub writes: Vec<SlotsId>,
    pub refused: Option<(Option<ActionsId>, ActionError)>,
}

impl<const SELECT: u32> Session<true, SELECT> {
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn retained_work(&self) -> Option<String> {
        self.state
            .as_ref()?
            .data
            .as_ref()
            .map(|d| d.retained_work())
    }

    /// Member record reads and reply writes at this family, including projections.
    #[cfg(debug_assertions)]
    pub fn member_work(&self, family: usize) -> Option<(usize, usize)> {
        self.state.as_ref()?.data.as_ref()?.member_work(family)
    }

    /// The aggregate recorded by a successful member call, while no member is failed.
    pub fn member_call_write(&self, family: usize) -> Option<&Value> {
        let data = self.state.as_ref()?.data.as_ref()?;
        if data.failed_family(family) {
            return None;
        }
        data.aggregate(family, None)
    }

    /// The canonical asked arguments currently held for root resource `index`, if any.
    pub fn resource_asked(&self, index: usize) -> Option<&[Value]> {
        self.state.as_ref()?.data.as_ref()?.resource_asked(index)
    }
    pub fn work_state(&self, cap: Capability) -> TicketState {
        self.state
            .as_ref()
            .and_then(|state| state.data.as_ref())
            .map_or(TicketState::Unknown, |data| data.state(cap))
    }

    pub fn take_calls(&mut self) -> Vec<Issued> {
        self.state
            .as_mut()
            .and_then(|state| state.data.as_mut())
            .map_or_else(Vec::new, |data| data.take_calls())
    }

    pub fn take_http(&mut self) -> Vec<IssuedHttp> {
        self.state
            .as_mut()
            .and_then(|state| state.data.as_mut())
            .map_or_else(Vec::new, |data| data.take_http())
    }

    /// The target of a live capability, from its issuing record.
    pub fn work_target(&self, cap: Capability) -> Option<exact_core_data::Target> {
        self.state.as_ref()?.data.as_ref()?.target(cap)
    }

    /// Resolve the source and any single resource in the issuing session.
    /// A later design publication can number its strings differently.
    pub fn work_source(&self, target: crate::WorkTarget) -> (&str, Option<usize>) {
        use crate::WorkTarget;
        let (source, resource) = match target {
            WorkTarget::Resource(index) => (self.plan.resources[index].source, Some(index)),
            WorkTarget::Member { family, .. } => (self.plan.resources[family].source, None),
            WorkTarget::Mutation { source, .. } => (source, None),
        };
        (self.plan.str(source), resource)
    }

    pub fn is_http(&self, cap: Capability) -> bool {
        let data = self.state.as_ref().and_then(|state| state.data.as_ref());
        data.zip(self.work_target(cap))
            .is_some_and(|(data, target)| data.is_http(target))
    }

    pub fn take_cancelled(&mut self) -> Vec<u64> {
        self.state
            .as_mut()
            .and_then(|state| state.data.as_mut())
            .map_or_else(Vec::new, |data| data.take_cancelled())
    }

    pub fn work_events(&mut self) -> Events {
        self.state
            .as_mut()
            .and_then(|state| state.data.as_mut())
            .map_or_else(Events::default, |data| data.take_events())
    }

    /// The result type from the issuing record of a live app call.
    pub fn call_type(&self, cap: Capability) -> Option<exact_plan::TypesId> {
        let data = self.state.as_ref()?.data.as_ref()?;
        let target = data.target(cap)?;
        (!data.is_http(target)).then(|| data.reply_type(&self.plan, target))
    }

    /// A live module call can fill only the space left by the retained pages.
    #[inline]
    pub fn call_page_budget(&self, cap: Capability) -> Option<(u64, usize)> {
        if SELECT & crate::PAGINATED == 0 {
            return None;
        }
        self.state.as_ref()?.data.as_ref()?.page_budget(cap)
    }

    /// Waiting sends exclude the in-flight head.
    pub fn queued(&self, index: usize) -> usize {
        self.state
            .as_ref()
            .and_then(|s| s.data.as_ref())
            .filter(|_| index < self.plan.mutations.len())
            .map_or(0, |d| d.waiting(index))
    }

    /// Settle the answer at the delivery clock. Schedulers observe its committed work
    /// through `due` and can run it separately.
    pub fn settle_answer(
        &mut self,
        cap: Capability,
        value: Option<Value>,
    ) -> Result<Vec<SlotsId>, ActionError> {
        let receipt = self.settle_reply(
            cap,
            value.ok_or_else(exact_core_data::Failure::unspecified),
            |_, _| Ok(()),
        )?;
        receipt.refused.map_or(Ok(receipt.writes), |(_, e)| Err(e))
    }

    /// Land the reply at the sampled delivery time. A refused reservation leaves both
    /// the clock and the capability available for retry.
    pub fn deliver_at(
        &mut self,
        cap: Capability,
        value: Option<Value>,
        now: Option<f64>,
    ) -> Result<Delivered, ActionError> {
        self.deliver_answer_at(
            cap,
            value.ok_or_else(exact_core_data::Failure::unspecified),
            now,
        )
    }

    pub fn deliver_answer_at(
        &mut self,
        cap: Capability,
        value: exact_core_data::Answer,
        now: Option<f64>,
    ) -> Result<Delivered, ActionError> {
        if SELECT & crate::SCHEDULED != 0 && self.state.as_ref().is_some_and(|s| s.schedule) {
            return scheduled::deliver(self, cap, value, now);
        }
        self.sampled(now, ActionError::MissingRouter, |s| {
            s.settle_reply(cap, value, |_, _| Ok(()))
        })
    }

    /// Settle a reply without automatically draining `Due::Then` / `Due::Queue` continuations
    /// (used by explicit-landing differential harnesses).
    pub fn deliver_answer_unlanded(
        &mut self,
        cap: Capability,
        value: exact_core_data::Answer,
        now: Option<f64>,
    ) -> Result<Delivered, ActionError> {
        self.sampled(now, ActionError::MissingRouter, |s| {
            s.settle_reply(cap, value, |_, _| Ok(()))
        })
    }

    /// A delivery's outcome. A host recording writes on a refused continuation also reads
    /// the committed answer from `deliver_at`.
    pub fn settle_work(
        &mut self,
        cap: Capability,
        value: Option<Value>,
    ) -> Result<Vec<SlotsId>, ActionError> {
        let receipt = self.deliver_at(cap, value, None)?;
        receipt.refused.map_or(Ok(receipt.writes), |(_, e)| Err(e))
    }

    /// Recompute readers of app-source overlays without spending a work capability.
    #[cfg(not(exact_core_no_std))]
    pub fn overlay_resources(
        &mut self,
        values: Vec<(usize, Value)>,
    ) -> Result<Vec<SlotsId>, ActionError> {
        self.settle_with_reply(
            &Context::default(),
            |_, _| Ok(ActionIntents::default()),
            |_, _| Ok(()),
            None,
            false,
            values,
            #[cfg(feature = "app-modules")]
            None,
        )
    }

    /// Commit one subscription value without spending the resource's end token.
    /// The book still owns cancellation when its gate closes or arguments change.
    #[cfg(feature = "app-modules")]
    pub fn publish_module_value(
        &mut self,
        cap: Capability,
        value: Value,
    ) -> Result<Vec<SlotsId>, ActionError> {
        let Some(crate::WorkTarget::Resource(index)) = self.work_target(cap) else {
            return Err(ActionError::MissingRouter);
        };
        let row = &self.plan.resources[index];
        if !matches!(self.work_state(cap), TicketState::Live)
            || !self
                .plan
                .module_named(self.plan.str(row.source))
                .is_some_and(|m| m.live && self.plan.str(m.package).starts_with("local/"))
            || !value.conforms(&self.plan, row.ty)
        {
            return Err(ActionError::MissingRouter);
        }
        self.settle_with_reply(
            &Context::default(),
            |_, _| Ok(ActionIntents::default()),
            |_, _| Ok(()),
            None,
            false,
            [],
            Some((index, value)),
        )
    }

    pub(super) fn settle_reply(
        &mut self,
        cap: Capability,
        mut value: exact_core_data::Answer,
        before_settlement: impl FnOnce(&mut Turn<'_>, &State) -> Result<(), CoreFault>,
    ) -> Result<Delivered, ActionError> {
        let (before, landed) = self.show(cap, &mut value);
        let result = self.settle_with_reply(
            &Context::default(),
            |_, _| Ok(ActionIntents::default()),
            before_settlement,
            Some((cap, value)),
            landed,
            [],
            #[cfg(feature = "app-modules")]
            None,
        );
        match result {
            Ok(writes) => Ok(Delivered {
                writes,
                refused: None,
                answer_committed: true,
            }),
            Err(error) => {
                if self.core.outcomes().len() == before
                    || !matches!(self.work_state(cap), TicketState::Consumed)
                {
                    return Err(error);
                }
                // A second refusal leaves the spent ticket's failure pending for a later turn.
                let Ok(writes) = self.settle(
                    &Context::default(),
                    |_, _| Ok(ActionIntents::default()),
                    |_, _| Ok(()),
                ) else {
                    return Err(error);
                };
                Ok(Delivered {
                    writes,
                    refused: Some((None, error)),
                    answer_committed: false,
                })
            }
        }
    }
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    /// Whether root resource `index` currently holds a live-confirmed answer (`current(r)`).
    pub fn is_resource_current(&self, index: usize) -> bool {
        self.state
            .as_ref()
            .and_then(|s| s.data.as_ref())
            .is_some_and(|d| d.is_current(index))
    }

    pub fn resource_value(&self, index: usize) -> Option<&Value> {
        if !DATA {
            return None;
        }
        let state = self.state.as_ref()?;
        self.plan.resources.get(index)?;
        if let Some(value) = state.data.as_ref()?.aggregate(index, None) {
            return Some(value);
        }
        Some(state.resource_cell(index))
    }

    /// Let the carrier adopt each newly settled compiled value once. Call after
    /// dropping the prior projection so its references do not block release.
    pub fn visit_baked(&mut self, mut adopt: impl FnMut(&str, &[Value], &Value)) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        let Some(data) = state.data.as_ref() else {
            return;
        };
        for (i, args) in data.take_baked() {
            adopt(
                self.plan.str(self.plan.resources[i].source),
                args,
                state.resource_cell(i),
            );
            state.baked.entry(i).or_insert_with(|| Baked {
                cell: data.cell(i, ResourcePart::Value),
                ..Default::default()
            });
        }
        for baked in state.baked.values_mut() {
            baked.release(&mut state.graph.slots[baked.cell].value);
        }
    }

    pub fn due(&self) -> Option<(f64, crate::Due)> {
        self.due_for_clock(false)
    }

    /// A live update wait joins an outstanding publication. A virtual clock
    /// has no presenter and observes the timer's nominal beat.
    pub fn due_for_clock(&self, live: bool) -> Option<(f64, crate::Due)> {
        let live_time = self
            .state
            .as_ref()?
            .live_times
            .as_deref()
            .and_then(|lt| lt.due())
            .map(|at| (at, crate::Due::LiveTime));
        [self.task_due(live), live_time]
            .into_iter()
            .flatten()
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
    }

    /// First deadline that can run application work during a seek.
    pub fn task_due(&self, live: bool) -> Option<(f64, crate::Due)> {
        let state = self.state.as_ref()?;
        let data = if DATA {
            state.data.as_ref().and_then(|d| d.due())
        } else {
            None
        };
        let timer = if const { SELECT & crate::TIMERS != 0 } {
            timers::due(
                &state.timers,
                &self.plan,
                live && self.core.awaiting_presentation(),
            )
            .map(|(at, i)| (at, crate::Due::Timer(i)))
        } else {
            None
        };
        [data, timer]
            .into_iter()
            .flatten()
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
    }

    /// Visit each eligible item through the cutoff. Returns `false` if the per-advance
    /// timer fire limit was exhausted before all due items ran.
    pub fn visit_due(
        &mut self,
        through: f64,
        visit: impl FnMut(&mut Self, f64, crate::Due) -> bool,
    ) -> bool {
        self.visit_due_bounded(through, true, visit)
    }

    /// Like [`Self::visit_due`], capping either total fires (`limit_total = true`, live clock)
    /// or consecutive fires at the same timestamp (`limit_total = false`, seek clock).
    pub fn visit_due_bounded(
        &mut self,
        through: f64,
        limit_total: bool,
        visit: impl FnMut(&mut Self, f64, crate::Due) -> bool,
    ) -> bool {
        self.visit_clock_due(through, limit_total, false, visit)
    }

    /// Recheck publication after each action. Even a timer in this batch
    /// can create a new update before the next timer is considered.
    pub fn visit_clock_due(
        &mut self,
        through: f64,
        limit_total: bool,
        live: bool,
        mut visit: impl FnMut(&mut Self, f64, crate::Due) -> bool,
    ) -> bool {
        self.visit_clock_batch(through, limit_total, live, 0, |session, at, due, _| {
            visit(session, at, due)
        })
    }

    /// A host can shorten the cutoff to finish the current deadline, then
    /// resume with the fires already charged to the same advance.
    pub fn visit_clock_batch(
        &mut self,
        through: f64,
        limit_total: bool,
        live: bool,
        fires: usize,
        visit: impl FnMut(&mut Self, f64, crate::Due, &mut f64) -> bool,
    ) -> bool {
        Self::visit_clock_batch_on(self, |s| s, through, limit_total, live, fires, visit)
    }

    /// Lend the caller its entire engine between firings so it can present
    /// each turn and deliver the layout observations the next action reads.
    pub fn visit_clock_batch_on<T>(
        owner: &mut T,
        session: impl Fn(&mut T) -> &mut Self,
        mut through: f64,
        limit_total: bool,
        live: bool,
        mut fires: usize,
        mut visit: impl FnMut(&mut T, f64, crate::Due, &mut f64) -> bool,
    ) -> bool {
        let mut deferred = Vec::new();
        let mut last_at = None;
        let mut exhausted = false;
        while let Some((at, due)) = session(owner)
            .due_for_clock(live)
            .filter(|(at, _)| *at <= through)
        {
            if !limit_total && last_at != Some(at.to_bits()) {
                fires = 0;
                last_at = Some(at.to_bits());
            }
            if fires >= crate::TIMER_FIRE_LIMIT {
                exhausted = true;
                break;
            }
            fires += 1;
            if !visit(owner, at, due, &mut through) {
                match due {
                    crate::Due::Queue(i) | crate::Due::Then(i) | crate::Due::Completion(i, _)
                        if DATA =>
                    {
                        if session(owner).defer_due_mutation(i, true) {
                            deferred.push(i);
                        }
                    }
                    _ => break,
                }
            }
        }
        for i in deferred {
            session(owner).defer_due_mutation(i, false);
        }
        !exhausted
    }

    /// Mark a mutation's queued head as deferred (stalled) or ready again.
    pub fn defer_due_mutation(&mut self, index: usize, deferred: bool) -> bool {
        if !DATA {
            return false;
        }
        self.state
            .as_mut()
            .and_then(|s| s.data.as_mut())
            .is_some_and(|book| book.defer(index, deferred))
    }

    /// Snapshot of root slots, derives, and resources used to detect whether a
    /// standing commit changed state since a stalled queue head refused.
    pub fn queue_stall_basis(&self) -> Vec<Value> {
        let mut basis = Vec::new();
        for (i, slot) in self.plan.slots.iter().enumerate() {
            if slot.owner.is_none() {
                if let Some(v) = self.slot(SlotsId(i as u32)) {
                    basis.push(v.clone());
                }
            }
        }
        for i in 0..self.plan.derives.len() {
            if let Some(v) = self.derive(exact_plan::DerivesId(i as u32)) {
                basis.push(v.clone());
            }
        }
        if DATA {
            basis.extend(
                (0..self.plan.resources.len()).filter_map(|i| self.resource_value(i).cloned()),
            );
        }
        basis
    }

    /// Run the first due action, queue head, or timer in its own transaction.
    pub fn run_due(&mut self) -> Result<Vec<SlotsId>, ActionError> {
        self.run_due_at(false, self.now_ms)
    }

    /// Run the first due action, queue head, or timer with explicit live-clock parameters.
    pub fn run_due_at(&mut self, live: bool, cutoff: f64) -> Result<Vec<SlotsId>, ActionError> {
        let Some((at, due)) = self.due_for_clock(live) else {
            return Ok(vec![]);
        };
        match due {
            crate::Due::LiveTime => self.tick_live_times(),
            crate::Due::Timer(index) if const { SELECT & crate::TIMERS != 0 } => {
                timers::step(self, index, live, cutoff)
            }
            crate::Due::Poll(index) if DATA => {
                let (old_key, now_ms, resource) = {
                    let state = self.state.as_mut().ok_or(ActionError::MissingRouter)?;
                    let old_key = state.change_key;
                    let now_ms = self.now_ms;
                    let resource = state
                        .data
                        .as_mut()
                        .and_then(|d| d.step_poll(index, &self.plan, now_ms, at, live, cutoff))
                        .ok_or(ActionError::MissingRouter)?;
                    state.change_key = Some(at);
                    (old_key, now_ms, resource)
                };
                let _ = now_ms;
                let res = self.settle(
                    &Context::default(),
                    |_, _| {
                        Ok(ActionIntents {
                            demands: BTreeMap::from([(resource, Demand::Refresh)]),
                            ..Default::default()
                        })
                    },
                    |_, _| Ok(()),
                );
                if let Some(state) = self.state.as_mut() {
                    state.change_key = old_key;
                }
                res
            }
            due if DATA
                && SELECT & crate::SCHEDULED != 0
                && self.state.as_ref().is_some_and(|s| s.schedule) =>
            {
                scheduled::step(self, at, due)
            }
            _ => Err(ActionError::Core(CoreVerdict::Refused(
                exact_core::RefusalCause::Fault(CoreFault::InvalidPlan),
            ))),
        }
    }

    /// Drained work events for turn records; empty on products without data links.
    pub fn take_work_events(&mut self) -> Events {
        if DATA {
            self.state
                .as_mut()
                .and_then(|s| s.data.as_mut())
                .map_or_else(Events::default, |d| d.take_events())
        } else {
            Events::default()
        }
    }
}
