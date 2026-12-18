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
fn seeded_bound_field_capacity_excludes_text_and_test_id() {
    use crate::scene_delta::StringProperty;
    for width in [0, 1, 10] {
        let mut fields = vec![
            (Field::Text, 50),
            (Field::String(StringProperty::TestId), 51),
        ];
        fields.extend((0..width).map(|i| (Field::HostStyle(i), i)));
        let nodes = Declarations::new(vec![2], |_| {
            Ok::<_, ()>((LayoutKind::Container, fields.clone()))
        })
        .unwrap()
        .compile(Ok::<_, ()>)
        .unwrap();
        let node = nodes
            .evaluate(2, String::from("k"), |_, &n| Ok::<_, ()>(Some(n)))
            .unwrap();
        assert_eq!((node.row.text, node.row.test_id), (Some(50), Some(51)));
        assert_eq!(node.fields.len(), usize::from(width));
        assert_eq!(node.fields.capacity(), node.fields.len());
        for (i, pair) in node.fields.into_iter().enumerate() {
            assert_eq!(pair, (Field::HostStyle(i as u16), Some(i as u16)));
        }
    }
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
