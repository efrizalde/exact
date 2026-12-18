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
                        definite_block: db,
                        ignore_preferred_inline_size: b0.is_some(),
                        ignore_inline_bounds: db.is_some(),
                    };
                    let packed = CompactIntrinsicKey::pack(solver, input);
                    assert_eq!(packed.unpack_input(), input);
                }
            }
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
