//! Member identities belong to the resource, independent of list order or request lifetime.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::rc::Rc;
use core::cell::{OnceCell, RefCell};
mod sweeps;
#[cfg(test)]
mod tests;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum MemberKey {
    Number(u64),
    Bool(bool),
    Short(u8, [u8; 14]),
    Long(exact_plan::Str),
}

impl MemberKey {
    fn from_value(keyed: Value, pc: usize) -> Result<Self, Trap> {
        match keyed {
            Value::Number(n) if n.is_finite() => {
                Ok(Self::Number(if n == 0. { 0 } else { n.to_bits() }))
            }
            Value::Bool(b) => Ok(Self::Bool(b)),
            v if v.is_str() => match v.text().as_bytes() {
                b if b.len() <= 14 => {
                    let mut buf = [0u8; 14];
                    buf[..b.len()].copy_from_slice(b);
                    Ok(Self::Short(b.len() as u8, buf))
                }
                _ => Ok(Self::Long(v.to_shared_str().expect("str"))),
            },
            _ => Err(Trap::NonFiniteKey { pc }),
        }
    }
}

#[derive(Clone, Default)]
enum Positions {
    #[default]
    Empty,
    One(usize),
    Many(Box<Vec<usize>>),
}

impl Positions {
    fn first(&self) -> usize {
        self.as_slice()[0]
    }
    fn push(&mut self, pos: usize) {
        match self {
            Self::Empty => *self = Self::One(pos),
            Self::One(first) => *self = Self::Many(Box::new(vec![*first, pos])),
            Self::Many(v) => v.push(pos),
        }
    }
    fn as_slice(&self) -> &[usize] {
        match self {
            Self::Empty => &[],
            Self::One(p) => core::slice::from_ref(p),
            Self::Many(v) => v,
        }
    }
}

pub(super) struct Family {
    pub dependent_join: bool,
    pub list: Vec<Step>,
    pub key: Vec<Step>,
    pub initial: Value,
    pub live: Live,
}

#[derive(Clone, Default)]
pub(super) struct Live {
    join_reads: Rc<BTreeSet<usize>>,
    order: Rc<Vec<usize>>,
    keys: Rc<FastMap<MemberKey, usize>>,
    by_id: Vec<Option<Rc<Member>>>,
    positions: Rc<Vec<Positions>>,
    ordinals: Rc<Vec<usize>>,
    pending: usize,
    stale: usize,
    failed: BTreeMap<usize, Failure>,
    aggregate: OnceCell<Value>,
    // Release the last full list at the next full read. Dropping its elements on a
    // single delivery would charge an unobserved reply for the size of the family.
    previous: RefCell<Option<Value>>,
    #[cfg(test)]
    visited: RefCell<BTreeSet<usize>>,
    #[cfg(any(test, debug_assertions))]
    writes: core::cell::Cell<usize>,
    #[cfg(debug_assertions)]
    reads: core::cell::Cell<usize>,
}

#[derive(Clone)]
struct Member {
    asked: Asked,
    value: Value,
    failure: Option<Failure>,
}

impl ListChange {
    pub(super) fn reply(land: Box<Land>) -> Question {
        Question::Family(Self {
            pending: land.pending != 0,
            failed: land.failed != 0,
            current: land.stale == 0,
            changed: land.changed,
            payload: land,
        })
    }
    pub(super) fn cause<'a>(&'a self, live: &'a Live) -> Option<&'a Failure> {
        if let Some(edit) = self.get::<Edit>() {
            edit.live.failed.first_key_value().map(|(_, cause)| cause)
        } else {
            self.get::<Land>().expect("member reply").cause(live)
        }
    }
    pub(super) fn aggregate<'a>(&'a self, live: &'a Live) -> &'a Value {
        if let Some(edit) = self.get::<Edit>() {
            edit.live.aggregate()
        } else {
            self.get::<Land>().expect("member reply").aggregate(live)
        }
    }
}

pub(super) fn install(live: &mut Live, payload: Box<dyn core::any::Any>) {
    match payload.downcast::<Edit>() {
        Ok(edit) => *live = edit.live,
        Err(reply) => live.install_reply(*reply.downcast::<Land>().expect("member reply")),
    }
}

/// A list or an argument changed. Capabilities are issued and retired at commit.
pub struct Edit {
    live: Live,
    issue: Vec<(usize, Work)>,
    cancel: Vec<Capability>,
}

/// Only the answering member changes on a delivery. Repeated occurrences share it.
#[derive(Clone)]
pub struct Land {
    updates: BTreeMap<usize, Update>,
    pending: usize,
    stale: usize,
    failed: usize,
    changed: bool,
    projection: OnceCell<Value>,
}

#[derive(Clone)]
struct Update {
    value: Option<Value>,
    failure: Option<Failure>,
    answered: bool,
}

fn apply_question(
    member: &mut Member,
    id: usize,
    question: Question,
    calls: &mut BTreeMap<usize, Work>,
    cancel: &mut Vec<Capability>,
) {
    if let Question::Reuse { args } = question {
        member.asked.asked = Some(args);
        return;
    }
    if let Some(old) = member.asked.active.take() {
        cancel.push(old);
    }
    member.asked.in_flight_http = None;
    member.asked.closed = matches!(question, Question::Close | Question::Unmount(_));
    member.failure = None;
    member.asked.asked = match question {
        Question::Close | Question::Unmount(_) => {
            member.asked.answered = None;
            None
        }
        Question::Rejected { args, cause } => {
            member.failure = Some(cause);
            Some(args)
        }
        Question::Ask { args, work } => {
            if let Work::Http(http) = &work {
                member.asked.in_flight_http = Some(http.request.clone());
            }
            calls.insert(id, work);
            Some(args)
        }
        _ => unreachable!("scalar member question"),
    };
}

impl Live {
    fn clone_draft(&self) -> Self {
        let mut copy = self.clone();
        *copy.previous.get_mut() = None;
        copy
    }
    #[cfg(debug_assertions)]
    pub(super) fn work(&self) -> (usize, usize) {
        (self.reads.get(), self.writes.get())
    }
    fn member(&self, id: usize) -> &Member {
        #[cfg(debug_assertions)]
        self.reads.set(self.reads.get() + 1);
        #[cfg(test)]
        self.visited.borrow_mut().insert(id);
        self.by_id[id].as_deref().expect("listed member")
    }
    fn member_mut(&mut self, id: usize) -> &mut Member {
        Rc::make_mut(self.by_id[id].as_mut().expect("listed member"))
    }
    pub(super) fn value(&self, id: usize) -> &Value {
        &self.member(id).value
    }
    pub(super) fn aggregate(&self) -> &Value {
        self.aggregate.get_or_init(|| {
            self.previous.borrow_mut().take();
            Value::list(
                self.order
                    .iter()
                    .map(|&id| self.value(id).clone())
                    .collect(),
            )
        })
    }
    pub(super) fn failed(&self) -> bool {
        !self.failed.is_empty()
    }
    pub(super) fn current(&self) -> bool {
        self.stale == 0
    }

    #[cfg(not(exact_core_no_std))]
    pub(super) fn canonical_encode(
        &self,
        omit_cached: bool,
        ticket_map: &mut BTreeMap<u64, u64>,
        out: &mut Vec<u8>,
    ) {
        out.extend_from_slice(&(self.order.len() as u64).to_le_bytes());
        for &id in self.order.iter() {
            let Some(member) = self.by_id.get(id).and_then(Option::as_deref) else {
                out.push(0);
                continue;
            };
            out.push(1);
            out.push(u8::from(member.asked.closed));
            if !omit_cached {
                push_bytes(out, &member.value.to_bytes());
                push_opt_bytes(
                    out,
                    member.asked.asked.as_deref().map(encode_list).as_deref(),
                );
            }
            out.push(u8::from(member.asked.active.is_some()));
            if let Some(cap) = member.asked.active {
                push_ticket(ticket_map, cap.ticket(), out);
            }
        }
    }

    pub(super) fn install_reply(&mut self, land: Land) {
        self.pending = land.pending;
        self.stale = land.stale;
        if land.changed {
            let old = self.aggregate.take();
            if let Some(value) = land.projection.into_inner() {
                let _ = self.aggregate.set(value);
            } else if old.is_some() {
                *self.previous.get_mut() = old;
            }
        }
        for (id, update) in land.updates {
            #[cfg(test)]
            self.visited.borrow_mut().insert(id);
            #[cfg(any(test, debug_assertions))]
            self.writes.set(self.writes.get() + 1);
            let member = Rc::make_mut(self.by_id[id].as_mut().expect("listed member"));
            let pos = self.positions[id].first();
            if let Some(cause) = &update.failure {
                self.failed.insert(pos, cause.clone());
            } else {
                self.failed.remove(&pos);
            }
            if let Some(value) = update.value {
                member.value = value;
            }
            if update.answered {
                member.asked.answered = member.asked.asked.clone();
            }
            member.failure = update.failure;
            member.asked.active = None;
            member.asked.in_flight_http = None;
        }
    }
}

impl Family {
    fn join_reads<'a>(&self, scope: &'a mut dyn Scope) -> Option<&'a mut BTreeSet<usize>> {
        self.dependent_join.then(|| scope.reads()).flatten()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn ask(
        &self,
        resource: &Resource,
        plan: &Plan,
        run: Run,
        scope: &mut dyn Scope,
        force: bool,
        prior: Option<&Land>,
        seal: Option<&str>,
    ) -> Result<Option<Question>, Trap> {
        let Value::List(items) =
            run(&self.list, plan, scope).map_err(|t| t.asking(QuestionSite::List))?
        else {
            return Err(Trap::Malformed { pc: 0 });
        };
        let key_pc = self.key.last().map_or(0, |step| step.pc);
        let mut same_order = prior.is_none() && items.len() == self.live.order.len();
        let mut live = (!same_order).then(|| {
            let mut draft = self.live.clone_draft();
            if let Some(reply) = prior {
                draft.install_reply(reply.clone());
            }
            draft
        });
        // Only holes from the previous turn can be reused, in ascending order.
        let mut free = (0..self.live.by_id.len()).filter(|&i| self.live.by_id[i].is_none());
        let (mut positions, mut order) = (Vec::new(), Vec::new());
        if !same_order {
            positions.resize(self.live.by_id.len(), Positions::Empty);
            order.reserve(items.len());
        }
        let (mut calls, mut cancel, mut changed) = (BTreeMap::new(), Vec::new(), false);
        let (mut argument_reads, mut unique_seen) = (BTreeSet::new(), 0usize);
        for (i, item) in items.iter().enumerate() {
            let keyed = run(
                &self.key,
                plan,
                &mut Parameters(scope, core::slice::from_ref(item)),
            )
            .map_err(|t| t.asking(QuestionSite::Key))?;
            let key = MemberKey::from_value(keyed, key_pc)?;
            let id = if same_order && self.live.keys.get(&key) == Some(&self.live.order[i]) {
                let id = self.live.order[i];
                if self.live.positions[id].first() != i {
                    continue;
                }
                id
            } else {
                let draft = live.get_or_insert_with(|| self.live.clone_draft());
                if same_order {
                    same_order = false;
                    order.reserve(items.len());
                    order.extend_from_slice(&self.live.order[..i]);
                    positions.resize(draft.by_id.len(), Positions::Empty);
                    for (pos, &prev) in order.iter().enumerate() {
                        if positions[prev].as_slice().is_empty() {
                            unique_seen += 1;
                        }
                        positions[prev].push(pos);
                    }
                }
                let id = match draft.keys.get(&key) {
                    Some(&id) => id,
                    None => {
                        let id = free.next().unwrap_or(draft.by_id.len());
                        let member = Some(Rc::new(Member {
                            asked: Asked::default(),
                            value: self.initial.clone(),
                            failure: None,
                        }));
                        if id == draft.by_id.len() {
                            draft.by_id.push(member);
                            positions.push(Positions::Empty);
                        } else {
                            draft.by_id[id] = member;
                        }
                        Rc::make_mut(&mut draft.keys).insert(key, id);
                        id
                    }
                };
                order.push(id);
                positions[id].push(i);
                if positions[id].as_slice().len() > 1 {
                    continue;
                }
                unique_seen += 1;
                id
            };
            // Keep the list and keys' reads apart until every element has its key.
            if let Some(reads) = self.join_reads(scope) {
                core::mem::swap(reads, &mut argument_reads);
            }
            let asked_ref = &live.as_ref().unwrap_or(&self.live).by_id[id]
                .as_deref()
                .expect("listed member")
                .asked;
            let question = resource.ask_one(
                asked_ref,
                plan,
                run,
                &mut Parameters(scope, core::slice::from_ref(item)),
                force,
                None,
                seal,
            )?;
            if let Some(reads) = self.join_reads(scope) {
                core::mem::swap(reads, &mut argument_reads);
            }
            if let Some(question) = question {
                changed = true;
                let draft = live.get_or_insert_with(|| self.live.clone_draft());
                let member = Rc::make_mut(draft.by_id[id].as_mut().expect("listed member"));
                let was_pending = member.asked.active.is_some();
                let was_stale = !member.asked.is_current_asked(resource.context);
                let had_failure = member.failure.is_some();
                apply_question(member, id, question, &mut calls, &mut cancel);
                if same_order {
                    draft.pending = draft.pending - usize::from(was_pending)
                        + usize::from(member.asked.active.is_some() || calls.contains_key(&id));
                    draft.stale = draft.stale - usize::from(was_stale)
                        + usize::from(!member.asked.is_current_asked(resource.context));
                    if let Some(cause) = &member.failure {
                        draft.failed.insert(i, cause.clone());
                    } else if had_failure {
                        draft.failed.remove(&i);
                    }
                }
            }
        }
        if let Some(reads) = self.join_reads(scope) {
            if *self.live.join_reads != *reads {
                live.get_or_insert_with(|| self.live.clone_draft())
                    .join_reads = Rc::new(reads.clone());
                changed = true;
            }
            reads.append(&mut argument_reads);
        }
        let values_changed = if same_order {
            false
        } else {
            let live = live.as_mut().unwrap();
            live.pending = 0;
            live.stale = 0;
            live.failed.clear();
            for (pos, &id) in order.iter().enumerate() {
                if positions[id].first() == pos {
                    let m = live.by_id[id].as_deref().expect("listed member");
                    live.pending +=
                        usize::from(m.asked.active.is_some() || calls.contains_key(&id));
                    live.stale += usize::from(!m.asked.is_current_asked(resource.context));
                    if let Some(cause) = &m.failure {
                        live.failed.insert(pos, cause.clone());
                    }
                }
            }
            if unique_seen < live.keys.len() {
                let mut dropped = Vec::new();
                Rc::make_mut(&mut live.keys).retain(|_, &mut id| {
                    if !positions[id].as_slice().is_empty() {
                        return true;
                    }
                    if let Some(cap) = live.by_id[id].take().and_then(|m| m.asked.active) {
                        dropped.push((id, cap));
                    }
                    false
                });
                dropped.sort_unstable_by_key(|(id, _)| *id);
                cancel.extend(dropped.into_iter().map(|(_, cap)| cap));
            }
            // Keep the stable ordinals, but do not copy vacant trailing rows on each edit.
            while live.by_id.last().is_some_and(Option::is_none) {
                live.by_id.pop();
            }
            positions.truncate(live.by_id.len());
            if live.by_id.capacity() > 32 && live.by_id.len() * 4 < live.by_id.capacity() {
                live.by_id.shrink_to_fit();
                positions.shrink_to_fit();
            }
            let order_changed = order != *self.live.order;
            live.order = Rc::new(order);
            live.positions = Rc::new(positions);
            let values_changed = prior.is_some_and(|l| l.changed)
                || order_changed
                    && (live.order.len() != self.live.order.len()
                        || live
                            .order
                            .iter()
                            .zip(self.live.order.iter())
                            .any(|(&new, &old)| {
                                !exact_core_eval::equivalent(live.value(new), self.live.value(old))
                            }));
            if values_changed {
                live.aggregate.take();
            }
            changed |= order_changed;
            values_changed
        };
        Ok(changed.then(|| {
            let live = live.unwrap();
            Question::Family(ListChange {
                pending: live.pending != 0,
                failed: live.failed(),
                current: live.stale == 0,
                changed: values_changed,
                payload: Box::new(Edit {
                    live,
                    issue: calls.into_iter().collect(),
                    cancel,
                }),
            })
        }))
    }
}

impl Edit {
    pub(super) fn prepare<
        'a,
        const SENDS: bool,
        const CALLS: bool,
        const MEMBERS: bool,
        const PAGINATED: bool,
        const F: usize,
    >(
        data: &Data<SENDS, CALLS, MEMBERS, PAGINATED, F>,
        plan: &Plan,
        changes: Vec<(usize, Box<dyn core::any::Any>)>,
        turn: &mut Turn<'_>,
        prepared: &mut Prepared<F>,
        repeats: &BTreeMap<usize, usize>,
        reads: &dyn Fn(usize) -> Option<RootReads<'a>>,
    ) -> Result<(), CoreFault> {
        // Declared resources precede every member. A member keeps its runtime
        // row across refreshes, also when a later row joins an earlier family.
        let mut edits = Vec::new();
        for (index, change) in changes {
            match change.downcast::<Edit>() {
                Ok(edit) => edits.push((index, edit)),
                Err(reply) => prepared.lists.push((index, reply)),
            }
        }
        sweeps::order(data, plan, &mut edits, reads);
        let mut issuing = Vec::new();
        for (at, (family, edit)) in edits.iter_mut().enumerate() {
            for old in edit.cancel.drain(..) {
                prepared.retire(turn, old)?;
            }
            if edit.live.ordinals.len() < edit.live.by_id.len() {
                let ord = Rc::make_mut(&mut edit.live.ordinals);
                let end = prepared
                    .member_rows
                    .checked_add(edit.live.by_id.len() - ord.len())
                    .ok_or(CoreFault::ResourceExhausted)?;
                ord.extend(prepared.member_rows..end);
                prepared.member_rows = end;
            }
            for (id, work) in edit.issue.drain(..) {
                issuing.push((edit.live.ordinals[id], at, *family, id, work));
            }
        }
        issuing.sort_unstable_by_key(|row| row.0);
        for (_, at, family, id, work) in issuing {
            let target = Target::Member { family, id };
            for _ in 1..repeats.get(&family).copied().unwrap_or(0) {
                let cap = prepared.issue(turn)?;
                prepared.retire(turn, cap)?;
                prepared.sends.push((cap, target, work.clone()));
            }
            let cap = prepared.issue(turn)?;
            edits[at].1.live.member_mut(id).asked.active = Some(cap);
            prepared.sends.push((cap, target, work));
        }
        for (index, edit) in edits {
            prepared.lists.push((index, edit));
        }
        Ok(())
    }
}
/// A direct family subject keyed by its index preserves every key on delivery.
pub(super) fn indexed_family(plan: &Plan, region: u32) -> Option<usize> {
    use exact_plan::{bytes::Reader, Opcode};
    let read = |code, op| {
        let bytes = plan.code_at(code);
        let mut wire = Reader::new(&bytes);
        let (first, operands) = exact_core_eval::instruction(&mut wire).ok()?;
        let (last, _) = exact_core_eval::instruction(&mut wire).ok()?;
        (first == op && last == Opcode::Return && wire.is_empty()).then_some(operands[0] as usize)
    };
    let row = plan.regions.get(region as usize)?;
    if read(row.key, Opcode::LoadIndex)? != 0 {
        return None;
    }
    read(row.subject, Opcode::LoadResource)
}

impl Land {
    pub(super) fn positions(&self, live: &Live) -> BTreeMap<usize, Value> {
        let mut items = BTreeMap::new();
        for (&id, update) in &self.updates {
            if let Some(value) = &update.value {
                for &position in live.positions[id].as_slice() {
                    items.insert(position, value.clone());
                }
            }
        }
        items
    }
    pub(super) fn cause<'a>(&'a self, live: &'a Live) -> Option<&'a Failure> {
        let held = live
            .failed
            .iter()
            .find(|(pos, _)| !self.updates.contains_key(&live.order[**pos]))
            .map(|(&pos, cause)| (pos, cause));
        let added = self
            .updates
            .iter()
            .filter_map(|(&id, u)| Some((live.positions[id].first(), u.failure.as_ref()?)));
        held.into_iter()
            .chain(added)
            .min_by_key(|&(pos, _)| pos)
            .map(|(_, cause)| cause)
    }
    pub(super) fn new(live: &Live) -> Self {
        Self {
            updates: Default::default(),
            pending: live.pending,
            stale: live.stale,
            failed: live.failed.len(),
            changed: false,
            projection: Default::default(),
        }
    }
    pub(super) fn add(&mut self, live: &Live, id: usize, answer: Answer, context: usize) {
        let member = live.member(id);
        let was_stale = !member.asked.is_current_asked(context);
        let (value, failure, answered) = match answer {
            Ok(value) => (
                (!exact_core_eval::equivalent(&member.value, &value)).then_some(value),
                None,
                true,
            ),
            Err(cause) => (None, Some(cause), false),
        };
        let now_stale = if answered {
            member.asked.closed || member.asked.asked.is_none()
        } else {
            was_stale
        };
        self.pending -= usize::from(member.asked.active.is_some());
        self.stale = self.stale - usize::from(was_stale) + usize::from(now_stale);
        self.failed =
            self.failed - usize::from(member.failure.is_some()) + usize::from(failure.is_some());
        self.changed |= value.is_some();
        let old = self.updates.insert(
            id,
            Update {
                value,
                failure,
                answered,
            },
        );
        debug_assert!(old.is_none(), "a live member concludes once per settlement");
        self.projection.take();
    }
    pub(super) fn aggregate<'a>(&'a self, live: &'a Live) -> &'a Value {
        if !self.changed {
            return live.aggregate();
        }
        self.projection.get_or_init(|| {
            live.previous.borrow_mut().take();
            Value::list(
                live.order
                    .iter()
                    .map(|id| {
                        self.updates
                            .get(id)
                            .and_then(|u| u.value.as_ref())
                            .unwrap_or_else(|| live.value(*id))
                            .clone()
                    })
                    .collect(),
            )
        })
    }
}

pub(super) struct Parameters<'a>(pub(super) &'a mut dyn Scope, pub(super) &'a [Value]);
impl Scope for Parameters<'_> {
    fn param(&self, index: u16, pc: usize) -> Result<Value, Trap> {
        self.1
            .get(index as usize)
            .cloned()
            .ok_or(Trap::BadParam { pc, index })
    }
    fn slot(&mut self, id: exact_plan::SlotsId, pc: usize) -> Result<Value, Trap> {
        self.0.slot(id, pc)
    }
    fn derive(&mut self, id: u32, pc: usize) -> Result<Value, Trap> {
        self.0.derive(id, pc)
    }
    fn resource(&mut self, id: u32, part: ResourcePart, pc: usize) -> Result<Value, Trap> {
        self.0.resource(id, part, pc)
    }
    fn mutation(&mut self, id: usize, failed: bool, pc: usize) -> Result<Value, Trap> {
        self.0.mutation(id, failed, pc)
    }
    fn resource_failure(&mut self, id: usize, pc: usize) -> Result<Value, Trap> {
        self.0.resource_failure(id, pc)
    }
    fn mutation_failure(&mut self, id: usize, pc: usize) -> Result<Value, Trap> {
        self.0.mutation_failure(id, pc)
    }
    fn executable(&self, id: u32) -> Option<alloc::rc::Rc<[Step]>> {
        self.0.executable(id)
    }
    fn cut(&self, region: Option<u32>) -> Option<u16> {
        self.0.cut(region)
    }
    fn clock(&mut self) -> Option<f64> {
        self.0.clock()
    }
    fn routes(&self) -> Option<&exact_core_eval::routes::Routes> {
        self.0.routes()
    }
}
