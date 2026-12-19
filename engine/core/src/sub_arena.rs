//! Opt-in quota- and capability-isolated sub-arenas inside a host `CoreSession`
//! (`LLP 1210.000` D1–D2, `LLP 1222.000` D1). Adds zero bytes to `CoreSession` when unused (`P9`).

use crate::{slot::PagedColumn, CoreFault, CoreSession, CoreVerdict, SlotId, Turn};
use alloc::{boxed::Box, collections::BTreeMap, vec::Vec};

/// Stable identity of an isolated sub-arena anchored inside a host `CoreSession`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SubArenaId(pub u32);

impl SubArenaId {
    /// The host application's own root arena.
    pub const HOST: Self = Self(0);
}

/// Disjoint trust profile separating first-party server UI (`X3RS`) from
/// untrusted streamed widgets (`X3WD`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubArenaProfile {
    FirstParty,
    Sandboxed,
}

/// Per-sub-arena slot and live string-byte ceilings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubArenaQuota {
    pub max_slots: u32,
    pub max_bytes: usize,
}

impl SubArenaQuota {
    pub const SANDBOXED_DEFAULT: Self = Self {
        max_slots: 512,
        max_bytes: 262_144,
    };
    pub const FIRST_PARTY_DEFAULT: Self = Self {
        max_slots: 4_096,
        max_bytes: 2_097_152,
    };
}

/// Aggregate live + ack-quarantined slot ceiling across all `Sandboxed` widgets
/// in one host `CoreSession` (`LLP 1210.000` D2.1).
pub const SANDBOXED_AGGREGATE_MAX_SLOTS: u32 = 8_192;

/// Number of consecutive unblessed boot/mount attempts before quarantining a widget.
pub const POISON_PILL_MAX_UNBLESSED: u8 = 2;

/// Number of tracked string byte slots per `SlotId`: index `0` is primary text,
/// indices `1..=13` correspond to `StringProperty as u8` (`0..13`).
const LIVE_BYTE_FIELDS: usize = 14;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoisonState {
    pub unblessed_attempts: u8,
    pub quarantined: bool,
}

/// Optional session-scoped persistence seam for write-ahead widget quarantine marks
/// (`LLP 1210.000` D2.3, `P12`). Implementations persist attempt counts durably before
/// widget decode/mount and clear/bless them after post-frame acknowledgement.
pub trait PoisonLedger {
    fn load(&self) -> Vec<((u64, u64), PoisonState)>;
    fn save(&mut self, entries: &[((u64, u64), PoisonState)]) -> Result<(), CoreFault>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SlotUsage {
    owner: SubArenaId,
    slot_pos: u32,
    lengths: [u32; LIVE_BYTE_FIELDS],
}

impl SlotUsage {
    fn total_bytes(&self) -> usize {
        self.lengths.iter().map(|&n| n as usize).sum()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ArenaEntry {
    incarnation: u64,
    profile: SubArenaProfile,
    quota: SubArenaQuota,
    live_slots: u32,
    quarantined_slots: u32,
    bytes_used: usize,
    slots: Vec<SlotId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct QuarantinedBatch {
    removed_epoch: u64,
    arena: SubArenaId,
    incarnation: u64,
    profile: SubArenaProfile,
    count: u32,
}

enum SubArenaUndo {
    SlotAllocated {
        arena: SubArenaId,
        slot: SlotId,
        bytes: usize,
    },
    BytesChanged {
        arena: SubArenaId,
        slot: SlotId,
        field_idx: usize,
        prev_len: u32,
        new_len: u32,
    },
    SlotRemoved {
        arena: SubArenaId,
        incarnation: u64,
        slot: SlotId,
        usage: SlotUsage,
        quarantined_epoch: Option<u64>,
    },
    QuotaChanged {
        arena: SubArenaId,
        prev_quota: SubArenaQuota,
    },
}

/// Maximum retained poison-pill entries per session before pruning blessed records (`LLP 1222.000`).
pub const MAX_POISON_ENTRIES: usize = 1_024;

/// Session-side table enforcing `SubArenaId` isolation, live-byte quotas, transactional
/// rollback, ack-quarantine reclamation, and write-ahead poison-pill quarantine.
#[derive(Default)]
pub struct SubArenaTable {
    next_incarnation: u64,
    arenas: BTreeMap<SubArenaId, ArenaEntry>,
    slot_usage: PagedColumn<SlotUsage>,
    quarantined: Vec<QuarantinedBatch>,
    undo_scratch: Vec<SubArenaUndo>,
    aggregate_sandboxed_slots: u32,
    poison: BTreeMap<(u64, u64), PoisonState>,
    poison_ledger: Option<Box<dyn PoisonLedger>>,
    #[cfg(test)]
    slot_vec_probes: usize,
}

impl SubArenaTable {
    /// Construct a `SubArenaTable` backed by a durable session-scoped [`PoisonLedger`]
    /// (`LLP 1210.000` D2.3, `P12`), preloading any unacknowledged or quarantined marks.
    pub fn with_poison_ledger(ledger: Box<dyn PoisonLedger>) -> Self {
        let mut table = Self::default();
        table.set_poison_ledger(ledger);
        table
    }

    /// Attach a session-scoped [`PoisonLedger`] and merge any persisted poison marks
    /// into this table.
    pub fn set_poison_ledger(&mut self, ledger: Box<dyn PoisonLedger>) {
        for (key, persisted) in ledger.load() {
            self.ensure_poison_capacity(key);
            let entry = self.poison.entry(key).or_default();
            entry.unblessed_attempts = entry.unblessed_attempts.max(persisted.unblessed_attempts);
            entry.quarantined |= persisted.quarantined;
        }
        self.poison_ledger = Some(ledger);
    }

    fn sync_poison_ledger(&mut self) -> Result<(), CoreFault> {
        let Some(ledger) = self.poison_ledger.as_mut() else {
            return Ok(());
        };
        let entries: Vec<((u64, u64), PoisonState)> = self
            .poison
            .iter()
            .filter(|(_, st)| st.quarantined || st.unblessed_attempts > 0)
            .map(|(&k, &v)| (k, v))
            .collect();
        ledger.save(&entries)
    }

    pub fn register(
        &mut self,
        id: SubArenaId,
        profile: SubArenaProfile,
        quota: SubArenaQuota,
    ) -> Result<(), CoreFault> {
        if id == SubArenaId::HOST || self.arenas.contains_key(&id) {
            return Err(CoreFault::StaleScope);
        }
        self.next_incarnation = self.next_incarnation.saturating_add(1);
        self.arenas.insert(
            id,
            ArenaEntry {
                incarnation: self.next_incarnation,
                profile,
                quota,
                live_slots: 0,
                quarantined_slots: 0,
                bytes_used: 0,
                slots: Vec::new(),
            },
        );
        Ok(())
    }

    /// Update the quota for an already-registered sub-arena on remount (`LLP 1222.000`).
    /// Refuses cross-profile updates and refuses tightening below current live usage.
    pub fn update_quota(
        &mut self,
        id: SubArenaId,
        expected_profile: SubArenaProfile,
        quota: SubArenaQuota,
    ) -> Result<(), CoreFault> {
        let Some(entry) = self.arenas.get_mut(&id) else {
            return Err(CoreFault::StaleScope);
        };
        if entry.profile != expected_profile {
            return Err(CoreFault::StaleScope);
        }
        if entry.live_slots > quota.max_slots || entry.bytes_used > quota.max_bytes {
            return Err(CoreFault::BudgetExceeded);
        }
        entry.quota = quota;
        Ok(())
    }

    /// Keep an empty arena's quarantine batches charged until acknowledgement,
    /// even if the arena ID is reused.
    pub fn unregister(&mut self, id: SubArenaId) -> Result<(), CoreFault> {
        let Some(entry) = self.arenas.get(&id) else {
            return Ok(());
        };
        if entry.live_slots != 0 {
            return Err(CoreFault::StaleScope);
        }
        self.arenas.remove(&id);
        Ok(())
    }

    pub fn profile(&self, id: SubArenaId) -> Option<SubArenaProfile> {
        self.arenas.get(&id).map(|e| e.profile)
    }

    pub fn owner_of(&self, id: SlotId) -> Option<SubArenaId> {
        self.slot_usage.get(id).map(|u| u.owner)
    }

    pub fn live_slots(&self, id: SubArenaId) -> u32 {
        self.arenas.get(&id).map_or(0, |e| e.live_slots)
    }

    pub fn bytes_used(&self, id: SubArenaId) -> usize {
        self.arenas.get(&id).map_or(0, |e| e.bytes_used)
    }

    pub fn aggregate_sandboxed_slots(&self) -> u32 {
        self.aggregate_sandboxed_slots
    }

    fn ensure_poison_capacity(&mut self, key: (u64, u64)) {
        if self.poison.contains_key(&key) || self.poison.len() < MAX_POISON_ENTRIES {
            return;
        }
        self.poison
            .retain(|_, st| st.quarantined || st.unblessed_attempts > 0);
        if self.poison.len() < MAX_POISON_ENTRIES {
            return;
        }
        if let Some(evict_key) = self
            .poison
            .iter()
            .find_map(|(&k, st)| (!st.quarantined).then_some(k))
            .or_else(|| self.poison.keys().next().copied())
        {
            self.poison.remove(&evict_key);
        }
    }

    /// Write-ahead attempt mark persisted before decode/mount (`LLP 1210.000` D2.3).
    /// Returns `Err(CoreFault::StaleScope)` if already quarantined, or `Err(CoreFault)` if
    /// durable persistence fails.
    pub fn begin_widget_attempt(
        &mut self,
        message_id: u64,
        widget_hash: u64,
    ) -> Result<PoisonState, CoreFault> {
        let key = (message_id, widget_hash);
        if self.is_quarantined(message_id, widget_hash) {
            if let Some(entry) = self.poison.get_mut(&key) {
                if !entry.quarantined {
                    entry.quarantined = true;
                    let _ = self.sync_poison_ledger();
                }
            }
            return Err(CoreFault::StaleScope);
        }
        self.ensure_poison_capacity(key);
        let prev = self.poison.get(&key).copied();
        let next = {
            let entry = self.poison.entry(key).or_default();
            entry.unblessed_attempts = entry.unblessed_attempts.saturating_add(1);
            *entry
        };
        if let Err(err) = self.sync_poison_ledger() {
            match prev {
                Some(old) => {
                    self.poison.insert(key, old);
                }
                None => {
                    self.poison.remove(&key);
                }
            }
            return Err(err);
        }
        Ok(next)
    }

    /// Bless a widget after post-frame `acknowledge`, resetting its failure streak.
    pub fn bless_widget(&mut self, message_id: u64, widget_hash: u64) {
        let key = (message_id, widget_hash);
        let changed = if let Some(entry) = self.poison.get_mut(&key) {
            if !entry.quarantined && entry.unblessed_attempts > 0 {
                entry.unblessed_attempts = 0;
                true
            } else {
                false
            }
        } else {
            false
        };
        if changed {
            let _ = self.sync_poison_ledger();
        }
    }

    /// Immediately quarantine a widget after a caught decode/quota/layout refusal.
    pub fn quarantine_widget(&mut self, message_id: u64, widget_hash: u64) {
        let key = (message_id, widget_hash);
        self.ensure_poison_capacity(key);
        let entry = self.poison.entry(key).or_default();
        if !entry.quarantined {
            entry.quarantined = true;
            let _ = self.sync_poison_ledger();
        }
    }

    pub fn is_quarantined(&self, message_id: u64, widget_hash: u64) -> bool {
        self.poison
            .get(&(message_id, widget_hash))
            .is_some_and(|s| s.quarantined || s.unblessed_attempts >= POISON_PILL_MAX_UNBLESSED)
    }

    /// Execute one atomic `CoreSession::turn()` scoped to `arena` and `expected_profile`.
    /// Any turn or quota fault rolls back both `CoreSession` and `SubArenaTable`.
    pub fn run_turn<T>(
        &mut self,
        session: &mut CoreSession,
        arena: SubArenaId,
        expected_profile: SubArenaProfile,
        action: impl FnOnce(&mut SubArenaTurn<'_, '_>) -> Result<T, CoreFault>,
    ) -> Result<T, CoreVerdict> {
        let Some(entry) = self.arenas.get(&arena) else {
            return Err(CoreVerdict::Refused(crate::RefusalCause::Fault(
                CoreFault::StaleScope,
            )));
        };
        if entry.profile != expected_profile {
            return Err(CoreVerdict::Refused(crate::RefusalCause::Fault(
                CoreFault::StaleScope,
            )));
        }
        let next_epoch = session.reader().epoch().saturating_add(1);
        let mut undo = core::mem::take(&mut self.undo_scratch);
        let result = session.turn(|turn| {
            let mut scoped = SubArenaTurn {
                table: self,
                turn,
                arena,
                next_epoch,
                undo: &mut undo,
            };
            action(&mut scoped)
        });
        if result.is_err() {
            self.rollback(&mut undo);
        } else {
            undo.clear();
        }
        if undo.capacity() > 64 {
            undo.shrink_to(64);
        }
        self.undo_scratch = undo;
        self.debug_assert_ledger_consistent();
        result
    }

    /// Release ack-quarantined slot counts once the host acknowledges `epoch`.
    pub fn advance_ack(&mut self, epoch: u64) {
        if self.quarantined.is_empty() {
            return;
        }
        let arenas = &mut self.arenas;
        let aggregate = &mut self.aggregate_sandboxed_slots;
        self.quarantined.retain(|batch| {
            if batch.removed_epoch <= epoch {
                if let Some(entry) = arenas.get_mut(&batch.arena) {
                    if entry.incarnation == batch.incarnation {
                        entry.quarantined_slots =
                            entry.quarantined_slots.saturating_sub(batch.count);
                    }
                }
                if batch.profile == SubArenaProfile::Sandboxed {
                    *aggregate = aggregate.saturating_sub(batch.count);
                }
                false
            } else {
                true
            }
        });
        if self.quarantined.is_empty() && self.quarantined.capacity() > 16 {
            self.quarantined.shrink_to(16);
        }
    }

    /// Unmount every live slot owned by `arena` inside one atomic turn (for list eviction).
    pub fn evict(
        &mut self,
        session: &mut CoreSession,
        arena: SubArenaId,
    ) -> Result<(), CoreVerdict> {
        let Some(profile) = self.arenas.get(&arena).map(|e| e.profile) else {
            return Ok(());
        };
        self.evict_checked(session, arena, profile)
    }

    /// Profile-checked eviction: refuses with `CoreFault::StaleScope` if `arena` is owned
    /// by a different profile (`LLP 1222.000` D1).
    pub fn evict_checked(
        &mut self,
        session: &mut CoreSession,
        arena: SubArenaId,
        expected_profile: SubArenaProfile,
    ) -> Result<(), CoreVerdict> {
        let Some(entry) = self.arenas.get(&arena) else {
            return Ok(());
        };
        if entry.profile != expected_profile {
            return Err(CoreVerdict::Refused(crate::RefusalCause::Fault(
                CoreFault::StaleScope,
            )));
        }
        if entry.slots.is_empty() {
            return Ok(());
        }
        let ids = entry.slots.clone();
        self.run_turn(session, arena, expected_profile, |t| {
            for id in ids.into_iter().rev() {
                t.remove(id)?;
            }
            Ok(())
        })?;
        debug_assert_eq!(self.bytes_used(arena), 0);
        Ok(())
    }

    fn detach_slot_at(
        slot_usage: &mut PagedColumn<SlotUsage>,
        slots: &mut Vec<SlotId>,
        pos: usize,
    ) -> usize {
        if pos >= slots.len() {
            return 0;
        }
        slots.swap_remove(pos);
        if let Some(&moved) = slots.get(pos) {
            if let Some(moved_usage) = slot_usage.get_mut(moved) {
                moved_usage.slot_pos = pos as u32;
            }
        }
        1
    }

    #[cfg(test)]
    fn slot_index_consistent(&self, arena: SubArenaId) -> bool {
        let Some(entry) = self.arenas.get(&arena) else {
            return true;
        };
        entry.slots.iter().enumerate().all(|(pos, &slot)| {
            self.slot_usage
                .get(slot)
                .is_some_and(|u| u.owner == arena && u.slot_pos as usize == pos)
        })
    }

    fn rollback(&mut self, undo: &mut Vec<SubArenaUndo>) {
        while let Some(step) = undo.pop() {
            match step {
                SubArenaUndo::SlotAllocated { arena, slot, bytes } => {
                    let removed = self.slot_usage.remove(slot);
                    if let Some(entry) = self.arenas.get_mut(&arena) {
                        entry.live_slots = entry.live_slots.saturating_sub(1);
                        entry.bytes_used = entry.bytes_used.saturating_sub(bytes);
                        if let Some(pos) = removed.map(|u| u.slot_pos as usize) {
                            let probes =
                                Self::detach_slot_at(&mut self.slot_usage, &mut entry.slots, pos);
                            #[cfg(test)]
                            {
                                self.slot_vec_probes += probes;
                            }
                            let _ = probes;
                        }
                        if entry.profile == SubArenaProfile::Sandboxed {
                            self.aggregate_sandboxed_slots =
                                self.aggregate_sandboxed_slots.saturating_sub(1);
                        }
                    }
                }
                SubArenaUndo::BytesChanged {
                    arena,
                    slot,
                    field_idx,
                    prev_len,
                    new_len,
                } => {
                    if let Some(usage) = self.slot_usage.get_mut(slot) {
                        usage.lengths[field_idx] = prev_len;
                    }
                    if let Some(entry) = self.arenas.get_mut(&arena) {
                        entry.bytes_used = entry
                            .bytes_used
                            .saturating_sub(new_len as usize)
                            .saturating_add(prev_len as usize);
                    }
                }
                SubArenaUndo::SlotRemoved {
                    arena,
                    incarnation,
                    slot,
                    mut usage,
                    quarantined_epoch,
                } => {
                    let restored_bytes = usage.total_bytes();
                    if let Some(entry) = self.arenas.get_mut(&arena) {
                        let restore_pos = usage.slot_pos as usize;
                        if restore_pos < entry.slots.len() {
                            let moved = entry.slots[restore_pos];
                            entry.slots.push(moved);
                            entry.slots[restore_pos] = slot;
                            let moved_pos = (entry.slots.len() - 1) as u32;
                            if let Some(moved_usage) = self.slot_usage.get_mut(moved) {
                                moved_usage.slot_pos = moved_pos;
                            }
                            usage.slot_pos = restore_pos as u32;
                        } else {
                            usage.slot_pos = entry.slots.len() as u32;
                            entry.slots.push(slot);
                        }
                        entry.live_slots = entry.live_slots.saturating_add(1);
                        entry.bytes_used = entry.bytes_used.saturating_add(restored_bytes);
                        if let Some(epoch) = quarantined_epoch {
                            entry.quarantined_slots = entry.quarantined_slots.saturating_sub(1);
                            if let Some(pos) = self.quarantined.iter().rposition(|b| {
                                b.removed_epoch == epoch
                                    && b.arena == arena
                                    && b.incarnation == incarnation
                            }) {
                                if self.quarantined[pos].count > 1 {
                                    self.quarantined[pos].count -= 1;
                                } else {
                                    self.quarantined.remove(pos);
                                }
                            }
                        } else if entry.profile == SubArenaProfile::Sandboxed {
                            self.aggregate_sandboxed_slots =
                                self.aggregate_sandboxed_slots.saturating_add(1);
                        }
                    }
                    self.slot_usage
                        .insert(slot, usage)
                        .expect("removed slot still has its page");
                }
                SubArenaUndo::QuotaChanged { arena, prev_quota } => {
                    if let Some(entry) = self.arenas.get_mut(&arena) {
                        entry.quota = prev_quota;
                    }
                }
            }
        }
    }

    fn debug_assert_ledger_consistent(&self) {
        #[cfg(debug_assertions)]
        {
            for (&arena, entry) in &self.arenas {
                let sum: usize = self
                    .slot_usage
                    .rows
                    .rows()
                    .filter_map(|(_, cell)| cell.as_ref().map(|(_, u)| u))
                    .filter(|u| u.owner == arena)
                    .map(SlotUsage::total_bytes)
                    .sum();
                debug_assert_eq!(entry.bytes_used, sum);
                debug_assert_eq!(entry.live_slots as usize, entry.slots.len());
                for (pos, &slot) in entry.slots.iter().enumerate() {
                    let usage = self
                        .slot_usage
                        .get(slot)
                        .expect("live slot must have SlotUsage");
                    debug_assert_eq!(usage.owner, arena);
                    debug_assert_eq!(usage.slot_pos as usize, pos);
                }
            }
        }
    }
}

/// Scoped turn handle enforcing `SubArenaId` ownership and live-byte quotas on every operation.
pub struct SubArenaTurn<'a, 'b> {
    table: &'a mut SubArenaTable,
    turn: &'a mut Turn<'b>,
    arena: SubArenaId,
    next_epoch: u64,
    undo: &'a mut Vec<SubArenaUndo>,
}

impl<'a, 'b> SubArenaTurn<'a, 'b> {
    pub fn arena(&self) -> SubArenaId {
        self.arena
    }

    fn check_replace_bytes(
        &mut self,
        id: SlotId,
        field_idx: usize,
        new_len: usize,
    ) -> Result<(u32, u32, usize), CoreFault> {
        let usage = self.table.slot_usage.get(id).ok_or(CoreFault::StaleScope)?;
        if usage.owner != self.arena {
            return Err(CoreFault::StaleScope);
        }
        let new_u32 = u32::try_from(new_len).map_err(|_| CoreFault::BudgetExceeded)?;
        let prev_u32 = usage.lengths[field_idx];
        if prev_u32 == new_u32 {
            return Ok((prev_u32, new_u32, 0));
        }
        let entry = self
            .table
            .arenas
            .get(&self.arena)
            .ok_or(CoreFault::StaleScope)?;
        let next = entry
            .bytes_used
            .checked_sub(prev_u32 as usize)
            .and_then(|v| v.checked_add(new_len))
            .ok_or(CoreFault::BudgetExceeded)?;
        if next > entry.quota.max_bytes {
            return Err(CoreFault::BudgetExceeded);
        }
        self.undo.try_reserve(1)?;
        Ok((prev_u32, new_u32, next))
    }

    fn record_replace_bytes(
        &mut self,
        id: SlotId,
        field_idx: usize,
        prev_len: u32,
        new_len: u32,
        next_total: usize,
    ) {
        if prev_len == new_len {
            return;
        }
        if let Some(usage) = self.table.slot_usage.get_mut(id) {
            usage.lengths[field_idx] = new_len;
        }
        if let Some(entry) = self.table.arenas.get_mut(&self.arena) {
            entry.bytes_used = next_total;
        }
        self.undo.push(SubArenaUndo::BytesChanged {
            arena: self.arena,
            slot: id,
            field_idx,
            prev_len,
            new_len,
        });
    }

    pub fn set_quota(&mut self, quota: SubArenaQuota) -> Result<(), CoreFault> {
        let entry = self
            .table
            .arenas
            .get(&self.arena)
            .ok_or(CoreFault::StaleScope)?;
        if entry.quota == quota {
            return Ok(());
        }
        if entry.live_slots > quota.max_slots || entry.bytes_used > quota.max_bytes {
            return Err(CoreFault::BudgetExceeded);
        }
        let prev_quota = entry.quota;
        self.undo.try_reserve(1)?;
        if let Some(entry) = self.table.arenas.get_mut(&self.arena) {
            entry.quota = quota;
        }
        self.undo.push(SubArenaUndo::QuotaChanged {
            arena: self.arena,
            prev_quota,
        });
        Ok(())
    }

    pub fn create_text(&mut self, text: &str) -> Result<SlotId, CoreFault> {
        let bytes = text.len();
        let bytes_u32 = u32::try_from(bytes).map_err(|_| CoreFault::BudgetExceeded)?;
        let entry = self
            .table
            .arenas
            .get_mut(&self.arena)
            .ok_or(CoreFault::StaleScope)?;
        if entry.live_slots >= entry.quota.max_slots {
            return Err(CoreFault::BudgetExceeded);
        }
        if entry.bytes_used.saturating_add(bytes) > entry.quota.max_bytes {
            return Err(CoreFault::BudgetExceeded);
        }
        if entry.profile == SubArenaProfile::Sandboxed
            && self.table.aggregate_sandboxed_slots >= SANDBOXED_AGGREGATE_MAX_SLOTS
        {
            return Err(CoreFault::BudgetExceeded);
        }
        self.undo.try_reserve(1)?;
        entry.slots.try_reserve(1)?;
        let id = self.turn.create_text(text)?;
        let slot_pos = entry.slots.len() as u32;
        let mut lengths = [0u32; LIVE_BYTE_FIELDS];
        lengths[0] = bytes_u32;
        // The text is already staged. A refused usage page must refuse its turn
        // even when the caller handles the error.
        self.turn.guarded(|_| {
            self.table.slot_usage.insert(
                id,
                SlotUsage {
                    owner: self.arena,
                    slot_pos,
                    lengths,
                },
            )
        })?;
        entry.live_slots += 1;
        entry.bytes_used += bytes;
        entry.slots.push(id);
        if entry.profile == SubArenaProfile::Sandboxed {
            self.table.aggregate_sandboxed_slots += 1;
        }
        self.undo.push(SubArenaUndo::SlotAllocated {
            arena: self.arena,
            slot: id,
            bytes,
        });
        Ok(id)
    }

    pub fn set_text(&mut self, id: SlotId, text: &str) -> Result<(), CoreFault> {
        let (prev_len, new_len, next) = self.check_replace_bytes(id, 0, text.len())?;
        self.turn.set_text(id, text)?;
        self.record_replace_bytes(id, 0, prev_len, new_len, next);
        Ok(())
    }

    pub fn set_string_property(
        &mut self,
        id: SlotId,
        kind: crate::scene_delta::StringProperty,
        value: &str,
    ) -> Result<(), CoreFault> {
        let field_idx = 1 + (kind as usize);
        let (prev_len, new_len, next) = self.check_replace_bytes(id, field_idx, value.len())?;
        self.turn.set_string_property(id, kind, value)?;
        self.record_replace_bytes(id, field_idx, prev_len, new_len, next);
        Ok(())
    }

    pub fn clear_string_property(
        &mut self,
        id: SlotId,
        kind: crate::scene_delta::StringProperty,
    ) -> Result<(), CoreFault> {
        let field_idx = 1 + (kind as usize);
        let (prev_len, new_len, next) = self.check_replace_bytes(id, field_idx, 0)?;
        self.turn.clear_string_property(id, kind)?;
        self.record_replace_bytes(id, field_idx, prev_len, new_len, next);
        Ok(())
    }

    pub fn set_role(&mut self, id: SlotId, role: Option<u32>) -> Result<(), CoreFault> {
        if self.table.owner_of(id) != Some(self.arena) {
            return Err(CoreFault::StaleScope);
        }
        self.turn.set_role(id, role)
    }

    pub fn remove(&mut self, id: SlotId) -> Result<(), CoreFault> {
        if self.table.owner_of(id) != Some(self.arena) {
            return Err(CoreFault::StaleScope);
        }
        self.undo.try_reserve(1)?;
        let was_visible = self.turn.is_slot_published(id);
        self.turn.remove(id)?;
        let usage = self
            .table
            .slot_usage
            .remove(id)
            .ok_or(CoreFault::StaleScope)?;
        let refunded_bytes = usage.total_bytes();
        let quarantined_epoch = if was_visible {
            Some(self.next_epoch)
        } else {
            None
        };
        let mut incarnation = 0u64;
        if let Some(entry) = self.table.arenas.get_mut(&self.arena) {
            incarnation = entry.incarnation;
            entry.live_slots = entry.live_slots.saturating_sub(1);
            entry.bytes_used = entry.bytes_used.saturating_sub(refunded_bytes);
            let probes = SubArenaTable::detach_slot_at(
                &mut self.table.slot_usage,
                &mut entry.slots,
                usage.slot_pos as usize,
            );
            #[cfg(test)]
            {
                self.table.slot_vec_probes += probes;
            }
            let _ = probes;
            if let Some(epoch) = quarantined_epoch {
                entry.quarantined_slots += 1;
                if let Some(last) = self.table.quarantined.last_mut().filter(|b| {
                    b.removed_epoch == epoch
                        && b.arena == self.arena
                        && b.incarnation == incarnation
                        && b.profile == entry.profile
                }) {
                    last.count += 1;
                } else {
                    self.table.quarantined.push(QuarantinedBatch {
                        removed_epoch: epoch,
                        arena: self.arena,
                        incarnation,
                        profile: entry.profile,
                        count: 1,
                    });
                }
            } else if entry.profile == SubArenaProfile::Sandboxed {
                self.table.aggregate_sandboxed_slots =
                    self.table.aggregate_sandboxed_slots.saturating_sub(1);
            }
        }
        self.undo.push(SubArenaUndo::SlotRemoved {
            arena: self.arena,
            incarnation,
            slot: id,
            usage,
            quarantined_epoch,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CoreSession, RefusalCause};

    #[test]
    fn bulk_eviction_and_refused_turn_preserve_slot_positions() {
        let mut session = CoreSession::new(900);
        let mut table = SubArenaTable::default();
        let fp = SubArenaId(1);
        let sb = SubArenaId(2);
        table
            .register(
                fp,
                SubArenaProfile::FirstParty,
                SubArenaQuota::FIRST_PARTY_DEFAULT,
            )
            .unwrap();
        table
            .register(
                sb,
                SubArenaProfile::Sandboxed,
                SubArenaQuota::SANDBOXED_DEFAULT,
            )
            .unwrap();

        let mut fp_slots = Vec::new();
        for i in 0..32usize {
            let s1 = table
                .run_turn(&mut session, fp, SubArenaProfile::FirstParty, |t| {
                    t.create_text("fp")
                })
                .unwrap();
            fp_slots.push(s1);
            if i % 2 == 0 {
                table
                    .run_turn(&mut session, sb, SubArenaProfile::Sandboxed, |t| {
                        t.create_text("sb")
                    })
                    .unwrap();
            }
        }
        assert!(table.slot_index_consistent(fp));
        assert!(table.slot_index_consistent(sb));

        // Remove interior slots then fail the turn -> rollback must restore every slot_pos.
        let err = table
            .run_turn(&mut session, fp, SubArenaProfile::FirstParty, |t| {
                t.remove(fp_slots[0])?;
                t.remove(fp_slots[5])?;
                t.remove(fp_slots[17])?;
                let tmp = t.create_text("ephemeral")?;
                t.remove(tmp)?;
                Err::<(), _>(CoreFault::BudgetExceeded)
            })
            .unwrap_err();
        assert_eq!(
            err,
            CoreVerdict::Refused(RefusalCause::Fault(CoreFault::BudgetExceeded))
        );
        assert!(table.slot_index_consistent(fp));
        assert_eq!(table.live_slots(fp), 32);
        for &slot in &fp_slots {
            assert_eq!(table.owner_of(slot), Some(fp));
        }

        table.slot_vec_probes = 0;
        table
            .evict_checked(&mut session, fp, SubArenaProfile::FirstParty)
            .unwrap();
        assert_eq!(
            table.slot_vec_probes, 32,
            "bulk eviction must perform exactly one O(1) indexed removal per slot"
        );
        assert!(table.slot_index_consistent(fp));
        assert_eq!(table.live_slots(fp), 0);
        assert!(table.slot_index_consistent(sb));
        assert_eq!(table.live_slots(sb), 16);
    }

    #[test]
    fn bulk_eviction_slot_probes_scale_linearly_from_512_to_2048() {
        let measure_probes = |n: usize| -> usize {
            let mut session = CoreSession::new(901);
            let mut table = SubArenaTable::default();
            let fp = SubArenaId(1);
            let other = SubArenaId(2);
            table
                .register(
                    fp,
                    SubArenaProfile::FirstParty,
                    SubArenaQuota::FIRST_PARTY_DEFAULT,
                )
                .unwrap();
            table
                .register(
                    other,
                    SubArenaProfile::FirstParty,
                    SubArenaQuota::FIRST_PARTY_DEFAULT,
                )
                .unwrap();
            for i in 0..n {
                table
                    .run_turn(&mut session, fp, SubArenaProfile::FirstParty, |t| {
                        t.create_text("a")
                    })
                    .unwrap();
                if i % 8 == 0 {
                    table
                        .run_turn(&mut session, other, SubArenaProfile::FirstParty, |t| {
                            t.create_text("b")
                        })
                        .unwrap();
                }
            }
            table.slot_vec_probes = 0;
            table
                .evict_checked(&mut session, fp, SubArenaProfile::FirstParty)
                .unwrap();
            assert_eq!(table.live_slots(fp), 0);
            assert!(table.slot_index_consistent(fp));
            assert!(table.slot_index_consistent(other));
            table.slot_vec_probes
        };

        let probes_512 = measure_probes(512);
        let probes_2048 = measure_probes(2048);
        assert_eq!(probes_512, 512);
        assert_eq!(probes_2048, 2048);
        assert_eq!(probes_2048, probes_512 * 4);
    }

    #[test]
    fn coalesced_quarantine_and_paged_usage_rollback_cleanly() {
        let mut session = CoreSession::new(902);
        let mut table = SubArenaTable::default();
        let sb = SubArenaId(1);
        table
            .register(
                sb,
                SubArenaProfile::Sandboxed,
                SubArenaQuota::SANDBOXED_DEFAULT,
            )
            .unwrap();
        let slots = table
            .run_turn(&mut session, sb, SubArenaProfile::Sandboxed, |t| {
                (0..16)
                    .map(|_| t.create_text("abcd"))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap();
        let rev = session.take_revision().unwrap();
        let ep = rev.epoch;
        drop(rev);
        session.acknowledge(ep).unwrap();
        table.advance_ack(ep);

        // Same-length edits keep bytes_used exact and roll back cleanly.
        let refused = table.run_turn(&mut session, sb, SubArenaProfile::Sandboxed, |t| {
            t.set_text(slots[0], "wxyz")?;
            assert!(t.undo.is_empty());
            t.remove(slots[1])?;
            t.remove(slots[2])?;
            t.remove(slots[3])?;
            assert_eq!(t.table.quarantined.len(), 1);
            assert_eq!(t.table.quarantined[0].count, 3);
            Err::<(), _>(CoreFault::BudgetExceeded)
        });
        assert_eq!(
            refused,
            Err(CoreVerdict::Refused(crate::RefusalCause::Fault(
                CoreFault::BudgetExceeded
            )))
        );
        assert_eq!(table.live_slots(sb), 16);
        assert_eq!(table.bytes_used(sb), 16 * 4);
        assert_eq!(table.quarantined.len(), 0);
        assert!(table.slot_index_consistent(sb));

        // Evicting 16 visible slots coalesces into a single QuarantinedBatch.
        table
            .evict_checked(&mut session, sb, SubArenaProfile::Sandboxed)
            .unwrap();
        assert_eq!(table.quarantined.len(), 1);
        assert_eq!(table.quarantined[0].count, 16);
        assert_eq!(table.aggregate_sandboxed_slots(), 16);

        let rev2 = session.take_revision().unwrap();
        let ep2 = rev2.epoch;
        drop(rev2);
        session.acknowledge(ep2).unwrap();
        table.advance_ack(ep2);
        assert!(table.quarantined.is_empty());
        assert_eq!(table.aggregate_sandboxed_slots(), 0);
    }

    #[test]
    fn a_refused_usage_page_cannot_publish_an_unowned_slot() {
        let mut session = CoreSession::new(903);
        let mut table = SubArenaTable::default();
        let arena = SubArenaId(2);
        let profile = SubArenaProfile::Sandboxed;
        table
            .register(arena, profile, SubArenaQuota::SANDBOXED_DEFAULT)
            .unwrap();
        table.slot_usage.rows.refuse_page = true;
        let result = table.run_turn(&mut session, arena, profile, |t| {
            assert_eq!(t.create_text("row"), Err(CoreFault::AllocationRefused));
            Ok(())
        });
        assert_eq!(
            result,
            Err(CoreVerdict::Refused(crate::RefusalCause::Fault(
                CoreFault::AllocationRefused
            )))
        );
        assert_eq!(session.reader().len(), 0);
        assert_eq!(table.aggregate_sandboxed_slots(), 0);
        assert!(session.take_revision().is_none());
    }
}
