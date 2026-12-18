//! Equivalence, shrinkage, and wire-fidelity checks for compact `Rows`, direct diff encoding,
//! dense `Snapshot` storage, and `row_pairs`.
use exact_scene::*;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

fn make_item(id: u32, generation: u32, kind: Kind, flags: u32, children: Vec<u32>) -> Item {
    Item {
        node: Node {
            node: id,
            generation,
            kind: kind as u32,
            flags,
            width: 100.0,
            height: 24.0,
            ..Node::default()
        },
        children,
    }
}

#[test]
fn compact_rows_matches_btree_oracle_across_splits_merges_and_serde() {
    let mut rows: Rows<Text> = Rows::new();
    let mut oracle: BTreeMap<u64, (Text, String)> = BTreeMap::new();

    // Sequential ascending build past multiple chunks (0..220).
    for id in 1u32..=220 {
        let val = (Text { node: id, ..Text::default() }, format!("row-{id:04}"));
        assert_eq!(rows.insert(u64::from(id), val.clone()), oracle.insert(u64::from(id), val));
    }
    assert_eq!(rows.len(), oracle.len());
    assert!(rows.iter().eq(oracle.iter()));

    // Out-of-order updates, gaps, and `entry().or_insert_with(...)`.
    for id in [1u32, 64, 65, 128, 129, 220, 300, 15, 99, 180] {
        let val = (Text { node: id, ..Text::default() }, format!("updated-{id}"));
        assert_eq!(rows.insert(u64::from(id), val.clone()), oracle.insert(u64::from(id), val));
    }
    let e_actual = rows
        .entry(250)
        .or_insert_with(|| (Text { node: 250, ..Text::default() }, "via-entry".into()));
    let e_oracle = oracle
        .entry(250)
        .or_insert_with(|| (Text { node: 250, ..Text::default() }, "via-entry".into()));
    assert_eq!(e_actual, e_oracle);
    for key in [251, 250] {
        assert_eq!(rows.entry(key).or_default(), oracle.entry(key).or_default());
    }
    assert!(rows.iter().eq(oracle.iter()));

    // Serde round-trip produces exact map JSON compatible with BTreeMap.
    let json_rows = serde_json::to_string(&rows).unwrap();
    let json_oracle = serde_json::to_string(&oracle).unwrap();
    assert_eq!(json_rows, json_oracle);
    let mut back: Rows<Text> = serde_json::from_str(&json_rows).unwrap();
    assert_eq!(back, rows);
    for (&key, value) in oracle.iter().rev() {
        assert_eq!(back.pop_last(), Some((key, value.clone())));
    }
    assert_eq!(back.pop_last(), None);
    assert!(back.is_empty());

    // Individual removals triggering chunk merges and demotion back to flat and empty.
    for id in (10u32..=190).step_by(2) {
        assert_eq!(rows.remove(&u64::from(id)), oracle.remove(&u64::from(id)));
    }
    assert!(rows.iter().eq(oracle.iter()));
    assert_eq!(format!("{rows:?}"), format!("{oracle:?}"));

    rows.retain(|&k, _| k % 3 == 0);
    oracle.retain(|&k, _| k % 3 == 0);
    assert!(rows.iter().eq(oracle.iter()));

    let remaining: Vec<u64> = oracle.keys().copied().collect();
    for k in remaining {
        assert_eq!(rows.remove(&k), oracle.remove(&k));
    }
    assert!(rows.is_empty());
}

#[test]
fn producer_diff_handles_text_edit_reparent_reorder_generation_bump_and_range_retire() {
    let mut base = Tables { roots: vec![1], ..Tables::default() };
    let list_children: Vec<u32> = (10..210).collect();
    base.items.push(make_item(1, 1, Kind::Box, 0, vec![2, 3, 4]));
    base.items.push(make_item(2, 1, Kind::Scroll, flag::SCROLLS, list_children));
    for id in 10u32..210 {
        base.items.push(make_item(id, 1, Kind::Text, 0, vec![]));
        base.sides
            .texts
            .insert(u64::from(id), (Text { node: id, ..Text::default() }, format!("item-{id}")));
        base.sides.fonts.insert(u64::from(id), (Font { node: id, size: 14.0 }, String::new()));
    }
    base.items.push(make_item(3, 1, Kind::Box, 0, vec![5]));
    base.items.push(make_item(5, 1, Kind::Text, 0, vec![]));
    base.items.push(make_item(4, 1, Kind::Box, 0, vec![]));
    base.sides.texts.insert(5, (Text { node: 5, ..Text::default() }, "initial".into()));

    let mut producer = Producer::new(1, 1).unwrap();
    let mut consumer = Snapshot::default();
    let mut grid = PixelGrid::default();

    let r1 = producer.walk_projection(None, Cow::Borrowed(&base)).unwrap().unwrap();
    consumer.apply(&r1).unwrap();
    grid.update(&consumer, true, 2.0, &[], std::iter::empty());
    producer.acknowledge(&Acknowledgement::new(1, r1.header.revision, 1)).unwrap();
    assert_eq!(consumer.tables(), base);

    // 1. No-op walk produces no revision.
    assert!(producer.walk_projection(Some(&base), Cow::Borrowed(&base)).unwrap().is_none());

    // A shorter edit fits in the held string.
    let mut step2 = base.clone();
    let held = consumer.row::<Text>(5).unwrap().1.as_ptr();
    step2.sides.texts.get_mut(&5).unwrap().1 = "edit".into();
    let r2 = producer.walk_projection(Some(&base), Cow::Borrowed(&step2)).unwrap().unwrap();
    assert!(r2.nodes.is_empty() && r2.removals.is_empty() && r2.texts.len() == 1);
    consumer.apply(&r2).unwrap();
    assert_eq!(consumer.row::<Text>(5).unwrap().1.as_ptr(), held);
    producer.acknowledge(&Acknowledgement::new(1, r2.header.revision, 1)).unwrap();
    assert_eq!(consumer.tables(), step2);

    // 3. Reparent node 5 from 3 -> 4, reorder root children, bump generation of 10,
    //    and remove contiguous range 20..180 (exercising `remove_range` and map shrinking).
    let mut step3 = Tables { roots: vec![1], sides: step2.sides.clone(), items: Vec::new() };
    let gone: BTreeSet<u32> = (20u32..180).collect();
    step3.sides.remove_nodes(&gone);
    assert_eq!(step3.sides.texts.len(), 41);
    assert_eq!(step3.sides.fonts.len(), 40);
    assert!(step3.sides.texts.contains_key(&19) && step3.sides.texts.contains_key(&180));
    step3.sides.texts.get_mut(&10).unwrap().1 = "reborn-10".into();
    let kept_list: Vec<u32> = (10u32..210).filter(|id| !gone.contains(id)).collect();
    step3.items.push(make_item(1, 1, Kind::Box, 0, vec![4, 2, 3]));
    step3.items.push(make_item(4, 1, Kind::Box, 0, vec![5]));
    step3.items.push(make_item(5, 1, Kind::Text, 0, vec![]));
    step3.items.push(make_item(2, 1, Kind::Scroll, flag::SCROLLS, kept_list.clone()));
    for id in kept_list {
        let gen = if id == 10 { 2 } else { 1 };
        step3.items.push(make_item(id, gen, Kind::Text, 0, vec![]));
    }
    step3.items.push(make_item(3, 1, Kind::Box, 0, vec![]));

    let r3 = producer.walk_projection(Some(&step2), Cow::Borrowed(&step3)).unwrap().unwrap();
    assert!(r3.nodes.iter().any(|n| n.node == 5), "reparented node must be emitted");
    assert!(r3.nodes.iter().any(|n| n.node == 10 && n.generation == 2));
    consumer.apply(&r3).unwrap();
    let dirty: Vec<u32> = r3.nodes.iter().map(|n| n.node).collect();
    let removed_nodes =
        r3.removals.iter().filter(|r| r.table == Table::Node as u32).map(|r| r.key as u32);
    grid.update(&consumer, false, 2.0, &dirty, removed_nodes);
    producer.acknowledge(&Acknowledgement::new(1, r3.header.revision, 1)).unwrap();
    assert_eq!(consumer.tables(), step3);
    assert_eq!(consumer.parent(5), Some(4));
    assert_eq!(consumer.row::<Text>(10).unwrap().1, "reborn-10");
    assert!(consumer.item(100).is_none());
    assert!(consumer.row::<Text>(100).is_none());
    assert!(consumer.row::<Font>(100).is_none());

    // 4. Verify `row_pairs` pairs homogeneous leaving and entering list rows accurately.
    let mut list_base = Tables { roots: vec![1], ..Tables::default() };
    list_base.items.push(make_item(1, 1, Kind::Scroll, flag::SCROLLS, vec![10, 20]));
    for root in [10u32, 20] {
        list_base.items.push(make_item(root, 1, Kind::Box, flag::PRESSABLE, vec![root + 1]));
        list_base.items.push(make_item(root + 1, 1, Kind::Text, 0, vec![]));
        list_base.sides.roles.insert(
            u64::from(root),
            (
                Authored { node: root, role: Role::Listitem as u32, ..Default::default() },
                String::new(),
            ),
        );
    }
    let mut list_next = Tables { roots: vec![1], ..Tables::default() };
    list_next.items.push(make_item(1, 1, Kind::Scroll, flag::SCROLLS, vec![20, 30]));
    for root in [20u32, 30] {
        list_next.items.push(make_item(root, 1, Kind::Box, flag::PRESSABLE, vec![root + 1]));
        list_next.items.push(make_item(root + 1, 1, Kind::Text, 0, vec![]));
        list_next.sides.roles.insert(
            u64::from(root),
            (
                Authored { node: root, role: Role::Listitem as u32, ..Default::default() },
                String::new(),
            ),
        );
    }
    let mut lp = Producer::new(2, 1).unwrap();
    let lr1 = lp.walk_projection(None, Cow::Borrowed(&list_base)).unwrap().unwrap();
    lp.acknowledge(&Acknowledgement::new(2, lr1.header.revision, 1)).unwrap();
    let lr2 = lp.walk_projection(Some(&list_base), Cow::Borrowed(&list_next)).unwrap().unwrap();
    let pairs = exact_scene::row_pairs::collect_from_revision(&list_base, &lr2, &[1], None);
    assert_eq!(pairs, vec![Replace::new(30, 10)]);
}
