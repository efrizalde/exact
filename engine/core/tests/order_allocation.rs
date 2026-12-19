//! The allocator refuses one request on the thread executing the operation.
use exact_core::{order_tree::CountedOrderTree, CoreFault, CoreVerdict, RefusalCause, SlotId};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

#[path = "keyed/support.rs"]
mod common;

thread_local! {
    static REQUEST: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
    /// The least request a refusal of any size counts.
    static LEAST: Cell<usize> = const { Cell::new(0) };
}

struct Allocator;

fn denied(bytes: usize) -> bool {
    REQUEST.with(|request| match request.get() {
        Some((size, left)) if (size == 0 && bytes >= LEAST.get()) || size == bytes => {
            request.set(left.checked_sub(1).map(|n| (size, n)));
            left == 0
        }
        _ => false,
    })
}

unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if denied(layout.size()) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc(layout) }
        }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if denied(size) {
            std::ptr::null_mut()
        } else {
            unsafe { System.realloc(ptr, layout, size) }
        }
    }
}
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

fn refuse<T>(size: usize, at: usize, f: impl FnOnce() -> T) -> (T, bool) {
    REQUEST.set(Some((size, at)));
    let result = f();
    (result, REQUEST.replace(None).is_none())
}

/// The allocator refuses a reallocation to fewer bytes as it refuses any request, in
/// every sweep of this file: the storage stays where it was, at its old size, which
/// `GlobalAlloc::realloc` allows, and code that shrinks without asking is found.
#[test]
fn a_shrinking_reallocation_is_refused_as_any_request_is() {
    let layout = Layout::from_size_align(1024, 8).unwrap();
    let held = unsafe { ALLOCATOR.alloc(layout) };
    assert!(!held.is_null());
    let (moved, reached) = refuse(0, 0, || unsafe { ALLOCATOR.realloc(held, layout, 512) });
    assert!(reached && moved.is_null(), "a shrink was granted uncounted");
    unsafe { ALLOCATOR.dealloc(held, layout) };
}

#[test]
fn a_refused_order_reservation_preserves_the_turn() {
    // A shared leaf's first growth doubles its copied buffer. A full block
    // splits 33 entries into 16 and 17. Each entry has a tagged u64 and two counts.
    // The receipt may reserve the same number of bytes before the order does.
    for (n, entries) in [(7, 14), (32, 17)] {
        for at in 0.. {
            let (mut s, p) = common::mount(false);
            common::apply(&mut s, p, (0..n).map(|i| common::insert(i, i)).collect());
            common::settle(&mut s);
            let before = s.collection(p).unwrap().base();
            let epoch = s.reader().epoch();
            let expected: Vec<_> = s.collection(p).unwrap().iter().collect();
            let receipt = || {
                let mut edits = Vec::new();
                if n == 32 {
                    // The final insertion splits a leaf the turn has already written.
                    edits.push(exact_core::keyed::KeyedEdit::Move {
                        id: expected[1],
                        dest_after_removal: 0,
                    });
                }
                edits.push(common::insert(n, n));
                exact_core::keyed::KeyedReceipt {
                    base: before,
                    edits,
                }
            };
            let edit = receipt();
            let bytes = entries * std::mem::size_of::<(Option<u64>, u32, u32)>();
            let (result, reached) = refuse(bytes, at, || {
                s.turn(|t| {
                    let result = t.apply_keyed(edit);
                    if result.is_err() {
                        assert!(t.collection(p).unwrap().iter().eq(expected.iter().copied()));
                    }
                    result
                })
            });
            if !reached {
                assert!(at > 0, "order allocation of {bytes} bytes");
                result.unwrap();
                break;
            }
            assert_eq!(
                result,
                Err(CoreVerdict::Refused(RefusalCause::Fault(
                    CoreFault::AllocationRefused
                )))
            );
            assert_eq!(s.collection(p).unwrap().base(), before);
            assert!(s.collection(p).unwrap().iter().eq(expected.iter().copied()));
            assert_eq!(s.reader().epoch(), epoch);
            assert!(s.take_revision().is_none());
            s.turn(|t| t.apply_keyed(receipt())).unwrap();
            let collection = s.collection(p).unwrap();
            assert_eq!(collection.order().len(), n + 1);
            let mut prefix = expected;
            if n == 32 {
                prefix.swap(0, 1);
            }
            assert!(collection.iter().take(n as usize).eq(prefix));
        }
    }
}

#[test]
fn order_edits_survive_each_allocation_refusal() {
    for (n, removal) in [
        (0, false),
        (1, false),
        (4, false),
        (6, false),
        (32, false),
        (48, false),
        (528, false),
        (33, true),
        (48, true),
    ] {
        for at in 0.. {
            let mut tree = CountedOrderTree::default();
            for i in 0..n {
                tree.insert_at(i, SlotId::initial(i), 1).unwrap();
            }
            let original = tree.clone();
            let expected: Vec<_> = (0..n).map(SlotId::initial).collect();
            let edit = |tree: &mut CountedOrderTree| {
                if removal {
                    tree.move_to_post_removal(SlotId::initial(0), n - 1)
                        .map(|_| ())
                } else {
                    tree.insert_at(n, SlotId::initial(n), 2).map(|_| ())
                }
            };
            let (result, reached) = refuse(0, at, || edit(&mut tree));
            if !reached {
                assert_eq!(result, Ok(()));
                assert_eq!(at == 0, n == 0, "only a singleton needs no reservation");
                break;
            }
            assert_eq!(
                result,
                Err(CoreFault::AllocationRefused),
                "length {n}, request {at}"
            );
            assert_eq!(tree.iter().collect::<Vec<_>>(), expected);
            assert_eq!(original.iter().collect::<Vec<_>>(), expected);
            assert_eq!(tree.rendered_len(), n);
            for i in 0..n {
                assert_eq!(tree.rank_rendered(SlotId::initial(i)), Ok(i));
            }
            edit(&mut tree).unwrap();
        }
    }
}

#[test]
fn replacing_all_children_builds_only_the_retained_spans() {
    use exact_core::splices::*;
    #[cfg(target_pointer_width = "64")]
    assert!(std::mem::size_of::<PendingSplices>() <= 96);
    let parent = SlotId::initial(90);
    let mut order = ChildOrder::default();
    let ids = [4, 7, 1].map(|slot| SlotId {
        slot,
        generation: 3,
    });
    for (n, limit) in [(1, 0), (2, 0), (3, 2), (2, 0), (1, 0), (0, 0)] {
        let base = SceneBase {
            acknowledged: 2,
            frozen: Some(3),
            head: 4,
        };
        REQUEST.set(Some((0, usize::MAX)));
        let pending = PendingSplices::new(base, parent, order.clone());
        let (_, left) = REQUEST.replace(None).unwrap();
        assert_eq!(left, usize::MAX);
        let insert = ids[..n].to_vec();
        let edits = [SpliceEdit::Replace {
            index: 0,
            remove: order.len(),
            insert: insert.clone(),
        }];
        let turn = |anchors| TurnSplices {
            base,
            parent,
            anchors,
            edits: &edits,
            head: 5,
        };
        let anchors = [(0, SlotId::initial(4))];
        assert!(matches!(
            coalesce_splices(&pending, turn(&anchors)),
            Err(CoreFault::StaleBase)
        ));
        REQUEST.set(Some((0, usize::MAX)));
        let next = coalesce_splices(&pending, turn(&[]));
        let (_, left) = REQUEST.replace(None).unwrap();
        let next = next.unwrap();
        assert!(
            usize::MAX - left <= limit,
            "length {n} allocated {}",
            usize::MAX - left
        );
        assert_eq!(next.encoded_len(), 21 + 8 * n);
        assert_eq!(
            next.records(),
            [D2Splice {
                parent,
                index: 0,
                remove_count: order.len(),
                inserted_slice: insert
            }]
        );
        assert_eq!(next.order().len(), n as u32);
        order = next.order().clone();
    }
}

#[test]
fn a_single_row_keeps_its_handle_and_width_without_allocating() {
    let mut tree = CountedOrderTree::default();
    let id = SlotId::initial(7);
    for width in [0, 1, u32::MAX] {
        let (result, requested) = refuse(0, 0, || {
            let inserted = tree.insert_at(0, id, width)?;
            let held = tree.clone();
            let moved = tree.move_to_post_removal(id, 0)?;
            let removed = tree.remove(id)?;
            Ok::<_, CoreFault>((inserted, held, moved, removed))
        });
        assert!(!requested);
        let (inserted, held, moved, removed) = result.unwrap();
        assert_eq!(inserted, 0);
        assert_eq!(moved, (0, 0, width));
        assert_eq!(removed, (0, width));
        assert!(tree.is_empty());
        assert_eq!(held.iter().next(), Some(id));
        assert_eq!(held.rendered_len(), width);
    }
    let marker = SlotId::initial(8);
    for at in [0, 1] {
        tree.insert_at(0, id, u32::MAX).unwrap();
        tree.insert_at(at, marker, 0).unwrap();
        tree.remove(marker).unwrap();
        let (removed, requested) = refuse(0, 0, || tree.remove(id));
        assert!(!requested);
        assert_eq!(removed, Ok((0, u32::MAX)));
    }
}

#[test]
fn row_storage_borrows_plain_labels_from_the_receipt() {
    use exact_core::keyed::{KeyedEdit, Scalar};
    const BYTES: usize = 2039;
    for copy in [false, true] {
        let (mut s, p) = common::mount(false);
        for ch in ["a", "b"] {
            let label = ch.repeat(BYTES);
            let fields = vec![Scalar::U32(0), Scalar::Utf8(label.clone())];
            let edit = match s.collection(p).unwrap().iter().next() {
                None => KeyedEdit::Insert { at: 0, fields },
                Some(id) => KeyedEdit::Update { id, fields },
            };
            let receipt = common::receipt(&s, p, vec![edit]);
            let allocations = s
                .turn(|t| {
                    REQUEST.set(Some((BYTES, usize::MAX)));
                    let receipt = if copy { receipt.clone() } else { receipt };
                    let result = t.apply_keyed(receipt);
                    let (_, left) = REQUEST.replace(None).unwrap();
                    result.map(|()| usize::MAX - left)
                })
                .unwrap();
            let id = s.collection(p).unwrap().iter().next().unwrap();
            assert_eq!(s.reader().get(id).unwrap().text, label.as_str());
            // Scene and layout share one text handle. Cloning the receipt copies the label again.
            assert_eq!(allocations, 1 + usize::from(copy), "{ch}, copy={copy}");
            common::settle(&mut s);
        }
    }
}

#[test]
fn a_position_label_reservation_can_refuse_after_an_insertion() {
    use exact_core::keyed::RowBinding;
    const BYTES: usize = 4109;
    let (mut s, p) = common::mount_with_binding(RowBinding::positioned(1, |text, _, rank| {
        let mut label = String::new();
        label.try_reserve_exact(if rank == 1 { BYTES } else { text.len() })?;
        label.push_str(text);
        Ok(label)
    }));
    common::apply(&mut s, p, vec![common::insert(0, 0)]);
    common::settle(&mut s);
    let base = s.collection(p).unwrap().base();
    let first = s.collection(p).unwrap().order().select_logical(0).unwrap();
    let before = s.reader();
    let insert = || exact_core::keyed::KeyedReceipt {
        base,
        edits: vec![common::insert(0, 1)],
    };
    let receipt = insert();
    let (result, reached) = refuse(BYTES, 0, || s.turn(|t| t.apply_keyed(receipt)));
    assert!(reached);
    assert_eq!(
        result,
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::AllocationRefused
        )))
    );
    assert_eq!(s.collection(p).unwrap().base(), base);
    assert_eq!(s.reader().epoch(), before.epoch());
    assert_eq!(s.reader().get(first), before.get(first));
    assert!(s.take_revision().is_none());
    s.turn(|t| t.apply_keyed(insert())).unwrap();
    assert_eq!(
        s.collection(p).unwrap().order().select_logical(1),
        Ok(first)
    );
}

#[cfg(debug_assertions)]
#[test]
fn order_walk_removes_a_row_once_per_order() {
    use exact_core::keyed::KeyedEdit;
    let (mut s, p) = common::mount(true);
    common::apply(&mut s, p, (0..12).map(|i| common::insert(i, i)).collect());
    common::settle(&mut s);
    let before = s.collection(p).unwrap().order().clone();
    let id = before.select_logical(11).unwrap();
    let start = s.order_counters(p).tree_steps;
    common::apply(&mut s, p, vec![KeyedEdit::Delete(id)]);
    assert_eq!(s.order_counters(p).tree_steps - start, 2);
    assert_eq!(before.select_logical(11), Ok(id));
    assert_eq!(s.collection(p).unwrap().order().len(), 11);
}

#[cfg(debug_assertions)]
#[test]
fn a_turn_copies_each_shared_order_path_only_on_its_first_write() {
    use exact_core::keyed::KeyedEdit;
    let mut first_write = None;
    for k in [1, 16, 256] {
        let (mut s, p) = common::mount(false);
        common::apply(&mut s, p, (0..80).map(|i| common::insert(i, i)).collect());
        common::settle(&mut s);
        let id = s.collection(p).unwrap().order().select_logical(79).unwrap();
        let before = s.order_counters(p);
        let edits = (0..k)
            .map(|i| KeyedEdit::Move {
                id,
                dest_after_removal: 78 + i % 2,
            })
            .collect();
        common::apply(&mut s, p, edits);
        let work = s.order_counters(p);
        let copies = work.node_copies - before.node_copies;
        let bytes = work.copy_bytes - before.copy_bytes;
        let steps = work.tree_steps - before.tree_steps;
        println!("{k} moves: {copies} copied nodes, {bytes} copied bytes, {steps} steps");
        assert!(copies > 0 && bytes > 0 && steps > 0);
        assert_eq!(
            (copies, bytes),
            *first_write.get_or_insert((copies, bytes)),
            "a repeated write copied a private path"
        );
        assert!(steps <= u64::from(k) * 128);
        assert_eq!(
            s.collection(p).unwrap().order().rank_logical(id),
            Ok(78 + (k - 1) % 2)
        );
    }
}

/// A layout driver that holds its boxes in place and allocates nothing, so that every
/// allocation of a turn is the core's own (the solvers' driver keeps its undo records in
/// lists it grows without asking). A box is 100 points wide at its style's height.
#[derive(Clone, Copy)]
struct Boxes {
    held: [Option<(SlotId, i32)>; 160],
    sent: [Option<(SlotId, i32)>; 160],
}
struct Fixed {
    staged: Boxes,
    committed: Boxes,
}
impl Fixed {
    fn new() -> Self {
        let none = Boxes {
            held: [None; 160],
            sent: [None; 160],
        };
        Self {
            staged: none,
            committed: none,
        }
    }
    fn height(style: &exact_core::style_ir::ComputedStyle) -> i32 {
        match style.height {
            exact_core::style_ir::StyleValue::Length(h) => h,
            _ => 1024,
        }
    }
}
impl exact_core::layout_seam::LayoutDriver for Fixed {
    fn retire(self: Box<Self>) -> exact_core::layout_seam::LayoutRetirement {
        Box::new(|| true)
    }
    fn set_root_font(
        &mut self,
        _: exact_core::style_ir::BodyFont,
    ) -> Result<bool, exact_core::CoreFault> {
        Ok(false)
    }
    fn set_text_source(&mut self, _: &exact_core::layout_seam::TextSource) {}
    fn begin(&mut self) {
        self.staged = self.committed;
    }
    fn commit(&mut self) -> bool {
        self.committed = self.staged;
        true
    }
    fn rollback(&mut self) -> Option<u64> {
        self.staged = self.committed;
        Some(0)
    }
    fn mount(
        &mut self,
        id: SlotId,
        _: Option<SlotId>,
        _: exact_core::layout_seam::LayoutKind,
        style: &exact_core::style_ir::ComputedStyle,
        _: &str,
        _: Option<exact_core::layout_seam::Constraints>,
    ) -> Result<bool, CoreFault> {
        let free = self.staged.held.iter_mut().find(|held| held.is_none());
        *free.ok_or(CoreFault::ResourceExhausted)? = Some((id, Self::height(style)));
        Ok(true)
    }
    fn unmount(&mut self, id: SlotId) -> Result<bool, CoreFault> {
        for held in &mut self.staged.held {
            if held.is_some_and(|(k, _)| k == id) {
                *held = None;
            }
        }
        Ok(true)
    }
    fn place_before(&mut self, _: SlotId, _: SlotId, _: Option<SlotId>) -> Result<(), CoreFault> {
        Ok(())
    }
    fn set_style(
        &mut self,
        id: SlotId,
        style: &exact_core::style_ir::ComputedStyle,
    ) -> Result<(), CoreFault> {
        for (k, h) in self.staged.held.iter_mut().flatten() {
            if *k == id {
                *h = Self::height(style);
            }
        }
        Ok(())
    }
    fn set_text(&mut self, _: SlotId, _: &str) -> Result<bool, CoreFault> {
        Ok(true)
    }
    fn set_kind(
        &mut self,
        _: SlotId,
        _: exact_core::layout_seam::LayoutKind,
    ) -> Result<(), CoreFault> {
        Ok(())
    }
    fn constrain_root(
        &mut self,
        _: SlotId,
        _: exact_core::layout_seam::Constraints,
    ) -> Result<(), CoreFault> {
        Ok(())
    }
    fn flush<'a>(
        &'a mut self,
        _: &'a exact_core::layout_seam::TextSource,
        emit: &'a mut dyn FnMut(exact_core::layout_seam::LayoutDelta) -> Result<(), CoreFault>,
    ) -> exact_core::layout_seam::LayoutFlush<'a> {
        // The flush is made here and its future holds nothing, so the driver asks the
        // allocator for nothing: every request a turn can be refused at is the core's.
        FLUSHED.set(Some(self.flush_now(emit)));
        Box::pin(Flushed)
    }
}
thread_local! {
    static FLUSHED: Cell<Option<Result<exact_core::layout_seam::DriverStats, CoreFault>>> =
        const { Cell::new(None) };
}
/// The outcome of the flush its driver has already made.
struct Flushed;
impl core::future::Future for Flushed {
    type Output = Result<exact_core::layout_seam::DriverStats, CoreFault>;
    fn poll(
        self: core::pin::Pin<&mut Self>,
        _: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Self::Output> {
        core::task::Poll::Ready(FLUSHED.take().expect("a flush made before its poll"))
    }
}
impl Fixed {
    fn flush_now(
        &mut self,
        emit: &mut dyn FnMut(exact_core::layout_seam::LayoutDelta) -> Result<(), CoreFault>,
    ) -> Result<exact_core::layout_seam::DriverStats, CoreFault> {
        for at in 0..self.staged.held.len() {
            let held = self.staged.held[at];
            if let Some((id, height)) = held.filter(|_| held != self.staged.sent[at]) {
                emit(exact_core::layout_seam::LayoutDelta {
                    id,
                    rect: exact_core::layout_seam::Rect {
                        x: 0,
                        y: 0,
                        width: 6400,
                        height,
                    },
                    baseline: height,
                    first_line: 0,
                    participates: true,
                    interior: None,
                })?;
            }
            self.staged.sent[at] = held;
        }
        Ok(Default::default())
    }
}

/// The boxes of the style sweep: more than one page of the pool their styles are entries
/// of, so a turn that styles each as no box was styled needs a page.
const STYLED: usize = 70;
const SPACE: exact_core::layout_seam::Constraints =
    exact_core::layout_seam::Constraints::new(64000, 64000);

/// A site whose box is `length` high.
fn site(length: i32) -> exact_core::style_ir::StyleSite {
    use exact_core::style_ir::*;
    let rule = StyleRule {
        selector: Selector::default(),
        specificity: 1,
        order: 0,
        property: StylePropId::HEIGHT,
        operand: StyleOperand::Value(StyleValue::Length(length)),
    };
    StyleSite::new(StyleIr::compile(&[rule]).unwrap())
}

/// A root of `STYLED` texts styled alike, shown and acknowledged.
fn texts() -> (exact_core::CoreSession, Vec<SlotId>) {
    use exact_core::layout_seam::LayoutKind;
    let mut s = exact_core::CoreSession::new(23);
    s.set_layout_driver(Some(Box::new(Fixed::new())));
    let texts = s
        .turn(|t| {
            let root = t.layout_node("", None, LayoutKind::Container, SPACE, Default::default())?;
            let text = |_| t.layout_node("held", Some(root), LayoutKind::Text, SPACE, site(512));
            (0..STYLED).map(text).collect()
        })
        .unwrap();
    common::settle(&mut s);
    (s, texts)
}

/// Each allocation of one turn refused in its place, the turn that styles `STYLED` boxes
/// each as no box of the session was styled: every refusal is the turn's verdict, the
/// frame before stands with its styles, and the same turn then commits. A new style is an
/// entry of the layout seam's pool, whose next page is allocated in that turn. The boxes
/// are styled by an inline value, or are roots mounted with a site of their own, whose
/// first style is allocated as a later one is.
#[test]
fn new_styles_survive_each_allocation_refusal() {
    use exact_core::layout_seam::LayoutKind;
    use exact_core::style_ir::{StyleOperand, StylePropId, StyleSite, StyleValue};
    type Styles = fn(&mut exact_core::Turn<'_>, &[SlotId], &[StyleSite]) -> Result<(), CoreFault>;
    let restyle: Styles = |t, texts, _| {
        texts.iter().zip(2048..).try_for_each(|(&text, length)| {
            let value = StyleOperand::Value(StyleValue::Length(length));
            t.set_style_value(text, StylePropId::HEIGHT, Some(value))
        })
    };
    let mount: Styles = |t, texts, sites| {
        for site in sites {
            t.layout_node("", None, LayoutKind::Container, SPACE, site.clone())?;
        }
        t.set_style_value(texts[0], StylePropId::HEIGHT, None)
    };
    for (name, turn) in [("restyle", restyle), ("mount", mount)] {
        let sites: Vec<_> = (4096..).take(STYLED).map(site).collect();
        let mut refusals = 0;
        for at in 0.. {
            let (mut s, texts) = texts();
            let before = s.reader();
            let shown: Vec<_> = texts.iter().map(|&id| before.get(id)).collect();
            let (result, reached) = refuse(0, at, || s.turn(|t| turn(t, &texts, &sites)));
            if !reached {
                result.unwrap();
                break;
            }
            let refused = Err(CoreVerdict::Refused(RefusalCause::Fault(
                CoreFault::AllocationRefused,
            )));
            assert_eq!(result, refused, "{name}: allocation {at}");
            refusals += 1;
            assert_eq!(
                s.reader().epoch(),
                before.epoch(),
                "{name}: allocation {at}"
            );
            for (&id, shown) in texts.iter().zip(&shown) {
                assert_eq!(&s.reader().get(id), shown, "{name}: allocation {at}");
                let height = s.computed_style(id).unwrap().height;
                assert_eq!(height, StyleValue::Length(512), "{name}: allocation {at}");
            }
            assert!(s.take_revision().is_none());
            s.turn(|t| turn(t, &texts, &sites)).unwrap();
            assert!(s.take_revision().is_some(), "{name}: allocation {at}");
        }
        // An inline value is a list of its own; the roots' lists grow by doubling.
        let least = if name == "restyle" { STYLED } else { 8 };
        assert!(refusals > least, "{name}: {refusals} allocations refused");
        println!("{name}: {refusals} allocations refused, each the turn's verdict");
    }
}

/// The rows of each of the two lists a turn releases.
const RELEASED: u32 = 60;

/// Two boxes under one, each holding `RELEASED` keyed rows, shown and acknowledged.
fn two_lists() -> (exact_core::CoreSession, [SlotId; 2]) {
    use exact_core::keyed::{RowBinding, RowSchema};
    use exact_core::layout_seam::LayoutKind;
    let mut s = exact_core::CoreSession::new(29);
    s.set_layout_driver(Some(Box::new(Fixed::new())));
    let lists = s
        .turn(|t| {
            let site = Default::default();
            let root = Some(t.layout_node("", None, LayoutKind::Container, SPACE, site)?);
            let mut lists = [root.unwrap(); 2];
            for list in &mut lists {
                let site = Default::default();
                *list = t.layout_node("", root, LayoutKind::Container, SPACE, site)?;
                let schema = RowSchema {
                    desc: common::DESC,
                    key_field: 0,
                };
                t.mount_collection(*list, schema, RowBinding::text(1))?;
            }
            Ok(lists)
        })
        .unwrap();
    for list in lists {
        let rows = (0..RELEASED).map(|i| common::insert(i, i)).collect();
        common::apply(&mut s, list, rows);
    }
    common::settle(&mut s);
    (s, lists)
}

/// The least request the sweep below refuses.
const LARGE: usize = 256;

/// The turn that removes every row of two lists, whose settling releases their
/// generations. The first allocation of the turn, the list of the rows its receipt
/// deletes, is refused in its place, and so is each allocation of `LARGE` bytes or more
/// while the turn settles: every refusal is the turn's verdict and never the process's
/// end, the rows stand as they stood, and the same turn then commits.
///
/// What the sweep leaves, each an allocation with no refusal: a turn's staging past its
/// receipt's list, since a keyed collection's first write in a turn copies the node the
/// held reader shares (`directory.rs`, `get_mut`); a request under `LARGE` while a turn
/// settles, since a splice's spans are counted nodes made one at a time (`splices.rs`,
/// `Rope::leaf`); and the settling of a turn that mounts rows, whose run of joined
/// inserts grows without asking (`splices.rs`).
#[test]
fn a_turns_releases_survive_each_allocation_refusal() {
    use exact_core::keyed::{KeyedEdit, KeyedReceipt};
    let removal = |s: &exact_core::CoreSession, lists: [SlotId; 2]| -> [KeyedReceipt; 2] {
        [lists[1], lists[0]].map(|list| {
            let c = s.collection(list).unwrap();
            let edits = c.iter().map(KeyedEdit::Delete).collect();
            common::receipt(s, list, edits)
        })
    };
    let refused = Err(CoreVerdict::Refused(RefusalCause::Fault(
        CoreFault::AllocationRefused,
    )));
    // The receipt's own first allocation, before any row is touched.
    let (mut s, lists) = two_lists();
    let [a, _] = removal(&s, lists);
    let (result, reached) = refuse(0, 0, || s.turn(|t| t.apply_keyed(a)));
    assert!(reached, "the receipt asked for no storage");
    assert_eq!(result, refused, "the list of deleted rows");
    let mut refusals = 0;
    for at in 0.. {
        let (mut s, lists) = two_lists();
        let epoch = s.reader().epoch();
        let [a, b] = removal(&s, lists);
        // The turn's writes are staged; every allocation after them is the settling's.
        LEAST.set(LARGE);
        let result = s.turn(|t| {
            let staged = t.apply_keyed(a).and_then(|()| t.apply_keyed(b));
            REQUEST.set(Some((0, at)));
            staged
        });
        let reached = REQUEST.replace(None).is_none();
        LEAST.set(0);
        if !reached {
            result.unwrap();
            break;
        }
        assert_eq!(result, refused, "allocation {at}");
        refusals += 1;
        assert_eq!(s.reader().epoch(), epoch, "allocation {at}");
        for list in lists {
            let held = s.collection(list).unwrap().order().len() as u32;
            assert_eq!(held, RELEASED, "allocation {at}");
        }
        assert!(s.take_revision().is_none());
        let [a, b] = removal(&s, lists);
        s.turn(|t| t.apply_keyed(a).and_then(|()| t.apply_keyed(b)))
            .unwrap();
        assert!(s.take_revision().is_some(), "allocation {at}");
    }
    assert!(refusals >= 2, "{refusals} allocations refused");
    println!("release: {refusals} allocations refused, each the turn's verdict");
}

#[test]
fn an_equal_public_text_write_needs_no_allocation() {
    let mut session = exact_core::CoreSession::new(1);
    let id = session.turn(|turn| turn.create_text("first")).unwrap();
    session
        .turn(|turn| {
            let (result, reached) = refuse(0, 0, || turn.set_text(id, "first"));
            assert!(!reached, "writing the committed text tried to allocate");
            result?;
            turn.set_text(id, "second")?;
            let (result, reached) = refuse(0, 0, || turn.set_text(id, "second"));
            assert!(!reached, "writing the staged text tried to allocate");
            result
        })
        .unwrap();
}

#[test]
fn walking_an_order_uses_no_heap_stack() {
    let mut tree = CountedOrderTree::default();
    for n in [0, 1, 32, 33, 528, 1024] {
        for i in tree.len()..n {
            tree.insert_at(i, SlotId::initial(i), i % 3).unwrap();
        }
        let mut cursor = tree.iter();
        for i in 0..n {
            assert_eq!(cursor.len(), (n - i) as usize);
            assert_eq!(cursor.next(), Some(SlotId::initial(i)));
        }
        assert_eq!(cursor.len(), 0);
        assert_eq!(cursor.next(), None);
        for copy in [false, true] {
            // Count requests without reaching a refusal inside the iterator.
            REQUEST.set(Some((0, usize::MAX)));
            let expected = (0..n).map(SlotId::initial);
            let matches = if copy {
                tree.iter().collect::<Vec<_>>().into_iter().eq(expected)
            } else {
                tree.iter().eq(expected)
            };
            let (_, left) = REQUEST.replace(None).unwrap();
            assert!(matches);
            assert_eq!(
                usize::MAX - left > 0,
                copy && n != 0,
                "{n} rows, copy={copy}"
            );
        }
    }
}

#[test]
fn staging_host_numbers_shares_both_indexes_and_keeps_the_old_generation() {
    use exact_core::scene_names::{NodeNumbers, StagedNumbers};

    fn send_sync<T: Send + Sync>() {}
    send_sync::<NodeNumbers>();
    fn mount(session: &mut exact_core::CoreSession, old: &[SlotId], n: usize) -> Vec<SlotId> {
        if !old.is_empty() {
            session
                .turn(|t| old.iter().try_for_each(|&id| t.remove(id)))
                .unwrap();
            let epoch = session.take_revision().unwrap().epoch;
            session.acknowledge(epoch).unwrap();
        }
        let ids = session
            .turn(|t| {
                (0..n)
                    .map(|_| t.create_text("row"))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap();
        let epoch = session.take_revision().unwrap().epoch;
        session.acknowledge(epoch).unwrap();
        ids
    }

    let mut session = exact_core::CoreSession::new(17);
    let initial = mount(&mut session, &[], 1536);
    let mut ids = mount(&mut session, &initial, initial.len());
    let mut held = NodeNumbers::default();
    let mut staged = StagedNumbers::default();
    let mut numbers = Vec::new();
    let reader = session.reader();
    for &id in &ids {
        assert_ne!(id.generation, 0);
        numbers.push(held.stage(&reader, &mut staged, id).unwrap());
    }
    held.install(staged).unwrap();
    let mut alternate = NodeNumbers::default();
    REQUEST.set(Some((0, usize::MAX)));
    for &id in ids.iter().step_by(256) {
        alternate.number(&reader, id).unwrap();
    }
    let (_, left) = REQUEST.replace(None).unwrap();
    assert!(
        usize::MAX - left <= 12,
        "allocated a page per sparse number"
    );
    for &id in ids.iter().rev() {
        alternate.number(&reader, id).unwrap();
    }
    assert_eq!(alternate, held, "numbering depended on insertion order");
    held.remember_offset(ids[207], 4.);
    held.remember_offset(ids[256], 8.);
    REQUEST.set(Some((0, usize::MAX)));
    let mut candidate = held.clone();
    let (_, left) = REQUEST.replace(None).unwrap();
    assert_eq!(usize::MAX - left, 0, "copied unchanged host numbers");

    let before = ids[207];
    let old = numbers[207];
    assert_eq!(candidate.scroll_offset(before), 4.);
    let after = mount(&mut session, &[before], 1)[0];
    assert_eq!(before.slot, after.slot);
    let updated = session.reader();
    REQUEST.set(Some((0, usize::MAX)));
    let new = candidate.number(&updated, after).unwrap();
    let (_, left) = REQUEST.replace(None).unwrap();
    assert!(
        usize::MAX - left <= 16,
        "copied unaffected host number ranges"
    );
    assert_eq!(candidate.number(&reader, before), Err(CoreFault::StaleSlot));
    assert_eq!(
        candidate.stage(&reader, &mut StagedNumbers::default(), before),
        Err(CoreFault::StaleSlot)
    );
    assert_ne!(new, old);
    assert_eq!(candidate.id(old), None);
    assert_eq!(candidate.held(before), None);
    assert_eq!(candidate.scroll_offset(before), 0.);
    assert_eq!(candidate.scroll_offset(ids[256]), 8.);
    candidate.remember_offset(ids[256], 0.);
    assert_eq!(candidate.scroll_offset(ids[256]), 0.);
    assert_eq!(held.scroll_offset(ids[256]), 8.);
    assert_eq!(candidate.held(after), Some(new));
    assert_eq!(candidate.id(new), Some(after));
    assert_eq!(held.scroll_offset(before), 4.);
    assert_eq!(held.held(after), None);
    assert_eq!(held.id(new), None);
    for (&id, n) in ids.iter().zip(numbers) {
        assert_eq!(held.id(n), Some(id));
        assert_eq!(held.held(id), Some(n));
        if id != before {
            assert_eq!(candidate.id(n), Some(id));
            assert_eq!(candidate.held(id), Some(n));
        }
    }

    // Empty entire pages of reverse lookups and compare with a fresh publication.
    ids[207] = after;
    let fresh = mount(&mut session, &ids, ids.len());
    let reader = session.reader();
    let mut whole = NodeNumbers::default();
    for &id in fresh.iter().rev() {
        whole.number(&reader, id).unwrap();
    }
    for &id in fresh
        .iter()
        .step_by(2)
        .chain(fresh.iter().skip(1).step_by(2))
    {
        candidate.number(&reader, id).unwrap();
    }
    assert_eq!(candidate, whole);
}

#[test]
fn new_child_collections_share_insertion_storage() {
    use exact_core::{
        keyed::{instances::Instances, text::Row, tree, KeyedEdit},
        layout_seam::{Constraints, LayoutKind},
        style_ir::StyleSite,
        CoreSession,
    };

    let node = |i: u32, children| tree::Node {
        row: Row {
            key: i.to_string(),
            text: None,
            test_id: None,
        },
        declaration: 1,
        kind: LayoutKind::Container,
        fields: vec![],
        children,
    };
    let rows = (0..4)
        .map(|i| node(i, (0..7).map(|j| node(j, vec![])).collect()))
        .collect();
    let mut s = CoreSession::new(17);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let parent = s
        .turn(|turn| {
            let parent = turn.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::default(),
                StyleSite::default(),
            )?;
            tree::attach(turn, parent)?;
            // Count the seven-edit buffers without refusing a request.
            let bytes = 7 * std::mem::size_of::<KeyedEdit>();
            REQUEST.set(Some((bytes, usize::MAX)));
            let result = tree::reconcile(
                turn,
                parent,
                rows,
                &Instances::default(),
                &mut Instances::default(),
                String::as_str,
                String::eq,
                |_, _, _, _| Ok(()),
            );
            let (_, left) = REQUEST.replace(None).unwrap();
            result?;
            assert!(usize::MAX - left <= 1, "{} buffers", usize::MAX - left);
            Ok(parent)
        })
        .unwrap();
    let parents = s.collection(parent).unwrap();
    assert_eq!(parents.order().len(), 4);
    for id in parents.iter() {
        assert_eq!(s.collection(id).unwrap().order().len(), 7);
    }
}

#[test]
fn a_new_keyed_style_run_reserves_its_declarations_once() {
    use exact_core::{
        keyed::{instances::Instances, tree},
        layout_seam::LayoutKind,
        scene_delta::Field,
        style_ir::{StyleOperand, StylePropId as P, StyleValue},
        CoreSession,
    };
    let mut session = CoreSession::new(17);
    session.set_layout_driver(Some(Box::new(Fixed::new())));
    let id = session
        .turn(|t| t.layout_node("", None, LayoutKind::Container, SPACE, Default::default()))
        .unwrap();
    common::settle(&mut session);
    let requests = Cell::new(0);
    let mut run = |refuse_first: bool| {
        let fields = [P::WIDTH, P::MIN_HEIGHT, P::MAX_HEIGHT, P::HEIGHT, P::WIDTH]
            .into_iter()
            .zip(1..)
            .map(|(p, n)| (Field::Style(p, true), Some(n)))
            .collect();
        session.turn(|t| {
            t.set_style_value(id, P::WIDTH, None)?;
            tree::publish_fields(
                t,
                id,
                fields,
                &Instances::default(),
                &mut Instances::default(),
                i32::eq,
                |field, turn, id, value| {
                    let Field::Style(p, _) = field else {
                        unreachable!()
                    };
                    let length = value.map(|n| StyleOperand::Value(StyleValue::Length(*n)));
                    // Only charge the setter, excluding journal snapshots and the cascade.
                    let limit = if refuse_first { 0 } else { usize::MAX };
                    REQUEST.set(Some((0, limit)));
                    let result = turn.set_style_value(id, p, length);
                    if let Some((_, left)) = REQUEST.replace(None) {
                        requests.set(requests.get() + (limit - left));
                    }
                    result
                },
            )
        })
    };
    assert_eq!(
        run(true),
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::AllocationRefused
        )))
    );
    run(false).unwrap();
    let style = session.computed_style(id).unwrap();
    assert_eq!(style.width, StyleValue::Length(5));
    assert_eq!(style.height, StyleValue::Length(4));
    assert_eq!(requests.get(), 1);
}

#[test]
fn a_run_of_unchanged_choices_needs_no_copy() {
    let mut session = exact_core::CoreSession::new(1);
    let id = session
        .turn(|t| {
            let id = t.create_text("row")?;
            t.set_style_choice(id, 4, 7)?;
            t.set_style_choice_pair(id, 1, [2, 3])?;
            Ok(id)
        })
        .unwrap();
    common::settle(&mut session);
    let mut requests = |pair| {
        REQUEST.set(Some((0, usize::MAX)));
        let result = session.turn(|t| {
            t.set_style_choice(id, 4, 7)?;
            if pair {
                t.set_style_choice_pair(id, 1, [2, 3])?;
            }
            Ok(())
        });
        let (_, left) = REQUEST.replace(None).unwrap();
        result.unwrap();
        assert!(session.take_revision().is_none());
        usize::MAX - left
    };
    requests(true);
    assert_eq!(requests(true), requests(false));
}

#[test]
fn each_field_run_needs_only_its_directory_entry() {
    use exact_core::{
        keyed::{instances::Instances, tree},
        scene_delta::Field,
    };
    let mut session = exact_core::CoreSession::new(1);
    let id = session.turn(|turn| turn.create_text("row")).unwrap();
    let mut next = Instances::default();
    for value in [1, 2] {
        let before = next.clone();
        let fields = vec![(Field::Role, Some(value))];
        let original = fields.as_ptr();
        session
            .turn(|turn| {
                REQUEST.set(Some((0, usize::MAX)));
                let result = tree::publish_fields(
                    turn,
                    id,
                    fields,
                    &before,
                    &mut next,
                    i32::eq,
                    |_, _, _, _| Ok(()),
                );
                let (_, left) = REQUEST.replace(None).unwrap();
                assert_eq!(usize::MAX - left, 1);
                result
            })
            .unwrap();
        assert_eq!(next.fields(id).as_ptr(), original);
        assert_eq!(next.fields(id)[0].1, Some(value));
        if value == 2 {
            assert_eq!(before.fields(id)[0].1, Some(1));
        }
    }
}

#[test]
fn a_fresh_child_only_copies_its_label_into_the_scene() {
    use exact_core::{
        keyed::{instances::Instances, text::Row, tree, Scalar},
        layout_seam::LayoutKind,
        CoreSession,
    };

    for name in [None, Some(""), Some("a/b:β")] {
        let mut s = CoreSession::new(17);
        s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
        let label = "長".repeat(337);
        let node = tree::Node {
            row: Row {
                key: "key".into(),
                text: Some(label.clone()),
                test_id: name.map(str::to_owned),
            },
            declaration: 42,
            kind: LayoutKind::Text,
            fields: vec![],
            children: vec![],
        };
        let parent = s
            .turn(|turn| {
                let id = turn.layout_node(
                    "",
                    None,
                    LayoutKind::Container,
                    Default::default(),
                    Default::default(),
                )?;
                REQUEST.set(Some((label.len(), usize::MAX)));
                let result = tree::reconcile(
                    turn,
                    id,
                    vec![node],
                    &Instances::default(),
                    &mut Instances::default(),
                    String::as_str,
                    String::eq,
                    |_, _, _, _| Ok(()),
                );
                let (_, left) = REQUEST.replace(None).unwrap();
                result?;
                assert_eq!(usize::MAX - left, 1);
                Ok(id)
            })
            .unwrap();
        let rows = s.collection(parent).unwrap();
        let child = rows.iter().next().unwrap();
        let row = rows.row(child).unwrap();
        assert_eq!(rows.base().version, 1);
        assert_eq!(row.text_role(), Some((true, name)));
        assert_eq!(
            row.fields(),
            &[
                Scalar::Utf8("key".into()),
                Scalar::Utf8(label),
                Scalar::Bool(name.is_some()),
                Scalar::Utf8(name.unwrap_or_default().into()),
                Scalar::Bool(true),
                Scalar::U32(42),
                Scalar::U32(LayoutKind::Text as u32)
            ]
        );
    }
}

#[test]
fn multi_split_and_move_preserve_ranks_and_snapshot_isolation() {
    use exact_core::{order_tree::CountedOrderTree, CoreFault, SlotId};

    let mut tree = CountedOrderTree::default();
    let mut model = Vec::new();
    for i in 0..160u32 {
        let id = SlotId::initial(i);
        let at = if i % 5 == 0 { i / 2 } else { i };
        let before = tree.insert_at(at, id, 1).unwrap();
        assert_eq!(before, at);
        model.insert(at as usize, id);
    }
    let snapshot = tree.clone();

    // Refused operations on promoted BTree must leave the tree untouched.
    assert_eq!(
        tree.insert_at(tree.len() + 1, SlotId::initial(999), 1),
        Err(CoreFault::OutOfBounds)
    );
    assert_eq!(
        tree.move_to_post_removal(model[0], tree.len()),
        Err(CoreFault::OutOfBounds)
    );
    assert_eq!(tree.remove(SlotId::initial(999)), Err(CoreFault::StaleBase));

    // Valid moves and removals match the Vec oracle and leave snapshot unchanged.
    for step in 0..24u32 {
        let idx = (step as usize * 7) % model.len();
        let id = model.remove(idx);
        let dest = (step as usize * 11) % (model.len() + 1);
        let (from, to, w) = tree.move_to_post_removal(id, dest as u32).unwrap();
        assert_eq!((from, to, w), (idx as u32, dest as u32, 1));
        model.insert(dest, id);
    }
    for _ in 0..40 {
        let mid = model.len() / 2;
        let id = model.remove(mid);
        let (before, w) = tree.remove(id).unwrap();
        assert_eq!((before, w), (mid as u32, 1));
    }
    assert_eq!(tree.iter().collect::<Vec<_>>(), model);
    assert_eq!(snapshot.len(), 160);
}

#[test]
fn encoding_interleaved_children_allocates_only_the_output() {
    use exact_core::layout_seam::LayoutKind::{Container, Text};
    let mut s = exact_core::CoreSession::new(23);
    s.set_layout_driver(Some(Box::new(Fixed::new())));
    let root = s
        .turn(|t| {
            let root = t.layout_node("", None, Container, SPACE, Default::default())?;
            for _ in 0..48 {
                let parent = t.layout_node("", Some(root), Container, SPACE, Default::default())?;
                t.layout_node("a", Some(parent), Text, SPACE, Default::default())?;
                t.layout_node("b", Some(parent), Text, SPACE, Default::default())?;
            }
            Ok(root)
        })
        .unwrap();
    let revision = s.take_revision().unwrap();
    let delta = &revision.delta;
    REQUEST.set(Some((0, usize::MAX)));
    let encoded = delta.encode();
    let (_, left) = REQUEST.replace(None).unwrap();
    let encoded = encoded.unwrap();
    let splices: Vec<_> = delta.child_splices().collect();
    assert_eq!(splices.len(), 49);
    assert_eq!(splices[0].parent, root);
    assert_eq!(splices[0].inserted_slice.len(), 48);
    let mut tail = Vec::new();
    for splice in splices {
        tail.push(9);
        for n in [
            splice.parent.slot,
            splice.parent.generation,
            splice.index,
            splice.remove_count,
            splice.inserted_slice.len() as u32,
        ] {
            tail.extend(n.to_le_bytes());
        }
        for id in splice.inserted_slice {
            tail.extend(id.slot.to_le_bytes());
            tail.extend(id.generation.to_le_bytes());
        }
    }
    assert!(encoded.ends_with(&tail));
    assert_eq!(usize::MAX - left, 1);
}

#[test]
fn creations_skip_the_update_buffer() {
    let mut session = exact_core::CoreSession::new(11);
    session.turn(|t| t.create_text("mounted")).unwrap();
    REQUEST.set(Some((0, usize::MAX)));
    let updates = session.pending_updates();
    let (_, left) = REQUEST.replace(None).unwrap();
    assert!(updates.is_none());
    assert_eq!(usize::MAX - left, 0);
}
