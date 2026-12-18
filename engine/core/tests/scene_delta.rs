#[path = "keyed/support.rs"]
mod common;
use common::*;
use exact_core::{
    keyed::KeyedEdit,
    splices::{
        coalesce_splices, ChildOrder, D2Splice, PendingSplices, SceneBase, SpliceEdit, TurnSplices,
    },
    CoreFault, SlotId,
};
fn id(i: u32) -> SlotId {
    SlotId {
        slot: i,
        generation: 3,
    }
}
fn apply_d2(order: &mut Vec<SlotId>, p: SlotId, records: impl IntoIterator<Item = D2Splice>) {
    for r in records {
        assert_eq!(r.parent, p);
        let i = r.index as usize;
        order.splice(i..i + r.remove_count as usize, r.inserted_slice);
    }
}
fn wire(r: &D2Splice) -> Vec<u8> {
    let mut b = vec![9];
    for word in [
        r.parent.slot,
        r.parent.generation,
        r.index,
        r.remove_count,
        r.inserted_slice.len() as u32,
    ] {
        b.extend(word.to_le_bytes());
    }
    for h in &r.inserted_slice {
        b.extend(h.slot.to_le_bytes());
        b.extend(h.generation.to_le_bytes());
    }
    b
}
#[test]
fn two_splices_move_before_ack() {
    let (mut s, p) = mount(false);
    apply(&mut s, p, (0..9).map(|i| insert(i, i)).collect());
    let base_reader = s.reader();
    let prefix = s.take_revision().unwrap();
    let frozen = prefix.delta.encode().unwrap();
    let mut projected = Vec::new();
    apply_d2(&mut projected, p, prefix.delta.child_splices());
    let mut oracle = projected.clone();
    apply(&mut s, p, vec![insert(2, 20), insert(3, 21)]);
    let inserted: Vec<_> = s.collection(p).unwrap().iter().skip(2).take(2).collect();
    oracle.splice(2..2, inserted);
    let removal = oracle.remove(7);
    apply(&mut s, p, vec![KeyedEdit::Delete(removal), insert(7, 22)]);
    let replaced = s.collection(p).unwrap().order().select_logical(7).unwrap();
    oracle.insert(7, replaced);
    let moved = oracle.remove(3);
    oracle.insert(8, moved);
    apply(
        &mut s,
        p,
        vec![KeyedEdit::Move {
            id: moved,
            dest_after_removal: 8,
        }],
    );
    assert!(s.take_revision().is_none());
    assert_eq!(prefix.delta.encode().unwrap(), frozen);
    s.acknowledge(prefix.epoch).unwrap();
    let suffix = s.take_revision().unwrap();
    assert_eq!(suffix.base, prefix.epoch);
    // Independent diff: the two fresh handles at 2/3 straddle a base deletion
    // after the second insertion and the move through the replaced range.
    let expected = vec![
        D2Splice {
            parent: p,
            index: 2,
            remove_count: 0,
            inserted_slice: vec![oracle[2]],
        },
        D2Splice {
            parent: p,
            index: 6,
            remove_count: 1,
            inserted_slice: vec![replaced],
        },
        D2Splice {
            parent: p,
            index: 8,
            remove_count: 0,
            inserted_slice: vec![moved],
        },
    ];
    let suffix_records: Vec<_> = suffix.delta.child_splices().collect();
    assert_eq!(expected, suffix_records);
    let mut image = std::collections::BTreeMap::new();
    for i in 0..base_reader.len() {
        let node = base_reader.node_at(i).unwrap();
        image.insert(
            node.id,
            (node.text.try_string().unwrap(), node.layout.unwrap()),
        );
    }
    let old = image.clone();
    let template = image[&projected[0]].1;
    image.remove(&removal);
    for (id, key) in [(oracle[2], 20), (moved, 21), (replaced, 22)] {
        image.insert(id, (format!("Note {key}"), template));
    }
    image.get_mut(&p).unwrap().1.rect.height = oracle.len() as i32 * template.rect.height;
    for (index, id) in oracle.iter().enumerate() {
        image.get_mut(id).unwrap().1.rect.y = index as i32 * template.rect.height;
    }
    let mut expected_bytes = Vec::new();
    let keys: std::collections::BTreeSet<_> = old.keys().chain(image.keys()).collect();
    for id in keys {
        if image.get(id) == old.get(id) {
            continue;
        }
        let tag = if !image.contains_key(id) {
            8
        } else if old.contains_key(id) {
            5
        } else {
            7
        };
        expected_bytes.push(tag);
        expected_bytes.extend(id.slot.to_le_bytes());
        expected_bytes.extend(id.generation.to_le_bytes());
        if let Some((text, layout)) = image.get(id) {
            expected_bytes.extend((text.len() as u32).to_le_bytes());
            expected_bytes.extend(text.as_bytes());
            let parent = layout.parent.unwrap_or(SlotId {
                slot: u32::MAX,
                generation: 0,
            });
            expected_bytes.extend(parent.slot.to_le_bytes());
            expected_bytes.extend(parent.generation.to_le_bytes());
            for v in [
                layout.rect.x,
                layout.rect.y,
                layout.rect.width,
                layout.rect.height,
                layout.baseline,
                layout.font_size,
            ] {
                expected_bytes.extend(v.to_le_bytes());
            }
            expected_bytes.extend(layout.color.to_le_bytes());
            expected_bytes.extend([layout.direction as u8, layout.display as u8]);
            #[cfg(exact_typography)]
            expected_bytes.extend(layout.first_line().to_le_bytes());
        }
    }
    expected_bytes.extend(expected.iter().flat_map(wire));
    assert_eq!(suffix.delta.encode().unwrap(), expected_bytes);
    apply_d2(&mut projected, p, suffix_records);
    assert_eq!(projected, oracle);
    let head = s.reader().child_order(p);
    assert_eq!(
        (0..head.len())
            .map(|i| head.get(i).unwrap())
            .collect::<Vec<_>>(),
        oracle
    );
}
#[test]
fn overlapping_deletes_required_anchors_and_stale_heads() {
    let base = SceneBase {
        acknowledged: 1,
        frozen: None,
        head: 2,
    };
    let p = id(90);
    let empty = PendingSplices::new(base, p, ChildOrder::default());
    let fresh = coalesce_splices(
        &empty,
        TurnSplices {
            base,
            parent: p,
            anchors: &[],
            edits: &[SpliceEdit::Replace {
                index: 0,
                remove: 0,
                insert: (0..10).map(id).collect(),
            }],
            head: 3,
        },
    )
    .unwrap();
    let base = SceneBase {
        head: 3,
        frozen: Some(3),
        ..base
    };
    let before = PendingSplices::new(base, p, fresh.order().clone());
    let edits = [
        SpliceEdit::Replace {
            index: 2,
            remove: 3,
            insert: vec![],
        },
        SpliceEdit::Replace {
            index: 1,
            remove: 3,
            insert: vec![],
        },
    ];
    let turn = || TurnSplices {
        base,
        parent: p,
        anchors: &[(
            2,
            SlotId {
                slot: 2,
                generation: 3,
            },
        )],
        edits: &edits,
        head: 4,
    };
    let after = coalesce_splices(&before, turn()).unwrap();
    assert_eq!(
        after.records(),
        [D2Splice {
            parent: p,
            index: 1,
            remove_count: 6,
            inserted_slice: vec![]
        }]
    );
    for bad in [
        TurnSplices {
            parent: id(91),
            ..turn()
        },
        TurnSplices {
            base: SceneBase { head: 8, ..base },
            ..turn()
        },
        TurnSplices {
            base: SceneBase {
                acknowledged: 0,
                ..base
            },
            ..turn()
        },
        TurnSplices {
            anchors: &[(
                2,
                SlotId {
                    slot: 2,
                    generation: 2,
                },
            )],
            ..turn()
        },
    ] {
        assert!(matches!(
            coalesce_splices(&before, bad),
            Err(CoreFault::StaleBase)
        ));
    }
    assert_eq!(before.order().len(), 10);
    assert!(before.records().is_empty());
}
#[test]
fn unsent_cancellation_and_quarantine() {
    let (mut s, p) = mount(false);
    settle(&mut s);
    apply(&mut s, p, vec![insert(0, 1)]);
    let h = s.collection(p).unwrap().order().select_logical(0).unwrap();
    apply(&mut s, p, vec![KeyedEdit::Delete(h)]);
    assert!(s.take_revision().is_none());
    apply(&mut s, p, vec![insert(0, 2)]);
    let h = s.collection(p).unwrap().order().select_logical(0).unwrap();
    let sent = s.take_revision().unwrap();
    apply(&mut s, p, vec![KeyedEdit::Delete(h), insert(0, 3)]);
    let new = s.collection(p).unwrap().order().select_logical(0).unwrap();
    assert_ne!(new.slot, h.slot);
    s.acknowledge(sent.epoch).unwrap();
    let suffix = s.take_revision().unwrap();
    assert_eq!(
        suffix.delta.child_splices().collect::<Vec<_>>(),
        [D2Splice {
            parent: p,
            index: 0,
            remove_count: 1,
            inserted_slice: vec![new]
        }]
    );
    s.acknowledge(suffix.epoch).unwrap();
    apply(&mut s, p, vec![insert(1, 4)]);
    let reused = s.collection(p).unwrap().order().select_logical(1).unwrap();
    assert_eq!(reused.slot, h.slot);
    assert_ne!(reused.generation, h.generation);
}
#[cfg(debug_assertions)]
#[test]
fn empty_and_blocked_take_full_tree_walk() {
    use std::time::Instant;

    fn quiet(
        s: &mut exact_core::CoreSession,
        take: impl FnOnce(&mut exact_core::CoreSession) -> bool,
    ) -> bool {
        let before = s.counters();
        take(s) && s.counters() == before
    }
    fn full_walk(s: &mut exact_core::CoreSession) -> bool {
        let reader = s.reader();
        for i in 0..reader.len() {
            std::hint::black_box(reader.node_at(i));
        }
        s.take_revision().is_none()
    }

    for n in [1_000, 10_000] {
        let (mut s, p) = mount(false);
        apply(&mut s, p, (0..n).map(|i| insert(i, i)).collect());
        let flight = s.take_revision().unwrap();
        apply(&mut s, p, vec![insert(n, n)]);
        let start = Instant::now();
        assert!(
            quiet(&mut s, |s| s.take_revision().is_none()),
            "blocked take at {n}"
        );
        println!(
            "{n} rows, blocked take: 0 counted work, {:?}",
            start.elapsed()
        );
        assert!(!quiet(&mut s, full_walk), "blocked-walk seed at {n}");
        s.acknowledge(flight.epoch).unwrap();
        let suffix = s.take_revision().unwrap();
        assert_eq!(suffix.delta.child_splices().next().unwrap().index, n);
        s.acknowledge(suffix.epoch).unwrap();
        let start = Instant::now();
        assert!(
            quiet(&mut s, |s| s.take_revision().is_none()),
            "empty take at {n}"
        );
        println!(
            "{n} rows, empty take: 0 counted work, {:?}",
            start.elapsed()
        );
        assert!(!quiet(&mut s, full_walk), "empty-walk seed at {n}");
    }
}

#[test]
fn returning_a_moved_base_span_elides_the_unsent_permutation() {
    let (mut s, p) = mount(false);
    apply(&mut s, p, (0..10).map(|i| insert(i, i)).collect());
    settle(&mut s);
    let id = s.collection(p).unwrap().order().select_logical(3).unwrap();
    for dest in [7, 3] {
        apply(
            &mut s,
            p,
            vec![KeyedEdit::Move {
                id,
                dest_after_removal: dest,
            }],
        );
    }
    assert!(s.take_revision().is_none());
}

#[test]
fn scene_base_and_source_base_are_independent() {
    let (mut s, p) = mount(false);
    apply(&mut s, p, vec![insert(0, 1)]);
    let before = s.scene_base();
    let candidate = receipt(&s, p, vec![insert(1, 2)]);
    let prefix = s.take_revision().unwrap();
    assert_eq!(
        s.turn(|t| t.apply_keyed_against(before, candidate.clone())),
        Err(exact_core::CoreVerdict::Refused(
            exact_core::RefusalCause::Fault(CoreFault::StaleBase)
        ))
    );
    let base = s.scene_base();
    s.limits().committed_effects = 0;
    let bytes = prefix.delta.encode().unwrap();
    assert!(s
        .turn(|t| {
            t.apply_keyed_against(base, candidate.clone())?;
            t.propose_effect(7)
        })
        .is_err());
    assert_eq!(s.collection(p).unwrap().base(), candidate.base);
    assert_eq!(s.reader().child_order(p).len(), 1);
    assert_eq!(prefix.delta.encode().unwrap(), bytes);
    s.acknowledge(prefix.epoch).unwrap();
    assert!(s.take_revision().is_none());
}

#[test]
fn mixed_static_and_repeated_siblings_share_the_published_parent() {
    use exact_core::{
        keyed::{RowBinding, RowSchema},
        layout_seam::{Constraints, LayoutKind::*},
        CoreSession,
    };
    let mut s = CoreSession::new(5);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let space = Constraints::new(64000, 64000);
    let (p, first, last) = s
        .turn(|t| {
            let p = t.layout_node("", None, Container, space, Default::default())?;
            let first = t.layout_node("prefix", Some(p), Text, space, Default::default())?;
            t.mount_collection(
                p,
                RowSchema {
                    desc: DESC,
                    key_field: 0,
                },
                RowBinding::text(1),
            )?;
            let last = t.layout_node("suffix", Some(p), Text, space, Default::default())?;
            Ok((p, first, last))
        })
        .unwrap();
    apply(&mut s, p, vec![insert(0, 0), insert(1, 1)]);
    let rows: Vec<_> = s.collection(p).unwrap().iter().collect();
    let mut oracle = Vec::new();
    let published = s.take_revision().unwrap();
    apply_d2(&mut oracle, p, published.delta.child_splices());
    assert_eq!(oracle, [first, rows[0], rows[1], last]);
    s.acknowledge(published.epoch).unwrap();
    s.turn(|t| t.remove(p)).unwrap();
    assert!(s.collection(p).is_none());
    let suffix = s.take_revision().unwrap();
    apply_d2(&mut oracle, p, suffix.delta.child_splices());
    assert!(oracle.is_empty());
    let promoted: Vec<_> = suffix
        .delta
        .records()
        .filter_map(|(_, sp)| sp.and_then(|v| v.inserted))
        .collect();
    assert_eq!(promoted, [first, last, rows[0], rows[1]]);
    #[cfg(debug_assertions)]
    assert_eq!(
        suffix.delta.encode().unwrap().len() as u64
            + published.delta.encode().unwrap().len() as u64,
        s.counters().published_bytes
    );
}

#[test]
fn a_property_update_carries_each_field_in_mask_order_and_a_refusal_keeps_its_bytes() {
    use exact_core::{scene_delta::StringProperty::*, CoreSession};
    let mut session = CoreSession::new(1);
    session.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let node = session.turn(|turn| turn.create_text("x")).unwrap();
    let cold = session.take_revision().unwrap();
    session.acknowledge(cold.epoch).unwrap();
    let strings = [
        (TestId, "test"),
        (SemanticTag, "header"),
        (NavigationKey, "11"),
        (NavigationBack, "go"),
        (Label, "label"),
        (Value, "value"),
        (RoleTokens, "heading"),
        (NavigationBar, "transparent"),
        (NavigationScroll, "body"),
        (Id, "element"),
    ];
    session
        .turn(|t| {
            for (key, value) in strings.into_iter().rev() {
                t.set_string_property(node, key, value)?;
            }
            t.set_heading_level(node, 3)?;
            t.set_role(node, Some(5))
        })
        .unwrap();
    let before = session.reader();
    assert!(session
        .turn(|t| {
            t.clear_string_property(node, NavigationScroll)?;
            t.set_text(
                SlotId {
                    generation: node.generation + 1,
                    ..node
                },
                "stale",
            )
        })
        .is_err());
    assert_eq!(session.reader().get(node), before.get(node));
    let update = session.take_revision().unwrap();
    let received = update.delta.encode().unwrap();
    let mut expected = vec![0x82];
    for n in [node.slot, node.generation, 1] {
        expected.extend(n.to_le_bytes());
    }
    expected.push(b'x');
    expected.extend(0xfffu16.to_le_bytes());
    expected.extend(5u32.to_le_bytes());
    expected.extend(3u32.to_le_bytes());
    for (_, value) in strings {
        expected.extend((value.len() as u32).to_le_bytes());
        expected.extend(value.as_bytes());
    }
    assert_eq!(received, expected);
    let mask_offset = 14;
    let mut seed = received;
    seed[mask_offset + 1] &= !(1 << 2);
    assert_ne!(
        seed, expected,
        "omitting the scroll selector must change the wire"
    );
    session.acknowledge(update.epoch).unwrap();
    session
        .turn(|t| {
            for (key, _) in strings {
                t.clear_string_property(node, key)?;
            }
            t.set_role(node, None)?;
            t.clear_heading_level(node)
        })
        .unwrap();
    let cleared = session.take_revision().unwrap().delta.encode().unwrap();
    expected.truncate(mask_offset);
    expected[0] = 2;
    assert_eq!(cleared, expected);
}

#[test]
fn a_stale_identifier_write_leaves_the_name_index() {
    use exact_core::scene_delta::{Field, Operand, StringProperty::TestId};
    use exact_core::{scene_names::Names, CoreSession};
    let mut session = CoreSession::new(1);
    session.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let node = session.turn(|turn| turn.create_text("x")).unwrap();
    let mut names = Names::default();
    names.show(node, true).unwrap();
    let field = Field::String(TestId);
    session
        .turn(|t| field.publish(t, &mut names, node, Some(Operand::Text("live")), &[]))
        .unwrap();
    assert_eq!(names.find("live"), Some(node));
    let stale = SlotId {
        generation: node.generation + 1,
        ..node
    };
    let refused =
        session.turn(|t| field.publish(t, &mut names, stale, Some(Operand::Text("stale")), &[]));
    assert!(refused.is_err());
    assert_eq!(names.find("live"), Some(node));
    assert_eq!(names.find("stale"), None);
    assert_eq!(names.rename(stale, None), Err(CoreFault::StaleBase));
    assert_eq!(names.show(stale, false), Err(CoreFault::StaleBase));
    assert_eq!(names.find("live"), Some(node));
}

#[test]
fn a_refused_style_choice_preserves_the_snapshot_and_the_retry_delta() {
    let mut session = exact_core::CoreSession::new(1);
    let node = session.turn(|t| t.create_text("x")).unwrap();
    let cold = session.take_revision().unwrap();
    session.acknowledge(cold.epoch).unwrap();
    let held = session.reader();
    let bad = SlotId {
        generation: node.generation + 1,
        ..node
    };
    for (other, refused) in [(bad, true), (node, false)] {
        let result = session.turn(|t| {
            t.set_style_choice(node, 11, 4)?;
            t.set_style_choice(other, 7, 1)
        });
        assert_eq!(result.is_err(), refused);
        let read = session.reader().get(node).unwrap().properties;
        assert_eq!(read.style_choice(11), (!refused).then_some(4));
        assert_eq!(read.style_choice(7), (!refused).then_some(1));
        assert_eq!(held.get(node).unwrap().properties.style_choice(11), None);
        if refused {
            assert!(session.take_revision().is_none());
        }
    }
    let revision = session.take_revision().unwrap();
    let actual = revision.delta.encode().unwrap();
    let mut expected = vec![0x82];
    for v in [node.slot, node.generation, 1] {
        expected.extend(v.to_le_bytes());
    }
    expected.push(b'x');
    // Bit 15 of the mask: a byte follows naming the choices (1) as what comes next.
    expected.extend(0x8000u16.to_le_bytes());
    expected.push(1);
    expected.extend(2u32.to_le_bytes());
    for (k, v) in [(7u16, 1u32), (11, 4)] {
        expected.extend(k.to_le_bytes());
        expected.extend(v.to_le_bytes());
    }
    assert_eq!(actual, expected);
    session.acknowledge(revision.epoch).unwrap();
    session.turn(|t| t.set_style_choice(node, 7, 1)).unwrap();
    assert!(session.take_revision().is_none());
}

#[cfg(debug_assertions)]
#[test]
fn an_acknowledgement_reclaims_no_projection_rows_or_pages() {
    fn reading(n: u64) -> (u64, u64) {
        let mut s = exact_core::CoreSession::new(1);
        let ids = s
            .turn(|t| {
                (0..n)
                    .map(|_| t.create_text("old"))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap();
        let first = s.take_revision().unwrap().epoch;
        s.acknowledge(first).unwrap();
        let before = s.table_work().read().commit_reclaims;
        s.turn(|t| ids.into_iter().try_for_each(|id| t.remove(id)))
            .unwrap();
        let released = s.table_work().read().commit_reclaims - before;
        let removal = s.take_revision().unwrap().epoch;
        let before = s.table_work().read().acknowledgement_visits;
        s.acknowledge(removal).unwrap();
        (
            released,
            s.table_work().read().acknowledgement_visits - before,
        )
    }
    // The projection adds a level only when a slot exceeds the root's span.
    for (n, pages) in [
        (1, 1),
        (16, 1),
        (17, 3),
        (256, 17),
        (257, 20),
        (1024, 69),
        (4097, 277),
    ] {
        assert_eq!(reading(n), (n + pages, 0), "{n} removals");
    }
}

#[cfg(debug_assertions)]
#[test]
fn reads_follow_the_pending_update_on_reedit_and_removal() {
    use exact_core::{
        layout_seam::{Constraints, LayoutKind},
        CoreSession,
    };
    let mut s = CoreSession::new(1);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let (child, root) = s
        .turn(|t| {
            let p = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(6400, 6400),
                Default::default(),
            )?;
            let c = t.layout_node(
                "aa",
                Some(p),
                LayoutKind::Text,
                Constraints::default(),
                Default::default(),
            )?;
            Ok((c, t.create_text("aa")?))
        })
        .unwrap();
    let epoch = s.take_revision().unwrap().epoch;
    s.acknowledge(epoch).unwrap();
    s.turn(|t| {
        t.set_text(child, "ab")?;
        t.set_text(root, "ab")
    })
    .unwrap();
    let before = s.counters();
    s.turn(|t| t.set_text(child, "ac")).unwrap();
    let middle = s.counters();
    s.turn(|t| t.remove(root)).unwrap();
    let after = s.counters();
    let reads = |a: exact_core::scene_delta::CoreCounters,
                 b: exact_core::scene_delta::CoreCounters| {
        (
            b.reader_row_reads - a.reader_row_reads,
            b.delta_row_reads - a.delta_row_reads,
        )
    };
    assert_eq!(reads(before, middle), (3, 1));
    assert_eq!(reads(middle, after), (2, 2));
}

#[cfg(debug_assertions)]
#[test]
fn the_first_reader_installation_reclaims_no_pages() {
    use exact_core::layout_seam::{Constraints, LayoutKind};
    let mut session = exact_core::CoreSession::new(1);
    session.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    session
        .turn(|turn| {
            let parent = turn.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(6400, 6400),
                Default::default(),
            )?;
            for text in ["a", "b", "c"] {
                turn.layout_node(
                    text,
                    Some(parent),
                    LayoutKind::Text,
                    Constraints::default(),
                    Default::default(),
                )?;
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(
        session.table_work().read().commit_reclaims,
        0,
        "installing over an empty reader"
    );
}

/// A revision in flight gives a typed reader of its records the border it froze, which its
/// bytes encode, after a later turn clears that border in the session.
#[test]
fn a_revision_in_flight_keeps_its_border_for_a_typed_reader() {
    use exact_core::{
        layout_seam::{Constraints, LayoutKind},
        scene_delta::NodeEdit,
        style_ir::{StyleOperand, StylePropId, StyleValue},
    };
    let mut s = exact_core::CoreSession::new(22);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let space = Constraints::new(64000, 64000);
    let set = |s: &mut exact_core::CoreSession, id, property, value| {
        let value = Some(StyleOperand::Value(value));
        s.turn(|t| t.set_style_value(id, property, value)).unwrap()
    };
    let boxed = s
        .turn(|t| t.layout_node("b", None, LayoutKind::Container, space, Default::default()))
        .unwrap();
    let one = StyleValue::Factor(1f32.to_bits());
    set(
        &mut s,
        boxed,
        StylePropId::COLOR,
        StyleValue::Color(0x336699ff),
    );
    set(
        &mut s,
        boxed,
        StylePropId::BORDER_STYLE_LEFT,
        StyleValue::Keyword(2),
    );
    set(&mut s, boxed, StylePropId::BORDER_WIDTH_LEFT, one);
    let revision = s.take_revision().unwrap();
    let zero = StyleValue::Factor(0f32.to_bits());
    set(&mut s, boxed, StylePropId::BORDER_WIDTH_LEFT, zero);
    assert_eq!(s.reader_extended(boxed), None, "the session cleared it");
    let (edit, _) = revision.delta.records().next().unwrap();
    assert!(matches!(edit, NodeEdit::Created(n) if n.id == boxed));
    let frozen = revision
        .delta
        .record_extended(boxed)
        .map(|e| e.border.widths[3]);
    assert_eq!(frozen, Some(1f32.to_bits()));
}

#[test]
fn shown_texts_treats_field_controls_as_leaves_and_skips_child_options() {
    use exact_core::{
        layout_seam::{Constraints, LayoutKind},
        scene_delta::{StringProperty, TextQuery},
    };
    let mut session = exact_core::CoreSession::new(1);
    session.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let (root, heading, select, empty_select, unset_select, footer) = session
        .turn(|turn| {
            let root = turn.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(6400, 6400),
                Default::default(),
            )?;
            let heading = turn.layout_node(
                "Country",
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                Default::default(),
            )?;
            let select = turn.layout_node(
                "",
                Some(root),
                LayoutKind::Select,
                Constraints::default(),
                Default::default(),
            )?;
            turn.set_string_property(select, StringProperty::Value, "CA")?;
            for label in ["Canada", "France"] {
                turn.layout_node(
                    label,
                    Some(select),
                    LayoutKind::Text,
                    Constraints::default(),
                    Default::default(),
                )?;
            }
            let nested_group = turn.layout_node(
                "",
                Some(select),
                LayoutKind::Container,
                Constraints::default(),
                Default::default(),
            )?;
            turn.layout_node(
                "Nested Option",
                Some(nested_group),
                LayoutKind::Text,
                Constraints::default(),
                Default::default(),
            )?;
            let empty_select = turn.layout_node(
                "",
                Some(root),
                LayoutKind::Select,
                Constraints::default(),
                Default::default(),
            )?;
            turn.set_string_property(empty_select, StringProperty::Value, "")?;
            turn.layout_node(
                "Unselected",
                Some(empty_select),
                LayoutKind::Text,
                Constraints::default(),
                Default::default(),
            )?;
            let unset_select = turn.layout_node(
                "",
                Some(root),
                LayoutKind::Select,
                Constraints::default(),
                Default::default(),
            )?;
            turn.layout_node(
                "Hidden option",
                Some(unset_select),
                LayoutKind::Text,
                Constraints::default(),
                Default::default(),
            )?;
            let footer = turn.layout_node(
                "Done",
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                Default::default(),
            )?;
            Ok((root, heading, select, empty_select, unset_select, footer))
        })
        .unwrap();
    let reader = session.reader();
    let role = |id| {
        if id == select || id == empty_select || id == unset_select {
            Some(TextQuery::Field { mask: None })
        } else if id == root {
            None
        } else {
            Some(TextQuery::Text)
        }
    };
    assert_eq!(reader.shown_texts(Some(select), role).unwrap(), vec!["CA"]);
    assert_eq!(
        reader.shown_texts(Some(empty_select), role).unwrap(),
        vec![""]
    );
    assert_eq!(
        reader.shown_texts(Some(unset_select), role).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        reader.shown_texts(Some(root), role).unwrap(),
        vec!["Country", "CA", "", "Done"]
    );
    assert_eq!(
        reader.shown_texts(Some(heading), role).unwrap(),
        vec!["Country"]
    );
    assert_eq!(
        reader.shown_texts(Some(footer), role).unwrap(),
        vec!["Done"]
    );
}

#[test]
fn directed_bitmap_child_orders_published_rows_and_idle_release_preserve_scene_equivalence() {
    use exact_core::layout_seam::{Constraints, LayoutKind};
    use exact_core::scene_names::PublishedRows;
    use exact_core::SlotId;

    let mut session = exact_core::CoreSession::new(1);
    session.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let (root, single, pair, wide, first_leaf, all_nodes) = session
        .turn(|turn| {
            let mut all = Vec::new();
            let root = turn.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(6400, 6400),
                Default::default(),
            )?;
            all.push(root);
            let single = turn.layout_node(
                "",
                Some(root),
                LayoutKind::Container,
                Constraints::default(),
                Default::default(),
            )?;
            all.push(single);
            let first_leaf = turn.layout_node(
                "one",
                Some(single),
                LayoutKind::Text,
                Constraints::default(),
                Default::default(),
            )?;
            all.push(first_leaf);
            let pair = turn.layout_node(
                "",
                Some(root),
                LayoutKind::Container,
                Constraints::default(),
                Default::default(),
            )?;
            all.push(pair);
            for t in ["p0", "p1"] {
                all.push(turn.layout_node(
                    t,
                    Some(pair),
                    LayoutKind::Text,
                    Constraints::default(),
                    Default::default(),
                )?);
            }
            let wide = turn.layout_node(
                "",
                Some(root),
                LayoutKind::Container,
                Constraints::default(),
                Default::default(),
            )?;
            all.push(wide);
            for t in ["w0", "w1", "w2", "w3"] {
                all.push(turn.layout_node(
                    t,
                    Some(wide),
                    LayoutKind::Text,
                    Constraints::default(),
                    Default::default(),
                )?);
            }
            Ok((root, single, pair, wide, first_leaf, all))
        })
        .unwrap();

    let rev = session.take_revision().unwrap();
    session.release_records();
    session.acknowledge(rev.epoch).unwrap();

    let reader = session.reader();
    assert_eq!(reader.child_order(single).len(), 1);
    assert_eq!(reader.child_order(single).get(0), Some(first_leaf));
    assert_eq!(reader.child_order(pair).len(), 2);
    assert_eq!(reader.child_order(wide).len(), 4);
    assert_eq!(reader.len(), 11);

    let mut rows = PublishedRows::default();
    let reused = SlotId {
        slot: 3,
        generation: 2,
    };
    rows.insert(root, 0);
    rows.insert(first_leaf, 1);
    rows.insert(reused, 2);
    assert_eq!(rows.index(root), Some(0));
    assert_eq!(rows.index(first_leaf), Some(1));
    assert_eq!(rows.index(reused), Some(2));
    assert!(rows.place(first_leaf, 5));
    assert!(!rows.place(first_leaf, 5));
    assert_eq!(rows.index(first_leaf), Some(5));
    let snapshot = rows.clone();
    rows.remove(first_leaf);
    rows.remove(reused);
    assert_eq!(rows.index(first_leaf), None);
    assert_eq!(rows.index(reused), None);
    assert_eq!(snapshot.index(first_leaf), Some(5));
    assert_eq!(snapshot.index(reused), Some(2));
    assert_eq!(
        snapshot.image(),
        vec![
            (u64::from(root.slot), 0),
            (u64::from(first_leaf.slot), 5),
            (
                (u64::from(reused.generation) << 32) | u64::from(reused.slot),
                2
            ),
        ]
    );

    // Edit, teardown, and idle release after ack must leave a clean empty projection.
    session
        .turn(|turn| turn.set_text(first_leaf, "updated"))
        .unwrap();
    let rev2 = session.take_revision().unwrap();
    session.release_records();
    session.acknowledge(rev2.epoch).unwrap();
    assert_eq!(
        session
            .reader()
            .get(first_leaf)
            .unwrap()
            .text
            .try_string()
            .unwrap(),
        "updated"
    );

    session
        .turn(|turn| {
            for &id in all_nodes.iter().rev() {
                turn.remove(id)?;
            }
            Ok(())
        })
        .unwrap();
    let rev3 = session.take_revision().unwrap();
    session.release_records();
    session.acknowledge(rev3.epoch).unwrap();
    assert!(session.reader().is_empty());
}
