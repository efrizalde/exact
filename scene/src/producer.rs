//! The producer: the revision its consumer acknowledged, the one published since, and the next.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::sides::DiffEncode;
use crate::snapshot::IdMap;
use crate::*;
use alloc::borrow::Cow;

/// Makes each revision against the last one its consumer acknowledged, and publishes nothing
/// new while one is in flight: what changes meanwhile coalesces into one change, made when the
/// acknowledgement arrives. A revision published and not taken is replaced by the next.
#[derive(Debug)]
pub struct Producer {
    pub(crate) session: u64,
    /// The revision [`Producer::walked`] took last.
    pub(crate) walked: Snapshot,
    pub(crate) generation: u32,
    pub(crate) revision: u64,
    /// The revision can be based on tables retained by the caller's projection.
    pub(crate) acknowledged: Option<(u64, Option<Tables>)>,
    /// The revision published since, with the revision itself until it is taken.
    pub(crate) out: Option<(u64, Option<Tables>, Option<Revision>)>,
    /// The newest walk while a revision is in flight.
    pub(crate) pending: Option<Tables>,
}

impl Producer {
    /// The producer of one session's document generation; its first revision is whole.
    pub fn new(session: u64, generation: u32) -> Refused<Self> {
        if session == 0 || generation == 0 {
            return Err("session or generation is zero; supply nonzero identities".into());
        }
        let (revision, acknowledged, out, pending) = (0, None, None, None);
        Ok(Self {
            session,
            generation,
            revision,
            acknowledged,
            out,
            pending,
            walked: Snapshot::default(),
        })
    }

    /// The immutable snapshot of the latest walked revision, including one in flight.
    pub fn snapshot(&self) -> &Snapshot {
        &self.walked
    }

    /// [`Producer::next`], holding what it takes as [`Producer::snapshot`]. A revision the
    /// snapshot refuses is not taken, so none is in flight and the next walk replaces it.
    pub fn walked(&mut self, tables: Tables) -> Refused<Option<Revision>> {
        self.walked_from(None, tables)
    }

    /// Compare a whole walk with the last projection when the caller owns the base.
    pub fn walked_from(
        &mut self,
        projection: Option<&Tables>,
        tables: Tables,
    ) -> Refused<Option<Revision>> {
        self.walk_projection(projection, Cow::Owned(tables))
    }

    /// The caller keeps borrowed tables as the next comparison base. An owned
    /// overlay can differ from that projection and stays with the producer.
    pub fn walk_projection(
        &mut self,
        projection: Option<&Tables>,
        tables: Cow<'_, Tables>,
    ) -> Refused<Option<Revision>> {
        self.offer_from(projection, tables)?;
        if let Some((_, _, Some(r))) = &self.out {
            self.walked.apply(r)?;
        }
        Ok(self.take())
    }

    /// Offer a fresh walk and take what that publishes, for a caller that hands each revision
    /// to its consumer as it gets it. None while one is in flight or when nothing changed.
    pub fn next(&mut self, tables: Tables) -> Refused<Option<Revision>> {
        self.offer(tables)?;
        Ok(self.take())
    }

    /// The revision published and not yet taken; it is in flight from now on.
    pub fn take(&mut self) -> Option<Revision> {
        self.out.as_mut().and_then(|o| o.2.take())
    }

    /// Whether a delta can be published directly against an acknowledged base with nothing in flight.
    pub fn based(&self) -> bool {
        self.acknowledged.is_some() && self.out.is_none()
    }

    fn encode_delta(
        &self,
        roots: &[u32],
        items: &[&Item],
        rows: &Sides,
        removals: Vec<Removal>,
    ) -> Refused<Option<Revision>> {
        if !self.based() {
            return Err("publish_delta needs an acknowledged base with nothing in flight".into());
        }
        if items.is_empty() && removals.is_empty() {
            struct AnySide<'a>(&'a Sides, bool);
            impl Visit for AnySide<'_> {
                fn side<S: Side>(&mut self) {
                    if !self.1 && !S::of(self.0).is_empty() {
                        self.1 = true;
                    }
                }
            }
            let mut any = AnySide(rows, false);
            each_side(&mut any);
            if !any.1 {
                return Ok(None);
            }
        }
        let base = self.acknowledged.as_ref().map_or(0, |(r, _)| *r);
        let revision = (self.revision.checked_add(1))
            .ok_or("revision sequence exhausted; restart the session")?;
        let header = Header {
            session: self.session,
            revision,
            base,
            schema: SCHEMA,
            generation: self.generation,
            whole: 0,
            ..<_>::default()
        };
        encode(header, roots, items, rows, removals).map(Some)
    }

    fn commit_delta(&mut self, made: Revision, tables: Option<Tables>) -> Option<Revision> {
        self.revision = made.header.revision;
        self.out = Some((self.revision, tables, None));
        Some(made)
    }

    /// Borrow the staged items only for encoding. Validate the resulting
    /// revision before moving the same items and rows into the projection,
    /// which owns the sole base for subsequent comparisons.
    #[cfg(any(exact_native, test))]
    pub fn publish_projected_delta<P: AsRef<Tables>, D>(
        &mut self,
        projection: &mut P,
        mut staged: D,
        parts: impl FnOnce(&mut D) -> (Vec<&Item>, Sides, Vec<Removal>),
        attach_replaces: impl FnOnce(&P, &mut Revision),
        install: impl FnOnce(&mut P, D, Sides, &[Removal]) -> Refusal,
    ) -> Refused<Option<Revision>> {
        let (items, rows, removals) = parts(&mut staged);
        let roots = &projection.as_ref().roots;
        let Some(mut made) = self.encode_delta(roots, &items, &rows, removals)? else {
            return Ok(None);
        };
        attach_replaces(projection, &mut made);
        self.walked.apply(&made)?;
        install(projection, staged, rows, &made.removals)?;
        Ok(self.commit_delta(made, None))
    }

    /// Publish an already-constructed incremental delta directly against the acknowledged base
    /// without rebuilding full-scene `placed()` maps (`LLP 1250.003` D1).
    /// Callers may invoke `attach_replaces` on the encoded revision before applying it to `walked`
    /// and pass `next_tables` produced only after encoding and validation succeed.
    pub fn publish_delta_with<F, T>(
        &mut self,
        roots: &[u32],
        items: &[&Item],
        rows: &Sides,
        removals: Vec<Removal>,
        attach_replaces: F,
        build_next_tables: T,
    ) -> Refused<Option<Revision>>
    where
        F: FnOnce(&Tables, &mut Revision),
        T: FnOnce() -> Refused<Tables>,
    {
        let Some(mut made) = self.encode_delta(roots, items, rows, removals)? else {
            return Ok(None);
        };
        attach_replaces(
            self.acknowledged_tables().ok_or("restore the projected base before publishing")?,
            &mut made,
        );
        self.walked.apply(&made)?;
        let next = build_next_tables()?;
        Ok(self.commit_delta(made, Some(next)))
    }

    /// Publish an incremental delta and mutate the acknowledged `Tables` in place without
    /// cloning the entire `Tables` set (`O(changed)` instead of `O(total)`).
    pub fn publish_delta_in_place<F, U>(
        &mut self,
        roots: &[u32],
        items: &[&Item],
        rows: &Sides,
        removals: Vec<Removal>,
        attach_replaces: F,
        update_tables: U,
    ) -> Refused<Option<Revision>>
    where
        F: FnOnce(&Tables, &mut Revision),
        U: FnOnce(&mut Tables),
    {
        let Some(mut made) = self.encode_delta(roots, items, rows, removals)? else {
            return Ok(None);
        };
        attach_replaces(
            self.acknowledged_tables().ok_or("restore the projected base before publishing")?,
            &mut made,
        );
        self.walked.apply(&made)?;
        let mut tables = self.take_acknowledged_tables().expect("the checked base");
        update_tables(&mut tables);
        Ok(self.commit_delta(made, Some(tables)))
    }

    pub fn publish_delta(
        &mut self,
        roots: &[u32],
        items: &[&Item],
        rows: &Sides,
        removals: Vec<Removal>,
        replaces: Vec<Replace>,
        next_tables: Tables,
    ) -> Refused<Option<Revision>> {
        self.publish_delta_with(
            roots,
            items,
            rows,
            removals,
            |_, made| made.replaces = replaces,
            || Ok(next_tables),
        )
    }

    /// Mutable access to the acknowledged `Tables` when `self.based()` is true so `walk_native`
    /// can take ownership without cloning the entire table set (`LLP 1250.003` D1).
    pub fn take_acknowledged_tables(&mut self) -> Option<Tables> {
        if !self.based() {
            return None;
        }
        self.acknowledged.as_mut()?.1.take()
    }

    /// Restore `Tables` back to `self.acknowledged` if a direct delta attempt falls back or refuses.
    pub fn restore_acknowledged_tables(&mut self, tables: Tables) {
        if let Some((_, slot)) = self.acknowledged.as_mut() {
            *slot = Some(tables);
        }
    }

    /// A fresh walk. With a revision in flight it waits for the acknowledgement; otherwise it
    /// is published, replacing a revision not taken. Nothing changed publishes nothing.
    pub fn offer(&mut self, tables: Tables) -> Refusal {
        self.offer_from(None, Cow::Owned(tables))
    }

    fn offer_from(&mut self, projection: Option<&Tables>, tables: Cow<'_, Tables>) -> Refusal {
        fn retained(tables: Cow<'_, Tables>) -> Option<Tables> {
            match tables {
                Cow::Borrowed(_) => None,
                Cow::Owned(tables) => Some(tables),
            }
        }
        match &mut self.out {
            Some((_, held, None)) => {
                // The queued walk can outlive the caller's projection. Keep its base
                // once, when the first walk arrives behind a projected change.
                held.get_or_insert_with(|| self.walked.tables());
                self.pending = Some(tables.into_owned());
            }
            Some((_, Some(t), _)) if t == tables.as_ref() => {}
            _ => {
                let held = match &self.acknowledged {
                    None => None,
                    Some((base, owned)) => Some((
                        *base,
                        owned
                            .as_ref()
                            .or(projection)
                            .ok_or("supply the last projection for this walk")?,
                    )),
                };
                match self.make_if_changed(held, &tables)? {
                    None => {
                        let (base, _) = held.expect("an unchanged walk has an acknowledged base");
                        // Composition can hide an edit. Even without a revision the
                        // caller replaces its projection, so keep any displayed overlay.
                        self.acknowledged = Some((base, retained(tables)));
                        self.out = None;
                    }
                    Some(mut made) => {
                        self.revision = self
                            .revision
                            .checked_add(1)
                            .ok_or("revision sequence exhausted; restart the session")?;
                        made.header.revision = self.revision;
                        self.out = Some((self.revision, retained(tables), Some(made)));
                    }
                }
            }
        }
        Ok(())
    }

    /// The consumer presented `ack.revision`, the one in flight; later changes are made
    /// against it, starting with what changed meanwhile.
    pub fn acknowledge(&mut self, ack: &Acknowledgement) -> Refusal {
        if (ack.session, ack.generation) != (self.session, self.generation) {
            return Err("an acknowledgement from another session; restart that consumer".into());
        }
        let (n, at) = (ack.revision, self.acknowledged.as_ref().map_or(0, |a| a.0));
        let refuse = |why| Err(format!("revision {n} {why}; acknowledge the revision presented"));
        match &self.out {
            _ if n == at && at != 0 => return Ok(()),
            Some((r, _, None)) if *r == n => {}
            Some((r, ..)) if *r == n => return refuse("was published but not taken"),
            _ if n > at && n <= self.revision => return refuse("was replaced before it was taken"),
            _ => return refuse("was not published since the acknowledged one"),
        }
        self.acknowledged = self.out.take().map(|(r, t, _)| (r, t));
        self.pending.take().map_or(Ok(()), |t| self.offer(t))
    }

    /// The consumer refused a revision: the next is whole, even if nothing changed.
    pub fn refused(&mut self) {
        (self.acknowledged, self.out, self.pending) = (None, None, None);
    }

    /// A revision of `tables`: whole until one is acknowledged, else a change against the
    /// acknowledged revision, or `None` when nothing changed. Either carries each node and row
    /// created or changed against what the consumer holds (nothing, for a whole snapshot),
    /// each node whose parent changed, each key removed, and the roots.
    fn make_if_changed(
        &self,
        held: Option<(u64, &Tables)>,
        tables: &Tables,
    ) -> Refused<Option<Revision>> {
        let (session, generation, schema) = (self.session, self.generation, SCHEMA);
        let base = held.map_or(0, |(n, _)| n);
        let whole = u32::from(held.is_none());
        let header = Header { session, base, schema, generation, whole, ..<_>::default() };
        let Some((_, last)) = held else {
            return encode_iter(
                header,
                &tables.roots,
                tables.items.iter(),
                &tables.sides,
                Vec::new(),
            )
            .map(Some);
        };
        let tree_diff = diff_items_fast(last, tables);
        let same_tree = tree_diff.is_none();
        let mut rev = match tree_diff {
            None => Revision { header, ..Revision::default() },
            Some((upserts, removals)) => {
                encode_nodes_only(header, &tables.roots, upserts.iter().copied(), removals)?
            }
        };
        // Preserve removal order on the wire. Only the membership index needs sorting.
        let mut wiped: Vec<u32> = rev.removals.iter().map(|r| r.key as u32).collect();
        if !wiped.is_sorted() {
            wiped.sort_unstable();
        }
        let wiped_runs = sides::collect_runs(&wiped);
        let mut diff = DiffEncode {
            old: &last.sides,
            new: &tables.sides,
            wiped_runs: &wiped_runs,
            revision: &mut rev,
            result: Ok(()),
        };
        each_side(&mut diff);
        diff.result?;
        if same_tree {
            if rev.header.tables == 0 {
                return Ok(None);
            }
            rev.header.roots = len32(tables.roots.len())?;
            rev.children.extend_from_slice(&tables.roots);
        }
        Ok(Some(rev))
    }
}

type ItemDiff<'a> = (Vec<&'a Item>, Vec<Removal>);

/// Omit the tree only when both the roots and the walk are unchanged.
fn diff_items_fast<'a>(last: &Tables, tables: &'a Tables) -> Option<ItemDiff<'a>> {
    let (old, new) = (&last.items, &tables.items);
    if last.roots == tables.roots {
        let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        if prefix == old.len() && prefix == new.len() {
            return None;
        }
        if let Some(diff) = local_edits(old, new, prefix) {
            return Some(diff);
        }
    }
    Some(diff_items(last, tables))
}

/// Avoid both indexes for field edits and a single insertion or deletion in
/// preorder. A changed edge to a retained child can be a move. Let the indexed
/// diff find its old and new parents, even if the child's own record is equal.
fn local_edits<'a>(old: &[Item], new: &'a [Item], prefix: usize) -> Option<ItemDiff<'a>> {
    const LIMIT: usize = 16;
    if old.len().abs_diff(new.len()) > LIMIT {
        return None;
    }
    let (a, b) = (&old[prefix..], &new[prefix..]);
    let suffix = if a.len() == b.len() {
        0
    } else {
        a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| a == b).count()
    };
    let common = a.len().min(b.len()) - suffix;
    let removed = &a[common..a.len() - suffix];
    let inserted = &b[common..b.len() - suffix];
    let extra = if removed.is_empty() { inserted } else { removed };
    let mut ids = [0; LIMIT];
    let mut count = 0;
    let mut record = |id| {
        if count == LIMIT || ids[..count].contains(&id) {
            return None;
        }
        ids[count] = id;
        count += 1;
        Some(())
    };
    let retained = |id: &u32| !extra.iter().any(|i| i.node.node == *id);
    for item in extra {
        record(item.node.node)?;
        if item.children.iter().any(retained) {
            return None;
        }
    }
    let mut upserts = Vec::new();
    for (before, after) in a[..common].iter().zip(&b[..common]) {
        if before == after {
            continue;
        }
        if before.node.key() != after.node.key() {
            return None;
        }
        record(after.node.node)?;
        if before.children != after.children {
            let (left, right) = stripped_diff_slices(&before.children, &after.children);
            if left.iter().chain(right).any(retained) {
                return None;
            }
        }
        upserts.push(after);
    }
    // The longer walk includes every touched id. An extra occurrence outside
    // the edit needs the same duplicate handling as a whole comparison.
    let longer = if old.len() > new.len() { old } else { new };
    if longer.iter().filter(|i| ids[..count].contains(&i.node.node)).count() != count {
        return None;
    }
    upserts.extend(inserted);
    let removals = removed.iter().map(|i| Removal::new(i.node.key(), Table::Node as u32)).collect();
    Some((upserts, removals))
}

#[inline]
fn stripped_diff_slices<'a>(old: &'a [u32], new: &'a [u32]) -> (&'a [u32], &'a [u32]) {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let old = &old[prefix..];
    let new = &new[prefix..];
    let suffix = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
    (&old[..old.len() - suffix], &new[..new.len() - suffix])
}

/// Compute node upserts and removals in walk order.
fn diff_items<'a>(last: &Tables, tables: &'a Tables) -> ItemDiff<'a> {
    let mut old_idx = IdMap::<u32, u32>::default();
    let mut new_idx = IdMap::<u32, u32>::default();
    #[cfg(not(exact_core_no_std))]
    {
        old_idx.reserve(last.items.len());
        new_idx.reserve(tables.items.len());
    }
    let mut duplicate = false;
    for (idx, item) in last.items.iter().enumerate() {
        duplicate |= old_idx.insert(item.node.node, idx as u32).is_some();
    }
    let mut old_for_new = Vec::with_capacity(tables.items.len());
    for (idx, item) in tables.items.iter().enumerate() {
        duplicate |= new_idx.insert(item.node.node, idx as u32).is_some();
        old_for_new.push(old_idx.get(&item.node.node).copied().unwrap_or(u32::MAX));
    }
    if duplicate {
        return diff_items_placed(last, tables);
    }
    let mut removals = Vec::with_capacity(last.items.len().saturating_sub(tables.items.len()));
    let mut parent_diff = IdMap::<u32, (Option<u32>, Option<u32>)>::default();
    let mut child_diff = vec![false; tables.items.len()];
    for old_item in &last.items {
        let id = old_item.node.node;
        match new_idx.get(&id) {
            Some(&ni) if tables.items[ni as usize].node.generation == old_item.node.generation => {
                let new_item = &tables.items[ni as usize];
                if old_item.children != new_item.children {
                    child_diff[ni as usize] = true;
                    let (old_c, new_c) =
                        stripped_diff_slices(&old_item.children, &new_item.children);
                    for &c in old_c {
                        if new_idx.contains_key(&c) {
                            parent_diff.entry(c).or_default().0 = Some(id);
                        }
                    }
                    for &c in new_c {
                        parent_diff.entry(c).or_default().1 = Some(id);
                    }
                }
            }
            _ => {
                removals.push(Removal { key: old_item.node.key(), table: Table::Node as u32 });
                for &c in &old_item.children {
                    if new_idx.contains_key(&c) {
                        parent_diff.entry(c).or_default().0 = Some(id);
                    }
                }
            }
        }
    }
    for (ni, new_item) in tables.items.iter().enumerate() {
        let oi = old_for_new[ni];
        let is_fresh =
            oi == u32::MAX || last.items[oi as usize].node.generation != new_item.node.generation;
        if is_fresh {
            for &c in &new_item.children {
                if old_idx.contains_key(&c) {
                    parent_diff.entry(c).or_default().1 = Some(new_item.node.node);
                }
            }
        }
    }
    let mut upserts = Vec::with_capacity(tables.items.len().min(removals.len() + 64));
    let has_parent_diff = !parent_diff.is_empty();
    for (ni, new_item) in tables.items.iter().enumerate() {
        let oi = old_for_new[ni];
        let changed = oi == u32::MAX
            || child_diff[ni]
            || last.items[oi as usize].node != new_item.node
            || (has_parent_diff
                && parent_diff.get(&new_item.node.node).is_some_and(|&(op, np)| op != np));
        if changed {
            upserts.push(new_item);
        }
    }
    (upserts, removals)
}

#[cold]
fn diff_items_placed<'a>(last: &Tables, tables: &'a Tables) -> ItemDiff<'a> {
    let (old, new) = (placed(last), placed(tables));
    let removals = last
        .items
        .iter()
        .filter(|i| new.get(&i.node.node).is_none_or(|n| n.0.node.generation != i.node.generation))
        .map(|i| Removal { key: i.node.key(), table: Table::Node as u32 })
        .collect();
    let upserts: Vec<&Item> =
        tables.items.iter().filter(|i| old.get(&i.node.node) != new.get(&i.node.node)).collect();
    (upserts, removals)
}

/// Each node's record and parent, by id.
#[cold]
fn placed(t: &Tables) -> IdMap<u32, (&Item, Option<u32>)> {
    let parents = t.items.iter().flat_map(|i| i.children.iter().map(|&c| (c, i.node.node)));
    let parents: IdMap<u32, u32> = parents.collect();
    t.items.iter().map(|i| (i.node.node, (i, parents.get(&i.node.node).copied()))).collect()
}

impl Producer {
    /// Publish an unchanged scene for an effect ordered by presentation.
    #[doc(hidden)]
    pub fn effect_revision(&mut self) -> Refused<Revision> {
        let Some((base, tables)) = &mut self.acknowledged else {
            return Err("publish a whole scene before its effect".into());
        };
        if self.out.is_some() {
            return Err("acknowledge the revision in flight before publishing its successor".into());
        }
        let revision = effect_revision(&self.walked, *base)?;
        let number = revision.header.revision;
        self.walked.header = revision.header;
        self.revision = number;
        self.out = Some((number, core::mem::take(tables), None));
        Ok(revision)
    }
}

pub(super) fn effect_revision(shown: &Snapshot, base: u64) -> Refused<Revision> {
    let revision = base.checked_add(1).ok_or("revision sequence exhausted; restart the session")?;
    let header = Header { revision, base, whole: 0, tables: 0, ..shown.header };
    encode(header, &shown.roots, &[], &Sides::default(), vec![])
}

#[cfg(exact_native)]
impl Producer {
    #[doc(hidden)]
    pub fn generation(&self) -> u32 {
        self.generation
    }
}

#[cfg(exact_native)]
impl Producer {
    /// The last revision that the consumer confirmed, if it still has a base.
    #[doc(hidden)]
    pub fn acknowledged_revision(&self) -> u64 {
        self.acknowledged.as_ref().map_or(0, |(revision, _)| *revision)
    }
}

impl Producer {
    /// The acknowledged tables when the producer owns them.
    #[doc(hidden)]
    pub fn acknowledged_tables(&self) -> Option<&Tables> {
        self.acknowledged.as_ref()?.1.as_ref()
    }

    #[doc(hidden)]
    pub fn session(&self) -> u64 {
        self.session
    }
}

impl Producer {
    #[doc(hidden)]
    #[cfg(exact_native)]
    pub fn restart_generation(&mut self, generation: u32) {
        self.generation = generation;
        self.walked = Snapshot::default();
    }
}
