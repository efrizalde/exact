//! Persistent AVL ropes for child identities and for the surviving spans of a
//! publication base. A freeze retains the identity root and starts one base span.
use crate::{CoreFault, SlotId};
use alloc::{rc::Rc, vec::Vec};

#[derive(Clone)]
enum Source {
    Base,
    Insert,
    Children(Rc<[SlotId]>),
}
#[derive(Clone)]
struct Span {
    source: Source,
    start: u32,
    len: u32,
}
impl Span {
    fn part(&self, offset: u32, len: u32) -> Self {
        Self {
            source: self.source.clone(),
            start: if matches!(self.source, Source::Insert) {
                0
            } else {
                self.start + offset
            },
            len,
        }
    }
    fn joins(&self, r: &Self) -> bool {
        match (&self.source, &r.source) {
            (Source::Insert, Source::Insert) => true,
            (Source::Base, Source::Base) => self.start + self.len == r.start,
            (Source::Children(a), Source::Children(b)) => {
                Rc::ptr_eq(a, b) && self.start + self.len == r.start
            }
            _ => false,
        }
    }
}
#[derive(Default, Clone)]
struct Rope(Option<Rc<Node>>);
struct Node {
    len: u32,
    height: u8,
    retains: u32,
    inserted: u32,
    first_base: Option<u32>,
    end_base: Option<u32>,
    monotone: bool,
    kind: Kind,
}
enum Kind {
    Leaf(Span),
    Fork(Rope, Rope),
}
impl Rope {
    fn children_span(ids: &[SlotId], len: u32) -> Self {
        Self::leaf(Span {
            source: Source::Children(Rc::from(ids)),
            start: 0,
            len,
        })
    }
    fn leaf(span: Span) -> Self {
        if span.len == 0 {
            return Self::default();
        }
        Self(Some(Rc::new(Node {
            len: span.len,
            height: 1,
            retains: u32::from(matches!(span.source, Source::Base)),
            inserted: if matches!(span.source, Source::Insert) {
                span.len
            } else {
                0
            },
            first_base: matches!(span.source, Source::Base).then_some(span.start),
            end_base: matches!(span.source, Source::Base).then(|| span.start + span.len),
            monotone: true,
            kind: Kind::Leaf(span),
        })))
    }
    fn len(&self) -> u32 {
        self.0.as_ref().map_or(0, |n| n.len)
    }
    fn height(&self) -> u8 {
        self.0.as_ref().map_or(0, |n| n.height)
    }
    fn fork(a: Self, b: Self) -> Self {
        let Some(l) = &a.0 else { return b };
        let Some(r) = &b.0 else { return a };
        Self(Some(Rc::new(Node {
            len: l.len + r.len,
            height: 1 + l.height.max(r.height),
            retains: l.retains + r.retains,
            inserted: l.inserted + r.inserted,
            first_base: l.first_base.or(r.first_base),
            end_base: r.end_base.or(l.end_base),
            monotone: l.monotone
                && r.monotone
                && l.end_base.zip(r.first_base).is_none_or(|(l, r)| l <= r),
            kind: Kind::Fork(a, b),
        })))
    }
    fn children(&self) -> (&Self, &Self) {
        let Kind::Fork(l, r) = &self.0.as_ref().unwrap().kind else {
            unreachable!()
        };
        (l, r)
    }
    fn balance(a: Self, b: Self) -> Self {
        if a.height() > b.height() + 1 {
            let (l, r) = a.children();
            if r.height() > l.height() {
                let (x, y) = r.children();
                return Self::fork(Self::fork(l.clone(), x.clone()), Self::fork(y.clone(), b));
            }
            return Self::fork(l.clone(), Self::fork(r.clone(), b));
        }
        if b.height() > a.height() + 1 {
            let (l, r) = b.children();
            if l.height() > r.height() {
                let (x, y) = l.children();
                return Self::fork(Self::fork(a, x.clone()), Self::fork(y.clone(), r.clone()));
            }
            return Self::fork(Self::fork(a, l.clone()), r.clone());
        }
        Self::fork(a, b)
    }
    pub(crate) async fn drop_async(mut self) {
        let Some(root) = self.0.take() else {
            return;
        };
        let mut stack = alloc::vec![root];
        let mut dropped = 0usize;
        while let Some(node) = stack.pop() {
            if let Ok(node) = Rc::try_unwrap(node) {
                if let Kind::Fork(mut l, mut r) = node.kind {
                    if let Some(r) = r.0.take() {
                        stack.push(r);
                    }
                    if let Some(l) = l.0.take() {
                        stack.push(l);
                    }
                }
                dropped += 1;
                if dropped % 64 == 0 {
                    crate::stepped::yield_checkpoint().await;
                }
            }
        }
    }
    fn join(a: Self, b: Self) -> Self {
        if a.height() > b.height() + 1 {
            let (l, r) = a.children();
            Self::balance(l.clone(), Self::join(r.clone(), b))
        } else if b.height() > a.height() + 1 {
            let (l, r) = b.children();
            Self::balance(Self::join(a, l.clone()), r.clone())
        } else {
            Self::fork(a, b)
        }
    }
    fn end(&self, last: bool) -> Option<&Span> {
        let mut node = self.0.as_deref()?;
        loop {
            match &node.kind {
                Kind::Leaf(s) => return Some(s),
                Kind::Fork(l, r) => node = (if last { r } else { l }).0.as_deref().unwrap(),
            }
        }
    }
    fn concat(a: Self, b: Self) -> Self {
        if let (Some(x), Some(y)) = (a.end(true), b.end(false)) {
            if x.joins(y) {
                let middle = Self::leaf(x.part(0, x.len + y.len));
                return Self::join(
                    Self::join(a.split(a.len() - x.len).0, middle),
                    b.split(y.len).1,
                );
            }
        }
        Self::join(a, b)
    }
    fn split(&self, index: u32) -> (Self, Self) {
        if index == 0 {
            return (Self::default(), self.clone());
        }
        if index == self.len() {
            return (self.clone(), Self::default());
        }
        match &self.0.as_ref().unwrap().kind {
            Kind::Leaf(s) => (
                Self::leaf(s.part(0, index)),
                Self::leaf(s.part(index, s.len - index)),
            ),
            Kind::Fork(l, r) if index <= l.len() => {
                let (a, b) = l.split(index);
                (a, Self::join(b, r.clone()))
            }
            Kind::Fork(l, r) => {
                let (a, b) = r.split(index - l.len());
                (Self::join(l.clone(), a), b)
            }
        }
    }
    fn replace(&mut self, index: u32, count: u32, new: Self) -> Self {
        let (left, rest) = self.split(index);
        let (cut, right) = rest.split(count);
        *self = Self::concat(Self::concat(left, new), right);
        cut
    }
    fn visit(&self, start: u32, len: u32, f: &mut impl FnMut(&Span, u32, u32)) {
        if len == 0 {
            return;
        }
        match &self.0.as_ref().unwrap().kind {
            Kind::Leaf(s) => f(s, start, len),
            Kind::Fork(l, r) => {
                let n = l.len().saturating_sub(start).min(len);
                l.visit(start, n, f);
                r.visit(start.saturating_sub(l.len()), len - n, f);
            }
        }
    }
}
#[derive(Default, Clone)]
enum OrderRepr {
    #[default]
    Empty,
    One(SlotId),
    Two([SlotId; 2]),
    Rope(Rope),
}

#[derive(Default, Clone)]
pub struct ChildOrder(OrderRepr);
impl ChildOrder {
    fn from_rope(rope: Rope) -> Self {
        match rope.len() {
            0 => Self(OrderRepr::Empty),
            1 => {
                let mut a = SlotId::initial(0);
                rope.visit(0, 1, &mut |s, i, _| {
                    let Source::Children(ids) = &s.source else {
                        unreachable!()
                    };
                    a = ids[(s.start + i) as usize];
                });
                Self(OrderRepr::One(a))
            }
            2 => {
                let mut pair = [SlotId::initial(0); 2];
                let mut at = 0usize;
                rope.visit(0, 2, &mut |s, i, n| {
                    let Source::Children(ids) = &s.source else {
                        unreachable!()
                    };
                    let start = (s.start + i) as usize;
                    for &id in &ids[start..start + n as usize] {
                        pair[at] = id;
                        at += 1;
                    }
                });
                Self(OrderRepr::Two(pair))
            }
            _ => Self(OrderRepr::Rope(rope)),
        }
    }
    fn to_rope(&self) -> Rope {
        match &self.0 {
            OrderRepr::Empty => Rope::default(),
            OrderRepr::One(a) => Rope::leaf(Span {
                source: Source::Children(Rc::from([*a])),
                start: 0,
                len: 1,
            }),
            OrderRepr::Two(pair) => Rope::leaf(Span {
                source: Source::Children(Rc::from(*pair)),
                start: 0,
                len: 2,
            }),
            OrderRepr::Rope(r) => r.clone(),
        }
    }
    pub(crate) async fn drop_async(self) {
        if let OrderRepr::Rope(rope) = self.0 {
            rope.drop_async().await;
        }
    }
    pub fn len(&self) -> u32 {
        match &self.0 {
            OrderRepr::Empty => 0,
            OrderRepr::One(_) => 1,
            OrderRepr::Two(_) => 2,
            OrderRepr::Rope(r) => r.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub(crate) fn visit_children(&self, start: u32, len: u32, mut f: impl FnMut(&[SlotId])) {
        if len == 0 {
            return;
        }
        match &self.0 {
            OrderRepr::Empty => {}
            OrderRepr::One(a) => {
                if start == 0 && len >= 1 {
                    f(core::slice::from_ref(a));
                }
            }
            OrderRepr::Two(pair) => {
                let s = start as usize;
                let e = (start + len) as usize;
                f(&pair[s..e]);
            }
            OrderRepr::Rope(r) => r.visit(start, len, &mut |s, i, n| {
                let Source::Children(ids) = &s.source else {
                    unreachable!()
                };
                let i = (s.start + i) as usize;
                f(&ids[i..i + n as usize]);
            }),
        }
    }
    pub(crate) fn children(&self, start: u32, len: u32, out: &mut Vec<SlotId>) {
        self.visit_children(start, len, |slice| out.extend_from_slice(slice));
    }
    pub fn get(&self, index: u32) -> Option<SlotId> {
        match &self.0 {
            OrderRepr::Empty => None,
            OrderRepr::One(a) => (index == 0).then_some(*a),
            OrderRepr::Two(pair) => pair.get(index as usize).copied(),
            OrderRepr::Rope(r) => {
                if index >= r.len() {
                    return None;
                }
                let mut value = None;
                r.visit(index, 1, &mut |s, i, _| {
                    let Source::Children(ids) = &s.source else {
                        unreachable!()
                    };
                    value = Some(ids[(s.start + i) as usize]);
                });
                value
            }
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneBase {
    pub acknowledged: u64,
    pub frozen: Option<u64>,
    pub head: u64,
}
#[derive(Clone, Debug)]
pub enum SpliceEdit {
    Require {
        index: u32,
        handle: SlotId,
    },
    Replace {
        index: u32,
        remove: u32,
        insert: Vec<SlotId>,
    },
    Move {
        index: u32,
        count: u32,
        dest_after_removal: u32,
    },
}
// A parent often has a single edit. Keep that edit in the turn's reusable
// batch buffer until an additional edit needs a separate slice.
pub(crate) enum StagedEdits {
    One(SpliceEdit),
    Many(Vec<SpliceEdit>),
}
impl StagedEdits {
    pub(crate) fn append<const N: usize>(
        &mut self,
        edits: [SpliceEdit; N],
    ) -> Result<(), CoreFault> {
        match self {
            Self::Many(v) if v.is_empty() && N == 1 => {
                *self = Self::One(edits.into_iter().next().unwrap());
            }
            Self::Many(v) => {
                v.try_reserve(N)?;
                v.extend(edits);
            }
            Self::One(_) => {
                let mut all = Vec::new();
                all.try_reserve(1 + N)?;
                let Self::One(first) = core::mem::replace(self, Self::Many(Vec::new())) else {
                    unreachable!()
                };
                all.push(first);
                all.extend(edits);
                *self = Self::Many(all);
            }
        }
        Ok(())
    }
    pub(crate) fn last_mut(&mut self) -> Option<&mut SpliceEdit> {
        match self {
            Self::One(edit) => Some(edit),
            Self::Many(v) => v.last_mut(),
        }
    }
    pub(crate) fn truncate(&mut self, len: usize) {
        match self {
            Self::One(_) if len == 0 => *self = Self::Many(Vec::new()),
            Self::One(_) => {}
            Self::Many(v) => v.truncate(len),
        }
    }
}
impl core::ops::Deref for StagedEdits {
    type Target = [SpliceEdit];
    fn deref(&self) -> &Self::Target {
        match self {
            Self::One(edit) => core::slice::from_ref(edit),
            Self::Many(v) => v,
        }
    }
}
#[cfg(test)]
impl<'a> IntoIterator for &'a StagedEdits {
    type Item = &'a SpliceEdit;
    type IntoIter = core::slice::Iter<'a, SpliceEdit>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
pub struct TurnSplices<'a> {
    pub base: SceneBase,
    pub parent: SlotId,
    pub anchors: &'a [(u32, SlotId)],
    pub edits: &'a [SpliceEdit],
    pub head: u64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct D2Splice {
    pub parent: SlotId,
    pub index: u32,
    pub remove_count: u32,
    pub inserted_slice: Vec<SlotId>,
}
// Keep a uniform origin inline until an edit needs to split it.
#[derive(Clone)]
enum Origins {
    Base,
    Inserted,
    Edited(Rope),
    // Preserve original identities while base spans are temporarily out of order.
    Moved { spans: Rope, originals: Rope },
}
impl Origins {
    fn span(&self, len: u32) -> Span {
        let source = match self {
            Self::Base => Source::Base,
            Self::Inserted => Source::Insert,
            Self::Edited(_) | Self::Moved { .. } => unreachable!(),
        };
        Span {
            source,
            start: 0,
            len,
        }
    }
}
#[derive(Clone)]
pub struct PendingSplices {
    pub(crate) base: SceneBase,
    parent: SlotId,
    base_len: u32,
    order: ChildOrder,
    origins: Origins,
    /// Seeds a list taken at its own head (`1190/splice-replay`).
    #[cfg(test)]
    pub(crate) replays: bool,
    /// Seeds a list that does not advance refused as an invalid plan.
    #[cfg(test)]
    pub(crate) misnames: bool,
}
impl PendingSplices {
    pub(crate) async fn drop_async(self) {
        self.order.drop_async().await;
        match self.origins {
            Origins::Base | Origins::Inserted => {}
            Origins::Edited(spans) => spans.drop_async().await,
            Origins::Moved { spans, originals } => {
                spans.drop_async().await;
                originals.drop_async().await;
            }
        }
    }
    pub fn new(base: SceneBase, parent: SlotId, order: ChildOrder) -> Self {
        let base_len = order.len();
        Self {
            base,
            parent,
            base_len,
            order,
            origins: Origins::Base,
            #[cfg(test)]
            replays: false,
            #[cfg(test)]
            misnames: false,
        }
    }
    pub fn order(&self) -> &ChildOrder {
        &self.order
    }
    fn visit_spans(&self, f: &mut impl FnMut(&Span, u32, u32)) {
        let len = self.order.len();
        if let Origins::Edited(spans) | Origins::Moved { spans, .. } = &self.origins {
            spans.visit(0, len, f);
        } else if len != 0 {
            f(&self.origins.span(len), 0, len);
        }
    }
    pub fn encoded_len(&self) -> usize {
        let spans = match &self.origins {
            Origins::Base => return 0,
            Origins::Inserted => {
                let len = self.order.len() as usize;
                return usize::from(self.base_len > 0 || len > 0) * 21 + len * 8;
            }
            Origins::Edited(spans) | Origins::Moved { spans, .. } => spans,
        };
        let Some(n) = &spans.0 else {
            return usize::from(self.base_len > 0) * 21;
        };
        let first = spans.end(false).unwrap();
        let last = spans.end(true).unwrap();
        let head = matches!(first.source, Source::Base) && first.start == 0;
        let tail = matches!(last.source, Source::Base) && last.start + last.len == self.base_len;
        let records = n.retains + 1 - u32::from(head) - u32::from(tail);
        records as usize * 21 + n.inserted as usize * 8
    }
    /// Whether these splices leave `base`, the order they were taken from, as it was: each
    /// retained span where it was and each inserted child the one already there.
    /// `compared` counts the inserted children it compares.
    pub(crate) fn keeps(&self, base: &ChildOrder, compared: &mut u64) -> bool {
        if self.order.len() != self.base_len {
            return false;
        }
        let (mut at, mut same) = (0, true);
        self.visit_spans(&mut |s, i, len| {
            same &= match s.source {
                Source::Base => s.start + i == at,
                _ => (at..at + len).all(|k| {
                    *compared += 1;
                    self.order.get(k) == base.get(k)
                }),
            };
            at += len;
        });
        same
    }
    /// The parent whose child order these splices change.
    pub(crate) fn parent(&self) -> SlotId {
        self.parent
    }
    fn visit_replacements(&self, mut visit: impl FnMut(u32, u32, u32)) {
        if matches!(self.origins, Origins::Base) {
            return;
        }
        let (mut old, mut pos, mut kept) = (0, 0, 0);
        let mut emit = |start: u32, end: u32, remove: u32| {
            if remove != 0 || start != end {
                visit(start, remove, end - start);
            }
        };
        self.visit_spans(&mut |s, _, len| {
            if matches!(s.source, Source::Base) {
                emit(kept, pos, s.start - old);
                old = s.start + len;
                kept = pos + len;
            }
            pos += len;
        });
        emit(kept, pos, self.base_len - old);
    }
    pub fn records(&self) -> Vec<D2Splice> {
        let mut out = Vec::new();
        self.visit_replacements(|index, remove_count, count| {
            let mut inserted_slice = Vec::with_capacity(count as usize);
            self.order.children(index, count, &mut inserted_slice);
            out.push(D2Splice {
                parent: self.parent,
                index,
                remove_count,
                inserted_slice,
            });
        });
        out
    }
    pub(crate) fn encode_into(&self, bytes: &mut Vec<u8>) {
        self.visit_replacements(|index, remove, count| {
            bytes.push(9);
            for v in [
                self.parent.slot,
                self.parent.generation,
                index,
                remove,
                count,
            ] {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
            self.order.visit_children(index, count, |slice| {
                for id in slice {
                    bytes.extend_from_slice(&id.slot.to_le_bytes());
                    bytes.extend_from_slice(&id.generation.to_le_bytes());
                }
            });
        });
    }
}
/// A list's output head is past its input head, so the output never names the base the list
/// was taken against and no list is taken twice (`1190/splice-replay`).
fn advances(pending: &PendingSplices, head: u64) -> bool {
    #[cfg(test)]
    if pending.replays {
        return head >= pending.base.head;
    }
    head > pending.base.head
}
pub fn coalesce_splices(
    pending: &PendingSplices,
    turn: TurnSplices<'_>,
) -> Result<PendingSplices, CoreFault> {
    coalesce_splices_batches(
        pending,
        turn.base,
        turn.parent,
        turn.head,
        turn.anchors,
        &[turn.edits],
    )
}
pub(crate) fn coalesce_splices_batches(
    pending: &PendingSplices,
    base: SceneBase,
    parent: SlotId,
    head: u64,
    anchors: &[(u32, SlotId)],
    batches: &[&[SpliceEdit]],
) -> Result<PendingSplices, CoreFault> {
    if pending.base != base
        || pending.parent != parent
        || !advances(pending, head)
        || anchors
            .iter()
            .any(|&(i, h)| pending.order.get(i) != Some(h))
    {
        #[cfg(test)]
        if pending.misnames && !advances(pending, head) {
            return Err(CoreFault::InvalidPlan);
        }
        return Err(CoreFault::StaleBase);
    }
    let mut p = pending.clone();
    p.base.head = head;
    // A whole replacement retains no origin, even after a move. Keep the
    // acknowledged length so the records still remove the original children.
    if let [edits] = batches {
        if let [SpliceEdit::Replace {
            index: 0,
            remove,
            insert,
        }] = *edits
        {
            if *remove == p.order.len() {
                let len = u32::try_from(insert.len()).map_err(|_| CoreFault::IntegerOverflow)?;
                p.order = ChildOrder(match insert.as_slice() {
                    [] => OrderRepr::Empty,
                    [id] => OrderRepr::One(*id),
                    [a, b] => OrderRepr::Two([*a, *b]),
                    ids => OrderRepr::Rope(Rope::children_span(ids, len)),
                });
                p.origins = Origins::Inserted;
                return Ok(p);
            }
        }
    }
    let edits = || batches.iter().copied().flatten();
    // A mount can alternate between the parent and each new child's subtree.
    // Join the parent's consecutive appends into one leaf.
    if p.order.is_empty() && p.base_len == 0 {
        let total = edits().try_fold(0usize, |n, edit| match edit {
            SpliceEdit::Replace {
                index,
                remove: 0,
                insert,
            } if *index as usize == n => n.checked_add(insert.len()),
            _ => None,
        });
        if let Some(total) = total {
            let len = u32::try_from(total).map_err(|_| CoreFault::IntegerOverflow)?;
            let mut handles = edits().flat_map(|edit| {
                let SpliceEdit::Replace { insert, .. } = edit else {
                    unreachable!()
                };
                insert.iter().copied()
            });
            p.order = ChildOrder(match len {
                0 => OrderRepr::Empty,
                1 => OrderRepr::One(handles.next().unwrap()),
                2 => OrderRepr::Two([handles.next().unwrap(), handles.next().unwrap()]),
                _ => {
                    let mut ids = Vec::new();
                    ids.try_reserve_exact(total)?;
                    ids.extend(handles);
                    OrderRepr::Rope(Rope::children_span(&ids, len))
                }
            });
            p.origins = Origins::Inserted;
            return Ok(p);
        }
    }
    let (mut spans, mut moved) = match p.origins {
        Origins::Edited(spans) => (spans, None),
        Origins::Moved { spans, originals } => (spans, Some(originals)),
        whole => (Rope::leaf(whole.span(p.order.len())), None),
    };
    let mut order_rope = p.order.to_rope();
    let mut edits = edits().peekable();
    while let Some(edit) = edits.next() {
        if let SpliceEdit::Require { index, handle } = edit {
            let mut found = None;
            if *index < order_rope.len() {
                order_rope.visit(*index, 1, &mut |s, i, _| {
                    let Source::Children(ids) = &s.source else {
                        unreachable!()
                    };
                    found = Some(ids[(s.start + i) as usize]);
                });
            }
            if found != Some(*handle) {
                return Err(CoreFault::StaleBase);
            }
            continue;
        }
        let (index, count) = match edit {
            SpliceEdit::Require { .. } => unreachable!(),
            SpliceEdit::Replace { index, remove, .. } => (*index, *remove),
            SpliceEdit::Move { index, count, .. } => (*index, *count),
        };
        if index
            .checked_add(count)
            .is_none_or(|end| end > order_rope.len())
        {
            return Err(CoreFault::StaleBase);
        }
        match edit {
            SpliceEdit::Require { .. } => unreachable!(),
            SpliceEdit::Replace { insert, .. } => {
                // The insertions that follow where this one ends are one insertion with it:
                // rows mounted in order are one span of the order, not a span a row.
                let mut run = Vec::new();
                let mut end = u64::from(index) + insert.len() as u64;
                let mut joined = false;
                while let Some(SpliceEdit::Replace {
                    index: at,
                    remove: 0,
                    insert: more,
                }) = edits.peek().copied()
                {
                    if u64::from(*at) != end {
                        break;
                    }
                    if !joined {
                        run.try_reserve(insert.len())?;
                        run.extend_from_slice(insert);
                        joined = true;
                    }
                    run.try_reserve(more.len())?;
                    run.extend_from_slice(more);
                    end += more.len() as u64;
                    edits.next();
                }
                let insert: &[SlotId] = if joined { &run } else { insert };
                let len = u32::try_from(insert.len()).map_err(|_| CoreFault::IntegerOverflow)?;
                (order_rope.len() - count)
                    .checked_add(len)
                    .ok_or(CoreFault::IntegerOverflow)?;
                order_rope.replace(index, count, Rope::children_span(insert, len));
                let insertion = Rope::leaf(Span {
                    source: Source::Insert,
                    start: 0,
                    len,
                });
                if let Some(origins) = &mut moved {
                    origins.replace(index, count, insertion.clone());
                }
                spans.replace(index, count, insertion);
            }
            SpliceEdit::Move {
                dest_after_removal: dest,
                ..
            } => {
                if *dest > order_rope.len() - count {
                    return Err(CoreFault::StaleBase);
                }
                if *dest == index || count == 0 {
                    continue;
                }
                let origins = moved.get_or_insert_with(|| spans.clone());
                let carried = origins.replace(index, count, Rope::default());
                origins.replace(*dest, 0, carried);
                let cut = order_rope.replace(index, count, Rope::default());
                order_rope.replace(*dest, 0, cut);
                spans.replace(index, count, Rope::default());
                spans.replace(
                    *dest,
                    0,
                    Rope::leaf(Span {
                        source: Source::Insert,
                        start: 0,
                        len: count,
                    }),
                );
            }
        }
    }
    p.order = ChildOrder::from_rope(order_rope);
    p.origins = match moved {
        Some(r) if r.0.as_ref().is_some_and(|n| !n.monotone) => Origins::Moved {
            spans,
            originals: r,
        },
        Some(r) => Origins::Edited(r),
        None => Origins::Edited(spans),
    };
    Ok(p)
}
