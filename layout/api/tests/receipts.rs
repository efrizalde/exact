use exact_layout::*;
fn node(index: u32) -> NodeKey {
    NodeKey {
        index,
        generation: 1,
    }
}
fn point(x: i32) -> LayoutPoint {
    LayoutPoint {
        x: LayoutUnit::from_raw(x),
        ..Default::default()
    }
}
fn add(a: &FragmentArena, i: u32, width: i32, children: &[(FragmentId, i32)]) -> FragmentId {
    a.insert(Fragment {
        node: node(i),
        size: LayoutSize {
            width: LayoutUnit::from_raw(width),
            ..Default::default()
        },
        children: children
            .iter()
            .map(|&(fragment, x)| PlacedChild {
                fragment,
                offset: point(x),
            })
            .collect(),
        ..Default::default()
    })
}
fn diff(a: &FragmentArena, old: Option<FragmentId>, new: FragmentId) -> (LayoutReceipt, u32) {
    let mut job = ReceiptDiffJob::new(a, old, new);
    assert_eq!(job.step(&mut Budget::new(0)), None);
    for slices in 1..10000 {
        let mut b = Budget::new(1);
        if let Some(r) = job.step(&mut b) {
            return (r, slices);
        }
        assert_eq!(b.spent, 1)
    }
    panic!("diff did not finish")
}
fn transition(a: &FragmentArena, scene: &mut SceneModel, root: FragmentId) -> LayoutReceipt {
    let (receipt, _) = diff(a, scene.root, root);
    apply_receipt(scene, &receipt).unwrap();
    assert_eq!(*scene, fresh_walk(a, root));
    receipt
}
#[test]
fn cached_root_return_removal_and_same_offset_reorder_refuse_seeded_receipts() {
    let a = FragmentArena::default();
    let first = add(&a, 1, 1, &[]);
    let second = add(&a, 2, 2, &[]);
    let third = add(&a, 3, 3, &[]);
    let root_a = add(&a, 0, 100, &[(first, 0), (second, 0), (third, 8)]);
    let root_b = add(&a, 0, 90, &[(second, 0), (first, 12)]);
    let mut scene = SceneModel::default();
    transition(&a, &mut scene, root_a);
    let b = transition(&a, &mut scene, root_b);
    for seed in 0..3 {
        let mut faulty = b.clone();
        faulty.ops.retain(|op| {
            !matches!(
                (seed, op),
                (0, ReceiptOp::Replace { .. })
                    | (1, ReceiptOp::Remove { .. })
                    | (2, ReceiptOp::Reorder { .. })
            )
        });
        let mut old = fresh_walk(&a, root_a);
        apply_receipt(&mut old, &faulty).unwrap();
        assert_ne!(old, scene, "seed {seed}");
    }
    let back = transition(&a, &mut scene, root_a);
    let skipped = LayoutReceipt {
        ops: vec![],
        ..back.clone()
    };
    let mut old = fresh_walk(&a, root_b);
    apply_receipt(&mut old, &skipped).unwrap();
    assert_ne!(old, scene);
    assert_eq!(apply_receipt(&mut scene, &back), Err(SnapshotRequired));
    assert!(diff(&a, Some(root_a), root_a).0.ops.is_empty());
}
#[test]
fn reparented_subtrees_keep_local_descendant_placements() {
    let arena = FragmentArena::default();
    let leaf = add(&arena, 3, 1, &[]);
    let moved = add(&arena, 4, 1, &[(leaf, 7)]);
    let p = add(&arena, 1, 1, &[(moved, 4)]);
    let q = add(&arena, 2, 1, &[]);
    let root = add(&arena, 0, 1, &[(p, 0), (q, 0)]);
    let p2 = add(&arena, 1, 1, &[]);
    let q2 = add(&arena, 2, 1, &[(moved, 4)]);
    let change = add(&arena, 0, 1, &[(p2, 0), (q2, 0)]);
    let mut scene = fresh_walk(&arena, root);
    let receipt = transition(&arena, &mut scene, change);
    assert!(
        matches!(receipt.ops.as_slice(),[ReceiptOp::Replace{key:(k,0),parent:Some((dest,0)),..}] if *k==node(4)&&*dest==node(2))
    );
}
#[test]
fn receipt_chunks_skip_unchanged_entries_and_slice_long_lists() {
    let a = FragmentArena::default();
    let children: ChildList = (0..4097)
        .map(|i| PlacedChild {
            fragment: add(&a, i + 1, 1, &[]),
            offset: point(i as i32),
        })
        .collect();
    let root = a.insert(Fragment {
        children: children.clone(),
        ..Default::default()
    });
    let mut moved = *children.get(4000).unwrap();
    moved.offset = point(-40);
    let mut list = children.clone();
    list.replace(&a, 4000, moved);
    let changed = a.insert(Fragment {
        children: list,
        ..Default::default()
    });
    let (small, cost) = diff(&a, Some(root), changed);
    assert_eq!(cost, 1);
    assert_eq!(small.ops.len(), 1);
    let rebuilt = a.insert(Fragment {
        children: children.iter().copied().collect(),
        ..Default::default()
    });
    let (same, cost) = diff(&a, Some(root), rebuilt);
    assert!(same.ops.is_empty());
    assert_eq!(cost, 4097u32.div_ceil(256));
    let mut scene = fresh_walk(&a, root);
    apply_receipt(&mut scene, &small).unwrap();
    assert_eq!(scene, fresh_walk(&a, changed));
}
#[test]
fn transitions_compare_with_independent_walk_over_many_edits() {
    let a = FragmentArena::default();
    let leaves: Vec<_> = (1..60).map(|i| add(&a, i, 1, &[])).collect();
    let mut scene = SceneModel::default();
    let mut seed = 23u32;
    for _ in 0..80 {
        let mut parents = [vec![], vec![], vec![]];
        for &id in &leaves {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            if seed >> 28 != 0 {
                parents[((seed >> 19) % 3) as usize].push((id, (seed % 4) as i32))
            }
        }
        for p in &mut parents {
            if seed & 1 == 0 {
                p.reverse()
            }
        }
        let p = add(&a, 100, 1, &parents[0]);
        let q = add(&a, 101, 1, &parents[1]);
        if seed & 2 == 0 {
            parents[2].push((q, 4))
        }
        let r = add(&a, 102, 1, &parents[2]);
        let mut top = vec![(p, 0), (r, 0)];
        if seed & 2 != 0 {
            top.push((q, 2))
        }
        let root = add(&a, 0, 1, &top);
        transition(&a, &mut scene, root);
    }
}

#[test]
fn unchanged_subtree_moving_under_a_new_wrapper_is_pruned() {
    let a = FragmentArena::default();
    let leaf = add(&a, 7, 1, &[]);
    let subtree = add(&a, 2, 1, &[(leaf, 0)]);
    let old_wrapper = add(&a, 100, 1, &[(subtree, 11)]);
    let old = add(&a, 0, 1, &[(old_wrapper, 0)]);
    let new_wrapper = add(&a, 200, 1, &[(subtree, 15)]);
    let new = add(&a, 0, 1, &[(new_wrapper, 0)]);
    let mut scene = fresh_walk(&a, old);
    let r = transition(&a, &mut scene, new);
    assert_eq!(r.ops.len(), 3);
    assert!(r
        .ops
        .iter()
        .any(|op| matches!(op,ReceiptOp::Replace{key:(k,0),..} if k.index==2)));
}

#[test]
fn appended_and_removed_subtrees_match_fresh_walk_across_chunk_and_direct_paths() {
    let a = FragmentArena::default();
    let keep_leaf = add(&a, 10, 40, &[]);
    let keep = add(&a, 1, 100, &[(keep_leaf, 4)]);
    let base = add(&a, 0, 200, &[(keep, 0)]);

    let mut sub_children = Vec::new();
    for i in 0..96u32 {
        let l1 = add(&a, 100 + i * 3 + 1, 20 + i as i32, &[]);
        let l2 = add(&a, 100 + i * 3 + 2, 12, &[]);
        let row = add(&a, 100 + i * 3, 80, &[(l1, 0), (l2, 24)]);
        sub_children.push((row, (i * 10) as i32));
    }
    let overlay = add(&a, 50, 180, &sub_children);
    let with_overlay = add(&a, 0, 200, &[(keep, 0), (overlay, 8)]);

    for (from, to) in [(base, with_overlay), (with_overlay, base)] {
        let (chunked, slices) = diff(&a, Some(from), to);
        let mut ample = Budget::new(u32::MAX);
        let direct = ReceiptDiffJob::new(&a, Some(from), to)
            .step(&mut ample)
            .unwrap();
        assert_eq!(direct, chunked);
        assert_eq!(direct.ops.len(), 289);
        assert!(ample.spent < slices);
        let mut scene = fresh_walk(&a, from);
        apply_receipt(&mut scene, &direct).unwrap();
        assert_eq!(scene, fresh_walk(&a, to));
    }
}

#[test]
fn a_partly_spent_diff_still_collects_one_chunk_per_charge() {
    let arena = FragmentArena::default();
    let mut children: Vec<_> = (1..=64 * 256 + 1)
        .map(|i| (add(&arena, i, 1, &[]), 0))
        .collect();
    let old = add(&arena, 0, 100, &children);
    for (_, offset) in &mut children {
        *offset = 1;
    }
    let new = add(&arena, 0, 100, &children);
    let mut job = ReceiptDiffJob::new(&arena, Some(old), new);
    assert!(job.step(&mut Budget::new(64)).is_none());
    // One visit remains, followed by a charge for each full chunk of 128 moves.
    for _ in 0..128 {
        assert!(job.step(&mut Budget::new(1)).is_none());
    }
    let receipt = job.step(&mut Budget::new(1)).unwrap();
    assert_eq!(receipt.ops.len(), children.len());
}

#[test]
fn rotating_siblings_and_removing_one_charges_stale_edges_by_visit() {
    let arena = FragmentArena::default();
    let mut children: Vec<_> = (1..=513).map(|i| (add(&arena, i, 1, &[]), 0)).collect();
    let old = add(&arena, 0, 100, &children);
    children.remove(0);
    children.rotate_left(256);
    let new = add(&arena, 0, 100, &children);
    let (receipt, slices) = diff(&arena, Some(old), new);
    let mut scene = fresh_walk(&arena, old);
    apply_receipt(&mut scene, &receipt).unwrap();
    assert_eq!(scene, fresh_walk(&arena, new));
    assert!(slices <= 10, "{slices} slices for 513 siblings");
}
