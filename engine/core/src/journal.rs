//! Persistent inverses, scratch watermarks and the independently reserved protocol log.
use crate::{
    demand::{CellId, CellState},
    door::CapabilityRecord,
    layout_seam::LayoutRow,
    scene_delta::Text,
    slot::{Heads, Meta, PagedColumn, Pages, SlotId},
    CoreFault, CoreVerdict, RefusalCause,
};
use alloc::{boxed::Box, vec::Vec};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Revision(pub u64);
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DedupStamp(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TouchStamp {
    turn: DedupStamp,
    watermark: usize,
}

pub(crate) enum Undo {
    Ticket(crate::door::TicketPreimage),
    Keyed(crate::keyed::Collections, TouchStamp),
    /// A node's entry in the index of text bindings, which a removal took out.
    Binding(u64, Vec<CellId>),
    Demand(CellId, TouchStamp),
    Layout(u32, TouchStamp),
    LayoutPage(u32),
    Body(crate::style_ir::BodyFont),
    Named(u32),
    Insets([i32; 4]),
    LayoutEnv(Box<crate::layout_seam::LayoutEnv>),
    FontViewport([f32; 2]),
    InsetReader(SlotId, u8, u8),
    /// The place among the layout seam's kept styles a new style took, and the style it
    /// replaced there.
    Style(u8, Option<crate::layout_seam::Shared>),
    Heads(Heads, TouchStamp),
    MetaPage(u32),
    Meta(u32, Meta, TouchStamp),
    NodePage(u32),
    Node(
        u32,
        Option<(u32, (Text, crate::scene_delta::Properties))>,
        TouchStamp,
    ),
}
#[derive(Default)]
pub struct TxnJournal {
    records: Vec<Undo>,
    cells: Vec<CellState>,
    /// Each layout row a turn first touches, and whether it stood before the turn. The
    /// rows that stood are kept apart, in the same order: a row the turn mounts has no
    /// preimage and takes none's room.
    layout_rows: Vec<(SlotId, bool)>,
    layout_preimages: Paged<(u32, LayoutRow)>,
    layout_marks: Pages<TouchStamp>,
    // A mark covers a preimage only while its record survives in this turn.
    stamp: TouchStamp,
    head_mark: TouchStamp,
    keyed_mark: TouchStamp,
    meta_marks: Pages<TouchStamp>,
    node_marks: Pages<TouchStamp>,
}
/// Growing the journal moves only page handles. Keep four preimages for a
/// recurring small edit and allocate sixteen at a time for a larger turn.
///
/// A boxed slice of one list keeps the session cost at sixteen bytes
/// and lets the initial allocation fail.
/// Every page but the last is full, so the length needs no word of its own.
struct Paged<T> {
    pages: Box<[Vec<Vec<T>>]>,
}
impl<T> Default for Paged<T> {
    fn default() -> Self {
        Self {
            pages: Box::default(),
        }
    }
}
impl<T> Paged<T> {
    const FIRST: usize = 4;
    const PAGE: usize = 16;
    fn before_last(pages: usize) -> usize {
        match pages {
            0 | 1 => 0,
            n => Self::FIRST + (n - 2) * Self::PAGE,
        }
    }
    fn pages(&self) -> &[Vec<T>] {
        self.pages.first().map_or(&[], Vec::as_slice)
    }
    fn len(&self) -> usize {
        let pages = self.pages();
        pages
            .last()
            .map_or(0, |last| Self::before_last(pages.len()) + last.len())
    }
    fn reserve_one(&mut self) -> Result<(), CoreFault> {
        if self.pages.is_empty() {
            let mut holder = Vec::new();
            holder.try_reserve_exact(1)?;
            holder.push(Vec::new());
            self.pages = holder.into_boxed_slice();
        }
        let pages = &mut self.pages[0];
        let page_size = |n| if n == 1 { Self::FIRST } else { Self::PAGE };
        if pages
            .last()
            .is_none_or(|last| last.len() == page_size(pages.len()))
        {
            let mut page = Vec::new();
            page.try_reserve_exact(page_size(pages.len() + 1))?;
            pages.try_reserve(1)?;
            pages.push(page);
        }
        Ok(())
    }
    /// Write an entry into the room [`Self::reserve_one`] made.
    fn push(&mut self, entry: T) {
        let page = self.pages[0].last_mut().expect("a reserved page");
        page.push(entry);
    }
    fn pop(&mut self) -> Option<T> {
        let pages = self.pages.first_mut()?;
        if pages.len() > 1 && pages.last().is_some_and(Vec::is_empty) {
            pages.pop();
        }
        pages.last_mut()?.pop()
    }
    /// Drops the entries past `len` and the pages past them. The first page stays when
    /// it empties, so a recurring turn writes into the page the last one used.
    #[inline(never)]
    fn truncate(&mut self, len: usize) {
        let Some(pages) = self.pages.first_mut() else {
            return;
        };
        pages.truncate(1 + len.saturating_sub(Self::FIRST).div_ceil(Self::PAGE));
        let before = Self::before_last(pages.len());
        if let Some(last) = pages.last_mut() {
            last.truncate(len.saturating_sub(before));
        }
    }
}
impl TxnJournal {
    pub(crate) fn begin(&mut self, turn: DedupStamp) {
        self.stamp = TouchStamp { turn, watermark: 0 };
    }
    pub(crate) fn stamp(&self) -> TouchStamp {
        self.stamp
    }
    pub(crate) fn before_cell(
        &mut self,
        id: CellId,
        old: CellState,
        previous: TouchStamp,
    ) -> Result<(), CoreFault> {
        self.reserve_one()?;
        self.cells.try_reserve(1)?;
        self.cells.push(old);
        self.record(Undo::Demand(id, previous));
        Ok(())
    }
    pub(crate) fn reserve_one(&mut self) -> Result<(), CoreFault> {
        Ok(self.records.try_reserve(1)?)
    }
    pub(crate) fn record(&mut self, undo: Undo) {
        self.records.push(undo);
    }
    pub(crate) fn before_heads(&mut self, old: Heads) -> Result<(), CoreFault> {
        if self.head_mark != self.stamp {
            self.reserve_one()?;
            self.record(Undo::Heads(old, self.head_mark));
            self.head_mark = self.stamp;
        }
        Ok(())
    }
    // A caller can inspect a refused turn before replay. Its partially edited
    // order is no longer readable; the retained collection is.
    pub(crate) fn original_keyed(&self) -> Option<&crate::keyed::Collections> {
        self.records.iter().find_map(|undo| match undo {
            Undo::Keyed(original, _) => Some(original),
            _ => None,
        })
    }
    pub(crate) fn before_keyed(
        &mut self,
        old: &crate::keyed::Collections,
    ) -> Result<(), CoreFault> {
        if self.keyed_mark != self.stamp {
            self.reserve_one()?;
            self.record(Undo::Keyed(old.clone(), self.keyed_mark));
            self.keyed_mark = self.stamp;
        }
        Ok(())
    }
    /// The entry a removal takes out of the index of text bindings.
    pub(crate) fn binding_removed(
        &mut self,
        key: u64,
        entry: Vec<CellId>,
    ) -> Result<(), CoreFault> {
        self.reserve_one()?;
        self.record(Undo::Binding(key, entry));
        Ok(())
    }
    fn first(
        marks: &mut Pages<TouchStamp>,
        slot: u32,
        stamp: TouchStamp,
    ) -> Result<Option<&mut TouchStamp>, CoreFault> {
        marks.ensure(slot)?;
        let mark = marks.get_mut(slot).ok_or(CoreFault::OutOfBounds)?;
        Ok((*mark != stamp).then_some(mark))
    }
    pub(crate) fn before_meta(&mut self, slot: u32, old: Meta) -> Result<(), CoreFault> {
        if let Some(mark) = Self::first(&mut self.meta_marks, slot, self.stamp)? {
            self.records.try_reserve(1)?;
            self.records.push(Undo::Meta(slot, old, *mark));
            *mark = self.stamp;
        }
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn drop_layout_records(&mut self) {
        self.records
            .retain(|r| !matches!(r, Undo::Layout(..) | Undo::LayoutPage(_)));
    }
    #[cfg(test)]
    pub(crate) fn drop_style_records(&mut self) {
        self.records.retain(|r| !matches!(r, Undo::Style(..)));
    }
    pub(crate) fn before_body(&mut self, old: crate::style_ir::BodyFont) -> Result<(), CoreFault> {
        self.records.try_reserve(1)?;
        self.records.push(Undo::Body(old));
        Ok(())
    }
    pub(crate) fn before_insets(&mut self, values: [i32; 4]) -> Result<(), CoreFault> {
        self.records.try_reserve(1)?;
        self.records.push(Undo::Insets(values));
        Ok(())
    }
    pub(crate) fn before_layout_env(
        &mut self,
        env: crate::layout_seam::LayoutEnv,
    ) -> Result<(), CoreFault> {
        self.records.try_reserve(1)?;
        self.records.push(Undo::LayoutEnv(Box::new(env)));
        Ok(())
    }
    pub(crate) fn before_font_viewport(&mut self, old: [f32; 2]) -> Result<(), CoreFault> {
        self.records.try_reserve(1)?;
        self.records.push(Undo::FontViewport(old));
        Ok(())
    }
    pub(crate) fn before_inset_reader(
        &mut self,
        id: SlotId,
        before: u8,
        after: u8,
    ) -> Result<(), CoreFault> {
        self.records.try_reserve(1)?;
        self.records.push(Undo::InsetReader(id, before, after));
        Ok(())
    }
    /// Before the box in `slot` is marked as named or unmarked.
    pub(crate) fn before_named(&mut self, slot: u32) -> Result<(), CoreFault> {
        self.records.try_reserve(1)?;
        self.records.push(Undo::Named(slot));
        Ok(())
    }
    pub(crate) fn node_touched(&self, slot: u32) -> bool {
        self.node_marks
            .get(slot)
            .is_some_and(|m| m.turn == self.stamp.turn)
    }
    pub(crate) fn before_layout(
        &mut self,
        id: SlotId,
        rows: &mut PagedColumn<LayoutRow>,
    ) -> Result<(), CoreFault> {
        let slot = id.slot;
        let Some(mark) = Self::first(&mut self.layout_marks, slot, self.stamp)? else {
            return Ok(());
        };
        self.records.try_reserve(2)?;
        self.layout_rows.try_reserve(1)?;
        if rows.rows.get(slot).is_none() {
            rows.rows.ensure(slot)?;
            self.records.push(Undo::LayoutPage(slot));
        }
        // Each list has its room reserved before an element is written into it.
        let stood = match rows.rows.get(slot).and_then(Option::as_ref) {
            Some((generation, row)) => {
                self.layout_preimages.reserve_one()?;
                let preimage = (*generation, row.try_copy()?);
                self.layout_preimages.push(preimage);
                true
            }
            None => false,
        };
        self.layout_rows.extend(Some((id, stood)));
        self.records.push(Undo::Layout(slot, *mark));
        *mark = self.stamp;
        Ok(())
    }
    pub(crate) fn layout_rows_len(&self) -> usize {
        self.layout_rows.len()
    }
    pub(crate) fn layout_row_id(&self, index: usize) -> SlotId {
        self.layout_rows[index].0
    }
    pub(crate) fn records_len(&self) -> usize {
        self.records.len()
    }
    pub(crate) fn pop_record(&mut self) -> Option<Undo> {
        self.records.pop()
    }
    pub(crate) fn before_node(
        &mut self,
        slot: u32,
        nodes: &mut PagedColumn<(Text, crate::scene_delta::Properties)>,
    ) -> Result<bool, CoreFault> {
        let Some(mark) = Self::first(&mut self.node_marks, slot, self.stamp)? else {
            return Ok(false);
        };
        let needs_page = nodes.rows.get(slot).is_none();
        self.records.try_reserve(1 + usize::from(needs_page))?;
        if needs_page {
            nodes.rows.ensure(slot)?;
            self.records.push(Undo::NodePage(slot));
        }
        self.records.push(Undo::Node(
            slot,
            nodes.rows.get(slot).cloned().flatten(),
            *mark,
        ));
        *mark = self.stamp;
        Ok(true)
    }
    pub(crate) fn replay(
        &mut self,
        start: usize,
        session: &mut crate::CoreSession,
    ) -> Result<u64, CoreFault> {
        let mut total = 0;
        loop {
            let (done, count) = self.replay_step(start, session, usize::MAX)?;
            total += count;
            if done {
                return Ok(total);
            }
        }
    }
    pub(crate) fn replay_step(
        &mut self,
        start: usize,
        session: &mut crate::CoreSession,
        limit: usize,
    ) -> Result<(bool, u64), CoreFault> {
        let len = self.records.len();
        if start > len {
            return Err(CoreFault::OutOfBounds);
        }
        let mut replayed = 0usize;
        while self.records.len() > start && replayed < limit {
            let undo = self.records.pop().ok_or(CoreFault::InvalidPlan)?;
            replayed += 1;
            match undo {
                Undo::Ticket(old) => session.door.restore(old)?,
                Undo::Layout(slot, previous) => {
                    let (_, stood) = self.layout_rows.pop().ok_or(CoreFault::InvalidPlan)?;
                    let old = match stood {
                        true => Some(self.layout_preimages.pop().ok_or(CoreFault::InvalidPlan)?),
                        false => None,
                    };
                    session.layout.rollback_row(slot, old)?;
                    *self
                        .layout_marks
                        .get_mut(slot)
                        .ok_or(CoreFault::OutOfBounds)? = previous;
                }
                Undo::LayoutPage(slot) => session.layout.rollback_page(slot)?,
                Undo::Body(old) => session.layout.body = old,
                Undo::Insets(old) => session.layout.restore_insets(old),
                Undo::FontViewport(old) => session.layout.restore_font_viewport(old),
                Undo::LayoutEnv(old) => session.layout.restore_layout_env(*old),
                Undo::InsetReader(id, before, after) => {
                    session.layout.restore_inset_reader(id, before, after)
                }
                Undo::Named(slot) => session.layout.mark_named(slot),
                Undo::Style(at, replaced) => session.layout.rollback_style(at, replaced),
                Undo::Demand(id, previous) => session.demand.restore(
                    id,
                    self.cells.pop().ok_or(CoreFault::InvalidPlan)?,
                    previous,
                )?,
                Undo::Keyed(old, previous) => {
                    session.keyed = old;
                    self.keyed_mark = previous;
                }
                Undo::Binding(key, entry) => session.text_bindings.put(key, entry),
                Undo::Heads(h, previous) => {
                    session.arena.heads = h;
                    self.head_mark = previous;
                }
                Undo::MetaPage(slot) => session.arena.rows.discard_page(slot)?,
                Undo::Meta(slot, old, previous) => {
                    *session
                        .arena
                        .rows
                        .get_mut(slot)
                        .ok_or(CoreFault::OutOfBounds)? = old;
                    *self
                        .meta_marks
                        .get_mut(slot)
                        .ok_or(CoreFault::OutOfBounds)? = previous;
                }
                Undo::NodePage(slot) => session.nodes.rows.discard_page(slot)?,
                Undo::Node(slot, old, previous) => {
                    *session
                        .nodes
                        .rows
                        .get_mut(slot)
                        .ok_or(CoreFault::OutOfBounds)? = old;
                    *self
                        .node_marks
                        .get_mut(slot)
                        .ok_or(CoreFault::OutOfBounds)? = previous;
                }
            }
        }
        #[cfg(debug_assertions)]
        let count = replayed as u64;
        #[cfg(not(debug_assertions))]
        let count = 0;
        Ok((self.records.len() <= start, count))
    }
}
pub(crate) enum Write {
    Create(SlotId, Text),
    Set(SlotId, Text),
    Property(SlotId, crate::scene_delta::PropertyWrite),
    Remove(SlotId),
}
impl crate::CoreSession {
    /// Adjacent properties share one preimage. A checkpoint or a write to
    /// another generation ends the run before it can touch the next node.
    pub(crate) fn prepare_writes(
        &mut self,
        range: core::ops::Range<usize>,
        epoch: u64,
        mut recent: Option<&mut crate::scene_delta::RecentProperties>,
    ) -> Result<(), CoreFault> {
        for run in self.scratch.writes[range]
            .chunk_by(|a, b| matches!((a,b), (Write::Property(x,_),Write::Property(y,_)) if x == y))
        {
            let write = &run[0];
            let id = match write {
                Write::Create(id, _)
                | Write::Set(id, _)
                | Write::Property(id, _)
                | Write::Remove(id) => *id,
            };
            #[cfg(debug_assertions)]
            {
                self.counters.arena_row_visits += 1;
            }
            if !self.arena.contains(id) {
                return Err(CoreFault::StaleSlot);
            }
            if self.scratch.journal.before_node(id.slot, &mut self.nodes)? {
                self.scratch.touched.try_reserve(1)?;
                self.scratch.touched.push(id);
            }
            match write {
                Write::Create(_, text) => {
                    self.nodes.insert(id, (text.clone(), Default::default()))?
                }
                Write::Set(_, text) => {
                    let (slot_text, _) = self.nodes.get_mut(id).ok_or(CoreFault::StaleSlot)?;
                    *slot_text = text.clone();
                }
                Write::Property(..) => {
                    let (_, fields) = self.nodes.get_mut(id).ok_or(CoreFault::StaleSlot)?;
                    let changes = run.iter().map(|w| {
                        let Write::Property(_, field) = w else {
                            unreachable!()
                        };
                        field
                    });
                    self.properties
                        .update_run_in_place(fields, changes, recent.as_deref_mut())?;
                }
                Write::Remove(_) => {
                    self.nodes.remove(id).ok_or(CoreFault::StaleSlot)?;
                    if self.scene.visible(id) {
                        self.arena
                            .quarantine_slot(id, epoch, &mut self.scratch.journal)?;
                    } else {
                        self.arena.recycle(id, &mut self.scratch.journal)?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct TurnScratch {
    pub document: Option<SlotId>,
    pub timers: Vec<CapabilityRecord>,
    pub splices: Vec<crate::scene_delta::SpliceBatch>,
    pub writes: Vec<Write>,
    pub text_memos: Vec<crate::shared::Handle<alloc::string::String>>,
    pub effects: Vec<u64>,
    pub touched: Vec<SlotId>,
    pub journal: TxnJournal,
}
#[derive(Copy, Clone)]
pub(crate) struct Watermark {
    previous_scope: usize,
    document: Option<SlotId>,
    timers: usize,
    splices: usize,
    splice_edits: usize,
    pub writes: usize,
    pub text_memos: usize,
    pub effects: usize,
    pub touched: usize,
    pub records: usize,
    cells: usize,
    pub layout_rows: usize,
    layout_preimages: usize,
}
impl TurnScratch {
    pub fn mark(&mut self) -> Watermark {
        let start = self.journal.records.len();
        let previous_scope = core::mem::replace(&mut self.journal.stamp.watermark, start);
        Watermark {
            previous_scope,
            document: self.document,
            timers: self.timers.len(),
            splices: self.splices.len(),
            splice_edits: self.splices.last().map_or(0, |b| b.edits.len()),
            writes: self.writes.len(),
            text_memos: self.text_memos.len(),
            effects: self.effects.len(),
            touched: self.touched.len(),
            records: self.journal.records.len(),
            cells: self.journal.cells.len(),
            layout_rows: self.journal.layout_rows.len(),
            layout_preimages: self.journal.layout_preimages.len(),
        }
    }
    pub fn reset_step(&mut self, w: Watermark, mut budget: usize) -> bool {
        fn pop_vec<T>(v: &mut Vec<T>, target: usize, budget: &mut usize) {
            while v.len() > target && *budget > 0 {
                v.pop();
                *budget -= 1;
            }
        }
        pop_vec(&mut self.journal.records, w.records, &mut budget);
        pop_vec(&mut self.journal.cells, w.cells, &mut budget);
        pop_vec(&mut self.journal.layout_rows, w.layout_rows, &mut budget);
        while self.journal.layout_preimages.len() > w.layout_preimages && budget > 0 {
            self.journal.layout_preimages.pop();
            budget -= 1;
        }
        pop_vec(&mut self.writes, w.writes, &mut budget);
        pop_vec(&mut self.touched, w.touched, &mut budget);
        pop_vec(&mut self.text_memos, w.text_memos, &mut budget);
        pop_vec(&mut self.effects, w.effects, &mut budget);
        pop_vec(&mut self.timers, w.timers, &mut budget);
        while self.splices.len() > w.splices && budget > 0 {
            if let Some(last) = self.splices.last_mut() {
                let edits = last.edits.len();
                let cut = edits.min(budget);
                last.edits.truncate(edits - cut);
                budget -= cut;
                if !last.edits.is_empty() {
                    break;
                }
            }
            self.splices.pop();
            budget = budget.saturating_sub(1);
        }
        if budget == 0 {
            return false;
        }
        self.reset(w);
        true
    }
    pub fn reset(&mut self, w: Watermark) {
        self.journal.stamp.watermark = w.previous_scope;
        self.document = w.document;
        self.timers.truncate(w.timers);
        self.splices.truncate(w.splices);
        if let Some(last) = self.splices.last_mut() {
            last.edits.truncate(w.splice_edits);
        }
        self.writes.truncate(w.writes);
        self.text_memos.truncate(w.text_memos);
        self.touched.truncate(w.touched);
        self.effects.truncate(w.effects);
        self.journal.records.truncate(w.records);
        self.journal.cells.truncate(w.cells);
        self.journal.layout_rows.truncate(w.layout_rows);
        self.journal.layout_preimages.truncate(w.layout_preimages);
        // An emptied scratch list keeps what an ordinary turn uses, so a recurring turn
        // reuses it. Return the excess from a bulk turn and reserve fallibly on the next.
        self.trim(RETAINED);
    }
    /// Return bulk-turn mark pages and excess scratch capacity once a turn is idle.
    pub(crate) fn release_idle(&mut self) {
        let j = &mut self.journal;
        if j.records.is_empty() {
            j.layout_marks.release_if_bulk();
            j.meta_marks.release_if_bulk();
            j.node_marks.release_if_bulk();
        }
        self.trim(IDLE_RETAINED);
    }
    fn trim(&mut self, limit: usize) {
        let j = &mut self.journal;
        trim_to(&mut j.records, limit);
        trim_to(&mut j.cells, limit);
        trim_to(&mut j.layout_rows, limit);
        trim_to(&mut self.touched, limit);
        trim_to(&mut self.writes, limit);
        trim_to(&mut self.text_memos, limit);
        trim_to(&mut self.effects, limit);
        trim_to(&mut self.splices, limit);
    }
}

/// The bytes of capacity an emptied scratch list keeps: 80 layout preimages.
const RETAINED: usize = 64 * 1024;
/// The bytes of capacity kept per scratch list after a published bulk revision settles.
const IDLE_RETAINED: usize = 8 * 1024;
fn trim_to<T>(v: &mut Vec<T>, limit: usize) {
    let keep = limit / core::mem::size_of::<T>().max(1);
    if v.is_empty() && v.capacity() > keep {
        v.shrink_to(keep);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TurnRecord {
    pub revision: Revision,
    pub completion: Option<CapabilityRecord>,
    pub refusal: Option<RefusalCause>,
}
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub clock_ceiling: u64,
    /// Additional revisions reserved before admission for writes between view queries.
    pub query_writes: u32,
    pub outcome_records: usize,
    pub committed_effects: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            clock_ceiling: u64::MAX,
            query_writes: 0,
            outcome_records: usize::MAX,
            committed_effects: usize::MAX,
        }
    }
}

#[derive(Default)]
pub struct PreAdmissionReserve {
    reserved_end: Revision,
    revision: Revision,
    stamp: DedupStamp,
    records: Vec<TurnRecord>,
    completed: usize,
}
impl PreAdmissionReserve {
    #[cfg(test)]
    pub(crate) fn rewind_revision(&mut self, old: Revision) {
        self.revision = old;
    }

    pub fn clocks(&self) -> (Revision, DedupStamp) {
        (self.revision, self.stamp)
    }
    pub fn records(&self) -> &[TurnRecord] {
        &self.records[..self.completed]
    }
    /// Forget the first `n` completed records but the one at `keep`, which takes the front,
    /// and give back the room they held; returns how many were forgotten.
    pub(crate) fn forget(&mut self, n: usize, keep: Option<usize>) -> usize {
        let n = n.min(self.completed);
        let forgotten = match keep.filter(|&k| k < n) {
            Some(k) => {
                self.records.swap(k, n - 1);
                n - 1
            }
            None => n,
        };
        self.records.drain(..forgotten);
        self.completed -= forgotten;
        const KEPT: usize = 4;
        if self.records.capacity() > KEPT.max(self.records.len()) * 4 {
            self.records.shrink_to(KEPT);
        }
        forgotten
    }
    pub(crate) fn reserve(&mut self, limits: Limits) -> Result<DedupStamp, CoreVerdict> {
        let exhausted = CoreVerdict::ResourceExhausted;
        let revision = self
            .revision
            .0
            .checked_add(3 + u64::from(limits.query_writes))
            .filter(|r| *r <= limits.clock_ceiling)
            .ok_or(exhausted)?;
        let stamp = self
            .stamp
            .0
            .checked_add(1)
            .filter(|s| *s <= limits.clock_ceiling)
            .ok_or(exhausted)?;
        if self.records.len() >= limits.outcome_records {
            return Err(exhausted);
        }
        self.records.try_reserve(1).map_err(|_| exhausted)?;
        self.reserved_end = Revision(revision);
        self.revision.0 += 3;
        self.stamp = DedupStamp(stamp);
        self.records.push(TurnRecord {
            revision: self.revision,
            completion: None,
            refusal: None,
        });
        Ok(self.stamp)
    }
    pub(crate) fn next_revision(&self, previous: Revision) -> Result<Revision, CoreFault> {
        previous
            .0
            .checked_add(1)
            .filter(|&r| r <= self.reserved_end.0)
            .map(Revision)
            .ok_or(CoreFault::ResourceExhausted)
    }
    pub(crate) fn issue_query_revision(&mut self) -> Result<(), CoreFault> {
        self.revision = self.next_revision(self.revision)?;
        Ok(())
    }
    pub(crate) fn finish(
        &mut self,
        completion: Option<CapabilityRecord>,
        refusal: Option<RefusalCause>,
        finalize_ticket: impl FnOnce() -> Result<(), CoreVerdict>,
    ) -> Result<(), CoreVerdict> {
        let record = self
            .records
            .get_mut(self.completed)
            .ok_or(CoreVerdict::ResourceExhausted)?;
        finalize_ticket()?;
        *record = TurnRecord {
            revision: self.revision,
            completion,
            refusal,
        };
        self.completed += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A turn that journals 65 layout preimages leaves the capacity for the next such
    /// turn, which then grows nothing; a bulk turn's capacity is given back to 64 KiB.
    #[test]
    fn an_emptied_scratch_list_keeps_a_recurring_turns_capacity() {
        let mut rows: Vec<[u8; 816]> = Vec::new();
        for _ in 0..2 {
            let before = rows.capacity();
            rows.extend((0..65).map(|_| [0; 816]));
            rows.clear();
            trim_to(&mut rows, RETAINED);
            assert!(rows.capacity() >= 65, "kept {}", rows.capacity());
            if before > 0 {
                assert_eq!(rows.capacity(), before, "the second turn grows nothing");
            }
        }
        rows.extend((0..10_000).map(|_| [0; 816]));
        rows.clear();
        trim_to(&mut rows, RETAINED);
        assert!(
            rows.capacity() * 816 <= RETAINED,
            "kept {}",
            rows.capacity()
        );
    }
    #[test]
    fn publication_keeps_rows_stable_and_reuses_its_small_pages_after_rollback() {
        type Rows = Paged<[u64; 64]>;
        let mut rows = Rows::default();
        let fill = |rows: &mut Rows, n| {
            for i in rows.len()..n {
                rows.reserve_one().unwrap();
                rows.push([i as u64; 64]);
            }
        };
        assert_eq!(core::mem::size_of::<Rows>(), 16);
        fill(&mut rows, 1);
        let first = rows.pages()[0].as_ptr();
        assert_eq!(rows.pages()[0].capacity(), 4);
        fill(&mut rows, 1024);
        assert_eq!((rows.len(), rows.pages().len()), (1024, 65));
        assert_eq!(first, rows.pages()[0].as_ptr());
        for _ in 0..10 {
            rows.pop().unwrap();
        }
        assert_eq!(rows.len(), 1014);
        rows.truncate(23);
        assert_eq!((rows.len(), rows.pages().len()), (23, 3));
        // A page reserved and not written leaves the length and the next pop as they were.
        for _ in 0..3 {
            assert_eq!(rows.pop().unwrap()[0], rows.len() as u64);
        }
        rows.reserve_one().unwrap();
        assert_eq!(rows.len(), 20);
        let last: Vec<_> = (0..3).map(|_| rows.pop().unwrap()[0]).collect();
        assert_eq!(last, [19, 18, 17]);
        rows.truncate(0);
        assert_eq!((rows.len(), rows.pages().len()), (0, 1));
        assert!(rows.pop().is_none());
        fill(&mut rows, 16);
        assert_eq!(first, rows.pages()[0].as_ptr());
    }
    #[test]
    fn failed_first_touch_and_replay_can_record_again_in_the_same_turn() {
        let mut s = crate::CoreSession::new(1);
        let id = s.turn(|t| t.create_text("original")).unwrap();
        let intermediate = (s.text("intermediate").unwrap(), Default::default());
        let new = (s.text("new").unwrap(), Default::default());
        let mut j = core::mem::take(&mut s.scratch.journal);
        j.begin(DedupStamp(99));
        let other = SlotId {
            slot: 100,
            generation: 0,
        };
        s.nodes.rows.refuse_page = true;
        assert_eq!(
            j.before_node(other.slot, &mut s.nodes),
            Err(CoreFault::AllocationRefused)
        );
        j.before_heads(s.arena.heads).unwrap();
        assert!(j.before_node(id.slot, &mut s.nodes).unwrap());
        s.nodes.insert(id, intermediate.clone()).unwrap();
        s.scratch.journal = j;
        let watermark = s.scratch.mark();
        let start = watermark.records;
        let mut j = core::mem::take(&mut s.scratch.journal);
        for _ in 0..2 {
            assert!(j.before_node(other.slot, &mut s.nodes).unwrap());
            s.nodes.insert(other, new.clone()).unwrap();
            assert!(j.before_node(id.slot, &mut s.nodes).unwrap());
            s.nodes.insert(id, new.clone()).unwrap();
            j.replay(start, &mut s).unwrap();
            assert_eq!(s.nodes.get(id).unwrap(), &intermediate);
            assert!(s.nodes.rows.get(other.slot).is_none());
            assert_eq!(j.records.len(), start);
        }
        s.scratch.journal = j;
        s.scratch.reset(watermark);
        let mut j = core::mem::take(&mut s.scratch.journal);
        assert!(!j.before_node(id.slot, &mut s.nodes).unwrap());
        j.replay(0, &mut s).unwrap();
        assert_eq!(s.nodes.get(id).unwrap().0.try_string().unwrap(), "original");
    }

    #[test]
    fn missing_preimages_and_missing_reserved_record_return_faults() {
        let mut s = crate::CoreSession::new(1);
        let mut j = TxnJournal::default();
        assert_eq!(j.replay(1, &mut s), Err(CoreFault::OutOfBounds));
        j.record(Undo::Layout(0, TouchStamp::default()));
        assert_eq!(j.replay(0, &mut s), Err(CoreFault::InvalidPlan));
        j.record(Undo::MetaPage(0));
        assert_eq!(j.replay(0, &mut s), Err(CoreFault::OutOfBounds));
        assert_eq!(
            s.protocol.finish(None, None, || panic!("no reservation")),
            Err(CoreVerdict::ResourceExhausted)
        );
    }

    /// Forgetting settled records keeps the refusal it is told to keep, at the front, and
    /// gives back the room a backlog grew.
    #[test]
    fn forgetting_records_keeps_the_last_refusal() {
        let mut protocol = PreAdmissionReserve::default();
        let refusal = Some(RefusalCause::Fault(CoreFault::DivByZero));
        for n in 0..1_000 {
            protocol.reserve(Limits::default()).unwrap();
            let cause = if n == 500 { refusal } else { None };
            protocol.finish(None, cause, || Ok(())).unwrap();
        }
        assert_eq!(protocol.forget(1_000, Some(500)), 999);
        assert_eq!(protocol.records().len(), 1);
        assert_eq!(protocol.records()[0].refusal, refusal);
        assert!(protocol.records.capacity() <= 4);
        assert_eq!(protocol.forget(1, None), 1);
        assert!(protocol.records().is_empty());
    }

    #[test]
    fn phase_revisions_must_fit_both_the_clock_and_the_reservation() {
        let mut protocol = PreAdmissionReserve::default();
        protocol.reserve(Limits::default()).unwrap();
        assert_eq!(
            protocol.next_revision(Revision(3)),
            Err(CoreFault::ResourceExhausted)
        );
        protocol.reserved_end = Revision(u64::MAX);
        assert_eq!(
            protocol.next_revision(Revision(u64::MAX)),
            Err(CoreFault::ResourceExhausted)
        );
    }

    #[test]
    fn refusal_finishes_in_the_reserved_record_and_clocks_never_wrap() {
        let mut protocol = PreAdmissionReserve::default();
        protocol.reserve(Limits::default()).unwrap();
        let address = protocol.records.as_ptr();
        let capacity = protocol.records.capacity();
        assert_eq!(protocol.records.len(), 1);
        assert!(protocol.records().is_empty());
        protocol
            .finish(
                None,
                Some(RefusalCause::Fault(CoreFault::DivByZero)),
                || Ok(()),
            )
            .unwrap();
        assert_eq!(protocol.records().as_ptr(), address);
        assert_eq!(protocol.records.capacity(), capacity);
        assert_eq!(protocol.records().len(), 1);
        for (revision, stamp) in [(u64::MAX - 2, 0), (0, u64::MAX)] {
            protocol.revision = Revision(revision);
            protocol.stamp = DedupStamp(stamp);
            assert_eq!(
                protocol.reserve(Limits::default()),
                Err(CoreVerdict::ResourceExhausted)
            );
            assert_eq!(protocol.clocks(), (Revision(revision), DedupStamp(stamp)));
            assert_eq!(protocol.records.len(), 1);
        }
    }
}
