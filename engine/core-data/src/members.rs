//! Member identities belong to the resource, independent of list order or request lifetime.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use core::cell::{OnceCell, RefCell};
mod sweeps;

pub(super) struct Family {
    pub dependent_join: bool,
    pub list: Vec<Step>,
    pub key: Vec<Step>,
    pub initial: Value,
    pub live: Live,
}

#[derive(Clone, Default)]
pub(super) struct Live {
    join_reads: BTreeSet<usize>,
    order: Vec<usize>,
    keys: BTreeMap<String, usize>,
    by_id: Vec<Option<Member>>,
    ordinals: Vec<usize>,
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
    positions: Vec<usize>,
}

impl ListChange {
    pub(super) fn reply(land: Box<Land>) -> Question {
        Question::Family(Self {
            pending: land.pending(),
            failed: land.failed(),
            current: land.current(),
            changed: land.changed(),
            payload: land,
        })
    }
    pub(super) fn cause<'a>(&'a self, live: &'a Live) -> Option<&'a Failure> {
        if let Some(edit) = self.get::<Edit>() {
            edit.cause()
        } else {
            self.get::<Land>().expect("member reply").cause(live)
        }
    }
    pub(super) fn aggregate<'a>(&'a self, live: &'a Live) -> &'a Value {
        if let Some(edit) = self.get::<Edit>() {
            edit.aggregate()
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

fn member_is_current(member: &Member, context: usize) -> bool {
    member
        .asked
        .asked
        .as_deref()
        .is_some_and(|now| member.asked.is_current(now, context))
}

impl Live {
    #[cfg(debug_assertions)]
    pub(super) fn work(&self) -> (usize, usize) {
        (self.reads.get(), self.writes.get())
    }
    fn member(&self, id: usize) -> &Member {
        #[cfg(debug_assertions)]
        self.reads.set(self.reads.get() + 1);
        #[cfg(test)]
        self.visited.borrow_mut().insert(id);
        self.by_id[id].as_ref().expect("listed member")
    }
    fn member_mut(&mut self, id: usize) -> &mut Member {
        self.by_id[id].as_mut().expect("listed member")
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
        for &id in &self.order {
            let Some(member) = self.by_id.get(id).and_then(Option::as_ref) else {
                out.push(0);
                continue;
            };
            out.push(1);
            out.push(u8::from(member.asked.closed));
            if !omit_cached {
                let val_bytes = member.value.to_bytes();
                out.extend_from_slice(&(val_bytes.len() as u64).to_le_bytes());
                out.extend_from_slice(&val_bytes);
                if let Some(args) = &member.asked.asked {
                    out.push(1);
                    let bytes = Value::list(args.clone()).to_bytes();
                    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
                    out.extend_from_slice(&bytes);
                } else {
                    out.push(0);
                }
            }
            if let Some(cap) = member.asked.active {
                out.push(1);
                let next = ticket_map.len() as u64;
                let mapped = *ticket_map.entry(cap.ticket()).or_insert(next);
                out.extend_from_slice(&mapped.to_le_bytes());
            } else {
                out.push(0);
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
            let member = self.by_id[id].as_mut().expect("listed member");
            let pos = member.positions[0];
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
        if self.dependent_join {
            scope.reads()
        } else {
            None
        }
    }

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
        let mut live = self.live.clone();
        if let Some(reply) = prior {
            live.install_reply(reply.clone());
        }
        // Only holes from the previous turn can be reused, in ascending order.
        let mut free = (0..self.live.by_id.len()).filter(|&i| self.live.by_id[i].is_none());
        for member in live.by_id.iter_mut().flatten() {
            member.positions.clear();
        }
        let mut calls = BTreeMap::new();
        let mut cancel = Vec::new();
        live.order.clear();
        live.pending = 0;
        live.stale = 0;
        live.failed.clear();
        let mut changed = false;
        let mut argument_reads = BTreeSet::new();
        for (i, item) in items.iter().enumerate() {
            let keyed = run(
                &self.key,
                plan,
                &mut Parameters(scope, core::slice::from_ref(item)),
            )
            .map_err(|t| t.asking(QuestionSite::Key))?;
            let key = match keyed {
                Value::Number(n) if n.is_finite() => format!(
                    "n:{}",
                    if n == 0. {
                        "0".into()
                    } else {
                        exact_num::js(n)
                    }
                ),
                Value::Bool(b) => format!("b:{b}"),
                text if text.is_str() => format!("s:{}", text.text()),
                _ => {
                    return Err(Trap::NonFiniteKey {
                        pc: self.key.last().map_or(0, |step| step.pc),
                    });
                }
            };
            let id = match live.keys.get(&key) {
                Some(&id) => id,
                None => {
                    let id = free.next().unwrap_or(live.by_id.len());
                    let member = Some(Member {
                        asked: Asked::default(),
                        value: self.initial.clone(),
                        failure: None,
                        positions: Vec::new(),
                    });
                    if id == live.by_id.len() {
                        live.by_id.push(member)
                    } else {
                        live.by_id[id] = member
                    }
                    live.keys.insert(key, id);
                    id
                }
            };
            live.order.push(id);
            let member = live.member_mut(id);
            member.positions.push(i);
            if member.positions.len() > 1 {
                continue;
            }
            // Keep the list and keys' reads apart until every element has its key.
            if let Some(reads) = self.join_reads(scope) {
                core::mem::swap(reads, &mut argument_reads);
            }
            let question = resource.ask_one(
                &member.asked,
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
                match question {
                    Question::Reuse { args } => member.asked.asked = Some(args),
                    other => {
                        if let Some(old) = member.asked.active.take() {
                            cancel.push(old);
                        }
                        member.asked.in_flight_http = None;
                        member.asked.closed =
                            matches!(other, Question::Close | Question::Unmount(_));
                        member.failure = None;
                        match other {
                            Question::Close | Question::Unmount(_) => {
                                member.asked.asked = None;
                                member.asked.answered = None;
                            }
                            Question::Rejected { args, cause } => {
                                member.asked.asked = Some(args);
                                member.failure = Some(cause);
                            }
                            Question::Ask { args, work } => {
                                member.asked.asked = Some(args);
                                if let Work::Http(http) = &work {
                                    member.asked.in_flight_http = Some(http.request.clone());
                                }
                                calls.insert(id, work);
                            }
                            _ => unreachable!("scalar member question"),
                        }
                    }
                }
            }
            let pending = member.asked.active.is_some() || calls.contains_key(&id);
            let stale = !member_is_current(member, resource.context);
            if let Some(cause) = member.failure.clone() {
                live.failed.insert(i, cause);
            }
            live.pending += usize::from(pending);
            live.stale += usize::from(stale);
        }
        if let Some(reads) = self.join_reads(scope) {
            if live.join_reads != *reads {
                live.join_reads.clone_from(reads);
                changed = true;
            }
            reads.append(&mut argument_reads);
        }
        live.keys.retain(|_, &mut id| {
            let slot = &mut live.by_id[id];
            if slot.as_ref().is_some_and(|m| !m.positions.is_empty()) {
                return true;
            }
            if let Some(cap) = slot.take().and_then(|member| member.asked.active) {
                cancel.push(cap);
            }
            false
        });
        // Keep the stable ordinals, but do not copy vacant trailing rows on each edit.
        while live.by_id.last().is_some_and(Option::is_none) {
            live.by_id.pop();
        }
        let order_changed = live.order != self.live.order;
        let values_changed = prior.is_some_and(Land::changed)
            || order_changed
                && (live.order.len() != self.live.order.len()
                    || live.order.iter().zip(&self.live.order).any(|(&new, &old)| {
                        !exact_core_eval::equivalent(live.value(new), self.live.value(old))
                    }));
        if values_changed {
            live.aggregate.take();
        }
        changed |= order_changed;
        Ok(changed.then(|| {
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
    pub(super) fn cause(&self) -> Option<&Failure> {
        self.live.failed.first_key_value().map(|(_, cause)| cause)
    }
    pub(super) fn aggregate(&self) -> &Value {
        self.live.aggregate()
    }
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
            while edit.live.ordinals.len() < edit.live.by_id.len() {
                edit.live.ordinals.push(prepared.member_rows);
                prepared.member_rows = prepared
                    .member_rows
                    .checked_add(1)
                    .ok_or(CoreFault::ResourceExhausted)?;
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
                for &position in &live.member(id).positions {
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
            .find(|(pos, _)| !self.updates.contains_key(&live.order[**pos]));
        let added = self
            .updates
            .iter()
            .filter_map(|(&id, update)| {
                Some((live.member(id).positions[0], update.failure.as_ref()?))
            })
            .min_by_key(|(pos, _)| *pos);
        held.map(|(&pos, cause)| (pos, cause))
            .into_iter()
            .chain(added)
            .min_by_key(|(pos, _)| *pos)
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
        let was_stale = !member_is_current(member, context);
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
    pub(super) fn pending(&self) -> bool {
        self.pending != 0
    }
    pub(super) fn failed(&self) -> bool {
        self.failed != 0
    }
    pub(super) fn current(&self) -> bool {
        self.stale == 0
    }
    pub(super) fn changed(&self) -> bool {
        self.changed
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_member_delivery_touches_only_its_record() {
        for size in [8, 10_000] {
            for fail in [false, true] {
                for eager in [false, true] {
                    let mut live = Live::default();
                    live.stale = size;
                    for id in 0..size {
                        live.order.push(id);
                        live.by_id.push(Some(Member {
                            asked: Asked::default(),
                            value: Value::Number(0.),
                            failure: None,
                            positions: vec![id],
                        }));
                    }
                    let mut reply = Land::new(&live);
                    let value = if fail {
                        Err(Failure::unspecified())
                    } else {
                        Ok(Value::Number(42.))
                    };
                    reply.add(&live, size / 2, value, 0);
                    if eager {
                        let _ = reply.aggregate(&live);
                    }
                    live.install_reply(reply);
                    let touched = live.visited.borrow().len();
                    assert_eq!(
                        (touched, live.writes.get()),
                        (if eager { size } else { 1 }, 1)
                    );
                    assert_eq!(live.failed(), fail);
                    println!(
                        "{size} members, failure={fail}, eager={eager}, {touched} records touched, {} updated",
                        live.writes.get()
                    );
                }
            }
        }
    }
}
