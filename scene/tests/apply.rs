//! Applying a change: replacements, roots and generations, on hand-built tables. Each test
//! holds one rule of `Snapshot::apply` or `Snapshot::resolve`; each seed breaks it.
use exact_scene::*;

/// Nodes as (id, generation, children, text), in preorder, under root 1. A leaf is pressable.
fn tables(nodes: &[(u32, u32, &[u32], &str)]) -> Tables {
    let mut t = Tables { roots: vec![1], ..Tables::default() };
    for &(node, generation, children, text) in nodes {
        let flags = if children.is_empty() { flag::PRESSABLE } else { 0 };
        let item = Item {
            node: Node { node, generation, flags, ..Node::default() },
            children: children.to_vec(),
        };
        t.items.push(item);
        if !text.is_empty() {
            t.sides.texts.insert(node.into(), (Text { node, ..Text::default() }, text.into()));
        }
    }
    t
}

/// Hold `from`, publish `to` as a change, mutate it, apply it and compare with `to`.
fn change(
    from: &Tables,
    to: &Tables,
    mutate: impl Fn(&mut Revision),
) -> (Snapshot, Result<(), String>) {
    let mut producer = Producer::new(1, 1).unwrap();
    let mut consumer = Snapshot::default();
    let first = producer.next(from.clone()).unwrap().unwrap();
    consumer.apply(&first).unwrap();
    producer.acknowledge(&Acknowledgement { session: 1, generation: 1, revision: 1 }).unwrap();
    let mut change = producer.next(to.clone()).unwrap().unwrap();
    mutate(&mut change);
    let applied = consumer.apply(&change).and_then(|()| match consumer.tables() == *to {
        true => Ok(()),
        false => Err("the change applied is not the fresh walk".into()),
    });
    (consumer, applied)
}

fn row_a() -> Tables {
    tables(&[(1, 1, &[4], ""), (4, 1, &[], "a")])
}

/// Node 4's id reused for another item, at the next generation, under an unchanged parent.
fn row_x() -> Tables {
    tables(&[(1, 1, &[4], ""), (4, 2, &[], "x")])
}

#[test]
fn a_child_replaced_under_an_unchanged_parent_applies() {
    let (scene, applied) =
        change(&row_a(), &row_x(), |c| assert!(c.nodes.iter().all(|n| n.node == 4)));
    assert_eq!(applied, Ok(()));
    assert_eq!(scene.parent(4), Some(1));
}

#[test]
fn seeded_a_replacement_that_does_not_remove_the_old_node() {
    let (_, applied) = change(&row_a(), &row_x(), |c| c.removals.clear());
    assert!(applied.unwrap_err().contains("replaces the held 1 without removing it"));
}

#[test]
fn an_input_aimed_at_a_rebound_row_is_refused_by_its_generation() {
    let (consumer, applied) = change(&row_a(), &row_x(), |_| {});
    applied.unwrap();
    let target = |generation| Target { revision: 1, node: 4, generation };
    let refusal = consumer.resolve(&target(1)).unwrap_err();
    assert!(refusal.contains("generation 1 is stale against the held 2"), "{refusal}");
    assert_eq!(consumer.resolve(&target(2)), Ok(4));
    assert!(consumer
        .resolve(&Target { revision: 3, ..target(2) })
        .unwrap_err()
        .contains("ahead of"));
}

#[test]
fn an_input_aimed_at_a_node_that_takes_none_is_refused() {
    let (consumer, applied) = change(&row_a(), &row_x(), |_| {});
    applied.unwrap();
    let parent = Target { revision: 2, node: 1, generation: 1 };
    assert!(consumer.resolve(&parent).unwrap_err().contains("takes no input"));
}

/// A consumer cannot tell a row rebound at its old generation from an edit of that row: it
/// applies the change, and the old generation still resolves. What refuses it is the
/// comparison with a fresh walk, which carries the kernel's generation.
#[test]
fn seeded_a_rebound_row_at_its_old_generation_is_refused_by_the_fresh_walk_alone() {
    let (consumer, applied) = change(&row_a(), &row_x(), |c| {
        c.removals.clear();
        c.nodes[0].generation = 1;
    });
    assert_eq!(applied, Err("the change applied is not the fresh walk".into()));
    assert_eq!(consumer.header.revision, 2, "the consumer applied it");
    let old = Target { revision: 1, node: 4, generation: 1 };
    assert_eq!(consumer.resolve(&old), Ok(4), "and cannot know the row was rebound");
}

fn nested() -> Tables {
    tables(&[(1, 1, &[2], ""), (2, 1, &[3], ""), (3, 1, &[], "c")])
}

#[test]
fn a_child_made_a_root_while_its_parent_still_lists_it_is_refused() {
    let mut lifted = nested();
    lifted.roots.push(3);
    lifted.items[1].children.clear();
    let (scene, result) = change(&nested(), &lifted, |_| {});
    result.unwrap();
    assert_eq!(scene.roots(), &[1, 3]);
    assert_eq!(scene.parent(3), None);
    // Promoting a descendant also breaks the old path from it to the former root.
    let mut rotated = tables(&[(3, 1, &[1], "c"), (1, 1, &[2], ""), (2, 1, &[], "")]);
    rotated.roots = vec![3];
    let (scene, result) = change(&nested(), &rotated, |_| {});
    result.unwrap();
    assert_eq!((scene.parent(3), scene.parent(1), scene.parent(2)), (None, Some(3), Some(1)));
    let (_, applied) = change(&nested(), &lifted, |c| c.nodes.retain(|n| n.node != 2));
    assert!(applied.unwrap_err().contains("node 3 is listed more than once"));
    let (_, twice) = change(&nested(), &lifted, |c| {
        c.children.insert(0, 1);
        c.header.roots += 1;
    });
    assert!(twice.unwrap_err().contains("node 1 is listed more than once"));
}

#[test]
fn a_cycle_is_refused() {
    let looped = tables(&[(1, 1, &[], ""), (2, 1, &[3], ""), (3, 1, &[2], "c")]);
    let (_, applied) = change(&nested(), &looped, |_| {});
    assert!(applied.unwrap_err().contains("is its own ancestor"));
}

/// Hold `held`, then apply `whole` as a whole snapshot that replaces it.
fn replace(held: &Tables, whole: &Tables) -> Result<(), String> {
    let mut consumer = Snapshot::default();
    consumer.apply(&Producer::new(1, 1)?.next(held.clone())?.unwrap())?;
    let mut r = Producer::new(1, 1)?.next(whole.clone())?.unwrap();
    r.header.revision = 2;
    consumer.apply(&r)
}

#[test]
fn a_whole_snapshot_replaces_a_node_only_with_a_newer_generation() {
    assert_eq!(replace(&row_a(), &row_x()), Ok(()));
    assert!(replace(&row_x(), &row_a())
        .unwrap_err()
        .contains("generation 1 is stale against the held 2"));
}

#[test]
fn seeded_a_removal_from_a_table_the_scene_does_not_name() {
    let (consumer, applied) = change(&row_a(), &row_x(), |c| c.removals.push(Removal::new(4, 99)));
    let refusal = applied.unwrap_err();
    assert!(refusal.contains("table 99, which the scene does not name"), "{refusal}");
    assert_eq!((consumer.header.revision, consumer.tables()), (1, row_a()), "nothing changed");
}

/// Node 3 moved from under node 2 to under the root, its own record otherwise unchanged.
fn moved() -> Tables {
    tables(&[(1, 1, &[2, 3], ""), (2, 1, &[], ""), (3, 1, &[], "c")])
}

#[test]
fn a_node_moved_to_another_parent_is_published_with_its_record() {
    let (_, applied) =
        change(&nested(), &moved(), |c| assert!(c.nodes.iter().any(|n| n.node == 3)));
    assert_eq!(applied, Ok(()));
}

#[test]
fn seeded_a_change_that_omits_a_moved_nodes_record() {
    let (_, applied) = change(&nested(), &moved(), |c| c.nodes.retain(|n| n.node != 3));
    let refusal = applied.unwrap_err();
    assert!(refusal.contains("node 3 moved to another parent without its record"), "{refusal}");
}

/// A revision the walked snapshot refuses is not taken: nothing is in flight, and the next
/// walk publishes against the acknowledged revision.
#[test]
fn a_walk_the_snapshot_refuses_leaves_nothing_in_flight() {
    let mut producer = Producer::new(1, 1).unwrap();
    assert!(producer.walked(row_x()).unwrap().is_some());
    producer.acknowledge(&Acknowledgement { session: 1, generation: 1, revision: 1 }).unwrap();
    let refusal = producer.walked(row_a()).unwrap_err();
    assert!(refusal.contains("generation 1 is stale against the held 2"), "{refusal}");
    assert_eq!(producer.snapshot().tables(), row_x(), "the snapshot is unchanged");
    let next = tables(&[(1, 1, &[4], ""), (4, 3, &[], "y")]);
    let revision = producer.walked(next.clone()).unwrap().expect("the next walk publishes");
    assert_eq!(revision.header.base, 1);
    let ack = Acknowledgement { session: 1, generation: 1, revision: revision.header.revision };
    producer.acknowledge(&ack).unwrap();
    assert_eq!(producer.snapshot().tables(), next);
}

#[test]
fn refresh_is_append_only_preserving_base_table_ids_across_all_catalogues() {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../tables/scene.json")).expect("parse scene.json");
    let tables = schema["tables"].as_array().expect("tables array");
    let pos = |name: &str| {
        tables
            .iter()
            .position(|row| row["name"].as_str() == Some(name))
            .unwrap_or_else(|| panic!("missing table {name}"))
    };
    assert_eq!(pos("DocumentTitle"), 42);
    assert_eq!(pos("ColourScope"), 43);
    assert_eq!(pos("VectorPaint"), 44);
    assert_eq!(pos("ScrollExtent"), 45);
    assert_eq!(pos("GlyphLines"), 46);
    assert_eq!(pos("PointerTarget"), 50);
    assert_eq!(pos("DragOffer"), 51);
    assert_eq!(pos("DropTarget"), 52);
    assert_eq!(pos("PressCue"), 53);
    assert_eq!(pos("ForegroundBlur"), 54);
    assert_eq!(pos("ScrollEdge"), 55);
    assert_eq!(pos("Refresh"), 56);
    assert_eq!(pos("PressFeedback"), 57);
    assert_eq!(pos("KeyframeAnim"), 58);
    assert_eq!(pos("LinearGradient"), 59);
    assert_eq!(pos("TextSelection"), 60);
    assert_eq!(pos("KeyboardHints"), 61);
    assert_eq!(pos("ScrollPlacement"), 62);
    assert_eq!(pos("BorderPattern"), 63);
    assert_eq!(pos("SystemBars"), 64);
    assert_eq!(pos("ScrollPolicy"), 65);
    assert_eq!(pos("ViewMargins"), 66);
    assert_eq!(pos("ControllerMargins"), 67);
    assert_eq!(pos("ScrollPosition"), 68);
    assert_eq!(pos("MarkdownRuns"), 69);
    assert_eq!(pos("AudioPlayback"), 70);
    assert_eq!(pos("ColourRoles"), 71);

    let first_sparse = tables
        .iter()
        .position(|row| row["sparse_extension"] == true)
        .expect("sparse extension table");
    assert!(pos("Refresh") < first_sparse, "Refresh must precede sparse_extension tables");

    // Every generated catalogue subset keeps exact base discriminants for tables prior to Refresh.
    for images in [false, true] {
        for native in [false, true] {
            for admission in [false, true] {
                for vectors in [false, true] {
                    for tier2_text in [false, true] {
                        let keep = |row: &serde_json::Value| match row["feature"].as_str() {
                            Some("images") => images,
                            Some("native") => native,
                            Some("admission") => admission && native,
                            Some("vectors") => vectors && images,
                            Some("tier2_text") => tier2_text,
                            Some("sdui") => false,
                            _ => row["sparse_extension"] != true,
                        };
                        let with_refresh: Vec<&str> = tables
                            .iter()
                            .filter(|row| keep(row))
                            .map(|row| row["name"].as_str().unwrap())
                            .collect();
                        let without_refresh: Vec<&str> = tables
                            .iter()
                            .filter(|row| keep(row) && row["name"] != "Refresh")
                            .map(|row| row["name"].as_str().unwrap())
                            .collect();
                        for name in [
                            "DocumentTitle",
                            "ColourScope",
                            "VectorPaint",
                            "GlyphLines",
                            "ScrollExtent",
                            "PointerTarget",
                            "DragOffer",
                            "DropTarget",
                            "PressCue",
                            "ForegroundBlur",
                            "ScrollEdge",
                        ] {
                            assert_eq!(
                                with_refresh.iter().position(|&n| n == name),
                                without_refresh.iter().position(|&n| n == name),
                                "{name} shifted in catalogue (images={images}, native={native}, admission={admission}, vectors={vectors}, tier2_text={tier2_text})"
                            );
                        }
                    }
                }
            }
        }
    }
    #[cfg(exact_native)]
    assert_eq!(Table::Refresh as u32, Table::ScrollEdge as u32 + 1);
}

#[test]
fn an_unknown_scroll_report_axis_is_refused() {
    let (_, result) = change(&row_a(), &row_x(), |revision| {
        revision.scroll_extents.push(ScrollExtent::new(4, 220., 40., 0, 3));
    });
    let error = result.unwrap_err();
    assert!(error.contains("ScrollExtent.report_axis outside 0..=2"), "{error}");
}

#[cfg(exact_native)]
#[test]
fn a_placement_outside_its_kinds_or_with_an_infinite_total_is_refused() {
    let mut with_valid = row_a();
    let delta = ScrollPlacement::new(4, 2, 1, 1, 3, -35.);
    with_valid.sides.scroll_placements.insert(4, (delta, String::new()));
    let (_, ok) = change(&row_a(), &with_valid, |_| {});
    assert_eq!(ok, Ok(()));
    for (row, field) in [
        (ScrollPlacement::new(4, 2, 1, 2, 0, 0.), "ScrollPlacement.kind outside 0..=1"),
        (ScrollPlacement::new(4, 2, 1, 1, 3, f32::NAN), "ScrollPlacement.total must be finite"),
    ] {
        let (consumer, refused) = change(&row_a(), &row_x(), |c| c.scroll_placements.push(row));
        let err = refused.unwrap_err();
        assert!(err.contains(field), "unexpected error: {err}");
        assert_eq!((consumer.header.revision, consumer.tables()), (1, row_a()));
    }
}

#[cfg(exact_native)]
#[test]
fn refresh_flags_outside_valid_bitmask_are_refused() {
    let mut with_valid = row_a();
    with_valid.sides.refreshes.insert(4, (Refresh::new(4, 0b11), String::new()));
    let (_, ok) = change(&row_a(), &with_valid, |_| {});
    assert_eq!(ok, Ok(()));

    let (consumer, refused) = change(&row_a(), &row_x(), |c| {
        c.refreshes.push(Refresh::new(4, 0x102));
    });
    let err = refused.unwrap_err();
    assert!(err.contains("Refresh.flags outside 0..=3"), "unexpected error: {err}");
    assert_eq!((consumer.header.revision, consumer.tables()), (1, row_a()));
}

fn result_name(t: &Tables) -> (String, String) {
    let mut producer = Producer::new(1, 1).unwrap();
    let mut scene = Snapshot::default();
    scene.apply(&producer.next(t.clone()).unwrap().unwrap()).unwrap();
    (scene.name(1).unwrap(), scene.content_name(1).unwrap())
}

#[test]
fn seeded_highlight_boundaries_do_not_change_a_links_name() {
    let mut t = tables(&[
        (1, 1, &[2, 5], ""),
        (2, 1, &[3, 4], ""),
        (3, 1, &[], "A"),
        (4, 1, &[], "lps"),
        (5, 1, &[6, 7], ""),
        (6, 1, &[8], ""),
        (8, 1, &[], "E"),
        (7, 1, &[], "urope"),
    ]);
    t.items[0].node.kind = Kind::Pressable as u32;
    t.sides.roles.insert(1, (Authored::new(1, Role::Link as u32, 0, 0), String::new()));
    for item in &mut t.items[1..] {
        item.node.kind = Kind::Text as u32;
    }
    assert_eq!(result_name(&t), ("Alps Europe".into(), "Alps Europe".into()));

    // Moving the words into separate paragraphs must restore the boundary.
    t.items[1].node.kind = Kind::Box as u32;
    assert_eq!(result_name(&t).0, "A lps Europe");
    t.sides.labels.insert(1, (Label::new(1), "Open".into()));
    assert_eq!(result_name(&t), ("Open".into(), "Open".into()));
}

#[test]
fn seeded_inline_speech_replaces_a_subtree_once_and_skips_hidden_runs() {
    let mut t = tables(&[
        (1, 1, &[2, 3, 5, 7, 8], ""),
        (2, 1, &[], "Park "),
        (3, 1, &[4], ""),
        (4, 1, &[], "decoration"),
        (5, 1, &[6], ""),
        (6, 1, &[], "🌲"),
        (7, 1, &[], "!"),
        (8, 1, &[], "?"),
    ]);
    for item in &mut t.items {
        item.node.kind = Kind::Text as u32;
    }
    t.sides.roles.insert(3, (Authored::new(3, Role::Text as u32, state::HIDDEN, 0), String::new()));
    t.sides.labels.insert(5, (Label::new(5), "tree".into()));
    t.items.last_mut().unwrap().node.flags |= flag::AUTHOREDINERT;
    assert_eq!(result_name(&t), ("Park tree!".into(), "Park tree!?".into()));
    t.sides.roles.clear();
    t.sides.labels.clear();
    assert_eq!(result_name(&t).0, "Park decoration🌲!");
}
