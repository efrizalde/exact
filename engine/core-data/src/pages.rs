//! A page request is exclusive. Refresh retires the tail's capability before
//! issuing a head request, and the committed generation stays visible until
//! that new head succeeds (LLP 1262).
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use core::any::Any;
use core::cell::{OnceCell, RefCell};
use members::Parameters;

pub mod projection;
#[cfg(test)]
mod tests;

pub(super) fn cell(slots: usize, resources: usize, ordinal: usize, part: ResourcePart) -> usize {
    slots + resources * 4 + ordinal * PAGE_CELLS + (part as usize - 4)
}

impl Resource {
    pub(super) fn pages(&self) -> Option<&Pages> {
        self.family.as_deref()?.downcast_ref()
    }
}

pub(super) struct Pages {
    pub ordinal: usize,
    max: usize,
    cursor_ty: TypesId,
    query: Vec<Step>,
    next: Vec<Step>,
    state: State,
    chunks: Vec<Value>,
    pub(super) aggregate: OnceCell<Value>,
    // Charge release of an old materialized list to the next full read.
    previous: RefCell<Option<Value>>,
    pub projection: projection::Cache,
}

#[derive(Clone, Default)]
struct State {
    query: Option<Value>,
    generation: u64,
    committed: Option<Continuation>,
    pending: Option<Request>,
    head_failure: Option<Failure>,
    tail_failure: Option<Failure>,
}

#[derive(Clone)]
struct Continuation {
    generation: u64,
    next: Value,
}

#[derive(Clone)]
struct Request {
    generation: u64,
    index: usize,
    cursor: Value,
}

/// Only the new page travels with a settlement. No committed page is copied
/// unless a reader actually requests the aggregate.
#[derive(Clone)]
enum Delta {
    Keep,
    Clear,
    Put {
        index: usize,
        page: Value,
        costs: projection::Costs,
    },
}

pub(super) struct Change {
    state: State,
    delta: Delta,
    has_more: bool,
    capped: bool,
    answered: bool,
    projections: RefCell<BTreeMap<usize, Value>>,
    aggregate: OnceCell<Value>,
    request: Option<Question>,
    replacement: Option<Vec<Value>>,
}

impl State {
    fn pending(&self, head: bool) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|r| (r.index == 0) == head)
    }

    fn continuation(&self) -> Option<&Value> {
        let next = &self.committed.as_ref()?.next;
        matches!(next, Value::Option(Some(_))).then_some(next)
    }

    fn fail(&mut self, index: usize, cause: Failure) {
        self.pending = None;
        if index == 0 {
            self.head_failure = Some(cause);
        } else {
            self.tail_failure = Some(cause);
        }
    }
}

impl Change {
    pub(super) fn cause(&self) -> Option<&Failure> {
        self.state.head_failure.as_ref()
    }
    fn question(self) -> Question {
        Question::Pages(ListChange {
            pending: self.state.pending(true),
            failed: self.state.head_failure.is_some(),
            current: self.state.committed.is_some(),
            changed: !matches!(self.delta, Delta::Keep),
            payload: Box::new(self),
        })
    }
}

impl Question {
    fn page_change(&self) -> Option<&Change> {
        match self {
            Self::Pages(update) => update.get(),
            _ => None,
        }
    }

    /// Tail graph cells follow ResourcePart order.
    pub fn page_flags(&self) -> Option<[Value; PAGE_CELLS]> {
        let change = self.page_change()?;
        let state = &change.state;
        Some([
            Value::Bool(change.has_more),
            Value::Bool(change.capped),
            Value::Bool(state.pending(false)),
            Value::Bool(state.tail_failure.is_some()),
            Failure::option(state.tail_failure.as_ref()),
        ])
    }

    /// A tail landing preserves every previous page and row. A new head
    /// replaces the list, so only a tail exposes an incremental projection.
    pub fn appended_page(&self) -> Option<(usize, &Value)> {
        match &self.page_change()?.delta {
            Delta::Put { index, page, .. } if *index > 0 => Some((*index, page)),
            _ => None,
        }
    }
}

impl Pages {
    pub(super) fn new(
        plan: &Plan,
        row: &exact_plan::ResourcePagesRow,
        lower: Lower,
        ordinal: usize,
        views: BTreeMap<usize, projection::View>,
    ) -> Result<Self, String> {
        Ok(Self {
            ordinal,
            max: row.max_pages as usize,
            cursor_ty: row.cursor_ty,
            query: lower(&plan.code_at(row.query_key_expr))?,
            next: lower(&plan.code_at(row.next_expr))?,
            state: State::default(),
            chunks: Vec::new(),
            aggregate: OnceCell::new(),
            previous: RefCell::new(None),
            projection: projection::Cache::new(views),
        })
    }

    pub(super) fn remaining(&self) -> (u64, usize) {
        let request = self.state.pending.as_ref().expect("live page request");
        self.projection.prefix_size(request.index).remaining()
    }

    pub(super) fn current(&self) -> bool {
        self.state.committed.is_some()
    }

    fn count(&self, delta: &Delta) -> usize {
        match delta {
            Delta::Keep => self.chunks.len(),
            Delta::Clear => 0,
            Delta::Put { index, .. } => index + 1,
        }
    }

    fn stage(&self, state: State, delta: Delta, answered: bool) -> Change {
        let count = self.count(&delta);
        let more = state.continuation().is_some();
        Change {
            has_more: more && count < self.max,
            capped: more && count == self.max,
            state,
            delta,
            answered,
            projections: RefCell::default(),
            aggregate: OnceCell::new(),
            request: None,
            replacement: None,
        }
    }

    pub(super) fn ask(
        &self,
        resource: &Resource,
        plan: &Plan,
        run: Run,
        scope: &mut dyn Scope,
        demand: Demand,
        prior: Option<&Question>,
        seal: Option<&str>,
    ) -> Result<Option<Question>, Trap> {
        let prior = prior.and_then(Question::page_change);
        let current = prior.map_or(&self.state, |change| &change.state);
        let answered = prior.is_some_and(|change| change.answered);
        let open = match &resource.gate {
            None => true,
            Some(gate) => match run(gate, plan, scope).map_err(|t| t.asking(QuestionSite::Gate))? {
                Value::Bool(open) => open,
                _ => return Err(Trap::Malformed { pc: 0 }.asking(QuestionSite::Gate)),
            },
        };
        let key = if open {
            let key = run(&self.query, plan, scope).map_err(|t| t.asking(QuestionSite::PageKey))?;
            if !matches!(key, Value::List(_)) {
                return Err(Trap::Malformed { pc: 0 }.asking(QuestionSite::PageKey));
            }
            Some(key)
        } else {
            None
        };
        // Record a closed gate on boot so reopening bypasses the HTTP cache.
        let reset = current.generation == 0
            || match (&current.query, &key) {
                (Some(old), Some(new)) => !exact_core_eval::equivalent(old, new),
                (None, None) => false,
                _ => true,
            };
        let mut state = if reset {
            State {
                query: key,
                generation: current.generation,
                ..State::default()
            }
        } else {
            current.clone()
        };
        // A simultaneous reply is already visible to this turn's readers.
        // A reset must clear it, and a refresh must retain it.
        let delta = if reset && (!self.chunks.is_empty() || current.committed.is_some()) {
            Delta::Clear
        } else {
            prior.map_or(Delta::Keep, |change| change.delta.clone())
        };
        let retry = matches!(demand, Demand::Retry | Demand::MoreOrRetry)
            && (state.head_failure.is_some() || state.tail_failure.is_some());
        let more = matches!(demand, Demand::More | Demand::MoreOrRetry);
        let head =
            reset || matches!(demand, Demand::Refresh) || (retry && state.head_failure.is_some());
        let request = if head {
            state.generation = state
                .generation
                .checked_add(1)
                .ok_or(Trap::Malformed { pc: 0 })?;
            if !open {
                return Ok(reset.then(|| self.stage(state, delta, answered).question()));
            }
            state.head_failure = None;
            state.tail_failure = None;
            Request {
                generation: state.generation,
                index: 0,
                cursor: Value::NONE,
            }
        } else {
            let index = self.count(&delta);
            if !open
                || state.pending.is_some()
                || state.head_failure.is_some()
                || index >= self.max
                || !(retry || more && state.tail_failure.is_none())
            {
                return Ok(None);
            }
            let Some(cursor) = state.continuation().cloned() else {
                return Ok(None);
            };
            state.tail_failure = None;
            Request {
                generation: state.committed.as_ref().unwrap().generation,
                index,
                cursor,
            }
        };
        let args = resource.arguments(
            plan,
            run,
            &mut Parameters(scope, core::slice::from_ref(&request.cursor)),
        )?;
        let forced = resource.held.closed || retry || matches!(demand, Demand::Refresh);
        let mut draft = self.stage(state, delta, answered);
        // Even an identical HTTP request belongs to a new generation.
        let ask = resource.request(plan, args, None, forced, seal);
        if let Question::Rejected { cause, .. } = &ask {
            draft.state.fail(request.index, cause.clone());
        } else {
            draft.state.pending = Some(request);
        }
        draft.request = Some(ask);
        Ok(Some(draft.question()))
    }

    pub(super) fn answer(
        &self,
        plan: &Plan,
        run: Run,
        scope: &mut dyn Scope,
        answer: Answer,
    ) -> Result<Question, Trap> {
        let mut state = self.state.clone();
        let request = state.pending.take().ok_or(Trap::Malformed { pc: 0 })?;
        // The live capability has already matched. Its request descriptor
        // must still name the same committed prefix and continuation.
        if request.index == 0 {
            if state.generation != request.generation {
                return Err(Trap::Malformed { pc: 0 });
            }
        } else if request.index != self.chunks.len()
            || state.committed.as_ref().map(|c| c.generation) != Some(request.generation)
            || state.continuation() != Some(&request.cursor)
        {
            return Err(Trap::Malformed { pc: 0 });
        }
        let delta = match answer {
            Err(Failure(Cause::PageLimit)) => return Err(Trap::ValueTooLarge { pc: 0 }),
            Err(cause) => {
                state.fail(request.index, cause);
                Delta::Keep
            }
            Ok(page) => {
                let mut size = self.projection.prefix_size(request.index);
                size.add_value(&page, 0)?;
                let params = [page.clone(), request.cursor.clone()];
                let next = run(&self.next, plan, &mut Parameters(scope, &params))
                    .map_err(|t| t.asking(QuestionSite::Continuation))?;
                match &next {
                    Value::Option(None) => {}
                    Value::Option(Some(token))
                        if token.conforms(plan, self.cursor_ty) && finite(token) => {}
                    _ => return Err(Trap::Malformed { pc: 0 }),
                }
                if request.index != 0 && next == request.cursor {
                    state.fail(
                        request.index,
                        Failure::new("pagination", "non-advancing pagination cursor", ""),
                    );
                    Delta::Keep
                } else {
                    let costs = self.projection.project(&page, request.index, size)?;
                    state.committed = Some(Continuation {
                        generation: request.generation,
                        next,
                    });
                    Delta::Put {
                        index: request.index,
                        page,
                        costs,
                    }
                }
            }
        };
        Ok(self.stage(state, delta, true).question())
    }

    pub(super) fn aggregate<'a>(&'a self, question: Option<&'a Question>) -> &'a Value {
        if let Some(change) = question.and_then(Question::page_change) {
            if !matches!(change.delta, Delta::Keep) {
                return change.aggregate.get_or_init(|| {
                    self.previous.borrow_mut().take();
                    match &change.delta {
                        Delta::Clear => Value::list(Vec::new()),
                        Delta::Put { index, page, .. } => {
                            let mut pages = Vec::with_capacity(*index + 1);
                            pages.extend_from_slice(&self.chunks[..*index]);
                            pages.push(page.clone());
                            Value::list(pages)
                        }
                        Delta::Keep => unreachable!(),
                    }
                });
            }
        }
        self.aggregate.get_or_init(|| {
            self.previous.borrow_mut().take();
            Value::list(self.chunks.clone())
        })
    }

    #[cfg(not(exact_core_no_std))]
    pub(super) fn canonical_encode(&self, omit_cached: bool, out: &mut Vec<u8>) {
        let state = &self.state;
        out.push(u8::from(state.pending(true)));
        out.push(u8::from(state.pending(false)));
        if !omit_cached {
            for value in [
                state.query.clone().unwrap_or(Value::NONE),
                self.aggregate(None).clone(),
                state
                    .committed
                    .as_ref()
                    .map_or(Value::NONE, |c| c.next.clone()),
                Failure::option(state.head_failure.as_ref()),
                Failure::option(state.tail_failure.as_ref()),
            ] {
                push_bytes(out, &value.to_bytes());
            }
        }
    }
}

pub(super) fn prepare<const F: usize>(
    index: usize,
    resource: &mut Resource,
    update: Box<dyn Any>,
    prepared: &mut Prepared<F>,
) -> Result<Option<(Question, bool)>, CoreFault> {
    let mut change = update
        .downcast::<Change>()
        .map_err(|_| CoreFault::InvalidPlan)?;
    if let Delta::Put { index, .. } = change.delta {
        let chunks = &mut resource
            .family
            .as_deref_mut()
            .and_then(|p| p.downcast_mut::<Pages>())
            .ok_or(CoreFault::InvalidPlan)?
            .chunks;
        if index == 0 && chunks.capacity() > 8 {
            let mut replacement = Vec::new();
            replacement.try_reserve_exact(1)?;
            change.replacement = Some(replacement);
        } else if index == chunks.len() {
            chunks.try_reserve(1)?;
        }
    }
    // Reuse the ordinary resource outbox so mixed page and scalar requests
    // are released in declaration order. A landing consumes its own ticket.
    let ask = change
        .request
        .take()
        .or_else(|| change.state.query.is_none().then_some(Question::Close))
        .map(|q| (q, change.answered));
    prepared.lists.try_reserve(1)?;
    prepared.lists.push((index, change));
    Ok(ask)
}

pub(super) fn install(resource: &mut Resource, update: Box<dyn Any>) {
    let change = *update.downcast::<Change>().expect("prepared page change");
    let pages = resource
        .family
        .as_deref_mut()
        .and_then(|p| p.downcast_mut::<Pages>())
        .expect("prepared pages");
    #[cfg(not(exact_core_no_std))]
    {
        resource.held.failure = change
            .state
            .head_failure
            .as_ref()
            .and_then(Failure::message)
            .map(Into::into);
    }
    pages.state = change.state;
    if matches!(change.delta, Delta::Keep) {
        return;
    }
    let appending = matches!(change.delta, Delta::Put { index: 1.., .. });
    pages.projection.invalidate(!appending);
    pages
        .projection
        .commit_reads(change.projections.into_inner());
    if !appending {
        pages.previous.get_mut().take();
    }
    match change.delta {
        Delta::Keep => unreachable!(),
        Delta::Clear => pages.chunks = Vec::new(),
        Delta::Put { index, page, costs } => {
            if let Some(replacement) = change.replacement {
                pages.chunks = replacement;
            }
            pages.chunks.truncate(index);
            pages.chunks.push(page);
            pages.projection.install(costs);
        }
    }
    let old = pages.aggregate.take();
    if let Some(value) = change.aggregate.into_inner() {
        let _ = pages.aggregate.set(value);
    } else if appending && old.is_some() {
        *pages.previous.get_mut() = old;
    }
}
