use exact_layout::*;
fn u(v: i32) -> LayoutUnit {
    LayoutUnit::from_raw(v)
}
fn point(v: i32) -> LayoutPoint {
    LayoutPoint { x: u(v), y: u(-v) }
}
fn key(i: u32) -> NodeKey {
    NodeKey {
        index: i,
        generation: 1,
    }
}

/// Interns `records` whole: every poll of the lookup, under an unlimited budget.
fn intern(arena: &FragmentArena, records: Vec<LineRecord>) -> LinesId {
    let mut lookup = LineIntern::of(records);
    loop {
        if let Some(id) = arena.poll_lines(&mut lookup, &mut Budget::new(u32::MAX)) {
            return id;
        }
    }
}

// Exhaustive destructuring makes adding a field without its mutation a compile error.
macro_rules! exercise {
    ($ty: ident, $observe: expr, {$($field: ident: $a: expr => $b: expr),+ $(,)?}) => {{
        let base = $ty::default();
        let $ty { $($field: _),+ } = &base;
        let observe=$observe;
        let empty = observe(base.clone());
        $({
            let mut changed = base.clone();
            changed.$field = $a;
            let first = observe(changed.clone());
            assert_ne!(first, empty, concat!("set ", stringify!($field)));
            changed.$field = $b;
            assert_ne!(first, observe(changed.clone()), concat!("change ", stringify!($field)));
            changed.$field = base.$field.clone();
            assert_eq!(observe(changed), empty, concat!("remove ", stringify!($field)));
        })+
    }}
}
#[test]
fn all_constraint_fields_survive_interning() {
    let interner = std::cell::RefCell::new(SpaceInterner::default());
    let deps = SubtreeDeps {
        percentage: [1; 2],
        available_block: 1,
        clearance: 1,
        ..Default::default()
    };
    exercise!(ConstraintSpace, |v| interner.borrow_mut().intern(&v, &deps), {
        available: [Available::MinContent;2] => [Available::Definite(u(2));2],
        fixed: [Some((u(2), Definite(true)));2] => [Some((u(2), Definite(false)));2],
        percent_basis: [Some(u(3));2] => [None, Some(u(3))],
        stretch_fit: [Some(u(4));2] => [None, Some(u(4))],
        ignore_own_size: [true, false] => [false, true],
        ignore_own_bounds: [true, false] => [false, true],
        orthogonal_flow: true => false,
        auto_inline: AutoInline::FitContent => AutoInline::Stretch,
        layout_root: true => false,
        new_formatting_context: true => false,
        margin_strut: MarginStrut{negative: u(-1), positive: u(2)} => MarginStrut{negative: u(-2), positive: u(2)},
        bfc_offset: Some(point(-4)) => Some(point(-5)),
        clearance_floor: Some(u(6)) => Some(u(7)),
        exclusions: Some(ExclusionSpaceId(1)) => Some(ExclusionSpaceId(2)),
        fragmentainer: Some(Fragmentainer{available_block: u(7), break_rules: BreakRules(1)}) => Some(Fragmentainer{available_block: u(7), break_rules: BreakRules(2)}),
        incoming_break: Some(BreakTokenId(1)) => Some(BreakTokenId(2)),
        writing: Writing{mode: WritingMode::VerticalLr, direction: Direction::Rtl} => Writing{mode: WritingMode::VerticalRl, direction: Direction::Rtl},
        env: EnvRevision(1) => EnvRevision(2)
    });
}
fn exclusion(arena: &FragmentArena, v: i32) -> ExclusionSpaceId {
    arena
        .intern_exclusions(ExclusionSpace {
            rects: vec![ExclusionRect {
                side: FloatSide::Left,
                rect: LayoutRect {
                    x: u(v),
                    ..Default::default()
                },
            }]
            .into(),
        })
        .unwrap()
}
#[test]
fn all_fragment_fields_survive_canonical_serialization() {
    let arena = FragmentArena::default();
    let child = arena.insert(Fragment {
        node: key(1),
        ..Default::default()
    });
    let lines = [
        intern(
            &arena,
            vec![LineRecord {
                height: u(1),
                ..Default::default()
            }],
        ),
        intern(
            &arena,
            vec![LineRecord {
                height: u(2),
                ..Default::default()
            }],
        ),
    ];
    let breaks = [arena.intern_break(vec![1]), arena.intern_break(vec![2])];
    let exclusions = [exclusion(&arena, 1), exclusion(&arena, 2)];
    let size = |i| LayoutSize {
        width: u(i),
        height: u(i),
    };
    let rect = |i| LayoutRect {
        width: u(i),
        ..Default::default()
    };
    let sides = |i| LayoutSides {
        left: u(i),
        ..Default::default()
    };
    let placed = |i| {
        ChildList::from(vec![PlacedChild {
            offset: point(i),
            fragment: child,
        }])
    };
    exercise!(Fragment, |f|canonicalize_fragment_tree(&arena, arena.insert(f)).to_bytes(), {
        node: key(2) => key(3),
        index: 1 => 2,
        key: (SpaceId(0), Epoch(1)) => (SpaceId(0), Epoch(2)),
        size: size(1) => size(2),
        children: placed(3) => placed(4),
        lines: Some(lines[0]) => Some(lines[1]),
        overflow: rect(1) => rect(2),
        scroll: Some(Box::new(ScrollGeometry { port: rect(1), overflow: rect(2) })) => Some(Box::new(ScrollGeometry { port: rect(2), overflow: rect(3) })),
        baselines: Baselines{first: Some(u(1)), last: None} => Baselines{first: None, last: Some(u(1))},
        padding: sides(1) => sides(2),
        border: sides(1) => sides(2),
        bfc_block_offset: Some(u(0)) => Some(u(-1)),
        self_collapsing: true => false,
        end_margin_strut: MarginStrut{positive: u(1), negative: u(-1)} => MarginStrut{positive: u(1), negative: u(-2)},
        exclusions_out: Some(exclusions[0]) => Some(exclusions[1]),
        break_token: Some(breaks[0]) => Some(breaks[1]),
        out_of_flow: vec![OutOfFlow{node: key(5), static_position: point(1), ..Default::default()}].into() => vec![OutOfFlow{node: key(5), static_position: point(2), static_writing: Writing { direction: Direction::Rtl, ..Default::default() }, static_rect: Some(StaticPositionRect {size: size(3), align: [StaticAlignment::Near, StaticAlignment::Center]}), containing_block: Some(PositioningContainer { padding_box: rect(4), writing: Writing::default() })}].into(),
        proof: HeightProof::Measured => HeightProof::Definite,
        provisional: Some(EstimateRevision(1)) => Some(EstimateRevision(2))
    });
}
#[test]
fn canonical_ids_name_contents_across_sessions_and_preserve_sharing() {
    fn build(shift: bool, token: u8) -> CanonicalTree {
        let a = FragmentArena::default();
        if shift {
            a.intern_break(vec![255]);
            intern(
                &a,
                vec![LineRecord {
                    height: u(255),
                    ..Default::default()
                }],
            );
            exclusion(&a, 255);
            a.intern_space(
                &ConstraintSpace {
                    env: EnvRevision(255),
                    ..Default::default()
                },
                &SubtreeDeps::default(),
            );
            a.insert(Fragment::default());
        }
        let e = exclusion(&a, 7);
        let b = a.intern_break(vec![token]);
        let s = a.intern_space(
            &ConstraintSpace {
                incoming_break: Some(b),
                exclusions: Some(e),
                ..Default::default()
            },
            &SubtreeDeps::default(),
        );
        let child = a.insert(Fragment {
            key: (s, Epoch(2)),
            node: key(2),
            lines: Some(intern(
                &a,
                vec![LineRecord {
                    height: u(7),
                    ..Default::default()
                }],
            )),
            exclusions_out: Some(e),
            break_token: Some(b),
            ..Default::default()
        });
        let root = a.insert(Fragment {
            children: (0..2)
                .map(|i| PlacedChild {
                    fragment: child,
                    offset: point(i),
                })
                .collect(),
            ..Default::default()
        });
        canonicalize_fragment_tree(&a, root)
    }
    assert_eq!(build(false, 7).to_bytes(), build(true, 7).to_bytes());
    assert_eq!(build(true, 7).fragments.len(), 2);
    assert_ne!(build(false, 7).to_bytes(), build(true, 8).to_bytes());
}
