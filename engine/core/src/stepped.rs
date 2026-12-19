//! Resumable turns that return to their host at layout, unmount, preparation,
//! commit and rollback checkpoints (`1190/bounded-turns`, LLP 1190 C4).
use crate::{
    demand,
    door::{CapabilityRecord, DoorVerdict},
    journal::{DedupStamp, Revision, Watermark, Write},
    keyed,
    layout_seam::LayoutOutput,
    scene_delta::{Pending, ReaderProjection, TextNode},
    CoreFault, CoreSession, CoreVerdict, RefusalCause, SlotId, Turn,
};
use core::{
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};

struct YieldOnce(bool);

impl Future for YieldOnce {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            Poll::Ready(())
        } else {
            self.0 = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

/// Return control to the caller for one poll before continuing the turn.
pub async fn yield_checkpoint() {
    YieldOnce(false).await
}

struct TurnGuard<'a> {
    session: &'a mut CoreSession,
    mark: Option<Watermark>,
    active: bool,
}

impl Drop for TurnGuard<'_> {
    fn drop(&mut self) {
        if self.active {
            if let Some(mark) = self.mark {
                let mut journal = core::mem::take(&mut self.session.scratch.journal);
                let _ = journal.replay(mark.records, self.session);
                self.session.scratch.journal = journal;
                self.session
                    .layout
                    .rollback(&mut self.session.layout_links.driver);
                self.session.evaluation = demand::DemandTurn::default();
                self.session.reset_writes(mark);
            }
            self.session.door.writer = false;
        }
    }
}

impl CoreSession {
    /// Run a turn whose layout flush, unmount, scene preparation, commit, rollback and
    /// scratch reset yield to the host at each bounded checkpoint.
    pub async fn turn_async<T, F>(&mut self, action: F) -> Result<T, CoreVerdict>
    where
        F: AsyncFnOnce(&mut Turn<'_>) -> Result<T, CoreFault>,
    {
        self.run_async(None, action).await
    }

    async fn run_async<T, F>(
        &mut self,
        cap: Option<CapabilityRecord>,
        action: F,
    ) -> Result<T, CoreVerdict>
    where
        F: AsyncFnOnce(&mut Turn<'_>) -> Result<T, CoreFault>,
    {
        if self.door.writer {
            return Err(CoreVerdict::Door(DoorVerdict::Busy));
        }
        if self.scratch.document.is_some() {
            return Err(CoreVerdict::Refused(RefusalCause::Fault(
                CoreFault::InvalidPhase,
            )));
        }
        let epoch = self
            .scene
            .reader
            .epoch()
            .checked_add(1)
            .ok_or(CoreVerdict::ResourceExhausted)?;
        let previous = self.clocks().0;
        let stamp = self.protocol.reserve(self.limits)?;
        self.evaluation = demand::DemandTurn::new(Revision(previous.0 + 1), stamp);
        self.door.writer = true;
        let mut guard = TurnGuard {
            session: self,
            mark: None,
            active: true,
        };
        let result = guard.run_open(cap, action, stamp, epoch).await;
        guard.active = false;
        guard.session.door.writer = false;
        result
    }

    pub(crate) async fn flush_layout_async(&mut self) -> Result<(), CoreFault> {
        self.layout
            .flush_async(&mut self.scratch.journal, &mut self.layout_links)
            .await
    }

    async fn prepare_async(
        &mut self,
        mark: Watermark,
        epoch: u64,
        reader: &mut ReaderProjection,
        pending: &mut Pending,
    ) -> Result<bool, CoreFault> {
        const SPLICE_BATCH_CHUNK: usize = 8;
        const SPLICE_EDIT_CHUNK: usize = 32;
        const WRITE_CHUNK: usize = 32;
        const NODE_CHUNK: usize = 32;

        let splice_count = self.scratch.splices.len();
        let mut splice_work = 0usize;
        for i in 0..splice_count {
            let base = self.scratch.splices[i].base;
            let parent = self.scratch.splices[i].parent;
            if base != self.scene.splice_base() {
                return Err(CoreFault::StaleBase);
            }
            let edits_len = self.scratch.splices[i].edits.len();
            if edits_len <= SPLICE_EDIT_CHUNK {
                pending.splice(
                    &self.scratch.splices[i],
                    reader,
                    epoch,
                    #[cfg(debug_assertions)]
                    &mut self.counters,
                )?;
                splice_work += 1;
                if splice_work >= SPLICE_BATCH_CHUNK {
                    splice_work = 0;
                    yield_checkpoint().await;
                }
            } else {
                let mut offset = 0;
                while offset < edits_len {
                    let end = (offset + SPLICE_EDIT_CHUNK).min(edits_len);
                    pending.splice_edits(
                        base,
                        parent,
                        &self.scratch.splices[i].edits[offset..end],
                        reader,
                        epoch,
                        #[cfg(debug_assertions)]
                        &mut self.counters,
                    )?;
                    offset = end;
                    yield_checkpoint().await;
                }
            }
        }
        if splice_count > 0 {
            yield_checkpoint().await;
        }
        let mut changed = false;
        let mut needs_order_recompose = false;
        for i in 0..splice_count {
            if i != 0 && i % 32 == 0 {
                yield_checkpoint().await;
            }
            let parent = self.scratch.splices[i].parent;
            if self.scene.reader.child_order(parent).len() != reader.child_order(parent).len() {
                changed = true;
                break;
            }
            needs_order_recompose = true;
        }
        if !changed && needs_order_recompose {
            yield_checkpoint().await;
            changed = self.orders_changed(epoch)?;
            yield_checkpoint().await;
        }
        let writes_end = self.scratch.writes.len();
        for start in (mark.writes..writes_end).step_by(WRITE_CHUNK) {
            if start != mark.writes {
                yield_checkpoint().await;
            }
            self.prepare_writes(start..(start + WRITE_CHUNK).min(writes_end), epoch, None)?;
        }
        if writes_end > mark.writes {
            yield_checkpoint().await;
        }
        let touched_end = self.scratch.touched.len();
        for i in mark.touched..touched_end {
            if i != mark.touched && (i - mark.touched) % NODE_CHUNK == 0 {
                yield_checkpoint().await;
            }
            let id = self.scratch.touched[i];
            if self.settle_prepared_node(id, reader, pending)? {
                changed = true;
            }
        }
        let layout_end = self.scratch.journal.layout_rows_len();
        let mut settled_layout = 0usize;
        for i in mark.layout_rows..layout_end {
            let id = self.scratch.journal.layout_row_id(i);
            if self.scratch.journal.node_touched(id.slot) {
                continue;
            }
            if settled_layout != 0 && settled_layout % NODE_CHUNK == 0 {
                yield_checkpoint().await;
            }
            settled_layout += 1;
            if self.settle_prepared_node(id, reader, pending)? {
                changed = true;
            }
        }
        self.timers.try_reserve(self.scratch.timers.len())?;
        let additional = self.scratch.effects.len() - mark.effects;
        if self
            .effects
            .len()
            .checked_add(additional)
            .is_none_or(|n| n > self.limits.committed_effects)
        {
            return Err(CoreFault::AllocationRefused);
        }
        self.effects.try_reserve(additional)?;
        Ok(changed)
    }

    pub(crate) fn settle_prepared_node(
        &mut self,
        id: SlotId,
        reader: &mut ReaderProjection,
        pending: &mut Pending,
    ) -> Result<bool, CoreFault> {
        #[cfg(debug_assertions)]
        {
            self.counters.settlement_row_visits += 1;
        }
        let (layout, extended) = match self
            .layout
            .output_and_extended(id, self.layout_links.borders)
        {
            Some((l, e)) => (Some(l), e),
            None => (None, None),
        };
        #[cfg(test)]
        let extended = extended.and_then(|mut e| {
            let seeds = &self.seeds;
            if seeds.paint_blind {
                e.border = Default::default();
            }
            if seeds.clip_blind {
                e.clear_scroll();
            }
            (e.bits() != 0 || e.has_extra()).then_some(e)
        });
        let node_entry = self.nodes.get(id);
        let extended = node_entry.and(extended);
        let (same_row, ids) = match node_entry {
            Some((text, properties)) => {
                let mount_generation = self.arena.mount(id);
                let number = self.arena.number(id);
                (
                    self.scene.reader.matches_row(
                        id,
                        mount_generation,
                        number,
                        text,
                        properties,
                        layout,
                    ),
                    Some((mount_generation, number)),
                )
            }
            None => (self.scene.reader.row_absent(id), None),
        };
        if same_row && extended == self.scene.reader.extended(id) {
            return Ok(false);
        }
        let new = node_entry
            .zip(ids)
            .map(|((text, properties), (mg, num))| TextNode {
                properties: properties.clone(),
                mount_generation: mg,
                number: num,
                id,
                text: text.clone(),
                layout,
            });
        let directed = new.as_ref().and_then(|n| n.layout?.parent).is_some();
        reader.set_directed(
            id,
            directed,
            #[cfg(debug_assertions)]
            &mut self.counters,
        )?;
        let new = reader.set(
            id.slot,
            new,
            #[cfg(debug_assertions)]
            &mut self.counters,
        )?;
        reader.set_extended(id, extended);
        pending.compose(
            &self.scene.reader,
            id,
            new,
            extended,
            directed,
            #[cfg(debug_assertions)]
            &mut self.counters,
        )?;
        Ok(true)
    }

    async fn unmount_node_async(&mut self, id: SlotId) -> Result<(), CoreFault> {
        self.end_bindings(id)?;
        self.detach_order(id, None)?;
        self.layout
            .unmount_async(id, &mut self.scratch.journal, &mut self.layout_links.driver)
            .await
    }
}

impl TurnGuard<'_> {
    async fn run_open<T, F>(
        &mut self,
        cap: Option<CapabilityRecord>,
        action: F,
        stamp: DedupStamp,
        epoch: u64,
    ) -> Result<T, CoreVerdict>
    where
        F: AsyncFnOnce(&mut Turn<'_>) -> Result<T, CoreFault>,
    {
        self.session.layout_links.poll_retired();
        self.session.scratch.journal.begin(stamp);
        let mark = self.session.scratch.mark();
        self.mark = Some(mark);
        self.session
            .layout
            .begin(&mut self.session.layout_links.driver);
        let result = {
            let mut turn = Turn {
                session: self.session,
                baked: None,
                fault: None,
                style_run: None,
            };
            let result = action(&mut turn).await;
            turn.fault.map_or(result, Err)
        };
        let mut reader = self.session.scene.reader.clone();
        let mut pending = self.session.scene.pending.clone();
        let mut changed = false;
        let prepared = match result {
            Ok(value) => {
                let step = async {
                    self.session.settle_demand()?;
                    self.session.flush_layout_async().await?;
                    changed = self
                        .session
                        .prepare_async(mark, epoch, &mut reader, &mut pending)
                        .await?;
                    self.session
                        .finish(cap, None)
                        .map_err(|error| match error {
                            CoreVerdict::Door(_) => CoreFault::StaleScope,
                            _ => CoreFault::ResourceExhausted,
                        })?;
                    Ok(value)
                };
                step.await
            }
            Err(fault) => Err(fault),
        };
        match prepared {
            Ok(value) => {
                self.session
                    .layout
                    .commit_async(&mut self.session.layout_links.driver)
                    .await;
                self.session.commit_demand();
                #[cfg(test)]
                let changed = changed || self.session.seeds.advance_quiet;
                #[cfg(debug_assertions)]
                let before = if changed { reader.reclaims() } else { 0 };
                let (drop_reader, drop_pending) = if changed {
                    reader.epoch = epoch;
                    (
                        core::mem::replace(&mut self.session.scene.reader, reader),
                        core::mem::replace(&mut self.session.scene.pending, pending),
                    )
                } else {
                    (reader, pending)
                };
                self.session
                    .effects
                    .extend_from_slice(&self.session.scratch.effects[mark.effects..]);
                self.session.timers.append(&mut self.session.scratch.timers);
                self.session.evaluation = demand::DemandTurn::default();
                reset_scratch_async(
                    &mut self.session.scratch,
                    &mut self.session.staged_text,
                    mark,
                )
                .await;
                drop_reader.drop_async().await;
                drop_pending.drop_async().await;
                #[cfg(debug_assertions)]
                if changed {
                    self.session.table.count(|c| {
                        c.commit_reclaims += self.session.scene.reader.reclaims() - before
                    });
                }
                self.session.settled_records = self.session.outcomes().len();
                Ok(value)
            }
            Err(fault) => {
                let mut journal = core::mem::take(&mut self.session.scratch.journal);
                let mut replayed = Ok(0u64);
                loop {
                    match journal.replay_step(mark.records, self.session, 32) {
                        Ok((done, n)) => {
                            if let Ok(total) = &mut replayed {
                                *total += n;
                            }
                            if done {
                                break;
                            }
                            yield_checkpoint().await;
                        }
                        Err(invalid) => {
                            replayed = Err(invalid);
                            break;
                        }
                    }
                }
                self.session.scratch.journal = journal;
                self.session
                    .layout
                    .rollback_async(&mut self.session.layout_links.driver)
                    .await;
                let fault = match replayed {
                    Ok(_n) => {
                        #[cfg(debug_assertions)]
                        {
                            self.session.counters.journal_replays += _n;
                        }
                        fault
                    }
                    Err(invalid) => invalid,
                };
                reader.drop_async().await;
                pending.drop_async().await;
                self.session.evaluation = demand::DemandTurn::default();
                reset_scratch_async(
                    &mut self.session.scratch,
                    &mut self.session.staged_text,
                    mark,
                )
                .await;
                let cause = RefusalCause::Fault(fault);
                self.session.finish(cap, Some(cause))?;
                Err(CoreVerdict::Refused(cause))
            }
        }
    }
}

async fn reset_scratch_async(
    scratch: &mut crate::journal::TurnScratch,
    staged_text: &mut crate::slot::PagedColumn<usize>,
    mark: Watermark,
) {
    let mut cleared = 0usize;
    for write in &scratch.writes[mark.writes..] {
        match write {
            Write::Create(id, _) | Write::Set(id, _) | Write::Remove(id) => {
                staged_text.remove(*id);
            }
            Write::Property(..) => {}
        }
        cleared += 1;
        if cleared % 64 == 0 {
            yield_checkpoint().await;
        }
    }
    let mut popped = 0usize;
    while scratch.journal.records_len() > mark.records {
        if let Some(crate::journal::Undo::Keyed(old, _)) = scratch.journal.pop_record() {
            old.drop_async().await;
        }
        popped += 1;
        if popped % 64 == 0 {
            yield_checkpoint().await;
        }
    }
    while !scratch.reset_step(mark, 64) {
        yield_checkpoint().await;
    }
}

impl Turn<'_> {
    /// Remove a node, returning to the caller at each bounded unmount checkpoint.
    pub async fn remove_async(&mut self, id: SlotId) -> Result<(), CoreFault> {
        if let Some(fault) = self.fault {
            return Err(fault);
        }
        if self.session.keyed.window_owners.get(id.bits()).is_some() {
            self.fault = Some(CoreFault::InvalidPhase);
            return Err(CoreFault::InvalidPhase);
        }
        if self.session.window(id).is_some() {
            return self.remove_window(id);
        }
        if let Some(c) = self
            .session
            .layout
            .output(id)
            .and_then(|r| r.parent)
            .and_then(|p| self.collection(p))
            .filter(|c| c.row(id).is_some())
        {
            return self.apply_keyed(keyed::KeyedReceipt {
                base: c.base(),
                edits: alloc::vec![keyed::KeyedEdit::Delete(id)],
            });
        }
        let result = async {
            self.session.unmount_node_async(id).await?;
            self.session.scratch.writes.try_reserve(1)?;
            self.session.scratch.writes.push(Write::Remove(id));
            Ok(())
        }
        .await;
        if let Err(fault) = result {
            self.fault = Some(fault);
        }
        result
    }

    /// Flush dirty layout across checkpoints and read a node's settled layout output.
    pub async fn view_layout_async(&mut self, id: SlotId) -> Result<LayoutOutput, CoreFault> {
        if let Some(fault) = self.fault {
            return Err(fault);
        }
        let result = async {
            self.session.flush_layout_async().await?;
            self.session.layout.output(id).ok_or(CoreFault::StaleSlot)
        }
        .await;
        if let Err(fault) = result {
            self.fault = Some(fault);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::task::{Context, Poll, Waker};

    fn drive<T>(fut: impl Future<Output = T>) -> (T, usize) {
        let mut fut = core::pin::pin!(fut);
        let mut cx = Context::from_waker(Waker::noop());
        let mut polls = 0usize;
        loop {
            polls += 1;
            if let Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
                return (v, polls);
            }
        }
    }

    #[test]
    fn turn_async_commits_refuses_and_recovers_after_mid_turn_drop() {
        let mut session = CoreSession::new(1);
        let (created, polls) = drive(session.turn_async(async |turn| {
            let a = turn.create_text("alpha")?;
            yield_checkpoint().await;
            let b = turn.create_text("beta")?;
            Ok((a, b))
        }));
        let (a, b) = created.unwrap();
        assert!(polls >= 2);
        assert_eq!(session.reader().len(), 2);

        // Refused async turn rolls back cleanly across checkpoints.
        let (refused, _) = drive(session.turn_async::<(), _>(async |turn| {
            turn.set_text(a, "changed")?;
            yield_checkpoint().await;
            Err(CoreFault::StepBudgetExceeded)
        }));
        assert_eq!(
            refused,
            Err(CoreVerdict::Refused(RefusalCause::Fault(
                CoreFault::StepBudgetExceeded
            )))
        );
        assert_eq!(session.reader().get(a).unwrap().text, "alpha");

        // Dropping an in-flight async turn mid-poll releases the writer lock and rolls back.
        {
            let mut fut = core::pin::pin!(session.turn_async(async |turn| {
                turn.set_text(b, "dropped")?;
                yield_checkpoint().await;
                Ok(())
            }));
            let mut cx = Context::from_waker(Waker::noop());
            assert!(matches!(fut.as_mut().poll(&mut cx), Poll::Pending));
        }
        assert_eq!(session.reader().get(b).unwrap().text, "beta");

        // A subsequent turn succeeds after mid-turn cancellation.
        let (res, _) = drive(session.turn_async(async |turn| turn.set_text(b, "gamma")));
        res.unwrap();
        assert_eq!(session.reader().get(b).unwrap().text, "gamma");
    }
}
