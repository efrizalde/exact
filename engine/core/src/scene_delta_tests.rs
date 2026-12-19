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
    let mut cursor = removed.iter();
    let walked: Vec<_> = core::iter::from_fn(|| cursor.next_mapped(|&slot| slot)).collect();
    assert_eq!(walked, [0, 15, 22, 256, 4095, 65535]);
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

#[test]
fn cursor_encoding_coalesced_splices_and_property_dedup_match_semantics() {
    use crate::layout_seam::{Constraints, LayoutKind};
    use crate::scene_delta::{NodeEdit, PendingItem, StringProperty};
    use crate::style_ir::{StyleIr, StyleOperand, StylePropId, StyleRule, StyleSite, StyleValue};

    let mut session = crate::CoreSession::new(71);
    session.set_layout_driver(Some(alloc::boxed::Box::new(
        crate::layout_seam::tests::MockDriver::default(),
    )));
    let bordered = StyleSite::new(
        StyleIr::compile(&[
            StyleRule {
                selector: Default::default(),
                specificity: 1,
                order: 0,
                property: StylePropId::BORDER_WIDTH_TOP,
                operand: StyleOperand::Value(StyleValue::Factor(1.0f32.to_bits())),
            },
            StyleRule {
                selector: Default::default(),
                specificity: 1,
                order: 1,
                property: StylePropId::BORDER_STYLE_TOP,
                operand: StyleOperand::Value(StyleValue::Keyword(1)),
            },
        ])
        .unwrap(),
    );

    let (root, cards, leaves) = session
        .turn(|t| {
            let root = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(640 * 64, 480 * 64),
                Default::default(),
            )?;
            let mut cards = Vec::new();
            let mut leaves = Vec::new();
            for i in 0..8usize {
                let card = t.layout_node(
                    "",
                    Some(root),
                    LayoutKind::Container,
                    Constraints::default(),
                    bordered.clone(),
                )?;
                t.set_string_property(card, StringProperty::SemanticTag, "article")?;
                t.set_style_choice(card, 1, 2)?;
                t.set_style_choice(card, 3, 4)?;
                let a = t.layout_node(
                    "shared",
                    Some(card),
                    LayoutKind::Text,
                    Constraints::default(),
                    Default::default(),
                )?;
                t.set_role(a, Some(1))?;
                let b = t.layout_node(
                    if i == 3 { "dialog-leaf" } else { "shared" },
                    Some(card),
                    LayoutKind::Text,
                    Constraints::default(),
                    Default::default(),
                )?;
                if i == 3 {
                    t.set_string_property(b, StringProperty::Id, "modal-1")?;
                    t.set_string_property(b, StringProperty::SemanticTag, "dialog")?;
                }
                cards.push(card);
                leaves.push((a, b));
            }
            t.set_string_property(cards[0], StringProperty::NavigationKey, "42")?;
            t.set_string_property(cards[1], StringProperty::NavigationBack, "back")?;
            Ok((root, cards, leaves))
        })
        .unwrap();

    // Coalesced parent order preserves exact ascending insertion order.
    let order = session.reader().child_order(root);
    assert_eq!(order.len() as usize, cards.len());
    for (i, &card) in cards.iter().enumerate() {
        assert_eq!(order.get(i as u32), Some(card));
    }

    // Deduplicated cards share properties without aliasing subsequent mutations or rollbacks.
    let p2 = session.reader().get(cards[2]).unwrap().properties;
    let p3 = session.reader().get(cards[3]).unwrap().properties;
    assert_eq!(p2, p3);
    assert!(p2.identical(&p3));

    let rev = session.take_revision().unwrap();
    let expected = core::iter::once(root).chain(
        cards
            .iter()
            .zip(&leaves)
            .flat_map(|(&card, &(a, b))| [card, a, b]),
    );
    assert!(rev
        .delta
        .records()
        .map(|(edit, _)| edit.id())
        .eq(expected.clone()));
    assert!(session
        .reader()
        .preorder(&[root])
        .map(|r| r.unwrap().0.id)
        .eq(expected));
    assert_eq!(rev.delta.child_splices().count(), 1 + cards.len());
    assert!(!rev.delta.encode().unwrap().is_empty());

    let ep = rev.epoch;
    drop(rev);
    session.acknowledge(ep).unwrap();

    // Mutating one deduplicated card leaves its peer intact; refusal rolls back cleanly.
    let refused = session.turn(|t| {
        t.set_style_choice(cards[2], 1, 9)?;
        assert!(t.has_dialog_target("modal-1", 99, crate::DialogTarget::Modal));
        t.remove(leaves[3].1)?;
        assert!(!t.has_dialog_target("modal-1", 99, crate::DialogTarget::Modal));
        let sites = t.split_sites(98, 99);
        assert_eq!(sites.keyed, alloc::vec![(cards[0], 42)]);
        assert_eq!(sites.outlets, alloc::vec![cards[1]]);
        let stale = SlotId {
            generation: cards[2].generation + 1,
            ..cards[2]
        };
        t.set_style_choice(stale, 1, 7)
    });
    assert_eq!(
        refused,
        Err(crate::CoreVerdict::Refused(crate::RefusalCause::Fault(
            CoreFault::StaleSlot
        )))
    );
    assert!(session.take_revision().is_none());
    let choice = |session: &crate::CoreSession, id| {
        session.reader().get(id).unwrap().properties.style_choice(1)
    };
    for &id in &cards[2..4] {
        assert_eq!(choice(&session, id), Some(2));
    }

    session
        .turn(|t| {
            t.set_style_choice(cards[2], 1, 9)?;
            t.set_text(leaves[0].0, "edited")
        })
        .unwrap();
    assert_eq!(choice(&session, cards[2]), Some(9));
    assert_eq!(choice(&session, cards[3]), Some(2));
    let mut visited = Vec::new();
    assert_eq!(
        session.visit_pending(|item| {
            if let PendingItem::Updated(n) = item {
                visited.push(n.id);
            }
            true
        }),
        Some(true)
    );
    let edit_ids: Vec<_> = session.pending_edit_ids().collect();
    assert_eq!(visited, edit_ids);
    let rev2 = session.take_revision().unwrap();
    let rec2: Vec<_> = rev2.delta.records().collect();
    assert!(rec2
        .iter()
        .any(|(e, _)| matches!(e, NodeEdit::Updated(n) if n.id == cards[2])));
    assert!(rec2
        .iter()
        .any(|(e, _)| matches!(e, NodeEdit::Updated(n) if n.id == leaves[0].0)));
    assert!(!rev2.delta.encode().unwrap().is_empty());
}

#[test]
fn dialog_targets_use_the_first_matching_id_before_testing_its_role() {
    use crate::DialogTarget::{Anchor, Modal, Popover};
    use columns::{link, Kind};
    static LINK: columns::Link = link(|_, _| unreachable!());
    let mut session = crate::CoreSession::new(73);
    let first = session
        .turn(|t| {
            let first = t.create_text("first")?;
            let second = t.create_text("second")?;
            for id in [first, second] {
                t.set_string_property(id, StringProperty::Id, "target")?;
            }
            t.set_string_property(second, StringProperty::SemanticTag, "dialog")?;
            Ok(first)
        })
        .unwrap();
    session
        .turn(|t| {
            assert!(!t.has_dialog_target("target", 99, Modal));
            assert!(t.has_dialog_target("target", 99, Anchor));
            t.set_column(&LINK, first, 99, Kind::Bool, Some(Operand::Bool(true)))?;
            assert!(t.has_dialog_target("target", 99, Popover));
            t.set_string_property(first, StringProperty::RoleTokens, "alertdialog")?;
            assert!(!t.has_dialog_target("target", 99, Popover));
            assert!(t.has_dialog_target("target", 99, Modal));
            t.clear_string_property(first, StringProperty::RoleTokens)?;
            t.set_string_property(first, StringProperty::Id, "")?;
            assert!(!t.has_dialog_target("", 99, Anchor));
            assert!(t.has_dialog_target("target", 99, Modal));
            Ok(())
        })
        .unwrap();
}

#[test]
fn text_query_keeps_its_snapshot_while_the_session_advances() {
    let mut session = crate::CoreSession::new(74);
    let id = session.turn(|t| t.create_text("held")).unwrap();
    let held = session.reader();
    let texts = held
        .texts(Some(id), |slot| {
            session.turn(|t| t.set_text(slot, "new")).unwrap();
            true
        })
        .unwrap();
    assert_eq!(texts, ["held"]);
    assert!(session.reader().get(id).unwrap().text == "new");
}

#[test]
fn a_removal_visitor_can_release_the_previous_revision() {
    use crate::layout_seam::{Constraints, LayoutKind};
    let mut session = crate::CoreSession::new(75);
    session.set_layout_driver(Some(alloc::boxed::Box::new(
        crate::layout_seam::tests::MockDriver::default(),
    )));
    let child = session
        .turn(|t| {
            let space = Constraints::new(6400, 6400);
            let root = t.layout_node("", None, LayoutKind::Container, space, Default::default())?;
            t.layout_node(
                "child",
                Some(root),
                LayoutKind::Text,
                space,
                Default::default(),
            )
        })
        .unwrap();
    let mut held = session.take_revision();
    session.turn(|t| t.remove(child)).unwrap();
    assert_eq!(
        session.visit_pending(|item| {
            assert!(matches!(item, PendingItem::Removed(id) if id == child));
            drop(held.take().unwrap());
            false
        }),
        Some(false)
    );
}
