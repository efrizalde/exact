//! Reconcile a declared forest through the same keyed receipts at every parent.
use super::{
    instances::Instances,
    text::{field, Row},
    *,
};
use crate::scene_delta::Field;
#[path = "siblings.rs"]
mod siblings;
pub use siblings::{Siblings, Subscriptions};

/// Two-level sparse page table mapping `u32` IDs to `T` in O(1).
pub struct Paged<T: Copy> {
    pages: Vec<Option<alloc::boxed::Box<[T; 256]>>>,
    empty: T,
}

impl<T: Copy> Paged<T> {
    pub fn new(empty: T) -> Self {
        Self {
            pages: Vec::new(),
            empty,
        }
    }

    #[inline]
    pub fn get(&self, id: u32) -> T {
        self.pages
            .get((id >> 8) as usize)
            .and_then(|p| p.as_deref())
            .map_or(self.empty, |p| p[(id & 255) as usize])
    }

    pub fn insert(&mut self, id: u32, val: T) {
        let page = (id >> 8) as usize;
        if page >= self.pages.len() {
            self.pages.resize_with(page + 1, || None);
        }
        let empty = self.empty;
        let slot = self.pages[page].get_or_insert_with(|| alloc::boxed::Box::new([empty; 256]));
        slot[(id & 255) as usize] = val;
    }
}

impl<T: Copy> Paged<Option<T>> {
    pub fn get_or_try_insert<E>(
        &mut self,
        id: u32,
        read: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        if let Some(value) = self.get(id) {
            return Ok(value);
        }
        let value = read()?;
        self.insert(id, Some(value));
        Ok(value)
    }
}

/// Sparse `u32`-keyed store backed by [`Paged`] indices and a dense vector.
pub struct Sparse<T> {
    index: Paged<u32>,
    entries: Vec<T>,
}

impl<T> Default for Sparse<T> {
    fn default() -> Self {
        Self {
            index: Paged::new(u32::MAX),
            entries: Vec::new(),
        }
    }
}

impl<T> Sparse<T> {
    #[inline]
    pub fn get(&self, id: u32) -> Option<&T> {
        let idx = self.index.get(id);
        (idx != u32::MAX).then(|| &self.entries[idx as usize])
    }

    pub fn get_or_try_insert<E>(
        &mut self,
        id: u32,
        read: impl FnOnce() -> Result<T, E>,
    ) -> Result<&T, E> {
        let idx = self.index.get(id);
        if idx != u32::MAX {
            return Ok(&self.entries[idx as usize]);
        }
        self.insert(id, read()?);
        Ok(self.entries.last().unwrap())
    }

    fn insert(&mut self, id: u32, val: T) {
        let idx = self.entries.len() as u32;
        self.entries.push(val);
        self.index.insert(id, idx);
    }
}

#[derive(Clone, Copy)]
pub struct FieldRun {
    chunk: u32,
    start: u32,
    len: u32,
    stored: u32,
    kind: LayoutKind,
}

#[derive(Clone, Copy)]
pub struct FieldEntry<B> {
    pub field: Field,
    pub binding: B,
    pub body: u32,
}

/// The fields of each visited declaration stay together across remounts.
pub struct Declarations<B> {
    entries: Sparse<FieldRun>,
    chunks: Vec<Vec<FieldEntry<B>>>,
    scratch: Vec<(Field, B)>,
}

impl<B> Default for Declarations<B> {
    fn default() -> Self {
        Self {
            entries: Sparse::default(),
            chunks: Vec::new(),
            scratch: Vec::new(),
        }
    }
}

impl<B: Copy> Declarations<B> {
    pub fn resolve<E>(
        &mut self,
        id: u32,
        read: impl FnOnce(&mut Vec<(Field, B)>) -> Result<LayoutKind, E>,
        mut lower: impl FnMut(B) -> Result<u32, E>,
    ) -> Result<FieldRun, E> {
        if let Some(&entry) = self.entries.get(id) {
            return Ok(entry);
        }
        self.scratch.clear();
        let kind = read(&mut self.scratch)?;
        let len = self.scratch.len();
        let mut entry = FieldRun {
            chunk: 0,
            start: 0,
            len: len as u32,
            stored: 0,
            kind,
        };
        if len != 0 {
            let last = self.chunks.last();
            if last.is_none_or(|c| c.capacity() - c.len() < len) {
                // Small forests start small. An oversized declaration gets a whole chunk.
                let capacity = last.map_or(32, |c| (2 * c.capacity()).min(4096));
                self.chunks.push(Vec::with_capacity(capacity.max(len)));
            }
            entry.chunk = self.chunks.len() as u32 - 1;
            let chunk = self.chunks.last_mut().unwrap();
            entry.start = chunk.len() as u32;
            for &(field, binding) in &self.scratch {
                let body = lower(binding).inspect_err(|_| chunk.truncate(entry.start as usize))?;
                entry.stored += u32::from(!field.unsets_on_refusal());
                chunk.push(FieldEntry {
                    field,
                    binding,
                    body,
                });
            }
        }
        self.entries.insert(id, entry);
        Ok(entry)
    }

    pub fn fields(&self, entry: FieldRun) -> &[FieldEntry<B>] {
        if entry.len == 0 {
            return &[];
        }
        let start = entry.start as usize;
        &self.chunks[entry.chunk as usize][start..start + entry.len as usize]
    }

    pub fn evaluate<V, E>(
        &self,
        entry: FieldRun,
        id: u32,
        key: String,
        mut evaluate: impl FnMut(FieldEntry<B>) -> Result<Option<V>, E>,
    ) -> Result<Node<V>, E> {
        let mut row = Row {
            key,
            text: None,
            test_id: None,
        };
        let mut fields = Vec::with_capacity(entry.stored as usize);
        for &binding in self.fields(entry) {
            let value = evaluate(binding)?;
            match binding.field {
                Field::Text => row.text = value,
                Field::String(crate::scene_delta::StringProperty::TestId) => row.test_id = value,
                f => fields.push((f, value)),
            }
        }
        Ok(Node {
            row,
            declaration: id,
            kind: entry.kind,
            fields,
            children: Vec::new(),
        })
    }
}

#[derive(Clone)]
pub struct Node<V> {
    pub row: Row<V>,
    pub declaration: u32,
    pub kind: LayoutKind,
    pub fields: Vec<(Field, Option<V>)>,
    pub children: Vec<Node<V>>,
}
pub fn attach(turn: &mut Turn<'_>, parent: SlotId) -> Result<(), CoreFault> {
    const SCHEMA: RowSchema = RowSchema {
        desc: TypeDesc {
            tag: 2,
            version: 1,
            fields: &[
                field(0, WireKind::Utf8),
                field(1, WireKind::Utf8),
                field(2, WireKind::Bool),
                field(3, WireKind::Utf8),
                field(4, WireKind::Bool),
                field(5, WireKind::U32),
                field(6, WireKind::U32),
            ],
        },
        key_field: 0,
    };
    turn.mount_collection(
        parent,
        SCHEMA,
        RowBinding {
            text_field: 1,
            named_text: true,
            render_with_position: None,
            declared_kind: Some(6),
        },
    )
}
/// One row's change at a keyed parent, for [`place`]: positions are those of the
/// collection as the edits before it leave it.
pub enum Placed<V> {
    Delete(SlotId),
    Move { id: SlotId, to: u32 },
    Insert { at: u32, node: Node<V> },
    Update { id: SlotId, node: Node<V> },
}
fn take_fields<V>(node: &mut Node<V>, text: fn(&V) -> &str) -> Vec<Scalar> {
    Row {
        key: core::mem::take(&mut node.row.key),
        text: node.row.text.take(),
        test_id: node.row.test_id.take(),
    }
    .fields(
        text,
        [Scalar::U32(node.declaration), Scalar::U32(node.kind as u32)],
    )
}
// Validate shape and identity for the entire batch before calling the text
// projection. Mixed receipts still have to follow intermediate live sets.
fn apply_labels<V>(
    turn: &mut Turn<'_>,
    parent: SlotId,
    edits: &mut [Placed<V>],
    text: fn(&V) -> &str,
) -> Result<bool, CoreFault> {
    let Some(current) = turn.collection(parent) else {
        return Ok(false);
    };
    if current.binding.declared_kind.is_none()
        || !edits.iter().all(|edit| {
            let Placed::Update { id, node } = edit else {
                return false;
            };
            let Some(KeyedRow {
                fields: RowFields::Declared(row),
                ..
            }) = current.row(*id)
            else {
                return false;
            };
            node.row.text.is_some()
                && turn.session.arena.contains(*id)
                && node.row.test_id.is_none()
                && row.has_text()
                && !row.has_test_id()
                && row.test_id.is_none()
                && node.declaration == row.declaration
                && node.kind as u32 == row.kind
                && matches!(&row.key,Scalar::Utf8(key) if *key==node.row.key)
        })
    {
        return Ok(false);
    }
    // Compare against the original receipt, including repeated IDs. A change
    // can become redundant after an earlier update to the same slot.
    let mut changes = Vec::with_capacity(edits.len());
    for edit in edits {
        let Placed::Update { id, node } = edit else {
            unreachable!()
        };
        let value = text(node.row.text.as_ref().unwrap());
        if !current
            .row(*id)
            .unwrap()
            .with_text_field(1, |s| s == value)?
        {
            changes.push((*id, core::mem::take(&mut node.row.key), value));
        }
    }
    if changes.is_empty() {
        return Ok(true);
    }
    let base = current.base();
    turn.stage(|s| {
        if !s.arena.contains(parent)
            || s.collection(parent).map(KeyedCollection::base) != Some(base)
        {
            return Err(CoreFault::StaleBase);
        }
        if changes.iter().any(|(_, _, v)| v.len() > u32::MAX as usize) {
            return Err(CoreFault::TypeMismatch);
        }
        s.begin_keyed(base)
    })?;
    for (id, key, value) in changes {
        let c = turn.session.keyed.get(parent).unwrap();
        let RowFields::Declared(row) = &c.row(id).unwrap().fields else {
            unreachable!()
        };
        if row.text_eq(value) {
            continue;
        }
        let (declaration, kind) = (row.declaration, row.kind);
        turn.set_text(id, value)?;
        let text = if value.is_empty() {
            None
        } else {
            Some(
                turn.session
                    .current_text(id)
                    .expect("set_text stages the value for a live slot")
                    .clone(),
            )
        };
        let fields = RowFields::Declared(Rc::new(DeclaredRow {
            key: Scalar::Utf8(key),
            text,
            test_id: None,
            declaration,
            kind,
            flags: ROW_HAS_TEXT,
            expanded: Default::default(),
        }));
        let c = turn.session.keyed.edit(parent);
        c.rows.get_mut(id.bits()).unwrap().fields = fields;
        #[cfg(debug_assertions)]
        {
            c.visits += 1;
        }
    }
    Ok(true)
}
type Fields<V> = Vec<(Field, Option<V>)>;
/// Whether a field's value as a row's cache holds it is the value rendered again, as the
/// retained bytes compare: a number that is not one is the same number where its bits are.
pub type Same<V> = fn(&V, &V) -> bool;

/// Reconcile only the rows `edits` name at a mounted keyed parent: their order edits in one
/// receipt, then each inserted or updated row's fields and children. Every other row of
/// the parent is left unvisited. Returns the inserted rows' slots, in edit order.
pub fn place<V: Clone>(
    turn: &mut Turn<'_>,
    parent: SlotId,
    edits: Vec<Placed<V>>,
    previous: &Instances<V>,
    next: &mut Instances<V>,
    text: fn(&V) -> &str,
    same: Same<V>,
    publish: impl Fn(Field, &mut Turn<'_>, SlotId, Option<&V>) -> Result<(), CoreFault> + Copy,
) -> Result<Vec<SlotId>, CoreFault> {
    place_with(
        turn,
        parent,
        edits,
        previous,
        next,
        text,
        same,
        publish,
        None::<fn(&str, SlotId) -> bool>,
    )
}

pub fn place_with<V: Clone>(
    turn: &mut Turn<'_>,
    parent: SlotId,
    mut edits: Vec<Placed<V>>,
    previous: &Instances<V>,
    next: &mut Instances<V>,
    text: fn(&V) -> &str,
    same: Same<V>,
    publish: impl Fn(Field, &mut Turn<'_>, SlotId, Option<&V>) -> Result<(), CoreFault> + Copy,
    mut owned: Option<impl FnMut(&str, SlotId) -> bool>,
) -> Result<Vec<SlotId>, CoreFault> {
    turn.table_work()
        .count(|c| c.rows_reconciled += edits.len() as u64);
    let mut slots = Vec::new();
    if !apply_labels(turn, parent, &mut edits, text)? {
        let mut keyed = Vec::with_capacity(edits.len());
        // Take only receipt fields. Keep the bindings and children in the
        // edits until the receipt has placed every row.
        for edit in &mut edits {
            match edit {
                Placed::Delete(id) => keyed.push(KeyedEdit::Delete(*id)),
                Placed::Move { id, to } => keyed.push(KeyedEdit::Move {
                    id: *id,
                    dest_after_removal: *to,
                }),
                Placed::Insert { at, node } => {
                    keyed.push(KeyedEdit::Insert {
                        at: *at,
                        fields: take_fields(node, text),
                    });
                }
                Placed::Update { id, node } => {
                    let fields = take_fields(node, text);
                    let unchanged = turn
                        .collection(parent)
                        .and_then(|c| c.row(*id))
                        .is_some_and(|r| r.equals_fields(fields.as_slice()));
                    if !unchanged {
                        keyed.push(KeyedEdit::Update { id: *id, fields });
                    }
                }
            }
        }
        if !keyed.is_empty() {
            let base = turn
                .collection(parent)
                .ok_or(CoreFault::InvalidPlan)?
                .base();
            turn.apply_batch(base, &mut keyed, Some(&mut slots))?;
        }
    }
    let mut fresh = slots.iter();
    let mut pending = Vec::new();
    let mut peer = None;
    for edit in edits {
        let (id, node) = match edit {
            Placed::Delete(_) | Placed::Move { .. } => continue,
            Placed::Insert { node, .. } => (*fresh.next().ok_or(CoreFault::InvalidPlan)?, node),
            Placed::Update { id, node } => (id, node),
        };
        let Node {
            fields, children, ..
        } = node;
        publish_from(turn, id, peer, fields, previous, next, same, publish)?;
        peer = Some(id);
        if let Some(owned) = &mut owned {
            if owns(turn, parent, id, owned)? {
                continue;
            }
        }
        if !children.is_empty() || turn.collection(id).is_some() {
            pending.push((id, children, &[][..]));
        }
    }
    if !pending.is_empty() {
        descend(
            turn, pending, None, previous, next, text, same, publish, owned,
        )?;
    }
    Ok(slots)
}

/// Publish the fields of a retained row whose children and place stay fixed.
pub fn publish_fields<V: Clone>(
    turn: &mut Turn<'_>,
    id: SlotId,
    fields: Fields<V>,
    previous: &Instances<V>,
    next: &mut Instances<V>,
    same: Same<V>,
    publish: impl Fn(Field, &mut Turn<'_>, SlotId, Option<&V>) -> Result<(), CoreFault> + Copy,
) -> Result<(), CoreFault> {
    publish_from(turn, id, None, fields, previous, next, same, publish)
}

fn publish_from<V: Clone>(
    turn: &mut Turn<'_>,
    id: SlotId,
    peer: Option<SlotId>,
    fields: Fields<V>,
    previous: &Instances<V>,
    next: &mut Instances<V>,
    same: Same<V>,
    publish: impl Fn(Field, &mut Turn<'_>, SlotId, Option<&V>) -> Result<(), CoreFault> + Copy,
) -> Result<(), CoreFault> {
    if fields.is_empty() {
        return Ok(());
    }
    let old = Some(previous.fields(id)).filter(|f| !f.is_empty());
    let style = |field: Field| matches!(field, Field::Style(..) | Field::Border { .. });
    let mut start = 0;
    for run in fields.chunk_by(|a, b| style(a.0) && style(b.0)) {
        let apply = |turn: &mut Turn<'_>| {
            for (i, (field, value)) in run.iter().enumerate() {
                let held = old
                    .and_then(|old| old.get(start + i))
                    .is_some_and(|(f, v)| {
                        f == field
                            && match (v, value) {
                                (Some(v), Some(value)) => same(v, value),
                                (None, None) => true,
                                _ => false,
                            }
                    });
                if !held {
                    publish(*field, turn, id, value.as_ref())?;
                }
            }
            Ok(())
        };
        if run.len() > 1 {
            turn.with_style_run(id, peer, run.len(), apply)?;
        } else {
            apply(turn)?;
            if style(run[0].0) {
                turn.share_inline_style(id, peer);
            }
        }
        start += run.len();
    }
    next.set_fields(id, fields);
    Ok(())
}

pub fn reconcile<V: Clone>(
    turn: &mut Turn<'_>,
    parent: SlotId,
    nodes: Vec<Node<V>>,
    previous: &Instances<V>,
    next: &mut Instances<V>,
    text: fn(&V) -> &str,
    same: Same<V>,
    publish: impl Fn(Field, &mut Turn<'_>, SlotId, Option<&V>) -> Result<(), CoreFault> + Copy,
) -> Result<(), CoreFault> {
    reconcile_siblings(
        None, turn, parent, nodes, previous, next, text, same, publish,
    )
}

pub fn reconcile_siblings<V: Clone>(
    siblings: Option<&Siblings<V>>,
    turn: &mut Turn<'_>,
    parent: SlotId,
    nodes: Vec<Node<V>>,
    previous: &Instances<V>,
    next: &mut Instances<V>,
    text: fn(&V) -> &str,
    same: Same<V>,
    publish: impl Fn(Field, &mut Turn<'_>, SlotId, Option<&V>) -> Result<(), CoreFault> + Copy,
) -> Result<(), CoreFault> {
    descend(
        turn,
        vec![(parent, nodes, siblings.map_or(&[][..], Siblings::retained))],
        Some(parent),
        previous,
        next,
        text,
        same,
        publish,
        None::<fn(&str, SlotId) -> bool>,
    )
}

/// Reconcile the enclosing forest, leaving the children of independently
/// managed occurrences to their owner. The owner sees the placed slot.
pub fn reconcile_with<V: Clone>(
    siblings: Option<&Siblings<V>>,
    turn: &mut Turn<'_>,
    parent: SlotId,
    nodes: Vec<Node<V>>,
    previous: &Instances<V>,
    next: &mut Instances<V>,
    text: fn(&V) -> &str,
    same: Same<V>,
    publish: impl Fn(Field, &mut Turn<'_>, SlotId, Option<&V>) -> Result<(), CoreFault> + Copy,
    owned: impl FnMut(&str, SlotId) -> bool,
) -> Result<(), CoreFault> {
    descend(
        turn,
        vec![(parent, nodes, siblings.map_or(&[][..], Siblings::retained))],
        Some(parent),
        previous,
        next,
        text,
        same,
        publish,
        Some(owned),
    )
}

// Check the same seven fields as scalars without constructing owned strings.
// A matching child still needs its bindings, ownership and descendants visited.
fn matches_row<V>(held: &KeyedRow, node: &Node<V>, text: fn(&V) -> &str) -> Option<bool> {
    let row = &node.row;
    held.matches_declared(
        &row.key,
        row.text.as_ref().map_or("", text),
        row.test_id.is_some(),
        row.test_id.as_ref().map_or("", text),
        row.text.is_some(),
        node.declaration,
        node.kind as u32,
    )
}

/// A single typed child of a just-attached parent is already a complete
/// receipt. Borrow its strings until the scene owns the text.
fn populate_one<V>(
    turn: &mut Turn<'_>,
    base: ReceiptBase,
    node: &mut Node<V>,
    text: fn(&V) -> &str,
    ids: &mut Vec<SlotId>,
) -> Result<(), CoreFault> {
    let parent = base.parent;
    let row = &mut node.row;
    let label = row.text.as_ref().map_or("", text);
    let name = row.test_id.as_ref().map(text);
    turn.table_work().count(|c| c.keys_compared += 2);
    turn.stage(|s| {
        if [row.key.len(), label.len(), name.map_or(0, str::len)]
            .into_iter()
            .any(|n| n > u32::MAX as usize)
        {
            return Err(CoreFault::TypeMismatch);
        }
        s.begin_keyed(base)
    })?;
    let id = turn.mount_row(
        parent,
        &mut InsertPoint::Before(parent),
        label,
        node.kind,
        None,
    )?;
    turn.body_paint(id, Some(node.declaration))?;
    turn.text_present(id, row.text.is_some())?;
    if let Some(name) = name {
        turn.set_string_property(id, crate::scene_delta::StringProperty::TestId, name)?;
    }
    let fields = RowFields::Declared(Rc::new(DeclaredRow {
        key: Scalar::Utf8(core::mem::take(&mut row.key)),
        text: (!label.is_empty())
            .then(|| turn.session.current_text(id).expect("mounted text").clone()),
        test_id: name.filter(|n| !n.is_empty()).map(Box::from),
        declaration: node.declaration,
        kind: node.kind as u32,
        flags: (u8::from(name.is_some()) * ROW_HAS_TEST_ID)
            | (u8::from(row.text.is_some()) * ROW_HAS_TEXT),
        expanded: Default::default(),
    }));
    let result = turn.install_row(parent, id, 0, fields, Some(ids));
    if let Err(fault) = result {
        turn.fault = Some(fault);
    }
    result
}

/// Reconcile each parent's complete children, then theirs. Rows at `region` are counted
/// as the region's rows.
fn descend<V: Clone>(
    turn: &mut Turn<'_>,
    mut pending: Vec<(SlotId, Vec<Node<V>>, &[siblings::Part<V>])>,
    region: Option<SlotId>,
    previous: &Instances<V>,
    next: &mut Instances<V>,
    text: fn(&V) -> &str,
    same: Same<V>,
    publish: impl Fn(Field, &mut Turn<'_>, SlotId, Option<&V>) -> Result<(), CoreFault> + Copy,
    mut owned: Option<impl FnMut(&str, SlotId) -> bool>,
) -> Result<(), CoreFault> {
    // One recent slot per bucket for this walk only. A collision costs a miss.
    let mut peers = [None; 32];
    let mut ids = Vec::new();
    let mut inserts = Vec::new();
    let mut replaced = siblings::Replaced::default();
    let partial = pending
        .first()
        .is_some_and(|(_, _, parts)| !parts.is_empty());
    while let Some((parent, mut nodes, parts)) = pending.pop() {
        if region == Some(parent) {
            turn.table_work()
                .count(|c| c.rows_reconciled += nodes.len() as u64);
        }
        replaced.record(parts);
        let fresh = turn.collection(parent).is_none();
        if fresh {
            if nodes.is_empty() {
                continue;
            }
            attach(turn, parent)?;
        }
        if !parts.is_empty() {
            ids = replaced.place(parts, turn, parent, &mut nodes, previous, text)?;
        } else {
            let compare = |held: &KeyedRow, node: &Node<V>, _| matches_row(held, node, text);
            let take = |node: &mut Node<V>| take_fields(node, text);
            ids.clear();
            if fresh {
                let base = turn
                    .collection(parent)
                    .ok_or(CoreFault::InvalidPlan)?
                    .base();
                if let [node] = nodes.as_mut_slice() {
                    populate_one(turn, base, node, text, &mut ids)?;
                } else {
                    turn.populate(
                        base,
                        nodes.iter_mut().map(take),
                        &mut inserts,
                        Some(&mut ids),
                    )?;
                }
            } else {
                if !turn.update_matching(parent, &mut nodes, compare, take)? {
                    let rows = nodes.iter_mut().map(take).collect();
                    turn.replace_order(parent, rows)?;
                }
                ids.extend(
                    turn.collection(parent)
                        .ok_or(CoreFault::InvalidPlan)?
                        .iter(),
                );
            }
        }
        let mut below = siblings::spans(parts)
            .filter(|part| !part.reuse)
            .flat_map(|part| core::iter::repeat_n(part.below(), part.rows));
        for (&id, node) in ids.iter().zip(nodes) {
            let nested = below.next().unwrap_or_default();
            let Node {
                declaration,
                fields,
                children,
                ..
            } = node;
            let at = declaration as usize % peers.len();
            publish_from(turn, id, peers[at], fields, previous, next, same, publish)?;
            peers[at] = Some(id);
            if let Some(owned) = &mut owned {
                if owns(turn, parent, id, owned)? {
                    continue;
                }
            }
            // A leaf needs a visit only to retire a previously mounted collection.
            if !nested.is_empty() || !children.is_empty() || turn.collection(id).is_some() {
                pending.push((id, children, nested));
            }
        }
    }
    if partial {
        *next = previous.staged_sites(&replaced.paths, &replaced.fields, core::mem::take(next));
    }
    Ok(())
}

fn owns(
    turn: &Turn<'_>,
    parent: SlotId,
    id: SlotId,
    owned: &mut impl FnMut(&str, SlotId) -> bool,
) -> Result<bool, CoreFault> {
    let collection = turn.collection(parent).ok_or(CoreFault::InvalidPlan)?;
    let row = collection.row(id).ok_or(CoreFault::StaleSlot)?;
    let Some(Scalar::Utf8(key)) = row.key(0) else {
        return Err(CoreFault::TypeMismatch);
    };
    Ok(owned(key, id))
}

impl Turn<'_> {
    pub fn declaration(&self, id: SlotId) -> Option<u32> {
        self.session.declaration(id)
    }
}

impl CoreSession {
    pub fn repeated_row(&self, id: SlotId) -> Option<&KeyedRow> {
        let parent = self.layout.parent(id).ok().flatten()?;
        self.collection(parent)?.row(id)
    }
    pub fn declaration(&self, id: SlotId) -> Option<u32> {
        self.repeated_row(id)?.declaration()
    }
}

#[cfg(test)]
#[path = "tree_tests.rs"]
mod tests;
