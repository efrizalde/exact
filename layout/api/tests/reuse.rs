use exact_layout::*;
fn u(v: i32) -> LayoutUnit {
    LayoutUnit::from_raw(v)
}
#[test]
fn a_new_turn_raises_ancestors_even_when_a_sibling_had_the_largest_epoch() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, BoxStyle::default());
    let left = tree.insert(Some(root), BoxStyle::default());
    let right = tree.insert(Some(root), BoxStyle::default());
    for _ in 0..2 {
        tree.begin_turn();
    }
    tree.touch(right);
    for _ in 2..9 {
        tree.begin_turn();
    }
    tree.touch(left);
    assert_eq!((tree.epoch(left), tree.epoch(right)), (Epoch(9), Epoch(2)));
    let arena = FragmentArena::default();
    let mut cache = NodeCache::new(&arena, root);
    let id = arena.insert(Fragment {
        node: root,
        key: (SpaceId(0), tree.epoch(root)),
        ..Default::default()
    });
    cache.store(Solver::Block, CacheKind::Layout, id);
    tree.begin_turn();
    tree.set_text(right, "edited".into());
    assert_eq!(tree.epoch(root), Epoch(10));
    assert!(cache
        .lookup(
            Solver::Block,
            CacheKind::Layout,
            (SpaceId(0), tree.epoch(root))
        )
        .is_none());
    let sibling_epoch = tree.epoch(left);
    tree.touch(right);
    assert_eq!(tree.epoch(left), sibling_epoch);
}
#[test]
fn removing_dependencies_and_reparenting_updates_only_the_ancestor_counts() {
    let mut tree = SimpleTree::default();
    let calc = tree.calc.insert(CalcExpression {
        px: 4.,
        fraction: 0.5,
        ..Default::default()
    });
    let style = BoxStyle {
        size: [LengthValue::Percent(0.2), LengthValue::Calc(calc)],
        resolved_deps: SubtreeDeps {
            viewport: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    let root = tree.insert(None, BoxStyle::default());
    let parent = tree.insert(Some(root), BoxStyle::default());
    let a = tree.insert(Some(root), style.clone());
    let b = tree.insert(Some(parent), style);
    assert_eq!(tree.deps(root).calc, [0, 2]);
    tree.begin_turn();
    tree.set_style(a, BoxStyle::default());
    assert_eq!(tree.deps(root).percentage, [1, 0]);
    tree.reparent(b, root, 0);
    assert_eq!(tree.deps(parent), &SubtreeDeps::default());
    assert_eq!(tree.deps(root).viewport, 1);
    tree.remove(b);
    assert_eq!(tree.deps(root), &SubtreeDeps::default());
    let reused = tree.insert(None, BoxStyle::default());
    assert_eq!(b.index, reused.index);
    assert_ne!(b.generation, reused.generation);
    assert!(!tree.contains(b));
}
#[test]
fn intrinsic_content_and_preferred_sizes_have_distinct_keys() {
    for (solver, display) in [(Solver::Flex, Display::Flex), (Solver::Grid, Display::Grid)] {
        let style = BoxStyle {
            position: Position::Absolute,
            display,
            size: [
                LengthValue::Keyword(SizeKeyword::MaxContent),
                LengthValue::Px(40.),
            ],
            aspect_ratio: Some(AspectRatio::new(2., 1.)),
            ..Default::default()
        };
        let key = |style: &BoxStyle, ignore_preferred_inline_size| {
            IntrinsicInput {
                ignore_preferred_inline_size,
                ignore_inline_bounds: true,
                ..Default::default()
            }
            .normalize_for(
                solver,
                &SubtreeDeps::default(),
                SubtreeHints::default(),
                style,
                false,
            )
        };
        let in_flow = BoxStyle {
            display,
            size: style.size,
            ..Default::default()
        };
        for child in [style, in_flow] {
            assert_ne!(key(&child, true), key(&child, false));
        }
    }
}

#[test]
fn block_measurements_keep_the_offer_that_can_stretch_a_line_or_track() {
    let key = |height, measure| {
        ConstraintSpace {
            available: [Available::MaxContent, Available::Definite(u(height))],
            ignore_own_size: [false, measure],
            ..Default::default()
        }
        .normalize(&SubtreeDeps::default())
    };
    assert_ne!(key(80, true), key(130, true));
    assert_eq!(key(80, false), key(130, false));
}

#[test]
fn orthogonal_layout_and_intrinsic_keys_keep_the_parent_inline_size() {
    let item = |inline| ConstraintSpace {
        percent_basis: [Some(u(200)), Some(u(inline))],
        orthogonal_flow: true,
        ..Default::default()
    };
    for deps in [
        SubtreeDeps {
            percentage: [1, 0],
            ..Default::default()
        },
        SubtreeDeps {
            calc: [1, 0],
            ..Default::default()
        },
    ] {
        let key = |inline| {
            item(inline).intrinsic_input(Epoch(1)).normalize_for(
                Solver::Block,
                &deps,
                SubtreeHints::UNPROVEN,
                &BoxStyle::default(),
                false,
            )
        };
        assert_eq!(item(120).normalize(&deps).padding_basis(), Some(u(120)));
        assert_ne!(item(100).normalize(&deps), item(120).normalize(&deps));
        assert_ne!(key(100), key(120));
        assert_eq!(key(120).constraint_space().padding_basis(), Some(u(120)));
    }
    let none = SubtreeDeps::default();
    assert_eq!(item(100).normalize(&none), item(120).normalize(&none));
}

#[test]
fn ordinary_sibling_insertion_normalizes_origin_but_active_exclusions_keep_it() {
    let mut spaces = SpaceInterner::default();
    let mut space = ConstraintSpace {
        bfc_offset: Some(LayoutPoint::default()),
        available: [Available::MinContent, Available::Definite(u(30))],
        percent_basis: [Some(u(5)); 2],
        ..Default::default()
    };
    let none = SubtreeDeps::default();
    let a = spaces.intern(&space, &none);
    space.bfc_offset.as_mut().unwrap().y = u(300);
    let b = spaces.intern(&space, &none);
    assert_eq!(a, b);
    assert_eq!(spaces.get(a).unwrap().percent_basis, [None; 2]);
    assert!(!spaces.release(a));
    assert!(spaces.release(b));
    assert!(spaces.get(a).is_none());
    space.exclusions = Some(ExclusionSpaceId(1));
    let active = space.normalize(&none);
    assert_eq!(active.bfc_offset, space.bfc_offset);
    space.exclusions = None;
    assert_eq!(
        space
            .normalize(&SubtreeDeps {
                clearance: 1,
                ..none
            })
            .bfc_offset,
        space.bfc_offset
    );
    let f = Fragmentainer {
        available_block: u(80),
        break_rules: BreakRules(0),
    };
    space.fragmentainer = Some(f);
    space.incoming_break = Some(BreakTokenId(1));
    let first = spaces.intern(&space, &none);
    space.incoming_break = Some(BreakTokenId(2));
    assert_ne!(spaces.intern(&space, &none), first);
}
#[test]
fn independent_cache_slots_replay_proof_and_refuse_provisional_geometry() {
    let a = FragmentArena::default();
    let mut cache = NodeCache::new(&a, NodeKey::default());
    let key = |i| (SpaceId(0), Epoch(i));
    let make = |i, p| {
        a.insert(Fragment {
            key: key(i),
            proof: HeightProof::Measured,
            provisional: p,
            ..Default::default()
        })
    };
    let first = make(1, None);
    cache.store(Solver::Block, CacheKind::Layout, first);
    cache.store(Solver::Block, CacheKind::Layout, make(2, None));
    let measure = make(3, None);
    cache.store(Solver::Block, CacheKind::Measure, measure);
    cache.store(
        Solver::Block,
        CacheKind::Layout,
        make(4, Some(EstimateRevision(1))),
    );
    assert_eq!(cache.lookup(Solver::Block, CacheKind::Layout, key(4)), None);
    let hit = cache
        .lookup(Solver::Block, CacheKind::Layout, key(1))
        .unwrap();
    let replays = |(id, proof)| id == first && proof == a.get(id).proof;
    assert!(replays(hit));
    assert!(!replays((hit.0, HeightProof::Unproved)));
    for i in 5..9 {
        cache.store(Solver::Block, CacheKind::Measure, make(i, None));
    }
    assert_eq!(
        cache.lookup(Solver::Block, CacheKind::Measure, key(3)),
        None
    );
    assert!(cache
        .lookup(Solver::Block, CacheKind::Layout, key(1))
        .is_some());
    for i in 9..12 {
        cache.store(Solver::Block, CacheKind::Layout, make(i, None));
    }
    assert_eq!(cache.lookup(Solver::Block, CacheKind::Layout, key(1)), None);
    assert!(cache
        .lookup(Solver::Block, CacheKind::Layout, key(2))
        .is_some());
    let intrinsic = |i| IntrinsicInput {
        epoch: Epoch(i),
        ..Default::default()
    };
    for i in 0..5 {
        cache.store_intrinsic(
            Solver::Block,
            intrinsic(i),
            MinMaxSizes {
                min_content: u(i as i32),
                max_content: u(80),
            },
        );
    }
    assert_eq!(cache.intrinsic(Solver::Block, intrinsic(0)), None);
    for i in 1..5 {
        assert_eq!(
            cache
                .intrinsic(Solver::Block, intrinsic(i))
                .unwrap()
                .min_content,
            u(i as i32)
        );
    }
}
#[test]
fn installing_shared_children_in_two_arenas_keeps_each_arenas_edges() {
    let a = FragmentArena::default();
    let b = FragmentArena::default();
    let child = a.insert(Fragment::default());
    assert_eq!(b.insert(Fragment::default()), child);
    let list: ChildList = (0..65)
        .map(|_| PlacedChild {
            fragment: child,
            offset: LayoutPoint::default(),
        })
        .collect();
    let first = a.insert(Fragment {
        children: list,
        ..Default::default()
    });
    let second = b.insert(Fragment {
        children: a.get(first).children.clone(),
        ..Default::default()
    });
    a.release(child);
    b.release(child);
    a.release(first);
    while a.release_queue().drain(1) != 0 {}
    assert_eq!(a.fragment_count(), 0);
    assert!(b.contains(child));
    b.release(second);
    while b.release_queue().drain(1) != 0 {}
    assert_eq!(b.fragment_count(), 0);
}
#[test]
fn persistent_chunks_and_bounded_release_protect_shared_children() {
    let a = FragmentArena::default();
    let child = a.insert(Fragment::default());
    let list: ChildList = (0..1025)
        .map(|i| PlacedChild {
            fragment: child,
            offset: LayoutPoint { x: u(i), y: u(0) },
        })
        .collect();
    let mut changed = list.clone();
    for i in [0, 1, 32, 1024] {
        changed.replace(&a, i, *list.get(700).unwrap());
    }
    assert!(!list.chunk_ptr_eq(&changed, 0));
    assert!(!list.chunk_ptr_eq(&changed, 1));
    for chunk in 2..32 {
        assert!(list.chunk_ptr_eq(&changed, chunk))
    }
    assert!(!list.chunk_ptr_eq(&changed, 32));
    assert_eq!(changed.len(), list.iter().count());
    assert!(list.get(1025).is_none());
    let first = a.insert(Fragment {
        children: list,
        ..Default::default()
    });
    let second = a.insert(Fragment {
        children: changed,
        ..Default::default()
    });
    a.release(child);
    a.release(first);
    let mut q = a.release_queue();
    assert_eq!(q.drain(0), 0);
    assert!(a.contains(first));
    while q.drain(3) > 0 {}
    assert!(a.contains(child));
    assert!(!a.contains(first));
    a.release(second);
    assert_eq!(q.drain(1), 1);
    assert!(a.contains(child));
    while q.drain(RELEASE_PER_CHARGE) > 0 {}
    assert!(!a.contains(child));
}

#[test]
fn intrinsic_grid_keys_keep_stretch_room_separate_from_percentage_padding() {
    let style = BoxStyle {
        display: Display::Grid,
        max_size: [
            LengthValue::Keyword(SizeKeyword::Stretch),
            LengthValue::Auto,
        ],
        ..Default::default()
    };
    let key = |room| {
        let space = ConstraintSpace {
            percent_basis: [Some(u(200)), None],
            ..Default::default()
        };
        let axes = [room, 50].map(|v| {
            PositionedAxis::new(
                u(v),
                [u(0); 2],
                false,
                GridAlignment::Standard(AlignSelf::Auto),
            )
        });
        let fit = space
            .size_positioned(&style, axes, &CalcTable::default())
            .unwrap();
        let QuestionKind::Intrinsic(input) = fit.question(Epoch::default(), false) else {
            panic!("a shrink-to-fit grid needs its intrinsic sizes")
        };
        input.normalize_for(
            Solver::Grid,
            &SubtreeDeps {
                percentage: [1, 0],
                ..Default::default()
            },
            SubtreeHints::default(),
            &style,
            false,
        )
    };
    let narrow = key(140);
    assert_ne!(narrow, key(180));
    let measured = narrow.content_space();
    assert_eq!(measured.stretch_fit[0], Some(u(140)));
    assert_eq!(measured.padding_basis(), Some(u(200)));
}
