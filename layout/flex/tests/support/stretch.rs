use super::*;

#[test]
fn stretch_limits_follow_the_flex_line_but_percentages_keep_their_basis() {
    use LengthValue::{Auto, Keyword, Percent, Px};
    let stretch = Keyword(SizeKeyword::Stretch);
    for (direction, cross) in [(FlexDirection::Row, 1), (FlexDirection::Column, 0)] {
        for (wrap, fit) in [
            (FlexWrap::Nowrap, 94.0_f32),
            (FlexWrap::Wrap, 144.),
            (FlexWrap::WrapReverse, 144.),
        ] {
            let mut parent = BoxStyle {
                size: [Px(200.); 2],
                flex_direction: direction,
                flex_wrap: wrap,
                align_items: AlignItems::Start,
                align_content: AlignContent::Start,
                ..container()
            };
            parent.size[cross] = Px(100.);
            let mut peer = item(10.);
            peer.size[cross] = Px(150.);
            for (size, min, max, expected) in [
                (Px(0.), stretch, Auto, fit),
                (Px(200.), Auto, stretch, fit),
                (Px(10.), Auto, stretch, 10.),
                (Px(120.), stretch, Auto, fit.max(120.)),
                (Percent(0.5), Auto, stretch, 50.),
                (Auto, stretch, Auto, fit),
            ] {
                let mut child = item(10.);
                child.margin = [Px(3.); 4];
                child.size[cross] = size;
                child.min_size[cross] = min;
                child.max_size[cross] = max;
                let items = [child, peer.clone()];
                for budget in [1, u32::MAX] {
                    let (tree, root) = flat(parent.clone(), &items);
                    let (tree, _) =
                        run(tree, root, ConstraintSpace::default(), flex_factory, budget);
                    let size = children(&tree)[0].1;
                    let mut dimensions = [px(10.); 2];
                    dimensions[cross] = px(expected);
                    assert_eq!(
                        [size.width, size.height],
                        dimensions,
                        "{direction:?} {wrap:?} {budget}"
                    );
                }
            }
        }
    }
}

#[test]
fn main_axis_stretch_fits_the_margin_box_at_both_budgets() {
    use LengthValue::{Auto, Keyword, Px};
    let stretch = Keyword(SizeKeyword::Stretch);
    for (direction, main) in [(FlexDirection::Row, 0), (FlexDirection::Column, 1)] {
        let mut parent = BoxStyle {
            size: [Px(60.); 2],
            flex_direction: direction,
            ..container()
        };
        parent.size[main] = Px(100.);
        for (preferred, min, max) in [
            (stretch, Auto, Auto),
            (Px(0.), stretch, Auto),
            (Px(120.), Auto, stretch),
        ] {
            let mut child = BoxStyle {
                size: [Px(20.); 2],
                flex_basis: Auto,
                flex_shrink: 0.,
                margin: [Px(5.); 4],
                ..item(20.)
            };
            child.size[main] = preferred;
            child.min_size[main] = min;
            child.max_size[main] = max;
            for budget in [1, u32::MAX] {
                let (tree, root) = flat(parent.clone(), &[child.clone()]);
                let (tree, _) = run(tree, root, ConstraintSpace::default(), flex_factory, budget);
                let size = children(&tree)[0].1;
                assert_eq!(
                    [size.width, size.height][main],
                    px(90.),
                    "{direction:?} {preferred:?} {min:?} {max:?} {budget}"
                );
            }
        }
    }
}

#[test]
fn a_negative_sibling_margin_cannot_grow_an_item_past_a_stretch_maximum() {
    use LengthValue::{Keyword, Px};
    let mut grow = BoxStyle {
        flex_grow: 1.,
        ..item(0.)
    };
    grow.max_size[0] = Keyword(SizeKeyword::Stretch);
    let mut peer = BoxStyle {
        flex_shrink: 0.,
        ..item(20.)
    };
    peer.margin[3] = Px(-60.);
    for budget in [1, u32::MAX] {
        let (tree, root) = flat(container(), &[grow.clone(), peer.clone()]);
        let (tree, _) = run(tree, root, ConstraintSpace::default(), flex_factory, budget);
        let items = children(&tree);
        assert_eq!(items[0].1.width, px(100.), "budget {budget}");
        assert_eq!(items[1].0.x, px(40.));
    }
}

#[test]
fn nested_flex_keeps_its_stretch_minimum_when_a_baseline_requires_measurement() {
    use LengthValue::{Auto, Keyword, Px};
    for budget in [1, u32::MAX] {
        let parent = BoxStyle {
            size: [Px(200.), Px(120.)],
            align_items: AlignItems::Baseline,
            ..container()
        };
        let child = BoxStyle {
            size: [Px(40.), Auto],
            min_size: [Auto, Keyword(SizeKeyword::Stretch)],
            flex_direction: FlexDirection::Column,
            flex_basis: Px(40.),
            ..container()
        };
        let (mut tree, root) = flat(parent, &[child]);
        let nested = tree.children(root)[0];
        tree.insert(Some(nested), item(10.));
        let (tree, _) = run(tree, root, ConstraintSpace::default(), flex_factory, budget);
        assert_eq!(children(&tree)[0].1.height, px(120.), "budget {budget}");
    }
}

#[test]
fn a_vertical_baseline_row_gives_a_nested_column_its_used_content_height() {
    let solve = |wrap, budget| {
        let mut tree = SimpleTree::default();
        let writing = Writing {
            mode: WritingMode::VerticalRl,
            ..Default::default()
        };
        let root = tree.insert(
            None,
            BoxStyle {
                writing,
                size: [LengthValue::Px(100.), LengthValue::Px(200.)],
                flex_wrap: wrap,
                align_items: AlignItems::Baseline,
                ..container()
            },
        );
        let column = tree.insert(
            Some(root),
            BoxStyle {
                size: [LengthValue::Px(160.), LengthValue::Px(40.)],
                min_size: [LengthValue::Auto, LengthValue::Px(0.)],
                flex_direction: FlexDirection::Column,
                padding: [LengthValue::Percent(0.3); 4],
                margin: [LengthValue::Percent(0.1); 4],
                ..container()
            },
        );
        tree.insert(
            Some(column),
            BoxStyle {
                size: [
                    LengthValue::Px(10.),
                    LengthValue::Keyword(SizeKeyword::Stretch),
                ],
                flex_shrink: 0.,
                ..container()
            },
        );
        tree.insert(
            Some(root),
            BoxStyle {
                writing,
                size: [LengthValue::Px(20.); 2],
                ..container()
            },
        );
        let space = ConstraintSpace {
            writing,
            ..Default::default()
        };
        run(tree, root, space, flex_factory, budget).0
    };
    for wrap in [FlexWrap::Nowrap, FlexWrap::Wrap] {
        let sliced = solve(wrap, 1);
        let child =
            |index: usize| sliced.fragments[index].children.get(0).unwrap().fragment.0 as usize;
        let column = child(sliced.root.0 as usize);
        let inner = &sliced.fragments[child(column)];
        assert!(inner.size.height > LayoutUnit::ZERO);
        assert_eq!(
            inner.size.height,
            sliced.fragments[column].size.height - px(60.)
        );
        assert_eq!(solve(wrap, u32::MAX), sliced);
    }
}
