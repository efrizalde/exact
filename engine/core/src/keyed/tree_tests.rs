use super::*;

#[test]
fn row_storage_reserves_the_declared_fields_together() {
    let node = Node {
        row: Row {
            key: String::from("a"),
            text: Some(String::from("body")),
            test_id: None,
        },
        declaration: 17,
        kind: LayoutKind::Text,
        fields: Vec::new(),
        children: Vec::new(),
    };
    let fields = take_fields(&mut node.clone(), String::as_str);
    assert_eq!(fields.capacity(), 7);
    let mut session = CoreSession::new(1);
    session.set_layout_driver(Some(Box::new(
        crate::layout_seam::tests::MockDriver::default(),
    )));
    let parent = session
        .turn(|turn| {
            let p = turn.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::default(),
                StyleSite::default(),
            )?;
            attach(turn, p)?;
            turn.replace_keyed(p, vec![fields.clone()])?;
            Ok(p)
        })
        .unwrap();
    let rows = session.collection(parent).unwrap();
    let row = rows.row(rows.iter().next().unwrap()).unwrap();
    assert_eq!(matches_row(row, &node, String::as_str), Some(true));
    assert_eq!(row.key(0), fields.first());
    assert!(matches!(&row.fields, RowFields::Declared(d) if d.expanded.get().is_none()));
    assert_eq!(row.fields(), fields);
}

#[test]
fn an_unnamed_row_only_needs_a_clear_after_a_name() {
    use crate::scene_delta::{PropertyWrite, StringProperty::TestId};
    let mut session = CoreSession::new(1);
    session.set_layout_driver(Some(Box::new(
        crate::layout_seam::tests::MockDriver::default(),
    )));
    let fields = |key: &str, name: Option<&str>| {
        Row {
            key: key.into(),
            text: Some(String::from("Title")),
            test_id: name.map(String::from),
        }
        .fields(
            String::as_str,
            [Scalar::U32(1), Scalar::U32(LayoutKind::Text as u32)],
        )
    };
    let rows = |a, b| vec![fields("a", a), fields("b", b)];
    let parent = session
        .turn(|turn| {
            let p = turn.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::default(),
                StyleSite::default(),
            )?;
            attach(turn, p)?;
            turn.replace_keyed(p, rows(None, Some("named")))?;
            assert!(!turn.session.scratch.writes.iter().any(|w| matches!(
                w,
                crate::journal::Write::Property(_, PropertyWrite::String(TestId, None))
            )));
            Ok(p)
        })
        .unwrap();
    let ids = session
        .collection(parent)
        .unwrap()
        .iter()
        .collect::<Vec<_>>();
    let name = |core: &CoreSession, i: usize| {
        core.reader()
            .get(ids[i])
            .unwrap()
            .properties
            .owned(TestId)
            .unwrap()
    };
    assert_eq!(name(&session, 0), None);
    assert_eq!(name(&session, 1).as_deref(), Some("named"));
    session
        .turn(|turn| turn.replace_keyed(parent, rows(Some(""), None)))
        .unwrap();
    assert_eq!(name(&session, 0).as_deref(), Some(""));
    assert_eq!(name(&session, 1), None);
}

#[test]
fn borrowed_comparison_rejects_each_changed_child_scalar() {
    let node = Node {
        row: Row {
            key: String::from("a"),
            text: Some(String::from("message")),
            test_id: Some(String::from("row")),
        },
        kind: LayoutKind::Container,
        declaration: 5,
        fields: Vec::new(),
        children: Vec::new(),
    };
    let fields = take_fields(&mut node.clone(), String::as_str);
    assert_eq!(
        matches_row(&KeyedRow::from_test_generic(&fields), &node, String::as_str),
        Some(true)
    );
    for i in 0..fields.len() {
        let mut changed = fields.clone();
        changed[i] = match &fields[i] {
            Scalar::Utf8(_) => Scalar::Utf8("different".into()),
            Scalar::U32(v) => Scalar::U32(v.wrapping_add(1)),
            Scalar::Bool(v) => Scalar::Bool(!v),
            _ => panic!("unexpected child field"),
        };
        assert_eq!(
            matches_row(
                &KeyedRow::from_test_generic(&changed),
                &node,
                String::as_str
            ),
            (i != 0).then_some(false),
            "field {i}"
        );
    }
    assert_eq!(
        matches_row(
            &KeyedRow::from_test_generic(&fields[..6]),
            &node,
            String::as_str
        ),
        None
    );

    let mut empty = node;
    empty.row.test_id = None;
    empty.row.text = None;
    let fields = take_fields(&mut empty.clone(), String::as_str);
    assert_eq!(
        matches_row(
            &KeyedRow::from_test_generic(&fields),
            &empty,
            String::as_str
        ),
        Some(true)
    );
    empty.row.text = Some(String::new());
    assert_eq!(
        matches_row(
            &KeyedRow::from_test_generic(&fields),
            &empty,
            String::as_str
        ),
        Some(false)
    );
    empty.row.text = None;
    empty.row.test_id = Some(String::new());
    assert_eq!(
        matches_row(
            &KeyedRow::from_test_generic(&fields),
            &empty,
            String::as_str
        ),
        Some(false)
    );
}

#[test]
fn a_declaration_stays_in_one_chunk_and_a_failed_lowering_leaves_no_fields() {
    let mut nodes = Declarations::default();
    let read = |width| {
        move |fields: &mut Vec<_>| {
            fields.extend((0..width).map(|i| (Field::HostStyle(i), u32::from(i))));
            Ok(LayoutKind::Container)
        }
    };
    assert!(nodes.chunks.is_empty());
    nodes.resolve(1, read(1), Ok).unwrap();
    assert_eq!(nodes.chunks[0].capacity(), 32);
    let failed = nodes.resolve(2, read(4097), |i| if i == 2 { Err(i) } else { Ok(i) });
    assert_eq!(failed.err(), Some(2));
    assert!(nodes.chunks[1].is_empty());
    let entry = nodes.resolve(2, read(4097), Ok).unwrap();
    assert_eq!(nodes.fields(entry).len(), 4097);
    assert_eq!(nodes.fields(entry)[4096].body, 4096);
    nodes.resolve(2, read(4097), Ok).unwrap();
    assert_eq!(nodes.chunks.len(), 2);
    assert_eq!(nodes.chunks.iter().map(Vec::len).sum::<usize>(), 4098);
}

#[test]
fn small_order_and_keyed_rows_promote_and_preserve_ranks_and_isolation() {
    use crate::order_tree::CountedOrderTree;

    let mut order = CountedOrderTree::default();
    let slots: Vec<SlotId> = (0..10).map(SlotId::initial).collect();
    for (i, &slot) in slots.iter().enumerate() {
        let weight = if i % 2 == 0 { 1 } else { 2 };
        order.insert_in_turn(i as u32, slot, weight).unwrap();
        assert_eq!(order.len(), (i + 1) as u32);
        let collected: Vec<SlotId> = order.iter().collect();
        assert_eq!(collected, &slots[..=i]);
        let mut rendered = 0u32;
        for (j, &s) in slots[..=i].iter().enumerate() {
            assert_eq!(order.rank_logical(s), Ok(j as u32));
            assert_eq!(order.select_logical(j as u32), Ok(s));
            assert_eq!(order.rank_rendered(s), Ok(rendered));
            let w = if j % 2 == 0 { 1 } else { 2 };
            assert_eq!(order.select_rendered(rendered), Ok((s, 0)));
            if w == 2 {
                assert_eq!(order.select_rendered(rendered + 1), Ok((s, 1)));
            }
            rendered += w;
        }
        assert_eq!(order.rendered_len(), rendered);
    }

    let snapshot = order.try_clone().unwrap();
    order.move_in_turn(slots[1], 5).unwrap();
    order.remove_in_turn(slots[0]).unwrap();
    assert_eq!(order.len(), 9);
    assert_eq!(snapshot.len(), 10);
    assert_eq!(snapshot.iter().collect::<Vec<_>>(), slots);

    let mut rows = KeyedRows::default();
    let mut keys = Vec::new();
    for i in 0..10u64 {
        let row = KeyedRow::from_test_generic(&[Scalar::U32(i as u32)]);
        rows.put(i * 17 + 1, row);
        keys.push(i * 17 + 1);
        for (j, &k) in keys.iter().enumerate() {
            assert_eq!(rows.get(k).unwrap().fields(), &[Scalar::U32(j as u32)]);
        }
    }
    let rows_copy = rows.clone();
    rows.remove(keys[3]);
    assert!(rows.get(keys[3]).is_none());
    assert!(rows_copy.get(keys[3]).is_some());
    assert_eq!(keys.iter().filter(|&&k| rows.get(k).is_some()).count(), 9);
    assert_eq!(
        keys.iter().filter(|&&k| rows_copy.get(k).is_some()).count(),
        10
    );
}

#[test]
fn seeded_bound_field_capacity_excludes_text_and_test_id() {
    use crate::scene_delta::StringProperty;
    for width in [0, 1, 10] {
        let mut fields = vec![
            (Field::Text, 50),
            (Field::String(StringProperty::TestId), 51),
        ];
        fields.extend((0..width).map(|i| (Field::HostStyle(i), i)));
        let rows = [(9, &[(Field::Text, 52)][..]), (2, &fields[..]), (5, &[])];
        let mut nodes = Declarations::default();
        for (id, row) in rows {
            nodes
                .resolve(
                    id,
                    |out| {
                        out.extend_from_slice(row);
                        Ok(LayoutKind::Container)
                    },
                    |binding| Ok::<_, ()>(u32::from(binding)),
                )
                .unwrap();
        }
        for (id, row) in rows {
            let entry = nodes.resolve(id, |_| Err(()), |_| Err(())).unwrap();
            assert!(nodes
                .fields(entry)
                .iter()
                .map(|f| (f.field, f.binding))
                .eq(row.iter().copied()));
        }
        let entry = nodes.resolve(2, |_| Err(()), |_| Err(())).unwrap();
        let node = nodes
            .evaluate(entry, 2, String::from("k"), |f| Ok::<_, ()>(Some(f.body)))
            .unwrap();
        assert_eq!((node.row.text, node.row.test_id), (Some(50), Some(51)));
        assert_eq!(node.fields.len(), usize::from(width));
        assert_eq!(node.fields.capacity(), node.fields.len());
        for (i, pair) in node.fields.into_iter().enumerate() {
            assert_eq!(pair, (Field::HostStyle(i as u16), Some(i as u32)));
        }
    }
}

#[test]
fn a_second_insert_at_the_front_keeps_each_binding_with_its_row() {
    let mut session = CoreSession::new(1);
    session.set_layout_driver(Some(Box::new(
        crate::layout_seam::tests::MockDriver::default(),
    )));
    let insert = |at, key: &str| Placed::Insert {
        at,
        node: Node {
            row: Row {
                key: key.into(),
                text: None,
                test_id: None,
            },
            declaration: 1,
            kind: LayoutKind::Text,
            fields: vec![(Field::Role, Some(String::from(key)))],
            children: Vec::new(),
        },
    };
    let mut live = Instances::default();
    let (parent, ids) = session
        .turn(|turn| {
            let parent = turn.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::default(),
                StyleSite::default(),
            )?;
            attach(turn, parent)?;
            let ids = place(
                turn,
                parent,
                vec![insert(0, "first"), insert(1, "next"), insert(0, "second")],
                &Instances::default(),
                &mut live,
                String::as_str,
                String::eq,
                |_, _, _, _| Ok(()),
            )?;
            let batch = turn.session.scratch.splices.last().unwrap();
            assert_eq!(batch.parent, parent);
            assert_eq!(batch.edits.len(), 2);
            for (edit, run) in batch.edits.iter().zip([&ids[..2], &ids[2..]]) {
                assert!(matches!(edit, SpliceEdit::Replace { index: 0, remove: 0, insert } if insert == run));
            }
            Ok((parent, ids))
        })
        .unwrap();
    let order: Vec<_> = session.collection(parent).unwrap().iter().collect();
    assert_eq!(ids, [order[1], order[2], order[0]]);
    for (id, key) in ids.into_iter().zip(["first", "next", "second"]) {
        assert_eq!(live.fields(id), &[(Field::Role, Some(String::from(key)))]);
    }
}

#[test]
fn declared_child_uses_its_source_order_until_a_sibling_arrives() {
    let mut s = CoreSession::new(1);
    s.set_layout_driver(Some(Box::new(
        crate::layout_seam::tests::MockDriver::default(),
    )));
    let node = |name: &str| Node {
        row: Row {
            key: name.into(),
            text: Some(String::from(name)),
            test_id: None,
        },
        declaration: 1,
        kind: LayoutKind::Text,
        fields: Vec::new(),
        children: Vec::new(),
    };
    let put = |turn: &mut Turn<'_>, parent, rows| {
        reconcile(
            turn,
            parent,
            rows,
            &Instances::default(),
            &mut Instances::default(),
            String::as_str,
            String::eq,
            |_, _, _, _| Ok(()),
        )
    };
    let parent = s
        .turn(|turn| {
            let p = turn.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::default(),
                StyleSite::default(),
            )?;
            put(turn, p, vec![node("a")])?;
            Ok(p)
        })
        .unwrap();
    let held = s.reader();
    let a = held.child_order(parent).get(0).unwrap();
    assert!(s.keyed.parents.get(parent.bits()).is_none());
    // A deletion needs the old rendered rank even after the source changes.
    assert!(s
        .turn(|turn| {
            assert_eq!(put(turn, parent, vec![]), Ok(()));
            Err::<(), _>(CoreFault::TypeMismatch)
        })
        .is_err());
    assert!(s.keyed.parents.get(parent.bits()).is_none());
    assert_eq!(s.collection(parent).unwrap().iter().next(), Some(a));
    let append = |turn: &mut Turn<'_>| {
        assert_eq!(turn.document_order(a)?, [0]);
        turn.layout_node(
            "tail",
            Some(parent),
            LayoutKind::Text,
            Constraints::default(),
            StyleSite::default(),
        )
    };
    assert!(s
        .turn(|turn| {
            append(turn)?;
            Err::<(), _>(CoreFault::TypeMismatch)
        })
        .is_err());
    assert!(s.keyed.parents.get(parent.bits()).is_none());
    let tail = s.turn(append).unwrap();
    s.turn(|turn| {
        put(turn, parent, vec![node("a"), node("b")])?;
        assert_eq!(turn.document_order(a)?, [0]);
        assert_eq!(turn.document_order(tail)?, [2]);
        Ok(())
    })
    .unwrap();
    assert_eq!(s.reader().child_order(parent).get(2), Some(tail));
    assert_eq!(held.child_order(parent).len(), 1);
    assert_eq!(held.child_order(parent).get(0), Some(a));
}

#[test]
fn nearby_collections_share_a_page_but_keep_their_generations() {
    let mut s = CoreSession::new(1);
    s.set_layout_driver(Some(Box::new(
        crate::layout_seam::tests::MockDriver::default(),
    )));
    let mount = |turn: &mut Turn<'_>| {
        let parent = turn.layout_node(
            "",
            None,
            LayoutKind::Container,
            Constraints::default(),
            StyleSite::default(),
        )?;
        attach(turn, parent)?;
        Ok(parent)
    };
    let ids = s
        .turn(|turn| (0..33).map(|_| mount(turn)).collect::<Result<Vec<_>, _>>())
        .unwrap();
    assert_eq!(s.keyed.items.iter().count(), 3);
    let held = s.keyed.clone();
    assert!(matches!(
        held.items.get(2),
        Some(CollectionGroup::One(c)) if c.base.parent == ids[32]
    ));
    let first = ids[0];
    let stale = SlotId {
        generation: first.generation + 1,
        ..first
    };
    assert!(s.collection(stale).is_none());
    s.keyed.detach(stale);
    assert!(s.collection(first).is_some());
    let change = |turn: &mut Turn<'_>| {
        turn.remove(first)?;
        let base = turn.collection(ids[1]).unwrap().base();
        turn.apply_keyed(KeyedReceipt {
            base,
            edits: vec![],
        })
    };
    assert!(s
        .turn(|turn| {
            change(turn)?;
            Err::<(), _>(CoreFault::TypeMismatch)
        })
        .is_err());
    assert!(s.collection(first).is_some());
    assert_eq!(s.collection(ids[1]).unwrap().base().version, 0);
    s.turn(change).unwrap();
    assert!(s.collection(first).is_none());
    assert_eq!(s.collection(ids[1]).unwrap().base().version, 1);
    assert!(held.get(first).is_some());
    assert_eq!(held.get(ids[1]).unwrap().base().version, 0);
    assert!(core::ptr::eq(
        held.get(ids[2]).unwrap(),
        s.collection(ids[2]).unwrap()
    ));
    s.turn(|turn| ids[1..16].iter().try_for_each(|id| turn.remove(*id)))
        .unwrap();
    assert_eq!(s.keyed.items.iter().count(), 2);
    assert!(ids[16..].iter().all(|id| s.collection(*id).is_some()));
}
