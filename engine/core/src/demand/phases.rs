use super::*;
use crate::journal::Write;
use crate::{CoreSession, Turn};
use alloc::string::String;
use core::fmt::Write as _;

fn scoped_port(kind: RootKind) -> Option<usize> {
    match kind {
        RootKind::Action => Some(0),
        RootKind::IntoView => Some(1),
        _ => None,
    }
}

impl CoreSession {
    /// Reserve the scalar cells a stateful plan will define before its first turn.
    pub fn reserve_cells(&mut self, count: usize) -> Result<(), CoreFault> {
        self.demand.cells.try_reserve_exact(count)?;
        Ok(())
    }

    pub fn source(&mut self, value: DemandValue) -> Result<CellId, CoreFault> {
        self.demand.define(
            None,
            Some(Sample {
                value,
                changed_at: self.clocks().0,
            }),
            None,
        )
    }
    pub fn derive(&mut self, expr: Expr) -> Result<CellId, CoreFault> {
        self.demand.define(Some(expr), None, None)
    }
    /// A retained mounted read writes its final scalar into this scene text slot. The
    /// binding is defined and indexed by its live node, or refused with nothing left: no
    /// fallible step falls between the definition and its entry (`1190/binding-lifetime`).
    pub fn text_binding(&mut self, input: CellId, node: SlotId) -> Result<CellId, CoreFault> {
        #[cfg(test)]
        let dead = self.seeds.bind_dead;
        #[cfg(not(test))]
        let dead = false;
        if !dead && !self.arena.contains(node) {
            return Err(CoreFault::StaleSlot);
        }
        let mut bound = self
            .text_bindings
            .get(node.bits())
            .cloned()
            .unwrap_or_default();
        let define = |s: &mut Self| s.demand.define(Some(Expr::Read(input)), None, Some(node));
        #[cfg(test)]
        let early = if self.seeds.define_first {
            Some(define(self)?)
        } else {
            None
        };
        #[cfg(test)]
        if core::mem::take(&mut self.seeds.refuse_binding_index) {
            return Err(CoreFault::AllocationRefused);
        }
        bound.try_reserve(1)?;
        #[cfg(test)]
        let id = match early {
            Some(id) => id,
            None => define(self)?,
        };
        #[cfg(not(test))]
        let id = define(self)?;
        bound.push(id);
        self.text_bindings.put(node.bits(), bound);
        Ok(id)
    }
    /// A removed node ends the mounted bindings that write it and leaves the index, in the
    /// removing turn and journaled with it, so no subscription outlives its node and the
    /// index holds live nodes only (`1190/binding-lifetime`).
    pub(crate) fn end_bindings(&mut self, node: SlotId) -> Result<(), CoreFault> {
        #[cfg(test)]
        if self.seeds.keep_bindings {
            return Ok(());
        }
        let Some(entry) = self.text_bindings.get(node.bits()).cloned() else {
            return Ok(());
        };
        let bound = &entry[..];
        #[cfg(test)]
        let bound = &bound[..bound.len().min(if self.seeds.release_first {
            1
        } else {
            usize::MAX
        })];
        for &id in bound {
            let roots = self.demand.get(id)?.state.roots[RootKind::MountedBinding as usize];
            for _ in 0..roots {
                push(&mut self.evaluation.released, id)?;
                let journal = &mut self.scratch.journal;
                self.demand
                    .root(id, RootKind::MountedBinding, false, journal)?;
            }
        }
        #[cfg(test)]
        if self.seeds.keep_index {
            return Ok(());
        }
        self.scratch.journal.binding_removed(node.bits(), entry)?;
        self.text_bindings.remove(node.bits());
        Ok(())
    }
    /// Whether `id` is a binding of a live node whose removal no turn has staged.
    fn bound(&self, id: CellId, node: SlotId) -> bool {
        #[cfg(test)]
        if self.seeds.retain_staged {
            return self.arena.contains(node);
        }
        self.arena.contains(node)
            && (self.text_bindings.get(node.bits())).is_some_and(|b| b.contains(&id))
    }
    /// How many nodes the index of text bindings holds an entry for.
    #[doc(hidden)]
    pub fn text_binding_nodes(&self) -> usize {
        self.text_bindings.iter().count()
    }
    pub fn committed(&self, id: CellId) -> Option<Sample> {
        self.demand.get(id).ok()?.state.committed.map(|m| m.sample)
    }
    pub fn demand_counters(&self) -> DemandCounters {
        #[cfg(debug_assertions)]
        {
            self.demand.counters
        }
        #[cfg(not(debug_assertions))]
        {
            Default::default()
        }
    }
    pub fn body_count(&self, id: CellId) -> Option<u64> {
        let cell = self.demand.get(id).ok()?;
        #[cfg(debug_assertions)]
        {
            Some(cell.bodies)
        }
        #[cfg(not(debug_assertions))]
        {
            let _ = cell;
            Some(0)
        }
    }
    pub fn root_count(&self, id: CellId, kind: RootKind) -> u32 {
        let Ok(cell) = self.demand.get(id) else {
            return 0;
        };
        if let Some(port) = scoped_port(kind) {
            return cell
                .candidate
                .filter(|(stamp, _)| *stamp == self.evaluation.stamp)
                .map_or(0, |(_, i)| self.evaluation.candidates[i].scoped[port]);
        }
        cell.state.roots[kind as usize]
    }
    pub fn direct_reads(&self, id: CellId) -> [Option<CellId>; 2] {
        self.demand
            .get(id)
            .ok()
            .and_then(|c| c.state.committed)
            .map_or([None; 2], |m| m.reads.map(|r| r.map(|r| r.id)))
    }
    /// Notifications from the last committed settlement.
    pub fn demand_changes(&self) -> &[DemandChange] {
        &self.demand.changes
    }

    fn attach(&mut self, id: CellId, kind: RootKind) -> Result<(), CoreFault> {
        if let Some(port) = scoped_port(kind) {
            let i = self.evaluation.index(&mut self.demand, id)?;
            let count = &mut self.evaluation.candidates[i].scoped[port];
            let next = count.checked_add(1).ok_or(CoreFault::IntegerOverflow)?;
            push(&mut self.evaluation.scoped, (id, kind))?;
            *count = next;
            return Ok(());
        }
        push(&mut self.evaluation.new_roots, id)?;
        self.demand.root(id, kind, true, &mut self.scratch.journal)
    }
    pub(crate) fn scope_mark(&self) -> usize {
        self.evaluation.scoped.len()
    }
    pub(crate) fn end_scope(&mut self, start: usize) -> Result<(), CoreFault> {
        if start > self.scope_mark() {
            return Err(CoreFault::InvalidPhase);
        }
        for (id, kind) in self.evaluation.scoped.drain(start..) {
            let (_, i) = self
                .demand
                .get(id)?
                .candidate
                .filter(|(s, _)| *s == self.evaluation.stamp)
                .ok_or(CoreFault::InvalidPlan)?;
            let candidate = self
                .evaluation
                .candidates
                .get_mut(i)
                .ok_or(CoreFault::InvalidPlan)?;
            let count = candidate
                .scoped
                .get_mut(scoped_port(kind).ok_or(CoreFault::InvalidPhase)?)
                .ok_or(CoreFault::InvalidPlan)?;
            *count = count.checked_sub(1).ok_or(CoreFault::InvalidPlan)?;
        }
        Ok(())
    }
    pub(crate) fn root_read(
        &mut self,
        id: CellId,
        kind: RootKind,
    ) -> Result<DemandValue, CoreFault> {
        self.attach(id, kind)?;
        #[cfg(debug_assertions)]
        let live = self.root_count(id, kind) != 0;
        Ok(self
            .evaluation
            .pull(
                &mut self.demand,
                id,
                0,
                #[cfg(debug_assertions)]
                live,
            )?
            .value)
    }

    fn check_write(&self, id: CellId, value: DemandValue) -> Result<DemandValue, CoreFault> {
        let old = self
            .demand
            .get(id)?
            .state
            .source
            .ok_or(CoreFault::TypeMismatch)?;
        if core::mem::discriminant(&old) != core::mem::discriminant(&value) {
            return Err(CoreFault::TypeMismatch);
        }
        Ok(old)
    }
    fn merge_source(&mut self, id: CellId, value: DemandValue) -> Result<(), CoreFault> {
        if self.check_write(id, value)? == value {
            return Ok(());
        }
        let cell = &mut self.demand.cells[id.0];
        if cell.source_mark != self.evaluation.stamp {
            push(&mut self.evaluation.sources, id)?;
            cell.source_mark = self.evaluation.stamp;
        }
        self.demand.edit(id, &mut self.scratch.journal)?.source = Some(value);
        Ok(())
    }

    fn merge_overlay(&mut self) -> Result<(), CoreFault> {
        let next = self.protocol.next_revision(self.evaluation.revision)?;
        self.end_scope(0)?;
        let mut buffer = core::mem::take(&mut self.evaluation.overlay.0);
        for (index, &(id, value)) in buffer.iter().enumerate() {
            if let Err(fault) = self.merge_source(id, value) {
                buffer.drain(..index);
                self.evaluation.overlay.0 = buffer;
                return Err(fault);
            }
        }
        self.evaluation.phase = TurnPhase::IntoView;
        self.evaluation.revision = next;
        Ok(())
    }

    pub(crate) fn settle_demand(&mut self) -> Result<(), CoreFault> {
        if self.evaluation.phase == TurnPhase::ActionSnapshot {
            self.merge_overlay()?;
        }
        self.evaluation.revision = self.protocol.next_revision(self.evaluation.revision)?;
        self.evaluation.phase = TurnPhase::FinalSettle;
        for i in 0..self.evaluation.sources.len() {
            let id = self.evaluation.sources[i];
            let state = &self.demand.cells[id.0].state;
            let old = state.committed.ok_or(CoreFault::InvalidPlan)?.sample;
            if state.source.ok_or(CoreFault::InvalidPlan)? != old.value {
                self.evaluation.readers(&mut self.demand, id)?;
            }
        }
        for i in 0..self.evaluation.new_roots.len() {
            let id = self.evaluation.new_roots[i];
            if self.demand.cells[id.0].state.rooted() {
                self.evaluation.mark(&mut self.demand, id)?;
            }
        }
        while let Some(id) = self.evaluation.frontier.pop() {
            let live = self.evaluation.live(&mut self.demand, id)?;
            if !live {
                continue;
            }
            let old = self.demand.cells[id.0].state.committed;
            let value = self
                .evaluation
                .pull(
                    &mut self.demand,
                    id,
                    0,
                    #[cfg(debug_assertions)]
                    live,
                )?
                .value;
            if old.is_some_and(|m| m.sample.value == value) {
                #[cfg(debug_assertions)]
                {
                    self.demand.counters.early_cutoffs += 1;
                }
                continue;
            }
            self.evaluation.readers(&mut self.demand, id)?;
        }
        for i in 0..self.evaluation.sources.len() {
            let id = self.evaluation.sources[i];
            let sample = self.evaluation.pull(
                &mut self.demand,
                id,
                0,
                #[cfg(debug_assertions)]
                false,
            )?;
            self.notify(id, sample)?;
            let state = self.demand.edit(id, &mut self.scratch.journal)?;
            state.committed = Some(Memo {
                sample,
                reads: [None; 2],
            });
        }
        for i in 0..self.evaluation.candidates.len() {
            let c = &self.evaluation.candidates[i];
            if c.verified == self.evaluation.revision {
                self.notify(c.id, c.memo.ok_or(CoreFault::InvalidPlan)?.sample)?;
            }
        }
        self.evaluation
            .reconcile(&mut self.demand, &mut self.scratch.journal)?;
        Ok(())
    }

    fn notify(&mut self, id: CellId, sample: Sample) -> Result<(), CoreFault> {
        let cell = self.demand.get(id)?;
        let changed = cell
            .state
            .committed
            .is_none_or(|m| m.sample.value != sample.value);
        if changed {
            for kind in [
                RootKind::Settlement,
                RootKind::LayoutConstraint,
                RootKind::MountedBinding,
            ] {
                let count = cell.state.roots[kind as usize];
                if count != 0 {
                    push(
                        &mut self.evaluation.changes,
                        DemandChange {
                            cell: id,
                            kind,
                            count,
                            sample,
                        },
                    )?;
                }
            }
        }
        if let Some(node) = cell.output.filter(|_| {
            cell.state.roots[RootKind::MountedBinding as usize] != 0
                && (changed || cell.mount_mark == self.evaluation.stamp)
        }) {
            let mut buf = String::new();
            buf.try_reserve(20)?;
            match sample.value {
                DemandValue::Int(n) => {
                    write!(buf, "{n}").map_err(|_| CoreFault::AllocationRefused)?
                }
                DemandValue::Bool(b) => buf.push_str(if b { "true" } else { "false" }),
            }
            let text = self.text(&buf)?;
            self.stage(Write::Set(node, text))?;
        }
        Ok(())
    }

    pub(crate) fn commit_demand(&mut self) {
        for c in &self.evaluation.candidates {
            if c.verified == self.evaluation.revision && !self.demand.cells[c.id.0].state.unused() {
                self.demand.cells[c.id.0].state.committed = c.memo;
            }
        }
        #[cfg(debug_assertions)]
        for change in &self.evaluation.changes {
            self.demand.counters.notifications += u64::from(change.count);
        }
        self.demand.changes = core::mem::take(&mut self.evaluation.changes);
    }
}

impl Turn<'_> {
    pub fn phase(&self) -> TurnPhase {
        self.session.evaluation.phase
    }
    pub fn revision(&self) -> Revision {
        self.session.evaluation.revision
    }
    pub fn read_cell(&mut self, id: CellId) -> Result<DemandValue, CoreFault> {
        self.stage(|s| s.root_read(id, RootKind::Action))
    }
    pub fn write_cell(&mut self, id: CellId, value: DemandValue) -> Result<(), CoreFault> {
        self.stage(|s| {
            s.check_write(id, value)?;
            push(&mut s.evaluation.overlay.0, (id, value))
        })
    }
    pub fn retain(&mut self, id: CellId, kind: RootKind) -> Result<(), CoreFault> {
        self.stage(|s| {
            if !matches!(
                kind,
                RootKind::Settlement | RootKind::MountedBinding | RootKind::LayoutConstraint
            ) {
                return Err(CoreFault::InvalidPlan);
            }
            // A binding whose node is gone, or whose removal this turn staged, has nothing
            // to write.
            let output = s.demand.get(id)?.output;
            if kind == RootKind::MountedBinding && output.is_some_and(|n| !s.bound(id, n)) {
                return Err(CoreFault::StaleSlot);
            }
            if kind == RootKind::MountedBinding && s.root_count(id, kind) == 0 {
                s.demand.get(id)?;
                s.demand.cells[id.0].mount_mark = s.evaluation.stamp;
            }
            #[cfg(test)]
            if s.seeds.retain_once
                && kind == RootKind::MountedBinding
                && s.root_count(id, kind) != 0
            {
                return Ok(());
            }
            s.attach(id, kind)
        })
    }
    pub fn release(&mut self, id: CellId, kind: RootKind) -> Result<(), CoreFault> {
        self.stage(|s| {
            if matches!(kind, RootKind::Action | RootKind::IntoView) {
                return Err(CoreFault::InvalidPlan);
            }
            push(&mut s.evaluation.released, id)?;
            s.demand.root(id, kind, false, &mut s.scratch.journal)
        })
    }
    pub fn root_count(&self, id: CellId, kind: RootKind) -> u32 {
        self.session.root_count(id, kind)
    }
    /// Ordered direct attempts, including the read that raised the current turn's fault.
    pub fn read_trace(&self, id: CellId) -> [Option<CellId>; 2] {
        let s = &self.session;
        s.demand
            .get(id)
            .ok()
            .and_then(|c| c.candidate)
            .filter(|(stamp, _)| *stamp == s.evaluation.stamp)
            .map_or([None; 2], |(_, i)| s.evaluation.candidates[i].trace)
    }
    /// Closes action scope. Settlement starts after the query callback returns.
    pub fn into_view<T>(
        &mut self,
        query: impl FnOnce(&mut ViewQuery<'_, '_>) -> Result<T, CoreFault>,
    ) -> Result<T, CoreFault> {
        let result = self
            .guarded(|s| {
                if s.evaluation.phase != TurnPhase::ActionSnapshot {
                    return Err(CoreFault::InvalidPhase);
                }
                s.merge_overlay()
            })
            .and_then(|()| query(&mut ViewQuery { turn: self }));
        let cleanup = self.session.end_scope(0);
        self.guarded(|_| {
            cleanup?;
            result
        })
    }
}

pub struct ViewQuery<'a, 'session> {
    pub(crate) turn: &'a mut Turn<'session>,
}
impl ViewQuery<'_, '_> {
    pub fn root_count(&self, id: CellId, kind: RootKind) -> u32 {
        self.turn.root_count(id, kind)
    }
    pub fn read_trace(&self, id: CellId) -> [Option<CellId>; 2] {
        self.turn.read_trace(id)
    }
    pub fn revision(&self) -> Revision {
        self.turn.revision()
    }
    pub fn read_cell(&mut self, id: CellId) -> Result<DemandValue, CoreFault> {
        self.turn.guarded(|s| s.root_read(id, RootKind::IntoView))
    }
    /// Acquires one layout subscription. Release it when the collected constraint is replaced.
    pub fn layout_constraint(&mut self, id: CellId) -> Result<DemandValue, CoreFault> {
        self.turn
            .guarded(|s| s.root_read(id, RootKind::LayoutConstraint))
    }
    pub fn write_cell(&mut self, id: CellId, value: DemandValue) -> Result<(), CoreFault> {
        self.turn.guarded(|s| {
            if s.check_write(id, value)? != value {
                s.protocol.issue_query_revision()?;
                let next = s.protocol.next_revision(s.evaluation.revision)?;
                s.merge_source(id, value)?;
                s.evaluation.revision = next;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn end_scope_and_reconcile_reject_incomplete_records() {
        let mut s = CoreSession::new(1);
        let a = s.derive(Expr::Read(CellId(20))).unwrap();
        s.turn(|t| {
            let s = &mut t.session;
            s.attach(a, RootKind::IntoView)?;
            let c = s.evaluation.candidates.first_mut().unwrap();
            c.scoped[1] = 0;
            c.verified = s.evaluation.revision;
            assert_eq!(s.end_scope(0), Err(CoreFault::InvalidPlan));
            assert_eq!(
                s.evaluation
                    .reconcile(&mut s.demand, &mut s.scratch.journal),
                Err(CoreFault::InvalidPlan)
            );
            Err::<(), _>(CoreFault::DivByZero)
        })
        .unwrap_err();
    }
    #[test]
    fn cell_and_allocator_rejournal_after_a_nested_watermark() {
        let mut s = CoreSession::new(1);
        let a = s.source(DemandValue::Int(0)).unwrap();
        s.scratch.journal.begin(DedupStamp(1));
        s.demand.edit(a, &mut s.scratch.journal).unwrap().source = Some(DemandValue::Int(1));
        let outer = s.arena.allocate(&mut s.scratch.journal).unwrap();
        for _ in 0..2 {
            let mark = s.scratch.mark();
            s.demand.edit(a, &mut s.scratch.journal).unwrap().source = Some(DemandValue::Int(2));
            s.arena.recycle(outer, &mut s.scratch.journal).unwrap();
            let next = s.arena.allocate(&mut s.scratch.journal).unwrap();
            assert_ne!(outer, next);
            let mut journal = core::mem::take(&mut s.scratch.journal);
            journal.replay(mark.records, &mut s).unwrap();
            s.scratch.journal = journal;
            s.scratch.reset(mark);
            assert_eq!(
                s.demand.get(a).unwrap().state.source,
                Some(DemandValue::Int(1))
            );
            assert!(s.arena.contains(outer));
            assert!(!s.arena.contains(next));
        }
        let mut journal = core::mem::take(&mut s.scratch.journal);
        journal.replay(0, &mut s).unwrap();
        assert_eq!(
            s.demand.get(a).unwrap().state.source,
            Some(DemandValue::Int(0))
        );
        assert!(!s.arena.contains(outer));
    }
    #[test]
    fn second_merge_refusal_preserves_suffix_phase_and_revision() {
        let mut s = CoreSession::new(1);
        let a = s.source(DemandValue::Int(0)).unwrap();
        let b = s.source(DemandValue::Bool(false)).unwrap();
        s.turn(|t| {
            t.write_cell(a, DemandValue::Int(1))?;
            let s = &mut t.session;
            let old = s.evaluation.revision;
            s.evaluation.overlay.0.push((b, DemandValue::Int(2)));
            assert_eq!(s.merge_overlay(), Err(CoreFault::TypeMismatch));
            assert_eq!(s.evaluation.phase, TurnPhase::ActionSnapshot);
            assert_eq!(s.evaluation.revision, old);
            assert_eq!(s.evaluation.overlay.0, [(b, DemandValue::Int(2))]);
            s.evaluation.overlay.0[0].1 = DemandValue::Bool(true);
            s.merge_overlay()?;
            assert_eq!(s.check_write(a, DemandValue::Int(0))?, DemandValue::Int(1));
            Err::<(), _>(CoreFault::DivByZero)
        })
        .unwrap_err();
        assert_eq!(s.committed(a).unwrap().value, DemandValue::Int(0));
        assert_eq!(s.committed(b).unwrap().value, DemandValue::Bool(false));
    }
}
