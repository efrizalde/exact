//! Unit and W1 seeded-fault tests for `row_pairs::collect_from_revision` (LLP 1251.000).
//! Compiled into both `exact-scene` and `exact-scene-images`.
use crate::row_pairs::{collect_from_revision, collect_from_revision_measured, PairSeed};
use crate::{
    flag, Acknowledgement, Authored, Item, Kind, Node, Producer, Replace, Role, Sides, Tables,
};
use core::cell::Cell;

fn node_item(id: u32, gen: u32, kind: Kind, flags: u32, children: &[u32]) -> Item {
    Item {
        node: Node::new(id, gen, kind as u32, flags, 0., 0., 100., 32.),
        children: children.to_vec(),
    }
}

fn mark_listitem(sides: &mut Sides, id: u32) {
    sides
        .roles
        .insert(u64::from(id), (Authored::new(id, Role::Listitem as u32, 0, 0), String::new()));
}

fn push_card_row(
    items: &mut Vec<Item>,
    sides: &mut Sides,
    base: u32,
    gen: u32,
    extra_flag: u32,
) -> u32 {
    let root = base;
    let btn = base + 1;
    let title = base + 2;
    let detail = base + 3;
    mark_listitem(sides, root);
    items.push(node_item(root, gen, Kind::Box, 0, &[btn]));
    items.push(node_item(btn, gen, Kind::Box, flag::PRESSABLE | extra_flag, &[title, detail]));
    items.push(node_item(title, gen, Kind::Text, 0, &[]));
    items.push(node_item(detail, gen, Kind::Text, 0, &[]));
    root
}

fn push_header_row(items: &mut Vec<Item>, sides: &mut Sides, base: u32, gen: u32) -> u32 {
    let root = base;
    let heading = base + 1;
    mark_listitem(sides, root);
    items.push(node_item(root, gen, Kind::Box, 0, &[heading]));
    items.push(node_item(heading, gen, Kind::Text, 0, &[]));
    root
}

fn push_field_row(items: &mut Vec<Item>, sides: &mut Sides, base: u32, gen: u32) -> u32 {
    let root = base;
    let input = base + 1;
    mark_listitem(sides, root);
    items.push(node_item(root, gen, Kind::Box, 0, &[input]));
    items.push(node_item(input, gen, Kind::Field, flag::EDITABLE, &[]));
    root
}

fn push_spacer(items: &mut Vec<Item>, id: u32, gen: u32) -> u32 {
    // Spacers have no `Role::Listitem` authored row.
    items.push(node_item(id, gen, Kind::Box, 0, &[]));
    id
}

/// Two-column `ProductCard`-shaped row where each card optionally has a `compare` sale text
/// leaf inside its `Price` row (`left_sale`, `right_sale`).
fn push_shop_two_card_row(
    items: &mut Vec<Item>,
    sides: &mut Sides,
    base: u32,
    gen: u32,
    left_sale: bool,
    right_sale: bool,
) -> u32 {
    let root = base;
    let row_box = base + 1;
    let l_btn = base + 2;
    let l_img = base + 3;
    let l_title = base + 4;
    let l_price_row = base + 5;
    let l_price = base + 6;
    let l_compare = base + 7;
    let r_btn = base + 8;
    let r_img = base + 9;
    let r_title = base + 10;
    let r_price_row = base + 11;
    let r_price = base + 12;
    let r_compare = base + 13;

    mark_listitem(sides, root);
    items.push(node_item(root, gen, Kind::Box, 0, &[row_box]));
    items.push(node_item(row_box, gen, Kind::Box, 0, &[l_btn, r_btn]));

    items.push(node_item(l_btn, gen, Kind::Box, flag::PRESSABLE, &[l_img, l_title, l_price_row]));
    items.push(node_item(l_img, gen, Kind::Box, 0, &[]));
    items.push(node_item(l_title, gen, Kind::Text, 0, &[]));
    if left_sale {
        items.push(node_item(l_price_row, gen, Kind::Box, 0, &[l_price, l_compare]));
        items.push(node_item(l_price, gen, Kind::Text, 0, &[]));
        items.push(node_item(l_compare, gen, Kind::Text, 0, &[]));
    } else {
        items.push(node_item(l_price_row, gen, Kind::Box, 0, &[l_price]));
        items.push(node_item(l_price, gen, Kind::Text, 0, &[]));
    }

    items.push(node_item(r_btn, gen, Kind::Box, flag::PRESSABLE, &[r_img, r_title, r_price_row]));
    items.push(node_item(r_img, gen, Kind::Box, 0, &[]));
    items.push(node_item(r_title, gen, Kind::Text, 0, &[]));
    if right_sale {
        items.push(node_item(r_price_row, gen, Kind::Box, 0, &[r_price, r_compare]));
        items.push(node_item(r_price, gen, Kind::Text, 0, &[]));
        items.push(node_item(r_compare, gen, Kind::Text, 0, &[]));
    } else {
        items.push(node_item(r_price_row, gen, Kind::Box, 0, &[r_price]));
        items.push(node_item(r_price, gen, Kind::Text, 0, &[]));
    }

    root
}

fn push_spinner_row(items: &mut Vec<Item>, sides: &mut Sides, base: u32, gen: u32) -> u32 {
    let root = base;
    let wrap = base + 1;
    let prog = base + 2;
    mark_listitem(sides, root);
    items.push(node_item(root, gen, Kind::Box, 0, &[wrap]));
    items.push(node_item(wrap, gen, Kind::Box, 0, &[prog]));
    items.push(node_item(prog, gen, Kind::Progress, 0, &[]));
    root
}

fn push_error_row(items: &mut Vec<Item>, sides: &mut Sides, base: u32, gen: u32) -> u32 {
    let root = base;
    let col = base + 1;
    let msg = base + 2;
    let retry = base + 3;
    let retry_text = base + 4;
    mark_listitem(sides, root);
    items.push(node_item(root, gen, Kind::Box, 0, &[col]));
    items.push(node_item(col, gen, Kind::Box, 0, &[msg, retry]));
    items.push(node_item(msg, gen, Kind::Text, 0, &[]));
    items.push(node_item(retry, gen, Kind::Box, flag::PRESSABLE, &[retry_text]));
    items.push(node_item(retry_text, gen, Kind::Text, 0, &[]));
    root
}

fn list_scene(
    list_id: u32,
    build_children: impl FnOnce(&mut Vec<Item>, &mut Sides) -> Vec<u32>,
) -> Tables {
    let mut sides = Sides::default();
    let mut child_items = Vec::new();
    let kids = build_children(&mut child_items, &mut sides);
    let mut items = Vec::with_capacity(child_items.len() + 1);
    items.push(node_item(list_id, 1, Kind::Box, flag::SCROLLS, &kids));
    items.extend(child_items);
    Tables { roots: vec![list_id], items, sides }
}

fn make_delta(initial: Tables, next: Tables) -> (Tables, crate::Revision) {
    let mut producer = Producer::new(1, 1).unwrap();
    let whole = producer.walked(initial).unwrap().unwrap();
    producer.acknowledge(&Acknowledgement::new(1, whole.header.revision, 1)).unwrap();
    let delta = producer.walked(next).unwrap().unwrap();
    let held = producer.acknowledged_tables().unwrap().clone();
    (held, delta)
}

#[test]
fn single_row_scroll_and_full_window_swap_pair_one_to_one_without_spacers() {
    let initial = list_scene(1, |items, sides| {
        vec![
            push_spacer(items, 10, 1),
            push_card_row(items, sides, 100, 1, 0),
            push_card_row(items, sides, 110, 1, 0),
            push_spacer(items, 11, 1),
        ]
    });
    let next = list_scene(1, |items, sides| {
        vec![
            push_spacer(items, 12, 1),
            push_card_row(items, sides, 110, 1, 0),
            push_card_row(items, sides, 120, 1, 0),
            push_spacer(items, 11, 1),
        ]
    });
    let (held, rev) = make_delta(initial, next);
    let pairs = collect_from_revision(&held, &rev, &[1], None);
    assert_eq!(pairs, vec![Replace::new(120, 100)]);

    // Full-window swap (20 rows replaced by 20 new rows).
    let full_a = list_scene(1, |items, sides| {
        (0..20).map(|i| push_card_row(items, sides, 1000 + i * 10, 1, 0)).collect()
    });
    let full_b = list_scene(1, |items, sides| {
        (0..20).map(|i| push_card_row(items, sides, 2000 + i * 10, 1, 0)).collect()
    });
    let (held_full, rev_full) = make_delta(full_a, full_b);
    let full_pairs = collect_from_revision(&held_full, &rev_full, &[1], None);
    assert_eq!(full_pairs.len(), 20);
    for i in 0..20u32 {
        assert_eq!(full_pairs[i as usize], Replace::new(2000 + i * 10, 1000 + i * 10));
    }
}

#[test]
fn moving_a_held_node_into_a_list_does_not_recycle_a_departing_row_over_it() {
    let build = |row| {
        list_scene(1, |items, sides| {
            mark_listitem(sides, row);
            items.push(node_item(row, 1, Kind::Box, 0, &[]));
            vec![row]
        })
    };
    let mut old = build(100);
    old.roots.push(200);
    old.items.push(node_item(200, 1, Kind::Box, 0, &[]));
    let (held, rev) = make_delta(old, build(200));
    assert!(rev.nodes.iter().any(|n| n.node == 200));
    assert!(rev.roles.iter().any(|r| r.node == 200));
    let positions = [(1, 0), (100, 1), (200, 2)];
    assert!(collect_from_revision(&held, &rev, &[1], None).is_empty());
    assert!(collect_from_revision(&held, &rev, &[1], Some(&positions)).is_empty());
    let index = |id| held.items.iter().position(|i| i.node.node == id);
    assert!(crate::row_pairs::collect_indexed(&held, &rev, &[1], &index).is_empty());
}

#[test]
fn generation_only_in_place_replacement_without_parent_record_still_pairs() {
    // Row 100 keeps its numeric ID and bumps generation 1 -> 2; list parent 1 keeps child
    // list `[100]` unchanged, so `rev.nodes` does NOT contain node 1.
    let initial = list_scene(1, |items, sides| vec![push_card_row(items, sides, 100, 1, 0)]);
    let next = list_scene(1, |items, sides| vec![push_card_row(items, sides, 100, 2, 0)]);
    let (held, rev) = make_delta(initial, next);
    assert!(
        !rev.nodes.iter().any(|n| n.node == 1),
        "parent 1 should not be upserted when child IDs are unchanged"
    );
    let pairs = collect_from_revision(&held, &rev, &[1], None);
    assert_eq!(pairs, vec![Replace::new(100, 100)]);
    let index = |id| held.items.iter().position(|i| i.node.node == id);
    assert_eq!(crate::row_pairs::collect_indexed(&held, &rev, &[1], &index), pairs);
}

#[test]
fn heterogeneous_archetypes_and_symmetric_shop_conditional_leaf_variants() {
    // Pass 1 pairs exact archetypes (header -> header, card -> card).
    // Pass 2 pairs symmetric `(sale, regular) <-> (regular, sale)` and `(regular, regular) -> (sale, sale)`
    // ProductCard rows while NEVER pairing ProductCard against Spinner or Error rows.
    let initial = list_scene(1, |items, sides| {
        vec![
            push_header_row(items, sides, 100, 1),
            push_shop_two_card_row(items, sides, 200, 1, true, false), // (sale, regular)
            push_shop_two_card_row(items, sides, 300, 1, false, false), // (regular, regular)
            push_spinner_row(items, sides, 400, 1),
        ]
    });
    let next = list_scene(1, |items, sides| {
        vec![
            push_shop_two_card_row(items, sides, 500, 1, false, true), // (regular, sale) -> pairs 200
            push_header_row(items, sides, 600, 1),                     // exact header -> pairs 100
            push_shop_two_card_row(items, sides, 700, 1, true, true),  // (sale, sale) -> pairs 300
            push_error_row(items, sides, 800, 1), // must NOT pair 400 (spinner)
        ]
    });
    let (held, rev) = make_delta(initial, next);
    let pairs = collect_from_revision(&held, &rev, &[1], None);
    assert_eq!(
        pairs,
        vec![
            Replace::new(600, 100), // Pass 1 exact header match
            Replace::new(500, 200), // Pass 2 symmetric (sale, regular) <-> (regular, sale)
            Replace::new(700, 300), // Pass 2 (regular, regular) <-> (sale, sale)
        ]
    );

    // W1 seed: BareRootPass2 erroneously pairs the Spinner (400) with Error (800).
    let seeded =
        collect_from_revision_measured(&held, &rev, &[1], None, PairSeed::BareRootPass2, None);
    assert!(
        seeded.contains(&Replace::new(800, 400)),
        "BareRootPass2 seed must mispair unrelated Spinner/Error rows: {seeded:?}"
    );
}

#[test]
fn field_rows_spacers_whole_revisions_and_refusals_emit_zero_pairs_with_w1_seeds() {
    // 1. Field exclusion + W1 AllowFields seed.
    let field_a = list_scene(1, |items, sides| vec![push_field_row(items, sides, 100, 1)]);
    let field_b = list_scene(1, |items, sides| vec![push_field_row(items, sides, 200, 1)]);
    let (held_f, rev_f) = make_delta(field_a, field_b);
    assert!(collect_from_revision(&held_f, &rev_f, &[1], None).is_empty());
    let seeded_f =
        collect_from_revision_measured(&held_f, &rev_f, &[1], None, PairSeed::AllowFields, None);
    assert_eq!(seeded_f, vec![Replace::new(200, 100)], "AllowFields seed must be caught");

    // 2. Spacer exclusion + W1 SkipRoleFilter seed.
    let space_a = list_scene(1, |items, _sides| vec![push_spacer(items, 50, 1)]);
    let space_b = list_scene(1, |items, _sides| vec![push_spacer(items, 60, 1)]);
    let (held_s, rev_s) = make_delta(space_a, space_b);
    assert!(collect_from_revision(&held_s, &rev_s, &[1], None).is_empty());
    let seeded_s =
        collect_from_revision_measured(&held_s, &rev_s, &[1], None, PairSeed::SkipRoleFilter, None);
    assert_eq!(seeded_s, vec![Replace::new(60, 50)], "SkipRoleFilter seed must be caught");

    // 3. Focusable tier promotion + W1 IgnoreFocusableTier seed.
    let foc_a =
        list_scene(1, |items, sides| vec![push_card_row(items, sides, 100, 1, flag::FOCUSABLE)]);
    let foc_b = list_scene(1, |items, sides| vec![push_card_row(items, sides, 200, 1, 0)]);
    let (held_foc, rev_foc) = make_delta(foc_a, foc_b);
    assert!(
        collect_from_revision(&held_foc, &rev_foc, &[1], None).is_empty(),
        "focusable vs non-focusable box tiers must not pair"
    );
    let seeded_foc = collect_from_revision_measured(
        &held_foc,
        &rev_foc,
        &[1],
        None,
        PairSeed::IgnoreFocusableTier,
        None,
    );
    assert_eq!(seeded_foc, vec![Replace::new(200, 100)], "IgnoreFocusableTier seed must be caught");

    // 4. Whole revision and post-refusal recovery emit 0 pairs.
    let mut producer = Producer::new(1, 1).unwrap();
    let t1 = list_scene(1, |items, sides| vec![push_card_row(items, sides, 100, 1, 0)]);
    let t2 = list_scene(1, |items, sides| vec![push_card_row(items, sides, 200, 1, 0)]);
    let whole1 = producer.walked(t1.clone()).unwrap().unwrap();
    assert_eq!(whole1.header.whole, 1);
    assert!(collect_from_revision(&t1, &whole1, &[1], None).is_empty());
    producer.acknowledge(&Acknowledgement::new(1, whole1.header.revision, 1)).unwrap();
    let _in_flight = producer.walked(t2.clone()).unwrap().unwrap();
    producer.refused();
    let recovery = producer.walked(t2).unwrap().unwrap();
    assert_eq!(recovery.header.whole, 1);
    assert!(producer.acknowledged_tables().is_none());
    assert!(collect_from_revision(&t1, &recovery, &[1], None).is_empty());
}

#[test]
fn coalesced_in_flight_producer_drain_pairs_against_acknowledged_base() {
    let mut producer = Producer::new(1, 1).unwrap();
    let t1 = list_scene(1, |items, sides| vec![push_card_row(items, sides, 100, 1, 0)]);
    let t2 = list_scene(1, |items, sides| vec![push_card_row(items, sides, 200, 1, 0)]);
    let t3 = list_scene(1, |items, sides| vec![push_card_row(items, sides, 300, 1, 0)]);
    let t4 = list_scene(1, |items, sides| vec![push_card_row(items, sides, 400, 1, 0)]);

    let r1 = producer.walked(t1).unwrap().unwrap();
    producer.acknowledge(&Acknowledgement::new(1, r1.header.revision, 1)).unwrap();

    // Publish r2 (in flight), then offer t3 and t4 while r2 is still in flight.
    let r2 = producer.walked(t2).unwrap().unwrap();
    assert!(producer.walked(t3).unwrap().is_none());
    assert!(producer.walked(t4).unwrap().is_none());

    // Acknowledge r2: Producer drains t4 against newly acknowledged t2.
    producer.acknowledge(&Acknowledgement::new(1, r2.header.revision, 1)).unwrap();
    let coalesced = producer.take().unwrap();
    let held = producer.acknowledged_tables().unwrap();
    let pairs = collect_from_revision(held, &coalesced, &[1], None);
    // Must pair 400 against 200 (the acknowledged base), never intermediate 300.
    assert_eq!(pairs, vec![Replace::new(400, 200)]);
}

#[test]
fn untouched_sibling_windows_incur_constant_held_visits_with_indexed_positions() {
    let build = |extra_windows: u32, swapped: bool| {
        let mut sides = Sides::default();
        let mut items = Vec::new();
        let mut roots = Vec::new();
        let mut list_parents = Vec::new();

        // Window 0 (the only window that swaps 1 row).
        let w0_id = 1u32;
        let row_base = if swapped { 200 } else { 100 };
        let mut w0_items = Vec::new();
        let w0_row = push_card_row(&mut w0_items, &mut sides, row_base, 1, 0);
        items.push(node_item(w0_id, 1, Kind::Box, flag::SCROLLS, &[w0_row]));
        items.extend(w0_items);
        roots.push(w0_id);
        list_parents.push(w0_id);

        // Untouched sibling windows, each with 10 card rows.
        for w in 0..extra_windows {
            let wid = 10 + w;
            let mut kids = Vec::new();
            let mut w_items = Vec::new();
            for r in 0..10u32 {
                let base = 10_000 + w * 1_000 + r * 10;
                kids.push(push_card_row(&mut w_items, &mut sides, base, 1, 0));
            }
            items.push(node_item(wid, 1, Kind::Box, flag::SCROLLS, &kids));
            items.extend(w_items);
            roots.push(wid);
            list_parents.push(wid);
        }
        (Tables { roots, items, sides }, list_parents)
    };

    let measure = |extra_windows: u32| {
        let (a, list_parents) = build(extra_windows, false);
        let (b, _) = build(extra_windows, true);
        let (held, rev) = make_delta(a, b);
        // A sorted position slice and a live index must visit the same window.
        let mut held_pos: Vec<(u32, usize)> = held
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                item.node.node == 1
                    || rev.removals.iter().any(|r| {
                        r.table == crate::Table::Node as u32 && r.key as u32 == item.node.node
                    })
            })
            .map(|(i, item)| (item.node.node, i))
            .collect();
        held_pos.sort_unstable_by_key(|&(id, _)| id);

        let visits = Cell::new(0usize);
        let pairs = collect_from_revision_measured(
            &held,
            &rev,
            &list_parents,
            Some(&held_pos),
            PairSeed::None,
            Some(&visits),
        );
        assert_eq!(pairs, vec![Replace::new(200, 100)]);
        let lookups = Cell::new(0usize);
        let indexed = crate::row_pairs::collect_indexed(&held, &rev, &list_parents, &|id| {
            lookups.set(lookups.get() + 1);
            held_pos.binary_search_by_key(&id, |&(n, _)| n).ok().map(|i| held_pos[i].1)
        });
        assert_eq!(indexed, pairs);
        assert_eq!(lookups.get(), 3, "only the list and the two row roots");
        visits.get()
    };

    let visits_1 = measure(1);
    let visits_20 = measure(20);
    assert_eq!(
        visits_1, visits_20,
        "untouched sibling windows must not increase held visits ({visits_1} vs {visits_20})"
    );
}

#[test]
fn only_appkit_pairs_wrappers_around_native_leaves() {
    for position in 0..3 {
        let build = |base: u32| {
            list_scene(1, |items, sides| {
                let mut kinds = [Kind::Box, Kind::Box, Kind::Text];
                kinds[position] = Kind::NativeView;
                mark_listitem(sides, base);
                if position == 0 {
                    items.push(node_item(base, 1, kinds[0], 0, &[]));
                    return vec![base];
                }
                items.push(node_item(base, 1, kinds[0], 0, &[base + 1]));
                items.push(node_item(base + 1, 1, kinds[1], 0, &[base + 2]));
                items.push(node_item(base + 2, 1, kinds[2], 0, &[]));
                vec![base]
            })
        };
        let (held, rev) = make_delta(build(100), build(200));
        let pairs = collect_from_revision(&held, &rev, &[1], None);
        if cfg!(exact_host_appkit) && position == 2 {
            assert_eq!(pairs, vec![Replace::new(200, 100)]);
        } else {
            assert!(pairs.is_empty());
        }
    }
}

#[test]
fn video_canvas_and_webview_rows_never_pair() {
    for kind in [Kind::Video, Kind::Canvas, Kind::WebView] {
        let build = |base: u32| {
            let mut sides = Sides::default();
            let mut items = Vec::new();
            let root = base;
            let leaf = base + 1;
            mark_listitem(&mut sides, root);
            items.push(node_item(1, 1, Kind::Box, flag::SCROLLS, &[root]));
            items.push(node_item(root, 1, Kind::Box, 0, &[leaf]));
            items.push(node_item(leaf, 1, kind, 0, &[]));
            Tables { roots: vec![1], items, sides }
        };
        let (held, rev) = make_delta(build(100), build(200));
        let pairs = collect_from_revision(&held, &rev, &[1], None);
        assert!(pairs.is_empty(), "rows containing {kind:?} must never pair, got {pairs:?}");
    }
}
