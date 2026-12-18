//! Persistent radix directories for the immutable reader and the dirty suffix.
//! Slice 1 text nodes are siblings at the scene root, ordered by stable slot.
use crate::layout_seam::Extended;
use crate::splices::{
    coalesce_splices, ChildOrder, D2Splice, PendingSplices, SceneBase, SpliceEdit, TurnSplices,
};
use crate::{
    shared::{Handle, Pool},
    slot::{SlotId, SLOT_LIMIT},
    CoreFault,
};
#[cfg(debug_assertions)]
use alloc::rc::Rc;
use alloc::{string::String, vec::Vec};
#[cfg(debug_assertions)]
use core::cell::Cell;
use core::{cell::RefCell, fmt};

#[derive(Clone)]
pub struct Text(pub(crate) Handle<String>);
impl Text {
    pub fn try_string(&self) -> Result<String, CoreFault> {
        self.0.read(|s| owned_text(s))
    }
    pub fn with_str<R>(&self, read: impl FnOnce(&str) -> R) -> R {
        self.0.read(|s| read(s))
    }
    pub fn starts_with(&self, prefix: &str) -> bool {
        self.0.read(|s| s.starts_with(prefix))
    }
    fn len(&self) -> usize {
        self.0.read(String::len)
    }
}
pub(crate) fn owned_text(s: &str) -> Result<String, CoreFault> {
    let mut text = String::new();
    text.try_reserve_exact(s.len())?;
    text.push_str(s);
    Ok(text)
}
impl PartialEq for Text {
    fn eq(&self, other: &Self) -> bool {
        self.0.identical(&other.0) || self.0.read(|a| other.0.read(|b| a == b))
    }
}
impl Eq for Text {}
impl PartialEq<&str> for Text {
    fn eq(&self, other: &&str) -> bool {
        self.0.read(|s| s == *other)
    }
}
impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.try_string().map_err(|_| fmt::Error)?.fmt(f)
    }
}

#[path = "scene_delta_columns.rs"]
pub mod columns;
#[path = "scene_delta_properties.rs"]
mod properties;
pub use properties::{DisplayFields, Field, Operand, Properties, StringProperty};
pub(crate) use properties::{PropertyStorage, PropertyWrite};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextNode {
    /// Presentation generation of this mount, independent of slot quarantine.
    pub mount_generation: u32,
    /// Host node number assigned at mount time, deterministic across replay.
    pub number: u32,
    pub id: SlotId,
    pub text: Text,
    pub properties: Properties,
    pub layout: Option<crate::layout_seam::LayoutOutput>,
}

#[derive(Default, Copy, Clone, Debug, PartialEq, Eq)]
pub struct CoreCounters {
    pub window_row_visits: u64,
    pub arena_row_visits: u64,
    pub settlement_row_visits: u64,
    pub journal_replays: u64,
    pub directory_visits: u64,
    pub pages_prepared: u64,
    pub reader_row_reads: u64,
    pub delta_row_reads: u64,
    pub published_bytes: u64,
    pub wakes: u64,
}

const WIDTH: usize = 16;
const ROOT_SHIFT: u32 = 12;
const _: () = assert!(SLOT_LIMIT == 1 << (ROOT_SHIFT + 4));
#[derive(Clone)]
struct Link<T> {
    page: Handle<Page<T>>,
    len: u32,
}
#[derive(Clone)]
enum Page<T> {
    Branch([Option<Link<T>>; WIDTH]),
    Leaf {
        occupied: u16,
        rows: [Option<Handle<T>>; WIDTH],
    },
}
struct Tree<T> {
    pool: Pool<Page<T>>,
    values: Pool<T>,
    #[cfg(debug_assertions)]
    row_reads: Rc<Cell<u64>>,
    root: Option<Link<T>>,
}
impl<T: Clone> Clone for Tree<T> {
    fn clone(&self) -> Self {
        Self {
            pool: self.pool.clone(),
            values: self.values.clone(),
            #[cfg(debug_assertions)]
            row_reads: self.row_reads.clone(),
            root: self.root.clone(),
        }
    }
}
impl<T> Default for Tree<T> {
    fn default() -> Self {
        Self {
            pool: Pool::default(),
            values: Pool::default(),
            #[cfg(debug_assertions)]
            row_reads: Rc::default(),
            root: None,
        }
    }
}
impl<T: Clone> Tree<T> {
    fn empty_like(&self) -> Self {
        Self {
            pool: self.pool.clone(),
            values: self.values.clone(),
            #[cfg(debug_assertions)]
            row_reads: self.row_reads.clone(),
            root: None,
        }
    }
    fn read_row<'a>(&self, value: &'a Handle<T>) -> core::cell::Ref<'a, T> {
        #[cfg(debug_assertions)]
        self.row_reads.set(self.row_reads.get().saturating_add(1));
        value.get()
    }
    fn len(&self) -> u32 {
        self.root.as_ref().map_or(0, |r| r.len)
    }
    async fn drop_async(self) {
        self.drop_with_async(async |_| {}).await;
    }
    async fn drop_with_async<F>(mut self, mut drop_val: F)
    where
        F: AsyncFnMut(T),
    {
        let Some(root) = self.root.take() else {
            return;
        };
        let mut stack = alloc::vec![root];
        let mut dropped = 0usize;
        while let Some(link) = stack.pop() {
            let Some(page) = link.page.take_sole() else {
                continue;
            };
            match page {
                Page::Branch(children) => {
                    for child in children.into_iter().flatten() {
                        stack.push(child);
                    }
                }
                Page::Leaf { rows, .. } => {
                    for row in rows.into_iter().flatten() {
                        if let Some(val) = row.take_sole() {
                            drop_val(val).await;
                        }
                    }
                }
            }
            dropped += 1;
            if dropped % 16 == 0 {
                crate::stepped::yield_checkpoint().await;
            }
        }
    }
    fn get(&self, slot: u32) -> Option<T> {
        self.at(slot, |r| self.read_row(r).clone())
    }
    fn at<R>(&self, slot: u32, read: impl FnOnce(&Handle<T>) -> R) -> Option<R> {
        if slot >= SLOT_LIMIT {
            return None;
        }
        // Each page is read where it is: a lookup retains none of the pages on its path.
        fn walk<T, R>(
            link: &Link<T>,
            shift: u32,
            slot: u32,
            read: impl FnOnce(&Handle<T>) -> R,
        ) -> Option<R> {
            let i = ((slot >> shift) & 15) as usize;
            link.page.read(|p| match p {
                Page::Branch(b) if shift != 0 => walk(b[i].as_ref()?, shift - 4, slot, read),
                Page::Leaf { rows, .. } if shift == 0 => rows[i].as_ref().map(read),
                _ => None,
            })
        }
        walk(self.root.as_ref()?, ROOT_SHIFT, slot, read)
    }
    fn rank(&self, slot: u32) -> u32 {
        let mut rank = 0;
        let mut link = self.root.clone();
        for shift in [12, 8, 4, 0] {
            let Some(current) = link else { break };
            let i = ((slot >> shift) & 15) as usize;
            link = current.page.read(|p| match p {
                Page::Branch(b) => {
                    rank += b[..i].iter().flatten().map(|l| l.len).sum::<u32>();
                    b[i].clone()
                }
                Page::Leaf { occupied, .. } => {
                    rank += (occupied & ((1 << i) - 1)).count_ones();
                    None
                }
            });
        }
        rank
    }
    fn set(
        &mut self,
        slot: u32,
        value: Option<T>,
        #[cfg(debug_assertions)] counts: &mut CoreCounters,
    ) -> Result<(), CoreFault> {
        if slot >= SLOT_LIMIT {
            return Err(CoreFault::OutOfBounds);
        }
        let row = value.map(|v| self.values.put(v)).transpose()?;
        self.set_handle(
            slot,
            row,
            #[cfg(debug_assertions)]
            counts,
        )
    }
    fn set_handle(
        &mut self,
        slot: u32,
        value: Option<Handle<T>>,
        #[cfg(debug_assertions)] counts: &mut CoreCounters,
    ) -> Result<(), CoreFault> {
        let mut root = self.root.take();
        let result = self.write(
            &mut root,
            ROOT_SHIFT,
            slot,
            value,
            #[cfg(debug_assertions)]
            counts,
        );
        self.root = root;
        result
    }
    /// Whether `slot` holds a row under `link`.
    fn holds(link: &Link<T>, shift: u32, slot: u32) -> bool {
        let i = ((slot >> shift) & 15) as usize;
        link.page.read(|p| match p {
            Page::Branch(b) if shift != 0 => {
                (b[i].as_ref()).is_some_and(|child| Self::holds(child, shift - 4, slot))
            }
            Page::Leaf { rows, .. } if shift == 0 => rows[i].is_some(),
            _ => false,
        })
    }
    /// Set `slot` under `link`. The page written is this tree's own: one it alone holds,
    /// under pages it alone holds, is written where it is; one another tree shares is
    /// copied first, and so is each page below it, which that tree reaches too; a place
    /// with no page takes an empty one. A removal is decided before a page is asked for:
    /// under no page it removes nothing, and the only row under `link` takes its pages
    /// with it, so emptying a tree allocates nothing. A refusal leaves what `link` holds
    /// as it was.
    fn write(
        &self,
        link: &mut Option<Link<T>>,
        shift: u32,
        slot: u32,
        value: Option<Handle<T>>,
        #[cfg(debug_assertions)] counts: &mut CoreCounters,
    ) -> Result<(), CoreFault> {
        #[cfg(debug_assertions)]
        {
            counts.directory_visits += 1;
        }
        if value.is_none() {
            match link.as_ref() {
                None => return Ok(()),
                Some(only) if only.len == 1 && Self::holds(only, shift, slot) => {
                    *link = None;
                    return Ok(());
                }
                Some(_) => {}
            }
        }
        if !link.as_ref().is_some_and(|l| l.page.sole()) {
            let (page, len) = match link.as_ref() {
                Some(shared) => (shared.page.read(Clone::clone), shared.len),
                None if shift == 0 => {
                    let rows = core::array::from_fn(|_| None);
                    (Page::Leaf { occupied: 0, rows }, 0)
                }
                None => (Page::Branch(core::array::from_fn(|_| None)), 0),
            };
            *link = Some(Link {
                len,
                page: self.pool.put(page)?,
            });
        }
        let Some(own) = link.as_mut() else {
            return Ok(());
        };
        let i = ((slot >> shift) & 15) as usize;
        // A leaf takes the row; a branch gives up the child the slot lies under, which is
        // written in turn and put back. The row replaced is released once the page is no
        // longer held for writing.
        let below = own.page.write(|p| match p {
            Page::Leaf { occupied, rows } => {
                let bit = 1 << i;
                *occupied = (*occupied & !bit) | if value.is_some() { bit } else { 0 };
                Err((
                    occupied.count_ones(),
                    core::mem::replace(&mut rows[i], value),
                ))
            }
            Page::Branch(b) => Ok((b[i].take(), value)),
        });
        let mut result = Ok(());
        match below {
            Err((len, _replaced)) => own.len = len,
            Ok((mut child, value)) => {
                let siblings = own.len - child.as_ref().map_or(0, |c| c.len);
                result = match shift.checked_sub(4) {
                    Some(shift) => self.write(
                        &mut child,
                        shift,
                        slot,
                        value,
                        #[cfg(debug_assertions)]
                        counts,
                    ),
                    None => Err(CoreFault::OutOfBounds),
                };
                // The place was emptied above, so nothing is released as the child returns.
                let len = siblings + child.as_ref().map_or(0, |c| c.len);
                own.len = own.page.write(|p| match p {
                    Page::Branch(b) => {
                        core::mem::forget(core::mem::replace(&mut b[i], child));
                        len
                    }
                    Page::Leaf { occupied, .. } => occupied.count_ones(),
                });
            }
        }
        if own.len == 0 {
            *link = None;
        }
        result?;
        #[cfg(debug_assertions)]
        if link.is_some() {
            counts.pages_prepared += 1;
        }
        Ok(())
    }
    fn select(&self, mut index: u32) -> Option<T> {
        let mut link = self.root.clone()?;
        for _ in 0..3 {
            link = link.page.read(|p| {
                let Page::Branch(b) = p else { return None };
                b.iter()
                    .flatten()
                    .find(|l| {
                        if index < l.len {
                            true
                        } else {
                            index -= l.len;
                            false
                        }
                    })
                    .cloned()
            })?;
        }
        link.page.read(|p| match p {
            Page::Leaf { occupied, rows } => {
                let mut remaining = *occupied;
                for _ in 0..index {
                    remaining &= remaining.checked_sub(1)?;
                }
                rows.get(remaining.trailing_zeros() as usize)?
                    .as_ref()
                    .map(|r| self.read_row(r).clone())
            }
            _ => None,
        })
    }
}

#[derive(Clone, Default)]
pub struct ReaderProjection {
    pub(crate) epoch: u64,
    nodes: Tree<TextNode>,
    directed: Option<Tree<SlotId>>,
    orders: crate::directory::Directory<ChildOrder>,
    /// The border paint and scroll bounds of each node whose record has either.
    extended: crate::directory::Directory<Extended>,
    /// Reverse lookup from mount-time host number (> SLOT_LIMIT) to live SlotId.
    numbers: crate::directory::Directory<SlotId>,
}
pub enum TextQuery<'a> {
    Text,
    Field { mask: Option<&'a str> },
}

impl ReaderProjection {
    pub(crate) async fn drop_async(self) {
        self.nodes.drop_async().await;
        if let Some(directed) = self.directed {
            directed.drop_async().await;
        }
        self.orders
            .drop_with_async(async |order| order.drop_async().await)
            .await;
        self.extended.drop_async().await;
        self.numbers.drop_async().await;
    }
    #[cfg(debug_assertions)]
    pub(crate) fn reclaims(&self) -> u64 {
        self.nodes.pool.reclaims()
            + self.nodes.values.reclaims()
            + self
                .directed
                .as_ref()
                .map_or(0, |t| t.pool.reclaims() + t.values.reclaims())
    }
    pub fn child_order(&self, parent: SlotId) -> ChildOrder {
        self.orders.get(parent.bits()).cloned().unwrap_or_default()
    }
    fn directed(&self, id: SlotId) -> bool {
        self.directed.as_ref().and_then(|t| t.get(id.slot)) == Some(id)
    }
    pub(crate) fn set_directed(
        &mut self,
        id: SlotId,
        directed: bool,
        #[cfg(debug_assertions)] counts: &mut CoreCounters,
    ) -> Result<(), CoreFault> {
        if directed != self.directed(id) {
            self.directed.get_or_insert_with(Default::default).set(
                id.slot,
                directed.then_some(id),
                #[cfg(debug_assertions)]
                counts,
            )?
        }
        Ok(())
    }
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn len(&self) -> u32 {
        self.nodes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn get(&self, id: SlotId) -> Option<TextNode> {
        self.nodes.get(id.slot).filter(|n| n.id == id)
    }
    /// The border paint and scroll bounds a node's record carries, where it has either.
    pub fn extended(&self, id: SlotId) -> Option<Extended> {
        self.extended.get(id.bits()).copied()
    }
    pub(crate) fn set_extended(&mut self, id: SlotId, value: Option<Extended>) {
        match value {
            Some(v) => self.extended.put(id.bits(), v),
            None if self.extended.get(id.bits()).is_some() => self.extended.remove(id.bits()),
            None => {}
        }
    }
    pub fn texts(
        &self,
        root: Option<SlotId>,
        mut include: impl FnMut(SlotId) -> bool,
    ) -> Result<Vec<String>, CoreFault> {
        self.shown_texts(root, |id| include(id).then_some(TextQuery::Text))
    }

    /// Read visible text and field values in display order. Secure fields supply
    /// their replacement string so their contents never leave the reader. Field
    /// controls are leaves of the walk so internal children (such as a `select`'s
    /// `option` rows) do not leak into text queries.
    pub fn shown_texts<'a>(
        &self,
        root: Option<SlotId>,
        mut role: impl FnMut(SlotId) -> Option<TextQuery<'a>>,
    ) -> Result<Vec<String>, CoreFault> {
        let mut texts = Vec::new();
        let mut pending: Vec<_> = root.into_iter().collect();
        while let Some(id) = pending.pop() {
            let row = self.get(id).ok_or(CoreFault::StaleSlot)?;
            match role(row.id) {
                Some(TextQuery::Text) => texts.push(row.text.try_string()?),
                Some(TextQuery::Field { mask }) => {
                    if let Some(value) = row.properties.string(StringProperty::Value) {
                        let text = match mask.filter(|_| value != "") {
                            Some(mask) => owned_text(mask)?,
                            None => value.try_string()?,
                        };
                        texts.push(text);
                    }
                    continue;
                }
                None => {}
            }
            let order = self.child_order(id);
            for i in (0..order.len()).rev() {
                pending.push(order.get(i).ok_or(CoreFault::StaleBase)?);
            }
        }
        Ok(texts)
    }
    pub fn ancestor(
        &self,
        mut id: SlotId,
        mut accepts: impl FnMut(SlotId) -> bool,
    ) -> Option<SlotId> {
        loop {
            if accepts(id) {
                return Some(id);
            }
            id = self.get(id)?.layout?.parent?;
        }
    }
    /// Read each mounted node once, in displayed preorder.
    pub fn preorder(
        &self,
        roots: &[SlotId],
    ) -> impl Iterator<Item = Result<(TextNode, Vec<SlotId>), CoreFault>> + '_ {
        let mut pending: Vec<_> = roots.iter().rev().copied().collect();
        core::iter::from_fn(move || {
            let id = pending.pop()?;
            Some((|| {
                let row = self.get(id).ok_or(CoreFault::StaleSlot)?;
                let order = self.child_order(id);
                let children = (0..order.len())
                    .map(|i| order.get(i).ok_or(CoreFault::StaleBase))
                    .collect::<Result<Vec<_>, _>>()?;
                pending.extend(children.iter().rev().copied());
                Ok((row, children))
            })())
        })
    }
    pub fn current(&self, slot: u32) -> Option<SlotId> {
        self.nodes.at(slot, |h| self.nodes.read_row(h).id)
    }
    /// The host node number assigned to `id` at mount time.
    pub fn number(&self, id: SlotId) -> Option<u32> {
        if id.generation == 0 {
            return Some(id.slot + 1);
        }
        self.nodes
            .at(id.slot, |h| h.read(|n| (n.id == id).then_some(n.number)))
            .flatten()
    }
    /// Resolve a host node number to its live mounted slot, before or after publication.
    pub fn resolve(&self, number: u32) -> Option<SlotId> {
        let id = if number <= SLOT_LIMIT {
            SlotId {
                slot: number.checked_sub(1)?,
                generation: 0,
            }
        } else {
            *self.numbers.get(number.into())?
        };
        (self.current(id.slot) == Some(id)).then_some(id)
    }
    pub fn node_at(&self, index: u32) -> Option<TextNode> {
        self.nodes.select(index)
    }
    pub(crate) fn set(
        &mut self,
        slot: u32,
        node: Option<TextNode>,
        #[cfg(debug_assertions)] counts: &mut CoreCounters,
    ) -> Result<Option<Handle<TextNode>>, CoreFault> {
        if slot >= SLOT_LIMIT {
            return Err(CoreFault::OutOfBounds);
        }
        let old_number = self.nodes.at(slot, |h| h.read(|n| n.number));
        let new_entry = node.as_ref().map(|n| (n.number, n.id));
        let row = node.map(|n| self.nodes.values.put(n)).transpose()?;
        self.nodes.set_handle(
            slot,
            row.clone(),
            #[cfg(debug_assertions)]
            counts,
        )?;
        if let Some(old) = old_number.filter(|&n| n > SLOT_LIMIT) {
            if new_entry.map(|(n, _)| n) != Some(old) {
                self.numbers.remove(old.into());
            }
        }
        if let Some((num, id)) = new_entry.filter(|&(n, _)| n > SLOT_LIMIT) {
            if old_number != Some(num) {
                self.numbers.put(num.into(), id);
            }
        }
        Ok(row)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeEdit {
    Created(TextNode),
    Updated(TextNode),
    Removed(SlotId),
}
impl NodeEdit {
    fn id(&self) -> SlotId {
        match self {
            Self::Created(n) | Self::Updated(n) => n.id,
            Self::Removed(id) => *id,
        }
    }
}
#[derive(Clone)]
enum StoredEdit {
    Created(Handle<TextNode>),
    Updated(Handle<TextNode>),
    Removed(SlotId),
}
impl StoredEdit {
    fn id(&self) -> SlotId {
        match self {
            Self::Created(n) | Self::Updated(n) => n.read(|n| n.id),
            Self::Removed(id) => *id,
        }
    }
    fn unpack(self) -> NodeEdit {
        match self {
            Self::Created(n) => NodeEdit::Created(n.read(Clone::clone)),
            Self::Updated(n) => NodeEdit::Updated(n.read(Clone::clone)),
            Self::Removed(id) => NodeEdit::Removed(id),
        }
    }
    fn encoded_len(&self) -> usize {
        match self {
            Self::Created(n) | Self::Updated(n) => {
                13 + usize::from(matches!(self, Self::Created(_))) * 4
                    + n.read(|n| {
                        n.text.len() + n.properties.bytes() + n.layout.map_or(0, |l| l.wire_size())
                    })
            }
            Self::Removed(_) => 13,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildSplice {
    pub index: u32,
    pub remove_count: u32,
    pub inserted: Option<SlotId>,
}
pub(crate) struct SpliceBatch {
    pub base: SceneBase,
    pub parent: SlotId,
    pub edits: Vec<SpliceEdit>,
}
#[derive(Clone)]
struct EditRecord {
    /// Retained only while this update can still compose with a later turn.
    /// Freezing releases it before the revision leaves the session.
    original: RefCell<Option<Handle<TextNode>>>,
    edit: StoredEdit,
    directed: bool,
    promoted: bool,
    /// Which of a border, scroll bounds and typography follow the record's layout, and in
    /// [`EditRecord::ORIGINAL`] whether the row the pending delta began from had any.
    extended: u8,
}
impl EditRecord {
    const ORIGINAL: u8 = 0x80;
    fn bytes(&self) -> usize {
        self.edit.encoded_len()
            + Extended::wire_size(self.extended & !Self::ORIGINAL)
            + usize::from(self.promoted) * 4
            - usize::from(self.directed && !matches!(self.edit, StoredEdit::Updated(_))) * 4
    }
}
impl Link<EditRecord> {
    fn release_originals(&self) {
        self.page.read(|page| match page {
            Page::Branch(links) => {
                for link in links.iter().flatten() {
                    link.release_originals();
                }
            }
            Page::Leaf { rows, .. } => {
                for row in rows.iter().flatten() {
                    row.read(|r| drop(r.original.take()));
                }
            }
        })
    }
}
#[derive(Clone, Default)]
pub(crate) struct Pending {
    updates: u32,
    /// XOR of the updated slots, naming the remaining original when only one stands.
    updated_slots: u32,
    edits: Tree<EditRecord>,
    children: Option<Tree<PendingSplices>>,
    bytes: usize,
}
impl Pending {
    pub(crate) async fn drop_async(self) {
        self.edits.drop_async().await;
        if let Some(children) = self.children {
            children
                .drop_with_async(async |p| p.drop_async().await)
                .await;
        }
    }
    pub fn any(&self) -> bool {
        self.edits.len() != 0 || self.children.as_ref().is_some_and(|t| t.len() != 0)
    }
    pub fn empty_like(&self) -> Self {
        Self {
            updates: 0,
            updated_slots: 0,
            edits: Tree {
                pool: self.edits.pool.clone(),
                values: self.edits.values.clone(),
                #[cfg(debug_assertions)]
                row_reads: self.edits.row_reads.clone(),
                root: None,
            },
            children: self.children.as_ref().map(Tree::empty_like),
            bytes: 0,
        }
    }
    pub fn splice(
        &mut self,
        batch: &SpliceBatch,
        reader: &mut ReaderProjection,
        epoch: u64,
        #[cfg(debug_assertions)] counts: &mut CoreCounters,
    ) -> Result<(), CoreFault> {
        self.splice_edits(
            batch.base,
            batch.parent,
            &batch.edits,
            reader,
            epoch,
            #[cfg(debug_assertions)]
            counts,
        )
    }
    pub(crate) fn splice_edits(
        &mut self,
        base: SceneBase,
        parent: SlotId,
        edits: &[SpliceEdit],
        reader: &mut ReaderProjection,
        epoch: u64,
        #[cfg(debug_assertions)] counts: &mut CoreCounters,
    ) -> Result<(), CoreFault> {
        let children = self.children.get_or_insert_with(Default::default);
        let old = children.get(parent.slot);
        let mut p = old
            .clone()
            .unwrap_or_else(|| PendingSplices::new(base, parent, reader.child_order(parent)));
        // Acknowledging a flight changes the named base, but the suffix already
        // references precisely that order. Other parents may have advanced the epoch.
        p.base = base;
        let next = coalesce_splices(
            &p,
            TurnSplices {
                base,
                parent,
                head: epoch,
                anchors: &[],
                edits,
            },
        )?;
        let bytes = next.encoded_len();
        self.bytes = (self.bytes - old.map_or(0, |p| p.encoded_len()))
            .checked_add(bytes)
            .ok_or(CoreFault::IntegerOverflow)?;
        if next.order().is_empty() {
            reader.orders.remove(parent.bits())
        } else {
            reader.orders.put(parent.bits(), next.order().clone())
        }
        children.set(
            parent.slot,
            (bytes != 0).then_some(next),
            #[cfg(debug_assertions)]
            counts,
        )
    }
    pub fn compose(
        &mut self,
        base: &ReaderProjection,
        id: SlotId,
        new: Option<Handle<TextNode>>,
        extended: Option<Extended>,
        directed: bool,
        #[cfg(debug_assertions)] counts: &mut CoreCounters,
    ) -> Result<(), CoreFault> {
        let record = self.edits.at(id.slot, Clone::clone);
        let previous = record.as_ref().map(|r| self.edits.read_row(r));
        let was_update = previous
            .as_ref()
            .is_some_and(|r| matches!(r.edit, StoredEdit::Updated(_)));
        let original = match &previous {
            Some(r) => r.original.borrow().clone(),
            None => base.nodes.at(id.slot, Clone::clone),
        };
        // A row's border and scroll bounds are known exactly at its first edit; past it the
        // record says only whether the original had either, and an update of one that had
        // is never taken for its original (`1190/quiet-head`).
        let (original_extended, had) = match &previous {
            Some(r) if was_update => (None, r.extended & EditRecord::ORIGINAL != 0),
            Some(_) => (None, false),
            None => {
                let initial = base.extended(id);
                (initial, initial.is_some())
            }
        };
        let old = original
            .as_ref()
            .map(|row| base.nodes.read_row(row))
            .filter(|node| node.id == id);
        let old_directed = match &previous {
            None => base.directed(id),
            Some(_) => old
                .as_ref()
                .is_some_and(|n| n.layout.is_some_and(|l| l.parent.is_some())),
        };
        let promoted = old_directed && new.is_some() && !directed;
        let directed = directed || (old_directed && new.is_none());
        let changed = old
            .as_ref()
            .zip(new.as_ref())
            .is_some_and(|(old, new)| new.read(|n| n != &**old));
        let existed = old.is_some();
        drop(old);
        let edit = match (existed, new) {
            (false, None) => None,
            (true, None) => Some(StoredEdit::Removed(id)),
            (false, Some(new)) => Some(StoredEdit::Created(new)),
            (true, Some(new))
                if changed || original_extended != extended || had && previous.is_some() =>
            {
                Some(StoredEdit::Updated(new))
            }
            _ => None,
        };
        let is_update = matches!(edit, Some(StoredEdit::Updated(_)));
        let extended = match &edit {
            Some(StoredEdit::Created(n) | StoredEdit::Updated(n))
                if n.read(|n| n.layout.is_some()) =>
            {
                extended.map_or(0, |e| e.bits())
            }
            _ => 0,
        } | if is_update && had {
            EditRecord::ORIGINAL
        } else {
            0
        };
        let edit = edit.map(|edit| EditRecord {
            original: RefCell::new(original.filter(|_| is_update)),
            edit,
            directed,
            promoted,
            extended,
        });
        let bytes = (self.bytes - previous.as_deref().map_or(0, EditRecord::bytes))
            .checked_add(edit.as_ref().map_or(0, EditRecord::bytes))
            .ok_or(CoreFault::AllocationRefused)?;
        drop(previous);
        drop(record);
        self.edits.set(
            id.slot,
            edit,
            #[cfg(debug_assertions)]
            counts,
        )?;
        if is_update != was_update {
            self.updates = self.updates - u32::from(was_update) + u32::from(is_update);
            self.updated_slots ^= id.slot;
        }
        self.bytes = bytes;
        Ok(())
    }
}

/// What [`crate::CoreSession::pending_change`] reads of the pending delta.
#[derive(Default)]
pub struct PendingChange {
    pub updated: Vec<TextNode>,
    pub created: Vec<SlotId>,
    pub removed: Vec<SlotId>,
    pub parents: Vec<SlotId>,
}

/// Each record and its root-child splice apply in ascending slot order.
#[derive(Clone)]
pub struct SceneDelta {
    pending: Pending,
    head: ReaderProjection,
    /// Its bytes leave out each border.
    #[cfg(test)]
    pub(crate) unwritten_border: bool,
}
impl SceneDelta {
    pub fn records(&self) -> impl Iterator<Item = (NodeEdit, Option<ChildSplice>)> + '_ {
        (0..self.pending.edits.len()).filter_map(|i| {
            let EditRecord {
                edit,
                directed,
                promoted,
                ..
            } = self.pending.edits.select(i)?;
            let edit = edit.unpack();
            let id = edit.id();
            let splice = match edit {
                _ if directed => None,
                NodeEdit::Updated(_) if !promoted => None,
                _ => Some(ChildSplice {
                    index: self.head.nodes.rank(id.slot)
                        - self.head.directed.as_ref().map_or(0, |t| t.rank(id.slot)),
                    remove_count: u32::from(matches!(edit, NodeEdit::Removed(_))),
                    inserted: (promoted || matches!(edit, NodeEdit::Created(_))).then_some(id),
                }),
            };
            Some((edit, splice))
        })
    }
    /// The border and scroll bounds this revision froze for a node of its records, which its
    /// bytes encode whatever the session has done since.
    pub fn record_extended(&self, id: SlotId) -> Option<Extended> {
        self.head.extended(id)
    }
    pub fn child_splices(&self) -> impl Iterator<Item = D2Splice> + '_ {
        self.pending
            .children
            .iter()
            .flat_map(|t| (0..t.len()).flat_map(|i| t.select(i).unwrap().records()))
    }
    pub fn encode(&self) -> Result<Vec<u8>, CoreFault> {
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(self.pending.bytes)?;
        for (edit, splice) in self.records() {
            let id = edit.id();
            let fields = match &edit {
                NodeEdit::Created(n) | NodeEdit::Updated(n) if n.properties.present() => 0x80,
                _ => 0,
            };
            bytes.push(
                fields
                    | match &edit {
                        NodeEdit::Created(n) | NodeEdit::Updated(n)
                            if n.layout.is_some_and(|l| l.precise.is_some()) =>
                        {
                            0x20
                        }
                        _ => 0,
                    }
                    | match &edit {
                        NodeEdit::Created(n) | NodeEdit::Updated(n)
                            if n.layout.is_some_and(|l| l.has_presentation()) =>
                        {
                            0x40
                        }
                        _ => 0,
                    }
                    | match &edit {
                        NodeEdit::Created(n) | NodeEdit::Updated(n)
                            if n.layout.is_some() && self.extended(n.id).0 != 0 =>
                        {
                            0x10
                        }
                        _ => 0,
                    }
                    | match edit {
                        NodeEdit::Created(ref n) if splice.is_none() => {
                            if n.layout.is_some() {
                                7
                            } else {
                                6
                            }
                        }
                        NodeEdit::Removed(_) if splice.is_none() => 8,
                        NodeEdit::Updated(_) if splice.is_some() => 10,
                        NodeEdit::Created(ref n) if n.layout.is_some() => 4,
                        NodeEdit::Updated(ref n) if n.layout.is_some() => 5,
                        NodeEdit::Created(_) => 1,
                        NodeEdit::Updated(_) => 2,
                        NodeEdit::Removed(_) => 3,
                    },
            );
            bytes.extend_from_slice(&id.slot.to_le_bytes());
            bytes.extend_from_slice(&id.generation.to_le_bytes());
            if let NodeEdit::Created(n) | NodeEdit::Updated(n) = edit {
                bytes.extend_from_slice(
                    &u32::try_from(n.text.len())
                        .map_err(|_| CoreFault::OutOfBounds)?
                        .to_le_bytes(),
                );
                n.text.0.read(|v| bytes.extend_from_slice(v.as_bytes()));
                if let Some(layout) = n.layout {
                    let parent = layout.parent.unwrap_or(SlotId {
                        slot: u32::MAX,
                        generation: 0,
                    });
                    bytes.extend_from_slice(&parent.slot.to_le_bytes());
                    bytes.extend_from_slice(&parent.generation.to_le_bytes());
                    for v in [
                        layout.rect.x,
                        layout.rect.y,
                        layout.rect.width,
                        layout.rect.height,
                        layout.baseline,
                        if layout.text.precise_size == 0 {
                            layout.font_size
                        } else {
                            layout.text.precise_size as i32
                        },
                    ] {
                        bytes.extend_from_slice(&v.to_le_bytes());
                    }
                    bytes.extend_from_slice(&layout.color.to_le_bytes());
                    bytes.extend_from_slice(&[layout.direction as u8, layout.display as u8]);
                    if layout.has_presentation() {
                        bytes.extend_from_slice(&[
                            layout.text.flags(),
                            layout.text.alignment,
                            layout.appearance | u8::from(layout.relative) << 2,
                        ]);
                        bytes.extend_from_slice(&layout.text.weight.to_le_bytes());
                        let start = layout.text.start;
                        if start != Default::default() {
                            bytes.push(u8::from(start.weight_said) | start.leading_flags());
                            bytes.extend_from_slice(&start.weight.to_le_bytes());
                            bytes.extend_from_slice(&start.leading.to_le_bytes());
                        }
                        layout
                            .text
                            .face
                            .encode(layout.text.ink_flags(), layout.dark, &mut bytes);
                    }
                    if let Some(frame) = layout.precise {
                        for v in frame.bits() {
                            bytes.extend_from_slice(&v.to_le_bytes());
                        }
                    }
                    #[cfg(exact_typography)]
                    bytes.extend_from_slice(&layout.content_baseline.to_le_bytes());
                    let (extended, beside) = self.extended(n.id);
                    let beside = beside.unwrap_or_default();
                    if extended != 0 {
                        bytes.push(extended);
                    }
                    if extended & 1 != 0 {
                        let border = beside.border;
                        for w in border.widths {
                            bytes.extend_from_slice(&w.to_le_bytes());
                        }
                        for (light, dark) in border.colours {
                            bytes.extend_from_slice(&light.to_le_bytes());
                            bytes.extend_from_slice(&dark.to_le_bytes());
                        }
                        bytes.push(border.roles);
                    }
                    if let Some(s) = beside.scroll().filter(|_| extended & 2 != 0) {
                        for v in [
                            s.left,
                            s.top,
                            s.width,
                            s.height,
                            s.overflow_width,
                            s.overflow_height,
                            s.overflow_bottom,
                        ] {
                            bytes.extend_from_slice(&v.to_le_bytes());
                        }
                    }
                    if extended & 4 != 0 {
                        let t = beside.typography;
                        bytes.extend_from_slice(&t.spacing.to_le_bytes());
                        bytes.extend_from_slice(&t.clamp.to_le_bytes());
                        bytes.extend_from_slice(&[t.whitespace, t.overflow, t.decoration]);
                    }
                    if let Some(interactive) = beside.interactive {
                        bytes.push(interactive.into());
                    }
                    if extended & 64 != 0 {
                        bytes.extend_from_slice(&beside.paint_body.to_le_bytes());
                    }
                }
                n.properties.encode(&mut bytes);
            }
            if let Some(s) = splice {
                bytes.extend_from_slice(&s.index.to_le_bytes());
            }
        }
        for s in self.child_splices() {
            bytes.push(9);
            for v in [
                s.parent.slot,
                s.parent.generation,
                s.index,
                s.remove_count,
                s.inserted_slice.len() as u32,
            ] {
                bytes.extend_from_slice(&v.to_le_bytes())
            }
            for id in s.inserted_slice {
                bytes.extend_from_slice(&id.slot.to_le_bytes());
                bytes.extend_from_slice(&id.generation.to_le_bytes())
            }
        }
        #[cfg(test)]
        if self.unwritten_border {
            return Ok(bytes);
        }
        debug_assert_eq!(bytes.len(), self.pending.bytes);
        Ok(bytes)
    }
    /// What follows a node's layout, bit 0 its border and bit 1 its scroll bounds, and the
    /// values the head holds.
    fn extended(&self, id: SlotId) -> (u8, Option<Extended>) {
        let e = self.head.extended(id);
        let bits = e.map_or(0, |e| e.bits());
        #[cfg(test)]
        if self.unwritten_border {
            return (bits & !1, e);
        }
        (bits, e)
    }
}
pub struct PublishedRevision {
    pub base: u64,
    pub epoch: u64,
    pub delta: SceneDelta,
}
#[derive(Default)]
pub(crate) struct Scene {
    pub reader: ReaderProjection,
    acked: u64,
    flight: Option<u64>,
    pub pending: Pending,
}
impl Scene {
    #[cfg(debug_assertions)]
    pub fn counters(&self, mut counters: CoreCounters) -> CoreCounters {
        counters.reader_row_reads = self.reader.nodes.row_reads.get()
            + self
                .reader
                .directed
                .as_ref()
                .map_or(0, |t| t.row_reads.get());
        counters.delta_row_reads = self.pending.edits.row_reads.get()
            + self
                .pending
                .children
                .as_ref()
                .map_or(0, |t| t.row_reads.get());
        counters
    }
    pub fn splice_base(&self) -> SceneBase {
        SceneBase {
            acknowledged: self.acked,
            frozen: self.flight,
            head: self.reader.epoch,
        }
    }
    pub fn visible(&self, id: SlotId) -> bool {
        // A removed published slot cannot be live again until its removal is acknowledged.
        match self.pending.edits.get(id.slot) {
            Some(r) => r.edit.id() == id && !matches!(r.edit, StoredEdit::Created(_)),
            None => self.reader.get(id).is_some(),
        }
    }
    pub fn take(
        &mut self,
        #[cfg(debug_assertions)] counts: &mut CoreCounters,
    ) -> Option<PublishedRevision> {
        if self.flight.is_some() || !self.pending.any() {
            return None;
        }
        let empty = self.pending.empty_like();
        let mut pending = core::mem::replace(&mut self.pending, empty);
        match pending.updates {
            0 => (),
            1 => {
                pending.edits.at(pending.updated_slots, |row| {
                    row.read(|r| drop(r.original.take()))
                });
            }
            _ => pending.edits.root.as_ref().unwrap().release_originals(),
        }
        pending.updates = 0;
        pending.updated_slots = 0;
        #[cfg(debug_assertions)]
        {
            counts.published_bytes += pending.bytes as u64;
        }
        #[cfg(debug_assertions)]
        {
            counts.wakes += 1;
        }
        self.flight = Some(self.reader.epoch);
        Some(PublishedRevision {
            base: self.acked,
            epoch: self.reader.epoch,
            delta: SceneDelta {
                pending,
                head: self.reader.clone(),
                #[cfg(test)]
                unwritten_border: false,
            },
        })
    }
    pub fn ack(&mut self, epoch: u64) -> Result<(), CoreFault> {
        if self.flight != Some(epoch) {
            return Err(CoreFault::StaleBase);
        }
        self.acked = epoch;
        self.flight = None;
        Ok(())
    }
}

impl crate::CoreSession {
    /// Give back what a bulk revision grew the pending delta's pools of records and pages
    /// to, once the revision is taken and its records released. Only a session whose plan
    /// mounts rows after boot publishes such a revision, and only its product calls this.
    pub fn release_records(&mut self) {
        let pending = &self.scene.pending;
        (
            pending.edits.values.give_back(),
            pending.edits.pool.give_back(),
        );
        if let Some(children) = &pending.children {
            (children.values.give_back(), children.pool.give_back());
        }
    }
    /// Whether the next delta can be taken without waiting for a receipt.
    pub fn has_revision(&self) -> bool {
        self.scene.flight.is_none() && self.scene.pending.any()
    }

    /// A live timer can join either the next delta or a publication awaiting its receipt.
    pub fn awaiting_presentation(&self) -> bool {
        self.scene.flight.is_some() || self.scene.pending.any()
    }

    /// The nodes the pending delta updates in place, each read once, or `None` when it
    /// creates, removes or moves a node, which only a walk of the head can publish.
    pub fn pending_updates(&self) -> Option<alloc::vec::Vec<TextNode>> {
        let pending = &self.scene.pending;
        if pending.children.as_ref().is_some_and(|t| t.len() != 0) {
            return None;
        }
        let mut updates = alloc::vec::Vec::new();
        for i in 0..pending.edits.len() {
            match pending.edits.select(i)? {
                EditRecord {
                    edit: StoredEdit::Updated(node),
                    promoted: false,
                    ..
                } => updates.push(node.read(Clone::clone)),
                _ => return None,
            }
        }
        Some(updates)
    }
    /// The pending delta's records, each read once: the nodes it updates, creates and
    /// removes, and the parents whose child order it changes, each alive in the head.
    /// `None` when a node joins or leaves the root list, or loses its parent and stays,
    /// which only a walk of the head can publish.
    pub fn pending_change(&self) -> Option<PendingChange> {
        let pending = &self.scene.pending;
        let mut change = PendingChange::default();
        for i in 0..pending.edits.len() {
            let EditRecord {
                edit,
                directed,
                promoted,
                ..
            } = pending.edits.select(i)?;
            match edit {
                _ if promoted => return None,
                StoredEdit::Updated(node) => change.updated.push(node.read(Clone::clone)),
                StoredEdit::Created(node) if directed => change.created.push(node.read(|n| n.id)),
                StoredEdit::Removed(id) if directed => change.removed.push(id),
                StoredEdit::Created(_) | StoredEdit::Removed(_) => return None,
            }
        }
        let created = |id: SlotId| {
            let edit = pending.edits.get(id.slot);
            matches!(
                edit,
                Some(EditRecord {
                    edit: StoredEdit::Created(_),
                    ..
                })
            )
        };
        for t in pending.children.iter() {
            for i in 0..t.len() {
                let parent = t.select(i)?.parent();
                if self.scene.reader.get(parent).is_some() && !created(parent) {
                    change.parents.push(parent);
                }
            }
        }
        Some(change)
    }
    /// Abandon an external publisher's frozen epoch and reserve the current head for
    /// a whole publication. The acknowledged epoch and slot quarantine still apply.
    /// Use this only when the host will receive the whole head, bypassing the delta.
    pub fn republish_whole(&mut self, refused: u64) -> Result<u64, CoreFault> {
        self.freeze_reader(Some(refused))
    }
    /// Freeze the reader for an external scene, including a visit-only publication.
    pub fn freeze_reader(&mut self, previous: Option<u64>) -> Result<u64, CoreFault> {
        let scene = &mut self.scene;
        if scene.flight != previous {
            return Err(CoreFault::StaleBase);
        }
        scene.flight = Some(scene.reader.epoch);
        scene.pending = scene.pending.empty_like();
        Ok(scene.reader.epoch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolving_a_reused_slot_leaves_the_text_pool_alone() {
        let mut session = crate::CoreSession::new(1);
        let first = session.turn(|t| t.create_text("first")).unwrap();
        let held = session.reader();
        let old = held.number(first).unwrap();
        session.turn(|t| t.remove(first)).unwrap();
        assert_eq!(session.reader().current(first.slot), None);
        let next = session.turn(|t| t.create_text("next")).unwrap();
        assert_eq!(next.slot, first.slot);
        let current = session.reader();
        let new = current.number(next).unwrap();
        let scratch = session.texts.put(String::new()).unwrap();
        scratch.write(|_| {
            assert_eq!(held.resolve(old), Some(first));
            assert_eq!(current.resolve(old), None);
            assert_eq!(current.resolve(new), Some(next));
        });
    }

    #[test]
    fn inspecting_a_scene_row_does_not_retain_its_fields() {
        use alloc::rc::Rc;
        let text = Rc::new(7);
        let tree = Tree::default();
        let row = tree.values.put(text.clone()).unwrap();
        let read = tree.read_row(&row);
        assert_eq!(Rc::strong_count(&text), 2);
        assert!(Rc::ptr_eq(&text, &read));
    }

    #[test]
    fn changing_one_sparse_page_keeps_ranks_in_its_siblings() {
        let mut tree = Tree::default();
        let mut set = |slot, value| {
            tree.set(
                slot,
                value,
                #[cfg(debug_assertions)]
                &mut CoreCounters::default(),
            )
            .unwrap();
            tree.clone()
        };
        for slot in [0, 15, 16, 255, 256, 4095] {
            set(slot, Some(slot));
        }
        let held = set(65535, Some(65535));
        let edited = set(16, Some(22));
        let removed = set(255, None);
        let again = set(255, None);
        for t in [&held, &edited] {
            assert_eq!((t.len(), t.rank(4095), t.select(6)), (7, 5, Some(65535)));
        }
        for t in [&removed, &again] {
            assert_eq!((t.len(), t.rank(4095), t.select(5)), (6, 4, Some(65535)));
            assert_eq!((t.get(255), t.select(2)), (None, Some(22)));
        }
        assert_eq!((held.get(255), held.select(2)), (Some(255), Some(16)));
    }

    #[test]
    fn originals_belong_only_to_unpublished_updates() {
        let mut session = crate::CoreSession::new(1);
        let (a, b) = session
            .turn(|t| Ok((t.create_text("a")?, t.create_text("b")?)))
            .unwrap();
        let first = session.take_revision().unwrap();
        session.acknowledge(first.epoch).unwrap();
        session
            .turn(|t| {
                t.set_text(a, "one")?;
                t.set_text(b, "two")
            })
            .unwrap();
        session.turn(|t| t.set_text(a, "a")).unwrap();
        let pending = &session.scene.pending;
        let holds = |p: &Pending, id: SlotId| {
            p.edits
                .get(id.slot)
                .is_some_and(|r| r.original.into_inner().is_some())
        };
        assert!(!holds(pending, a));
        assert!(holds(pending, b));
        let update = session.take_revision().unwrap();
        assert!(!holds(&update.delta.pending, b));
        assert!(!holds(&session.scene.pending, b));
        assert_eq!(update.delta.records().count(), 1);
    }

    /// Removing the last node asks the directory's pool for no page, though the frame
    /// shown still holds every page the node is under: with every slot of the pool in use
    /// and its next page refused, the removal commits an empty scene, the frame shown
    /// reads as it did, and the refusal still stands for the next page asked for. A core
    /// that copies a shared page before it knows the removal empties it is refused here.
    #[test]
    fn removing_the_last_node_asks_for_no_page() {
        let mut session = crate::CoreSession::new(1);
        let a = session.turn(|t| t.create_text("a")).unwrap();
        let first = session.take_revision().unwrap();
        session.acknowledge(first.epoch).unwrap();
        let shown = session.reader();
        let pool = session.scene.reader.nodes.pool.clone();
        let empty = || Page::Leaf {
            occupied: 0,
            rows: core::array::from_fn(|_| None),
        };
        let mut held = alloc::vec::Vec::new();
        pool.refuse_page();
        while let Ok(page) = pool.put(empty()) {
            held.push(page);
        }
        pool.refuse_page();
        assert_eq!(session.turn(|t| t.remove(a)), Ok(()));
        assert_eq!(session.reader().nodes.len(), 0);
        assert!(session.reader().get(a).is_none());
        assert_eq!(shown.nodes.len(), 1);
        assert!(shown.get(a).is_some());
        assert_eq!(pool.put(empty()).err(), Some(CoreFault::AllocationRefused));
        // A removal that leaves a row copies the shared pages it changes, as any write.
        let (b, c) = session
            .turn(|t| Ok((t.create_text("b")?, t.create_text("c")?)))
            .unwrap();
        let both = session.reader();
        session.turn(|t| t.remove(b)).unwrap();
        assert_eq!(session.reader().nodes.len(), 1);
        assert!(session.reader().get(c).is_some() && session.reader().get(b).is_none());
        assert!(both.get(b).is_some() && both.get(c).is_some());
        // Removing what no page holds changes nothing and asks for nothing.
        let mut tree = Tree::<u32>::default();
        #[cfg(debug_assertions)]
        let mut counts = CoreCounters::default();
        tree.pool.refuse_page();
        let removed = tree.set(
            7,
            None,
            #[cfg(debug_assertions)]
            &mut counts,
        );
        assert_eq!((removed, tree.len()), (Ok(()), 0));
        assert_eq!(tree.pool.allocated_slots(), 0);
    }
}
