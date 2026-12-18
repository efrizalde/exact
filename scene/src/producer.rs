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
        let same_tree = last.roots == tables.roots && last.items == tables.items;
        let mut rev = if same_tree {
            Revision { header, ..Revision::default() }
        } else {
            let (upserts, removals) = diff_items(last, tables);
            encode_nodes_only(header, &tables.roots, upserts.iter().copied(), removals)?
        };
        // Preserve removal order on the wire. Only the membership index needs sorting.
        let mut wiped: Vec<u32> = rev.removals.iter().map(|r| r.key as u32).collect();
        wiped.sort_unstable();
        let mut diff = DiffEncode {
            old: &last.sides,
            new: &tables.sides,
            wiped: &wiped,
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

/// Compute node upserts and removals in walk order.
fn diff_items<'a>(last: &'a Tables, tables: &'a Tables) -> (Vec<&'a Item>, Vec<Removal>) {
    let mut old_idx = IdMap::<u32, usize>::default();
    let mut new_idx = IdMap::<u32, usize>::default();
    #[cfg(not(exact_core_no_std))]
    {
        old_idx.reserve(last.items.len());
        new_idx.reserve(tables.items.len());
    }
    let mut duplicate = false;
    for (idx, item) in last.items.iter().enumerate() {
        duplicate |= old_idx.insert(item.node.node, idx).is_some();
    }
    for (idx, item) in tables.items.iter().enumerate() {
        duplicate |= new_idx.insert(item.node.node, idx).is_some();
    }
    if duplicate {
        return diff_items_placed(last, tables);
    }
    let mut removals = Vec::with_capacity(last.items.len().saturating_sub(tables.items.len()));
    let mut parent_diff = IdMap::<u32, (Option<u32>, Option<u32>)>::default();
    for old_item in &last.items {
        let id = old_item.node.node;
        match new_idx.get(&id) {
            Some(&ni) if tables.items[ni].node.generation == old_item.node.generation => {
                let new_item = &tables.items[ni];
                if old_item.children != new_item.children {
                    let mut old_c = old_item.children.as_slice();
                    let mut new_c = new_item.children.as_slice();
                    let prefix = old_c.iter().zip(new_c).take_while(|(a, b)| a == b).count();
                    old_c = &old_c[prefix..];
                    new_c = &new_c[prefix..];
                    let suffix = old_c
                        .iter()
                        .rev()
                        .zip(new_c.iter().rev())
                        .take_while(|(a, b)| a == b)
                        .count();
                    old_c = &old_c[..old_c.len() - suffix];
                    new_c = &new_c[..new_c.len() - suffix];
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
    for new_item in &tables.items {
        let id = new_item.node.node;
        let is_fresh = old_idx
            .get(&id)
            .is_none_or(|&oi| last.items[oi].node.generation != new_item.node.generation);
        if is_fresh {
            for &c in &new_item.children {
                if old_idx.contains_key(&c) {
                    parent_diff.entry(c).or_default().1 = Some(id);
                }
            }
        }
    }
    let mut upserts = Vec::new();
    for new_item in &tables.items {
        let id = new_item.node.node;
        let changed = match old_idx.get(&id) {
            None => true,
            Some(&oi) => {
                &last.items[oi] != new_item
                    || parent_diff.get(&id).is_some_and(|&(op, np)| op != np)
            }
        };
        if changed {
            upserts.push(new_item);
        }
    }
    (upserts, removals)
}

#[cold]
fn diff_items_placed<'a>(last: &'a Tables, tables: &'a Tables) -> (Vec<&'a Item>, Vec<Removal>) {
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
