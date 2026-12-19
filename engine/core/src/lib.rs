//! Hostless engine. One session owns its issuing authority, writer and scene.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

pub mod codec;
pub mod demand;
mod directory;
pub use directory::Directory;
pub mod document;
pub mod door;
pub mod journal;
pub mod keyed;
pub mod layout_seam;
pub mod order_tree;
pub mod ordered;
pub use ordered::Ordered;
pub mod scene_delta;
mod scene_delta_host;
pub use scene_delta_host::HostPublication;
pub mod scene_names;
mod sha256;
pub use sha256::sha256;
mod shared;
pub mod slot;
pub mod splices;
pub mod stepped;
pub mod style_ir;
pub mod sub_arena;
pub mod table_work;
pub mod vm;
pub mod window;
pub mod window2d;

use alloc::{collections::TryReserveError, string::String, vec::Vec};
use door::{CapabilityRecord, Completion, CompletionDoor, DoorVerdict};
use journal::{
    DedupStamp, Limits, PreAdmissionReserve, Revision, TurnRecord, TurnScratch, Watermark, Write,
};
use scene_delta::{
    owned_text, CoreCounters, Pending, PublishedRevision, ReaderProjection, Scene, Text, TextNode,
};
use shared::Pool;
pub use slot::SlotId;
use slot::{PagedColumn, SlotAllocator};
use vm::{MiniPlan, OpcodeTable, PlanLoader, VmBudget};

/// Mounted and staged navigation-split sites inspected pre-flush (`LLP 1212.003` D1).
#[derive(Default, Debug, Clone)]
pub struct SplitSites {
    /// `(slot, visit_id)` for every mounted or staged node with a numeric `NavigationKey`.
    pub keyed: Vec<(SlotId, u64)>,
    pub presentations: alloc::collections::BTreeMap<SlotId, Text>,
    /// Every mounted or staged node carrying `navigationSplit="placeholder"`.
    pub placeholders: Vec<SlotId>,
    /// Every mounted or staged node carrying `NavigationBack`.
    pub outlets: Vec<SlotId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreFault {
    DivByZero,
    CycleDetected,
    InvalidPhase,
    StepBudgetExceeded,
    DepthBudgetExceeded,
    InvalidOpcode,
    UnsupportedOpcode,
    TypeMismatch,
    StackUnderflow,
    OutOfBounds,
    AllocationRefused,
    ResourceExhausted,
    InvalidPlan,
    MalformedRecord,
    MalformedStyle,
    IntegerOverflow,
    StaleSlot,
    StaleBase,
    BudgetExceeded,
    StaleScope,
    /// A solver refused the layout, by the key the author reads.
    LayoutRefused(layout_seam::LayoutRefusalKey),
}
impl From<TryReserveError> for CoreFault {
    fn from(_: TryReserveError) -> Self {
        Self::AllocationRefused
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefusalCause {
    Fault(CoreFault),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreVerdict {
    Door(DoorVerdict),
    ResourceExhausted,
    Refused(RefusalCause),
    InvalidPlan(CoreFault),
}

const REMOVED_TEXT: usize = usize::MAX;

pub struct CoreSession {
    keyed: keyed::Collections,
    layout: layout_seam::LayoutSeam,
    layout_links: layout_seam::LayoutLinks,
    demand: demand::DemandGraph,
    evaluation: demand::DemandTurn,
    door: CompletionDoor,
    arena: SlotAllocator,
    nodes: PagedColumn<(Text, scene_delta::Properties)>,
    properties: scene_delta::PropertyStorage,
    texts: Pool<String>,
    scene: Scene,
    scratch: TurnScratch,
    /// An offset in scratch.writes, or REMOVED_TEXT for an unmounted slot.
    staged_text: PagedColumn<usize>,
    protocol: PreAdmissionReserve,
    /// Number of outcomes through the last refusal, or zero.
    refusal_end: usize,
    settled_records: usize,
    effects: Vec<u64>,
    timers: Vec<CapabilityRecord>,
    limits: Limits,
    table: table_work::TableWork,
    /// The text bindings defined on each node, by the node's bits (`1190/binding-lifetime`).
    text_bindings: directory::Directory<Vec<demand::CellId>>,
    #[cfg(debug_assertions)]
    counters: CoreCounters,
    #[cfg(test)]
    pub(crate) seeds: Seeds,
}
/// Defects the crate's unit tests seed, each undoing one repair a turn law guards
/// (LLP 1190 C5.1). Aligned as the session is, so a release size subtracts it exactly.
#[cfg(test)]
#[derive(Default)]
#[repr(align(8))]
pub(crate) struct Seeds {
    text_write_probes: core::cell::Cell<usize>,
    scan_text_writes: bool,
    /// A removal keeps the text bindings that write its node.
    pub keep_bindings: bool,
    /// Every committed turn advances the head.
    pub advance_quiet: bool,
    /// A turn that stages a splice advances the head, whether or not an order changed.
    pub splices_change: bool,
    /// A node's record leaves out its border paint.
    pub paint_blind: bool,
    /// A keyed region mounts on any live slot.
    pub any_mount: bool,
    /// The next reservation in the index of text bindings is refused.
    pub refuse_binding_index: bool,
    /// A binding is defined before the index's reservation that can refuse it.
    pub define_first: bool,
    /// A binding can be defined on a node that is gone.
    pub bind_dead: bool,
    /// A removal leaves its node's entry in the index of text bindings.
    pub keep_index: bool,
    /// A retain reads only whether the node is live, not whether its removal is staged.
    pub retain_staged: bool,
    /// A binding takes no holder past its first.
    pub retain_once: bool,
    /// A removal ends only the first binding that writes its node.
    pub release_first: bool,
    /// A node's record leaves out its scroll bounds.
    pub clip_blind: bool,
    /// What a take does wrong: one field, so the seeds keep the session's size.
    pub take: TakeSeed,
}
/// A seeded take.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TakeSeed {
    #[default]
    Sound,
    /// It returns no revision.
    Dropped,
    /// Its revision's bytes leave out each border.
    Unwritten,
}
impl CoreSession {
    /// The host supplies a distinct issuing id for each new session, including after restart.
    pub fn new(session_id: u64) -> Self {
        layout_seam::SessionInputs::from(session_id).session()
    }
    fn with_borders(session_id: u64, borders: Option<layout_seam::BorderReader>) -> Self {
        Self {
            keyed: keyed::Collections::new(session_id),
            layout: layout_seam::LayoutSeam::default(),
            layout_links: layout_seam::LayoutLinks::with_borders(borders),
            demand: demand::DemandGraph::default(),
            evaluation: demand::DemandTurn::default(),
            door: CompletionDoor::new(session_id),
            arena: SlotAllocator::default(),
            nodes: PagedColumn::default(),
            properties: Default::default(),
            texts: Pool::default(),
            scene: Scene::default(),
            scratch: TurnScratch::default(),
            staged_text: PagedColumn::default(),
            protocol: PreAdmissionReserve::default(),
            refusal_end: 0,
            settled_records: 0,
            effects: Vec::new(),
            timers: Vec::new(),
            limits: Limits::default(),
            table: Default::default(),
            text_bindings: Default::default(),
            #[cfg(debug_assertions)]
            counters: CoreCounters::default(),
            #[cfg(test)]
            seeds: Seeds::default(),
        }
    }
    /// The session's table-work counters (development builds count; release keeps none).
    pub fn table_work(&self) -> &table_work::TableWork {
        &self.table
    }
    pub fn door(&mut self) -> &mut CompletionDoor {
        &mut self.door
    }
    pub fn limits(&mut self) -> &mut Limits {
        &mut self.limits
    }
    pub fn clocks(&self) -> (Revision, DedupStamp) {
        self.protocol.clocks()
    }
    pub fn outcomes(&self) -> &[TurnRecord] {
        self.protocol.records()
    }
    pub fn status(&self) -> Option<TurnRecord> {
        self.outcomes()
            .get(self.refusal_end.checked_sub(1)?)
            .copied()
    }
    /// Forget the outcome of every settled transaction but the last refusal's, which
    /// [`status`](Self::status) reports; the unsettled ones stay pending.
    pub fn forget_settled_outcomes(&mut self) {
        let settled = self.settled_records;
        let forgotten = self
            .protocol
            .forget(settled, self.refusal_end.checked_sub(1));
        self.settled_records -= forgotten;
        if self.refusal_end > 0 {
            self.refusal_end = if self.refusal_end <= settled {
                1
            } else {
                self.refusal_end - forgotten
            };
        }
    }
    pub fn pending_status_marker(&self) -> bool {
        self.outcomes().len() != self.settled_records
    }
    pub fn take_scheduled_timers(&mut self) -> Vec<CapabilityRecord> {
        core::mem::take(&mut self.timers)
    }
    pub fn effects(&self) -> &[u64] {
        &self.effects
    }
    pub fn drain_effects(&mut self) -> Vec<u64> {
        core::mem::take(&mut self.effects)
    }
    /// The slot allocator's heads and each allocated slot's generation and membership, as
    /// text: what a refused turn restores. Development builds only.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn slot_image(&self) -> alloc::string::String {
        use core::fmt::Write;
        let mut out = alloc::format!("heads {:?}\n", self.arena.heads);
        for (slot, meta) in self.arena.rows.rows() {
            writeln!(out, "slot {slot} {meta:?}").unwrap();
        }
        out
    }
    pub fn reader(&self) -> ReaderProjection {
        self.scene.reader.clone()
    }
    /// The border paint and scroll bounds the reader's record of a node carries, where it
    /// has either.
    pub fn reader_extended(&self, id: SlotId) -> Option<layout_seam::Extended> {
        self.scene.reader.extended(id)
    }
    pub fn counters(&self) -> CoreCounters {
        #[cfg(debug_assertions)]
        {
            self.scene.counters(self.counters)
        }
        #[cfg(not(debug_assertions))]
        {
            Default::default()
        }
    }
    pub fn take_revision(&mut self) -> Option<PublishedRevision> {
        #[cfg(test)]
        if self.seeds.take == TakeSeed::Dropped {
            return None;
        }
        let revision = self.scene.take(
            #[cfg(debug_assertions)]
            &mut self.counters,
        );
        #[cfg(test)]
        let revision = revision.map(|mut r| {
            r.delta.unwritten_border = self.seeds.take == TakeSeed::Unwritten;
            r
        });
        revision
    }
    pub fn acknowledge(&mut self, epoch: u64) -> Result<(), CoreFault> {
        #[cfg(debug_assertions)]
        let before = self.scene.reader.reclaims();
        self.scene.ack(epoch)?;
        #[cfg(debug_assertions)]
        self.table
            .count(|c| c.acknowledgement_visits += self.scene.reader.reclaims() - before);
        self.arena.advance_ack(epoch);
        Ok(())
    }
    pub fn boot_plan(&mut self, bytes: &[u8]) -> Result<(), CoreVerdict> {
        let table = vm::text_opcode_table();
        let plan = PlanLoader::load(bytes, &table).map_err(CoreVerdict::InvalidPlan)?;
        self.turn(|turn| turn.execute(&plan, &table, VmBudget::default()))
    }
    /// Publish the mounted text-presence index in the same order as the layout sites.
    pub fn boot_named(
        &mut self,
        bytes: &[u8],
        mut shows: impl FnMut(usize) -> bool,
    ) -> Result<scene_names::Names, CoreVerdict> {
        let table = vm::text_opcode_table();
        let plan = PlanLoader::load(bytes, &table).map_err(CoreVerdict::InvalidPlan)?;
        let mut names = scene_names::Names::default();
        self.turn(|t| {
            t.execute_mounted(&plan, &table, VmBudget::default(), |_, i, id| {
                names.show(id, shows(i))
            })
        })?;
        Ok(names)
    }
    /// Replace the mounted plan atomically. Only a successful replacement retires UI continuations.
    pub fn reload_plan(&mut self, bytes: &[u8]) -> Result<(), CoreVerdict> {
        let table = vm::text_opcode_table();
        let plan = PlanLoader::load(bytes, &table).map_err(CoreVerdict::InvalidPlan)?;
        let generation = self
            .door
            .next_ui_generation()
            .ok_or(CoreVerdict::ResourceExhausted)?;
        let previous = self.reader();
        self.turn(|t| {
            for index in 0..previous.len() {
                let node = previous.node_at(index).ok_or(CoreFault::StaleSlot)?;
                let id = node.id;
                // Removing a window also stages removal of every mounted member.
                if t.session.keyed.window_owners.get(id.bits()).is_none()
                    && (node.layout.is_none() || t.session.layout.output(id).is_some())
                {
                    t.remove(id)?;
                }
            }
            t.execute(&plan, &table, VmBudget::default())
        })?;
        self.door.install_ui_generation(generation);
        Ok(())
    }
    pub fn deliver<T>(
        &mut self,
        cap: CapabilityRecord,
        reply: Completion,
        action: impl FnOnce(&mut Turn<'_>) -> Result<T, CoreFault>,
    ) -> Result<T, CoreVerdict> {
        self.door.validate(cap, reply).map_err(CoreVerdict::Door)?;
        self.run(Some(cap), action)
    }
    pub fn turn<T>(
        &mut self,
        action: impl FnOnce(&mut Turn<'_>) -> Result<T, CoreFault>,
    ) -> Result<T, CoreVerdict> {
        self.run(None, action)
    }
    fn run<T>(
        &mut self,
        cap: Option<CapabilityRecord>,
        action: impl FnOnce(&mut Turn<'_>) -> Result<T, CoreFault>,
    ) -> Result<T, CoreVerdict> {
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
        let result = self.run_open(cap, action, stamp, epoch);
        self.door.writer = false;
        result
    }
    fn run_open<T>(
        &mut self,
        cap: Option<CapabilityRecord>,
        action: impl FnOnce(&mut Turn<'_>) -> Result<T, CoreFault>,
        stamp: DedupStamp,
        epoch: u64,
    ) -> Result<T, CoreVerdict> {
        self.layout_links.poll_retired();
        self.scratch.journal.begin(stamp);
        let mark = self.scratch.mark();
        self.layout.begin(&mut self.layout_links.driver);
        let mut turn = Turn {
            session: self,
            baked: None,
            fault: None,
            style_run: None,
        };
        let result = action(&mut turn);
        let result = turn.fault.map_or(result, Err);
        let mut reader = self.scene.reader.clone();
        let mut pending = self.scene.pending.clone();
        let mut changed = false;
        let prepared = result.and_then(|value| {
            self.settle_demand()?;
            self.flush_layout()?;
            changed = self.prepare(mark, epoch, &mut reader, &mut pending)?;
            self.finish(cap, None).map_err(|error| match error {
                CoreVerdict::Door(_) => CoreFault::StaleScope,
                _ => CoreFault::ResourceExhausted,
            })?;
            Ok(value)
        });
        match prepared {
            Ok(value) => {
                self.layout.commit(&mut self.layout_links.driver);
                self.commit_demand();
                // A turn that leaves every node and child order as it was keeps its head and
                // its delta, so a base a host holds stays valid (`1190/quiet-head`).
                #[cfg(test)]
                let changed = changed || self.seeds.advance_quiet;
                if changed {
                    reader.epoch = epoch;
                    #[cfg(debug_assertions)]
                    let before = reader.reclaims();
                    self.scene.reader = reader;
                    self.scene.pending = pending;
                    #[cfg(debug_assertions)]
                    self.table
                        .count(|c| c.commit_reclaims += self.scene.reader.reclaims() - before);
                }
                self.effects
                    .extend_from_slice(&self.scratch.effects[mark.effects..]);
                self.timers.append(&mut self.scratch.timers);
                self.evaluation = demand::DemandTurn::default();
                self.reset_writes(mark);
                self.settled_records = self.outcomes().len();
                Ok(value)
            }
            Err(fault) => {
                let mut journal = core::mem::take(&mut self.scratch.journal);
                let replayed = journal.replay(mark.records, self);
                self.scratch.journal = journal;
                self.layout.rollback(&mut self.layout_links.driver);
                let fault = match replayed {
                    Ok(_n) => {
                        #[cfg(debug_assertions)]
                        {
                            self.counters.journal_replays += _n;
                        }
                        fault
                    }
                    Err(invalid) => invalid,
                };
                drop((reader, pending));
                self.evaluation = demand::DemandTurn::default();
                self.reset_writes(mark);
                let cause = RefusalCause::Fault(fault);
                self.finish(cap, Some(cause))?;
                Err(CoreVerdict::Refused(cause))
            }
        }
    }
    /// Step 2 writes the already reserved log entry and fixed-size cells.
    fn finish(
        &mut self,
        cap: Option<CapabilityRecord>,
        cause: Option<RefusalCause>,
    ) -> Result<(), CoreVerdict> {
        self.protocol.finish(cap, cause, || {
            if let Some(cap) = cap {
                self.door.finish(cap, cause).map_err(CoreVerdict::Door)?;
            }
            Ok(())
        })?;
        if cause.is_some() {
            self.refusal_end = self.outcomes().len();
        }
        Ok(())
    }
    /// Stage the turn's writes and splices into the next reader and delta, and say whether
    /// they change it.
    fn prepare(
        &mut self,
        mark: Watermark,
        epoch: u64,
        reader: &mut ReaderProjection,
        pending: &mut Pending,
    ) -> Result<bool, CoreFault> {
        for batch in &self.scratch.splices {
            if batch.base != self.scene.splice_base() {
                return Err(CoreFault::StaleBase);
            }
            pending.splice(
                batch,
                reader,
                epoch,
                #[cfg(debug_assertions)]
                &mut self.counters,
            )?;
        }
        let mut changed = false;
        for write in &self.scratch.writes[mark.writes..] {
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
                    let (_, fields) = self.nodes.get(id).ok_or(CoreFault::StaleSlot)?;
                    self.nodes.insert(id, (text.clone(), fields.clone()))?;
                }
                Write::Property(_, write) => {
                    let (text, fields) = self.nodes.get(id).ok_or(CoreFault::StaleSlot)?;
                    let next = self.properties.update(fields, write)?;
                    self.nodes.insert(id, (text.clone(), next))?;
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
        let geometry = self
            .scratch
            .journal
            .layout_touched(mark)
            .filter(|id| !self.scratch.journal.node_touched(id.slot));
        for &id in self.scratch.touched[mark.touched..].iter().chain(geometry) {
            #[cfg(debug_assertions)]
            {
                self.counters.settlement_row_visits += 1;
            }
            let layout = self.layout.output(id);
            let extended = layout.and(self.layout.extended_with(id, self.layout_links.borders));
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
            let new = self.nodes.get(id).map(|(text, properties)| TextNode {
                properties: properties.clone(),
                mount_generation: self.arena.mount(id),
                number: self.arena.number(id),
                id,
                text: text.clone(),
                layout,
            });
            let extended = new.as_ref().and(extended);
            if new == self.scene.reader.get(id) && extended == self.scene.reader.extended(id) {
                continue;
            }
            changed = true;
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
        }
        // Every splice has already been validated and staged. Comparing
        // orders again matters only if no node advanced the head.
        if !changed {
            changed = self.orders_changed(epoch)?;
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
}

/// Staged write of a live-time property or node removal within an open turn.
#[derive(Clone, Copy, Debug)]
pub enum TimeWrite<'a> {
    Tag(Option<&'a str>),
    Datetime(Option<f64>),
    Start(Option<f64>),
    End(Option<f64>),
    Format(Option<&'a str>),
    Removed,
}

/// Action reads observe the committed reader for the entire callback.
pub struct Turn<'a> {
    session: &'a mut CoreSession,
    baked: Option<&'a dyn style_ir::literal::Baked>,
    fault: Option<CoreFault>,
    style_run: Option<(SlotId, layout_seam::InlineChanges, u8)>,
}
impl Turn<'_> {
    /// Use the mounting plan's parsed constants while publishing this turn's fields.
    pub fn with_baked_styles<T>(
        &mut self,
        baked: Option<&dyn style_ir::literal::Baked>,
        publish: impl FnOnce(&mut Turn<'_>) -> Result<T, CoreFault>,
    ) -> Result<T, CoreFault> {
        if baked.is_none() {
            return publish(self);
        }
        let mut scoped = Turn {
            session: self.session,
            baked,
            fault: self.fault,
            style_run: self.style_run,
        };
        let result = publish(&mut scoped);
        self.fault = scoped.fault;
        self.style_run = scoped.style_run;
        result
    }
    /// The plan's typed declaration, including the current host's metric column.
    pub fn baked_style(
        &self,
        declaration: Option<u32>,
        property: style_ir::StylePropId,
        written: bool,
        value: style_ir::literal::Literal<'_>,
    ) -> Option<style_ir::StyleValue> {
        self.baked?.get(declaration, property, written, value)
    }
    pub fn table_work(&self) -> &table_work::TableWork {
        &self.session.table
    }
    pub fn read(&self, id: SlotId) -> Option<TextNode> {
        self.session.scene.reader.get(id)
    }
    pub(crate) fn is_slot_published(&self, id: SlotId) -> bool {
        self.session.scene.visible(id)
    }
    pub fn pending_status(&self) -> Option<TurnRecord> {
        self.pending_statuses().last().copied()
    }
    /// All status changes since the last successful settlement, in admission order.
    pub fn pending_statuses(&self) -> &[TurnRecord] {
        &self.session.outcomes()[self.session.settled_records..]
    }
    fn stage<T>(
        &mut self,
        f: impl FnOnce(&mut CoreSession) -> Result<T, CoreFault>,
    ) -> Result<T, CoreFault> {
        self.guarded(|s| {
            if s.evaluation.phase != demand::TurnPhase::ActionSnapshot
                && s.scratch.document.is_none()
            {
                return Err(CoreFault::InvalidPhase);
            }
            f(s)
        })
    }
    fn guarded<T>(
        &mut self,
        f: impl FnOnce(&mut CoreSession) -> Result<T, CoreFault>,
    ) -> Result<T, CoreFault> {
        if let Some(fault) = self.fault {
            return Err(fault);
        }
        let result = f(self.session);
        if let Err(fault) = result {
            self.fault = Some(fault);
        }
        result
    }
    pub fn create_text(&mut self, text: &str) -> Result<SlotId, CoreFault> {
        self.stage(|s| {
            let text = s.text(text)?;
            let id = s.arena.allocate(&mut s.scratch.journal)?;
            s.stage(Write::Create(id, text))?;
            Ok(id)
        })
    }
    pub fn set_text(&mut self, id: SlotId, text: &str) -> Result<(), CoreFault> {
        self.stage(|s| {
            if s.current_text(id).is_some_and(|current| current == &text) {
                return Ok(());
            }
            let text = s.text(text)?;
            s.stage(Write::Set(id, text))
        })
    }
    pub fn set_string_property(
        &mut self,
        id: SlotId,
        kind: scene_delta::StringProperty,
        value: &str,
    ) -> Result<(), CoreFault> {
        if kind == scene_delta::StringProperty::SemanticTag {
            self.field_multiline(id, value == "textarea")?;
        } else if kind == scene_delta::StringProperty::Href {
            self.pressable_link(id, true)?;
        }
        self.stage(|s| {
            let text = s.text(value)?;
            s.stage(Write::Property(
                id,
                scene_delta::PropertyWrite::String(kind, Some(text)),
            ))
        })
    }
    pub fn clear_string_property(
        &mut self,
        id: SlotId,
        kind: scene_delta::StringProperty,
    ) -> Result<(), CoreFault> {
        if kind == scene_delta::StringProperty::SemanticTag {
            self.field_multiline(id, false)?;
        } else if kind == scene_delta::StringProperty::Href {
            self.pressable_link(id, false)?;
        }
        self.stage(|s| {
            s.stage(Write::Property(
                id,
                scene_delta::PropertyWrite::String(kind, None),
            ))
        })
    }
    pub fn set_style_choice(
        &mut self,
        id: SlotId,
        field: u16,
        choice: u32,
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            s.stage(Write::Property(
                id,
                scene_delta::PropertyWrite::Choice(field, choice),
            ))
        })
    }
    pub fn clear_style_choice(&mut self, id: SlotId, field: u16) -> Result<(), CoreFault> {
        self.stage(|s| {
            s.stage(Write::Property(
                id,
                scene_delta::PropertyWrite::ClearChoice(field),
            ))
        })
    }
    pub fn set_style_choice_pair(
        &mut self,
        id: SlotId,
        field: u16,
        pair: [u32; 2],
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            s.stage(Write::Property(
                id,
                scene_delta::PropertyWrite::ChoicePair(field, pair),
            ))
        })
    }
    pub fn clear_style_choice_pair(&mut self, id: SlotId, field: u16) -> Result<(), CoreFault> {
        self.stage(|s| {
            s.stage(Write::Property(
                id,
                scene_delta::PropertyWrite::ClearChoicePair(field),
            ))
        })
    }
    /// The journal line of each carried column this turn's writes cleared because its
    /// value was of another kind, in the order written and in the words of the link that
    /// wrote it: a column of the plan's own nodes, of a repeated row or of a region's
    /// arm alike. Reached through the columns' link.
    pub fn unset_lines(&self, lines: &mut alloc::vec::Vec<alloc::string::String>) {
        for write in &self.session.scratch.writes {
            if let Write::Property(_, scene_delta::PropertyWrite::Section(staged)) = write {
                lines.extend(staged.refused());
            }
        }
    }
    /// The last bar write wins, including a reset to the default appearance.
    pub fn staged_transparent_bar(&self, slot: SlotId) -> Option<bool> {
        use scene_delta::{Properties, PropertyWrite, StringProperty};
        self.session
            .scratch
            .writes
            .iter()
            .rev()
            .find_map(|write| match write {
                Write::Property(
                    id,
                    PropertyWrite::String(StringProperty::NavigationBar, value),
                ) if *id == slot => Some(
                    value
                        .as_ref()
                        .is_some_and(|word| word.with_str(Properties::navigation_mode) == Ok(2)),
                ),
                _ => None,
            })
    }
    pub fn pane_requests_changed(&self, presentation: u16) -> bool {
        use scene_delta::{PropertyWrite, StringProperty};
        self.session.scratch.writes.iter().any(|write| match write {
            Write::Remove(_)
            | Write::Property(_, PropertyWrite::String(StringProperty::NavigationKey, _)) => true,
            Write::Property(_, PropertyWrite::Section(change)) => {
                change.column().is_some_and(|(id, _)| id == presentation)
            }
            _ => false,
        })
    }
    /// Collect mounted and in-turn staged split-pane sites (`NavigationKey` panes,
    /// `navigationSplit="placeholder"` boxes, and `NavigationBack` outlets) before
    /// `flush_layout()` so per-column width constraints apply in one layout turn
    /// (`LLP 1212.003` D1, `P1`).
    pub fn split_sites(&self, split_prop: u16, presentation: u16) -> SplitSites {
        use alloc::collections::{BTreeMap, BTreeSet};
        use scene_delta::{columns::Value as ColValue, PropertyWrite, StringProperty};
        let mut keyed = BTreeMap::<SlotId, u64>::new();
        let mut presentations = BTreeMap::new();
        let mut placeholders = BTreeSet::<SlotId>::new();
        let mut outlets = BTreeSet::<SlotId>::new();
        let reader = &self.session.scene.reader;
        for index in 0..reader.len() {
            let Some(node) = reader.node_at(index) else {
                continue;
            };
            if let Ok(Some(raw)) = node.properties.owned(StringProperty::NavigationKey) {
                if let Ok(visit) = raw.parse::<u64>() {
                    keyed.insert(node.id, visit);
                }
            }
            if node
                .properties
                .string(StringProperty::NavigationBack)
                .is_some()
            {
                outlets.insert(node.id);
            }
            if let Some(set) = node.properties.carried() {
                if matches!(set.get(split_prop), Some(ColValue::Str(t)) if *t == "placeholder") {
                    placeholders.insert(node.id);
                }
                if let Some(ColValue::Str(text)) = set.get(presentation) {
                    presentations.insert(node.id, text.clone());
                }
            }
        }
        for write in &self.session.scratch.writes {
            match write {
                Write::Remove(id) => {
                    keyed.remove(id);
                    presentations.remove(id);
                    placeholders.remove(id);
                    outlets.remove(id);
                }
                Write::Property(id, PropertyWrite::String(StringProperty::NavigationKey, text)) => {
                    match text
                        .as_ref()
                        .and_then(|t| t.try_string().ok())
                        .and_then(|s| s.parse::<u64>().ok())
                    {
                        Some(visit) => {
                            keyed.insert(*id, visit);
                        }
                        None => {
                            keyed.remove(id);
                        }
                    }
                }
                Write::Property(
                    id,
                    PropertyWrite::String(StringProperty::NavigationBack, text),
                ) => {
                    if text.is_some() {
                        outlets.insert(*id);
                    } else {
                        outlets.remove(id);
                    }
                }
                Write::Property(id, PropertyWrite::Section(change)) => {
                    if let Some((col, value)) = change.column() {
                        if col == presentation {
                            if let Some(ColValue::Str(text)) = value {
                                presentations.insert(*id, text.clone());
                            } else {
                                presentations.remove(id);
                            }
                        } else if col == split_prop {
                            if matches!(value, Some(ColValue::Str(t)) if *t == "placeholder") {
                                placeholders.insert(*id);
                            } else {
                                placeholders.remove(id);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        SplitSites {
            keyed: keyed.into_iter().collect(),
            presentations,
            placeholders: placeholders.into_iter().collect(),
            outlets: outlets.into_iter().collect(),
        }
    }
    /// Whether `id` is live and has not been removed in this open turn.
    pub fn is_live(&self, id: SlotId) -> bool {
        self.session.arena.contains(id) && self.session.staged_text.get(id) != Some(&REMOVED_TEXT)
    }
    /// Whether any live, staged node carries `id` and is a `<dialog>` or alertdialog popover.
    pub fn has_dialog_target(&self, target_id: &str, popover_prop: u16) -> bool {
        use alloc::collections::{BTreeMap, BTreeSet};
        use scene_delta::{PropertyWrite, StringProperty};
        let mut ids = BTreeMap::<SlotId, alloc::string::String>::new();
        let mut dialog_tags = BTreeSet::<SlotId>::new();
        let mut popovers = BTreeSet::<SlotId>::new();
        let mut alerts = BTreeSet::<SlotId>::new();
        let reader = &self.session.scene.reader;
        for index in 0..reader.len() {
            let Some(node) = reader.node_at(index) else {
                continue;
            };
            if let Ok(Some(id)) = node.properties.owned(StringProperty::Id) {
                ids.insert(node.id, id);
            }
            if node
                .properties
                .string(StringProperty::SemanticTag)
                .is_some_and(|s| s == "dialog")
            {
                dialog_tags.insert(node.id);
            }
            if node
                .properties
                .string(StringProperty::RoleTokens)
                .is_some_and(|s| s == "alertdialog")
            {
                alerts.insert(node.id);
            }
            if node
                .properties
                .carried()
                .is_some_and(|set| set.get(popover_prop).is_some())
            {
                popovers.insert(node.id);
            }
        }
        for write in &self.session.scratch.writes {
            match write {
                Write::Remove(slot) => {
                    ids.remove(slot);
                    dialog_tags.remove(slot);
                    popovers.remove(slot);
                    alerts.remove(slot);
                }
                Write::Property(slot, PropertyWrite::String(StringProperty::Id, text)) => {
                    match text.as_ref().and_then(|t| t.try_string().ok()) {
                        Some(id) => {
                            ids.insert(*slot, id);
                        }
                        None => {
                            ids.remove(slot);
                        }
                    }
                }
                Write::Property(slot, PropertyWrite::String(StringProperty::SemanticTag, text)) => {
                    if text.as_ref().is_some_and(|t| *t == "dialog") {
                        dialog_tags.insert(*slot);
                    } else {
                        dialog_tags.remove(slot);
                    }
                }
                Write::Property(slot, PropertyWrite::String(StringProperty::RoleTokens, text)) => {
                    if text.as_ref().is_some_and(|t| *t == "alertdialog") {
                        alerts.insert(*slot);
                    } else {
                        alerts.remove(slot);
                    }
                }
                Write::Property(slot, PropertyWrite::Section(change)) => {
                    if let Some((col, value)) = change.column() {
                        if col == popover_prop {
                            if value.is_some() {
                                popovers.insert(*slot);
                            } else {
                                popovers.remove(slot);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        ids.iter().any(|(slot, name)| {
            name == target_id
                && (dialog_tags.contains(slot)
                    || (popovers.contains(slot) && alerts.contains(slot)))
        })
    }
    /// Inspect staged time and interval bindings before publishing the turn.
    pub fn for_each_time_write(
        &self,
        datetime_col: u16,
        format_col: u16,
        [start, end]: [u16; 2],
        mut f: impl FnMut(SlotId, TimeWrite<'_>),
    ) {
        for write in &self.session.scratch.writes {
            match write {
                Write::Remove(id) => f(*id, TimeWrite::Removed),
                Write::Property(
                    id,
                    scene_delta::PropertyWrite::String(
                        scene_delta::StringProperty::SemanticTag,
                        text,
                    ),
                ) => match text {
                    Some(t) => t.with_str(|s| f(*id, TimeWrite::Tag(Some(s)))),
                    None => f(*id, TimeWrite::Tag(None)),
                },
                Write::Property(id, scene_delta::PropertyWrite::Section(staged)) => {
                    if let Some((col, value)) = staged.column() {
                        if col == datetime_col || col == start || col == end {
                            let dt = match value {
                                Some(scene_delta::columns::Value::Float(bits)) => {
                                    Some(f64::from_bits(*bits))
                                }
                                _ => None,
                            };
                            if col == datetime_col {
                                f(*id, TimeWrite::Datetime(dt));
                            } else if self.session.layout.is_progress(*id) {
                                f(
                                    *id,
                                    if col == start {
                                        TimeWrite::Start(dt)
                                    } else {
                                        TimeWrite::End(dt)
                                    },
                                );
                            }
                        } else if col == format_col {
                            match value {
                                Some(scene_delta::columns::Value::Str(t)) => {
                                    t.with_str(|s| f(*id, TimeWrite::Format(Some(s))));
                                }
                                _ => f(*id, TimeWrite::Format(None)),
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    /// Set or clear a carried column of the node, by the rule the link gives its kind. A
    /// value of another kind refuses its own write and nothing else: the column is unset
    /// and the answer is `false`. The link is the caller's: a session holds none, so only
    /// a product whose plan sets a carried property names this entry.
    pub fn set_column(
        &mut self,
        link: &'static scene_delta::columns::Link,
        id: SlotId,
        column: u16,
        kind: scene_delta::columns::Kind,
        value: Option<scene_delta::Operand<'_>>,
    ) -> Result<bool, CoreFault> {
        self.stage(|s| {
            let (value, held) = match value {
                Some(operand) => match (link.value)(link, kind, operand, &mut |t| s.text(t)) {
                    Ok(value) => (Some(value), true),
                    Err(CoreFault::TypeMismatch) => (None, false),
                    Err(fault) => return Err(fault),
                },
                None => (None, true),
            };
            let staged = scene_delta::columns::Staged {
                link,
                column,
                value,
                refused: !held,
            };
            let staged = alloc::boxed::Box::new(staged);
            s.stage(Write::Property(
                id,
                scene_delta::PropertyWrite::Section(staged),
            ))?;
            Ok(held)
        })
    }
    pub fn set_role(&mut self, id: SlotId, role: Option<u32>) -> Result<(), CoreFault> {
        self.stage(|s| s.stage(Write::Property(id, scene_delta::PropertyWrite::Role(role))))
    }
    pub fn clear_heading_level(&mut self, id: SlotId) -> Result<(), CoreFault> {
        self.stage(|s| {
            s.stage(Write::Property(
                id,
                scene_delta::PropertyWrite::Heading(None),
            ))
        })
    }
    pub fn set_heading_level(&mut self, id: SlotId, level: u32) -> Result<(), CoreFault> {
        self.stage(|s| {
            s.stage(Write::Property(
                id,
                scene_delta::PropertyWrite::Heading(Some(level)),
            ))
        })
    }
    pub fn remove(&mut self, id: SlotId) -> Result<(), CoreFault> {
        if self.session.keyed.window_owners.get(id.bits()).is_some() {
            return self.guarded(|_| Err(CoreFault::InvalidPhase));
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
        self.stage(|s| s.stage(Write::Remove(id)))
    }
    /// The carrier can take the issuing record only after the epoch swap.
    pub fn schedule_timer(&mut self) -> Result<(), CoreFault> {
        self.stage(|s| {
            s.scratch.timers.try_reserve(1)?;
            let timer = s
                .door
                .issue_ui(door::CapabilityClass::Timer, &mut s.scratch.journal)?;
            s.scratch.timers.push(timer);
            Ok(())
        })
    }
    /// The carrier receives the issuing record with the turn's committed outbox.
    pub fn issue_work(&mut self) -> Result<CapabilityRecord, CoreFault> {
        self.stage(|s| {
            s.door
                .issue_ui(door::CapabilityClass::Resource, &mut s.scratch.journal)
        })
    }
    pub fn cancel_work(&mut self, cap: CapabilityRecord) -> Result<(), CoreFault> {
        self.stage(|s| s.door.cancel_in_turn(cap, &mut s.scratch.journal))
    }
    pub fn propose_effect(&mut self, effect: u64) -> Result<(), CoreFault> {
        self.stage(|s| {
            s.scratch.effects.try_reserve(1)?;
            s.scratch.effects.push(effect);
            Ok(())
        })
    }
    pub fn execute(
        &mut self,
        plan: &MiniPlan<'_>,
        table: &OpcodeTable,
        budget: VmBudget,
    ) -> Result<(), CoreFault> {
        self.execute_mounted(plan, table, budget, |_, _, _| Ok(()))
    }
    /// Apply authored fields to a layout node in its creating turn.
    pub fn execute_mounted(
        &mut self,
        plan: &MiniPlan<'_>,
        table: &OpcodeTable,
        budget: VmBudget,
        mount: impl FnMut(&mut Self, usize, SlotId) -> Result<(), CoreFault>,
    ) -> Result<(), CoreFault> {
        self.stage(|_| Ok(()))?;
        let result = self.execute_nodes(plan, table, budget, mount);
        if let Err(fault) = result {
            self.fault = Some(fault);
        }
        result
    }
    fn execute_nodes(
        &mut self,
        plan: &MiniPlan<'_>,
        table: &OpcodeTable,
        budget: VmBudget,
        mut mount: impl FnMut(&mut Self, usize, SlotId) -> Result<(), CoreFault>,
    ) -> Result<(), CoreFault> {
        if plan.layout.is_empty() {
            return plan
                .execute(table, budget, &mut |text| self.create_text(text))
                .map(|_| ());
        }
        let mut mounted = Vec::new();
        mounted.try_reserve_exact(plan.layout.len())?;
        mounted.resize(plan.layout.len(), None);
        plan.execute_nodes(table, budget, &mut |index, text| {
            let node = &plan.layout[index as usize];
            let parent = node
                .parent
                .map(|p| mounted[p as usize].ok_or(CoreFault::InvalidPlan))
                .transpose()?;
            let id = self.layout_node(text, parent, node.kind, node.space, node.site.clone())?;
            mount(self, index as usize, id)?;
            mounted[index as usize] = Some(id);
            Ok(id)
        })
        .map(|_| ())
    }
    /// A carrier arriving synchronously at an open turn uses the same door.
    pub fn deliver<T>(
        &mut self,
        cap: CapabilityRecord,
        reply: Completion,
        action: impl FnOnce(&mut Turn<'_>) -> Result<T, CoreFault>,
    ) -> Result<T, CoreVerdict> {
        self.session.deliver(cap, reply, action)
    }
}
impl CoreSession {
    fn current_text(&self, id: SlotId) -> Option<&Text> {
        if let Some(text) = self.layout.current_text(id) {
            return Some(text);
        }
        #[cfg(test)]
        if self.seeds.scan_text_writes {
            return self
                .scratch
                .writes
                .iter()
                .rev()
                .find_map(|write| self.inspect_text_write(write, id))
                .unwrap_or_else(|| self.nodes.get(id).map(|(text, _)| text));
        }
        #[cfg(test)]
        self.count_text_probe();
        match self.staged_text.get(id) {
            Some(&REMOVED_TEXT) => None,
            Some(&index) => self
                .inspect_text_write(&self.scratch.writes[index], id)
                .unwrap(),
            None => self.nodes.get(id).map(|(text, _)| text),
        }
    }

    #[cfg(test)]
    fn count_text_probe(&self) {
        self.seeds
            .text_write_probes
            .set(self.seeds.text_write_probes.get() + 1);
    }

    fn inspect_text_write<'a>(&self, write: &'a Write, id: SlotId) -> Option<Option<&'a Text>> {
        #[cfg(test)]
        self.count_text_probe();
        match write {
            Write::Create(slot, text) | Write::Set(slot, text) if *slot == id => Some(Some(text)),
            Write::Remove(slot) if *slot == id => Some(None),
            _ => None,
        }
    }

    fn reset_writes(&mut self, mark: Watermark) {
        for write in &self.scratch.writes[mark.writes..] {
            match write {
                Write::Create(id, _) | Write::Set(id, _) | Write::Remove(id) => {
                    self.staged_text.remove(*id);
                }
                Write::Property(..) => {}
            }
        }
        self.scratch.reset(mark);
    }

    fn text(&mut self, s: &str) -> Result<Text, CoreFault> {
        u32::try_from(s.len()).map_err(|_| CoreFault::OutOfBounds)?;
        if let Some(text) = self.scratch.text_memos.last().filter(|text| **text == s) {
            return Ok(text.clone());
        }
        self.scratch.text_memos.try_reserve(1)?;
        let text = Text(self.texts.put(owned_text(s)?)?);
        self.scratch.text_memos.push(text.clone());
        Ok(text)
    }
    fn unmount_node(
        &mut self,
        id: SlotId,
        handled_parent: Option<SlotId>,
    ) -> Result<(), CoreFault> {
        self.end_bindings(id)?;
        self.detach_order(id, handled_parent)?;
        self.layout
            .unmount(id, &mut self.scratch.journal, &mut self.layout_links.driver)?;
        if self.arena.contains(id) {
            // Keyed retirement also goes through this path after staging its removal.
            self.staged_text.insert(id, REMOVED_TEXT)?;
        }
        Ok(())
    }
    fn stage(&mut self, write: Write) -> Result<(), CoreFault> {
        self.scratch.writes.try_reserve(1)?;
        #[cfg(exact_native)]
        if let Write::Property(id, scene_delta::PropertyWrite::String(field, value)) = &write {
            self.project_control_content(*id, *field, value.as_ref())?;
        }
        match &write {
            Write::Set(id, text) => self.layout.set_text(
                *id,
                text,
                &mut self.scratch.journal,
                &mut self.layout_links.driver,
            )?,
            #[cfg(exact_select_control)]
            Write::Property(
                id,
                scene_delta::PropertyWrite::String(scene_delta::StringProperty::Value, value),
            ) => {
                self.reserve_select_value(*id, value.as_ref())?;
            }
            Write::Remove(id) => self.unmount_node(*id, None)?,
            Write::Create(..) | Write::Property(..) => {}
        }
        if let Write::Create(id, _) | Write::Set(id, _) = &write {
            if self.arena.contains(*id) {
                self.staged_text.insert(*id, self.scratch.writes.len())?;
            }
        }
        self.scratch.writes.push(write);
        Ok(())
    }
}

#[cfg(all(test, not(debug_assertions), target_pointer_width = "64"))]
#[path = "../tests/release_observation/check.rs"]
mod release_observation;

#[cfg(test)]
#[path = "../tests/turn_laws/seeded.rs"]
mod turn_laws;

#[cfg(test)]
mod text_write_tests {
    extern crate std;

    use super::*;

    fn distinct_writes(count: usize, scan: bool) -> (usize, usize) {
        let mut session = CoreSession::new(1);
        let slots = session
            .turn(|turn| {
                (0..count)
                    .map(|_| turn.create_text("a"))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap();
        session.seeds.scan_text_writes = scan;
        session.seeds.text_write_probes.set(0);
        let start = std::time::Instant::now();
        session
            .turn(|turn| {
                for &id in &slots {
                    turn.set_text(id, "b")?;
                    let before = turn.session.scratch.writes.len();
                    turn.set_text(id, "b")?;
                    assert_eq!(
                        turn.session.scratch.writes.len(),
                        before,
                        "equal draft writes must be quiet"
                    );
                }
                Ok(())
            })
            .unwrap();
        assert!(slots
            .iter()
            .all(|id| session.nodes.get(*id).unwrap().0 == "b"));
        let probes = session.seeds.text_write_probes.get();
        std::println!(
            "{count} slots, {probes} text write probes, {} ns",
            start.elapsed().as_nanos()
        );
        (probes, 4 * count)
    }

    #[test]
    fn public_text_writes_lookup_only_the_target_slot() {
        for count in [128, 1024, 8192] {
            let (probes, bound) = distinct_writes(count, false);
            assert!(
                probes <= bound,
                "{probes} text write probes exceeds {bound}"
            );
        }
        let (probes, bound) = distinct_writes(128, true);
        assert!(
            probes > bound,
            "the bound accepted the scan of earlier writes"
        );
    }
    #[test]
    fn text_write_index_clears_after_a_refusal() {
        let mut session = CoreSession::new(1);
        let id = session.turn(|turn| turn.create_text("first")).unwrap();
        let refused = session.turn(|turn| {
            turn.set_text(id, "second")?;
            assert!(turn.session.current_text(id).unwrap() == &"second");
            turn.remove(id)?;
            assert!(turn.session.current_text(id).is_none());
            Err::<(), _>(CoreFault::InvalidPlan)
        });
        assert_eq!(
            refused,
            Err(CoreVerdict::Refused(RefusalCause::Fault(
                CoreFault::InvalidPlan
            )))
        );
        assert!(session.current_text(id).unwrap() == &"first");
        session.turn(|turn| turn.set_text(id, "second")).unwrap();
        assert!(session.current_text(id).unwrap() == &"second");
    }
}
