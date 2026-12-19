//! Typed source receipts. One first-write journal entry retains the directory
//! roots for source rows, the hash index and order blocks until settlement.
mod children;
pub mod instances;
mod replace;
pub mod schedule;
pub mod text;
pub mod tree;
use crate::{
    codec::{KeyedIndex, TypeDesc, WireKind},
    directory::Directory,
    layout_seam::{Constraints, LayoutKind},
    order_tree::{CountedOrderTree, OrderCursor, OrderPool},
    scene_delta::SpliceBatch,
    splices::{SceneBase, SpliceEdit},
    style_ir::StyleSite,
    CoreFault, CoreSession, SlotId, Turn,
};
use alloc::{borrow::Cow, boxed::Box, rc::Rc, string::String, vec, vec::Vec};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scalar {
    Bool(bool),
    U32(u32),
    I64(i64),
    Bytes(Vec<u8>),
    Utf8(String),
    Null,
}
impl Scalar {
    pub fn with_bytes<T>(&self, f: impl FnOnce(&[u8]) -> T) -> T {
        match self {
            Self::U32(v) => f(&v.to_le_bytes()),
            Self::I64(v) => f(&v.to_le_bytes()),
            Self::Bool(v) => f(&[u8::from(*v)]),
            Self::Null => f(&[]),
            Self::Bytes(b) => f(b),
            Self::Utf8(s) => f(s.as_bytes()),
        }
    }
    pub fn kind(&self) -> WireKind {
        match self {
            Self::Bool(_) => WireKind::Bool,
            Self::U32(_) => WireKind::U32,
            Self::I64(_) => WireKind::I64,
            Self::Bytes(_) => WireKind::Bytes,
            Self::Utf8(_) => WireKind::Utf8,
            Self::Null => WireKind::Null,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceiptBase {
    pub session: u64,
    pub parent: SlotId,
    pub version: u64,
    pub tag: u16,
    pub schema_version: u16,
}
#[derive(Clone, Debug)]
pub enum KeyedEdit {
    Insert { at: u32, fields: Vec<Scalar> },
    Update { id: SlotId, fields: Vec<Scalar> },
    Delete(SlotId),
    Move { id: SlotId, dest_after_removal: u32 },
    MoveBefore { id: SlotId, anchor: Option<SlotId> },
}
#[derive(Clone, Debug)]
pub struct KeyedReceipt {
    pub base: ReceiptBase,
    pub edits: Vec<KeyedEdit>,
}
#[derive(Clone, Copy, Debug)]
pub struct RowSchema {
    pub desc: TypeDesc,
    pub key_field: usize,
}
type RowText = fn(&str, i64, u32) -> Result<String, CoreFault>;

#[derive(Clone, Copy, Debug)]
pub struct RowBinding {
    text_field: u32,
    named_text: bool,
    declared_kind: Option<u8>,
    render_with_position: Option<RowText>,
}
impl RowBinding {
    // A schema's unique u16 field ids bound its width. Preserve an invalid
    // constructor argument as an out-of-range index for admission to refuse.
    const fn field_index(index: usize) -> u32 {
        if index > u16::MAX as usize {
            u32::MAX
        } else {
            index as u32
        }
    }
    pub const fn text(text_field: usize) -> Self {
        Self {
            text_field: Self::field_index(text_field),
            named_text: false,
            declared_kind: None,
            render_with_position: None,
        }
    }

    pub const fn positioned(text_field: usize, render: RowText) -> Self {
        Self {
            text_field: Self::field_index(text_field),
            named_text: false,
            declared_kind: None,
            render_with_position: Some(render),
        }
    }
}
const ROW_HAS_TEST_ID: u8 = 1;
const ROW_HAS_TEXT: u8 = 2;

struct DeclaredRow {
    key: Scalar,
    text: Option<crate::scene_delta::Text>,
    test_id: Option<Box<str>>,
    declaration: u32,
    kind: u32,
    flags: u8,
    expanded: core::cell::OnceCell<Box<[Scalar; 7]>>,
}

impl DeclaredRow {
    // Only callers requesting the entire receipt need its scalar representation.
    fn fields(&self) -> &[Scalar] {
        self.expanded
            .get_or_init(|| {
                let value = self
                    .text
                    .as_ref()
                    .map_or_else(String::new, |t| t.with_str(|s| s.into()));
                Box::new([
                    self.key.clone(),
                    Scalar::Utf8(value),
                    Scalar::Bool(self.has_test_id()),
                    Scalar::Utf8(self.test_id_str().into()),
                    Scalar::Bool(self.has_text()),
                    Scalar::U32(self.declaration),
                    Scalar::U32(self.kind),
                ])
            })
            .as_slice()
    }

    #[inline]
    fn has_test_id(&self) -> bool {
        self.flags & ROW_HAS_TEST_ID != 0
    }

    #[inline]
    fn has_text(&self) -> bool {
        self.flags & ROW_HAS_TEXT != 0
    }

    #[inline]
    fn test_id_str(&self) -> &str {
        self.test_id.as_deref().unwrap_or("")
    }

    #[inline]
    fn text_eq(&self, value: &str) -> bool {
        match &self.text {
            Some(t) => t.with_str(|s| s == value),
            None => value.is_empty(),
        }
    }

    fn equals_fields(&self, fields: &[Scalar]) -> bool {
        let [key, Scalar::Utf8(value), Scalar::Bool(has_id), Scalar::Utf8(id), Scalar::Bool(has_text), Scalar::U32(decl), Scalar::U32(kind)] =
            fields
        else {
            return false;
        };
        *key == self.key
            && *decl == self.declaration
            && *kind == self.kind
            && *has_id == self.has_test_id()
            && *has_text == self.has_text()
            && id.as_str() == self.test_id_str()
            && self.text_eq(value)
    }

    fn renamed(&self, fields: &[Scalar]) -> bool {
        let [_, _, Scalar::Bool(has_id), Scalar::Utf8(id), Scalar::Bool(has_text), Scalar::U32(decl), Scalar::U32(kind)] =
            fields
        else {
            return true;
        };
        *decl != self.declaration
            || *kind != self.kind
            || *has_id != self.has_test_id()
            || *has_text != self.has_text()
            || id.as_str() != self.test_id_str()
    }
}

#[derive(Clone)]
enum RowFields {
    Declared(Rc<DeclaredRow>),
    Generic(Rc<[Scalar]>),
}

impl RowFields {
    fn new(mut fields: Vec<Scalar>, declared: bool, session: &CoreSession, id: SlotId) -> Self {
        if !declared {
            return Self::Generic(fields.into());
        }
        let [key, Scalar::Utf8(value), Scalar::Bool(has_id), Scalar::Utf8(name), Scalar::Bool(has_text), Scalar::U32(declaration), Scalar::U32(kind)] =
            fields.as_mut_slice()
        else {
            return Self::Generic(fields.into());
        };
        // An independent text write can leave a different label on the node.
        // The receipt must keep the source value for the next reconciliation.
        let text = if value.is_empty() {
            None
        } else if let Some(t) = session
            .current_text(id)
            .filter(|t| t.with_str(|s| s == value.as_str()))
        {
            Some(t.clone())
        } else {
            return Self::Generic(fields.into());
        };
        let flags = (u8::from(*has_id) * ROW_HAS_TEST_ID) | (u8::from(*has_text) * ROW_HAS_TEXT);
        Self::Declared(Rc::new(DeclaredRow {
            key: core::mem::replace(key, Scalar::Null),
            text,
            test_id: (!name.is_empty()).then(|| core::mem::take(name).into_boxed_str()),
            declaration: *declaration,
            kind: *kind,
            flags,
            expanded: Default::default(),
        }))
    }
}

#[derive(Clone)]
pub struct KeyedRow {
    fields: RowFields,
    pub local_count: i64,
    position: u32,
}
impl KeyedRow {
    #[cfg(test)]
    pub(super) fn from_test_generic(fields: &[Scalar]) -> Self {
        Self {
            fields: RowFields::Generic(Rc::from(fields)),
            local_count: 0,
            position: 0,
        }
    }
    pub fn fields(&self) -> &[Scalar] {
        match &self.fields {
            RowFields::Declared(d) => d.fields(),
            RowFields::Generic(s) => s,
        }
    }
    /// Read the schema key without expanding a declared row into scalars.
    pub fn key(&self, key_field: usize) -> Option<&Scalar> {
        match &self.fields {
            RowFields::Declared(d) if key_field == 0 => Some(&d.key),
            RowFields::Declared(_) => None,
            RowFields::Generic(s) => s.get(key_field),
        }
    }
    pub(super) fn declaration(&self) -> Option<u32> {
        match &self.fields {
            RowFields::Declared(d) => Some(d.declaration),
            RowFields::Generic(s) => match s.get(5)? {
                Scalar::U32(site) => Some(*site),
                _ => None,
            },
        }
    }
    pub(super) fn equals_fields(&self, fields: &[Scalar]) -> bool {
        match &self.fields {
            RowFields::Declared(d) => d.equals_fields(fields),
            RowFields::Generic(s) => s.as_ref() == fields,
        }
    }
    pub(super) fn matches_declared(
        &self,
        key: &str,
        value: &str,
        has_id: bool,
        id: &str,
        has_text: bool,
        declaration: u32,
        kind: u32,
    ) -> Option<bool> {
        match &self.fields {
            RowFields::Declared(d) => {
                let Scalar::Utf8(held_key) = &d.key else {
                    return None;
                };
                if held_key != key {
                    return None;
                }
                Some(
                    d.declaration == declaration
                        && d.kind == kind
                        && d.has_test_id() == has_id
                        && d.has_text() == has_text
                        && d.test_id_str() == id
                        && d.text_eq(value),
                )
            }
            RowFields::Generic(s) => {
                let [Scalar::Utf8(held_key), Scalar::Utf8(held_val), Scalar::Bool(held_has_id), Scalar::Utf8(held_id), Scalar::Bool(held_has_text), Scalar::U32(held_decl), Scalar::U32(held_kind)] =
                    s.as_ref()
                else {
                    return None;
                };
                if held_key != key {
                    return None;
                }
                Some(
                    *held_decl == declaration
                        && *held_kind == kind
                        && *held_has_id == has_id
                        && *held_has_text == has_text
                        && held_val == value
                        && held_id == id,
                )
            }
        }
    }
    pub(super) fn text_field_eq(&self, index: usize, value: &Scalar) -> bool {
        match &self.fields {
            RowFields::Declared(d) if index == 1 => match value {
                Scalar::Utf8(s) => d.text_eq(s),
                _ => false,
            },
            RowFields::Declared(_) => false,
            RowFields::Generic(s) => s.get(index) == Some(value),
        }
    }
    pub(super) fn renamed_after_text(&self, fields: &[Scalar]) -> bool {
        match &self.fields {
            RowFields::Declared(d) => d.renamed(fields),
            RowFields::Generic(s) => s[2..] != fields[2..],
        }
    }
    pub(super) fn with_text_field<R>(
        &self,
        index: usize,
        f: impl FnOnce(&str) -> R,
    ) -> Result<R, CoreFault> {
        match &self.fields {
            RowFields::Declared(d) if index == 1 => Ok(match &d.text {
                Some(t) => t.with_str(f),
                None => f(""),
            }),
            RowFields::Generic(s) => match s.get(index) {
                Some(Scalar::Utf8(title)) => Ok(f(title)),
                _ => Err(CoreFault::TypeMismatch),
            },
            RowFields::Declared(_) => Err(CoreFault::TypeMismatch),
        }
    }
}

const SMALL_ROWS_LIMIT: usize = 6;

#[derive(Clone, Default)]
enum KeyedRows {
    #[default]
    Empty,
    Small(Rc<[(u64, KeyedRow)]>),
    Large(Directory<KeyedRow>),
}

impl KeyedRows {
    fn get(&self, key: u64) -> Option<&KeyedRow> {
        match self {
            Self::Empty => None,
            Self::Small(rows) => rows
                .binary_search_by_key(&key, |(k, _)| *k)
                .ok()
                .map(|i| &rows[i].1),
            Self::Large(dir) => dir.get(key),
        }
    }
    fn get_mut(&mut self, key: u64) -> Option<&mut KeyedRow> {
        match self {
            Self::Empty => None,
            Self::Small(rows) => {
                let i = rows.binary_search_by_key(&key, |(k, _)| *k).ok()?;
                Some(&mut Rc::make_mut(rows)[i].1)
            }
            Self::Large(dir) => dir.get_mut(key),
        }
    }
    fn put(&mut self, key: u64, value: KeyedRow) {
        match self {
            Self::Empty => {
                *self = Self::Small(Rc::from([(key, value)]));
            }
            Self::Small(rows) => match rows.binary_search_by_key(&key, |(k, _)| *k) {
                Ok(i) => Rc::make_mut(rows)[i].1 = value,
                Err(i) if rows.len() < SMALL_ROWS_LIMIT => {
                    let mut next = Vec::with_capacity(rows.len() + 1);
                    next.extend_from_slice(&rows[..i]);
                    next.push((key, value));
                    next.extend_from_slice(&rows[i..]);
                    *rows = Rc::from(next);
                }
                Err(_) => {
                    let mut dir = Directory::default();
                    for (k, v) in rows.iter() {
                        dir.put(*k, v.clone());
                    }
                    dir.put(key, value);
                    *self = Self::Large(dir);
                }
            },
            Self::Large(dir) => dir.put(key, value),
        }
    }
    fn remove(&mut self, key: u64) {
        match self {
            Self::Empty => {}
            Self::Small(rows) => {
                let Ok(i) = rows.binary_search_by_key(&key, |(k, _)| *k) else {
                    return;
                };
                if rows.len() == 1 {
                    *self = Self::Empty;
                } else {
                    let mut next = Vec::with_capacity(rows.len() - 1);
                    next.extend_from_slice(&rows[..i]);
                    next.extend_from_slice(&rows[i + 1..]);
                    *rows = Rc::from(next);
                }
            }
            Self::Large(dir) => dir.remove(key),
        }
    }
    fn any_row(&self, mut f: impl FnMut(&KeyedRow) -> bool) -> bool {
        match self {
            Self::Empty => false,
            Self::Small(rows) => rows.iter().any(|(_, r)| f(r)),
            Self::Large(dir) => dir.iter().any(|(_, r)| f(r)),
        }
    }
}

#[derive(Clone)]
pub struct KeyedCollection {
    base: ReceiptBase,
    schema: RowSchema,
    binding: RowBinding,
    order: CountedOrderTree,
    keys: Option<Box<KeyedIndex>>,
    rows: KeyedRows,
    #[cfg(debug_assertions)]
    visits: u64,
    #[cfg(debug_assertions)]
    reads: Rc<core::cell::Cell<u64>>,
}
impl KeyedCollection {
    /// An empty typed source is also the base for decoding its first HTTP receipt.
    pub fn empty(
        session: u64,
        parent: SlotId,
        schema: RowSchema,
        binding: RowBinding,
    ) -> Result<Self, CoreFault> {
        Self::new(session, parent, schema, binding, OrderPool::default())
    }
    fn new(
        session: u64,
        parent: SlotId,
        schema: RowSchema,
        binding: RowBinding,
        pool: OrderPool,
    ) -> Result<Self, CoreFault> {
        if schema.desc.fields.windows(2).any(|w| w[0].id >= w[1].id)
            || schema.key_field >= schema.desc.fields.len()
            || schema
                .desc
                .fields
                .get(binding.text_field as usize)
                .is_none_or(|f| f.wire_kind != WireKind::Utf8)
        {
            return Err(CoreFault::InvalidPlan);
        }
        let base = ReceiptBase {
            session,
            parent,
            version: 0,
            tag: schema.desc.tag,
            schema_version: schema.desc.version,
        };
        let keys = binding
            .declared_kind
            .is_none()
            .then(|| Box::new(KeyedIndex::new(base.session ^ parent.bits())));
        Ok(Self {
            base,
            schema,
            binding,
            order: CountedOrderTree::new(pool),
            keys,
            rows: KeyedRows::default(),
            #[cfg(debug_assertions)]
            visits: 0,
            #[cfg(debug_assertions)]
            reads: Rc::default(),
        })
    }
    pub fn base(&self) -> ReceiptBase {
        self.base
    }
    pub fn schema(&self) -> RowSchema {
        self.schema
    }
    pub fn order(&self) -> &CountedOrderTree {
        &self.order
    }
    pub fn iter(&self) -> OrderCursor<'_> {
        self.order.iter()
    }
    pub fn row(&self, id: SlotId) -> Option<&KeyedRow> {
        #[cfg(debug_assertions)]
        self.reads.set(self.reads.get() + 1);
        self.rows.get(id.bits())
    }
    pub fn row_reads(&self) -> u64 {
        #[cfg(debug_assertions)]
        {
            self.reads.get()
        }
        #[cfg(not(debug_assertions))]
        {
            0
        }
    }
    pub fn key_operations(&self) -> u64 {
        self.keys.as_deref().map_or(0, KeyedIndex::operations)
    }
    pub fn has_key(&self, key: &Scalar) -> bool {
        if self.unindexed() {
            let at = self.schema.key_field;
            return self.rows.any_row(|row| row.key(at) == Some(key));
        }
        key.with_bytes(|b| self.keys.as_deref().is_some_and(|k| k.lookup(b).is_some()))
    }
    /// A declared tree's parent keeps no index of its keys: its rows are reconciled whole,
    /// each wanted key against the keys held, and only a receipt's matcher asks whether a
    /// key is held, of a source's rows. A question of this parent reads its rows.
    fn unindexed(&self) -> bool {
        self.keys.is_none()
    }
    pub fn visits(&self) -> u64 {
        #[cfg(debug_assertions)]
        {
            self.visits
        }
        #[cfg(not(debug_assertions))]
        {
            0
        }
    }
    fn check(&self, fields: &[Scalar]) -> Result<(), CoreFault> {
        if fields.len() != self.schema.desc.fields.len()
            || fields.iter().zip(self.schema.desc.fields).any(|(v, f)| {
                v.kind() != f.wire_kind || v.with_bytes(|b| b.len() > f.max_len as usize)
            })
        {
            Err(CoreFault::TypeMismatch)
        } else {
            Ok(())
        }
    }
    fn validate(&self, base: ReceiptBase, edits: &[KeyedEdit]) -> Result<(), CoreFault> {
        if self.base != base {
            return Err(CoreFault::StaleBase);
        }
        // Each row the receipt deletes, with the edit that deletes it, in one list whose
        // room is asked for: a refused allocation is the turn's verdict.
        let deletes = |edit: &&KeyedEdit| matches!(edit, KeyedEdit::Delete(_));
        let mut deleted = Vec::new();
        deleted.try_reserve_exact(edits.iter().filter(deletes).count())?;
        for (at, edit) in edits.iter().enumerate() {
            if let KeyedEdit::Delete(id) = edit {
                deleted.push((*id, at));
            }
        }
        deleted.sort_unstable();
        let mut len = self.order.len();
        for (at, edit) in edits.iter().enumerate() {
            // A row is live to an edit until an earlier edit deletes it.
            let live = |id: &SlotId| {
                let first = deleted.partition_point(|(row, _)| row < id);
                if (deleted.get(first)).is_some_and(|(row, by)| row == id && *by < at) {
                    return Err(CoreFault::StaleBase);
                }
                self.row(*id).ok_or(CoreFault::StaleBase)
            };
            match edit {
                KeyedEdit::Insert { at, fields } => {
                    self.check(fields)?;
                    if *at > len {
                        return Err(CoreFault::StaleBase);
                    }
                    len = len.checked_add(1).ok_or(CoreFault::IntegerOverflow)?;
                }
                KeyedEdit::Update { id, fields } => {
                    self.check(fields)?;
                    if live(id)?.key(self.schema.key_field) != Some(&fields[self.schema.key_field])
                    {
                        return Err(CoreFault::StaleBase);
                    }
                }
                KeyedEdit::Delete(id) => {
                    live(id)?;
                    len -= 1;
                }
                KeyedEdit::Move {
                    id,
                    dest_after_removal,
                } => {
                    live(id)?;
                    if *dest_after_removal >= len {
                        return Err(CoreFault::StaleBase);
                    }
                }
                KeyedEdit::MoveBefore { id, anchor } => {
                    live(id)?;
                    if let Some(a) = anchor {
                        if a == id {
                            return Err(CoreFault::StaleBase);
                        }
                        live(a)?;
                    }
                }
            }
        }
        Ok(())
    }
    fn label<'a>(
        &self,
        fields: &'a [Scalar],
        position: u32,
        count: i64,
    ) -> Result<Cow<'a, str>, CoreFault> {
        let Scalar::Utf8(title) = &fields[self.binding.text_field as usize] else {
            return Err(CoreFault::TypeMismatch);
        };
        match self.binding.render_with_position {
            Some(render) => render(title, count, position).map(Cow::Owned),
            None => Ok(Cow::Borrowed(title)),
        }
    }
    // A label read from a held row must survive the following collection edit.
    fn held_label(&self, row: &KeyedRow, position: u32, count: i64) -> Result<String, CoreFault> {
        row.with_text_field(self.binding.text_field as usize, |title| {
            match self.binding.render_with_position {
                Some(render) => render(title, count, position),
                None => crate::scene_delta::owned_text(title),
            }
        })?
    }
    fn add_key(&mut self, key: &Scalar) -> Result<(), CoreFault> {
        if self.unindexed() {
            return Ok(());
        }
        let keys = self.keys.as_deref_mut().expect("indexed collection");
        key.with_bytes(|b| {
            if let Some(n) = keys.value_mut(b) {
                *n += 1;
                Ok(())
            } else {
                keys.insert(b, 1)
            }
        })
    }
    fn drop_key(&mut self, key: &Scalar) {
        if self.unindexed() {
            return;
        }
        let keys = self.keys.as_deref_mut().expect("live key index");
        key.with_bytes(|b| {
            let n = keys.value_mut(b).expect("live source key");
            *n -= 1;
            if *n == 0 {
                keys.erase(b);
            }
        });
    }
}
/// A consecutive insertion advances the mixed rank while keeping
/// the same following box, even across a zero-width site marker.
pub(crate) enum InsertPoint {
    Before(SlotId),
    Next { at: u32, following: Option<SlotId> },
}

const GROUP: usize = 16;
#[derive(Clone)]
enum CollectionGroup {
    One(KeyedCollection),
    Many([Option<Rc<KeyedCollection>>; GROUP]),
}

#[derive(Clone)]
pub(crate) struct Collections {
    session: u64,
    pub(crate) window_owners: Directory<SlotId>,
    pub(crate) windows: Directory<crate::window::Window>,
    orders: OrderPool,
    parents: Directory<CountedOrderTree>,
    items: Directory<CollectionGroup>,
    /// The style program every row of a declared tree starts from, compiled once.
    row_site: Option<StyleSite>,
}
impl Collections {
    pub(crate) async fn drop_async(self) {
        self.parents
            .drop_with_async(async |tree| tree.drop_async().await)
            .await;
        self.items
            .drop_with_async(async |group| {
                drop(group);
                crate::stepped::yield_checkpoint().await;
            })
            .await;
        self.windows.drop_async().await;
        self.window_owners.drop_async().await;
    }
    pub fn new(session: u64) -> Self {
        Self {
            session,
            window_owners: Default::default(),
            windows: Default::default(),
            orders: OrderPool::default(),
            parents: Default::default(),
            items: Directory::default(),
            row_site: None,
        }
    }
    fn address(parent: SlotId) -> (u64, usize) {
        let slot = parent.slot as usize;
        ((slot / GROUP) as u64, slot % GROUP)
    }
    pub fn get(&self, parent: SlotId) -> Option<&KeyedCollection> {
        Self::lookup(&self.items, parent)
    }
    fn lookup(items: &Directory<CollectionGroup>, parent: SlotId) -> Option<&KeyedCollection> {
        let (group, index) = Self::address(parent);
        let item = match items.get(group)? {
            CollectionGroup::One(item) => item,
            CollectionGroup::Many(items) => items[index].as_deref()?,
        };
        (item.base.parent == parent).then_some(item)
    }
    fn edit(&mut self, parent: SlotId) -> &mut KeyedCollection {
        let (group, index) = Self::address(parent);
        match self.items.get_mut(group) {
            Some(CollectionGroup::One(item)) if item.base.parent == parent => item,
            Some(CollectionGroup::Many(items)) => Rc::make_mut(
                items[index]
                    .as_mut()
                    .filter(|c| c.base.parent == parent)
                    .expect("validated source"),
            ),
            _ => unreachable!("validated source"),
        }
    }
    fn attach(&mut self, collection: KeyedCollection) -> Result<(), CoreFault> {
        let (group, index) = Self::address(collection.base.parent);
        let Some(page) = self.items.get_mut(group) else {
            self.items.put(group, CollectionGroup::One(collection));
            return Ok(());
        };
        if let CollectionGroup::One(old) = page {
            let (_, other) = Self::address(old.base.parent);
            if other == index {
                return Err(CoreFault::StaleBase);
            }
            let mut items = core::array::from_fn(|_| None);
            items[index] = Some(Rc::new(collection));
            let CollectionGroup::One(first) =
                core::mem::replace(page, CollectionGroup::Many(items))
            else {
                unreachable!()
            };
            let CollectionGroup::Many(items) = page else {
                unreachable!()
            };
            items[other] = Some(Rc::new(first));
        } else if let CollectionGroup::Many(items) = page {
            if items[index].is_some() {
                return Err(CoreFault::StaleBase);
            }
            items[index] = Some(Rc::new(collection));
        }
        Ok(())
    }
    fn detach(&mut self, parent: SlotId) {
        if self.get(parent).is_none() {
            return;
        }
        let (group, index) = Self::address(parent);
        if matches!(self.items.get(group), Some(CollectionGroup::Many(_))) {
            let Some(CollectionGroup::Many(items)) = self.items.get_mut(group) else {
                unreachable!()
            };
            items[index] = None;
            if items.iter().any(Option::is_some) {
                return;
            }
        }
        self.items.remove(group);
    }
}
impl CoreSession {
    fn begin_keyed(&mut self, base: ReceiptBase) -> Result<(), CoreFault> {
        let p = base.parent;
        self.scratch.journal.before_keyed(&self.keyed)?;
        self.keyed.edit(p).base.version = base
            .version
            .checked_add(1)
            .ok_or(CoreFault::IntegerOverflow)?;
        Ok(())
    }
    pub fn collection(&self, parent: SlotId) -> Option<&KeyedCollection> {
        self.keyed.get(parent)
    }
    /// Count both orders a repeated site edits: the collection and its parent's mixed children.
    pub fn order_counters(&self, parent: SlotId) -> crate::order_tree::OrderCounters {
        let mut work = self
            .collection(parent)
            .map(|c| c.order.counters())
            .unwrap_or_default();
        if let Some(order) = self.keyed.parents.get(parent.bits()) {
            let children = order.counters();
            work.tree_steps += children.tree_steps;
            work.nodes_split_or_merged += children.nodes_split_or_merged;
            work.node_copies += children.node_copies;
            work.copy_bytes += children.copy_bytes;
        }
        work
    }
    pub fn scene_base(&self) -> SceneBase {
        self.scene.splice_base()
    }
}
impl Turn<'_> {
    pub fn collection(&self, parent: SlotId) -> Option<&KeyedCollection> {
        if self.fault.is_some() {
            if let Some(original) = self.session.scratch.journal.original_keyed() {
                return original.get(parent);
            }
        }
        self.session.collection(parent)
    }
    pub fn mount_collection(
        &mut self,
        parent: SlotId,
        schema: RowSchema,
        binding: RowBinding,
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            if !s.arena.contains(parent) || s.keyed.get(parent).is_some() {
                return Err(CoreFault::StaleBase);
            }
            // Keyed tree regions (`declared_kind.is_some()`, e.g. `if`/`for` branches containing
            // multi-run `text:` paragraphs) may attach child text runs onto a `Text`/`AbsentText`
            // paragraph parent; ordinary keyed collections still require a container (`1190/mount-container`).
            let is_text_run_parent =
                binding.declared_kind.is_some() && s.layout.is_text_paragraph(parent);
            if !is_text_run_parent {
                s.require_region_parent(parent)?;
            }
            let collection = KeyedCollection::new(
                s.keyed.session,
                parent,
                schema,
                binding,
                s.keyed.orders.clone(),
            )?;
            s.scratch.journal.before_keyed(&s.keyed)?;
            if collection.binding.declared_kind.is_none()
                || s.keyed.parents.get(parent.bits()).is_some()
            {
                let order = s.keyed.children(parent)?;
                order.insert_in_turn(order.len(), parent, 0)?;
            }
            s.keyed.attach(collection)
        })
    }
    pub fn set_local_count(
        &mut self,
        parent: SlotId,
        id: SlotId,
        count: i64,
    ) -> Result<(), CoreFault> {
        let text = self.stage(|s| {
            let c = s.keyed.get(parent).ok_or(CoreFault::StaleBase)?;
            let row = c.row(id).ok_or(CoreFault::StaleBase)?;
            let text = c.held_label(row, row.position, count)?;
            s.scratch.journal.before_keyed(&s.keyed)?;
            s.keyed
                .edit(parent)
                .rows
                .get_mut(id.bits())
                .unwrap()
                .local_count = count;
            Ok(text)
        })?;
        self.set_text(id, &text)
    }
    /// Apply a receipt against the scene base it was read with: a base the session has
    /// moved past, or a receipt whose collection has changed since, is refused.
    pub fn apply_keyed_against(
        &mut self,
        expected: SceneBase,
        receipt: KeyedReceipt,
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            if s.scene_base() == expected {
                Ok(())
            } else {
                Err(CoreFault::StaleBase)
            }
        })?;
        self.apply_keyed(receipt)
    }
    pub fn apply_keyed(&mut self, mut receipt: KeyedReceipt) -> Result<(), CoreFault> {
        self.apply_batch(receipt.base, &mut receipt.edits, None)
    }

    fn apply_batch(
        &mut self,
        base: ReceiptBase,
        edits: &mut Vec<KeyedEdit>,
        inserted: Option<&mut Vec<SlotId>>,
    ) -> Result<(), CoreFault> {
        let p = base.parent;
        self.stage(|s| {
            if !s.arena.contains(p) {
                return Err(CoreFault::StaleBase);
            }
            s.keyed
                .get(p)
                .ok_or(CoreFault::StaleBase)?
                .validate(base, edits)?;
            s.begin_keyed(base)?;
            // A removal changes the source before it detaches the child.
            if s.keyed.parents.get(p.bits()).is_none()
                && edits.iter().any(|e| !matches!(e, KeyedEdit::Update { .. }))
            {
                s.keyed.children(p)?;
            }
            Ok(())
        })?;
        let result = self.apply_edits(p, edits, inserted);
        if let Err(e) = result {
            self.fault = Some(e)
        }
        result
    }
    fn retire_row(&mut self, id: SlotId, handled_parent: Option<SlotId>) -> Result<(), CoreFault> {
        self.session.scratch.writes.try_reserve(1)?;
        self.session
            .scratch
            .writes
            .push(crate::journal::Write::Remove(id));
        if let Some(children) = self.collection(id) {
            if children.binding.declared_kind.is_some() {
                // Detaching the parent drops the declared collection. Share its order
                // while retiring descendants without rebuilding or editing that order.
                let order = children.order.try_clone()?;
                for child in order.iter() {
                    self.retire_row(child, Some(id))?;
                }
            } else {
                self.replace_keyed(id, Vec::new())?;
            }
        }
        self.session.unmount_node(id, handled_parent)
    }

    #[inline(always)]
    fn mount_row(
        &mut self,
        p: SlotId,
        before: &mut InsertPoint,
        text: &str,
        kind: LayoutKind,
        site: Option<StyleSite>,
    ) -> Result<SlotId, CoreFault> {
        let site = match site.or_else(|| self.session.keyed.row_site.clone()) {
            Some(site) => site,
            None => {
                let rule = crate::style_ir::StyleRule::initial_content_box();
                let site = StyleSite::new(crate::style_ir::StyleIr::compile(&[rule])?);
                self.session.keyed.row_site = Some(site.clone());
                site
            }
        };
        self.layout_node_before(
            text,
            Some(p),
            kind,
            Constraints::default(),
            site,
            Some(before),
        )
    }

    #[inline(always)]
    fn install_row(
        &mut self,
        p: SlotId,
        id: SlotId,
        at: u32,
        row_fields: RowFields,
        inserted: Option<&mut Vec<SlotId>>,
    ) -> Result<(), CoreFault> {
        let c = self.session.keyed.edit(p);
        if let RowFields::Generic(ref slice) = row_fields {
            c.add_key(&slice[c.schema.key_field])?;
        }
        c.order.insert_in_turn(at, id, 1)?;
        c.rows.put(
            id.bits(),
            KeyedRow {
                fields: row_fields,
                local_count: 0,
                position: at,
            },
        );
        #[cfg(debug_assertions)]
        {
            c.visits += 1;
        }
        // A later edit can move this row away from the insertion index.
        if let Some(slots) = inserted {
            slots.try_reserve(1)?;
            slots.push(id);
        }
        Ok(())
    }

    fn apply_edits(
        &mut self,
        p: SlotId,
        edits: &mut Vec<KeyedEdit>,
        mut inserted: Option<&mut Vec<SlotId>>,
    ) -> Result<(), CoreFault> {
        let positioned = self
            .session
            .keyed
            .get(p)
            .unwrap()
            .binding
            .render_with_position
            .is_some();
        let detached = self.session.detach_leading_rows(p, edits, positioned)?;
        let mut next = None;
        for (i, edit) in edits.drain(..).enumerate() {
            let prior = next.take();
            let c = self.session.keyed.get(p).unwrap();
            let n = c.order.len();
            let mut positions = 0..0;
            match edit {
                KeyedEdit::Insert { at, fields } => {
                    let text = c.label(&fields, at, 0)?;
                    let named = c.binding.named_text;
                    let is_declared = c.binding.declared_kind.is_some();
                    let mut point = match prior {
                        Some((index, point)) if index == at => point,
                        _ => InsertPoint::Before(c.order.select_logical(at).unwrap_or(p)),
                    };
                    let (kind, site) = if let Some(index) = c.binding.declared_kind {
                        let Some(Scalar::U32(tag)) = fields.get(usize::from(index)) else {
                            return Err(CoreFault::TypeMismatch);
                        };
                        let kind = LayoutKind::wire(*tag).ok_or(CoreFault::InvalidPlan)?;
                        (kind, None)
                    } else {
                        (LayoutKind::Text, Some(StyleSite::default()))
                    };
                    let id = self.mount_row(p, &mut point, &text, kind, site)?;
                    next = Some((at + 1, point));
                    if named {
                        self.stage_row_name::<true>(id, &fields)?;
                    }
                    let row_fields = RowFields::new(fields, is_declared, self.session, id);
                    self.install_row(p, id, at, row_fields, inserted.as_deref_mut())?;
                    positions = at + 1..n + 1;
                }
                KeyedEdit::Update { id, fields } => {
                    let row = c.row(id).ok_or(CoreFault::StaleBase)?;
                    if row.equals_fields(&fields) {
                        continue;
                    }
                    let is_declared = c.binding.declared_kind.is_some();
                    let renamed = c.binding.named_text && row.renamed_after_text(&fields);
                    if !row.text_field_eq(
                        c.binding.text_field as usize,
                        &fields[c.binding.text_field as usize],
                    ) {
                        let pos = row.position;
                        let text = c.label(&fields, pos, row.local_count)?;
                        self.set_text(id, &text)?;
                    }
                    if renamed {
                        self.stage_row_name::<false>(id, &fields)?;
                    }
                    let row_fields = RowFields::new(fields, is_declared, self.session, id);
                    let c = self.session.keyed.edit(p);
                    c.rows.get_mut(id.bits()).unwrap().fields = row_fields;
                    #[cfg(debug_assertions)]
                    {
                        c.visits += 1;
                    }
                }
                KeyedEdit::Delete(id) => {
                    let key = if c.unindexed() {
                        None
                    } else {
                        Some(
                            c.row(id)
                                .ok_or(CoreFault::StaleBase)?
                                .key(c.schema.key_field)
                                .ok_or(CoreFault::StaleBase)?
                                .clone(),
                        )
                    };
                    let c = self.session.keyed.edit(p);
                    if positioned || i >= detached {
                        let (at, _) = c.order.remove_in_turn(id)?;
                        positions = at..n - 1;
                    }
                    if let Some(key) = &key {
                        c.drop_key(key);
                    }
                    c.rows.remove(id.bits());
                    #[cfg(debug_assertions)]
                    {
                        c.visits += 1;
                    }
                    self.retire_row(id, (i < detached).then_some(p))?;
                }
                KeyedEdit::Move { id, .. } | KeyedEdit::MoveBefore { id, .. } => {
                    let old = c.order.rank_logical(id)?;
                    let to = match edit {
                        KeyedEdit::Move {
                            dest_after_removal, ..
                        } => dest_after_removal,
                        KeyedEdit::MoveBefore { anchor, .. } => {
                            let rank = anchor.map_or(Ok(n), |a| c.order.rank_logical(a))?;
                            rank - u32::from(rank > old)
                        }
                        _ => unreachable!(),
                    };
                    if old == to {
                        continue;
                    }
                    let c = self.session.keyed.edit(p);
                    c.order.move_in_turn(id, to)?;
                    let anchor = c.order.select_logical(to + 1).ok();
                    self.session
                        .place_child(p, id, anchor.unwrap_or(p), Some(to > old))?;
                    positions = old.min(to)..old.max(to) + 1;
                }
            }
            if positioned {
                for pos in positions {
                    let c = self.session.keyed.edit(p);
                    let id = c.order.select_logical(pos)?;
                    let row = c.row(id).unwrap();
                    let text = c.held_label(row, pos, row.local_count)?;
                    c.rows.get_mut(id.bits()).unwrap().position = pos;
                    #[cfg(debug_assertions)]
                    {
                        c.visits += 1;
                    }
                    self.set_text(id, &text)?;
                }
            }
        }
        Ok(())
    }
}
