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

/// The fields of one declaration before they enter the shared field table.
pub struct Declaration<T> {
    id: u32,
    kind: LayoutKind,
    fields: Vec<(Field, T)>,
}
struct FieldRun {
    id: u32,
    kind: LayoutKind,
    start: usize,
    stored: usize,
}
pub struct Declarations<T> {
    rows: Vec<FieldRun>,
    fields: Vec<(Field, T)>,
}
impl<T> Declarations<T> {
    pub fn new<E>(
        sites: Vec<u32>,
        mut read: impl FnMut(u32) -> Result<(LayoutKind, Vec<(Field, T)>), E>,
    ) -> Result<Self, E> {
        // Admission visits in tree order. Lowering visits each id once in plan order.
        let mut pending = Vec::with_capacity(sites.len());
        for id in sites {
            let (kind, fields) = read(id)?;
            pending.push(Declaration { id, kind, fields });
        }
        // A repeated id keeps the last declaration, as keyed insertion does.
        pending.reverse();
        pending.sort_by_key(|row| row.id);
        pending.dedup_by_key(|row| row.id);
        let mut rows = Vec::with_capacity(pending.len());
        let mut fields = Vec::with_capacity(pending.iter().map(|row| row.fields.len()).sum());
        for row in pending {
            let stored = row
                .fields
                .iter()
                .filter(|(field, _)| !field.unsets_on_refusal())
                .count();
            rows.push(FieldRun {
                id: row.id,
                kind: row.kind,
                start: fields.len(),
                stored,
            });
            fields.extend(row.fields);
        }
        Ok(Self { rows, fields })
    }
    pub fn compile<B, E>(
        self,
        mut lower: impl FnMut(T) -> Result<B, E>,
    ) -> Result<Declarations<B>, E> {
        let mut fields = Vec::with_capacity(self.fields.len());
        for (field, arg) in self.fields {
            fields.push((field, lower(arg)?));
        }
        Ok(Declarations {
            rows: self.rows,
            fields,
        })
    }
    fn declaration(&self, id: u32) -> Option<(&FieldRun, &[(Field, T)])> {
        let i = self.rows.binary_search_by_key(&id, |row| row.id).ok()?;
        let row = &self.rows[i];
        let end = self
            .rows
            .get(i + 1)
            .map_or(self.fields.len(), |next| next.start);
        Some((row, &self.fields[row.start..end]))
    }
    pub fn fields(&self, id: u32) -> Option<&[(Field, T)]> {
        self.declaration(id).map(|(_, fields)| fields)
    }
    pub fn evaluate<V, E>(
        &self,
        id: u32,
        key: String,
        mut evaluate: impl FnMut(Field, &T) -> Result<Option<V>, E>,
    ) -> Result<Node<V>, E> {
        let (n, bindings) = self.declaration(id).expect("declared node");
        let mut row = Row {
            key,
            text: None,
            test_id: None,
        };
        let mut fields = Vec::with_capacity(n.stored);
        for (f, body) in bindings {
            let value = evaluate(*f, body)?;
            match f {
                Field::Text => row.text = value,
                Field::String(crate::scene_delta::StringProperty::TestId) => row.test_id = value,
                f => fields.push((*f, value)),
            }
        }
        Ok(Node {
            row,
            declaration: id,
            kind: n.kind,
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
fn scalars<V>(mut node: Node<V>, text: fn(&V) -> &str) -> (Vec<Scalar>, Fields<V>, Vec<Node<V>>) {
    (take_fields(&mut node, text), node.fields, node.children)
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
    edits: Vec<Placed<V>>,
    previous: &Instances<V>,
    next: &mut Instances<V>,
    text: fn(&V) -> &str,
    same: Same<V>,
    publish: impl Fn(Field, &mut Turn<'_>, SlotId, Option<&V>) -> Result<(), CoreFault> + Copy,
    mut owned: Option<impl FnMut(&str, SlotId) -> bool>,
) -> Result<Vec<SlotId>, CoreFault> {
    turn.table_work()
        .count(|c| c.rows_reconciled += edits.len() as u64);
    let mut keyed = Vec::with_capacity(edits.len());
    let mut rendered = Vec::new();
    let mut inserted = Vec::new();
    for edit in edits {
        match edit {
            Placed::Delete(id) => keyed.push(KeyedEdit::Delete(id)),
            Placed::Move { id, to } => keyed.push(KeyedEdit::Move {
                id,
                dest_after_removal: to,
            }),
            Placed::Insert { at, node } => {
                let (fields, bindings, children) = scalars(node, text);
                keyed.push(KeyedEdit::Insert { at, fields });
                inserted.push(at);
                rendered.push((None, Some(at), bindings, children));
            }
            Placed::Update { id, node } => {
                let (fields, bindings, children) = scalars(node, text);
                let unchanged = turn
                    .collection(parent)
                    .and_then(|c| c.row(id))
                    .is_some_and(|r| r.fields() == fields.as_slice());
                if !unchanged {
                    keyed.push(KeyedEdit::Update { id, fields });
                }
                rendered.push((Some(id), None, bindings, children));
            }
        }
    }
    if !keyed.is_empty() {
        let base = turn
            .collection(parent)
            .ok_or(CoreFault::InvalidPlan)?
            .base();
        turn.apply_keyed(KeyedReceipt { base, edits: keyed })?;
    }
    let mut slots = Vec::with_capacity(inserted.len());
    if !inserted.is_empty() {
        let order = turn
            .collection(parent)
            .ok_or(CoreFault::InvalidPlan)?
            .order();
        for at in inserted {
            slots.push(order.select_logical(at)?);
        }
    }
    let mut fresh = slots.iter();
    let mut pending = Vec::new();
    let mut peer = None;
    for (id, _, fields, children) in rendered {
        let id = match id {
            Some(id) => id,
            None => *fresh.next().ok_or(CoreFault::InvalidPlan)?,
        };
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
            turn.with_style_run(id, peer, apply)?;
        } else {
            apply(turn)?;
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
    siblings: Option<&Siblings>,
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
    siblings: Option<&Siblings>,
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
fn matches_row<V>(held: &[Scalar], node: &Node<V>, text: fn(&V) -> &str) -> Option<bool> {
    let [Scalar::Utf8(key), Scalar::Utf8(value), Scalar::Bool(has_id), Scalar::Utf8(id), Scalar::Bool(has_text), Scalar::U32(declaration), Scalar::U32(kind)] =
        held
    else {
        return None;
    };
    let row = &node.row;
    if *key != row.key {
        return None;
    }
    Some(
        *declaration == node.declaration
            && *kind == node.kind as u32
            && *has_id == row.test_id.is_some()
            && *has_text == row.text.is_some()
            && value == row.text.as_ref().map_or("", text)
            && id == row.test_id.as_ref().map_or("", text),
    )
}

/// Reconcile each parent's complete children, then theirs. Rows at `region` are counted
/// as the region's rows.
fn descend<V: Clone>(
    turn: &mut Turn<'_>,
    mut pending: Vec<(SlotId, Vec<Node<V>>, &[siblings::Part])>,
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
            let compare = |held: &[Scalar], node: &Node<V>, _| matches_row(held, node, text);
            let take = |node: &mut Node<V>| take_fields(node, text);
            if fresh || !turn.update_matching(parent, &mut nodes, compare, take)? {
                let rows = nodes.iter_mut().map(take).collect();
                turn.replace_order(parent, rows)?;
            }
            ids.clear();
            ids.extend(
                turn.collection(parent)
                    .ok_or(CoreFault::InvalidPlan)?
                    .iter(),
            );
        }
        let mut below = parts
            .iter()
            .filter(|part| !part.reuse)
            .flat_map(|part| core::iter::repeat_n(&*part.children, part.rows));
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
    let Scalar::Utf8(key) = &row.fields()[0] else {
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
        match self.repeated_row(id)?.fields().get(5)? {
            Scalar::U32(site) => Some(*site),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "tree_tests.rs"]
mod tests;
