use exact_core::{order_tree::CountedOrderTree, SlotId};

#[cfg(debug_assertions)]
#[test]
fn order_walk_stops_at_the_logical_and_rendered_limits() {
    use exact_core::CoreFault;
    let mut tree = CountedOrderTree::default();
    for n in [0, 1, 32, 33, 528] {
        for i in tree.len()..n {
            tree.insert_at(i, SlotId::initial(i), i % 3).unwrap();
        }
        let before = tree.counters().tree_steps;
        assert_eq!(tree.select_logical(n), Err(CoreFault::OutOfBounds));
        assert_eq!(
            tree.select_rendered(tree.rendered_len()),
            Err(CoreFault::OutOfBounds)
        );
        assert_eq!(tree.counters().tree_steps, before, "length {n}");
    }
}

#[cfg(debug_assertions)]
#[test]
fn order_walk_selects_the_row_from_the_leaf_it_reached() {
    let mut tree = CountedOrderTree::default();
    for n in [6, 33, 528] {
        for i in tree.len()..n {
            tree.insert_at(i, SlotId::initial(i), i % 3).unwrap();
        }
        let id = SlotId::initial(5);
        let start = tree.counters().tree_steps;
        let index = tree.rank_rendered(id).unwrap();
        let depth = tree.counters().tree_steps - start;
        let before = tree.counters().tree_steps;
        assert_eq!(tree.select_rendered(index + 1), Ok((id, 1)));
        assert_eq!(tree.select_logical(5), Ok(id));
        assert_eq!(tree.counters().tree_steps - before, 2 * depth);
    }
}

#[cfg(debug_assertions)]
#[test]
fn a_removal_that_keeps_its_leaf_full_enough_walks_only_the_rank_path() {
    for n in [33, 80, 529] {
        let mut tree = CountedOrderTree::default();
        for i in 0..n {
            tree.insert_at(i, SlotId::initial(i), i % 3).unwrap();
        }
        let id = SlotId::initial(n);
        let width = tree.rendered_len();
        tree.insert_at(0, id, 3).unwrap();
        let before = tree.counters();
        let start = tree.rank_rendered(id).unwrap();
        let depth = tree.counters().tree_steps - before.tree_steps;
        assert_eq!(tree.remove(id), Ok((start, 3)));
        let after = tree.counters();
        assert_eq!(after.nodes_split_or_merged, before.nodes_split_or_merged);
        assert_eq!(
            after.tree_steps - before.tree_steps,
            2 * depth,
            "length {n}"
        );
        assert_eq!(tree.rendered_len(), width);
        let last = SlotId::initial(n - 1);
        assert_eq!(tree.select_logical(n - 1), Ok(last));
        assert_eq!(tree.rank_rendered(last), Ok(width - (n - 1) % 3));
    }
}

#[cfg(debug_assertions)]
#[test]
fn order_walk_inserts_directly_in_a_single_leaf() {
    let mut tree = CountedOrderTree::default();
    let mut widths = Vec::new();
    for i in 0..32 {
        let at = (i * 11) % (i + 1);
        let expected = widths[..at as usize].iter().sum();
        let before = tree.counters().tree_steps;
        assert_eq!(tree.insert_at(at, SlotId::initial(i), i % 4), Ok(expected));
        assert_eq!(tree.counters().tree_steps, before, "length {i}");
        widths.insert(at as usize, i % 4);
    }
}

#[test]
fn order_walk_checks_the_slot_and_width_before_editing_a_leaf() {
    use exact_core::CoreFault::{IntegerOverflow, OutOfBounds, StaleBase};
    let mut tree = CountedOrderTree::default();
    let id = SlotId::initial(5);
    let stale = SlotId {
        generation: 1,
        ..id
    };
    let marker = SlotId::initial(7);
    assert_eq!(tree.insert_at(0, id, u32::MAX), Ok(0));
    assert_eq!(tree.insert_at(2, stale, 1), Err(StaleBase));
    assert_eq!(tree.insert_at(2, marker, 1), Err(IntegerOverflow));
    assert_eq!(tree.insert_at(2, marker, 0), Err(OutOfBounds));
    assert_eq!(tree.remove(stale), Err(StaleBase));
    assert_eq!(tree.insert_at(0, marker, 0), Ok(0));
    assert_eq!(tree.select_rendered(u32::MAX - 1), Ok((id, u32::MAX - 1)));
    assert_eq!(tree.remove(id), Ok((0, u32::MAX)));
    assert_eq!(tree.rendered_len(), 0);
    assert_eq!(tree.select_logical(0), Ok(marker));
}

#[test]
fn rendered_rank_counts_contributions() {
    let mut tree = CountedOrderTree::default();
    for n in [10, 100, 1_000, 10_000] {
        for i in tree.len()..n {
            tree.insert_at(
                i,
                SlotId {
                    slot: i,
                    generation: 1,
                },
                i % 3,
            )
            .unwrap();
        }
        let mut rank = 0;
        for i in 0..n {
            let id = SlotId {
                slot: i,
                generation: 1,
            };
            assert_eq!(tree.rank_rendered(id).unwrap(), rank);
            for j in 0..i % 3 {
                assert_eq!(tree.select_rendered(rank + j).unwrap(), (id, j));
            }
            rank += i % 3;
        }
    }
}

#[path = "keyed/support.rs"]
mod common;
use common::*;
use exact_core::{
    keyed::{KeyedEdit, Scalar},
    CoreFault, CoreVerdict, RefusalCause,
};

#[test]
fn duplicate_handles_and_transactional_refusal() {
    let (mut s, p) = mount(true);
    apply(&mut s, p, (0..100).map(|i| insert(i, 7)).collect());
    settle(&mut s);
    let ids: Vec<_> = s.collection(p).unwrap().iter().collect();
    s.turn(|t| t.set_local_count(p, ids[1], 81)).unwrap();
    let stale = receipt(&s, p, vec![KeyedEdit::Delete(ids[1])]);
    apply(
        &mut s,
        p,
        vec![
            KeyedEdit::Delete(ids[0]),
            KeyedEdit::Move {
                id: ids[1],
                dest_after_removal: 48,
            },
        ],
    );
    let c = s.collection(p).unwrap();
    assert_eq!(c.order().select_logical(48).unwrap(), ids[1]);
    assert_eq!(c.row(ids[1]).unwrap().local_count, 81);
    assert_eq!(s.reader().get(ids[1]).unwrap().text, "Note 7 at 48 (81)");
    let old = c.base();
    let epoch = s.reader().epoch();
    let refused = Err(CoreVerdict::Refused(RefusalCause::Fault(
        CoreFault::StaleBase,
    )));
    assert_eq!(s.turn(|t| t.apply_keyed(stale)), refused);
    let r = receipt(
        &s,
        p,
        vec![KeyedEdit::Delete(ids[1]), KeyedEdit::Delete(ids[0])],
    );
    assert_eq!(s.turn(|t| t.apply_keyed(r)), refused);
    assert_eq!(s.reader().epoch(), epoch);
    let c = s.collection(p).unwrap();
    assert_eq!(c.base(), old);
    assert_eq!(c.order().select_logical(48).unwrap(), ids[1]);
    assert_eq!(c.row(ids[1]).unwrap().local_count, 81);
}

#[test]
fn adjacent_deletions_share_the_rank_path_in_both_orders() {
    let (mut s, p) = mount(false);
    // Give the first leaf space to lose twelve rows without merging.
    let edits = (0..34)
        .map(|i| insert(i, i))
        .chain((34..46).map(|i| insert(0, i)));
    apply(&mut s, p, edits.collect());
    settle(&mut s);
    let mut ids: Vec<_> = s.collection(p).unwrap().iter().collect();
    let held = s.reader();
    #[cfg(debug_assertions)]
    let before = s.order_counters(p);
    let gone: Vec<_> = ids.drain(2..14).collect();
    apply(
        &mut s,
        p,
        gone.iter().copied().map(KeyedEdit::Delete).collect(),
    );
    #[cfg(debug_assertions)]
    assert_eq!(s.order_counters(p).tree_steps - before.tree_steps, 4);
    let c = s.collection(p).unwrap();
    let order = s.reader().child_order(p);
    assert!(c.iter().eq(ids.iter().copied()));
    assert_eq!(order.len() as usize, ids.len());
    for (at, id) in ids.into_iter().enumerate() {
        assert_eq!(order.get(at as u32), Some(id));
        assert_eq!(c.order().rank_logical(id), Ok(at as u32));
        assert_eq!(c.order().rank_rendered(id), Ok(at as u32));
    }
    for id in gone {
        assert!(held.get(id).is_some());
        assert!(s.reader().get(id).is_none());
        assert!(c.row(id).is_none());
    }
}

#[test]
fn deletion_runs_stop_at_a_move_and_leave_later_positions_current() {
    let (mut s, p) = mount(true);
    apply(&mut s, p, (0..8).map(|i| insert(i, i)).collect());
    settle(&mut s);
    let ids: Vec<_> = s.collection(p).unwrap().iter().collect();
    let mut edits: Vec<_> = [4, 5, 2, 0].map(|i| KeyedEdit::Delete(ids[i])).into();
    edits.extend([
        KeyedEdit::Move {
            id: ids[7],
            dest_after_removal: 1,
        },
        insert(1, 8),
        KeyedEdit::Delete(ids[3]),
    ]);
    apply(&mut s, p, edits);
    let order = s.reader().child_order(p);
    let rows: Vec<_> = s.collection(p).unwrap().iter().collect();
    assert_eq!(rows, [ids[1], order.get(1).unwrap(), ids[7], ids[6]]);
    assert_eq!(order.len(), 4);
    for (at, key) in [1, 8, 7, 6].into_iter().enumerate() {
        let id = rows[at];
        assert_eq!(order.get(at as u32), Some(id));
        assert_eq!(
            s.reader().get(id).unwrap().text,
            format!("Note {key} at {at} (0)").as_str()
        );
    }
}

#[test]
fn position_binding_can_use_a_different_display_expression() {
    let (mut s, p) = mount_with_binding(exact_core::keyed::RowBinding::positioned(
        1,
        |field, count, position| Ok(format!("{position}:{field}:{count}")),
    ));
    apply(&mut s, p, vec![insert(0, 1)]);
    let id = s.collection(p).unwrap().order().select_logical(0).unwrap();
    s.turn(|t| t.set_local_count(p, id, 12)).unwrap();
    apply(&mut s, p, vec![insert(0, 2)]);
    assert_eq!(s.reader().get(id).unwrap().text, "1:Note 1:12");
}

#[test]
fn only_real_position_readers_run_on_head_insert() {
    for positioned in [false, true] {
        let (mut s, p) = mount(positioned);
        apply(&mut s, p, (0..100).map(|i| insert(i, i)).collect());
        #[cfg(debug_assertions)]
        let before = s.collection(p).unwrap().visits();
        apply(&mut s, p, vec![insert(0, 100)]);
        let c = s.collection(p).unwrap();
        #[cfg(debug_assertions)]
        assert_eq!(c.visits() - before, if positioned { 101 } else { 1 });
        let id = c.order().select_logical(100).unwrap();
        assert_eq!(c.row(id).unwrap().fields()[0], Scalar::U32(99));
        if positioned {
            assert_eq!(s.reader().get(id).unwrap().text, "Note 99 at 100 (0)");
        }
    }
}

#[test]
fn moves_splits_and_merges_preserve_both_counts() {
    let mut tree = CountedOrderTree::default();
    let mut oracle = Vec::new();
    let mut seed = 99u32;
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed
    };
    for i in 0..2400 {
        let at = random() as usize % (oracle.len() + 1);
        let id = SlotId {
            slot: i,
            generation: 11,
        };
        let width = random() % 4;
        tree.insert_at(at as u32, id, width).unwrap();
        oracle.insert(at, (id, width));
    }
    for i in 0..4800 {
        let at = random() as usize % oracle.len();
        let (id, w) = oracle.remove(at);
        let start: u32 = oracle[..at].iter().map(|v| v.1).sum();
        let before = tree.counters().tree_steps;
        if i % 2 == 0 {
            let dest = random() as usize % (oracle.len() + 1);
            let rank = oracle[..dest].iter().map(|v| v.1).sum();
            assert_eq!(
                tree.move_to_post_removal(id, dest as u32).unwrap(),
                (start, rank, w)
            );
            oracle.insert(dest, (id, w));
        } else {
            assert_eq!(tree.remove(id).unwrap(), (start, w));
        }
        assert!(tree.counters().tree_steps - before < 128);
    }
    assert!(tree.is_empty());
    #[cfg(debug_assertions)]
    assert!(tree.counters().nodes_split_or_merged > 32);
}

#[test]
fn multi_child_moves_encode_post_removal_rendered_coordinates() {
    use exact_core::splices::*;
    let handle = |slot| SlotId {
        slot,
        generation: 7,
    };
    let mut tree = CountedOrderTree::default();
    let base = SceneBase {
        acknowledged: 0,
        frozen: None,
        head: 0,
    };
    let parent = handle(99);
    let input = PendingSplices::new(base, parent, Default::default());
    let mut edits = Vec::new();
    for (i, ids) in [vec![0], vec![], vec![1, 2, 3], vec![4]]
        .into_iter()
        .enumerate()
    {
        edits.extend(
            tree.insert_contribution(
                i as u32,
                handle(i as u32 + 10),
                ids.into_iter().map(handle).collect(),
            )
            .unwrap(),
        );
    }
    let prefix = coalesce_splices(
        &input,
        TurnSplices {
            base,
            parent,
            head: 1,
            edits: &edits,
            anchors: &[],
        },
    )
    .unwrap();
    let base = SceneBase {
        acknowledged: 1,
        head: 1,
        frozen: None,
    };
    let input = PendingSplices::new(base, parent, prefix.order().clone());
    let mut edits = Vec::new();
    edits.extend(tree.move_contribution(handle(11), 3).unwrap());
    edits.extend(tree.move_contribution(handle(12), 2).unwrap());
    assert_eq!(edits.len(), 1);
    let next = coalesce_splices(
        &input,
        TurnSplices {
            base,
            parent,
            head: 2,
            edits: &edits,
            anchors: &[],
        },
    )
    .unwrap();
    let mut order: Vec<_> = (0..5).map(handle).collect();
    for sp in next.records() {
        let i = sp.index as usize;
        order.splice(i..i + sp.remove_count as usize, sp.inserted_slice);
    }
    assert_eq!(order, [0, 4, 1, 2, 3].map(handle));
}

/// A turn's insertions that each begin where the one before ends are coalesced as one
/// span. Every list of edits gives the order, the records and the encoded length that
/// its edits give one turn at a time, where no two are joined; the seed joins an
/// insertion that does not continue the last and is refused.
#[test]
fn adjacent_insertions_coalesce_as_each_alone_does() {
    use exact_core::splices::{
        coalesce_splices, PendingSplices, SceneBase, SpliceEdit, TurnSplices,
    };
    let handle = |slot| SlotId {
        slot,
        generation: 3,
    };
    let parent = handle(900);
    let base = |head| SceneBase {
        acknowledged: 0,
        frozen: None,
        head,
    };
    let insert = |index: u32, ids: &[u32]| SpliceEdit::Replace {
        index,
        remove: 0,
        insert: ids.iter().copied().map(handle).collect(),
    };
    let replace = |index: u32, remove: u32, ids: &[u32]| SpliceEdit::Replace {
        index,
        remove,
        insert: ids.iter().copied().map(handle).collect(),
    };
    let lists: Vec<Vec<SpliceEdit>> = vec![
        // Rows mounted in order, then one at the head.
        vec![
            insert(0, &[1]),
            insert(1, &[2]),
            insert(2, &[3]),
            insert(0, &[4]),
        ],
        // A replacement continued by insertions, an empty one among them.
        vec![
            insert(0, &[1, 2, 3]),
            replace(1, 2, &[5]),
            insert(2, &[]),
            insert(2, &[6, 7]),
        ],
        // An insertion that does not continue the last, and one that removes.
        vec![
            insert(0, &[1, 2]),
            insert(1, &[3]),
            insert(3, &[4]),
            replace(4, 0, &[8]),
            replace(0, 1, &[9]),
        ],
        // A move between two runs.
        vec![
            insert(0, &[1]),
            insert(1, &[2]),
            SpliceEdit::Move {
                index: 0,
                count: 1,
                dest_after_removal: 1,
            },
            insert(2, &[3]),
            insert(3, &[4]),
        ],
    ];
    for edits in lists {
        let start = PendingSplices::new(base(0), parent, Default::default());
        let turn = |head, edits| TurnSplices {
            base: base(head - 1),
            parent,
            head,
            edits,
            anchors: &[],
        };
        let together = coalesce_splices(&start, turn(1, &edits)).unwrap();
        let mut alone = start.clone();
        for (i, edit) in edits.iter().enumerate() {
            alone =
                coalesce_splices(&alone, turn(i as u64 + 1, std::slice::from_ref(edit))).unwrap();
        }
        let order = |p: &PendingSplices| -> Vec<_> {
            (0..p.order().len()).map(|i| p.order().get(i)).collect()
        };
        assert_eq!(order(&together), order(&alone), "{edits:?}");
        assert_eq!(together.records(), alone.records(), "{edits:?}");
        assert_eq!(together.encoded_len(), alone.encoded_len(), "{edits:?}");
    }
}

#[path = "support/notes.rs"]
mod notes;

#[test]
fn notes_draft_survives_back_and_follows_its_key() {
    use exact_core::layout_seam::Constraints;
    let (mut s, p) = mount(false);
    let mut notes = notes::Notes::default();
    apply(&mut s, p, vec![insert(0, 1), insert(1, 2)]);
    let ids: Vec<_> = s.collection(p).unwrap().iter().collect();
    let open = |notes: &mut notes::Notes, s: &mut exact_core::CoreSession, id| {
        notes
            .turn(s, |notes, t| {
                let d = notes.open_note(t, p, id, Constraints::new(64000, 64000))?;
                notes.note_reply(t, d.frame, "source")?;
                Ok(d)
            })
            .unwrap()
    };
    let d = open(&mut notes, &mut s, ids[0]);
    let refused = notes.turn(&mut s, |notes, t| {
        notes.type_note(t, d.frame, "refused draft")?;
        Err::<(), _>(CoreFault::InvalidPhase)
    });
    assert_eq!(
        refused,
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::InvalidPhase
        )))
    );
    assert_eq!(s.reader().get(d.input).unwrap().text, "source");
    assert_eq!(notes.detail().unwrap().input, d.input);

    let limit = s.limits().committed_effects;
    s.limits().committed_effects = 0;
    let aborted = notes.turn(&mut s, |notes, t| {
        notes.type_note(t, d.frame, "aborted draft")?;
        t.propose_effect(1)
    });
    s.limits().committed_effects = limit;
    assert_eq!(
        aborted,
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::AllocationRefused
        )))
    );
    assert_eq!(s.reader().get(d.input).unwrap().text, "source");
    assert!(s.effects().is_empty());
    notes
        .turn(&mut s, |notes, t| notes.back_from_note(t, d.frame))
        .unwrap();
    let d = open(&mut notes, &mut s, ids[0]);
    assert_eq!(s.reader().get(d.input).unwrap().text, "source");
    notes
        .turn(&mut s, |notes, t| {
            notes.type_note(t, d.frame, "draft")?;
            notes.back_from_note(t, d.frame)
        })
        .unwrap();
    for (id, text) in [(ids[1], "source"), (ids[0], "draft")] {
        let d = open(&mut notes, &mut s, id);
        assert_eq!(s.reader().get(d.input).unwrap().text, text);
        notes
            .turn(&mut s, |notes, t| notes.back_from_note(t, d.frame))
            .unwrap();
    }
}

#[test]
fn handle_addressed_move_in_a_ten_thousand_duplicate_run() {
    let (mut s, p) = mount(false);
    apply(&mut s, p, (0..10_000).map(|i| insert(i, 3)).collect());
    let c = s.collection(p).unwrap();
    let first = c.order().select_logical(0).unwrap();
    let kept = c.order().select_logical(1).unwrap();
    s.turn(|t| t.set_local_count(p, kept, 71)).unwrap();
    apply(&mut s, p, vec![KeyedEdit::Delete(first)]);
    let c = s.collection(p).unwrap();
    let before = c.order().counters();
    apply(
        &mut s,
        p,
        vec![KeyedEdit::Move {
            id: kept,
            dest_after_removal: 8_000,
        }],
    );
    let c = s.collection(p).unwrap();
    assert!(c.order().counters().tree_steps - before.tree_steps < 128);
    assert_eq!(c.order().select_logical(8_000).unwrap(), kept);
    assert_eq!(c.row(kept).unwrap().local_count, 71);
}

#[test]
fn replacing_duplicate_keys_deletes_every_occurrence() {
    use exact_core::keyed::text::{mount, reconcile, Row};
    use exact_core::CoreSession;
    let row = |key: &str| Row {
        key: key.into(),
        text: Some(key.to_string()),
        test_id: None,
    };
    let text: fn(&String) -> &str = String::as_str;
    let mut session = CoreSession::new(23);
    session.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let space = exact_core::layout_seam::Constraints::new(64000, 64000);
    let parent = session
        .turn(|t| mount(t, space, vec![row("a"), row("b"), row("a")], text))
        .unwrap();
    let count = |s: &CoreSession| s.collection(parent).unwrap().iter().count();
    assert_eq!(count(&session), 3);
    session
        .turn(|t| reconcile(t, parent, vec![row("a")], text))
        .unwrap();
    assert_eq!(count(&session), 1);
    session
        .turn(|t| reconcile(t, parent, vec![], text))
        .unwrap();
    assert_eq!(count(&session), 0);
}

/// Replacing a collection's rows reads each held row through the counted accessor and
/// charges each key it compares where it compares it. Rows that repeat the held keys in
/// their order are read once each, three key comparisons a row. Where the last key alone
/// differs, the pass that found the order broken is counted up to its mismatch, and the
/// matching by key after it is counted as well: a pass past the counters reads the same
/// rows and shows half the reads.
#[cfg(debug_assertions)]
#[test]
fn a_replacement_counts_the_rows_it_reads_before_its_order_breaks() {
    use exact_core::keyed::text::{mount, reconcile, Row};
    use exact_core::CoreSession;
    let row = |key: String, text: &str| Row {
        key,
        text: Some(text.to_string()),
        test_id: None,
    };
    let text: fn(&String) -> &str = String::as_str;
    for n in [10u64, 1_000] {
        let rows = |last: &str, text: &str| {
            let mut rows: Vec<_> = (0..n).map(|i| row(format!("k{i}"), "held")).collect();
            *rows.last_mut().unwrap() = row(last.into(), text);
            rows
        };
        let held = format!("k{}", n - 1);
        let mut s = CoreSession::new(23);
        s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
        let space = exact_core::layout_seam::Constraints::new(64000, 64000);
        let parent = s.turn(|t| mount(t, space, rows(&held, "held"), text));
        let parent = parent.unwrap();
        let counted = |s: &CoreSession| {
            let c = s.collection(parent).unwrap();
            (c.row_reads(), s.table_work().read().keys_compared)
        };
        let mut work = |rows: Vec<Row<String>>| {
            let (reads, keys) = counted(&s);
            s.turn(|t| reconcile(t, parent, rows, text)).unwrap();
            let (reads_after, keys_after) = counted(&s);
            (reads_after - reads, keys_after - keys)
        };
        // The same keys in the same order, the last row's text changed: one pass.
        let (reads, keys) = work(rows(&held, "changed"));
        assert_eq!(keys, 3 * n, "{n} rows repeated");
        let repeated = reads;
        // The last key changed: the pass reads every row to its mismatch, then each is
        // matched by key, the current rows' keys read once and the wanted rows' twice.
        let (reads, keys) = work(rows("other", "changed"));
        assert_eq!(keys, 3 * (n - 1) + 2 + 3 * n, "{n} rows, last key changed");
        assert!(
            reads >= repeated + n,
            "{reads} reads after {repeated} repeated"
        );
        println!("{n} rows: repeated {repeated} reads and {} keys; last key changed {reads} reads and {keys} keys", 3 * n);
    }
}

#[test]
fn whole_replacement_forgets_unacknowledged_moves() {
    use exact_core::splices::*;
    let parent = SlotId::initial(30);
    let base = |head| SceneBase {
        acknowledged: 1,
        frozen: Some(2),
        head,
    };
    let apply = |p: &PendingSplices, head, edits: &[SpliceEdit]| {
        coalesce_splices(
            p,
            TurnSplices {
                base: base(head),
                parent,
                anchors: &[],
                edits,
                head: head + 1,
            },
        )
    };
    let replace = |index, remove, slots: &[u32]| SpliceEdit::Replace {
        index,
        remove,
        insert: slots.iter().copied().map(SlotId::initial).collect(),
    };
    let swap = || SpliceEdit::Move {
        index: 0,
        count: 1,
        dest_after_removal: 1,
    };
    let empty = PendingSplices::new(base(2), parent, ChildOrder::default());
    let start = apply(&empty, 2, &[replace(0, 0, &[1, 2])]).unwrap();
    let input = PendingSplices::new(base(3), parent, start.order().clone());
    let staged = apply(&input, 3, &[swap(), replace(2, 0, &[3])]).unwrap();
    assert!(matches!(
        apply(&staged, 4, &[replace(0, 4, &[])]),
        Err(CoreFault::StaleBase)
    ));
    let replaced = apply(&staged, 4, &[replace(0, 3, &[4, 5])]).unwrap();
    let after = apply(&replaced, 5, &[swap()]).unwrap();
    assert_eq!(
        after.records(),
        [D2Splice {
            parent,
            index: 0,
            remove_count: 2,
            inserted_slice: vec![SlotId::initial(5), SlotId::initial(4)]
        }]
    );
    assert_eq!(after.encoded_len(), 37);
}

#[cfg(debug_assertions)]
#[test]
fn exchanging_a_row_compares_the_nodes_without_replaying_the_order() {
    let (mut s, parent) = mount(false);
    apply(&mut s, parent, vec![insert(0, 1), insert(1, 2)]);
    settle(&mut s);
    let removed = s.collection(parent).unwrap().iter().next().unwrap();
    let base = s.scene_base();
    let before = s.table_work().read().orders_recomposed;
    apply(
        &mut s,
        parent,
        vec![KeyedEdit::Delete(removed), insert(1, 3)],
    );
    assert_ne!(s.scene_base().head, base.head);
    assert_eq!(s.table_work().read().orders_recomposed, before);
}

#[test]
fn adjacent_insertions_find_their_following_sibling_once() {
    let (mut s, p) = mount(false);
    apply(&mut s, p, (0..40).map(|i| insert(i, i)).collect());
    settle(&mut s);
    let held = s.reader();
    let ids: Vec<_> = s.collection(p).unwrap().iter().collect();
    #[cfg(debug_assertions)]
    let before = s.order_counters(p).tree_steps;
    apply(&mut s, p, (0..12).map(|i| insert(2 + i, 40 + i)).collect());
    // Two levels in each order, plus the three walks to find the anchor.
    #[cfg(debug_assertions)]
    assert_eq!(s.order_counters(p).tree_steps - before, 12 * 4 + 6);
    let order = s.reader().child_order(p);
    assert_eq!(order.len(), 52);
    for (i, id) in s.collection(p).unwrap().iter().enumerate() {
        assert_eq!(order.get(i as u32), Some(id));
        if (2..14).contains(&i) {
            assert!(held.get(id).is_none());
        } else {
            assert_eq!(id, ids[if i < 2 { i } else { i - 12 }]);
        }
    }
}
