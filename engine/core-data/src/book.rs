use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use core::any::Any;
use exact_plan::SlotsId;

pub struct MutationEffects {
    pub flags: Vec<(usize, bool, Option<Failure>)>,
    pub value: Option<(SlotsId, Value)>,
    pub refresh: Vec<usize>,
    prepared: Box<dyn Any>,
}

type Project =
    fn(&dyn Book, usize, usize, usize, Option<&BTreeMap<usize, Question>>) -> Option<Value>;

/// A borrowed view keeps optional page operations out of the book's vtable.
/// Only a paginated product supplies a projection reader.
pub struct ResourceRows<'a> {
    rows: &'a [Resource],
    slots: usize,
    project: Option<Project>,
}

impl<'a> ResourceRows<'a> {
    pub fn stand_ins(&self) -> impl Iterator<Item = &'a Value> {
        self.rows.iter().map(|row| &row.placeholder)
    }
}

impl dyn Book {
    /// Newly committed compiled answers, in declaration order.
    pub fn take_baked(&self) -> impl Iterator<Item = (usize, &[Value])> {
        self.resources()
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let baked = row.baked.as_ref()?;
                baked
                    .ready
                    .replace(false)
                    .then_some((i, baked.args.as_slice()))
            })
    }

    pub fn stand_in(&self, index: usize) -> &Value {
        &self.resources().rows[index].placeholder
    }

    pub fn page_budget(&self, cap: Capability) -> Option<(u64, usize)> {
        let Target::Resource(index) = self.target(cap)? else {
            return None;
        };
        Some(self.resources().rows[index].pages()?.remaining())
    }

    pub fn page_answer(
        &self,
        index: usize,
        plan: &Plan,
        run: Run,
        scope: &mut dyn Scope,
        answer: Answer,
    ) -> Result<Question, Trap> {
        self.resources()
            .rows
            .get(index)
            .and_then(Resource::pages)
            .ok_or(Trap::Malformed { pc: 0 })?
            .answer(plan, run, scope, answer)
    }

    pub fn page_projections(&self, index: usize) -> Option<&projection::Cache> {
        Some(&self.resources().rows.get(index)?.pages()?.projection)
    }

    #[cfg(debug_assertions)]
    pub fn page_materialized(&self, index: usize) -> Option<bool> {
        let pages = self.resources().rows.get(index)?.pages()?;
        Some(pages.aggregate.get().is_some())
    }

    pub fn projected(
        &self,
        cell: usize,
        derive: usize,
        questions: Option<&BTreeMap<usize, Question>>,
    ) -> Option<Value> {
        let rows = self.resources();
        (rows.project?)(self, rows.slots, cell, derive, questions)
    }
}

/// The implementation is named only by a selected source link. Prepared
/// work crosses back into the same book after the core seals the turn.
pub trait Book: Any {
    #[cfg(debug_assertions)]
    fn retained_work(&self) -> String;
    #[cfg(debug_assertions)]
    fn member_work(&self, family: usize) -> Option<(usize, usize)>;
    fn resources(&self) -> ResourceRows<'_>;
    fn sampled_rows(&self) -> &[usize];
    fn viewport_sample_mut(&mut self) -> Option<&mut viewport::Sample>;
    fn surface_rows(&self) -> &[usize];
    fn replace_terminal_surface(
        &mut self,
        sample: terminal_surface::Sample,
    ) -> Option<terminal_surface::Sample>;
    fn host_fact_rows(&self) -> &[usize];
    fn replace_window_page(
        &mut self,
        page: Option<exact_plan::page::Page>,
    ) -> Option<exact_plan::page::Page>;
    fn host_facts(&self) -> Option<&host_facts::HostFacts>;
    fn replace_host_facts(&mut self, facts: host_facts::HostFacts)
        -> Option<host_facts::HostFacts>;
    #[cfg(not(exact_core_no_std))]
    fn enable_accounts(&mut self) -> String;
    #[cfg(not(exact_core_no_std))]
    fn account_seal(&self) -> Option<&str>;
    #[cfg(not(exact_core_no_std))]
    fn note_account_answer(&mut self, resource: usize, value: &Value);
    fn due(&self) -> Option<(f64, Due)>;
    fn step_poll(
        &mut self,
        index: usize,
        plan: &Plan,
        now_ms: f64,
        nominal: f64,
        live: bool,
        cutoff: f64,
    ) -> Option<usize>;
    fn reschedule_poll(&mut self, index: usize, nominal: f64, done: f64, cutoff: f64);
    fn set_follow(&mut self, index: usize, armed: bool, now: f64);
    fn next_failure(&self, index: usize) -> Option<&Value>;
    fn finish_follow(&mut self, index: usize, now: f64);
    fn defer(&mut self, index: usize, deferred: bool) -> bool;
    fn waiting(&self, index: usize) -> usize;
    fn binding(&self, index: usize) -> usize;
    fn bind(&mut self, index: usize, binding: usize);
    fn cell(&self, index: usize, part: ResourcePart) -> usize;
    fn is_current(&self, index: usize) -> bool;
    fn question_current(&self, index: usize, question: &Question) -> bool;
    fn failure_readers(&self) -> &[usize];
    #[cfg(not(exact_core_no_std))]
    fn failure_message(&self, index: usize) -> Option<&str>;
    fn cause<'a>(&'a self, resource: usize, question: &'a Question) -> Option<&'a Failure>;
    fn ask(
        &self,
        index: usize,
        plan: &Plan,
        run: Run,
        scope: &mut dyn Scope,
        demand: Demand,
        prior: Option<&Question>,
        layout: Option<Value>,
    ) -> Result<Option<Question>, Trap>;
    fn state(&self, cap: Capability) -> TicketState;
    /// The target of a live capability, from its issuing record.
    fn target(&self, cap: Capability) -> Option<Target>;
    fn is_http(&self, target: Target) -> bool;
    /// The canonical asked arguments currently held for root resource `index`, if any.
    fn resource_asked(&self, index: usize) -> Option<&[Value]>;
    /// The type a reply to this target settles: the resource's or the mutation's.
    fn reply_type(&self, plan: &Plan, target: Target) -> TypesId;
    /// The reply to `target`, decoded against `held`, the value a resource holds.
    fn decode(&self, plan: &Plan, target: Target, body: &[u8], held: Option<&Value>) -> Answer;
    fn member_answer(
        &self,
        family: usize,
        id: usize,
        answer: Answer,
        prior: Option<Question>,
    ) -> Question;
    fn indexed_changes(
        &self,
        plan: &Plan,
        region: u32,
        questions: &BTreeMap<usize, Question>,
    ) -> Option<BTreeMap<usize, Value>>;
    fn aggregate<'a>(&'a self, family: usize, question: Option<&'a Question>) -> Option<&'a Value>;
    fn failed_family(&self, index: usize) -> bool;
    fn member_value(&self, family: usize, id: usize) -> Option<&Value>;
    fn body_failure(&self, plan: &Plan, target: Target, body: &[u8]) -> Failure;
    fn take_calls(&mut self) -> Vec<Issued>;
    fn take_http(&mut self) -> Vec<IssuedHttp>;
    fn take_cancelled(&mut self) -> Vec<u64>;
    fn take_events(&mut self) -> Events;
    fn reserve_failure(&mut self) -> Result<(), CoreFault>;
    fn pending_failures(&self) -> &[(Target, u64, Failure)];
    fn settled_failures(&mut self);
    fn spent(
        &mut self,
        cap: Capability,
        refused: Option<Failure>,
        outcome: Result<(), Option<&str>>,
    );
    fn mutations(
        &self,
        plan: &Plan,
        sends: Vec<Send>,
        writes: &mut Vec<(SlotsId, Value)>,
        head: Option<usize>,
        landed: Option<(Capability, Answer)>,
    ) -> Result<Option<MutationEffects>, CoreFault>;
    fn prepare<'a>(
        &mut self,
        plan: &Plan,
        turn: &mut Turn<'_>,
        questions: BTreeMap<usize, Question>,
        mutations: Option<MutationEffects>,
        reads: &dyn Fn(usize) -> Option<RootReads<'a>>,
    ) -> Result<Box<dyn Any>, CoreFault>;
    fn install(&mut self, prepared: Box<dyn Any>, now: f64);
    #[cfg(not(exact_core_no_std))]
    fn canonical_encode(&self, omit_cached: bool, out: &mut Vec<u8>) -> BTreeMap<u64, u64>;
}

impl<
        const SENDS: bool,
        const CALLS: bool,
        const MEMBERS: bool,
        const PAGINATED: bool,
        const F: usize,
    > Book for Data<SENDS, CALLS, MEMBERS, PAGINATED, F>
{
    #[cfg(debug_assertions)]
    fn member_work(&self, index: usize) -> Option<(usize, usize)> {
        Some(self.resources.get(index)?.family()?.live.work())
    }
    #[cfg(debug_assertions)]
    fn retained_work(&self) -> String {
        let live: BTreeMap<_, _> = self.live.iter().collect();
        format!(
            "tickets {} {live:?} retired {:?} pending {:?} sent {} mutations {:?} due {:?} writers {:?}",
            self.next,
            self.retired.iter().collect::<Vec<_>>(),
            self.pending_failures,
            self.sent,
            self.mutations,
            self.due(),
            self.refresh_writers
        )
    }

    fn due(&self) -> Option<(f64, Due)> {
        let mutation = if SENDS { Data::due(self) } else { None };
        let poll = self.polls.as_ref().and_then(|p| p.due());
        [mutation, poll]
            .into_iter()
            .flatten()
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
    }
    fn step_poll(
        &mut self,
        index: usize,
        plan: &Plan,
        now_ms: f64,
        nominal: f64,
        live: bool,
        cutoff: f64,
    ) -> Option<usize> {
        self.polls
            .as_mut()?
            .step(index, plan, now_ms, nominal, live, cutoff)
    }
    fn reschedule_poll(&mut self, index: usize, nominal: f64, done: f64, cutoff: f64) {
        if let Some(polls) = self.polls.as_mut() {
            polls.reschedule_live(index, nominal, done, cutoff);
        }
    }
    fn set_follow(&mut self, index: usize, armed: bool, now: f64) {
        if SENDS {
            Data::set_follow(self, index, armed, now);
        }
    }
    fn next_failure(&self, index: usize) -> Option<&Value> {
        self.mutations[index].next_failure()
    }
    fn finish_follow(&mut self, index: usize, now: f64) {
        Data::finish_follow(self, index, now);
    }
    fn defer(&mut self, index: usize, deferred: bool) -> bool {
        SENDS && Data::defer(self, index, deferred)
    }
    fn waiting(&self, index: usize) -> usize {
        if SENDS {
            Data::waiting(self, index)
        } else {
            0
        }
    }
    fn resources(&self) -> ResourceRows<'_> {
        ResourceRows {
            rows: &self.resources,
            slots: self.local_slots,
            project: if PAGINATED {
                Some(projection::read)
            } else {
                None
            },
        }
    }

    fn sampled_rows(&self) -> &[usize] {
        self.viewport.as_ref().map_or(&[], |view| &view.rows)
    }
    fn viewport_sample_mut(&mut self) -> Option<&mut viewport::Sample> {
        Some(&mut self.viewport.as_mut()?.sample)
    }
    fn surface_rows(&self) -> &[usize] {
        self.terminal_surface
            .as_ref()
            .map_or(&[], |surf| &surf.rows)
    }
    fn replace_terminal_surface(
        &mut self,
        sample: terminal_surface::Sample,
    ) -> Option<terminal_surface::Sample> {
        let surf = self.terminal_surface.as_mut()?;
        (surf.sample != sample).then(|| core::mem::replace(&mut surf.sample, sample))
    }
    fn replace_window_page(
        &mut self,
        page: Option<exact_plan::page::Page>,
    ) -> Option<exact_plan::page::Page> {
        let facts = &mut self.host_facts.as_mut()?.facts;
        core::mem::replace(&mut facts.window_page, page)
    }
    fn host_fact_rows(&self) -> &[usize] {
        self.host_facts.as_ref().map_or(&[], |h| &h.rows)
    }
    fn host_facts(&self) -> Option<&host_facts::HostFacts> {
        self.host_facts.as_ref().map(|h| &h.facts)
    }
    fn replace_host_facts(
        &mut self,
        facts: host_facts::HostFacts,
    ) -> Option<host_facts::HostFacts> {
        let host = self.host_facts.as_mut()?;
        (host.facts != facts).then(|| core::mem::replace(&mut host.facts, facts))
    }
    #[cfg(not(exact_core_no_std))]
    fn enable_accounts(&mut self) -> String {
        let acc = self
            .account
            .get_or_insert_with(|| Box::new(AccountState::fresh()));
        acc.seal.clone()
    }
    #[cfg(not(exact_core_no_std))]
    fn account_seal(&self) -> Option<&str> {
        self.account.as_deref().map(|a| a.seal.as_str())
    }
    #[cfg(not(exact_core_no_std))]
    fn note_account_answer(&mut self, resource: usize, value: &Value) {
        if let Some(acc) = self.account.as_deref_mut() {
            if self
                .resources
                .get(resource)
                .is_some_and(|r| r.source == "exactAccount")
            {
                acc.cached = Some(value.clone());
            }
        }
    }

    fn binding(&self, index: usize) -> usize {
        self.resources[index].binding
    }

    fn bind(&mut self, index: usize, binding: usize) {
        self.resources[index].binding = binding;
    }

    fn failure_readers(&self) -> &[usize] {
        &self.failure_readers
    }

    #[cfg(not(exact_core_no_std))]
    fn failure_message(&self, index: usize) -> Option<&str> {
        self.resources.get(index)?.held.failure.as_deref()
    }

    fn cause<'a>(&'a self, resource: usize, question: &'a Question) -> Option<&'a Failure> {
        match question {
            Question::Rejected { cause, .. } => Some(cause),
            Question::Pages(update) if PAGINATED => update.get::<pages::Change>()?.cause(),
            Question::Family(update) if MEMBERS => {
                update.cause(&self.resources[resource].family()?.live)
            }
            _ => None,
        }
    }

    fn cell(&self, index: usize, part: ResourcePart) -> usize {
        Data::cell(self, index, part)
    }

    fn is_current(&self, index: usize) -> bool {
        Data::is_current(self, index)
    }

    fn question_current(&self, index: usize, question: &Question) -> bool {
        Data::question_current(self, index, question)
    }

    fn ask(
        &self,
        index: usize,
        plan: &Plan,
        run: Run,
        scope: &mut dyn Scope,
        demand: Demand,
        prior: Option<&Question>,
        layout: Option<Value>,
    ) -> Result<Option<Question>, Trap> {
        let sample = layout
            .or_else(|| {
                self.viewport
                    .as_ref()
                    .filter(|v| v.rows.binary_search(&index).is_ok())
                    .and_then(|v| (v.project)(plan, self.resources[index].ty, &v.sample))
            })
            .or_else(|| {
                self.terminal_surface
                    .as_ref()
                    .filter(|s| s.rows.binary_search(&index).is_ok())
                    .and_then(|s| (s.project)(plan, self.resources[index].ty, &s.sample))
            })
            .or_else(|| {
                self.host_facts
                    .as_ref()
                    .filter(|h| h.rows.binary_search(&index).is_ok())
                    .and_then(|h| (h.project)(plan, &plan.resources[index], &h.facts))
            })
            .or_else(|| self.polls.as_ref().and_then(|p| p.value(index).cloned()));
        #[cfg(not(exact_core_no_std))]
        let (sample, seal) = {
            let sample = sample.or_else(|| {
                self.account
                    .as_deref()
                    .filter(|_| self.resources[index].source == "exactAccount")
                    .and_then(|a| a.cached.clone())
            });
            let seal = self.account.as_deref().map(|a| a.seal.as_str());
            (sample, seal)
        };
        #[cfg(exact_core_no_std)]
        let seal: Option<&str> = None;
        self.resources[index]
            .ask::<MEMBERS, PAGINATED>(plan, run, scope, demand, prior, sample, seal)
    }

    fn state(&self, cap: Capability) -> TicketState {
        Data::state(self, cap)
    }

    fn is_http(&self, target: Target) -> bool {
        match target {
            Target::Resource(index) | Target::Member { family: index, .. } => {
                self.resources[index].is_http()
            }
            Target::Mutation { fetch, .. } => fetch.is_some(),
        }
    }

    fn target(&self, cap: Capability) -> Option<Target> {
        Data::target(self, cap)
    }

    fn resource_asked(&self, index: usize) -> Option<&[Value]> {
        self.resources.get(index)?.held.asked.as_deref()
    }

    fn reply_type(&self, plan: &Plan, target: Target) -> TypesId {
        match target {
            Target::Resource(index) | Target::Member { family: index, .. } => {
                self.resources[index].ty
            }
            Target::Mutation { index, .. } => plan.mutations[index].ty,
        }
    }

    fn decode(&self, plan: &Plan, target: Target, body: &[u8], held: Option<&Value>) -> Answer {
        let value = match target {
            Target::Resource(index) | Target::Member { family: index, .. } => {
                self.resources[index].decode::<PAGINATED>(plan, body, held)?
            }
            Target::Mutation { index, fetch, .. } => {
                self.decode_mutation(plan, index, fetch.ok_or_else(Failure::unspecified)?, body)
            }
        };
        value.ok_or_else(|| self.body_failure(plan, target, body))
    }

    fn member_answer(
        &self,
        family: usize,
        id: usize,
        answer: Answer,
        prior: Option<Question>,
    ) -> Question {
        assert!(MEMBERS, "selected member delivery");
        let f = self.resources[family].family().expect("live member");
        let mut land = match prior {
            Some(Question::Family(change)) => change
                .payload
                .downcast::<members::Land>()
                .expect("member reply"),
            None => Box::new(members::Land::new(&f.live)),
            _ => unreachable!("member answers precede reasks"),
        };
        land.add(&f.live, id, answer, self.resources[family].context);
        ListChange::reply(land)
    }
    fn indexed_changes(
        &self,
        plan: &Plan,
        region: u32,
        questions: &BTreeMap<usize, Question>,
    ) -> Option<BTreeMap<usize, Value>> {
        if !MEMBERS {
            return None;
        }
        let family = members::indexed_family(plan, region)?;
        let Question::Family(change) = questions.get(&family)? else {
            return None;
        };
        let live = &self.resources[family].family()?.live;
        Some(change.get::<members::Land>()?.positions(live))
    }
    fn aggregate<'a>(&'a self, family: usize, question: Option<&'a Question>) -> Option<&'a Value> {
        if PAGINATED {
            if let Some(pages) = self.resources[family].pages() {
                return Some(pages.aggregate(question));
            }
        }
        if !MEMBERS {
            return None;
        }
        let live = &self.resources[family].family()?.live;
        Some(match question {
            Some(Question::Family(change)) => change.aggregate(live),
            _ => live.aggregate(),
        })
    }
    fn failed_family(&self, index: usize) -> bool {
        MEMBERS
            && self.resources[index]
                .family()
                .is_some_and(|f| f.live.failed())
    }
    fn member_value(&self, family: usize, id: usize) -> Option<&Value> {
        if !MEMBERS {
            return None;
        }
        let f = self.resources.get(family)?.family()?;
        Some(f.live.value(id))
    }

    fn body_failure(&self, plan: &Plan, target: Target, body: &[u8]) -> Failure {
        let diagnostic = self.fetch_link.and_then(|link| link.failure);
        let Some(diagnostic) = diagnostic else {
            return Failure::unspecified();
        };
        let row = match target {
            Target::Resource(index) | Target::Member { family: index, .. } => {
                self.resources[index].fetch.as_ref().map(|(row, _)| row)
            }
            Target::Mutation { fetch, .. } => fetch.and_then(|i| plan.fetches.get(i)),
        };
        row.map_or_else(Failure::unspecified, |row| {
            diagnostic(plan, row, self.reply_type(plan, target), body)
        })
    }

    fn take_calls(&mut self) -> Vec<Issued> {
        Data::take_calls(self)
    }

    fn take_http(&mut self) -> Vec<IssuedHttp> {
        Data::take_http(self)
    }

    fn take_cancelled(&mut self) -> Vec<u64> {
        Data::take_cancelled(self)
    }

    fn take_events(&mut self) -> Events {
        Data::take_events(self)
    }

    fn reserve_failure(&mut self) -> Result<(), CoreFault> {
        Data::reserve_failure(self)
    }

    fn pending_failures(&self) -> &[(Target, u64, Failure)] {
        Data::pending_failures(self)
    }

    fn settled_failures(&mut self) {
        Data::settled_failures(self);
    }

    fn spent(
        &mut self,
        cap: Capability,
        refused: Option<Failure>,
        outcome: Result<(), Option<&str>>,
    ) {
        Data::spent(self, cap, refused, outcome);
    }

    fn mutations(
        &self,
        plan: &Plan,
        sends: Vec<Send>,
        writes: &mut Vec<(SlotsId, Value)>,
        head: Option<usize>,
        landed: Option<(Capability, Answer)>,
    ) -> Result<Option<MutationEffects>, CoreFault> {
        if !SENDS {
            return Ok(None);
        }
        let assigned: alloc::collections::BTreeSet<_> = writes
            .iter()
            .filter_map(|(id, _)| self.mutation_by_slot.get(id).copied())
            .collect();
        if assigned.is_empty()
            && head.is_none()
            && sends.is_empty()
            && landed.is_none()
            && !self
                .pending_failures()
                .iter()
                .any(|(t, _, _)| matches!(t, Target::Mutation { .. }))
        {
            return Ok(None);
        }
        let mut changes = Data::mutations(self, plan, sends, assigned, writes, head, landed)?;
        let flags = changes.flags().collect();
        let value = changes.value.take();
        let refresh = changes.refresh.clone();
        Ok(Some(MutationEffects {
            flags,
            value,
            refresh,
            prepared: Box::new(changes),
        }))
    }

    fn prepare<'a>(
        &mut self,
        plan: &Plan,
        turn: &mut Turn<'_>,
        questions: BTreeMap<usize, Question>,
        mutations: Option<MutationEffects>,
        reads: &dyn Fn(usize) -> Option<RootReads<'a>>,
    ) -> Result<Box<dyn Any>, CoreFault> {
        let bits = if let Some(mutations) = mutations {
            *mutations
                .prepared
                .downcast::<MutationChanges<F>>()
                .map_err(|_| CoreFault::InvalidPlan)?
        } else {
            MutationChanges::default()
        };
        Ok(Box::new(Data::prepare(
            self, plan, turn, questions, bits, reads,
        )?))
    }

    fn install(&mut self, prepared: Box<dyn Any>, now: f64) {
        Data::install(
            self,
            *prepared
                .downcast::<Prepared<F>>()
                .expect("same source work book"),
            now,
        );
    }

    #[cfg(not(exact_core_no_std))]
    fn canonical_encode(&self, omit_cached: bool, out: &mut Vec<u8>) -> BTreeMap<u64, u64> {
        let mut ticket_map = BTreeMap::new();
        out.extend_from_slice(&(self.resources.len() as u64).to_le_bytes());
        for row in &self.resources {
            out.push(u8::from(row.held.closed));
            out.push(u8::from(row.held.unmounted));
            if !omit_cached {
                match &row.held.asked {
                    None => out.push(0),
                    Some(args) => {
                        out.push(1);
                        let bytes = Value::list(args.clone()).to_bytes();
                        out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
                        out.extend_from_slice(&bytes);
                    }
                }
                match &row.held.answered {
                    None => out.push(0),
                    Some(args) => {
                        out.push(1);
                        let bytes = Value::list(args.clone()).to_bytes();
                        out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
                        out.extend_from_slice(&bytes);
                    }
                }
            }
            match row.held.active {
                None => out.push(0),
                Some(cap) => {
                    out.push(1);
                    let next = ticket_map.len() as u64;
                    let mapped = *ticket_map.entry(cap.ticket()).or_insert(next);
                    out.extend_from_slice(&mapped.to_le_bytes());
                }
            }
            match &row.held.failure {
                None => out.push(0),
                Some(msg) => {
                    out.push(1);
                    out.extend_from_slice(&(msg.len() as u64).to_le_bytes());
                    out.extend_from_slice(msg.as_bytes());
                }
            }
            if PAGINATED && row.pages().is_some() {
                out.push(2);
                row.pages().unwrap().canonical_encode(omit_cached, out);
            } else if let Some(family) = row.family() {
                out.push(1);
                family
                    .live
                    .canonical_encode(omit_cached, &mut ticket_map, out);
            } else {
                out.push(0);
            }
        }
        out.extend_from_slice(&(self.mutations.len() as u64).to_le_bytes());
        for mutation in &self.mutations {
            mutation.canonical_encode(&mut ticket_map, out);
        }
        let mut live_keys: Vec<_> = self.live.keys().copied().collect();
        live_keys.sort_unstable();
        for ticket in live_keys {
            let next = ticket_map.len() as u64;
            ticket_map.entry(ticket).or_insert(next);
        }
        out.extend_from_slice(&(self.pending_failures.len() as u64).to_le_bytes());
        for (target, _, failure) in &self.pending_failures {
            match target {
                Target::Resource(i) => {
                    out.push(1);
                    out.extend_from_slice(&(*i as u64).to_le_bytes());
                }
                Target::Member { family, id } => {
                    out.push(2);
                    out.extend_from_slice(&(*family as u64).to_le_bytes());
                    out.extend_from_slice(&(*id as u64).to_le_bytes());
                }
                Target::Mutation { index, .. } => {
                    out.push(3);
                    out.extend_from_slice(&(*index as u64).to_le_bytes());
                }
            }
            let bytes = failure.report().to_bytes();
            out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
            out.extend_from_slice(&bytes);
        }
        if let Some((at, due)) = self.due() {
            out.push(1);
            out.extend_from_slice(&at.to_bits().to_le_bytes());
            let (tag, idx) = match due {
                Due::Then(i) => (1u8, i as u64),
                Due::Completion(i, _) => (6, i as u64),
                Due::Queue(i) => (2, i as u64),
                Due::Timer(i) => (3, i as u64),
                Due::Poll(i) => (4, i as u64),
                Due::LiveTime => (5, 0),
            };
            out.push(tag);
            out.extend_from_slice(&idx.to_le_bytes());
        } else {
            out.push(0);
        }
        ticket_map
    }
}
