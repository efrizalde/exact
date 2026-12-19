//! Refusal-isolation (Check 2) and long-sequence equivalence (Check 3) tests for `Snapshot::apply`.
use super::apply_tests::{
    assert_all_side_tables_populated, assert_entry_refs_consistent, assert_snapshot_eq, node_item,
    populate_all_sides_for_node,
};
use super::*;

fn delta_header(revision: u64, base: u64, whole: u32) -> Header {
    Header { schema: SCHEMA, session: 7, generation: 2, revision, base, whole, ..Header::default() }
}

#[test]
fn receipt_publication_refuses_removal_of_an_entry_node_or_outlet() {
    for (remove, delta_publication) in [(2u32, false), (5u32, true)] {
        let mut base_tables = Tables {
            roots: vec![1],
            items: vec![
                node_item(1, 1, 0.0, 0, vec![2]),
                node_item(2, 1, 0.0, 0, vec![5]),
                node_item(5, 1, 0.0, 0, vec![]),
            ],
            ..Tables::default()
        };
        let mut producer = Producer::new(7, 2).unwrap();
        if delta_publication {
            let initial = producer.walked(base_tables.clone()).unwrap().unwrap();
            producer.acknowledge(&Acknowledgement::new(7, initial.header.revision, 2)).unwrap();
        }
        base_tables.sides.entries.insert(7, (Entry::new(7, 5, 2, 0, 0, 0, 0, 0), "/visit".into()));
        let published = producer.walked(base_tables).unwrap().unwrap();
        assert_eq!(published.header.whole == 0, delta_publication);
        let base = producer.snapshot();
        let entry = base.entries()[0].0;
        assert_eq!((entry.visit, entry.node, entry.outlet), (7, 5, 2));
        let mut root = base.item(1).unwrap().clone();
        let mut outlet = base.item(2).unwrap().clone();
        let leaf = base.item(5).unwrap();
        let items = if remove == 2 {
            root.children = vec![5];
            vec![&root, leaf]
        } else {
            outlet.children.clear();
            vec![&outlet]
        };
        let header = delta_header(published.header.revision + 1, published.header.revision, 0);
        let removal = Removal::new(base.item(remove).unwrap().node.key(), Table::Node as u32);
        let delta = encode(header, &[1], &items, &Sides::default(), vec![removal]).unwrap();
        let mut consumer = base.clone();
        assert_eq!(
            consumer.apply(&delta).as_ref().map_err(String::as_str),
            Err("entry 7 names a node with no record; publish it"),
            "removing {remove}",
        );
        assert_snapshot_eq(&consumer, base, true, "receipt snapshot after refusal");

        let repaired = encode(
            header,
            &[1],
            &items,
            &Sides::default(),
            vec![removal, Removal::new(7, Table::Entry as u32)],
        )
        .unwrap();
        consumer.apply(&repaired).unwrap();
        assert!(consumer.entries().is_empty() && consumer.item(remove).is_none());
        assert_entry_refs_consistent(&consumer, "receipt snapshot after repaired removal");
    }
}

fn entry(visit: u64, node: u32, outlet: u32, order: u32, presentation: Presentation) -> Entry {
    Entry { visit, node, outlet, order, presentation: presentation as u32, ..Entry::default() }
}

/// Build a richly populated snapshot for Check 2 (refusal leaves no trace):
/// root 1 -> [2 (outlet), 3 (authored_inert -> 4 (sheet modal)), 5 (covered), 6 (top)]
/// with all side tables populated, `authored_inert > 0`, `covered` non-empty, `modals` non-empty.
fn populated_snapshot_for_refusals() -> Snapshot {
    let items = vec![
        node_item(1, 1, 0.0, 0, vec![2, 3, 5, 6]),
        node_item(2, 1, 0.0, 0, vec![]),
        node_item(3, 1, 0.0, flag::AUTHOREDINERT, vec![4]),
        node_item(4, 1, 0.0, flag::PRESSABLE, vec![]),
        node_item(5, 1, 0.0, flag::PRESSABLE, vec![]),
        node_item(6, 1, 0.0, flag::PRESSABLE, vec![]),
    ];
    let mut sides = Sides::default();
    for id in 1u32..=6 {
        populate_all_sides_for_node(&mut sides, id, 2, None);
    }
    sides.entries.insert(10, (entry(10, 5, 2, 0, Presentation::Push), "/covered".into()));
    sides.entries.insert(11, (entry(11, 6, 2, 1, Presentation::Push), "/top".into()));
    sides.entries.insert(12, (entry(12, 4, 3, 0, Presentation::Sheet), "/sheet".into()));
    assert_all_side_tables_populated(&sides);
    let refs: Vec<&Item> = items.iter().collect();
    let rev = encode(delta_header(5, 0, 1), &[1], &refs, &sides, vec![]).unwrap();
    let mut snap = Snapshot::default();
    snap.apply(&rev).unwrap();
    assert!(snap.has_authored_inert());
    assert!(snap.covered.contains(&5), "node 5 must be covered");
    assert!(snap.modals.contains(&4), "node 4 must be a modal");
    assert_entry_refs_consistent(&snap, "populated base");
    snap
}

/// Start a valid delta against `populated_snapshot_for_refusals()` that ALREADY mutates node 6
/// (flags/frame), mutates `Text` on node 6 (the first side table in `each_side`), removes `Slop`
/// on node 6, and updates `Entry` 11 — BEFORE whatever error the caller injects.
fn valid_mutating_delta() -> Revision {
    let mut sides = Sides::default();
    sides.texts.insert(6, (Text { node: 6, ..Text::default() }, "mutated-before-refusal".into()));
    sides.paints.insert(
        6,
        (Paint { node: 6, background_light: 0xffabcdef, ..Paint::default() }, String::new()),
    );
    sides.entries.insert(11, (entry(11, 6, 2, 1, Presentation::Push), "/top-mutated".into()));
    let item6 = node_item(6, 1, 12.0, flag::PRESSABLE | flag::AUTHOREDINERT, vec![]);
    encode(
        delta_header(6, 5, 0),
        &[1],
        &[&item6],
        &sides,
        vec![Removal::new(6, Table::Slop as u32)],
    )
    .unwrap()
}

fn encode_with_text(
    whole: u32,
    items: &[&Item],
    mut sides: Sides,
    removals: Vec<Removal>,
    tag: &str,
) -> Revision {
    let target = if whole != 0 { 1 } else { 6 };
    sides.texts.insert(u64::from(target), (Text { node: target, ..Text::default() }, tag.into()));
    let base = if whole != 0 { 0 } else { 5 };
    encode(delta_header(6, base, whole), &[1], items, &sides, removals).unwrap()
}

fn check_refusal_case(
    base: &Snapshot,
    name: &str,
    expected_err: &str,
    rev: &Revision,
    seed: ApplySeed,
) -> Result<(), String> {
    let mut snap = base.clone();
    let err = match snap.apply_seeded(rev, seed) {
        Ok(()) => {
            return Err(format!("{name}: expected refusal containing {expected_err:?}, got Ok"))
        }
        Err(e) => e,
    };
    if !err.contains(expected_err) {
        return Err(format!("{name}: got {err:?}, expected {expected_err:?}"));
    }
    #[cfg(any(not(target_os = "ios"), exact_native))]
    if snap.entry_index != base.entry_index {
        return Err(format!("{name}: refused apply mutated the entry index"));
    }
    if snap.header != base.header
        || snap.roots != base.roots
        || snap.items != base.items
        || snap.parents != base.parents
        || snap.sides != base.sides
        || snap.covered != base.covered
        || snap.authored_inert != base.authored_inert
        || snap.modals != base.modals
        || snap.copied_side_rows != base.copied_side_rows
    {
        return Err(format!(
            "{name}: refused apply mutated snapshot (texts changed: {})",
            snap.sides.texts != base.sides.texts
        ));
    }
    Ok(())
}

/// Check 2: every refusal `Snapshot::apply` can return leaves every single field of `Snapshot`
/// identical to before, even when the revision also carries valid changes to earlier tables.
#[test]
fn every_refusal_after_decoding_leaves_snapshot_untouched() {
    let base = populated_snapshot_for_refusals();
    {
        let mut ok = base.clone();
        ok.apply(&valid_mutating_delta()).unwrap();
        assert_eq!(ok.header.revision, 6);
        assert_eq!(ok.sides.texts[&6].1, "mutated-before-refusal");
        assert!(!ok.sides.slops.contains_key(&6));
        assert_entry_refs_consistent(&ok, "valid mutating delta");
    }

    let cases: Vec<(&str, &str, Revision)> = vec![
        // Before decoding (E1-E6)
        ("E1_wrong_schema", "schema", {
            let mut r = valid_mutating_delta();
            r.header.schema = SCHEMA + 1;
            r
        }),
        ("E3_wrong_session", "another session or generation", {
            let mut r = valid_mutating_delta();
            r.header.session = 99;
            r
        }),
        ("E4_wrong_base", "does not follow the held", {
            let mut r = valid_mutating_delta();
            r.header.base = 4;
            r
        }),
        ("E5_whole_with_removals", "a whole snapshot removes nothing", {
            let mut r = valid_mutating_delta();
            r.header.whole = 1;
            r
        }),
        ("E6_unknown_removal_table", "which the scene does not name", {
            let mut r = valid_mutating_delta();
            r.removals.push(Removal::new(6, 999));
            r
        }),
        // During decoding (E7-E12)
        ("E7_roots_oob", "points outside its revision's arena", {
            let mut r = valid_mutating_delta();
            r.header.roots = 99;
            r
        }),
        ("E8_children_oob", "points outside its revision's arena", {
            let mut r = valid_mutating_delta();
            r.nodes[0].children_count = 99;
            r
        }),
        ("E9_invalid_field", "outside 1..=6", {
            let mut r = valid_mutating_delta();
            r.headings.push(Heading { node: 6, level: 9, size: 12.0, weight: 400 });
            r
        }),
        ("E10_utf8_oob", "points outside its revision's arena", {
            let mut r = valid_mutating_delta();
            r.texts[0].text_count = 9999;
            r
        }),
        ("E11_invalid_utf8", "not UTF-8", {
            let mut r = valid_mutating_delta();
            r.utf8.extend_from_slice(&[0xff, 0xfe]);
            r.texts[0].text_offset = (r.utf8.len() - 2) as u32;
            r.texts[0].text_count = 2;
            r
        }),
        ("E11b_split_utf8_scalar", "not UTF-8", {
            let mut r = valid_mutating_delta();
            r.texts[0].text_offset = r.utf8.len() as u32;
            r.texts[0].text_count = 1;
            r.utf8.extend_from_slice("é".as_bytes());
            r
        }),
        ("E12_duplicate_side_key", "Text 6 has two rows", {
            let mut r = valid_mutating_delta();
            let dup = r.texts[0];
            r.texts.push(dup);
            r
        }),
        // After decoding: node removals (E13)
        ("E13a_remove_missing_node", "which is not held", {
            let mut r = valid_mutating_delta();
            r.removals.push(Removal::new(999 | (1u64 << 32), Table::Node as u32));
            r
        }),
        ("E13b_duplicate_node_removal", "which is not held", {
            let mut r = valid_mutating_delta();
            let rem = Removal::new(5 | (1u64 << 32), Table::Node as u32);
            r.removals.push(rem);
            r.removals.push(rem);
            r
        }),
        ("E13c_out_of_order_removals", "removes node 5 generation 1", {
            let mut r = valid_mutating_delta();
            for node in [5, 2, 5, 999] {
                r.removals.push(Removal::new((1 << 32) | node, Table::Node as u32));
            }
            r
        }),
        // After decoding: generations (E14-E15)
        ("E14a_stale_generation_delta", "is stale against the held", {
            let mut r = valid_mutating_delta();
            r.nodes[0].generation = 0;
            r
        }),
        ("E14a_stale_generation_whole", "is stale against the held", {
            let root = node_item(1, 0, 0.0, 0, vec![]);
            encode_with_text(1, &[&root], Sides::default(), vec![], "stale-whole")
        }),
        ("E14b_removed_and_same_generation", "is stale against the held", {
            let mut r = valid_mutating_delta();
            r.removals.push(Removal::new(6 | (1u64 << 32), Table::Node as u32));
            r
        }),
        ("E15_replace_without_removal", "replaces the held 1 without removing it", {
            let mut r = valid_mutating_delta();
            r.nodes[0].generation = 2;
            r
        }),
        // After decoding: tree structure (E16-E21)
        ("E16_duplicate_node_record", "has two records in one revision", {
            let mut r = valid_mutating_delta();
            let dup = r.nodes[0];
            r.nodes.push(dup);
            r
        }),
        ("E17_moved_without_record", "moved to another parent without its record", {
            let root = node_item(1, 1, 0.0, 0, vec![2, 3, 6]);
            let p2 = node_item(2, 1, 0.0, 0, vec![5]);
            encode_with_text(0, &[&root, &p2], Sides::default(), vec![], "moved-fail")
        }),
        ("E18_orphan_node_no_parent", "has no parent and is not a root", {
            let root = node_item(1, 1, 0.0, 0, vec![2, 3, 6]);
            encode_with_text(0, &[&root], Sides::default(), vec![], "orphan-fail")
        }),
        ("E19_listed_twice", "is listed more than once", {
            let p2 = node_item(2, 1, 0.0, 0, vec![5]);
            encode_with_text(0, &[&p2], Sides::default(), vec![], "twice-fail")
        }),
        ("E19b_duplicate_sibling", "node 5 is listed more than once", {
            let root = node_item(1, 1, 0., 0, vec![5, 2, 3, 6, 5]);
            encode_with_text(0, &[&root], Sides::default(), vec![], "sibling-fail")
        }),
        ("E19c_duplicate_held_ends", "node 2 is listed more than once", {
            let root = node_item(1, 1, 0., 0, vec![2, 3, 6, 2, 5, 6]);
            encode_with_text(0, &[&root], Sides::default(), vec![], "both-ends")
        }),
        ("E20_listed_missing_node", "is listed but has no record", {
            let p2 = node_item(2, 1, 0.0, 0, vec![999]);
            encode_with_text(0, &[&p2], Sides::default(), vec![], "missing-child")
        }),
        ("E21_cycle", "is its own ancestor", {
            let root = node_item(1, 1, 0.0, 0, vec![2, 5, 6]);
            let n3 = node_item(3, 1, 0.0, flag::AUTHOREDINERT, vec![4]);
            let n4 = node_item(4, 1, 0.0, flag::PRESSABLE, vec![3]);
            encode_with_text(0, &[&root, &n3, &n4], Sides::default(), vec![], "cycle-fail")
        }),
        // After decoding: side tables (E22-E23)
        ("E22a_stale_side_removal_by_node", "removes Label 999, not held", {
            let mut r = valid_mutating_delta();
            r.removals.push(Removal::new(999, Table::Label as u32));
            r
        }),
        ("E22a_stale_side_removal_entry", "removes Entry 999, not held", {
            let mut r = valid_mutating_delta();
            r.removals.push(Removal::new(999, Table::Entry as u32));
            r
        }),
        ("E22b_side_removal_of_wiped_node", "removes Label 5, not held", {
            let root = node_item(1, 1, 0.0, 0, vec![2, 3, 6]);
            encode_with_text(
                0,
                &[&root],
                Sides::default(),
                vec![
                    Removal::new(5 | (1u64 << 32), Table::Node as u32),
                    Removal::new(10, Table::Entry as u32),
                    Removal::new(5, Table::Label as u32),
                ],
                "wiped-fail",
            )
        }),
        ("E23_orphan_side_row_delta", "Paint row of 999 has no node", {
            let mut r = valid_mutating_delta();
            r.paints.push(Paint { node: 999, ..Paint::default() });
            r
        }),
        ("E23_orphan_label_row_delta", "Label row of 999 has no node", {
            let mut r = valid_mutating_delta();
            r.labels.push(Label { node: 999, ..Label::default() });
            r
        }),
        ("E23_orphan_side_row_after_removal", "Paint row of 5 has no node", {
            let mut sides = Sides::default();
            sides.paints.insert(5, (Paint { node: 5, ..Paint::default() }, String::new()));
            let root = node_item(1, 1, 0.0, 0, vec![2, 3, 6]);
            encode_with_text(
                0,
                &[&root],
                sides,
                vec![
                    Removal::new(5 | (1u64 << 32), Table::Node as u32),
                    Removal::new(10, Table::Entry as u32),
                ],
                "orphan-after-rm",
            )
        }),
        ("E23_orphan_side_row_whole", "Label row of 999 has no node", {
            let mut sides = Sides::default();
            sides.labels.insert(999, (Label { node: 999, ..Label::default() }, "orphan".into()));
            let root = node_item(1, 1, 0.0, 0, vec![]);
            encode_with_text(1, &[&root], sides, vec![], "whole-ok-text")
        }),
        // After decoding: unbound Entry (E24)
        ("E24a_new_entry_unbound_node", "entry 99 names a node with no record", {
            let mut r = valid_mutating_delta();
            r.entries.push(Entry { visit: 99, node: 999, outlet: 2, order: 2, ..Entry::default() });
            r
        }),
        ("E24b_new_entry_unbound_outlet", "entry 99 names a node with no record", {
            let mut r = valid_mutating_delta();
            r.entries.push(Entry { visit: 99, node: 6, outlet: 999, order: 2, ..Entry::default() });
            r
        }),
        ("E24c_retained_entry_unbound_node", "entry 10 names a node with no record", {
            let root = node_item(1, 1, 0.0, 0, vec![2, 3, 6]);
            encode_with_text(
                0,
                &[&root],
                Sides::default(),
                vec![Removal::new(5 | (1u64 << 32), Table::Node as u32)],
                "retained-entry-node",
            )
        }),
        ("E24d_retained_entry_unbound_outlet", "entry 10 names a node with no record", {
            let root = node_item(1, 1, 0.0, 0, vec![3, 5, 6]);
            encode_with_text(
                0,
                &[&root],
                Sides::default(),
                vec![Removal::new(2 | (1u64 << 32), Table::Node as u32)],
                "retained-entry-outlet",
            )
        }),
        ("E24e_whole_entry_unbound", "entry 77 names a node with no record", {
            let mut sides = Sides::default();
            sides.entries.insert(
                77,
                (
                    Entry { visit: 77, node: 999, outlet: 1, order: 0, ..Entry::default() },
                    "/bad".into(),
                ),
            );
            let root = node_item(1, 1, 0.0, 0, vec![]);
            encode_with_text(1, &[&root], sides, vec![], "whole-text")
        }),
    ];

    // E2 (change before any whole snapshot) on an empty snapshot:
    {
        let mut empty = Snapshot::default();
        let before = empty.clone();
        let err = empty.apply(&valid_mutating_delta()).unwrap_err();
        assert!(err.contains("a change before any whole snapshot"), "E2: {err}");
        assert_snapshot_eq(&empty, &before, true, "E2_change_before_whole");
    }

    for (name, expected_err, rev) in &cases {
        check_refusal_case(&base, name, expected_err, rev, ApplySeed::None).unwrap();
        let mut snap = base.clone();
        let refusal = snap.apply(rev);
        let mut reference = base.clone();
        let main_refusal = reference.apply_seeded(rev, ApplySeed::CloneReference);
        assert_eq!(refusal, main_refusal, "{name}: refusal text differs from main's");
        assert_snapshot_eq(&snap, &base, true, name);
        assert_eq!(snap.tables(), base.tables(), "{name}: tables() changed");
        assert_eq!(snap.reading_order(), base.reading_order(), "{name}: reading_order() changed");
        assert_eq!(snap.entries(), base.entries(), "{name}: entries() changed");
        assert_eq!(snap.paint_order(), base.paint_order(), "{name}: paint_order() changed");
    }
}

/// W1 seed for Check 2: skipping ahead-validation for `Label` (validating it during `Commit`
/// after `Text` has already mutated in place) still returns the same `Err`, yet leaves
/// `sides.texts` mutated; Check 2's field-by-field refusal check catches and refuses it.
#[test]
fn seeded_skipping_ahead_validation_for_one_table_fails_refusal_check() {
    let base = populated_snapshot_for_refusals();
    for (name, expected_err, rev) in [
        ("stale_label_removal", "removes Label 999, not held", {
            let mut r = valid_mutating_delta();
            r.removals.push(Removal::new(999, Table::Label as u32));
            r
        }),
        ("orphan_label_row", "Label row of 999 has no node", {
            let mut r = valid_mutating_delta();
            r.labels.push(Label { node: 999, ..Label::default() });
            r
        }),
    ] {
        check_refusal_case(&base, name, expected_err, &rev, ApplySeed::None).unwrap();
        let failure =
            check_refusal_case(&base, name, expected_err, &rev, ApplySeed::DeferLabelCheckToCommit)
                .expect_err("seed must fail Check 2");
        assert!(
            failure.contains("refused apply mutated snapshot (texts changed: true)"),
            "{name}: unexpected failure reason: {failure}"
        );
    }
}

/// A cycle that passes through an unchanged edge names the first node, in order, whose
/// ancestors reach no root, as main's walk of every listed node does.
#[test]
fn a_cycle_refusal_names_the_node_main_names() {
    let header = |revision, whole| Header {
        schema: SCHEMA,
        session: 1,
        generation: 1,
        revision,
        base: revision - 1,
        whole,
        ..Header::default()
    };
    let held = [node_item(1, 1, 0., 0, vec![4]), node_item(4, 1, 0., 0, vec![3])];
    let held = [&held[0], &held[1], &node_item(3, 1, 0., 0, vec![])];
    let mut base = Snapshot::default();
    base.apply(&encode(header(1, 1), &[1], &held, &Sides::default(), vec![]).unwrap()).unwrap();
    let (root, four, three) = (
        node_item(1, 1, 0., 0, vec![]),
        node_item(4, 1, 0., 0, vec![3]),
        node_item(3, 1, 0., 0, vec![4]),
    );
    let cycle =
        encode(header(2, 0), &[1], &[&root, &four, &three], &Sides::default(), vec![]).unwrap();
    let expected = Err("node 3 is its own ancestor; publish one tree".to_string());
    let mut scene = base.clone();
    assert_eq!(scene.apply(&cycle), expected);
    assert_snapshot_eq(&scene, &base, true, "cycle through an unchanged edge");
    let mut reference = base.clone();
    assert_eq!(reference.apply_seeded(&cycle, ApplySeed::CloneReference), expected);
}

/// W1 seed for the index comparison: an outlet's top left behind when its last visit leaves,
/// while another outlet keeps visits, still agrees on references and coverage; only the
/// comparison of every relation with a rebuild refuses it.
#[test]
#[cfg(any(not(target_os = "ios"), exact_native))]
fn seeded_stale_outlet_top_fails_the_rebuild_comparison() {
    let header = |revision, whole| Header {
        schema: SCHEMA,
        session: 1,
        generation: 1,
        revision,
        base: revision - 1,
        whole,
        ..Header::default()
    };
    let items = [
        node_item(1, 1, 0., 0, vec![2, 3]),
        node_item(2, 1, 0., 0, vec![4]),
        node_item(3, 1, 0., 0, vec![5, 6]),
        node_item(4, 1, 0., 0, vec![]),
        node_item(5, 1, 0., 0, vec![]),
        node_item(6, 1, 0., 0, vec![]),
    ];
    let mut sides = Sides::default();
    for (visit, node, outlet, order) in [(1, 4, 2, 1), (2, 5, 3, 1), (3, 6, 3, 2)] {
        let entry = Entry::new(visit, node, outlet, order, Presentation::Push as u32, 0, 0, 0);
        sides.entries.insert(visit, (entry, format!("/{visit}")));
    }
    let refs: Vec<&Item> = items.iter().collect();
    let mut base = Snapshot::default();
    base.apply(&encode(header(1, 1), &[1], &refs, &sides, vec![]).unwrap()).unwrap();
    let leave = encode(
        header(2, 0),
        &[1],
        &[],
        &Sides::default(),
        vec![Removal::new(1, Table::Entry as u32)],
    )
    .unwrap();
    for seeded in [false, true] {
        let mut scene = base.clone();
        let seed = if seeded { ApplySeed::KeepEmptyTop } else { ApplySeed::None };
        scene.apply_seeded(&leave, seed).unwrap();
        let refs = scene.entry_index.as_ref().unwrap().refs();
        assert_eq!(refs.keys().copied().collect::<Vec<_>>(), [3, 5, 6], "seeded {seeded}");
        let compared = super::apply_tests::entry_index_matches_rebuild(&scene);
        assert_eq!(compared.is_err(), seeded, "seeded {seeded}: {compared:?}");
        if seeded {
            println!("stale top refused: {}", compared.unwrap_err());
        }
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn range(&mut self, bound: usize) -> usize {
        (self.next() as usize) % bound
    }
}

/// Check 3: apply 500 random valid and refused revisions to both the in-place path and the clone
/// reference path; assert identical results and snapshots after every single step.
#[test]
fn random_valid_and_refused_sequence_matches_clone_reference() {
    let mut rng = Rng(0x5eed_cafe_beef_1234);
    let mut actual = Snapshot::default();
    let mut reference = Snapshot::default();
    let mut rev_num = 0u64;
    let mut next_node_id = 10u32;
    let mut next_visit = 1u64;
    let mut max_gen: BTreeMap<u32, u32> = BTreeMap::new();

    let build_whole = |rng: &mut Rng,
                       rev_num: &mut u64,
                       next_node_id: &mut u32,
                       next_visit: &mut u64,
                       max_gen: &mut BTreeMap<u32, u32>|
     -> Revision {
        *rev_num += 1;
        let root_gen = *max_gen.entry(1).and_modify(|g| *g += 1).or_insert(1);
        let count = 4 + rng.range(8);
        let mut children = Vec::with_capacity(count);
        let mut items = Vec::with_capacity(count + 1);
        let mut sides = Sides::default();
        for i in 0..count {
            let id = *next_node_id;
            *next_node_id += 1;
            let gen = *max_gen.entry(id).and_modify(|g| *g += 1).or_insert(1);
            children.push(id);
            let flags = if i % 3 == 0 { flag::AUTHOREDINERT } else { flag::PRESSABLE };
            items.push(node_item(id, gen, (i as f32) * 10.0, flags, vec![]));
            populate_all_sides_for_node(&mut sides, id, 1, None);
        }
        items.insert(0, node_item(1, root_gen, 0.0, 0, children.clone()));
        populate_all_sides_for_node(&mut sides, 1, 1, None);
        for k in 0..3 {
            let visit = *next_visit;
            *next_visit += 1;
            let node = if k == 2 { 0 } else { children[k % children.len()] };
            let outlet = if k == 2 { 0 } else { 1 };
            let pres = if k == 1 { Presentation::Sheet as u32 } else { Presentation::Push as u32 };
            sides.entries.insert(
                visit,
                (
                    Entry {
                        visit,
                        node,
                        outlet,
                        order: k as u32,
                        presentation: pres,
                        ..Entry::default()
                    },
                    format!("/w/{visit}"),
                ),
            );
        }
        let header = Header {
            schema: SCHEMA,
            session: 3,
            generation: 1,
            revision: *rev_num,
            base: 0,
            whole: 1,
            ..Header::default()
        };
        let refs: Vec<&Item> = items.iter().collect();
        encode(header, &[1], &refs, &sides, vec![]).unwrap()
    };

    let init =
        build_whole(&mut rng, &mut rev_num, &mut next_node_id, &mut next_visit, &mut max_gen);
    assert_eq!(actual.apply(&init), Ok(()));
    assert_eq!(reference.apply_seeded(&init, ApplySeed::CloneReference), Ok(()));
    assert_snapshot_eq(&actual, &reference, false, "step 0 init");
    assert_entry_refs_consistent(&actual, "step 0 init");

    let (mut valid_steps, mut refused_steps, mut cycles) = (0usize, 0usize, 0usize);
    for step in 1..=500usize {
        let base_rev = actual.header.revision;
        let kind = rng.range(100);
        let candidate: Revision = if kind < 5 {
            build_whole(&mut rng, &mut rev_num, &mut next_node_id, &mut next_visit, &mut max_gen)
        } else if kind < 12 {
            rev_num += 1;
            let h = Header {
                schema: SCHEMA,
                session: 3,
                generation: 1,
                revision: rev_num,
                base: base_rev,
                whole: 0,
                ..Header::default()
            };
            encode(h, &actual.roots, &[], &Sides::default(), vec![]).unwrap()
        } else if kind < 65 {
            rev_num += 1;
            let mut next_tables = actual.tables();
            match rng.range(7) {
                0 => {
                    for _ in 0..1 + rng.range(3) {
                        let id = next_node_id;
                        next_node_id += 1;
                        let gen = *max_gen.entry(id).and_modify(|g| *g += 1).or_insert(1);
                        next_tables.items[0].children.push(id);
                        next_tables.items.push(node_item(id, gen, 1.0, flag::PRESSABLE, vec![]));
                        populate_all_sides_for_node(&mut next_tables.sides, id, 1, None);
                    }
                }
                1 => {
                    let leaves: Vec<u32> = next_tables
                        .items
                        .iter()
                        .filter(|i| i.node.node != 1 && i.children.is_empty())
                        .map(|i| i.node.node)
                        .collect();
                    if leaves.len() > 2 {
                        let victim = leaves[rng.range(leaves.len())];
                        next_tables.items.retain(|i| i.node.node != victim);
                        next_tables
                            .items
                            .iter_mut()
                            .for_each(|i| i.children.retain(|&c| c != victim));
                        let wiped: Ids = [victim].into_iter().collect();
                        next_tables.sides.remove_nodes(&wiped);
                        let rebind_to = next_tables.items[0].node.node;
                        let mut to_remove = Vec::new();
                        for (&v, (e, _)) in &mut next_tables.sides.entries {
                            if e.node == victim || e.outlet == victim {
                                if rng.range(2) == 0 {
                                    to_remove.push(v);
                                } else {
                                    if e.node == victim {
                                        e.node = rebind_to;
                                    }
                                    if e.outlet == victim {
                                        e.outlet = rebind_to;
                                    }
                                }
                            }
                        }
                        to_remove
                            .into_iter()
                            .for_each(|v| _ = next_tables.sides.entries.remove(&v));
                    }
                }
                2 => {
                    if next_tables.items.len() > 1 {
                        let idx = 1 + rng.range(next_tables.items.len() - 1);
                        let id = next_tables.items[idx].node.node;
                        let gen = *max_gen.entry(id).and_modify(|g| *g += 1).or_insert(2);
                        next_tables.items[idx].node.generation = gen;
                        next_tables.items[idx].node.y += 3.0;
                        next_tables.sides.texts.insert(
                            u64::from(id),
                            (Text { node: id, ..Text::default() }, format!("rebound-{step}")),
                        );
                        if rng.range(2) == 0 {
                            next_tables.sides.labels.remove(&u64::from(id));
                        }
                    }
                }
                3 => {
                    let leaves: Vec<u32> = next_tables
                        .items
                        .iter()
                        .filter(|i| i.node.node != 1 && i.children.is_empty())
                        .map(|i| i.node.node)
                        .collect();
                    if leaves.len() >= 2 {
                        let mover = leaves[rng.range(leaves.len())];
                        let others: Vec<u32> = next_tables
                            .items
                            .iter()
                            .map(|i| i.node.node)
                            .filter(|&id| id != mover)
                            .collect();
                        let target =
                            if rng.range(2) == 0 { 1 } else { others[rng.range(others.len())] };
                        next_tables
                            .items
                            .iter_mut()
                            .for_each(|i| i.children.retain(|&c| c != mover));
                        if let Some(p) =
                            next_tables.items.iter_mut().find(|i| i.node.node == target)
                        {
                            p.children.push(mover);
                        }
                    }
                }
                4 => {
                    let id = next_tables.items[rng.range(next_tables.items.len())].node.node;
                    let k = u64::from(id);
                    next_tables.sides.texts.insert(
                        k,
                        (Text { node: id, ..Text::default() }, format!("txt-{step}-{id}")),
                    );
                    if next_tables.sides.labels.remove(&k).is_none() {
                        next_tables.sides.labels.insert(
                            k,
                            (Label { node: id, ..Label::default() }, format!("lbl-{step}")),
                        );
                    }
                    if next_tables.sides.slops.remove(&k).is_none() {
                        next_tables.sides.slops.insert(
                            k,
                            (Slop { node: id, top: 2.0, ..Slop::default() }, String::new()),
                        );
                    }
                    next_tables.sides.paints.insert(
                        k,
                        (
                            Paint { node: id, background_light: step as u32, ..Paint::default() },
                            String::new(),
                        ),
                    );
                }
                5 => {
                    let live: Vec<u32> = next_tables.items.iter().map(|i| i.node.node).collect();
                    let sub = rng.range(6);
                    if sub == 0 || next_tables.sides.entries.is_empty() {
                        let visit = next_visit;
                        next_visit += 1;
                        let (node, outlet) = match rng.range(3) {
                            0 => (0, 0),
                            1 => {
                                let s = live[rng.range(live.len())];
                                (s, s)
                            }
                            _ => (live[rng.range(live.len())], live[rng.range(live.len())]),
                        };
                        let pres = if rng.range(2) == 0 {
                            Presentation::Sheet as u32
                        } else {
                            Presentation::Push as u32
                        };
                        let modal_group = match rng.range(4) {
                            0 => 1,
                            1 => 2,
                            _ => 0,
                        };
                        let column = rng.range(3) as u32;
                        next_tables.sides.entries.insert(
                            visit,
                            (
                                Entry {
                                    visit,
                                    node,
                                    outlet,
                                    order: (step as u32) & 0x7fff_ffff,
                                    presentation: pres,
                                    modal_group,
                                    column,
                                    ..Entry::default()
                                },
                                format!("/r/{visit}"),
                            ),
                        );
                    } else if sub == 1 {
                        let visits: Vec<u64> = next_tables.sides.entries.keys().copied().collect();
                        next_tables.sides.entries.remove(&visits[rng.range(visits.len())]);
                    } else if sub == 3 {
                        // Every visit of one outlet leaves; other outlets keep theirs.
                        let entries = &mut next_tables.sides.entries;
                        let visits: Vec<u64> = entries.keys().copied().collect();
                        let outlet = entries[&visits[rng.range(visits.len())]].0.outlet;
                        entries.retain(|_, (e, _)| e.outlet != outlet);
                    } else if sub == 4 {
                        // Select a stack, or clear its selection.
                        let visits: Vec<u64> = next_tables.sides.entries.keys().copied().collect();
                        let v = visits[rng.range(visits.len())];
                        let entry = &mut next_tables.sides.entries.get_mut(&v).unwrap().0;
                        #[cfg(exact_native)]
                        {
                            entry.presented_stack = if entry.presented_stack == 0 {
                                1 + rng.range(2) as u32
                            } else {
                                0
                            };
                        }
                        #[cfg(not(exact_native))]
                        {
                            entry.order = (step as u32) & 0x7fff_ffff;
                        }
                    } else if sub == 5 {
                        // A selected top that waits for its outlet, or an entry not yet placed.
                        let visits: Vec<u64> = next_tables.sides.entries.keys().copied().collect();
                        let v = visits[rng.range(visits.len())];
                        let entry = &mut next_tables.sides.entries.get_mut(&v).unwrap().0;
                        entry.order = (step as u32) & 0x7fff_ffff;
                        #[cfg(exact_native)]
                        {
                            (entry.presented_stack, entry.outlet) = (1, 0);
                        }
                        #[cfg(not(exact_native))]
                        {
                            (entry.node, entry.outlet) = (0, 0);
                        }
                    } else {
                        let visits: Vec<u64> = next_tables.sides.entries.keys().copied().collect();
                        let v = visits[rng.range(visits.len())];
                        let (n, o) = (live[rng.range(live.len())], live[rng.range(live.len())]);
                        let column = rng.range(3) as u32;
                        let modal_group = if rng.range(3) == 0 { 1 } else { 0 };
                        if let Some((e, url)) = next_tables.sides.entries.get_mut(&v) {
                            (e.node, e.outlet, e.order, e.column, e.modal_group) =
                                (n, o, (step as u32) & 0x7fff_ffff, column, modal_group);
                            *url = format!("/upd/{step}");
                        }
                    }
                }
                _ => {
                    if rng.range(3) == 0 {
                        next_tables
                            .items
                            .iter_mut()
                            .for_each(|i| i.node.flags &= !flag::AUTHOREDINERT);
                    } else {
                        let idx = rng.range(next_tables.items.len());
                        next_tables.items[idx].node.flags ^= flag::AUTHOREDINERT;
                    }
                }
            }
            let mut p = Producer::new(3, 1).unwrap();
            let _ = p.next(actual.tables()).unwrap();
            p.acknowledge(&Acknowledgement::new(3, 1, 1)).unwrap();
            match p.next(next_tables).unwrap() {
                Some(mut r) => {
                    (r.header.base, r.header.revision) = (base_rev, rev_num);
                    r
                }
                None => {
                    let h = Header {
                        schema: SCHEMA,
                        session: 3,
                        generation: 1,
                        revision: rev_num,
                        base: base_rev,
                        whole: 0,
                        ..Header::default()
                    };
                    encode(h, &actual.roots, &[], &Sides::default(), vec![]).unwrap()
                }
            }
        } else {
            rev_num += 1;
            let live: Vec<u32> = actual.items.keys().copied().collect();
            let pick = live[rng.range(live.len())];
            let mut sides = Sides::default();
            sides.texts.insert(
                u64::from(pick),
                (Text { node: pick, ..Text::default() }, format!("bad-{step}")),
            );
            let h = Header {
                schema: SCHEMA,
                session: 3,
                generation: 1,
                revision: rev_num,
                base: base_rev,
                whole: 0,
                ..Header::default()
            };
            let mut r = encode(h, &actual.roots, &[], &sides, vec![]).unwrap();
            match rng.range(13) {
                0 => r.header.base = base_rev.saturating_add(7),
                1 => r.removals.push(Removal::new(999_999, Table::Label as u32)),
                2 => r.removals.push(Removal::new(999_999, Table::Entry as u32)),
                3 => r.paints.push(Paint { node: 999_999, ..Paint::default() }),
                4 => r.entries.push(Entry {
                    visit: 888_888,
                    node: 999_999,
                    outlet: 1,
                    ..Entry::default()
                }),
                5 => r.entries.push(Entry {
                    visit: 888_889,
                    node: pick,
                    outlet: 999_999,
                    ..Entry::default()
                }),
                6 => r.removals.push(Removal::new(999_999 | (1u64 << 32), Table::Node as u32)),
                7 => {
                    let mut item = actual.items[&pick].clone();
                    item.node.generation += 1;
                    r = encode(h, &actual.roots, &[&item], &sides, vec![]).unwrap();
                }
                8 => {
                    let mut item = actual.items[&pick].clone();
                    item.node.generation = item.node.generation.saturating_sub(1);
                    if item.node.generation == actual.items[&pick].node.generation {
                        r.removals.push(Removal::new(item.node.key(), Table::Node as u32));
                    } else {
                        r = encode(h, &actual.roots, &[&item], &sides, vec![]).unwrap();
                    }
                }
                9 => {
                    let victim = actual.sides.entries.values().find_map(|(e, _)| {
                        [e.node, e.outlet].into_iter().find(|&n| {
                            n != 0
                                && n != 1
                                && actual.items.get(&n).is_some_and(|i| i.children.is_empty())
                        })
                    });
                    if let Some(victim) = victim {
                        let parent_id = actual.parents[&victim];
                        let mut parent = actual.items[&parent_id].clone();
                        parent.children.retain(|&c| c != victim);
                        let key = actual.items[&victim].node.key();
                        r = encode(
                            h,
                            &actual.roots,
                            &[&parent],
                            &sides,
                            vec![Removal::new(key, Table::Node as u32)],
                        )
                        .unwrap();
                    } else {
                        r.labels.push(Label { node: 999_999, ..Label::default() });
                    }
                }
                10 => r.headings.push(Heading { node: pick, level: 0, size: 12.0, weight: 400 }),
                11 => {
                    // A held child `x` of `p` becomes `p`'s parent: the edge x -> p is unchanged.
                    let pairs: Vec<(u32, u32)> = actual
                        .parents
                        .iter()
                        .filter(|(_, p)| actual.parents.contains_key(p))
                        .map(|(&x, &p)| (x, p))
                        .collect();
                    if pairs.is_empty() {
                        r.labels.push(Label { node: 999_999, ..Label::default() });
                    } else {
                        let (x, p) = pairs[rng.range(pairs.len())];
                        let mut q = actual.items[&actual.parents[&p]].clone();
                        q.children.retain(|&c| c != p);
                        let mut child = actual.items[&x].clone();
                        child.children.push(p);
                        let parent = actual.items[&p].clone();
                        r = encode(h, &actual.roots, &[&q, &child, &parent], &sides, vec![])
                            .unwrap();
                        cycles += 1;
                    }
                }
                _ => {
                    let mut parent = actual.items[&1].clone();
                    parent.children.push(999_999);
                    r = encode(h, &actual.roots, &[&parent], &sides, vec![]).unwrap();
                }
            }
            r
        };

        let res_actual = actual.apply(&candidate);
        let res_ref = reference.apply_seeded(&candidate, ApplySeed::CloneReference);
        assert_eq!(res_actual, res_ref, "step {step}: result mismatch (kind={kind})");
        if res_actual.is_ok() {
            valid_steps += 1;
        } else {
            refused_steps += 1;
        }
        assert_snapshot_eq(&actual, &reference, false, &format!("step {step}"));
        assert_entry_refs_consistent(&actual, &format!("step {step}"));
        assert_eq!(actual.tables(), reference.tables(), "step {step}: tables()");
        assert_eq!(
            actual.reading_order(),
            reference.reading_order(),
            "step {step}: reading_order()"
        );
        assert_eq!(actual.entries(), reference.entries(), "step {step}: entries()");
        assert_eq!(actual.paint_order(), reference.paint_order(), "step {step}: paint_order()");
        for &id in actual.items.keys() {
            assert_eq!(actual.inert(id), reference.inert(id), "step {step}: inert({id})");
        }
    }
    assert!(valid_steps > 200, "too few valid steps: {valid_steps}");
    assert!(refused_steps > 100, "too few refused steps: {refused_steps}");
    assert!(cycles >= 2, "too few cycles through an unchanged edge: {cycles}");
    println!(
        "equivalence ok: {valid_steps} valid steps, {refused_steps} refused steps, {cycles} cycles"
    );
}
