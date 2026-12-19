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
    let frame = current.get(next).unwrap().frame();
    session.take_revision().unwrap();
    scratch.write(|_| {
        assert_eq!(session.reader_frame(next), Some(frame));
        assert_eq!(session.reader_frame(first), None);
        assert!(session.scene.visible(next));
        assert!(!session.scene.visible(first));
        assert_eq!(held.resolve(old), Some(first));
        assert_eq!(current.resolve(old), None);
        assert_eq!(current.resolve(new), Some(next));
        assert_eq!(held.with_resolved(old, |row| row.id), Some(first));
        assert_eq!(
            current.with_resolved(old, |_| panic!("retired mount")),
            None::<()>
        );
        assert_eq!(current.with_resolved(0, |_| ()), None);
        #[cfg(debug_assertions)]
        let before = current.nodes.row_reads.get();
        assert_eq!(
            current.with_resolved(new, |row| (row.id, row.number)),
            Some((next, new))
        );
        #[cfg(debug_assertions)]
        assert_eq!(current.nodes.row_reads.get() - before, 1);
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

#[test]
fn refusing_a_higher_slot_preserves_the_root_and_the_snapshot() {
    let mut tree = Tree::default();
    let set = |tree: &mut Tree<u32>, slot, value| {
        tree.set(
            slot,
            value,
            #[cfg(debug_assertions)]
            &mut CoreCounters::default(),
        )
    };
    set(&mut tree, 15, Some(7)).unwrap();
    assert_eq!(tree.pool.allocated_slots(), 1);
    let snapshot = tree.clone();
    let last = SLOT_LIMIT - 1;
    let low = |tree: &Tree<u32>| {
        assert_eq!(
            (tree.len(), tree.select(0), tree.get(last)),
            (1, Some(7), None)
        );
        assert_eq!((tree.rank(15), tree.rank(16), tree.rank(last)), (0, 1, 1));
    };
    let mut held = Vec::new();
    tree.pool.refuse_page();
    while let Ok(page) = tree.pool.put(Page::Branch(core::array::from_fn(|_| None))) {
        held.push(page);
    }
    // Three ancestors over the old leaf and three new pages for the high slot.
    for _ in 0..6 {
        tree.pool.refuse_page();
        set(&mut tree, last, None).unwrap();
        assert_eq!(
            set(&mut tree, last, Some(9)),
            Err(CoreFault::AllocationRefused)
        );
        low(&tree);
        low(&snapshot);
        drop(held.pop().unwrap());
    }
    set(&mut tree, last, Some(9)).unwrap();
    assert_eq!(
        (tree.rank(last), tree.select(0), tree.select(1)),
        (1, Some(7), Some(9))
    );
    low(&snapshot);
}

#[test]
fn scene_directories_refuse_slots_above_the_last_leaf() {
    let mut tree = Tree::default();
    let set = |tree: &mut Tree<u32>, slot| {
        tree.set(
            slot,
            Some(slot),
            #[cfg(debug_assertions)]
            &mut CoreCounters::default(),
        )
    };
    set(&mut tree, 0).unwrap();
    set(&mut tree, 0).unwrap();
    assert_eq!(tree.pool.allocated_slots(), 1);
    for slot in [0, 15, 16, 255, 256, 4095, 4096, SLOT_LIMIT - 1] {
        let retained = tree.clone();
        let previous = tree.len();
        set(&mut tree, slot).unwrap();
        assert_eq!(tree.rank(slot), tree.len() - 1);
        assert_eq!(tree.select(tree.len() - 1), Some(slot));
        for invalid in [SLOT_LIMIT, 1 << 28, u32::MAX] {
            assert_eq!(set(&mut tree, invalid), Err(CoreFault::OutOfBounds));
            let row = tree.values.put(invalid).unwrap();
            let result = tree.set_handle(
                invalid,
                Some(row),
                #[cfg(debug_assertions)]
                &mut CoreCounters::default(),
            );
            assert_eq!(result, Err(CoreFault::OutOfBounds));
            assert_eq!((tree.get(invalid), tree.rank(invalid)), (None, tree.len()));
            assert_eq!(retained.len(), previous);
            assert_eq!(tree.get(slot), Some(slot));
        }
    }
}

#[test]
fn a_bulk_revision_releases_scratch_and_a_sparse_edit_reuses_its_page() {
    fn publish(session: &mut crate::CoreSession) {
        let epoch = session.take_revision().unwrap().epoch;
        session.release_records();
        session.acknowledge(epoch).unwrap();
    }
    let mut session = crate::CoreSession::new(1);
    let last = session
        .turn(|turn| {
            for _ in 0..2048 {
                turn.create_text("row")?;
            }
            turn.create_text("last")
        })
        .unwrap();
    assert!(session.staged_text.rows.get(last.slot).is_some());
    publish(&mut session);
    assert!(session.staged_text.rows.get(last.slot).is_none());
    session.turn(|turn| turn.set_text(last, "edit")).unwrap();
    publish(&mut session);
    assert!(session.staged_text.rows.get(last.slot).is_some());
    session.staged_text.rows.refuse_page = true;
    session.turn(|turn| turn.set_text(last, "again")).unwrap();
}
