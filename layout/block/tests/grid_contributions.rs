//! Grid contributions and overflow through the registered block and grid solvers.
mod common;
use common::*;
use exact_layout::*;

fn length(n: f32) -> GridTrackSize {
    GridTrackSize::Length(LengthValue::Px(n))
}

fn grid(first_column: GridTrackSize, row: f32) -> BoxStyle {
    BoxStyle {
        display: Display::Grid,
        grid: GridStyle {
            columns: vec![first_column, length(10.)],
            rows: vec![length(row)],
        },
        justify_content: JustifyContent::Start,
        ..Default::default()
    }
}

fn column_offset(tree: SimpleTree, root: NodeKey) -> LayoutUnit {
    let mut job = session(tree);
    job.start(root, space(250), Solver::Grid).unwrap();
    let accepted = finish(&mut job, 1);
    job.arena()
        .get(accepted.root)
        .children
        .get(1)
        .unwrap()
        .offset
        .x
}

#[test]
fn fixed_track_cap_preserves_a_definite_item_contribution() {
    let mut tree = SimpleTree::default();
    let track = GridTrackSize::MinMax(Box::new((GridTrackSize::Auto, length(62.))));
    let root = tree.insert(None, grid(track, 28.));
    tree.insert(Some(root), sized(123., 10.));
    tree.insert(Some(root), sized(10., 10.));
    assert_eq!(column_offset(tree, root), px(123));
}

#[test]
fn stretched_items_use_their_minimum_when_sizing_automatic_rows() {
    use LengthValue::{Auto, Keyword, Percent, Px};
    let stretch = Keyword(SizeKeyword::Stretch);
    let capped = GridTrackSize::MinMax(Box::new((GridTrackSize::Auto, length(120.))));
    for (row, minimum, tall) in [
        (GridTrackSize::Auto, Auto, 150),
        (GridTrackSize::Auto, stretch, 100),
        (GridTrackSize::Auto, Percent(0.5), 100),
        (capped.clone(), Auto, 120),
        (capped, Px(0.), 100),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let mut parent = sized(180., 100.);
            parent.display = Display::Grid;
            parent.grid.columns = vec![length(60.), length(40.), length(40.), length(40.)];
            parent.grid.rows = vec![row.clone()];
            let root = tree.insert(None, parent);
            let mut item = block();
            item.size = [Px(40.), stretch];
            item.min_size[1] = minimum;
            let item = tree.insert(Some(root), item);
            let inner = tree.insert(Some(item), sized(40., 150.));
            // Four items let a later edit take the row patch path.
            for _ in 0..3 {
                tree.insert(Some(root), sized(40., 20.));
            }
            let mut job = session(tree);
            for (height, expected) in [(None, tall), (Some(50.), 100), (Some(150.), tall)] {
                if let Some(height) = height {
                    assert_eq!(
                        job.write(move |tree| tree.set_style(inner, sized(40., height))),
                        WriteDisposition::Applied
                    );
                }
                job.start(root, space(180), Solver::Grid).unwrap();
                let id = finish(&mut job, budget).root;
                let parent = job.arena().get(id);
                let child = job.arena().get(parent.children.get(0).unwrap().fragment);
                assert_eq!(
                    child.size.height,
                    px(expected),
                    "{row:?} {minimum:?} {height:?} budget {budget}"
                );
            }
        }
    }
}

#[test]
fn a_grid_maximum_only_resizes_rows_that_depend_on_the_resolved_height() {
    use GridTrackSize::{Auto, Fr, MinMax};
    use LengthValue::{Keyword, Percent, Px};
    let capped = MinMax(Box::new((Auto, length(120.))));
    let cap = Px(100.);
    for (row, gap, maximum, outer, height, next) in [
        (Auto, Percent(0.1), LengthValue::Auto, 170, 133, 150),
        (Auto, Px(0.), cap, 100, 150, 150),
        (capped, Px(0.), cap, 100, 120, 120),
        (Fr(1.), Px(0.), cap, 100, 80, 80),
        (Auto, Percent(0.1), cap, 100, 70, 80),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let mut parent = block();
            parent.display = Display::Grid;
            parent.size[0] = Px(140.);
            parent.max_size[1] = maximum;
            parent.grid.columns = vec![length(140.)];
            parent.grid.rows = vec![row.clone(), length(20.)];
            parent.gap[1] = gap;
            let root = tree.insert(None, parent);
            let mut item = block();
            item.size[1] = Keyword(SizeKeyword::Stretch);
            item.min_size[1] = Px(0.);
            let item = tree.insert(Some(root), item);
            tree.insert(Some(item), sized(20., 150.));
            tree.insert(Some(root), block());

            let mut job = session(tree);
            job.start(root, space(140), Solver::Grid).unwrap();
            let id = finish(&mut job, budget).root;
            let grid = job.arena().get(id);
            let first = job.arena().get(grid.children.get(0).unwrap().fragment);
            let second = grid.children.get(1).unwrap();
            assert_eq!(grid.size.height, px(outer));
            assert_eq!(first.size.height, px(height), "{row:?} {gap:?} {budget}");
            assert_eq!(second.offset.y, px(next));
        }
    }
}

#[test]
fn a_column_that_uses_the_rows_size_can_shrink_a_stretched_ratio_item() {
    use GridTrackSize::{Auto, Fr};
    use LengthValue::{Keyword, Px};
    let stretch = Keyword(SizeKeyword::Stretch);
    let content = Keyword(SizeKeyword::MinContent);
    for (column, width, minimum, expected) in [
        (Auto, stretch, Px(0.), 80),
        (length(200.), stretch, Px(0.), 100),
        (Auto, Px(200.), Px(0.), 100),
        (Fr(1.), stretch, LengthValue::Auto, 80),
        (Fr(1.), stretch, Px(0.), 100),
        (Fr(1.), content, Px(0.), 80),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let mut grid = block();
            grid.display = Display::Grid;
            grid.size[0] = Px(200.);
            grid.max_size[1] = Px(100.);
            grid.grid.columns = vec![column.clone()];
            grid.grid.rows = vec![Auto, length(20.)];
            let root = tree.insert(None, grid);
            let mut item = block();
            item.size = [width, stretch];
            item.min_size = [minimum, Px(0.)];
            item.aspect_ratio = Some(AspectRatio::new(2., 1.));
            let item = tree.insert(Some(root), item);
            tree.insert(Some(item), sized(200., 30.));
            tree.insert(Some(root), sized(20., 20.));
            let mut job = session(tree);
            job.start(root, space(200), Solver::Grid).unwrap();
            let id = finish(&mut job, budget).root;
            let grid = job.arena().get(id);
            let first = job.arena().get(grid.children.get(0).unwrap().fragment);
            assert_eq!(grid.size.height, px(100));
            assert_eq!(
                first.size.height,
                px(expected),
                "{column:?} {width:?} {minimum:?} budget {budget}"
            );
            assert_eq!(grid.children.get(1).unwrap().offset.y, px(expected));
        }
    }
}

#[test]
fn row_contribution_uses_block_size_after_alignment() {
    for (align, margin) in [
        (AlignSelf::Start, LengthValue::Px(0.)),
        (AlignSelf::Stretch, LengthValue::Auto),
    ] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, grid(GridTrackSize::Auto, 178.));
        let mut ratio = block();
        ratio.aspect_ratio = Some(AspectRatio::new(1., 1.));
        ratio.grid_item.align_self = GridAlignment::Standard(align);
        ratio.margin[0] = margin;
        let item = tree.insert(Some(root), ratio);
        tree.insert(Some(item), sized(0., 17.));
        tree.insert(Some(root), sized(10., 10.));
        assert_eq!(column_offset(tree, root), px(0), "{align:?} {margin:?}");
    }
}

#[test]
fn resolved_grid_row_is_the_ratio_percentage_basis() {
    for (calc, expected) in [(false, 93), (true, 97)] {
        let mut tree = SimpleTree::default();
        let height = if calc {
            LengthValue::Calc(tree.calc.insert(CalcExpression {
                px: 4.,
                fraction: 0.5,
                ..Default::default()
            }))
        } else {
            LengthValue::Percent(0.5)
        };
        let root = tree.insert(None, grid(GridTrackSize::Auto, 186.));
        let mut ratio = block();
        ratio.aspect_ratio = Some(AspectRatio::new(1., 1.));
        ratio.size[1] = height;
        tree.insert(Some(root), ratio);
        tree.insert(Some(root), sized(10., 10.));
        let mut job = session(tree);
        job.start(root, space(250), Solver::Grid).unwrap();
        let accepted = finish(&mut job, 1);
        let f = job.arena().get(accepted.root);
        assert_eq!(f.children.get(1).unwrap().offset.x, px(expected));
        assert_eq!(
            job.arena()
                .get(f.children.get(0).unwrap().fragment)
                .size
                .width,
            px(expected)
        );
    }
}

#[test]
fn intrinsic_grid_width_includes_a_stretched_ratio_item() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, block());
    let wrapper = tree.insert(
        Some(root),
        BoxStyle {
            display: Display::InlineBlock,
            ..block()
        },
    );
    let grid = tree.insert(Some(wrapper), grid(GridTrackSize::Auto, 86.));
    let mut ratio = block();
    ratio.aspect_ratio = Some(AspectRatio::new(1., 1.));
    ratio.grid_item.align_self = GridAlignment::Standard(AlignSelf::Stretch);
    tree.insert(Some(grid), ratio);
    tree.insert(Some(grid), sized(10., 10.));
    tree.insert(
        Some(root),
        BoxStyle {
            display: Display::InlineBlock,
            ..sized(10., 10.)
        },
    );
    let mut job = session(tree);
    let accepted = run(&mut job, root, 250, 1);
    let parent = job.arena().get(accepted.root);
    let wrapper = job.arena().get(parent.children.get(0).unwrap().fragment);
    assert_eq!(wrapper.size.width, px(96));
    let grid = job.arena().get(wrapper.children.get(0).unwrap().fragment);
    let item = job.arena().get(grid.children.get(0).unwrap().fragment);
    assert_eq!(grid.size.width, px(96));
    assert_eq!(item.size.width, px(86));
    assert_eq!(grid.children.get(1).unwrap().offset.x, px(86));
    assert_eq!(parent.children.get(1).unwrap().offset.x, px(96));
}

#[test]
fn clipped_line_overflow_stays_inside_the_grid_item() {
    for (overflow, expected) in [(Overflow::Hidden, 7), (Overflow::Visible, 22)] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, grid(length(80.), 7.));
        let mut text = sized(80., 5.);
        text.padding[0] = LengthValue::Px(2.);
        text.overflow = [overflow; 2];
        let text = tree.insert(Some(root), text);
        tree.set_text(text, "test".into());
        tree.set_text_style(
            text,
            TextStyle {
                line_height: Some(px(20)),
                ..Default::default()
            },
        );
        let mut job = session(tree);
        job.start(root, space(250), Solver::Grid).unwrap();
        let accepted = finish(&mut job, 1);
        let container = job.arena().get(accepted.root);
        let child = job.arena().get(container.children.get(0).unwrap().fragment);
        assert_eq!(child.overflow.height, px(22));
        assert_eq!(container.overflow.height, px(expected), "{overflow:?}");
    }
}

#[test]
fn a_fitted_empty_item_keeps_the_column_offer_across_row_edits() {
    use LengthValue::{Auto, Px};
    let build = || {
        let mut tree = SimpleTree::default();
        let root = tree.insert(
            None,
            BoxStyle {
                display: Display::Grid,
                size: [Px(200.), Auto],
                grid: GridStyle {
                    columns: vec![GridTrackSize::Auto, length(100.)],
                    rows: vec![],
                },
                justify_content: JustifyContent::Start,
                ..block()
            },
        );
        let plain = BoxStyle {
            size: [Auto, Px(20.)],
            ..block()
        };
        tree.insert(
            Some(root),
            BoxStyle {
                padding: [Px(0.), Px(10.), Px(0.), Px(10.)],
                grid_item: GridItemStyle {
                    justify_self: GridAlignment::Standard(AlignSelf::Start),
                    ..Default::default()
                },
                ..plain.clone()
            },
        );
        tree.insert(Some(root), plain.clone());
        tree.insert(
            Some(root),
            BoxStyle {
                size: [Px(80.), Auto],
                ..block()
            },
        );
        let last = tree.insert(Some(root), plain);
        (tree, root, last)
    };
    let layout = |budget, initial| {
        let (tree, root, last) = build();
        let mut job = session(tree);
        let solve = |job: &mut LayoutJob| {
            job.start(root, space(200), Solver::Grid).unwrap();
            let id = finish(job, budget).root;
            let parent = job.arena().get(id);
            let first = parent.children.get(0).unwrap();
            assert_eq!(job.arena().get(first.fragment).size.width, px(20));
            assert_eq!(parent.children.get(3).unwrap().offset.x, px(80));
            id
        };
        if initial {
            solve(&mut job);
        }
        let changed = BoxStyle {
            size: [Auto, Px(30.)],
            ..block()
        };
        assert_eq!(
            job.write(move |t| t.set_style(last, changed)),
            WriteDisposition::Applied
        );
        let id = solve(&mut job);
        canonicalize_fragment_tree(job.arena(), id)
    };
    assert_eq!(layout(u32::MAX, true), layout(1, false));
}
