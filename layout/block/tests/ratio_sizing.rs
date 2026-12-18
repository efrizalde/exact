//! Aspect-ratio minima through the registered formatting contexts.
mod common;
use common::*;
use exact_layout::*;

#[test]
fn nested_flex_resolves_its_inline_ratio_floor_before_layout() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        BoxStyle {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Start,
            ..sized(120., 70.)
        },
    );
    let nested = tree.insert(
        Some(root),
        BoxStyle {
            display: Display::Flex,
            size: [LengthValue::Auto, LengthValue::Px(54.)],
            aspect_ratio: Some(AspectRatio::new(1., 1.)),
            ..Default::default()
        },
    );
    tree.insert(
        Some(nested),
        BoxStyle {
            min_size: [LengthValue::Px(83.), LengthValue::Auto],
            ..block()
        },
    );
    let mut job = session(tree);
    job.start(root, space(120), Solver::Flex).unwrap();
    let expected = finish(&mut job, 1);
    let root = job.arena().get(expected.root);
    let nested = job.arena().get(root.children.get(0).unwrap().fragment);
    let child = job.arena().get(nested.children.get(0).unwrap().fragment);
    assert_eq!(nested.size.width, px(83));
    assert_eq!(nested.size.height, px(54));
    assert_eq!(child.size.width, px(83));
}

#[test]
fn block_ratio_contribution_grows_to_min_content_once() {
    for (text, expected) in [("xx xx xx", 60), ("xxxxx xx", 80)] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        let wrapper = tree.insert(
            Some(root),
            BoxStyle {
                display: Display::InlineBlock,
                ..block()
            },
        );
        let text_block = tree.insert(
            Some(wrapper),
            BoxStyle {
                aspect_ratio: Some(AspectRatio::new(1., 1.)),
                size: [LengthValue::Auto, LengthValue::Px(60.)],
                ..block()
            },
        );
        tree.set_text(text_block, text.into());
        tree.insert(
            Some(root),
            BoxStyle {
                display: Display::InlineBlock,
                ..sized(10., 10.)
            },
        );
        let mut job = session(tree);
        let result = run(&mut job, root, 220, 1);
        let parent = job.arena().get(result.root);
        let wrapper = job.arena().get(parent.children.get(0).unwrap().fragment);
        let ratio = job.arena().get(wrapper.children.get(0).unwrap().fragment);
        assert_eq!(wrapper.size.width, px(expected), "{text:?}");
        assert_eq!(ratio.size.width, px(expected), "{text:?}");
        assert_eq!(
            parent.children.get(1).unwrap().offset.x,
            px(expected),
            "{text:?}"
        );
    }
}

#[test]
fn a_saturated_maximum_still_wraps_columns() {
    for (max_height, width, second_x) in [
        (LengthValue::Auto, 30, 0),
        (LengthValue::Px(40_000_000.), 60, 30),
    ] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, sized(275., 300.));
        let columns = tree.insert(
            Some(root),
            BoxStyle {
                position: Position::Absolute,
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                flex_wrap: FlexWrap::Wrap,
                max_size: [LengthValue::Auto, max_height],
                ..Default::default()
            },
        );
        for _ in 0..2 {
            tree.insert(
                Some(columns),
                BoxStyle {
                    flex_shrink: 0.,
                    ..sized(30., 20_000_000.)
                },
            );
        }
        let mut job = session(tree);
        let result = run(&mut job, root, 275, 1);
        let root = job.arena().get(result.root);
        let columns = job.arena().get(root.children.get(0).unwrap().fragment);
        assert_eq!(columns.size.width, px(width), "{max_height:?}");
        assert_eq!(
            columns.children.get(1).unwrap().offset.x,
            px(second_x),
            "{max_height:?}"
        );
    }
}

#[test]
fn ratio_cross_caps_distinguish_rows_columns_and_orthogonal_items() {
    for (direction, orthogonal, expected) in [
        (FlexDirection::Row, false, 123),
        (FlexDirection::Column, false, 72),
        (FlexDirection::Row, true, 72),
    ] {
        let mut tree = SimpleTree::default();
        let main = usize::from(direction == FlexDirection::Column);
        let mut container = [LengthValue::Px(150.); 2];
        container[main] = LengthValue::Px(58.);
        let root = tree.insert(
            None,
            BoxStyle {
                display: Display::Flex,
                flex_direction: direction,
                align_items: AlignItems::Start,
                size: container,
                ..block()
            },
        );
        let writing = if orthogonal {
            Writing {
                mode: WritingMode::SidewaysRl,
                ..Default::default()
            }
        } else {
            Writing::default()
        };
        let cross = 1 - (main ^ usize::from(orthogonal));
        let mut item = block();
        item.writing = writing;
        item.display = if orthogonal {
            Display::Flex
        } else {
            Display::Block
        };
        item.aspect_ratio = Some(AspectRatio::new(1., 1.));
        item.size[cross] = LengthValue::Px(83.);
        item.min_size[cross] = LengthValue::Px(72.);
        item.max_size[cross] = LengthValue::Px(61.);
        let item = tree.insert(Some(root), item);
        let mut child = sized(12., 12.);
        child.writing = writing;
        child.size[1 - cross] = LengthValue::Px(123.);
        if orthogonal {
            child.display = Display::Flex;
            child.min_size[1 - cross] = LengthValue::Px(123.);
        }
        tree.insert(Some(item), child);
        let mut job = session(tree);
        if orthogonal {
            assert_eq!(
                job.start(root, space(150), Solver::Flex),
                Err(LayoutRefusal::UnsupportedWritingMode)
            );
            continue;
        }
        job.start(root, space(150), Solver::Flex).unwrap();
        let accepted = finish(&mut job, 1);
        let parent = job.arena().get(accepted.root);
        let item = job.arena().get(parent.children.get(0).unwrap().fragment);
        let dimensions = [item.size.width, item.size.height];
        assert_eq!(dimensions[main], px(expected), "{direction:?} {orthogonal}");
        assert_eq!(dimensions[1 - main], px(72));
    }
}

#[test]
fn equal_ratio_stretch_resolves_percentages_with_a_definite_single_line() {
    for (wrap, height, expected) in [
        (FlexWrap::Nowrap, LengthValue::Auto, 63),
        (FlexWrap::Nowrap, LengthValue::Px(153.), 153),
        (FlexWrap::Wrap, LengthValue::Px(153.), 63),
    ] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(
            None,
            BoxStyle {
                display: Display::Flex,
                flex_wrap: wrap,
                size: [LengthValue::Px(126.), height],
                ..block()
            },
        );
        let item = tree.insert(
            Some(root),
            BoxStyle {
                aspect_ratio: Some(AspectRatio::new(2., 1.)),
                size: [LengthValue::Px(126.), LengthValue::Auto],
                ..block()
            },
        );
        tree.insert(Some(item), sized(10., 90.));
        tree.insert(
            Some(item),
            BoxStyle {
                size: [LengthValue::Px(10.), LengthValue::Percent(1.)],
                ..block()
            },
        );
        let mut job = session(tree);
        job.start(root, space(126), Solver::Flex).unwrap();
        let accepted = finish(&mut job, 1);
        let parent = job.arena().get(accepted.root);
        let item = job.arena().get(parent.children.get(0).unwrap().fragment);
        let child = job.arena().get(item.children.get(1).unwrap().fragment);
        assert_eq!(item.size.height, px(153), "{wrap:?} {height:?}");
        assert_eq!(child.size.height, px(expected), "{wrap:?} {height:?}");
    }
}

#[test]
fn a_stretched_ratio_realigns_after_margin_and_content_edits() {
    use LengthValue::{Auto, Keyword, Px};
    let aligned = |margin| BoxStyle {
        grid_item: GridItemStyle {
            justify_self: GridAlignment::Standard(AlignSelf::Center),
            ..Default::default()
        },
        size: [Auto, Keyword(SizeKeyword::Stretch)],
        margin: [Px(margin), Px(10.), Px(margin), Px(10.)],
        aspect_ratio: Some(AspectRatio::new(1., 1.)),
        ..block()
    };
    let layout = |budget, warm| {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        let parent = tree.insert(Some(root), sized(180., 110.));
        let item = tree.insert(Some(parent), aligned(10.));
        let content = tree.insert(Some(item), sized(60., 20.));
        let solvers = registry().with_configured_factory(|q| {
            (q.solver == Solver::Block).then(|| {
                let frame = exact_layout_block::BlockFrame::new(&q.kind).with_block_alignment();
                Ok(Box::new(frame) as Box<dyn SolverFrame>)
            })
        });
        let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
        let read = |job: &mut LayoutSession, width, x| {
            let id = run(job, root, 180, budget).root;
            let outer = job.arena().get(id);
            let parent = job.arena().get(outer.children.get(0).unwrap().fragment);
            let child = parent.children.get(0).unwrap();
            let size = job.arena().get(child.fragment).size;
            assert_eq!(
                [size.width, size.height, child.offset.x],
                [width, 110, x].map(px)
            );
            canonicalize_fragment_tree(job.arena(), id)
        };
        if warm {
            read(&mut job, 110, 45);
        }
        for (node, style, width, x) in [
            (content, sized(96., 20.), 110, 42),
            (item, aligned(-10.), 110, 25),
            (content, sized(150., 20.), 150, 15),
            (item, aligned(10.), 150, 15),
            (content, sized(96., 20.), 110, 42),
        ] {
            assert_eq!(
                job.write(move |tree| tree.set_style(node, style)),
                WriteDisposition::Applied
            );
            if warm {
                read(&mut job, width, x);
            }
        }
        read(&mut job, 110, 42)
    };
    let fresh = layout(1, false);
    assert_eq!(layout(1, true), fresh);
    assert_eq!(layout(u32::MAX, true), fresh);
    assert_eq!(layout(u32::MAX, false), fresh);
}
