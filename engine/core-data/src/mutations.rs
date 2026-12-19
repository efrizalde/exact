use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::collections::{BTreeSet, VecDeque};
use alloc::rc::Rc;
use exact_plan::{MutationMode, SlotsId};

mod due;
pub(super) use due::Deadlines;

const OUTSTANDING: usize = 64;

pub struct Send {
    pub pc: usize,
    pub index: usize,
    pub source: exact_plan::StrId,
    pub args: Vec<Value>,
}

impl Send {
    /// Validation follows execution of the whole body, before any request or write lands.
    pub fn check_arguments(&self) -> Result<(), Trap> {
        super::arguments(&self.args, Some(self.pc))
    }
}

/// A send waiting or starting: its fetch row, its request (none when it cannot be
/// assembled) and its number among all sends.
#[derive(Clone)]
#[cfg_attr(debug_assertions, derive(Debug))]
struct Pending {
    source: exact_plan::StrId,
    fetch: Option<usize>,
    work: Result<Work, Failure>,
    seq: u64,
}

/// Committed work due at the same clock runs by kind, then by index.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Due {
    Then(usize),
    Completion(usize, exact_plan::ActionsId),
    Queue(usize),
    Timer(usize),
    Poll(usize),
    LiveTime,
}

impl Due {
    pub fn is_mutation(self) -> bool {
        matches!(self, Self::Then(_) | Self::Completion(..) | Self::Queue(_))
    }

    pub fn action(self, plan: &Plan) -> Option<exact_plan::ActionsId> {
        match self {
            Self::Then(i) => plan.mutations[i].then,
            Self::Completion(_, id) => Some(id),
            Self::Timer(i) => Some(plan.timers[i].action),
            _ => None,
        }
    }
}

/// Only the host-send root includes the call encoder in a product.
#[inline(never)]
fn host_call(target: &str, source: &str, args: Vec<Value>) -> Work {
    Work::Call(Call {
        forced: false,
        target: target.into(),
        source: source.into(),
        args: Value::list(args).to_bytes(),
    })
}

// F is zero in a product without failure arms. Such a mutation keeps just
// the original answer bit, including in the staged copy of its row.
#[derive(Clone)]
#[cfg_attr(debug_assertions, derive(Debug))]
struct Completion {
    seq: u64,
    action: exact_plan::ActionsId,
    error: Option<Value>,
}

#[derive(Clone)]
#[cfg_attr(debug_assertions, derive(Debug))]
struct Completions<const F: usize>([VecDeque<Completion>; F]);

impl<const F: usize> Default for Completions<F> {
    fn default() -> Self {
        Self(core::array::from_fn(|_| VecDeque::new()))
    }
}

#[derive(Clone, Default)]
#[cfg_attr(debug_assertions, derive(Debug))]
pub(crate) struct Mutation<const F: usize> {
    active: Vec<(Capability, u64)>,
    waiting: VecDeque<Rc<Pending>>,
    follow: bool,
    completions: Completions<F>,
    armed: Option<(u64, Due)>,
    deferred: bool,
    concluded: u64,
    failure: Option<Failure>,
}

impl<const F: usize> Mutation<F> {
    fn front(&self) -> Option<&Completion> {
        self.completions.0.first()?.front()
    }

    pub(super) fn next_failure(&self) -> Option<&Value> {
        self.front()?.error.as_ref()
    }

    // Each accepted failure gets its own action. In parallel mode only the
    // highest send number publishes its result to the shared status cells.
    fn conclude(&mut self, plan: &Plan, index: usize, seq: u64, failure: Option<Failure>) -> bool {
        let row = &plan.mutations[index];
        if let Some(queue) = self.completions.0.first_mut() {
            if let Some(failed) = plan.failure_action(index) {
                if let Some(action) = failure.as_ref().map(|_| failed).or(row.then) {
                    queue.push_back(Completion {
                        seq,
                        action,
                        error: failure.as_ref().map(|e| e.report().clone()),
                    });
                    self.follow = true;
                }
            }
        }
        self.follow |= failure.is_none() && row.then.is_some();
        let newest = row.mode != MutationMode::Parallel || seq >= self.concluded;
        if newest {
            self.concluded = seq;
            self.failure = failure;
        }
        newest
    }

    #[cfg(not(exact_core_no_std))]
    pub(crate) fn canonical_encode(&self, ticket_map: &mut BTreeMap<u64, u64>, out: &mut Vec<u8>) {
        out.extend_from_slice(&(self.active.len() as u64).to_le_bytes());
        for (cap, _) in &self.active {
            let next = ticket_map.len() as u64;
            let mapped = *ticket_map.entry(cap.ticket()).or_insert(next);
            out.extend_from_slice(&mapped.to_le_bytes());
        }
        out.extend_from_slice(&(self.waiting.len() as u64).to_le_bytes());
        for pending in &self.waiting {
            out.extend_from_slice(&pending.source.0.to_le_bytes());
            out.push(u8::from(pending.work.is_ok()));
        }
        if let Some(queue) = self.completions.0.first().filter(|q| !q.is_empty()) {
            out.push(2);
            out.extend_from_slice(&(queue.len() as u64).to_le_bytes());
            for Completion { seq, error, .. } in queue {
                out.push(u8::from(*seq == self.concluded));
                out.extend_from_slice(&error.as_ref().unwrap_or(&Value::NONE).to_bytes());
            }
        } else {
            out.push(u8::from(self.follow));
        }
        out.push(u8::from(self.armed.is_some()));
        out.push(u8::from(self.deferred));
        match &self.failure {
            None => out.push(0),
            Some(f) => {
                out.push(1);
                let bytes = f.report().to_bytes();
                out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
                out.extend_from_slice(&bytes);
            }
        }
    }
}

#[derive(Default)]
pub struct MutationChanges<const F: usize> {
    rows: BTreeMap<usize, Mutation<F>>,
    opens: Vec<(usize, Pending)>,
    opening: BTreeMap<usize, usize>,
    drops: Vec<Capability>,
    refresh_writers: BTreeMap<usize, usize>,
    assigned: BTreeSet<usize>,
    sent: u64,
    pub value: Option<(SlotsId, Value)>,
    pub refresh: Vec<usize>,
}

impl<const F: usize> MutationChanges<F> {
    fn staged(&mut self, index: usize, live: &[Mutation<F>]) -> Mutation<F> {
        self.rows
            .remove(&index)
            .unwrap_or_else(|| live[index].clone())
    }

    pub fn flags(&self) -> impl Iterator<Item = (usize, bool, Option<Failure>)> + '_ {
        self.rows.iter().map(|(&i, row)| {
            (
                i,
                !row.active.is_empty() || !row.waiting.is_empty() || self.opening.contains_key(&i),
                row.failure.clone(),
            )
        })
    }

    /// Each unsettled send is a writer of its declared refresh targets. A
    /// failure reconciles only targets whose last writer has gone.
    fn adjust_refreshes<const S: bool, const C: bool, const M: bool, const P: bool>(
        &mut self,
        data: &Data<S, C, M, P, F>,
        plan: &Plan,
        index: usize,
        delta: isize,
        ended: Option<bool>,
    ) -> Result<(), CoreFault> {
        if delta != 0 {
            for id in plan.mutations[index].refreshes.iter() {
                let resource = plan.mutation_refreshe(id).resource.0 as usize;
                let count = self
                    .refresh_writers
                    .entry(resource)
                    .or_insert_with(|| data.refresh_count(resource));
                *count = count
                    .checked_add_signed(delta)
                    .ok_or(CoreFault::InvalidPlan)?;
                if ended.is_some_and(|landed| landed || *count == 0) {
                    self.refresh.push(resource);
                }
            }
        }
        Ok(())
    }
}

impl<
        const SENDS: bool,
        const CALLS: bool,
        const MEMBERS: bool,
        const PAGINATED: bool,
        const F: usize,
    > Data<SENDS, CALLS, MEMBERS, PAGINATED, F>
{
    fn refresh_count(&self, resource: usize) -> usize {
        #[cfg(all(test, debug_assertions))]
        self.refresh_reads.set(self.refresh_reads.get() + 1);
        self.refresh_writers[resource]
    }

    /// Removes a spent send and returns its number.
    pub(crate) fn remove_mutation(&mut self, index: usize, cap: Capability) -> u64 {
        let active = &mut self.mutations[index].active;
        let seq = active
            .iter()
            .find(|(live, _)| *live == cap)
            .map_or(0, |a| a.1);
        active.retain(|(live, _)| *live != cap);
        seq
    }

    pub(crate) fn due(&self) -> Option<(f64, Due)> {
        let (at, due) = self.due.first()?;
        Some((f64::from_bits(at), due))
    }

    pub(crate) fn defer(&mut self, index: usize, deferred: bool) -> bool {
        let row = &mut self.mutations[index];
        if row.deferred == deferred || (deferred && row.armed.is_none()) {
            return false;
        }
        row.deferred = deferred;
        self.due.set(index, if deferred { None } else { row.armed });
        true
    }

    pub(crate) fn waiting(&self, index: usize) -> usize {
        self.mutations[index].waiting.len()
    }

    pub(crate) fn finish_follow(&mut self, index: usize, now: f64) {
        let row = &mut self.mutations[index];
        if let Some(queue) = row.completions.0.first_mut() {
            queue.pop_front();
            let more = !queue.is_empty();
            self.set_follow(index, more, now);
        }
    }

    pub(crate) fn set_follow(&mut self, index: usize, armed: bool, now: f64) {
        let mut row = core::mem::take(&mut self.mutations[index]);
        row.follow = armed;
        self.install_row(index, row, now);
    }

    pub(crate) fn install_row(&mut self, index: usize, mut row: Mutation<F>, now: f64) {
        let desired = if row.follow {
            Some(match row.front() {
                Some(c) => Due::Completion(index, c.action),
                None => Due::Then(index),
            })
        } else if row.active.is_empty() && !row.waiting.is_empty() {
            Some(Due::Queue(index))
        } else {
            None
        };
        let old = row.armed;
        if old.map(|(_, work)| work) != desired {
            row.armed = desired.map(|work| (now.max(0.).to_bits(), work));
            if !row.deferred {
                self.due.set(index, row.armed);
            }
        }
        self.mutations[index] = row;
    }

    pub fn mutations(
        &self,
        plan: &Plan,
        sends: Vec<Send>,
        assigned: BTreeSet<usize>,
        writes: &mut Vec<(SlotsId, Value)>,
        head: Option<usize>,
        landed: Option<(Capability, Answer)>,
    ) -> Result<MutationChanges<F>, CoreFault> {
        let mut result = MutationChanges {
            sent: self.sent,
            ..MutationChanges::default()
        };
        for &(target, seq, ref cause) in self.pending_failures() {
            let Target::Mutation { index, .. } = target else {
                continue;
            };
            result.adjust_refreshes(self, plan, index, -1, Some(false))?;
            let mut candidate = result.staged(index, &self.mutations);
            candidate.conclude(plan, index, seq, Some(cause.clone()));
            result.rows.insert(index, candidate);
        }
        if let Some((cap, value)) = landed {
            let Some(Target::Mutation { index, .. }) = self.target(cap) else {
                return Err(CoreFault::InvalidPlan);
            };
            let row = &plan.mutations[index];
            let mut candidate = result.staged(index, &self.mutations);
            let seq = candidate
                .active
                .iter()
                .find(|(live, _)| *live == cap)
                .map(|a| a.1)
                .ok_or(CoreFault::InvalidPlan)?;
            candidate.active.retain(|(live, _)| *live != cap);
            if candidate.conclude(plan, index, seq, value.as_ref().err().cloned()) {
                result.value = value
                    .as_ref()
                    .ok()
                    .map(|answer| (row.slot, Value::some(answer.clone())));
            }
            result.adjust_refreshes(self, plan, index, -1, Some(value.is_ok()))?;
            result.rows.insert(index, candidate);
        }
        if let Some(index) = head {
            let mut candidate = result.staged(index, &self.mutations);
            let next = candidate
                .waiting
                .pop_front()
                .ok_or(CoreFault::InvalidPlan)?;
            result.start(self, plan, index, &mut candidate, Rc::unwrap_or_clone(next))?;
            result.rows.insert(index, candidate);
        }
        for Send {
            index,
            source,
            args,
            ..
        } in sends
        {
            let row = &plan.mutations[index];
            let fetch = self.fetch_by_source.get(&source.0).copied();
            let work = if let Some(fetch) = fetch {
                let link = self.fetch_link.ok_or(CoreFault::InvalidPlan)?;
                let decl = &plan.fetches[fetch];
                if args.len() != plan.sources[decl.source.0 as usize].params.len as usize {
                    return Err(CoreFault::InvalidPlan);
                }
                #[cfg(not(exact_core_no_std))]
                let seal = self.account_seal();
                #[cfg(exact_core_no_std)]
                let seal = None;
                (link.request)(plan, decl, &args, seal).map(|request| {
                    Work::Http(HttpWork {
                        target: plan.str(row.name).into(),
                        request,
                        forced: false,
                        cacheable: false,
                    })
                })
            } else if CALLS {
                Ok(host_call(plan.str(row.name), plan.str(source), args))
            } else {
                return Err(CoreFault::InvalidPlan);
            };
            let mut candidate = result.staged(index, &self.mutations);
            let staged = result.opening.get(&index).copied().unwrap_or(0);
            let completed = candidate.completions.0.first().map_or(0, VecDeque::len);
            if completed >= OUTSTANDING {
                return Err(CoreFault::BudgetExceeded);
            }
            result.sent = result
                .sent
                .checked_add(1)
                .ok_or(CoreFault::ResourceExhausted)?;
            let pending = Pending {
                source,
                fetch,
                work,
                seq: result.sent,
            };
            let mut delta = 1;
            match row.mode {
                MutationMode::Queue
                    if candidate.follow
                        || staged > 0
                        || !candidate.active.is_empty()
                        || !candidate.waiting.is_empty() =>
                {
                    if candidate.waiting.len() >= OUTSTANDING {
                        return Err(CoreFault::BudgetExceeded);
                    }
                    candidate.waiting.push_back(Rc::new(pending));
                    result.adjust_refreshes(self, plan, index, delta, None)?;
                    result.rows.insert(index, candidate);
                    continue;
                }
                MutationMode::Parallel
                    if completed + candidate.active.len() + staged >= OUTSTANDING =>
                {
                    return Err(CoreFault::BudgetExceeded);
                }
                MutationMode::Newest => {
                    if !candidate.active.is_empty() || staged > 0 {
                        delta -= 1;
                    }
                    result
                        .drops
                        .extend(candidate.active.drain(..).map(|(cap, _)| cap));
                }
                _ => {}
            }
            result.adjust_refreshes(self, plan, index, delta, None)?;
            result.start(self, plan, index, &mut candidate, pending)?;
            result.rows.insert(index, candidate);
        }
        for index in assigned {
            let mut row = result.staged(index, &self.mutations);
            // The front stays reserved while its handler runs. Clearing it
            // acknowledges only that failure, even through a helper action.
            if let Some(c) = row.front().filter(|c| !row.follow && c.error.is_some()) {
                let slot = plan.mutations[index].slot;
                let clear = |(id, value): &(SlotsId, Value)| *id == slot && *value == Value::NONE;
                if writes.iter().any(clear) {
                    writes.retain(|write| !clear(write));
                    if c.seq == row.concluded {
                        row.failure = None;
                    }
                    result.rows.insert(index, row);
                    continue;
                }
            }
            row.failure = None;
            if plan.mutations[index].mode == MutationMode::Newest {
                if !row.active.is_empty() || result.opening.remove(&index).is_some() {
                    result.adjust_refreshes(self, plan, index, -1, None)?;
                }
                result
                    .drops
                    .extend(row.active.drain(..).map(|(cap, _)| cap));
                result.assigned.insert(index);
            }
            result.rows.insert(index, row);
        }
        Ok(result)
    }

    pub(crate) fn prepare_mutations(
        &mut self,
        plan: &Plan,
        turn: &mut Turn<'_>,
        changes: MutationChanges<F>,
        prepared: &mut Prepared<F>,
    ) -> Result<(), CoreFault> {
        let MutationChanges {
            mut rows,
            assigned,
            opens,
            drops,
            refresh_writers,
            sent: changes_sent,
            ..
        } = changes;
        let changes_sent = changes_sent.max(prepared.sent);
        prepared.cancelled.try_reserve(drops.len() + opens.len())?;
        prepared.sends.try_reserve(opens.len())?;
        for cap in drops {
            prepared.retire(turn, cap)?;
        }
        for (index, pending) in opens {
            let work = pending.work.map_err(|_| CoreFault::InvalidPlan)?;
            let row = &plan.mutations[index];
            let candidate = rows.get_mut(&index).ok_or(CoreFault::InvalidPlan)?;
            if row.mode == MutationMode::Newest {
                for (old, _) in candidate.active.drain(..) {
                    prepared.retire(turn, old)?;
                }
            }
            let capability = prepared.issue(turn)?;
            if assigned.contains(&index) {
                prepared.retire(turn, capability)?;
            } else {
                candidate.active.push((capability, pending.seq));
            }
            let target = Target::Mutation {
                source: pending.source,
                index,
                fetch: pending.fetch,
            };
            prepared.sends.push((capability, target, work));
        }
        prepared.cancelled.sort_unstable();
        prepared.mutations = rows;
        prepared.refresh_writers = refresh_writers;
        prepared.sent = changes_sent;
        Ok(())
    }
}

impl<const F: usize> MutationChanges<F> {
    /// A send starts: it is released, or, when its request cannot be assembled, it is a
    /// writer that ends failed in this turn, as a failed reply would end it.
    fn start<const S: bool, const C: bool, const M: bool, const P: bool>(
        &mut self,
        data: &Data<S, C, M, P, F>,
        plan: &Plan,
        index: usize,
        candidate: &mut Mutation<F>,
        pending: Pending,
    ) -> Result<(), CoreFault> {
        let cause = match &pending.work {
            Ok(_) => {
                // A send that starts clears the failure an earlier one left.
                candidate.failure = None;
                self.opens.push((index, pending));
                *self.opening.entry(index).or_default() += 1;
                return Ok(());
            }
            Err(cause) => cause.clone(),
        };
        candidate.conclude(plan, index, pending.seq, Some(cause));
        self.adjust_refreshes(data, plan, index, -1, Some(false))
    }
}

#[cfg(all(test, debug_assertions))]
mod tests;
