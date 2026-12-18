//! The producer: the revision its consumer acknowledged, the one published since, and the next.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::sides::Diff;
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
        let mut row_count = 0usize;
        struct Count<'a>(&'a Sides, &'a mut usize);
        impl Visit for Count<'_> {
            fn side<S: Side>(&mut self) {
                *self.1 += S::of(self.0).len();
            }
        }
        each_side(&mut Count(rows, &mut row_count));
        if items.is_empty() && row_count == 0 && removals.is_empty() {
            return Ok(None);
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
                if let Some((base, _)) = held.filter(|(_, t)| *t == tables.as_ref()) {
                    // Composition can hide an edit. Even without a revision the
                    // caller replaces its projection, so keep any displayed overlay.
                    self.acknowledged = Some((base, retained(tables)));
                    self.out = None;
                } else {
                    let made = self.make(held, &tables)?;
                    self.revision = made.header.revision;
                    self.out = Some((self.revision, retained(tables), Some(made)));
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
    /// acknowledged revision. Either carries each node and row created or changed against
    /// what the consumer holds (nothing, for a whole snapshot), each node whose parent
    /// changed, each key removed, and the roots.
    fn make(&self, held: Option<(u64, &Tables)>, tables: &Tables) -> Refused<Revision> {
        let revision = (self.revision.checked_add(1))
            .ok_or("revision sequence exhausted; restart the session")?;
        let (session, generation, schema) = (self.session, self.generation, SCHEMA);
        let base = held.map_or(0, |(n, _)| n);
        let whole = u32::from(held.is_none());
        let header =
            Header { session, revision, base, schema, generation, whole, ..<_>::default() };
        let Some((_, last)) = held else {
            let items: Vec<_> = tables.items.iter().collect();
            return encode(header, &tables.roots, &items, &tables.sides, Vec::new());
        };
        let (old, new) = (placed(last), placed(tables));
        let gone = |i: &&Item| {
            new.get(&i.node.node).is_none_or(|n| n.0.node.generation != i.node.generation)
        };
        let gone: Vec<&Item> = last.items.iter().filter(gone).collect();
        let wiped: Ids = gone.iter().map(|i| i.node.node).collect();
        let removals =
            gone.iter().map(|i| Removal { key: i.node.key(), table: Table::Node as u32 });
        let upserts: Vec<&Item> = tables
            .items
            .iter()
            .filter(|i| old.get(&i.node.node) != new.get(&i.node.node))
            .collect();
        let (old, new, rows) = (&last.sides, &tables.sides, Sides::default());
        let mut diff = Diff { old, new, wiped: &wiped, rows, removals: removals.collect() };
        each_side(&mut diff);
        encode(header, &tables.roots, &upserts, &diff.rows, diff.removals)
    }
}

/// Each node's record and parent, by id.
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
