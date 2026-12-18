#![forbid(unsafe_code)]

mod support;
use exact_layout::*;
use exact_layout_flex::flex_factory;
use support::*;

fn solve(style: BoxStyle, items: &[BoxStyle]) -> CanonicalTree {
    let (tree, root) = flat(style, items);
    run(tree, root, ConstraintSpace::default(), flex_factory, 1).0
}

fn children(t: &CanonicalTree) -> Vec<(LayoutPoint, LayoutSize)> {
    t.fragments[t.root.0 as usize]
        .children
        .iter()
        .map(|c| (c.offset, t.fragments[c.fragment.0 as usize].size))
        .collect()
}

#[test]
fn two_fractional_items_fit_on_one_line() {
    let parent = BoxStyle {
        flex_wrap: FlexWrap::Wrap,
        ..container()
    };
    let child = BoxStyle {
        flex_shrink: 0.,
        ..item(50.01)
    };
    let result = children(&solve(parent, &[child.clone(), child]));
    assert_eq!(result[0].1.width.raw(), 3200);
    assert_eq!(
        result[1].0,
        LayoutPoint {
            x: px(50.),
            y: px(0.)
        }
    );
}

#[test]
fn freeze_and_redistribute() {
    let child = BoxStyle {
        flex_grow: 1.,
        ..item(20.)
    };
    let mut first = child.clone();
    first.max_size[0] = LengthValue::Px(30.);
    let result = children(&solve(container(), &[first, child]));
    assert_eq!([result[0].1.width, result[1].1.width], [px(30.), px(70.)]);
}

#[test]
fn preferred_cross_stretch_uses_each_flex_line() {
    let stretch = LengthValue::Keyword(SizeKeyword::Stretch);
    for (height, second) in [(LengthValue::Auto, 12.), (LengthValue::Px(100.), 94.)] {
        let parent = BoxStyle {
            size: [LengthValue::Px(100.), height],
            flex_wrap: FlexWrap::Wrap,
            align_items: AlignItems::FlexStart,
            align_content: AlignContent::Start,
            ..container()
        };
        let child = BoxStyle {
            size: [LengthValue::Auto, stretch],
            margin: [LengthValue::Px(3.); 4],
            min_size: [LengthValue::Px(0.), LengthValue::Px(12.)],
            ..item(65.)
        };
        let tall = BoxStyle {
            size: [LengthValue::Auto, LengthValue::Px(150.)],
            ..item(15.)
        };
        let result = children(&solve(parent, &[child.clone(), tall, child]));
        assert_eq!(result[0].1.height, px(144.));
        assert_eq!(result[2].1.height, px(second));
    }
}

#[test]
fn wrapping_columns_use_the_minimum_when_the_maximum_is_smaller() {
    for direction in [FlexDirection::Column, FlexDirection::ColumnReverse] {
        let parent = BoxStyle {
            size: [LengthValue::Px(90.), LengthValue::Auto],
            min_size: [LengthValue::Auto, LengthValue::Px(120.)],
            max_size: [LengthValue::Auto, LengthValue::Px(100.)],
            flex_direction: direction,
            flex_wrap: FlexWrap::Wrap,
            align_content: AlignContent::Start,
            ..container()
        };
        let child = BoxStyle {
            size: [LengthValue::Px(30.), LengthValue::Px(60.)],
            flex_basis: LengthValue::Auto,
            flex_shrink: 0.,
            ..item(0.)
        };
        let result = children(&solve(parent, &[child.clone(), child.clone(), child]));
        assert_eq!(
            result.iter().map(|(at, _)| at.x).collect::<Vec<_>>(),
            [px(0.), px(0.), px(30.)]
        );
        let y = if direction == FlexDirection::Column {
            [0., 60., 0.]
        } else {
            [60., 0., 60.]
        };
        assert_eq!(
            result.iter().map(|(at, _)| at.y).collect::<Vec<_>>(),
            y.map(px)
        );
    }
}

#[test]
fn image_clamps_transferred_height_once() {
    let child = BoxStyle {
        aspect_ratio: Some(AspectRatio::new(200., 656.)),
        size: [LengthValue::Px(200.), LengthValue::Auto],
        flex_basis: LengthValue::Auto,
        flex_shrink: 0.,
        max_size: [LengthValue::Auto, LengthValue::Px(130.)],
        ..item(0.)
    };
    let result = solve(
        BoxStyle {
            size: [LengthValue::Px(200.), LengthValue::Auto],
            align_items: AlignItems::FlexStart,
            ..container()
        },
        &[child],
    );
    assert_eq!(
        children(&result)[0].1,
        LayoutSize {
            width: px(200.),
            height: LayoutUnit::from_raw(8320)
        }
    );
    assert_eq!(
        result.fragments[result.root.0 as usize].size.height,
        px(130.)
    );
}

fn intrinsic_ratio_geometry(
    direction: FlexDirection,
    ratio: Option<f32>,
    cap: f32,
) -> [LayoutSize; 2] {
    let parent = BoxStyle {
        flex_direction: direction,
        size: [LengthValue::Auto; 2],
        aspect_ratio: ratio.map(|ratio| AspectRatio::new(ratio, 1.)),
        max_size: [LengthValue::Auto, LengthValue::Px(cap)],
        ..container()
    };
    let child = BoxStyle {
        flex_basis: LengthValue::Auto,
        size: [LengthValue::Px(60.), LengthValue::Percent(0.5)],
        flex_shrink: 0.,
        ..item(0.)
    };
    let tree = solve(parent, &[child]);
    [
        tree.fragments[tree.root.0 as usize].size,
        children(&tree)[0].1,
    ]
}

fn intrinsic_ratio_matches(direction: FlexDirection, ratio: Option<f32>, cap: f32) -> bool {
    let width = cap.min(60.);
    intrinsic_ratio_geometry(direction, ratio, cap).map(|s| (s.width, s.height))
        == [(px(width), px(width)), (px(60.), px(width / 2.))]
}

#[test]
fn intrinsic_inline_size_transfers_to_ratio_height_and_percentage_children() {
    for direction in [FlexDirection::Row, FlexDirection::Column] {
        for cap in [40., 200.] {
            assert!(
                intrinsic_ratio_matches(direction, Some(1.), cap),
                "{direction:?} with cap {cap}: {:?}",
                intrinsic_ratio_geometry(direction, Some(1.), cap)
            );
        }
    }
}

#[test]
fn intrinsic_ratio_seed_refuses_the_missing_transfer() {
    assert!(!intrinsic_ratio_matches(FlexDirection::Row, None, 200.));
}

fn intrinsic_ratio_height(min_height: LengthValue) -> LayoutUnit {
    let parent = BoxStyle {
        size: [LengthValue::Auto; 2],
        min_size: [LengthValue::Auto, min_height],
        aspect_ratio: Some(AspectRatio::new(1., 1.)),
        max_size: [LengthValue::Auto, LengthValue::Px(100.)],
        flex_wrap: FlexWrap::Wrap,
        align_content: AlignContent::FlexStart,
        ..container()
    };
    let child = BoxStyle {
        size: [LengthValue::Px(60.), LengthValue::Px(120.)],
        flex_basis: LengthValue::Auto,
        ..item(0.)
    };
    let tree = solve(parent, &[child]);
    tree.fragments[tree.root.0 as usize].size.height
}

#[test]
fn intrinsic_ratio_height_keeps_the_content_floor() {
    assert_eq!(intrinsic_ratio_height(LengthValue::Auto), px(100.));
}

#[test]
fn intrinsic_ratio_seed_refuses_a_lost_content_floor() {
    assert_ne!(intrinsic_ratio_height(LengthValue::Px(0.)), px(100.));
}

fn offered_ratio_width(
    height: LengthValue,
    minimum: LengthValue,
    maximum: LengthValue,
    ratio: Option<f32>,
) -> LayoutUnit {
    let parent = BoxStyle {
        size: [LengthValue::Auto, height],
        min_size: [LengthValue::Auto, minimum],
        max_size: [LengthValue::Auto, maximum],
        aspect_ratio: ratio.map(|ratio| AspectRatio::new(ratio, 1.)),
        ..container()
    };
    let (tree, root) = flat(parent, &[]);
    let mut space = ConstraintSpace::default();
    space.available[0] = Available::Definite(px(400.));
    let result = run(tree, root, space, flex_factory, 1).0;
    result.fragments[result.root.0 as usize].size.width
}

#[test]
fn flex_available_width_respects_the_definite_ratio_height_and_cap() {
    for (height, maximum) in [
        (LengthValue::Px(50.), LengthValue::Auto),
        (LengthValue::Auto, LengthValue::Px(50.)),
    ] {
        assert_eq!(
            offered_ratio_width(height, LengthValue::Auto, maximum, Some(2.)),
            px(100.)
        );
    }
}

#[test]
fn flex_available_width_keeps_the_transferred_block_minimum() {
    assert_eq!(
        offered_ratio_width(
            LengthValue::Auto,
            LengthValue::Px(210.),
            LengthValue::Px(100.),
            Some(2.),
        ),
        px(420.)
    );
}

#[test]
fn ratio_width_seed_refuses_stretch_to_the_whole_offer() {
    assert_ne!(
        offered_ratio_width(
            LengthValue::Px(50.),
            LengthValue::Auto,
            LengthValue::Auto,
            None,
        ),
        px(100.)
    );
    assert_ne!(
        offered_ratio_width(
            LengthValue::Auto,
            LengthValue::Auto,
            LengthValue::Px(100.),
            Some(2.),
        ),
        px(420.)
    );
}

fn ratio_height_with_a_definite_width(
    direction: FlexDirection,
    minimum: LengthValue,
) -> [LayoutUnit; 2] {
    let parent = BoxStyle {
        aspect_ratio: Some(AspectRatio::new(2., 1.)),
        flex_direction: direction,
        min_size: [LengthValue::Auto, minimum],
        ..container()
    };
    let percentage = BoxStyle {
        size: [LengthValue::Px(20.), LengthValue::Percent(1.)],
        flex_basis: LengthValue::Auto,
        flex_shrink: 0.,
        ..item(0.)
    };
    let tall = BoxStyle {
        size: [LengthValue::Px(20.), LengthValue::Px(80.)],
        ..percentage.clone()
    };
    let result = solve(parent, &[percentage, tall]);
    [
        result.fragments[result.root.0 as usize].size.height,
        children(&result)[0].1.height,
    ]
}

#[test]
fn ratio_content_floor_preserves_the_definite_percentage_basis() {
    for (direction, height) in [(FlexDirection::Row, 80.), (FlexDirection::Column, 130.)] {
        assert_eq!(
            ratio_height_with_a_definite_width(direction, LengthValue::Auto),
            [px(height), px(50.)]
        );
    }
}

#[test]
fn definite_width_ratio_seed_refuses_losing_the_content_floor() {
    assert_ne!(
        ratio_height_with_a_definite_width(FlexDirection::Column, LengthValue::Px(0.)),
        [px(130.), px(50.)]
    );
}

#[test]
fn fractional_grow_and_scaled_shrink() {
    let child = BoxStyle {
        flex_grow: 0.5,
        ..item(0.)
    };
    assert_eq!(children(&solve(container(), &[child]))[0].1.width, px(50.));
    let parent = BoxStyle {
        size: [LengthValue::Px(60.), LengthValue::Auto],
        ..container()
    };
    let result = children(&solve(parent, &[item(80.), item(40.)]));
    assert_eq!([result[0].1.width, result[1].1.width], [px(40.), px(20.)]);
}

#[test]
fn stable_order_and_reverse_wrap() {
    let parent = BoxStyle {
        flex_wrap: FlexWrap::WrapReverse,
        flex_direction: FlexDirection::RowReverse,
        ..container()
    };
    let first = BoxStyle {
        order: 1,
        ..item(45.)
    };
    let last = BoxStyle {
        order: -1,
        ..item(60.)
    };
    let result = solve(parent, &[first.clone(), first, last]);
    let root = &result.fragments[result.root.0 as usize];
    let placed: Vec<_> = root
        .children
        .iter()
        .map(|c| {
            (
                result.fragments[c.fragment.0 as usize].node.index,
                c.offset.x,
                c.offset.y,
            )
        })
        .collect();
    assert_eq!(
        placed,
        [
            (3, px(40.), px(10.)),
            (1, px(55.), px(0.)),
            (2, px(10.), px(0.))
        ]
    );
}

#[test]
fn auto_margins_precede_alignment() {
    let parent = BoxStyle {
        size: [LengthValue::Px(100.), LengthValue::Px(50.)],
        justify_content: JustifyContent::Center,
        ..container()
    };
    let mut child = item(20.);
    child.margin[3] = LengthValue::Auto;
    child.margin[0] = LengthValue::Auto;
    let result = children(&solve(parent, &[child, item(10.)]));
    assert_eq!(
        result[0].0,
        LayoutPoint {
            x: px(70.),
            y: px(40.)
        }
    );
    assert_eq!(result[1].0.x, px(90.));
}

fn relative_item(position: Position, direction: Direction) -> CanonicalTree {
    let parent = BoxStyle {
        size: [LengthValue::Px(100.), LengthValue::Px(50.)],
        writing: Writing {
            direction,
            ..Default::default()
        },
        ..container()
    };
    let first = BoxStyle {
        position,
        inset: [
            LengthValue::Percent(0.5),
            LengthValue::Px(7.),
            LengthValue::Auto,
            LengthValue::Percent(0.875),
        ],
        ..item(20.)
    };
    solve(parent, &[first, item(20.)])
}

#[test]
fn relative_insets_shift_placement_and_overflow_without_reflow() {
    let tree = relative_item(Position::Relative, Direction::Ltr);
    let placed = children(&tree);
    assert_eq!(
        placed[0].0,
        LayoutPoint {
            x: px(87.5),
            y: px(25.)
        }
    );
    assert_eq!(
        placed[1].0,
        LayoutPoint {
            x: px(20.),
            y: px(0.)
        }
    );
    let root = &tree.fragments[tree.root.0 as usize];
    assert_eq!(root.overflow.width, px(107.5));
    assert_eq!(root.baselines.first, Some(px(10.)));
    let rtl = relative_item(Position::Relative, Direction::Rtl);
    assert_eq!(children(&rtl)[0].0.x, px(73.));
}

#[test]
fn relative_inset_seed_refuses_the_unshifted_geometry() {
    let tree = relative_item(Position::Static, Direction::Ltr);
    assert_ne!(
        children(&tree)[0].0,
        LayoutPoint {
            x: px(87.5),
            y: px(25.)
        }
    );
}

#[test]
fn refusing_or_cancelling_an_inset_keeps_the_accepted_fragment() {
    let parent = container();
    let initial = item(20.);
    let (mut tree, root) = flat(parent.clone(), &[initial.clone()]);
    let child = tree.children(root)[0];
    let infinite = tree.calc.insert(CalcExpression {
        fraction: f64::INFINITY,
        ..Default::default()
    });
    let mut registry = SolverRegistry::new(|_, _| Err(LayoutRefusal::UnlinkedSolver("block")));
    exact_layout_flex::register_flex(&mut registry);
    let releases = LayoutReleases::default();
    let mut job = releases.job(1, 1, tree, registry);
    let start = |job: &mut LayoutJob| {
        job.start(root, ConstraintSpace::default(), Solver::Flex)
            .unwrap();
    };
    start(&mut job);
    let Poll::Done(initial_layout) = job.step(&mut Budget::new(u32::MAX)) else {
        panic!("initial flex fragment")
    };

    let moved = BoxStyle {
        position: Position::Relative,
        inset: [
            LengthValue::Auto,
            LengthValue::Auto,
            LengthValue::Auto,
            LengthValue::Px(12.),
        ],
        ..initial
    };
    let edited = moved.clone();
    assert_eq!(
        job.write(move |tree| tree.set_style(child, edited)),
        WriteDisposition::Applied
    );
    start(&mut job);
    assert!(matches!(job.step(&mut Budget::new(1)), Poll::Yielded));
    job.cancel();
    assert_eq!(job.accepted_root(), Some(initial_layout.root));

    start(&mut job);
    let Poll::Done(moved_layout) = job.step(&mut Budget::new(u32::MAX)) else {
        panic!("accepted positioned fragment")
    };
    let actual = canonicalize_fragment_tree(job.arena(), moved_layout.root);
    assert_eq!(children(&actual)[0].0.x, px(12.));
    let mut fresh = SimpleTree::default();
    fresh.begin_turn();
    let fresh_root = fresh.insert(None, parent);
    fresh.insert(Some(fresh_root), moved.clone());
    assert_eq!(
        actual,
        run(
            fresh,
            fresh_root,
            ConstraintSpace::default(),
            flex_factory,
            1
        )
        .0
    );

    start(&mut job);
    let Poll::Done(cached) = job.step(&mut Budget::new(u32::MAX)) else {
        panic!("kept positioned fragment")
    };
    assert_eq!(cached.root, moved_layout.root);

    // An infinite fraction is refused in either representation, on the
    // indefinite block axis and the definite inline axis alike, and the
    // accepted root stays.
    for (side, value) in [
        (0, LengthValue::Percent(f32::INFINITY)),
        (0, LengthValue::Calc(infinite)),
        (3, LengthValue::Percent(f32::INFINITY)),
        (3, LengthValue::Calc(infinite)),
    ] {
        let mut invalid = moved.clone();
        invalid.size[1] = LengthValue::Px(0.);
        invalid.inset[side] = value;
        assert_eq!(
            job.write(move |tree| tree.set_style(child, invalid)),
            WriteDisposition::Applied
        );
        // The table stores an infinite fraction as not a number, which the
        // job refuses when the layout starts; a percentage is refused when
        // it is resolved.
        let nan = LayoutRefusal::InvalidLength(UnitDiagnostic::NanInput);
        let refused = match job.start(root, ConstraintSpace::default(), Solver::Flex) {
            Err(refusal) => refusal == nan,
            Ok(()) => matches!(
                job.step(&mut Budget::new(u32::MAX)),
                Poll::Refused(refusal) if refusal == nan
            ),
        };
        assert!(refused, "side {side} accepted {value:?}");
        assert_eq!(job.accepted_root(), Some(moved_layout.root));
    }
}

#[test]
fn synthesized_baselines_share_an_offset() {
    let parent = BoxStyle {
        align_items: AlignItems::Baseline,
        ..container()
    };
    let mut tall = item(10.);
    tall.size[1] = LengthValue::Px(25.);
    let tree = solve(parent, &[item(10.), tall]);
    let boxes = children(&tree);
    assert_eq!([boxes[0].0.y, boxes[1].0.y], [px(15.), px(0.)]);
    assert_eq!(
        tree.fragments[tree.root.0 as usize].baselines.first,
        Some(px(25.))
    );
}

#[test]
fn calc_percent_box_edges_and_static_position() {
    let mut tree = SimpleTree::default();
    let calc = tree.calc.insert(CalcExpression {
        px: 2.5,
        fraction: 0.25,
        ..Default::default()
    });
    let root = tree.insert(
        None,
        BoxStyle {
            padding: [LengthValue::Px(3.); 4],
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..container()
        },
    );
    tree.insert(
        Some(root),
        BoxStyle {
            box_sizing: BoxSizing::BorderBox,
            flex_basis: LengthValue::Calc(calc),
            padding: [LengthValue::Percent(0.01); 4],
            ..item(0.)
        },
    );
    let absolute = tree.insert(
        Some(root),
        BoxStyle {
            position: Position::Absolute,
            size: [LengthValue::Px(20.), LengthValue::Px(4.)],
            ..item(0.)
        },
    );
    let result = run(tree, root, ConstraintSpace::default(), flex_factory, 1).0;
    let f = &result.fragments[result.root.0 as usize];
    assert_eq!(children(&result)[0].1.width, px(27.5));
    assert_eq!(f.size.width, px(106.));
    assert!(f.out_of_flow.is_empty());
    let placed = f.children.get(1).unwrap();
    assert_eq!(result.fragments[placed.fragment.0 as usize].node, absolute);
    assert_eq!([placed.offset.x, placed.offset.y], [px(43.), px(6.)]);
}

fn centered_static_position(margin: [LengthValue; 4]) -> LayoutPoint {
    let parent = BoxStyle {
        size: [LengthValue::Px(200.), LengthValue::Px(100.)],
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..container()
    };
    let absolute = BoxStyle {
        position: Position::Absolute,
        size: [LengthValue::Px(20.); 2],
        margin,
        ..item(0.)
    };
    let tree = solve(parent, &[absolute]);
    let placed = tree.fragments[tree.root.0 as usize]
        .children
        .get(0)
        .unwrap();
    let [top, right, bottom, left] = resolve_lengths(margin, [None; 4], &CalcTable::default())
        .unwrap()
        .map(Option::unwrap_or_default);

    LayoutPoint {
        x: placed.offset.x - left,
        y: placed.offset.y - top,
    }
}

#[test]
fn centered_absolute_child_exports_the_margin_box_origin() {
    assert_eq!(
        centered_static_position([
            LengthValue::Px(4.),
            LengthValue::Auto,
            LengthValue::Auto,
            LengthValue::Px(10.),
        ]),
        LayoutPoint {
            x: px(85.),
            y: px(38.)
        }
    );
}

#[test]
fn static_position_seed_refuses_centering_only_the_border_box() {
    assert_ne!(
        centered_static_position([LengthValue::Auto; 4]),
        LayoutPoint {
            x: px(85.),
            y: px(38.)
        }
    );
}

#[test]
fn every_slice_matches_uninterrupted_layout() {
    let parent = BoxStyle {
        flex_wrap: FlexWrap::Wrap,
        gap: [LengthValue::Px(1.); 2],
        ..container()
    };
    let items: Vec<_> = (0..45)
        .map(|n| BoxStyle {
            flex_grow: 1.,
            max_size: [LengthValue::Px(11. + n as f32), LengthValue::Auto],
            ..item(9.)
        })
        .collect();
    let build = || flat(parent.clone(), &items);
    let (t, root) = build();
    let (sliced, yields) = run(t, root, ConstraintSpace::default(), flex_factory, 1);
    assert!(yields > items.len() * 8);
    let (t, root) = build();
    assert_eq!(
        sliced,
        run(t, root, ConstraintSpace::default(), flex_factory, u32::MAX).0
    );
}

#[path = "support/captures.rs"]
mod captures;

#[path = "support/questions.rs"]
mod questions;

#[path = "support/stretch.rs"]
mod stretch;

#[test]
fn a_border_box_basis_inside_its_padding_has_a_zero_content_base() {
    // CSS Box Sizing 3 §3.1 floors the content box at zero, so the padded
    // item's outer base is its 60 px of padding. The pinned browser gives
    // 80 and 20 (the corpus control "padded pair 30+30px").
    let padded = BoxStyle {
        box_sizing: BoxSizing::BorderBox,
        padding: [
            LengthValue::Px(0.),
            LengthValue::Px(30.),
            LengthValue::Px(0.),
            LengthValue::Px(30.),
        ],
        flex_grow: 1.,
        ..item(0.)
    };
    let other = BoxStyle {
        flex_grow: 1.,
        ..item(0.)
    };
    for factory in [flex_factory, exact_layout_flex::general_flex_factory] {
        let (tree, root) = flat(container(), &[padded.clone(), other.clone()]);
        let result = run(tree, root, ConstraintSpace::default(), factory, 1).0;
        let boxes = children(&result);
        assert_eq!([boxes[0].1.width, boxes[1].1.width], [px(80.), px(20.)]);
    }
}

#[test]
fn nested_column_clamps_image_at_130() {
    let mut t = SimpleTree::default();
    let root = t.insert(
        None,
        BoxStyle {
            size: [LengthValue::Px(400.), LengthValue::Auto],
            align_items: AlignItems::FlexStart,
            ..container()
        },
    );
    let col = t.insert(
        Some(root),
        BoxStyle {
            size: [LengthValue::Px(200.), LengthValue::Auto],
            flex_direction: FlexDirection::Column,
            ..container()
        },
    );
    let image = t.insert(
        Some(col),
        BoxStyle {
            display: Display::Flex,
            aspect_ratio: Some(AspectRatio::new(200., 656.)),
            max_size: [LengthValue::Auto, LengthValue::Px(130.)],
            ..Default::default()
        },
    );
    let result = run(t, root, ConstraintSpace::default(), flex_factory, 1).0;
    for key in [col, image] {
        let f = result.fragments.iter().find(|f| f.node == key).unwrap();
        assert_eq!(
            f.size,
            LayoutSize {
                width: px(200.),
                height: LayoutUnit::from_raw(8320)
            }
        );
    }
}

#[test]
fn published_tree_includes_negative_overflow_and_replays_height_proof() {
    let parent = BoxStyle {
        size: [LengthValue::Px(60.), LengthValue::Px(20.)],
        flex_direction: FlexDirection::RowReverse,
        ..container()
    };
    let child = BoxStyle {
        flex_shrink: 0.,
        ..item(80.)
    };
    let (t, root) = flat(parent, &[child]);
    let mut r = SolverRegistry::new(|_, _| Err(LayoutRefusal::UnlinkedSolver("block")));
    exact_layout_flex::register_flex(&mut r);
    let releases = LayoutReleases::default();
    let mut job = releases.job(1, 1, t, r);
    let mut ids = vec![];
    for _ in 0..2 {
        job.start(root, ConstraintSpace::default(), Solver::Flex)
            .unwrap();
        let Poll::Done(done) = job.step(&mut Budget::new(u32::MAX)) else {
            panic!("layout incomplete")
        };
        let f = job.arena().get(done.root);
        assert_eq!(f.proof, HeightProof::Definite);
        assert_eq!(
            f.overflow,
            LayoutRect {
                x: px(-20.),
                y: px(0.),
                width: px(80.),
                height: px(20.)
            }
        );
        ids.push(done.root);
    }
    assert_eq!(ids[0], ids[1]);
}

#[test]
fn scrollable_extent_includes_the_end_margin_and_padding() {
    let parent = BoxStyle {
        padding: [LengthValue::Px(4.); 4],
        overflow: [Overflow::Auto; 2],
        ..container()
    };
    let mut child = BoxStyle {
        flex_shrink: 0.,
        ..item(120.)
    };
    child.margin[1] = LengthValue::Px(10.);
    let result = solve(parent, &[child]);
    let f = &result.fragments[result.root.0 as usize];
    assert_eq!(f.size.width, px(108.));
    assert_eq!(f.overflow.width, px(138.));
}

#[test]
fn a_relative_flex_item_unions_shifted_overflow_with_its_in_flow_margin_box() {
    for factory in [flex_factory, exact_layout_flex::general_flex_factory] {
        let parent = BoxStyle {
            overflow: [Overflow::Scroll; 2],
            ..container()
        };
        let child = BoxStyle {
            flex_shrink: 0.,
            position: Position::Relative,
            inset: [
                LengthValue::Auto,
                LengthValue::Auto,
                LengthValue::Auto,
                LengthValue::Px(30.),
            ],
            margin: [
                LengthValue::Px(0.),
                LengthValue::Px(20.),
                LengthValue::Px(0.),
                LengthValue::Px(0.),
            ],
            ..item(100.)
        };
        let (tree, root) = flat(parent, &[child]);
        let tree = run(tree, root, ConstraintSpace::default(), factory, 1).0;
        assert_eq!(children(&tree)[0].0.x, px(30.));
        assert_eq!(
            tree.fragments[tree.root.0 as usize].overflow.width,
            px(130.)
        );
    }
}

#[test]
fn a_vertical_flex_offer_is_refused_at_dispatch() {
    for mode in [WritingMode::SidewaysRl, WritingMode::SidewaysLr] {
        let (tree, root) = flat(container(), &[item(20.)]);
        let releases = LayoutReleases::default();
        let mut job = releases.job(1, 1, tree, SolverRegistry::new(flex_factory));
        let mut space = ConstraintSpace::default();
        space.writing.mode = mode;
        assert_eq!(
            job.start(root, space, Solver::Flex),
            Err(LayoutRefusal::UnsupportedWritingMode)
        );
    }
}

#[test]
fn flex_rounds_each_share_of_the_remaining_space() {
    let cases: &[(i32, &[i32], &[i32])] = &[
        (64, &[64, 2624], &[2, 62]),
        (64, &[128, 64], &[43, 21]),
        (64, &[1, 64], &[1, 63]),
        (63, &[32, 32], &[32, 31]),
        (64, &[0, 0, 0], &[21, 22, 21]),
        (1, &[0, 0], &[0, 1]),
        (64, &[0; 7], &[9, 10, 9, 9, 9, 9, 9]),
    ];
    for direction in [
        FlexDirection::Row,
        FlexDirection::RowReverse,
        FlexDirection::Column,
        FlexDirection::ColumnReverse,
    ] {
        let axis = usize::from(matches!(
            direction,
            FlexDirection::Column | FlexDirection::ColumnReverse
        ));
        for factory in [flex_factory, exact_layout_flex::general_flex_factory] {
            for &(capacity, bases, expected) in cases {
                let mut parent = BoxStyle {
                    flex_direction: direction,
                    size: [LengthValue::Px(50.); 2],
                    ..container()
                };
                parent.size[axis] = LengthValue::Px(capacity as f32 / 64.);
                let items = bases
                    .iter()
                    .map(|&base| {
                        let mut child = BoxStyle {
                            flex_grow: 1.,
                            flex_basis: LengthValue::Auto,
                            size: [LengthValue::Px(6.); 2],
                            min_size: [LengthValue::Px(0.); 2],
                            ..item(0.)
                        };
                        child.size[axis] = LengthValue::Px(base as f32 / 64.);
                        child
                    })
                    .collect::<Vec<_>>();
                let (tree, root) = flat(parent, &items);
                let result = run(tree, root, ConstraintSpace::default(), factory, 1).0;
                let extents = children(&result)
                    .iter()
                    .map(|(_, size)| [size.width.raw(), size.height.raw()][axis])
                    .collect::<Vec<_>>();
                assert_eq!(extents, expected, "{direction:?} {capacity} {bases:?}");
            }
        }
    }
}

/// Captured half-unit shares. The exact quotient of each is a tie; the
/// pinned browser's binary64 ratio puts ten of the 361 drawn two-item ties
/// below it. A solver that rounds the exact quotient away from zero gives
/// 410, 2,048, 22 and 488 for the last items of rows one, two, four and six.
#[test]
fn a_half_unit_share_follows_the_binary64_ratio() {
    let cases: &[(i32, &[(i32, f32, f32)], &[i32])] = &[
        (3003, &[(0, 19., 1.), (0, 3., 1.)], &[2594, 409]),
        (3003, &[(0, 7., 1.), (0, 15., 1.)], &[956, 2047]),
        (3003, &[(0, 5., 1.), (0, 1., 1.)], &[2502, 501]),
        (
            21543,
            &[(0, 1., 1.), (0, 1000., 1.), (0, 1., 1.)],
            &[22, 21500, 21],
        ),
        (1079, &[(640, 0., 1.), (640, 0., 1.)], &[540, 539]),
        (1078, &[(640, 0., 1.), (640, 0., 3.)], &[590, 488]),
    ];
    for factory in [flex_factory, exact_layout_flex::general_flex_factory] {
        for &(capacity, items, expected) in cases {
            let parent = BoxStyle {
                size: [LengthValue::Px(capacity as f32 / 64.), LengthValue::Px(8.)],
                ..container()
            };
            let items = items
                .iter()
                .map(|&(basis, grow, shrink)| BoxStyle {
                    flex_grow: grow,
                    flex_shrink: shrink,
                    flex_basis: LengthValue::Px(basis as f32 / 64.),
                    min_size: [LengthValue::Px(0.); 2],
                    ..item(0.)
                })
                .collect::<Vec<_>>();
            let (tree, root) = flat(parent, &items);
            let result = run(tree, root, ConstraintSpace::default(), factory, 1).0;
            let widths = children(&result)
                .iter()
                .map(|(_, size)| size.width.raw())
                .collect::<Vec<_>>();
            assert_eq!(widths, expected, "{capacity}");
        }
    }
}

#[test]
fn flex_distributes_alignment_remainders_in_logical_order() {
    let cases = [
        (
            JustifyContent::SpaceAround,
            AlignContent::SpaceAround,
            [5, 16, 26, 37, 48, 58],
        ),
        (
            JustifyContent::SpaceBetween,
            AlignContent::SpaceBetween,
            [0, 13, 26, 38, 51, 64],
        ),
        (
            JustifyContent::SpaceEvenly,
            AlignContent::SpaceEvenly,
            [9, 18, 27, 36, 46, 55],
        ),
    ];
    let item = BoxStyle {
        size: [LengthValue::Px(0.), LengthValue::Px(0.)],
        ..item(0.)
    };
    for (justify, align, expected) in cases {
        for reverse in [false, true] {
            let parent = BoxStyle {
                size: [LengthValue::Px(1.); 2],
                justify_content: justify,
                flex_direction: if reverse {
                    FlexDirection::RowReverse
                } else {
                    FlexDirection::Row
                },
                ..container()
            };
            let expected = if reverse {
                std::array::from_fn(|i| expected[5 - i])
            } else {
                expected
            };
            let result = children(&solve(parent, &vec![item.clone(); 6]));
            assert_eq!(
                result.iter().map(|(p, _)| p.x.raw()).collect::<Vec<_>>(),
                expected
            );

            let parent = BoxStyle {
                size: [LengthValue::Px(1.); 2],
                align_content: align,
                flex_wrap: if reverse {
                    FlexWrap::WrapReverse
                } else {
                    FlexWrap::Wrap
                },
                ..container()
            };
            let column = BoxStyle {
                flex_basis: LengthValue::Px(1.),
                ..item.clone()
            };
            let result = children(&solve(parent, &vec![column; 6]));
            assert_eq!(
                result.iter().map(|(p, _)| p.y.raw()).collect::<Vec<_>>(),
                expected
            );
        }
    }

    for reverse in [false, true] {
        let parent = BoxStyle {
            size: [LengthValue::Px(1.); 2],
            flex_direction: if reverse {
                FlexDirection::RowReverse
            } else {
                FlexDirection::Row
            },
            ..container()
        };
        let mut item = item.clone();
        item.margin[3] = LengthValue::Auto;
        let result = children(&solve(parent, &vec![item; 6]));
        let expected = if reverse {
            [64, 53, 43, 32, 21, 11]
        } else {
            [11, 21, 32, 43, 53, 64]
        };
        assert_eq!(
            result.iter().map(|(p, _)| p.x.raw()).collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn cold_inline_preserves_custom_block_solver_and_unlinked_refusals() {
    struct CustomBlock;
    impl SolverFrame for CustomBlock {
        fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
            if !budget.charge(1) {
                return FrameStep::Continue;
            }
            let size = LayoutSize {
                width: px(77.),
                height: px(33.),
            };
            let id = ctx.arena.insert(Fragment {
                node: ctx.node,
                key: ctx.key.unwrap(),
                size,
                overflow: LayoutRect {
                    width: size.width,
                    height: size.height,
                    ..Default::default()
                },
                proof: HeightProof::Definite,
                ..Default::default()
            });
            FrameStep::Finish(FrameAnswer::Layout(id))
        }
    }

    // 1. Custom Block solver is never bypassed by Flex cold inline fast path.
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        BoxStyle {
            display: Display::Flex,
            size: [LengthValue::Px(200.), LengthValue::Auto],
            ..Default::default()
        },
    );
    tree.insert(
        Some(root),
        BoxStyle {
            display: Display::Block,
            size: [LengthValue::Px(10.), LengthValue::Px(10.)],
            ..Default::default()
        },
    );
    let mut reg = SolverRegistry::new(|_, _| Ok(Box::new(CustomBlock)));
    exact_layout_flex::register_flex(&mut reg);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, reg);
    job.start(
        root,
        ConstraintSpace {
            available: [Available::Definite(px(200.)), Available::MaxContent],
            ..Default::default()
        },
        Solver::Flex,
    )
    .unwrap();
    let Poll::Done(accepted) = job.step(&mut Budget::new(1024)) else {
        panic!("expected custom block layout to finish");
    };
    let child_id = job
        .arena()
        .get(accepted.root)
        .children
        .get(0)
        .unwrap()
        .fragment;
    let child_size = job.arena().get(child_id).size;
    assert_eq!(child_size.width, px(77.));
    assert_eq!(child_size.height, px(33.));

    // 2. Unlinked Block solver refusal is never bypassed for empty block children.
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        BoxStyle {
            display: Display::Flex,
            size: [LengthValue::Px(200.), LengthValue::Auto],
            ..Default::default()
        },
    );
    tree.insert(
        Some(root),
        BoxStyle {
            display: Display::Block,
            size: [LengthValue::Px(20.), LengthValue::Px(20.)],
            ..Default::default()
        },
    );
    let mut reg = SolverRegistry::new(|_, _| Err(LayoutRefusal::UnlinkedSolver("block")));
    exact_layout_flex::register_flex(&mut reg);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, reg);
    job.start(
        root,
        ConstraintSpace {
            available: [Available::Definite(px(200.)), Available::MaxContent],
            ..Default::default()
        },
        Solver::Flex,
    )
    .unwrap();
    assert!(matches!(
        job.step(&mut Budget::new(1024)),
        Poll::Refused(LayoutRefusal::UnlinkedSolver("block"))
    ));

    // 3. Unlinked Grid solver refusal is never bypassed for grid children inside Flex.
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        BoxStyle {
            display: Display::Flex,
            size: [LengthValue::Px(200.), LengthValue::Auto],
            ..Default::default()
        },
    );
    let grid = tree.insert(
        Some(root),
        BoxStyle {
            display: Display::Grid,
            size: [LengthValue::Px(100.), LengthValue::Px(40.)],
            ..Default::default()
        },
    );
    tree.insert(
        Some(grid),
        BoxStyle {
            display: Display::Block,
            size: [LengthValue::Px(20.), LengthValue::Px(20.)],
            ..Default::default()
        },
    );
    let mut reg = SolverRegistry::new(exact_layout_block::block_factory);
    exact_layout_flex::register_flex(&mut reg);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, reg);
    job.start(
        root,
        ConstraintSpace {
            available: [Available::Definite(px(200.)), Available::MaxContent],
            ..Default::default()
        },
        Solver::Flex,
    )
    .unwrap();
    assert!(matches!(
        job.step(&mut Budget::new(1024)),
        Poll::Refused(LayoutRefusal::UnlinkedSolver("grid"))
    ));
}

#[test]
fn last_baseline_centers_empty_items_in_a_vertical_column() {
    let square = |side| BoxStyle {
        size: [LengthValue::Px(side); 2],
        flex_basis: LengthValue::Auto,
        ..item(0.)
    };
    for direction in [Direction::Ltr, Direction::Rtl] {
        let writing = Writing {
            mode: WritingMode::VerticalRl,
            direction,
        };
        for (flex_wrap, y) in [(FlexWrap::Nowrap, 60.), (FlexWrap::WrapReverse, 0.)] {
            let parent = BoxStyle {
                writing,
                flex_wrap,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::LastBaseline,
                size: [LengthValue::Px(100.), LengthValue::Px(200.)],
                ..container()
            };
            let mut small = square(20.);
            small.writing = writing;
            let (tree, root) = flat(parent, &[square(40.), small]);
            let space = ConstraintSpace {
                writing,
                ..Default::default()
            };
            let boxes = children(&run(tree, root, space, flex_factory, 1).0);
            assert_eq!([boxes[0].0.y, boxes[1].0.y], [px(y), px(y + 10.)]);
        }
    }
}

#[test]
fn growth_keeps_non_growing_items_at_their_clamped_sizes() {
    // A full slice exercises the inline solver.
    let mut capped = item(80.);
    capped.max_size[0] = LengthValue::Px(30.);
    let mut floored = item(10.);
    floored.min_size[0] = LengthValue::Px(20.);
    let mut fill = item(0.);
    fill.flex_grow = 1.;
    let (tree, root) = flat(container(), &[capped, fill, floored]);
    let (result, _) = run(
        tree,
        root,
        ConstraintSpace::default(),
        flex_factory,
        u32::MAX,
    );
    let widths: Vec<_> = children(&result)
        .iter()
        .map(|(_, size)| size.width)
        .collect();
    assert_eq!(widths, [px(30.), px(50.), px(20.)]);
}

#[test]
fn flex_rows_export_the_group_at_each_physical_edge() {
    let child = |align_self, height| BoxStyle {
        size: [LengthValue::Auto, LengthValue::Px(height)],
        align_self,
        ..item(10.)
    };
    let items = [
        child(AlignSelf::Baseline, 40.),
        child(AlignSelf::LastBaseline, 20.),
    ];
    for (flex_wrap, first) in [(FlexWrap::Nowrap, 40.), (FlexWrap::WrapReverse, 20.)] {
        let parent = BoxStyle {
            flex_wrap,
            size: [LengthValue::Px(100.); 2],
            ..container()
        };
        for slice in [1, u32::MAX] {
            let (tree, root) = flat(parent.clone(), &items);
            let (result, _) = run(tree, root, ConstraintSpace::default(), flex_factory, slice);
            let lines = result.fragments[result.root.0 as usize].baselines;
            assert_eq!(lines.first, Some(px(first)));
            assert_eq!(lines.last, Some(px(100.)));
        }
    }
}

#[test]
fn a_cross_axis_auto_margin_excludes_the_item_from_baseline_sharing() {
    let row = BoxStyle {
        flex_direction: FlexDirection::RowReverse,
        size: [LengthValue::Px(100.); 2],
        ..container()
    };
    let mut end = BoxStyle {
        align_self: AlignSelf::Baseline,
        size: [LengthValue::Auto, LengthValue::Px(20.)],
        ..item(20.)
    };
    end.margin[0] = LengthValue::Auto;
    let start = BoxStyle {
        align_self: AlignSelf::FlexStart,
        size: [LengthValue::Auto, LengthValue::Px(40.)],
        ..item(20.)
    };
    let result = solve(row, &[end, start]);
    let lines = result.fragments[result.root.0 as usize].baselines;
    assert_eq!(lines.first, Some(px(40.)));
    assert_eq!(lines.last, Some(px(100.)));
}

#[test]
fn a_capped_row_offers_its_used_width_to_a_fit_content_item() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        BoxStyle {
            size: [LengthValue::Auto; 2],
            max_size: [LengthValue::Px(150.), LengthValue::Auto],
            ..container()
        },
    );
    let row = tree.insert(
        Some(root),
        BoxStyle {
            size: [
                LengthValue::Keyword(SizeKeyword::FitContent),
                LengthValue::Auto,
            ],
            flex_shrink: 0.,
            flex_wrap: FlexWrap::Wrap,
            gap: [LengthValue::Px(8.); 2],
            ..container()
        },
    );
    for width in [80., 120.] {
        tree.insert(
            Some(row),
            BoxStyle {
                size: [LengthValue::Px(width), LengthValue::Px(37.)],
                ..container()
            },
        );
    }
    let result = run(tree, root, ConstraintSpace::default(), flex_factory, 1).0;
    assert_eq!(
        children(&result)[0].1,
        LayoutSize {
            width: px(150.),
            height: px(82.)
        }
    );
}
