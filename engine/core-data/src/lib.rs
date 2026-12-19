//! Plan-selected questions and the transactional outbox carried by the core door.
#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
pub(crate) mod no_std_prelude {
    pub use alloc::{
        borrow::ToOwned,
        boxed::Box,
        format,
        string::{String, ToString},
        vec,
        vec::Vec,
    };
}
#[cfg(exact_core_no_std)]
use alloc::collections::BTreeMap as HashMap;
use alloc::collections::{BTreeMap, BTreeSet};
use exact_core::demand::bindings::Readers;
use exact_core::door::CapabilityRecord;
use exact_core::{CoreFault, Turn};
use exact_core_eval::{QuestionSite, ResourcePart, Scope, Step, Trap};
use exact_plan::{FetchesRow, Plan, TypeKind, TypesId, Value};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use no_std_prelude::*;
#[cfg(not(exact_core_no_std))]
use std::collections::HashMap;

mod book;
pub mod host_facts;
pub mod kept;
mod members;
mod mutations;
mod pages;
pub mod polls;
pub mod terminal_reload;
pub mod terminal_surface;
pub mod viewport;
pub use book::{Book, MutationEffects, ResourceRows};
pub use exact_core_eval::Demand;
use mutations::MutationChanges;
pub use mutations::{Due, Send};
pub use pages::projection;

/// The failure value visible to Contract, with fields in declaration order.
#[derive(Clone, Debug)]
pub struct Failure(Cause);

#[derive(Clone, Debug)]
enum Cause {
    Report(Value),
    PageLimit,
}

impl Failure {
    pub fn page_limit() -> Self {
        Self(Cause::PageLimit)
    }

    pub fn new(code: &str, message: &str, reason: &str) -> Self {
        let exposed = if reason.is_empty() { code } else { reason };
        Self(Cause::Report(Value::record(vec![
            Value::str(exposed),
            Value::str(message),
            Value::str(reason),
        ])))
    }

    fn report(&self) -> &Value {
        match &self.0 {
            Cause::Report(value) => value,
            Cause::PageLimit => unreachable!("a page limit traps before staging its failure"),
        }
    }

    pub fn unspecified() -> Self {
        Self::new("error", "it failed", "")
    }

    pub fn option(cause: Option<&Self>) -> Value {
        cause.map_or(Value::NONE, |why| Value::some(why.report().clone()))
    }

    pub fn message(&self) -> Option<&str> {
        match &self.0 {
            Cause::Report(Value::Record(fields)) => fields.get(1).and_then(Value::as_str),
            _ => None,
        }
    }
}

pub type Answer = Result<Value, Failure>;

/// A root binding's candidate reads and, for a computed derive, its cell and declaration.
pub struct RootReads<'a> {
    pub cells: &'a BTreeSet<usize>,
    pub derive: Option<(usize, usize)>,
    pub after_alias: bool,
}

pub type Lower = fn(&[u8]) -> Result<Vec<Step>, String>;
pub type Run = fn(&[Step], &Plan, &mut dyn Scope) -> Result<Value, Trap>;
pub type DataLink = fn(
    &Plan,
    Lower,
    Option<FetchLink>,
    Vec<usize>,
    &[usize],
    Option<(viewport::Project, viewport::Sample)>,
    Option<terminal_surface::Project>,
    Option<host_facts::Project>,
) -> Result<Box<dyn Book>, String>;
pub const SOURCES: DataLink = lower::<true, true, false, false, 0>;
pub const READS: DataLink = lower::<false, false, false, false, 0>;
pub const MEMBER_READS: DataLink = lower::<false, false, true, false, 0>;
pub const HTTP_SENDS: DataLink = lower::<true, false, false, false, 0>;

/// Dynamic hosts choose once at mount. Generated products link a single book.
pub const DYNAMIC: DataLink = |plan, code, fetch, readers, joins, viewport, terminal, host| {
    let link: DataLink = if plan.mutation_failures.is_empty() {
        lower::<true, true, true, true, 0>
    } else {
        lower::<true, true, true, true, 1>
    };
    link(plan, code, fetch, readers, joins, viewport, terminal, host)
};

pub const fn paginated(sends: bool, calls: bool, members: bool) -> DataLink {
    match (sends, members) {
        (false, false) => lower::<false, false, false, true, 0>,
        (false, true) => lower::<false, false, true, true, 0>,
        (true, _) => sends_link::<true, 0>(calls, members),
    }
}

pub const fn sends_link<const P: bool, const F: usize>(calls: bool, members: bool) -> DataLink {
    match (calls, members) {
        (false, false) => lower::<true, false, false, P, F>,
        (false, true) => lower::<true, false, true, P, F>,
        (true, false) => lower::<true, true, false, P, F>,
        (true, true) => lower::<true, true, true, P, F>,
    }
}

pub type FetchRequest =
    fn(&Plan, &FetchesRow, &[Value], Option<&str>) -> Result<HttpRequest, Failure>;
/// A page reply uses the nodes and string bytes left after the committed prefix.
/// The decoder owns its diagnostics so a refused page is never projected twice.
pub type PageReply = fn(&Plan, &FetchesRow, TypesId, &[u8], (u64, usize)) -> Answer;
/// A reply decoded against the value its target holds: what the reply leaves equal is the
/// held value's own allocation.
pub type FetchReply = fn(&Plan, &FetchesRow, TypesId, &[u8], Option<&Value>) -> Option<Value>;

#[derive(Clone, Copy)]
pub struct FetchLink {
    pub request: FetchRequest,
    pub page: Option<PageReply>,
    pub reply: FetchReply,
    pub failure: Option<fn(&Plan, &FetchesRow, TypesId, &[u8]) -> Failure>,
}

#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(debug_assertions, derive(Debug))]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Clone)]
#[cfg_attr(debug_assertions, derive(Debug))]
pub struct HttpWork {
    pub target: String,
    pub request: HttpRequest,
    pub forced: bool,
    pub cacheable: bool,
}

pub struct IssuedHttp {
    pub capability: Capability,
    pub work: HttpWork,
}

/// Issued work's authority. Only the book issues one; its target is read from the
/// live issuing record, never from the bearer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capability {
    ticket: u64,
    record: CapabilityRecord,
}

impl Capability {
    pub fn ticket(&self) -> u64 {
        self.ticket
    }
    pub fn record(&self) -> CapabilityRecord {
        self.record
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Resource(usize),
    Member {
        family: usize,
        id: usize,
    },
    Mutation {
        index: usize,
        source: exact_plan::StrId,
        fetch: Option<usize>,
    },
}

#[derive(Clone)]
#[cfg_attr(debug_assertions, derive(Debug))]
pub struct Call {
    pub forced: bool,
    pub target: String,
    pub source: String,
    pub args: Vec<u8>,
}

pub struct Issued {
    pub capability: Capability,
    pub call: Call,
}

struct Resource {
    name: String,
    source: String,
    pub ty: TypesId,
    pub context: usize,
    pub placeholder: Value,
    baked: Option<Baked>,
    args: Vec<Vec<Step>>,
    gate: Option<Vec<Step>>,
    /// A component-owned resource's second gate entry: whether its instance
    /// is mounted (LLP 1191 S4b). Read only while the gate is closed.
    mount: Option<Vec<Step>>,
    held: Asked,
    // A keyed family or a sequential page chain, never both.
    family: Option<Box<dyn core::any::Any>>,
    pub binding: usize,
    fetch: Option<(FetchesRow, FetchLink)>,
}
struct Baked {
    args: Vec<Value>,
    bytes: exact_plan::Bytes,
    ready: core::cell::Cell<bool>,
}

#[derive(Clone, Default)]
struct Asked {
    asked: Option<Vec<Value>>,
    answered: Option<Vec<Value>>,
    #[cfg(not(exact_core_no_std))]
    failure: Option<String>,
    active: Option<Capability>,
    closed: bool,
    unmounted: bool,
    in_flight_http: Option<HttpRequest>,
}

impl Asked {
    fn is_current(&self, now: &[Value], context: usize) -> bool {
        if self.closed {
            return false;
        }
        let Some(answered) = &self.answered else {
            return false;
        };
        let identity = |args: &[Value]| args.len().saturating_sub(context);
        answered[..identity(answered)] == now[..identity(now)]
    }
}

impl Resource {
    fn family(&self) -> Option<&members::Family> {
        self.family.as_deref()?.downcast_ref()
    }
    fn family_mut(&mut self) -> Option<&mut members::Family> {
        self.family.as_deref_mut()?.downcast_mut()
    }
    /// Asking a question equal to the last one preserves its settled state.
    pub fn ask<const MEMBERS: bool, const PAGINATED: bool>(
        &self,
        plan: &Plan,
        run: Run,
        scope: &mut dyn Scope,
        demand: Demand,
        prior: Option<&Question>,
        sample: Option<Value>,
        seal: Option<&str>,
    ) -> Result<Option<Question>, Trap> {
        if PAGINATED {
            if let Some(pages) = self.pages() {
                return pages.ask(self, plan, run, scope, demand, prior, seal);
            }
        }
        let force = matches!(demand, Demand::Refresh);
        if let Some(family) = MEMBERS.then(|| self.family()).flatten() {
            let reply = match prior {
                Some(Question::Family(update)) => update.get::<members::Land>(),
                _ => None,
            };
            return family.ask(self, plan, run, scope, force, reply, seal);
        }
        self.ask_one(&self.held, plan, run, scope, force, sample, seal)
    }
    fn ask_one(
        &self,
        held: &Asked,
        plan: &Plan,
        run: Run,
        scope: &mut dyn Scope,
        force: bool,
        sample: Option<Value>,
        seal: Option<&str>,
    ) -> Result<Option<Question>, Trap> {
        if let Some(gate) = self.gate.as_deref() {
            if run(gate, plan, scope).map_err(|t| t.asking(QuestionSite::Gate))?
                != Value::Bool(true)
            {
                // Unmounted, the instance is gone: its value goes back to the
                // stand-in, so the one mounted next never shows it.
                let unmounted = match self.mount.as_deref() {
                    Some(mount) => {
                        run(mount, plan, scope).map_err(|t| t.asking(QuestionSite::Gate))?
                            != Value::Bool(true)
                    }
                    None => false,
                };
                return Ok(match unmounted {
                    true => (!held.unmounted).then(|| Question::Unmount(self.placeholder.clone())),
                    false => (!held.closed).then_some(Question::Close),
                });
            }
        }
        let args = self.arguments(plan, run, scope)?;
        if let Some(value) = sample {
            if !force && held.asked.is_some() {
                return Ok(None);
            }
            return Ok(Some(Question::Sample(value)));
        }
        if !force && held.asked.as_ref() == Some(&args) {
            return Ok(None);
        }
        if !force && held.asked.is_none() {
            if let Some(baked) = self.baked.as_ref().filter(|b| b.args == args) {
                if let Some(value) = Value::from_bytes(plan.bytes(baked.bytes))
                    .ok()
                    .filter(|v| v.conforms(plan, self.ty))
                {
                    return Ok(Some(Question::Baked { args, value }));
                }
            }
        }
        Ok(Some(self.request(
            plan,
            args,
            held.in_flight_http.as_ref(),
            force || held.closed,
            seal,
        )))
    }
    fn arguments(&self, plan: &Plan, run: Run, scope: &mut dyn Scope) -> Result<Vec<Value>, Trap> {
        let args = self
            .args
            .iter()
            .enumerate()
            .map(|(i, arg)| run(arg, plan, scope).map_err(|t| t.asking(QuestionSite::Argument(i))))
            .collect::<Result<Vec<_>, _>>()?;
        arguments(&args, None)?;
        Ok(args)
    }
    fn request(
        &self,
        plan: &Plan,
        args: Vec<Value>,
        in_flight: Option<&HttpRequest>,
        forced: bool,
        seal: Option<&str>,
    ) -> Question {
        let work = if let Some((row, fetch)) = &self.fetch {
            let request = match (fetch.request)(plan, row, &args, seal) {
                Ok(request) => request,
                Err(cause) => return Question::Rejected { args, cause },
            };
            if !forced && in_flight == Some(&request) {
                return Question::Reuse { args };
            }
            let cacheable = if request.method == "GET" && request.body.is_empty() {
                true
            } else if request.method == "POST" {
                let body_kind = plan.str(row.body);
                if body_kind == "graphql" {
                    exact_plan::launch_set::is_readonly_graphql_document(plan.str(row.document))
                } else if body_kind == "json" {
                    plan.fetch_parts(row.params)
                        .position(|(name, _)| name == "query")
                        .and_then(|idx| args.get(idx))
                        .and_then(Value::as_str)
                        .is_some_and(exact_plan::launch_set::is_readonly_graphql_document)
                } else {
                    false
                }
            } else {
                false
            };
            Work::Http(HttpWork {
                target: self.name.clone(),
                request,
                forced,
                cacheable,
            })
        } else {
            Work::Call(Call {
                forced,
                target: self.name.clone(),
                source: self.source.clone(),
                args: Value::list(args.clone()).to_bytes(),
            })
        };
        Question::Ask { args, work }
    }

    pub fn is_http(&self) -> bool {
        self.fetch.is_some()
    }

    fn decode<const PAGINATED: bool>(
        &self,
        plan: &Plan,
        body: &[u8],
        held: Option<&Value>,
    ) -> Result<Option<Value>, Failure> {
        let (row, fetch) = self.fetch.as_ref().ok_or_else(Failure::unspecified)?;
        if PAGINATED {
            if let Some(pages) = self.pages() {
                let decode = fetch.page.ok_or_else(Failure::unspecified)?;
                return decode(plan, row, self.ty, body, pages.remaining()).map(Some);
            }
        }
        Ok((fetch.reply)(plan, row, self.ty, body, held))
    }
}

fn arguments(args: &[Value], pc: Option<usize>) -> Result<(), Trap> {
    match args.iter().position(|arg| !finite(arg)) {
        Some(argument) => Err(Trap::NonFiniteSourceArgument { pc, argument }),
        None => Ok(()),
    }
}

/// Every executor must be able to carry an argument.
pub fn finite(value: &Value) -> bool {
    match value {
        Value::Number(n) => n.is_finite(),
        Value::Option(Some(value)) => finite(value),
        Value::List(items) | Value::Record(items) => items.iter().all(finite),
        _ => true,
    }
}

/// Sparse tail cells follow all four-cell resource rows.
pub const PAGE_CELLS: usize =
    ResourcePart::FailureMore as usize + 1 - ResourcePart::HasMore as usize;

#[inline]
pub fn cell(plan: &Plan, resource: usize, part: ResourcePart) -> usize {
    if part as usize >= 4 {
        let ordinal = plan
            .resource_pages
            .binary_search_by_key(&resource, |p| p.resource.0 as usize)
            .expect("tail predicate on a paginated resource");
        return pages::cell(plan.slots.len(), plan.resources.len(), ordinal, part);
    }
    plan.slots.len() + resource * 4 + part as usize
}

/// A scalar product reads only the status bits. Each selected list implementation
/// carries its own update across the settlement boundary.
pub struct ListChange {
    pending: bool,
    failed: bool,
    current: bool,
    changed: bool,
    payload: Box<dyn core::any::Any>,
}

impl ListChange {
    fn get<T: 'static>(&self) -> Option<&T> {
        self.payload.downcast_ref()
    }
}

/// What settlement does with a resource. `Unmount` closes it because the
/// instance that owns it is unmounted: its request is retired and its value
/// is the stand-in carried here.
pub enum Question {
    Sample(Value),
    Baked { args: Vec<Value>, value: Value },
    Family(ListChange),
    Pages(ListChange),
    Close,
    Unmount(Value),
    Reuse { args: Vec<Value> },
    Rejected { args: Vec<Value>, cause: Failure },
    Ask { args: Vec<Value>, work: Work },
}

#[derive(Clone)]
#[cfg_attr(debug_assertions, derive(Debug))]
pub enum Work {
    Call(Call),
    Http(HttpWork),
}

impl Question {
    #[inline]
    pub fn pending(&self) -> bool {
        match self {
            Self::Family(update) | Self::Pages(update) => update.pending,
            _ => matches!(self, Self::Ask { .. } | Self::Reuse { .. }),
        }
    }
    #[inline]
    pub fn failed(&self) -> bool {
        match self {
            Self::Family(update) | Self::Pages(update) => update.failed,
            _ => matches!(self, Self::Rejected { .. }),
        }
    }
    pub fn list_changed(&self) -> bool {
        match self {
            Self::Family(update) | Self::Pages(update) => update.changed,
            _ => false,
        }
    }
}

#[derive(Default)]
pub struct Events {
    pub released: Vec<u64>,
    pub cancelled: Vec<u64>,
}

#[cfg_attr(all(test, debug_assertions), derive(Default))]
struct Data<
    const SENDS: bool = true,
    const CALLS: bool = true,
    const MEMBERS: bool = true,
    const PAGINATED: bool = false,
    const F: usize = 0,
> {
    pub resources: Vec<Resource>,
    viewport: Option<Box<viewport::Samples>>,
    terminal_surface: Option<Box<terminal_surface::Samples>>,
    host_facts: Option<Box<host_facts::Samples>>,
    polls: Option<Box<polls::Samples>>,
    local_slots: usize,
    failure_readers: Vec<usize>,
    mutation_by_slot: BTreeMap<exact_plan::SlotsId, usize>,
    next: u64,
    member_rows: usize,
    derive_cells: core::cell::OnceCell<BTreeMap<usize, (usize, usize)>>,
    issued: Vec<Issued>,
    http: Vec<IssuedHttp>,
    cancelled: Vec<u64>,
    // Terminal cancellations must still answer late deliveries by their original identity.
    retired: Readers,
    // Each live ticket's target, read at delivery from the issuing record.
    live: HashMap<u64, (Capability, Target)>,
    pending_failures: Vec<(Target, u64, Failure)>,
    events: Events,
    mutations: Vec<mutations::Mutation<F>>,
    due: mutations::Deadlines,
    // Sends are numbered when sent, so a concluded failure orders against replies.
    sent: u64,
    refresh_writers: Vec<usize>,
    #[cfg(all(test, debug_assertions))]
    refresh_reads: core::cell::Cell<usize>,
    fetch_by_source: BTreeMap<u32, usize>,
    fetch_link: Option<FetchLink>,
    #[cfg(not(exact_core_no_std))]
    account: Option<Box<AccountState>>,
}

#[cfg(not(exact_core_no_std))]
struct AccountState {
    seal: String,
    cached: Option<Value>,
}

#[cfg(not(exact_core_no_std))]
impl AccountState {
    fn fresh() -> Self {
        use std::hash::{BuildHasher, Hasher};
        let draw = || {
            let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
            hasher.write_u8(1);
            hasher.finish()
        };
        Self {
            seal: format!("{:016x}{:016x}", draw(), draw()),
            cached: None,
        }
    }
}

pub enum TicketState {
    Live,
    Consumed,
    Cancelled,
    Unknown,
}

struct PreparedQuestion {
    index: usize,
    question: Question,
    cap: Option<Capability>,
    http: Option<HttpRequest>,
    // Tickets released and cancelled in this turn before `cap`, for a target refreshed again.
    early: Vec<(Capability, Work)>,
}

struct Prepared<const F: usize> {
    lists: Vec<(usize, Box<dyn core::any::Any>)>,
    changes: Vec<PreparedQuestion>,
    cancelled: Vec<u64>,
    retired: Readers,
    next: u64,
    member_rows: usize,
    sent: u64,
    sends: Vec<(Capability, Target, Work)>,
    mutations: BTreeMap<usize, mutations::Mutation<F>>,
    refresh_writers: BTreeMap<usize, usize>,
}

impl<const F: usize> Prepared<F> {
    fn issue(&mut self, turn: &mut Turn<'_>) -> Result<Capability, CoreFault> {
        let cap = Capability {
            ticket: self.next,
            record: turn.issue_work()?,
        };
        self.next = self
            .next
            .checked_add(1)
            .ok_or(CoreFault::ResourceExhausted)?;
        Ok(cap)
    }

    fn retire(&mut self, turn: &mut Turn<'_>, cap: Capability) -> Result<(), CoreFault> {
        turn.cancel_work(cap.record)?;
        self.cancelled.push(cap.ticket);
        self.retired
            .insert(usize::try_from(cap.ticket).map_err(|_| CoreFault::OutOfBounds)?);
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
    pub fn cell(&self, resource: usize, part: ResourcePart) -> usize {
        if PAGINATED && part as usize >= 4 {
            let ordinal = self.resources[resource].pages().expect("page cell").ordinal;
            return pages::cell(self.local_slots, self.resources.len(), ordinal, part);
        }
        self.local_slots + resource * 4 + part as usize
    }

    pub fn is_current(&self, resource: usize) -> bool {
        let row = &self.resources[resource];
        if PAGINATED {
            if let Some(pages) = row.pages() {
                return pages.current();
            }
        }
        if MEMBERS {
            if let Some(family) = row.family() {
                return family.live.current();
            }
        }
        row.held
            .asked
            .as_deref()
            .is_some_and(|now| row.held.is_current(now, row.context))
    }

    pub fn question_current(&self, resource: usize, question: &Question) -> bool {
        let row = &self.resources[resource];
        match question {
            Question::Sample(_) | Question::Baked { .. } => true,
            Question::Close | Question::Unmount(_) => false,
            Question::Family(update) | Question::Pages(update) => update.current,
            Question::Reuse { args }
            | Question::Rejected { args, .. }
            | Question::Ask { args, .. } => row.held.is_current(args, row.context),
        }
    }
    /// The target of a live capability, from its issuing record.
    pub fn target(&self, cap: Capability) -> Option<Target> {
        self.live
            .get(&cap.ticket)
            .filter(|(issued, _)| *issued == cap)
            .map(|&(_, target)| target)
    }

    pub fn state(&self, cap: Capability) -> TicketState {
        if self.target(cap).is_some() {
            TicketState::Live
        } else if usize::try_from(cap.ticket).is_ok_and(|ticket| self.retired.contains(ticket)) {
            TicketState::Cancelled
        } else if cap.ticket > 0 && cap.ticket < self.next {
            TicketState::Consumed
        } else {
            TicketState::Unknown
        }
    }

    pub fn prepare<'a>(
        &mut self,
        plan: &Plan,
        turn: &mut Turn<'_>,
        questions: BTreeMap<usize, Question>,
        mutations: MutationChanges<F>,
        reads: &dyn Fn(usize) -> Option<RootReads<'a>>,
    ) -> Result<Prepared<F>, CoreFault> {
        let mut changes = Vec::new();
        let mut cancelled = Vec::new();
        changes.try_reserve(questions.len())?;
        cancelled.try_reserve(questions.len())?;
        let mut prepared = Prepared {
            lists: Vec::new(),
            changes,
            cancelled,
            retired: self.retired.clone(),
            next: self.next,
            member_rows: self.member_rows,
            sent: self.sent,
            sends: Vec::new(),
            mutations: BTreeMap::new(),
            refresh_writers: BTreeMap::new(),
        };
        // A target refreshed by two settlements of one turn is asked twice: the first
        // request is released and cancelled by the second.
        let mut repeats = BTreeMap::new();
        for &resource in &mutations.refresh {
            *repeats.entry(resource).or_insert(0usize) += 1;
        }
        let mut families = Vec::new();
        for (index, question) in questions {
            if let Question::Family(update) = question {
                if !MEMBERS {
                    return Err(CoreFault::InvalidPlan);
                }
                families.push((index, update.payload));
                continue;
            }
            let (question, answered) = if let Question::Pages(update) = question {
                if !PAGINATED {
                    return Err(CoreFault::InvalidPlan);
                }
                let Some(ask) = pages::prepare(
                    index,
                    &mut self.resources[index],
                    update.payload,
                    &mut prepared,
                )?
                else {
                    continue;
                };
                ask
            } else {
                (question, false)
            };
            if let Some(cap) = self.resources[index]
                .held
                .active
                .filter(|_| !answered && !matches!(&question, Question::Reuse { .. }))
            {
                prepared.retire(turn, cap)?;
            }
            let mut early = Vec::new();
            if let Question::Ask { work, .. } = &question {
                for _ in 1..repeats.get(&index).copied().unwrap_or(0) {
                    early.try_reserve(1)?;
                    let cap = prepared.issue(turn)?;
                    prepared.cancelled.try_reserve(1)?;
                    prepared.retire(turn, cap)?;
                    early.push((cap, work.clone()));
                }
            }
            let issue = match &question {
                Question::Family(_) | Question::Pages(_) => {
                    unreachable!("prepared list change")
                }
                Question::Sample(_)
                | Question::Baked { .. }
                | Question::Close
                | Question::Unmount(_)
                | Question::Reuse { .. }
                | Question::Rejected { .. } => None,
                Question::Ask { .. } => Some(prepared.issue(turn)?),
            };
            let http = match &question {
                Question::Ask {
                    work: Work::Http(work),
                    ..
                } => Some(work.request.clone()),
                _ => None,
            };
            prepared.changes.push(PreparedQuestion {
                index,
                question,
                cap: issue,
                http,
                early,
            });
        }
        if MEMBERS {
            members::Edit::prepare(self, plan, families, turn, &mut prepared, &repeats, reads)?;
        }
        if SENDS {
            self.prepare_mutations(plan, turn, mutations, &mut prepared)?;
        } else {
            prepared.cancelled.sort_unstable();
        }
        let mut calls = 0;
        let mut http = 0;
        let mut count = |work: &Work, releases| match work {
            Work::Call(_) => calls += releases,
            Work::Http(_) => http += releases,
        };
        for q in &prepared.changes {
            if let Question::Ask { work, .. } = &q.question {
                count(work, q.early.len() + 1);
            }
        }
        for (_, _, work) in &prepared.sends {
            count(work, 1);
        }
        self.issued.try_reserve(calls)?;
        self.http.try_reserve(http)?;
        self.events.released.try_reserve(calls + http)?;
        #[cfg(not(exact_core_no_std))]
        self.live.try_reserve(calls + http)?;
        self.cancelled.try_reserve(prepared.cancelled.len())?;
        self.events
            .cancelled
            .try_reserve(prepared.cancelled.len())?;
        Ok(prepared)
    }

    pub fn install(&mut self, prepared: Prepared<F>, now: f64) {
        self.next = prepared.next;
        self.member_rows = prepared.member_rows;
        self.sent = prepared.sent;
        self.retired = prepared.retired;
        for PreparedQuestion {
            index,
            question,
            cap,
            http,
            early,
        } in prepared.changes
        {
            let row = &mut self.resources[index];
            if let Question::Reuse { args } = question {
                row.held.asked = Some(args);
                continue;
            }
            row.held.active = cap;
            row.held.in_flight_http = http;
            row.held.closed = matches!(&question, Question::Close | Question::Unmount(_));
            row.held.unmounted = matches!(&question, Question::Unmount(_));
            if matches!(&question, Question::Close | Question::Unmount(_)) {
                row.held.answered = None;
            } else if matches!(&question, Question::Sample(_)) {
                row.held.answered = Some(Vec::new());
            } else if let Question::Baked { args, .. } = &question {
                row.held.answered = Some(args.clone());
            }
            if let Some(baked) = &row.baked {
                baked.ready.set(matches!(question, Question::Baked { .. }));
            }
            #[cfg(not(exact_core_no_std))]
            {
                row.held.failure = match &question {
                    Question::Rejected { cause, .. } => cause.message().map(ToOwned::to_owned),
                    _ => None,
                };
            }
            row.held.asked = match question {
                Question::Family(_) | Question::Pages(_) => {
                    unreachable!("prepared list change")
                }
                Question::Sample(_) => Some(Vec::new()),
                Question::Baked { args, .. } => Some(args),
                Question::Close | Question::Unmount(_) => None,
                Question::Reuse { .. } => unreachable!("kept the in-flight request"),
                Question::Rejected { args, .. } => Some(args),
                Question::Ask { args, work } => {
                    for (capability, work) in early {
                        self.events.released.push(capability.ticket);
                        match work {
                            Work::Call(call) => self.issued.push(Issued { capability, call }),
                            Work::Http(work) => self.http.push(IssuedHttp { capability, work }),
                        }
                    }
                    let capability = cap.expect("prepared work recorded a ticket");
                    self.events.released.push(capability.ticket);
                    self.live
                        .insert(capability.ticket, (capability, Target::Resource(index)));
                    match work {
                        Work::Call(call) => self.issued.push(Issued { capability, call }),
                        Work::Http(work) => self.http.push(IssuedHttp { capability, work }),
                    }
                    Some(args)
                }
            }
        }
        for (index, change) in prepared.lists {
            let resource = &mut self.resources[index];
            if PAGINATED && resource.pages().is_some() {
                pages::install(resource, change);
            } else if MEMBERS {
                let family = resource.family_mut().expect("prepared family");
                members::install(&mut family.live, change);
            }
        }
        for ticket in prepared.cancelled {
            self.live.remove(&ticket);
            self.cancelled.push(ticket);
            self.events.cancelled.push(ticket);
        }
        if SENDS {
            for (index, mutation) in prepared.mutations {
                self.install_row(index, mutation, now);
            }
        }
        for (index, count) in prepared.refresh_writers {
            self.refresh_writers[index] = count;
        }
        for (capability, target, work) in prepared.sends {
            self.events.released.push(capability.ticket);
            if !self.retired.contains(capability.ticket as usize) {
                self.live.insert(capability.ticket, (capability, target));
            }
            match work {
                Work::Call(call) => self.issued.push(Issued { capability, call }),
                Work::Http(work) => self.http.push(IssuedHttp { capability, work }),
            }
        }
    }

    pub fn reserve_failure(&mut self) -> Result<(), CoreFault> {
        Ok(self.pending_failures.try_reserve(1)?)
    }

    pub fn pending_failures(&self) -> &[(Target, u64, Failure)] {
        &self.pending_failures
    }

    pub fn settled_failures(&mut self) {
        self.pending_failures.clear();
    }

    /// The door consumed a live ticket. A refused commit leaves its failure for the next turn.
    pub fn spent(
        &mut self,
        cap: Capability,
        refused: Option<Failure>,
        outcome: Result<(), Option<&str>>,
    ) {
        let Some((_, target)) = self.live.remove(&cap.ticket) else {
            return;
        };
        match target {
            Target::Resource(index) => {
                if let Some(cause) = refused {
                    self.pending_failures.push((target, 0, cause));
                } else if !PAGINATED || self.resources[index].pages().is_none() {
                    let held = &mut self.resources[index].held;
                    match outcome {
                        Ok(()) => {
                            held.answered = held.asked.clone();
                            #[cfg(not(exact_core_no_std))]
                            {
                                held.failure = None;
                            }
                        }
                        Err(message) => {
                            #[cfg(not(exact_core_no_std))]
                            {
                                held.failure = message.map(ToOwned::to_owned);
                            }
                            #[cfg(exact_core_no_std)]
                            let _ = message;
                        }
                    }
                }
                self.resources[index].held.active = None;
                self.resources[index].held.in_flight_http = None;
            }
            Target::Member { .. } => {
                if let Some(cause) = refused {
                    self.pending_failures.push((target, 0, cause));
                }
            }
            Target::Mutation { index, .. } => {
                if let Some(cause) = refused {
                    let seq = self.remove_mutation(index, cap);
                    self.pending_failures.push((target, seq, cause));
                }
            }
        }
    }

    pub fn decode_mutation(
        &self,
        plan: &Plan,
        index: usize,
        fetch: usize,
        body: &[u8],
    ) -> Option<Value> {
        let row = &plan.fetches[fetch];
        (self.fetch_link?.reply)(plan, row, plan.mutations[index].ty, body, None)
    }

    pub fn take_calls(&mut self) -> Vec<Issued> {
        core::mem::take(&mut self.issued)
    }

    pub fn take_http(&mut self) -> Vec<IssuedHttp> {
        core::mem::take(&mut self.http)
    }

    pub fn take_cancelled(&mut self) -> Vec<u64> {
        core::mem::take(&mut self.cancelled)
    }

    pub fn take_events(&mut self) -> Events {
        core::mem::take(&mut self.events)
    }
}

#[inline(never)]
fn lower<
    const SENDS: bool,
    const CALLS: bool,
    const MEMBERS: bool,
    const PAGINATED: bool,
    const F: usize,
>(
    plan: &Plan,
    lower: Lower,
    fetch: Option<FetchLink>,
    failure_readers: Vec<usize>,
    dependent_joins: &[usize],
    viewport: Option<(viewport::Project, viewport::Sample)>,
    terminal_surface: Option<terminal_surface::Project>,
    host_facts: Option<host_facts::Project>,
) -> Result<Box<dyn Book>, String> {
    if !PAGINATED && !plan.resource_pages.is_empty() {
        return Err("link paginated resources".into());
    }
    let mut page_count = 0;
    let fetches: BTreeMap<_, _> = plan
        .fetches
        .iter()
        .map(|row| (plan.sources[row.source.0 as usize].name.0, row))
        .collect();
    let mut samples = None;
    let mut term_samples = None;
    let mut host_samples = None;
    let mut poll_samples = None;
    let mut resources = Vec::with_capacity(plan.resources.len());
    for (index, row) in plan.resources.iter().enumerate() {
        let name = plan.str(row.name);
        let source = plan.str(row.source);
        let signature = plan
            .sources
            .iter()
            .find(|s| s.name == row.source)
            .ok_or_else(|| format!("declare the source signature for {source}"))?;
        // A reply settles the resource's own type, which the plan must declare alike.
        let each = if MEMBERS {
            plan.resource_each(row)
        } else {
            None
        };
        if !MEMBERS && row.each.len != 0 {
            return Err("link resource members".into());
        }
        let pages = if PAGINATED {
            plan.pagination(exact_plan::ResourcesId(index as u32))
        } else {
            None
        };
        let ty = if each.is_some() || pages.is_some() {
            plan.type_(row.ty).elem.ok_or("declare a member list")?
        } else {
            row.ty
        };
        let sampled_viewport = source == "exactViewport";
        let sampled_surface = source == "exactSurface" && terminal_surface.is_some();
        let sampled_host =
            !sampled_surface && host_facts.is_some() && host_facts::is_host_resource(source);
        let sampled_poll = (!sampled_viewport && !sampled_surface && !sampled_host)
            .then(|| {
                plan.modules.iter().find(|m| {
                    m.live
                        && !m.send
                        && plan.sources[m.source.0 as usize].name == row.source
                        && plan.str(m.substitute).contains("\"poll\"")
                })
            })
            .flatten();
        let sampled = matches!(source, "exactGeometry" | "exactNativeChain")
            || sampled_viewport
            || sampled_surface
            || sampled_host
            || sampled_poll.is_some();
        if sampled && pages.is_some() {
            return Err(format!("declare {name} over a request source"));
        }
        if sampled_viewport {
            let (project, initial) = viewport.ok_or("link viewport sampling")?;
            if row.args.len != 0 || each.is_some() || project(plan, ty, &initial).is_none() {
                return Err(format!("declare the viewport fields observed by {name}"));
            }
            samples
                .get_or_insert_with(|| {
                    Box::new(viewport::Samples {
                        rows: Vec::new(),
                        sample: initial,
                        project,
                    })
                })
                .rows
                .push(resources.len());
        } else if sampled_surface {
            let project = terminal_surface.ok_or("link terminal surface sampling")?;
            let initial = terminal_surface::Sample::default();
            if row.args.len != 1 || each.is_some() || project(plan, ty, &initial).is_none() {
                return Err(format!(
                    "declare the terminal surface fields observed by {name}"
                ));
            }
            term_samples
                .get_or_insert_with(|| {
                    Box::new(terminal_surface::Samples {
                        rows: Vec::new(),
                        sample: initial,
                        project,
                    })
                })
                .rows
                .push(resources.len());
        } else if sampled_host {
            let project = host_facts.ok_or("link host facts sampling")?;
            let initial = host_facts::HostFacts::default();
            if each.is_some() || project(plan, row, &initial).is_none() {
                return Err(format!("declare the host fact fields observed by {name}"));
            }
            host_samples
                .get_or_insert_with(|| {
                    Box::new(host_facts::Samples {
                        rows: Vec::new(),
                        facts: initial,
                        project,
                    })
                })
                .rows
                .push(resources.len());
        } else if let Some(module) = sampled_poll {
            if each.is_some() {
                return Err(format!("declare a scalar polled resource for {name}"));
            }
            let entry = polls::from_module(plan, resources.len(), ty, plan.str(module.substitute))
                .ok_or_else(|| format!("declare a polled live substitute for {name}"))?;
            poll_samples
                .get_or_insert_with(|| Box::new(polls::Samples::default()))
                .entries
                .push(entry);
        }
        if (!sampled && !same_type(plan, signature.ty, ty)) || signature.params.len != row.args.len
        {
            return Err(format!("declare {name} with its source's signature"));
        }
        if !stand_in_fits(plan, ty) {
            return Err(format!("bound the depth and size of {name}'s type"));
        }
        let placeholder = if row.placeholder_value.len != 0 {
            Value::from_bytes(plan.bytes(row.placeholder_value)).ok()
        } else {
            zero(plan, row.ty)
        }
        .filter(|value| value.conforms(plan, row.ty))
        .ok_or_else(|| format!("declare a stand-in of the resource's type for {name}"))?;
        let baked = if !sampled && row.initial.len != 0 && row.initial_args.len != 0 {
            match Value::from_bytes(plan.bytes(row.initial_args)) {
                Ok(Value::List(items)) if items.len() == row.args.len as usize => Some(Baked {
                    args: items.to_vec(),
                    bytes: row.initial,
                    ready: Default::default(),
                }),
                _ => None,
            }
        } else {
            None
        };
        let body = |i| lower(&plan.code_at(plan.arg(i).expr));
        resources.push(Resource {
            name: name.into(),
            source: source.into(),
            ty,
            context: row.context as usize,
            placeholder,
            baked,
            args: row.args.iter().map(body).collect::<Result<_, _>>()?,
            gate: row.gate.iter().next().map(body).transpose()?,
            mount: row.gate.iter().nth(1).map(body).transpose()?,
            held: Asked::default(),
            family: if let Some(pages) = pages {
                let state = pages::Pages::new(plan, pages, lower, page_count)?;
                page_count += 1;
                Some(Box::new(state))
            } else {
                each.map(|(list, key)| {
                    Ok::<Box<dyn core::any::Any>, String>(Box::new(members::Family {
                        dependent_join: dependent_joins.binary_search(&index).is_ok(),
                        list: lower(&plan.code_at(list))?,
                        key: lower(&plan.code_at(key))?,
                        initial: zero(plan, ty).ok_or("bound the member stand-in")?,
                        live: Default::default(),
                    }))
                })
                .transpose()?
            },
            binding: 0,
            fetch: fetches
                .get(&row.source.0)
                .map(|r| {
                    fetch
                        .map(|link| ((*r).clone(), link))
                        .ok_or("link the declared HTTP sources")
                })
                .transpose()?,
        });
    }
    Ok(Box::new(Data::<SENDS, CALLS, MEMBERS, PAGINATED, F> {
        viewport: samples,
        terminal_surface: term_samples,
        host_facts: host_samples,
        polls: poll_samples,
        resources,
        local_slots: plan.slots.len(),
        failure_readers,
        mutation_by_slot: if SENDS {
            plan.mutations
                .iter()
                .enumerate()
                .map(|(i, m)| (m.slot, i))
                .collect()
        } else {
            BTreeMap::new()
        },
        next: 1,
        member_rows: 0,
        derive_cells: Default::default(),
        issued: Vec::new(),
        http: Vec::new(),
        cancelled: Vec::new(),
        retired: Readers::default(),
        live: HashMap::new(),
        pending_failures: Vec::new(),
        events: Events::default(),
        mutations: if SENDS {
            vec![mutations::Mutation::default(); plan.mutations.len()]
        } else {
            Vec::new()
        },
        due: if SENDS
            && (F != 0 && !plan.mutation_failures.is_empty()
                || plan
                    .mutations
                    .iter()
                    .any(|r| r.mode == exact_plan::MutationMode::Queue || r.then.is_some()))
        {
            mutations::Deadlines::new(plan.mutations.len())
        } else {
            Default::default()
        },
        sent: 0,
        refresh_writers: vec![0; plan.resources.len()],
        #[cfg(all(test, debug_assertions))]
        refresh_reads: core::cell::Cell::new(0),
        fetch_by_source: plan
            .fetches
            .iter()
            .enumerate()
            .map(|(index, row)| (plan.sources[row.source.0 as usize].name.0, index))
            .collect(),
        fetch_link: fetch,
        #[cfg(not(exact_core_no_std))]
        account: None,
    }))
}

/// Deepest nesting a settled type may have: its stand-in, projection and
/// conformance each recurse once per level.
pub const TYPE_DEPTH: u32 = 64;
/// Most values a stand-in may expand to.
pub const STAND_IN_VALUES: u64 = 4096;

/// Whether a type's nesting and its stand-in's expanded size are within the bounds,
/// computed without recursion and once per type.
pub fn stand_in_fits(plan: &Plan, ty: TypesId) -> bool {
    let mut measured: BTreeMap<u32, (u32, u64)> = BTreeMap::new();
    let mut stack = vec![(ty, false)];
    // Each type expands once in an acyclic graph; more expansions mean a cycle.
    let mut expansions = plan.types.len() + plan.fields.len() + 1;
    while let Some((at, ready)) = stack.pop() {
        if measured.contains_key(&at.0) {
            continue;
        }
        let Some(row) = plan.types.get(at.0 as usize) else {
            return false;
        };
        let fields: Vec<TypesId> = row.fields.iter().map(|f| plan.field(f).ty).collect();
        let children = fields.iter().copied().chain(row.elem);
        if !ready {
            expansions = match expansions.checked_sub(1) {
                Some(left) => left,
                None => return false,
            };
            stack.push((at, true));
            stack.extend(
                children
                    .filter(|c| !measured.contains_key(&c.0))
                    .map(|c| (c, false)),
            );
            continue;
        }
        let mut depth = 0;
        let mut size: u64 = 1;
        for child in children {
            let Some(&(d, n)) = measured.get(&child.0) else {
                return false;
            };
            depth = depth.max(d);
            if row.kind == TypeKind::Record {
                size = size.saturating_add(n);
            }
        }
        measured.insert(at.0, (depth + 1, size));
    }
    measured
        .get(&ty.0)
        .is_some_and(|&(depth, size)| depth <= TYPE_DEPTH && size <= STAND_IN_VALUES)
}

pub fn same_type(plan: &Plan, a: TypesId, b: TypesId) -> bool {
    if a == b {
        return true;
    }
    let (ta, tb) = (plan.type_(a), plan.type_(b));
    ta.kind == tb.kind
        && ta.name == tb.name
        && ta.fields.len == tb.fields.len
        && match (ta.elem, tb.elem) {
            (Some(ea), Some(eb)) => same_type(plan, ea, eb),
            (None, None) => true,
            _ => false,
        }
        && ta.fields.iter().zip(tb.fields.iter()).all(|(fa, fb)| {
            let (fa, fb) = (plan.field(fa), plan.field(fb));
            fa.name == fb.name && same_type(plan, fa.ty, fb.ty)
        })
}

fn zero(plan: &Plan, ty: TypesId) -> Option<Value> {
    let row = plan.type_(ty);
    Some(match row.kind {
        TypeKind::Number => Value::Number(0.),
        TypeKind::String => Value::str(
            row.fields
                .iter()
                .next()
                .map_or("", |f| plan.str(plan.field(f).name)),
        ),
        TypeKind::Bool => Value::Bool(false),
        TypeKind::Unit => Value::Unit,
        TypeKind::Option => Value::NONE,
        TypeKind::List => Value::list(Vec::new()),
        TypeKind::Record => Value::record(
            row.fields
                .iter()
                .map(|f| zero(plan, plan.field(f).ty))
                .collect::<Option<_>>()?,
        ),
    })
}
