use super::*;

#[test]
fn compact_intrinsic_key_round_trips_all_solvers_and_extremes() {
    let solvers = [
        crate::Solver::Block,
        crate::Solver::Flex,
        crate::Solver::Grid,
        crate::Solver::Table,
        crate::Solver::Sticky,
        crate::Solver::Columns,
        crate::Solver::Shapes,
        crate::Solver::Balance,
    ];
    let extremes = [
        None,
        Some(LayoutUnit::from_raw(i32::MIN)),
        Some(LayoutUnit::ZERO),
        Some(LayoutUnit::from_raw(i32::MAX)),
    ];
    for solver in solvers {
        for b0 in extremes {
            for b1 in extremes {
                for db in extremes {
                    let input = IntrinsicInput {
                        writing: Writing {
                            mode: WritingMode::VerticalRl,
                            direction: Direction::Rtl,
                        },
                        epoch: Epoch(42),
                        env: EnvRevision(7),
                        percent_basis: [b0, b1],
                        orthogonal_flow: b1.is_some(),
                        stretch_fit: [None; 2],
                        definite_block: db,
                        ignore_preferred_inline_size: b0.is_some(),
                        ignore_inline_bounds: db.is_some(),
                    };
                    for stretch_fit in [[None; 2], [b1, db]] {
                        let input = IntrinsicInput {
                            stretch_fit,
                            ..input
                        };
                        let packed = CompactIntrinsicKey::pack(solver, input);
                        assert_eq!(packed.unpack_input(), input);
                        assert!(packed.matches(solver, input));
                    }
                }
            }
        }
    }
}

#[test]
fn intrinsic_cache_distinguishes_stretch_room_at_the_same_percentage_basis() {
    use crate::Solver::{Flex, Grid};
    let arena = FragmentArena::default();
    let mut cache = NodeCache::new(&arena, NodeKey::default());
    let length = |v| Some(LayoutUnit::from_raw(v));
    let rooms = [
        [None; 2],
        [length(140), None],
        [length(180), None],
        [None, length(140)],
    ];
    let question = |stretch_fit, definite_block| IntrinsicInput {
        epoch: Epoch(7),
        percent_basis: [length(200); 2],
        stretch_fit,
        definite_block,
        ..Default::default()
    };
    let blocks = [None, length(30)];
    for block in blocks {
        let answer = |i| MinMaxSizes {
            max_content: LayoutUnit::from_raw(120 + 40 * i as i32),
            ..Default::default()
        };
        for (i, room) in rooms.into_iter().enumerate() {
            assert_eq!(cache.intrinsic(Grid, question(room, block)), None);
            cache.store_intrinsic(Grid, question(room, block), answer(i));
        }
        for (i, room) in rooms.into_iter().enumerate() {
            assert_eq!(
                cache.intrinsic(Grid, question(room, block)),
                Some(answer(i))
            );
            assert_eq!(cache.intrinsic(Flex, question(room, block)), None);
        }
    }
    cache.evict_older_epochs(Epoch(8));
    for block in blocks {
        for room in rooms {
            assert_eq!(cache.intrinsic(Grid, question(room, block)), None);
        }
    }
}

#[test]
fn compact_node_cache_keeps_four_way_lru_and_single_slot_fast_paths() {
    for start in [0, (1 << 28) - 2, u32::MAX - 5] {
        check_node_cache(start);
    }
}

fn check_node_cache(start: u32) {
    let arena = FragmentArena::default();
    arena.store.borrow_mut().spaces = SpaceInterner::starting_at(start);
    let node = NodeKey {
        index: 1,
        generation: 1,
    };
    let mut cache = NodeCache::new(&arena, node);
    let mk_frag = |w: i32| {
        let mut cs = ConstraintSpace::default();
        cs.available[0] = Available::Definite(LayoutUnit::from_raw(w));
        let space = arena.intern_space(&cs, &SubtreeDeps::default());
        let id = arena.insert(Fragment {
            node,
            key: (space, Epoch(1)),
            ..Fragment::default()
        });
        arena.release_space(space);
        (space, id)
    };
    let (s0, m0) = mk_frag(100);
    cache.store(crate::Solver::Flex, CacheKind::Measure, m0);
    assert!(cache.overflow.as_deref().is_some_and(|o| o.full.is_none()));
    assert_eq!(
        cache.lookup(crate::Solver::Flex, CacheKind::Measure, (s0, Epoch(1))),
        Some((m0, HeightProof::Unproved))
    );
    let mut ms = vec![(s0, m0)];
    for w in 101..105 {
        let (s, id) = mk_frag(w);
        cache.store(crate::Solver::Flex, CacheKind::Measure, id);
        ms.push((s, id));
    }
    assert!(cache
        .lookup(crate::Solver::Flex, CacheKind::Measure, (s0, Epoch(1)))
        .is_none());
    for &(s, id) in &ms[1..] {
        assert_eq!(
            cache.lookup(crate::Solver::Flex, CacheKind::Measure, (s, Epoch(1))),
            Some((id, HeightProof::Unproved))
        );
    }
    let mk_key = |e: u64| IntrinsicInput {
        epoch: Epoch(e),
        ..IntrinsicInput::default()
    };
    let sz = |v: i32| MinMaxSizes {
        min_content: LayoutUnit::from_raw(v),
        max_content: LayoutUnit::from_raw(v * 2),
    };
    cache.store_intrinsic(crate::Solver::Flex, mk_key(1), sz(10));
    assert!(cache
        .intrinsics
        .as_deref()
        .is_some_and(|i| i.overflow.is_none()));
    for e in 2..=5 {
        cache.store_intrinsic(crate::Solver::Flex, mk_key(e), sz(e as i32 * 10));
    }
    assert_eq!(cache.intrinsic(crate::Solver::Flex, mk_key(1)), None);
    for e in 2..=5 {
        assert_eq!(
            cache.intrinsic(crate::Solver::Flex, mk_key(e)),
            Some(sz(e as i32 * 10))
        );
    }
    for (_, id) in ms {
        arena.release(id);
    }
}

#[test]
fn rollback_frees_the_speculative_slot_without_evicting_a_live_offer() {
    check_rollback_slots([None; 2]);
    check_rollback_slots([Some(LayoutUnit::from_raw(140)), None]);
}

fn check_rollback_slots(stretch_fit: [Option<LayoutUnit>; 2]) {
    use crate::Solver;
    let arena = FragmentArena::default();
    let mut cache = NodeCache::new(&arena, NodeKey::default());
    let input = |epoch| IntrinsicInput {
        epoch,
        stretch_fit,
        ..Default::default()
    };
    let store = |cache: &mut NodeCache, solver, epoch| {
        let id = arena.insert(Fragment {
            key: (SpaceId(0), epoch),
            ..Fragment::default()
        });
        for kind in [CacheKind::Layout, CacheKind::Measure] {
            cache.store(solver, kind, id);
        }
        arena.release(id);
        cache.store_intrinsic(solver, input(epoch), MinMaxSizes::default());
    };
    let solvers = [Solver::Block, Solver::Grid, Solver::Flex, Solver::Table];
    for solver in solvers[..3].iter().copied() {
        store(&mut cache, solver, Epoch(1));
    }
    store(&mut cache, Solver::Block, Epoch(2));
    cache.evict_epochs(Epoch(1), core::cmp::Ordering::Greater);
    store(&mut cache, Solver::Table, Epoch(1));
    for solver in solvers {
        for kind in [CacheKind::Layout, CacheKind::Measure] {
            assert!(
                cache.lookup(solver, kind, (SpaceId(0), Epoch(1))).is_some(),
                "{solver:?} {kind:?}"
            );
            assert!(cache.lookup(solver, kind, (SpaceId(0), Epoch(2))).is_none());
        }
        assert!(cache.intrinsic(solver, input(Epoch(1))).is_some());
        assert!(cache.intrinsic(solver, input(Epoch(2))).is_none());
    }
    drop(cache);
    arena.release_queue().drain(usize::MAX);
    assert_eq!(arena.fragment_count(), 0);
}
