//! Count the records read by a fixed navigation or geometry edit as the held scene grows.
use super::apply_tests::node_item;
use super::*;
use std::time::Instant;

const SIZES: [u32; 3] = [100, 1_000, 8_000];
#[cfg(exact_native)]
const SELECT_TOP_READS: usize = 4;

fn assert_growth(counts: [usize; 3], bound: usize) -> Refusal {
    if counts.iter().any(|&count| count > bound) {
        return Err(format!("counts {counts:?} exceed bound {bound}"));
    }
    if counts[1..].iter().any(|&count| count != counts[0]) {
        return Err(format!("counts {counts:?} vary with retained size"));
    }
    Ok(())
}

fn header(revision: u64, whole: u32) -> Header {
    Header {
        schema: SCHEMA,
        session: 1,
        generation: 1,
        revision,
        base: revision - 1,
        whole,
        ..Header::default()
    }
}

fn apply_edit(
    base: &Snapshot,
    delta: &Revision,
    seed: ApplySeed,
) -> (Snapshot, crate::apply_work::Work) {
    let mut scene = base.clone();
    scene.reset_work();
    let start = Instant::now();
    scene.apply_seeded(delta, seed).unwrap();
    let work = scene.work.finish();
    println!("{} nodes, {seed:?}: {work:?} in {:?}", base.items.len(), start.elapsed());
    (scene, work)
}

#[test]
fn navigation_url_and_first_inert_edits_read_only_changed_rows() {
    #[cfg(exact_native)]
    let selections = [false, true];
    #[cfg(not(exact_native))]
    let selections = [false];
    for selected in selections {
        let mut urls = [0; 3];
        let mut inert = [0; 3];
        let mut outlet = [0; 3];
        let mut seeded_outlet = [0; 3];
        let mut seeded_urls = [0; 3];
        let mut seeded_inert = [0; 3];
        #[cfg(exact_native)]
        let (mut select_top, mut seeded_select) = ([0; 3], [0; 3]);
        for (i, visits) in SIZES.into_iter().enumerate() {
            let root = node_item(1, 1, 0., 0, (2..2 + visits).collect());
            let leaves: Vec<_> =
                (2..2 + visits).map(|id| node_item(id, 1, 0., 0, vec![])).collect();
            let mut sides = Sides::default();
            for id in 2..2 + visits {
                let mut entry =
                    Entry::new(u64::from(id), id, 1, id, Presentation::Push as u32, 0, 0, 0);
                #[cfg(exact_native)]
                {
                    entry.presented_stack = u32::from(selected);
                }
                #[cfg(not(exact_native))]
                let _ = (&mut entry, selected);
                sides.entries.insert(entry.visit, (entry, format!("/visit/{id}")));
            }
            let items: Vec<_> = std::iter::once(&root).chain(&leaves).collect();
            let whole = encode(header(1, 1), &[1], &items, &sides, vec![]).unwrap();
            let mut base = Snapshot::default();
            base.apply(&whole).unwrap();
            assert_eq!(base.sides.entries.len(), visits as usize);
            let visit = u64::from(visits + 1);
            let mut url = Sides::default();
            url.entries.insert(visit, (sides.entries[&visit].0, "/new".into()));
            let url = encode(header(2, 0), &[1], &[], &url, vec![]).unwrap();
            // Toggle a leaf so the delta carries neither the root's child list nor any entry.
            let mut leaf = leaves.last().unwrap().clone();
            leaf.node.flags = flag::AUTHOREDINERT;
            let toggle = encode(header(2, 0), &[1], &[&leaf], &Sides::default(), vec![]).unwrap();
            assert!(!base.inert(leaf.node.node));
            let (after_url, work) = apply_edit(&base, &url, ApplySeed::None);
            urls[i] = work.entry_reads;
            assert_eq!(after_url.sides.entries[&visit].1, "/new");
            assert_eq!(
                (after_url.covered, after_url.modals),
                (base.covered.clone(), base.modals.clone())
            );
            let (after_inert, work) = apply_edit(&base, &toggle, ApplySeed::None);
            inert[i] = work.entry_reads;
            assert!(after_inert.inert(leaf.node.node));
            assert_eq!(after_inert.covered, base.covered);
            let mut rows = Sides::default();
            let mut former_top = sides.entries[&visit].0;
            former_top.order = 0;
            rows.entries.insert(visit, (former_top, "/moved".into()));
            let reorder = encode(header(2, 0), &[1], &[], &rows, vec![]).unwrap();
            let (after_order, work) = apply_edit(&base, &reorder, ApplySeed::None);
            outlet[i] = work.entry_reads;
            assert!(after_order.navigation_covered(visit as u32));
            assert!(!after_order.navigation_covered(visit as u32 - 1));
            assert_eq!(after_order.covered.len(), visits as usize - 1);
            seeded_outlet[i] =
                apply_edit(&base, &reorder, ApplySeed::RebuildCoverage).1.entry_reads;
            // Select the visible top: a tab appears, and every other entry stays covered.
            #[cfg(exact_native)]
            if !selected {
                let mut chosen = sides.entries[&visit].clone();
                chosen.0.presented_stack = 1;
                let mut rows = Sides::default();
                rows.entries.insert(visit, chosen);
                let select = encode(header(2, 0), &[1], &[], &rows, vec![]).unwrap();
                let (after_select, work) = apply_edit(&base, &select, ApplySeed::None);
                select_top[i] = work.entry_reads;
                assert_eq!(
                    (&after_select.covered, &after_select.modals),
                    (&base.covered, &base.modals)
                );
                seeded_select[i] =
                    apply_edit(&base, &select, ApplySeed::RebuildCoverage).1.entry_reads;
            }
            seeded_urls[i] = apply_edit(&base, &url, ApplySeed::RebuildCoverage).1.entry_reads;
            seeded_inert[i] = apply_edit(&base, &toggle, ApplySeed::RebuildCoverage).1.entry_reads;
        }
        // One incoming entry validation and one held shape read. No entry work for a flag edit.
        assert_growth(urls, 2).unwrap();
        assert_eq!(urls, [2; 3], "the counter records both URL entry reads");
        assert_growth(inert, 0).unwrap();
        // A changed stack top can read its departing and newly exposed entries.
        #[cfg(any(not(target_os = "ios"), exact_native))]
        {
            assert_growth(outlet, 4).unwrap();
            let refusal = assert_growth(seeded_outlet, 4).unwrap_err();
            assert!(refusal.contains("exceed bound"));
            println!("outlet rebuild refused: {refusal}");
        }
        // Selecting the visible top reads the changed row twice (validation and shape), then
        // the two outlet tops the mode change reevaluates.
        #[cfg(exact_native)]
        if !selected {
            assert_growth(select_top, SELECT_TOP_READS).unwrap();
            let refusal = assert_growth(seeded_select, SELECT_TOP_READS).unwrap_err();
            assert!(refusal.contains("exceed bound"));
            println!("selection rebuild refused: {refusal}");
        }
        let url_refusal = assert_growth(seeded_urls, 2).unwrap_err();
        let inert_refusal = assert_growth(seeded_inert, 0).unwrap_err();
        assert!(url_refusal.contains("exceed bound") && inert_refusal.contains("exceed bound"));
        println!("rebuilt coverage refused: {url_refusal}; {inert_refusal}");
    }
}

#[test]
fn a_leaf_frame_edit_does_not_read_its_ancestor_chain() {
    let (mut actual, mut seeded) = ([0; 3], [0; 3]);
    for (i, depth) in SIZES.into_iter().enumerate() {
        let mut base = Snapshot { header: header(1, 1), roots: vec![1], ..Snapshot::default() };
        for id in 1..=depth {
            let children = if id < depth { vec![id + 1] } else { vec![] };
            base.put_item(node_item(id, 1, 0., 0, children));
            if id > 1 {
                base.parents.insert(id, id - 1);
            }
        }
        assert_eq!(base.items.len(), depth as usize);
        let leaf = node_item(depth, 1, 19., 0, vec![]);
        let delta = encode(header(2, 0), &[1], &[&leaf], &Sides::default(), vec![]).unwrap();
        let (after, work) = apply_edit(&base, &delta, ApplySeed::None);
        assert_eq!((after.item(depth), after.parent(depth)), (Some(&leaf), Some(depth - 1)));
        assert_eq!(after.parents, base.parents);
        actual[i] = work.parent_reads;
        seeded[i] = apply_edit(&base, &delta, ApplySeed::WalkUnchangedParents).1.parent_reads;
    }
    assert_growth(actual, 0).unwrap();
    let refusal = assert_growth(seeded, 0).unwrap_err();
    assert!(refusal.contains("exceed bound"));
    println!("ancestor walk refused: {refusal}");
}

#[test]
fn appending_a_leaf_does_not_read_its_ancestor_chain() {
    let mut appended = [0; 3];
    for (i, depth) in SIZES.into_iter().enumerate() {
        let mut base = Snapshot { header: header(1, 1), roots: vec![1], ..Snapshot::default() };
        for id in 1..=depth {
            let children = if id < depth { vec![id + 1] } else { vec![] };
            base.put_item(node_item(id, 1, 0., 0, children));
            if id > 1 {
                base.parents.insert(id, id - 1);
            }
        }
        let last = node_item(depth, 1, 0., 0, vec![depth + 1]);
        let leaf = node_item(depth + 1, 1, 0., 0, vec![]);
        let append =
            encode(header(2, 0), &[1], &[&last, &leaf], &Sides::default(), vec![]).unwrap();
        let (after, work) = apply_edit(&base, &append, ApplySeed::None);
        assert_eq!((after.parent(depth + 1), after.item(depth)), (Some(depth), Some(&last)));
        appended[i] = work.parent_reads;
    }
    assert_growth(appended, 4).unwrap();

    let (mut writes, mut seeded) = ([0; 3], [0; 3]);
    let (mut lookups, mut repeated) = ([0; 3], [0; 3]);
    for (i, width) in SIZES.into_iter().enumerate() {
        let mut base = Snapshot { header: header(1, 1), roots: vec![1], ..Snapshot::default() };
        base.put_item(node_item(1, 1, 0., 0, (2..=width).collect()));
        for id in 2..=width {
            base.put_item(node_item(id, 1, 0., 0, vec![]));
            base.parents.insert(id, 1);
        }
        let list = node_item(1, 1, 0., 0, (2..=width + 1).collect());
        let leaf = node_item(width + 1, 1, 0., 0, vec![]);
        let append =
            encode(header(2, 0), &[1], &[&list, &leaf], &Sides::default(), vec![]).unwrap();
        let (after, work) = apply_edit(&base, &append, ApplySeed::None);
        let (walk, extra) = apply_edit(&base, &append, ApplySeed::WalkUnchangedParents);
        assert_eq!(after.parents, walk.parents);
        assert_eq!(after.parent(width + 1), Some(1));
        writes[i] = work.parent_writes;
        seeded[i] = extra.parent_writes;
        lookups[i] = work.parent_reads;
        repeated[i] = extra.parent_reads;
    }
    assert_growth(lookups, 1).unwrap();
    assert!(assert_growth(repeated, 1).unwrap_err().contains("exceed bound"));
    assert_growth(writes, 1).unwrap();
    assert!(assert_growth(seeded, 1).unwrap_err().contains("exceed bound"));
}

#[test]
fn an_insertion_reuses_both_ends_of_the_held_list() {
    for width in SIZES {
        let children: Vec<_> = (2..=width).collect();
        let mut base = Snapshot { header: header(1, 1), roots: vec![1], ..Snapshot::default() };
        base.put_item(node_item(1, 1, 0., 0, children.clone()));
        for &id in &children {
            base.put_item(node_item(id, 1, 0., 0, vec![]));
            base.parents.insert(id, 1);
        }
        for at in [0, children.len() / 2, children.len()] {
            let mut next = children.clone();
            next.insert(at, width + 1);
            let list = node_item(1, 1, 0., 0, next);
            let leaf = node_item(width + 1, 1, 0., 0, vec![]);
            let delta =
                encode(header(2, 0), &[1], &[&list, &leaf], &Sides::default(), vec![]).unwrap();
            let (after, work) = apply_edit(&base, &delta, ApplySeed::None);
            let (full, extra) = apply_edit(&base, &delta, ApplySeed::WalkUnchangedParents);
            assert_eq!(after.tables(), full.tables());
            assert_eq!(after.parents, full.parents);
            assert_eq!(work.listings, 2);
            assert!(extra.listings > width as usize);
        }
    }
}

#[test]
fn nested_list_rows_share_the_walk_to_the_root() {
    let mut reads = [0; 3];
    for (i, depth) in SIZES.into_iter().enumerate() {
        let mut base = Snapshot { header: header(1, 1), roots: vec![1], ..Snapshot::default() };
        for id in 1..=depth {
            let children = if id < depth { vec![id + 1] } else { vec![] };
            base.put_item(node_item(id, 1, 0., 0, children));
            if id > 1 {
                base.parents.insert(id, id - 1);
            }
        }
        let rows = (1..=32).map(|i| depth + i * 2);
        let mut items = vec![node_item(depth, 1, 0., 0, rows.clone().collect())];
        for row in rows {
            items.push(node_item(row, 1, 0., 0, vec![row + 1]));
            items.push(node_item(row + 1, 1, 0., 0, vec![]));
        }
        let delta = encode(
            header(2, 0),
            &[1],
            &items.iter().collect::<Vec<_>>(),
            &Sides::default(),
            vec![],
        )
        .unwrap();
        let (after, work) = apply_edit(&base, &delta, ApplySeed::None);
        let (walk, extra) = apply_edit(&base, &delta, ApplySeed::WalkUnchangedParents);
        assert_eq!(after.parents, walk.parents);
        assert_eq!(after.tables(), walk.tables());
        reads[i] = work.parent_reads;
        assert!(extra.parent_reads > depth as usize);
    }
    assert_growth(reads, 100).unwrap();
}

#[test]
fn moving_a_root_under_its_grandchild_refuses_the_first_live_node() {
    let leaf = node_item(1, 1, 0., 0, vec![]);
    let root = node_item(2, 1, 0., 0, vec![1, 3]);
    let middle = node_item(3, 1, 0., 0, vec![4]);
    let tip = node_item(4, 1, 0., 0, vec![]);
    let other = node_item(5, 1, 0., 0, vec![]);
    let whole = encode(
        header(1, 1),
        &[2, 5],
        &[&root, &leaf, &middle, &tip, &other],
        &Sides::default(),
        vec![],
    )
    .unwrap();
    let mut base = Snapshot::default();
    base.apply(&whole).unwrap();

    let moved = node_item(2, 1, 0., 0, vec![3]);
    let parent = node_item(4, 1, 0., 0, vec![2]);
    let removed = vec![Removal::new(leaf.node.key(), Table::Node as u32)];
    let delta = encode(header(2, 0), &[5], &[&parent, &moved], &Sides::default(), removed).unwrap();
    for seed in [ApplySeed::CloneReference, ApplySeed::None] {
        let mut scene = base.clone();
        let result = scene.apply_seeded(&delta, seed);
        assert_eq!(result.unwrap_err(), "node 2 is its own ancestor; publish one tree");
        assert_eq!(scene.tables(), base.tables());
        assert_eq!(scene.parents, base.parents);
        assert_eq!(scene.header, base.header);
    }
}

#[test]
fn retiring_runs_skip_membership_searches_without_erasing_holes() {
    for end in [361, u32::MAX] {
        let start = end - 359;
        let hole = start + 174;
        for gap in [false, true] {
            let mut snapshot = Snapshot::default();
            // Include both ends, a possible survivor between them and an outsider.
            for node in [start - 1, start, hole, end] {
                let label = Label { node, ..Label::default() };
                snapshot.sides.labels.insert(node.into(), (label, format!("label {node}")));
            }
            let gone: Ids = (start..=end).filter(|&node| !gap || node != hole).collect();
            let mut reference = snapshot.sides.labels.clone();
            for id in &gone {
                reference.remove(&u64::from(*id));
            }
            snapshot.reset_work();
            assert_eq!(snapshot.sides.remove_nodes(&gone), 4);
            assert_eq!(snapshot.sides.labels, reference);
            let searches = snapshot.work.finish().retirement_searches;
            assert_eq!(searches, if gap { 4 } else { 0 });
        }
    }
}

#[test]
fn retiring_a_list_checks_only_the_rows_of_a_sparse_table() {
    let (mut reads, mut seeded) = ([0; 3], [0; 3]);
    for (i, width) in SIZES.into_iter().enumerate() {
        let mut base = Snapshot { header: header(1, 1), roots: vec![1], ..Snapshot::default() };
        base.put_item(node_item(1, 1, 0., 0, (2..=width).collect()));
        for id in 2..=width {
            base.put_item(node_item(id, 1, 0., 0, vec![]));
            base.parents.insert(id, 1);
        }
        for node in [2, width / 2, width] {
            let label = Label { node, ..Label::default() };
            base.sides.labels.insert(node.into(), (label, format!("row {node}")));
        }
        // One key returns at a new generation. Its old label still leaves.
        let root = node_item(1, 1, 0., 0, vec![2, width]);
        let new = node_item(2, 2, 0., 0, vec![]);
        let removed = (2..width)
            .map(|id| Removal::new(base.item(id).unwrap().node.key(), Table::Node as u32))
            .collect();
        let delta = encode(header(2, 0), &[1], &[&root, &new], &Sides::default(), removed).unwrap();
        let mut refused = delta.clone();
        refused.removals.push(Removal::new(2, Table::Label as u32));
        let mut unchanged = base.clone();
        assert!(unchanged.apply(&refused).is_err());
        assert_eq!(unchanged.tables(), base.tables());

        let (after, work) = apply_edit(&base, &delta, ApplySeed::None);
        let (reference, extra) = apply_edit(&base, &delta, ApplySeed::CloneReference);
        assert_eq!(after.tables(), reference.tables());
        assert_eq!(after.sides.labels.len(), 1);
        assert_eq!(after.sides.labels[&u64::from(width)].1, format!("row {width}"));
        assert_eq!(after.item(2), Some(&new));
        assert_eq!(work.retirement_searches, 0);
        reads[i] = work.side_rows;
        seeded[i] = extra.side_rows;
    }
    assert_eq!(reads, [3; 3]);
    assert!(assert_growth(seeded, 3).unwrap_err().contains("exceed bound"));
}

#[test]
fn sheet_boundary_survives_the_first_and_last_inert_flag() {
    let mut root = node_item(1, 1, 0., 0, vec![2, 3]);
    let sheet = node_item(2, 1, 0., flag::PRESSABLE, vec![]);
    let push = node_item(3, 1, 0., flag::PRESSABLE, vec![]);
    let mut sides = Sides::default();
    sides
        .entries
        .insert(1, (Entry::new(1, 2, 1, 1, Presentation::Sheet as u32, 0, 0, 0), "/sheet".into()));
    let whole = encode(header(1, 1), &[1], &[&root, &sheet, &push], &sides, vec![]).unwrap();
    let mut live = Snapshot::default();
    live.apply(&whole).unwrap();
    assert_eq!(live.reading_order(), [1, 2, 3]);
    for (revision, flags, expected) in [(2, flag::AUTHOREDINERT, &[2][..]), (3, 0, &[1, 2, 3][..])]
    {
        root.node.flags = flags;
        let delta = encode(header(revision, 0), &[1], &[&root], &Sides::default(), vec![]).unwrap();
        let (after, work) = apply_edit(&live, &delta, ApplySeed::None);
        assert_eq!(work.entry_reads, 0);
        assert_eq!(work.parent_reads, 0);
        assert_eq!(after.reading_order(), expected);
        assert!(!after.inert(2));
        live = after;
    }
}

/// Removing an outlet with the `k` visits in it, their content nodes and the visits themselves,
/// tests each referring visit against the change's entry removals by one search: `2k` (each
/// visit names the outlet and its content node). A scan of the removal list per visit is
/// refused at 100, 1,000 and 8,000 visits.
#[test]
fn removing_an_outlet_with_its_visits_searches_each_removal_once() {
    let (mut probes, mut scanned) = ([0; 3], [0; 3]);
    for (i, visits) in SIZES.into_iter().enumerate() {
        let contents: Vec<u32> = (3..3 + visits).collect();
        let root = node_item(1, 1, 0., 0, vec![2]);
        let outlet = node_item(2, 1, 0., 0, contents.clone());
        let leaves: Vec<_> = contents.iter().map(|&id| node_item(id, 1, 0., 0, vec![])).collect();
        let mut sides = Sides::default();
        for &id in &contents {
            let entry = Entry::new(u64::from(id), id, 2, id, Presentation::Push as u32, 0, 0, 0);
            sides.entries.insert(entry.visit, (entry, format!("/visit/{id}")));
        }
        let items: Vec<_> = [&root, &outlet].into_iter().chain(&leaves).collect();
        let whole = encode(header(1, 1), &[1], &items, &sides, vec![]).unwrap();
        let mut base = Snapshot::default();
        base.apply(&whole).unwrap();
        let mut removals = vec![Removal::new(outlet.node.key(), Table::Node as u32)];
        for leaf in &leaves {
            removals.push(Removal::new(leaf.node.key(), Table::Node as u32));
            removals.push(Removal::new(u64::from(leaf.node.node), Table::Entry as u32));
        }
        let bare = node_item(1, 1, 0., 0, vec![]);
        let delta = encode(header(2, 0), &[1], &[&bare], &Sides::default(), removals).unwrap();
        let (after, work) = apply_edit(&base, &delta, ApplySeed::None);
        assert!(after.sides.entries.is_empty() && after.items.len() == 1);
        probes[i] = work.removal_probes;
        scanned[i] = apply_edit(&base, &delta, ApplySeed::ScanRemovals).1.removal_probes;
    }
    println!("removal probes {probes:?}; scanned {scanned:?}");
    let bounds = SIZES.map(|visits| 2 * visits as usize);
    assert_eq!(probes, bounds, "one search per referring visit");
    for (count, bound) in scanned.into_iter().zip(bounds) {
        assert!(count > bound, "the scan seed stayed within {bound}: {scanned:?}");
    }
}

/// The core iOS catalogue keeps no entry index. There, removing one leaf that no entry names
/// reads every held entry (`n`), and a stack-top change recomputes coverage from every entry
/// (about `3n` reads). The bound it should meet is the index's: no read for the leaf and four
/// for the top, at every size.
#[test]
#[ignore = "states the core iOS fallback's present cost against the bound it should meet"]
fn core_ios_fallback_reads_follow_the_change() {
    let (mut scans, mut covers) = ([0; 3], [0; 3]);
    for (i, visits) in SIZES.into_iter().enumerate() {
        let unnamed = 2 + visits;
        let mut base = Snapshot::default();
        for id in 2..2 + visits {
            let entry = Entry::new(u64::from(id), id, 1, id, Presentation::Push as u32, 0, 0, 0);
            base.sides.entries.insert(entry.visit, (entry, format!("/visit/{id}")));
        }
        let gone = GoneSet::from_sorted(vec![unnamed]);
        base.reset_work();
        assert_eq!(base.held_unbound(&gone, &Upserts::default(), |_| true), None);
        scans[i] = base.work.finish().entry_reads;
        let top = u64::from(1 + visits);
        base.sides.entries.get_mut(&top).unwrap().0.order = 0;
        base.reset_work();
        base.cover_reference();
        covers[i] = base.work.finish().entry_reads;
    }
    println!("core iOS fallback: dangling scan {scans:?}, coverage {covers:?}");
    let scan = assert_growth(scans, 0);
    let cover = assert_growth(covers, 4);
    assert!(scan.is_ok() && cover.is_ok(), "{scan:?}; {cover:?}");
}

#[test]
fn small_sorted_patch_keeps_unedited_chunks_and_node_capacity() {
    for width in [256, 2048] {
        let mut base = Snapshot { header: header(1, 1), roots: vec![1], ..Snapshot::default() };
        base.put_item(node_item(1, 1, 0., 0, (2..=width).collect()));
        let mut changes = Sides::default();
        let mut frames = Vec::new();
        for node in 2..=width {
            base.parents.insert(node, 1);
            base.put_item(node_item(node, 1, 0., 0, vec![]));
            let text = Text { node, ..Default::default() };
            base.sides.texts.insert(node.into(), (text, "old".into()));
            if node < 19 {
                changes.texts.insert(node.into(), (text, "new".into()));
                frames.push(node_item(node, 1, 1., 0, vec![]));
            }
        }
        let items: Vec<_> = frames.iter().collect();
        let delta = encode(header(2, 0), &[1], &items, &changes, vec![]).unwrap();
        let mut scene = base.clone();
        let capacity = scene.items.dense.capacity();
        scene.apply(&delta).unwrap();
        assert_eq!(base.row::<Text>(2).unwrap().1, "old");
        assert_eq!(scene.row::<Text>(2).unwrap().1, "new");
        assert_eq!(scene.item(17).unwrap().node.y, 1.);
        let detached = base
            .sides
            .texts
            .iter()
            .zip(&scene.sides.texts)
            .filter(|((_, old), (_, new))| !std::ptr::eq(*old, *new))
            .count();
        // All edits fit in the first 64-row chunk. No nodes were added.
        assert_eq!((detached, scene.items.dense.capacity()), (64, capacity));
    }
}

#[test]
fn retiring_whole_chunks_skips_individual_membership_tests() {
    let mut scene = Snapshot::default();
    for node in 1..=192 {
        scene
            .sides
            .labels
            .insert(node.into(), (Label { node, ..Default::default() }, String::new()));
    }
    let gone = (1..=64).chain(129..=260).collect();
    scene.reset_work();
    scene.sides.remove_nodes(&gone);
    assert!(scene.sides.labels.keys().copied().eq(65..=128));
    assert_eq!(scene.work.finish().retirement_searches, 0);
}

#[test]
fn scattered_departures_probe_only_the_five_removed_keys() {
    for width in [512, 4096] {
        let mut scene = Snapshot::default();
        for node in 1..=width {
            let row = Label { node, ..Default::default() };
            scene.sides.labels.insert(node.into(), (row, String::new()));
        }
        let gone = [1, 65, 129, 193, width].into_iter().collect();
        scene.reset_work();
        assert_eq!(scene.sides.remove_nodes(&gone), 5);
        assert!(scene
            .sides
            .labels
            .keys()
            .copied()
            .eq((1..=width).filter(|id| !gone.contains(id)).map(u64::from)));
        assert_eq!(scene.work.finish().retirement_searches, 0);
    }
}
