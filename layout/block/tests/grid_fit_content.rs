mod common;

use common::*;
use exact_layout::*;

#[test]
fn crossed_insets_leave_room_for_negative_margins_at_both_budgets() {
    use LengthValue::Px;
    for (display, solver) in [
        (Display::Flex, Solver::Flex),
        (Display::Block, Solver::Block),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display,
                    position: Position::Relative,
                    ..sized(200., 120.)
                },
            );
            let mut positioned = BoxStyle {
                display: Display::Flex,
                position: Position::Absolute,
                inset: [Px(110.); 4],
                margin: [Px(-15.); 4],
                ..block()
            };
            let stretch = GridAlignment::Standard(AlignSelf::Stretch);
            positioned.grid_item.justify_self = stretch;
            positioned.grid_item.align_self = stretch;
            let node = tree.insert(Some(root), positioned);
            if display == Display::Block {
                tree.insert(Some(node), sized(1., 1.));
            }
            let mut job = session(tree);
            job.start(root, space(200), solver).unwrap();
            let parent = finish(&mut job, budget).root;
            let parent = job.arena().get(parent);
            let child = parent.children.get(0).unwrap();
            let offset = child.offset;
            let f = job.arena().get(child.fragment);
            assert_eq!(
                [offset.x, offset.y, f.size.width, f.size.height],
                [px(95), px(95), px(30), px(30)],
                "{display:?} budget {budget}",
            );
        }
    }
}

#[test]
fn positioned_auto_margins_split_from_the_childs_logical_start() {
    use LengthValue::{Auto, Px};
    let unit = LayoutUnit::from_raw(1);
    let ltr = Writing::default();
    let rtl = Writing {
        direction: Direction::Rtl,
        ..ltr
    };
    let vertical = Writing {
        mode: WritingMode::VerticalRl,
        ..ltr
    };
    let reversed = Writing {
        direction: Direction::Rtl,
        ..vertical
    };
    let split = px(0) - unit;
    for display in [Display::Block, Display::Flex, Display::Grid] {
        for (container, overflow) in [
            (ltr, [px(10), split]),
            (rtl, [px(-10) - unit, split]),
            (vertical, [split, px(10)]),
            (reversed, [split, px(-10) - unit]),
        ] {
            for budget in [1, u32::MAX] {
                let mut offer = space(100);
                offer.writing = container;
                let mut tree = SimpleTree::default();
                let root = tree.insert(
                    None,
                    BoxStyle {
                        display,
                        writing: offer.writing,
                        position: Position::Relative,
                        ..sized(100., 100.)
                    },
                );
                let cases = [
                    (ltr, 40., [px(30) - unit; 2]),
                    (rtl, 40., [px(30), px(30) - unit]),
                    (reversed, 40., [px(30); 2]),
                    (reversed, 100., overflow),
                ];
                for (writing, size, _) in cases {
                    let side = size + 1. / LayoutUnit::SCALE as f32;
                    tree.insert(
                        Some(root),
                        BoxStyle {
                            writing,
                            position: Position::Absolute,
                            inset: [Px(10.); 4],
                            margin: [Auto; 4],
                            ..sized(side, side)
                        },
                    );
                }
                let mut job = session(tree);
                job.start(root, offer, display.child_solver()).unwrap();
                let id = finish(&mut job, budget).root;
                let parent = job.arena().get(id);
                for (i, (writing, size, expected)) in cases.into_iter().enumerate() {
                    let at = parent.children.get(i).unwrap().offset;
                    assert_eq!(
                        [at.x, at.y],
                        expected,
                        "{display:?} {container:?} {writing:?} {size} budget {budget}",
                    );
                }
            }
        }
    }
}

#[test]
fn positioned_margins_credit_clearance_only_at_padding_edges() {
    use LengthValue::{Auto, Px};
    for (display, direction, expected_x) in [
        (Display::Block, Direction::Ltr, 50),
        (Display::Flex, Direction::Ltr, 50),
        (Display::Grid, Direction::Ltr, 80),
        (Display::Grid, Direction::Rtl, 20),
    ] {
        let mut tree = SimpleTree::default();
        let mut offer = space(120);
        offer.writing.direction = direction;
        let mut parent = BoxStyle {
            display,
            writing: offer.writing,
            position: Position::Relative,
            absolute_clearance: physical_sides([px(8), px(6), px(12), px(14)]),
            ..sized(120., 120.)
        };
        let mut child = BoxStyle {
            position: Position::Absolute,
            inset: [Px(4.), Px(20.), Px(20.), Px(20.)],
            inset_credit: 0b1011,
            margin: [Auto; 4],
            ..sized(20., 20.)
        };
        if display == Display::Grid {
            parent.grid.columns = vec![GridTrackSize::Length(Px(60.)); 2];
            child.grid_item.placement[0][0] = GridLine::Line(2);
        }
        let root = tree.insert(None, parent);
        tree.insert(Some(root), child);
        let mut job = session(tree);
        job.start(root, offer, display.child_solver()).unwrap();
        let id = finish(&mut job, 1).root;
        let at = job.arena().get(id).children.get(0).unwrap().offset;
        // The top credit stops at zero. The bottom inset still starts
        // inside the clearance, so the box is centered between 8 and 88.
        assert_eq!(
            [at.x, at.y],
            [px(expected_x), px(38)],
            "{display:?} {direction:?}",
        );
    }
}

#[test]
fn positioned_stretch_fits_the_space_left_by_insets() {
    use LengthValue::{Auto, Keyword, Percent, Px};
    let stretch = Keyword(SizeKeyword::Stretch);
    for budget in [1, u32::MAX] {
        for (container, solver) in [
            (Display::Block, Solver::Block),
            (Display::Flex, Solver::Flex),
            (Display::Grid, Solver::Grid),
        ] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display: container,
                    position: Position::Relative,
                    padding: [Px(5.); 4],
                    ..sized(90., 70.)
                },
            );
            let mut expected = Vec::new();
            for display in [Display::Block, Display::Flex, Display::Grid] {
                for (size, min, max) in [
                    (stretch, Auto, Auto),
                    (stretch, stretch, Px(20.)),
                    (Px(0.), stretch, Auto),
                    (Px(200.), Auto, stretch),
                ] {
                    for (inset, width, height) in [
                        ([Px(10.), Px(15.), Auto, Auto], 75, 60),
                        ([Auto, Auto, Px(12.), Px(20.)], 70, 58),
                        ([Percent(0.25); 4], 40, 30),
                        ([Px(50.); 4], 6, 6),
                        ([Auto; 4], 90, 70),
                    ] {
                        tree.insert(
                            Some(root),
                            BoxStyle {
                                display,
                                position: Position::Absolute,
                                size: [size; 2],
                                min_size: [min; 2],
                                max_size: [max; 2],
                                margin: [Percent(0.05); 4],
                                padding: [Px(3.); 4],
                                inset,
                                ..block()
                            },
                        );
                        // The grid's static rectangle covers its padding box.
                        let start = if inset == [Auto; 4] && container != Display::Grid {
                            5
                        } else {
                            0
                        };
                        expected.push((width - start, height - start));
                    }
                }
            }
            let mut job = session(tree);
            job.start(root, space(100), solver).unwrap();
            let parent = finish(&mut job, budget).root;
            let parent = job.arena().get(parent);
            for (i, (width, height)) in expected.into_iter().enumerate() {
                let child = parent.children.get(i).unwrap();
                let f = job.arena().get(child.fragment);
                assert_eq!(
                    (f.size.width, f.size.height),
                    (px(width), px(height)),
                    "{container:?} child {i}"
                );
            }
        }
    }
}

#[test]
fn positioned_self_alignment_controls_stretch_at_both_budgets() {
    use AlignSelf::{Auto, Center, End, Start, Stretch};
    use LengthValue::Px;
    for (container, solver, justify, align, expected) in [
        (Display::Flex, Solver::Flex, Center, Auto, [85, 10, 30, 100]),
        (Display::Flex, Solver::Flex, End, End, [160, 100, 30, 10]),
        (Display::Flex, Solver::Flex, Start, Start, [10, 10, 30, 10]),
        (
            Display::Block,
            Solver::Block,
            Auto,
            Center,
            [10, 55, 180, 10],
        ),
        (Display::Block, Solver::Block, Auto, End, [10, 100, 180, 10]),
        (
            Display::Block,
            Solver::Block,
            Auto,
            Stretch,
            [10, 10, 180, 100],
        ),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display: container,
                    position: Position::Relative,
                    ..sized(200., 120.)
                },
            );
            let item = tree.insert(
                Some(root),
                BoxStyle {
                    display: Display::Flex,
                    position: Position::Absolute,
                    inset: [Px(10.); 4],
                    align_self: align,
                    grid_item: GridItemStyle {
                        justify_self: GridAlignment::Standard(justify),
                        ..Default::default()
                    },
                    ..block()
                },
            );
            tree.insert(Some(item), sized(30., 10.));
            let mut job = session(tree);
            job.start(root, space(200), solver).unwrap();
            let id = finish(&mut job, budget).root;
            let parent = job.arena().get(id);
            let child = parent.children.get(0).unwrap();
            let size = job.arena().get(child.fragment).size;
            assert_eq!(
                [child.offset.x, child.offset.y, size.width, size.height],
                expected.map(px),
                "{container:?} {justify:?} {align:?} budget {budget}"
            );
        }
    }
}

#[test]
fn positioned_ratio_transfers_before_the_stretched_block_size_is_clamped() {
    use LengthValue::{Auto, Keyword, Px};
    for child in [Display::Block, Display::Grid, Display::Flex] {
        for budget in [1, u32::MAX] {
            for (inline, sizing, expected) in [
                (Auto, BoxSizing::ContentBox, [220, 120]),
                (Px(80.), BoxSizing::ContentBox, [100, 60]),
                (Px(80.), BoxSizing::BorderBox, [80, 40]),
            ] {
                let mut tree = SimpleTree::default();
                let root = tree.insert(
                    None,
                    BoxStyle {
                        position: Position::Relative,
                        ..sized(180., 120.)
                    },
                );
                tree.insert(
                    Some(root),
                    BoxStyle {
                        display: child,
                        position: Position::Absolute,
                        padding: [Px(10.); 4],
                        aspect_ratio: Some(AspectRatio::new(2., 1.)),
                        size: [inline, Keyword(SizeKeyword::Stretch)],
                        max_size: [Auto, Keyword(SizeKeyword::MaxContent)],
                        box_sizing: sizing,
                        ..block()
                    },
                );
                let mut job = session(tree);
                job.start(root, space(180), Solver::Block).unwrap();
                let id = finish(&mut job, budget).root;
                let parent = job.arena().get(id);
                let size = job
                    .arena()
                    .get(parent.children.get(0).unwrap().fragment)
                    .size;
                assert_eq!(
                    [size.width, size.height],
                    expected.map(px),
                    "{child:?} {sizing:?} budget {budget}"
                );
            }
        }
    }
}

#[test]
fn positioned_intrinsic_limits_use_the_same_content_at_both_budgets() {
    use LengthValue::{Auto, Keyword, Px};
    for (display, solver) in [
        (Display::Grid, Solver::Grid),
        (Display::Flex, Solver::Flex),
        (Display::Block, Solver::Block),
    ] {
        for budget in [1, u32::MAX] {
            let min_content = Keyword(SizeKeyword::MinContent);
            let max_content = Keyword(SizeKeyword::MaxContent);
            for (child, min, max, content, expected) in [
                (Display::Flex, min_content, Auto, [40, 20], [100, 80]),
                (Display::Flex, min_content, Auto, [150, 120], [150, 120]),
                (Display::Flex, Auto, max_content, [40, 20], [40, 20]),
                (Display::Flex, Auto, max_content, [150, 120], [100, 80]),
                (Display::Grid, Auto, max_content, [40, 20], [40, 80]),
                (Display::Grid, min_content, Px(35.), [40, 49], [40, 49]),
            ] {
                let mut tree = SimpleTree::default();
                let root = tree.insert(
                    None,
                    BoxStyle {
                        display,
                        position: Position::Relative,
                        ..sized(120., 100.)
                    },
                );
                let stretch = GridAlignment::Standard(AlignSelf::Stretch);
                let item = tree.insert(
                    Some(root),
                    BoxStyle {
                        display: child,
                        grid: GridStyle {
                            columns: vec![GridTrackSize::Auto],
                            rows: vec![],
                        },
                        position: Position::Absolute,
                        inset: [Px(10.); 4],
                        min_size: [min; 2],
                        max_size: [max; 2],
                        grid_item: GridItemStyle {
                            align_self: stretch,
                            justify_self: stretch,
                            ..Default::default()
                        },
                        ..block()
                    },
                );
                tree.insert(Some(item), sized(content[0] as f32, content[1] as f32));
                let mut job = session(tree);
                job.start(root, space(120), solver).unwrap();
                let id = finish(&mut job, budget).root;
                let parent = job.arena().get(id);
                let size = job
                    .arena()
                    .get(parent.children.get(0).unwrap().fragment)
                    .size;
                assert_eq!(
                    [size.width, size.height],
                    expected.map(px),
                    "{display:?} {child:?} budget {budget} {content:?}"
                );
            }
        }
    }
}

#[test]
fn a_grid_items_ratio_keeps_the_gutter_inside_the_stretch_fit() {
    use LengthValue::{Auto, Keyword, Px};
    for budget in [1, u32::MAX] {
        for (sizing, expected) in [(BoxSizing::ContentBox, 148), (BoxSizing::BorderBox, 160)] {
            for gutter in [0, 10] {
                let mut tree = SimpleTree::default();
                let root = tree.insert(
                    None,
                    BoxStyle {
                        display: Display::Grid,
                        grid: GridStyle {
                            columns: vec![
                                GridTrackSize::MaxContent,
                                GridTrackSize::Length(Px(10.)),
                            ],
                            rows: vec![GridTrackSize::Length(Px(80.))],
                        },
                        ..sized(300., 80.)
                    },
                );
                let mut style = BoxStyle {
                    aspect_ratio: Some(AspectRatio::new(2., 1.)),
                    min_size: [Auto, Px(68.)],
                    max_size: [Auto, Keyword(SizeKeyword::Stretch)],
                    box_sizing: sizing,
                    padding: [Px(6.); 4],
                    overflow: [Overflow::Auto; 2],
                    grid_item: GridItemStyle {
                        justify_self: GridAlignment::Standard(AlignSelf::Start),
                        ..Default::default()
                    },
                    ..block()
                };
                style.scrollbar_gutter.right = px(gutter);
                tree.insert(Some(root), style);
                tree.insert(Some(root), sized(10., 10.));
                let mut job = session(tree);
                job.start(root, space(300), Solver::Grid).unwrap();
                let id = finish(&mut job, budget).root;
                let parent = job.arena().get(id);
                assert_eq!(
                    parent.children.get(1).unwrap().offset.x,
                    px(expected),
                    "{sizing:?} gutter {gutter} budget {budget}"
                );
                let child = job.arena().get(parent.children.get(0).unwrap().fragment);
                assert_eq!(
                    [child.size.width, child.size.height],
                    [px(expected), px(80)],
                    "{sizing:?} gutter {gutter} budget {budget}"
                );
            }
        }
    }
}

#[test]
fn a_stretched_grid_item_fits_its_content_limits_at_both_budgets() {
    use LengthValue::{Auto, Keyword, Px};
    let stretch = Keyword(SizeKeyword::Stretch);
    let content = Keyword(SizeKeyword::MinContent);
    for (size, min, max, expected) in [
        ([Auto; 2], [content; 2], [Auto; 2], [200, 100]),
        ([stretch; 2], [Auto; 2], [content; 2], [30, 40]),
        ([Auto, Px(20.)], [content; 2], [stretch; 2], [200, 40]),
        ([Auto; 2], [stretch; 2], [content; 2], [200, 100]),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display: Display::Grid,
                    grid: GridStyle {
                        columns: vec![GridTrackSize::Length(Px(200.))],
                        rows: vec![GridTrackSize::Length(Px(100.))],
                    },
                    ..sized(200., 100.)
                },
            );
            let item = tree.insert(
                Some(root),
                BoxStyle {
                    size,
                    min_size: min,
                    max_size: max,
                    ..block()
                },
            );
            tree.insert(Some(item), sized(30., 40.));
            let mut job = session(tree);
            job.start(root, space(200), Solver::Grid).unwrap();
            let id = finish(&mut job, budget).root;
            let child = job.arena().get(id).children.get(0).unwrap().fragment;
            let actual = job.arena().get(child).size;
            assert_eq!(
                [actual.width, actual.height],
                expected.map(px),
                "{size:?} {min:?} {max:?} budget {budget}"
            );
        }
    }
}

#[test]
fn grid_auto_inline_size_fits_content_before_self_alignment() {
    for (direction, budget) in [
        (Direction::Ltr, 1),
        (Direction::Ltr, u32::MAX),
        (Direction::Rtl, 1),
        (Direction::Rtl, u32::MAX),
    ] {
        for (width, text, align, automatic_margin, expected_width, start) in [
            (40, "X", AlignSelf::Center, false, 16, 12),
            (40, "", AlignSelf::End, false, 0, 40),
            (40, "", AlignSelf::Stretch, true, 0, 40),
            (40, "X X", AlignSelf::Start, true, 40, 0),
            (40, "XXXX", AlignSelf::Center, false, 64, 0),
            (40, "X", AlignSelf::Stretch, true, 16, 24),
        ] {
            let writing = Writing {
                direction,
                ..Default::default()
            };
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display: Display::Grid,
                    writing,
                    grid: GridStyle {
                        columns: vec![GridTrackSize::Length(LengthValue::Px(width as f32))],
                        rows: vec![GridTrackSize::Length(LengthValue::Px(40.))],
                    },
                    ..sized(width as f32, 40.)
                },
            );
            let mut item = BoxStyle {
                writing,
                grid_item: GridItemStyle {
                    justify_self: GridAlignment::Safe(align),
                    ..Default::default()
                },
                ..block()
            };
            if automatic_margin {
                item.margin[if direction == Direction::Rtl { 1 } else { 3 }] = LengthValue::Auto;
            }
            let child = tree.insert(Some(root), item);
            tree.set_text(child, text.into());
            let mut job = session(tree);
            let mut offer = space(width);
            offer.writing = writing;
            job.start(root, offer, Solver::Grid).unwrap();
            let accepted = finish(&mut job, budget);
            let root = job.arena().get(accepted.root);
            let placed = root.children.get(0).unwrap();
            let item = job.arena().get(placed.fragment);
            assert_eq!(
                item.size.width,
                px(expected_width),
                "{direction:?} {text:?} {align:?} budget {budget}"
            );
            let x = if direction == Direction::Ltr {
                start
            } else {
                width - expected_width - start
            };
            assert_eq!(
                placed.offset.x,
                px(x),
                "{direction:?} {text:?} {align:?} budget {budget}"
            );
        }
    }
}

#[test]
fn a_fitted_grid_item_honors_its_inline_bounds_before_measuring_rows() {
    for axis in [FlexDirection::Column, FlexDirection::ColumnReverse] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(
            None,
            BoxStyle {
                display: Display::Grid,
                grid: GridStyle {
                    columns: vec![GridTrackSize::Length(LengthValue::Px(300.))],
                    rows: vec![GridTrackSize::MaxContent],
                },
                ..Default::default()
            },
        );
        let item = tree.insert(
            Some(root),
            BoxStyle {
                display: Display::Flex,
                flex_direction: axis,
                min_size: [LengthValue::Px(100.), LengthValue::Auto],
                max_size: [LengthValue::Px(90.), LengthValue::Auto],
                grid_item: GridItemStyle {
                    justify_self: GridAlignment::Standard(AlignSelf::Start),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        tree.insert(
            Some(item),
            BoxStyle {
                size: [LengthValue::Percent(1.), LengthValue::Auto],
                aspect_ratio: Some(AspectRatio::new(1., 1.)),
                ..block()
            },
        );
        let mut job = session(tree);
        job.start(root, space(300), Solver::Grid).unwrap();
        let accepted = finish(&mut job, 1);
        let root = job.arena().get(accepted.root);
        let item = job.arena().get(root.children.get(0).unwrap().fragment);
        assert_eq!(
            item.size,
            LayoutSize {
                width: px(100),
                height: px(100)
            },
            "{axis:?}"
        );
        assert_eq!(root.size.height, px(100));
    }
}

#[cfg(debug_assertions)]
#[test]
fn fit_content_asks_once_per_measurement_and_publication() {
    use std::time::Instant;

    struct RepeatIntrinsic {
        inner: exact_layout_grid::GridFrame,
        repeat: Option<Question>,
    }

    impl SolverFrame for RepeatIntrinsic {
        fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
            if let Some(question) = self.repeat.take() {
                return FrameStep::Ask(question);
            }
            let next = self.inner.step(ctx, budget);
            if let FrameStep::Ask(question) = &next {
                if matches!(question.kind, QuestionKind::Intrinsic(_)) {
                    self.repeat = Some(question.clone());
                }
            }
            next
        }
    }

    // Child questions an item asks, a phase: an intrinsic column asks its
    // contribution (one); row sizing asks the fit and the layout (two), which
    // publication reuses without repeating either question.
    for (column, per_item) in [
        (GridTrackSize::Length(LengthValue::Px(32.)), 2),
        (GridTrackSize::Auto, 3),
    ] {
        for n in [8, 64] {
            for seeded in [false, true] {
                let mut tree = SimpleTree::default();
                let root = tree.insert(
                    None,
                    BoxStyle {
                        display: Display::Grid,
                        grid: GridStyle {
                            columns: vec![column.clone()],
                            rows: vec![],
                        },
                        ..Default::default()
                    },
                );
                let item = BoxStyle {
                    grid_item: GridItemStyle {
                        justify_self: GridAlignment::Standard(AlignSelf::End),
                        ..Default::default()
                    },
                    ..block()
                };
                let first = tree.insert(Some(root), item.clone());
                for _ in 1..n {
                    tree.insert(Some(root), item.clone());
                }

                let mut solvers = registry();
                if seeded {
                    solvers.grid = |_, kind| {
                        Ok(Box::new(RepeatIntrinsic {
                            inner: exact_layout_grid::GridFrame::new(kind),
                            repeat: None,
                        }))
                    };
                }
                let releases = LayoutReleases::default();
                let mut job = releases.job(1, 1, tree, solvers);
                for publication in ["cold", "edit", "cached"] {
                    if publication == "edit" {
                        let mut item = item.clone();
                        item.size[1] = LengthValue::Px(2.);
                        assert_eq!(
                            job.write(move |tree| tree.set_style(first, item)),
                            WriteDisposition::Applied
                        );
                    }
                    let start = Instant::now();
                    let mut questions = 0;
                    job.start(root, space(32), Solver::Grid).unwrap();
                    let page = loop {
                        let mut budget = Budget::new(1);
                        let poll = job.step(&mut budget);
                        questions += budget.layout_work.child_questions;
                        match poll {
                            Poll::Yielded => assert_eq!(budget.spent, 1),
                            Poll::Done(page) => break page,
                            _ => panic!("unexpected grid result {poll:?}"),
                        }
                    };
                    let f = job.arena().get(page.root);
                    assert_eq!(f.size.height, px(if publication == "cold" { 0 } else { 2 }));
                    assert_eq!(f.children.iter().count(), n as usize);
                    println!(
                        "{column:?} {publication} {n}, seed {seeded}: {questions} questions, {:?}",
                        start.elapsed()
                    );
                    let bound = if publication == "cached" {
                        0
                    } else {
                        per_item * n
                    };
                    assert_eq!(questions <= bound, !seeded || publication == "cached");
                }
            }
        }
    }
}

#[test]
fn editing_orthogonal_content_updates_both_grid_tracks_at_either_budget() {
    use LengthValue::{Auto, Keyword, Px};
    let writing = Writing {
        mode: WritingMode::VerticalRl,
        ..Default::default()
    };
    let stretch = Keyword(SizeKeyword::Stretch);
    let ratio_item = BoxStyle {
        writing,
        aspect_ratio: Some(AspectRatio::new(2., 1.)),
        ..block()
    };
    for (column, style, before, after) in [
        (
            GridTrackSize::Auto,
            BoxStyle {
                size: [Px(20.), stretch],
                min_size: [Keyword(SizeKeyword::MinContent), Auto],
                max_size: [stretch, Auto],
                ..ratio_item.clone()
            },
            ([165., 10.], [330, 165]),
            ([35., 10.], [180, 90]),
        ),
        (
            GridTrackSize::MaxContent,
            BoxStyle {
                size: [stretch, Auto],
                ..ratio_item
            },
            ([0., 220.], [220, 110]),
            ([0., 80.], [80, 40]),
        ),
    ] {
        let layout = |budget, warm| {
            let mut tree = SimpleTree::default();
            let fixed = GridTrackSize::Length(Px(10.));
            let root = tree.insert(
                None,
                BoxStyle {
                    display: Display::Grid,
                    size: [Px(190.), Auto],
                    grid: GridStyle {
                        columns: vec![column.clone(), fixed.clone()],
                        rows: vec![GridTrackSize::Auto, fixed],
                    },
                    ..block()
                },
            );
            let item = tree.insert(Some(root), style.clone());
            let child_style = move |[height, width]: [f32; 2]| BoxStyle {
                writing,
                ..sized(height, width)
            };
            let content = tree.insert(Some(item), child_style(before.0));
            tree.insert(Some(root), sized(10., 10.));
            tree.insert(Some(root), sized(1., 1.));
            let mut job = session(tree);
            let read = |job: &mut LayoutSession, [width, height]: [i32; 2]| {
                job.start(root, space(190), Solver::Grid).unwrap();
                let id = finish(job, budget).root;
                let parent = job.arena().get(id);
                let size = job
                    .arena()
                    .get(parent.children.get(0).unwrap().fragment)
                    .size;
                assert_eq!([size.width, size.height], [px(width), px(height)]);
                assert_eq!(parent.children.get(1).unwrap().offset.x, px(width));
                assert_eq!(parent.children.get(2).unwrap().offset.y, px(height));
                canonicalize_fragment_tree(job.arena(), id)
            };
            if warm {
                read(&mut job, before.1);
            }
            assert_eq!(
                job.write(move |tree| tree.set_style(content, child_style(after.0))),
                WriteDisposition::Applied
            );
            read(&mut job, after.1)
        };
        let fresh = layout(1, false);
        assert_eq!(layout(1, true), fresh);
        assert_eq!(layout(u32::MAX, true), fresh);
        assert_eq!(layout(u32::MAX, false), fresh);
    }
}

#[test]
fn a_degenerate_ratio_cannot_transfer_a_grid_row_to_an_intrinsic_column() {
    use LengthValue::{Auto, Keyword, Px};
    for budget in [1, u32::MAX] {
        let intrinsic = Keyword(SizeKeyword::MaxContent);
        let stretch = Keyword(SizeKeyword::Stretch);
        for size in [
            [intrinsic, stretch],
            [Auto, stretch],
            [intrinsic, Auto],
            [Auto, Auto],
        ] {
            for ratio in [
                None,
                Some(AspectRatio::new(0., 1.)),
                Some(AspectRatio::new(1., 0.)),
            ] {
                let mut tree = SimpleTree::default();
                let root = tree.insert(
                    None,
                    BoxStyle {
                        display: Display::Grid,
                        grid: GridStyle {
                            columns: vec![
                                GridTrackSize::MaxContent,
                                GridTrackSize::Length(Px(10.)),
                            ],
                            rows: vec![GridTrackSize::Length(Px(80.))],
                        },
                        ..sized(180., 80.)
                    },
                );
                let item = tree.insert(
                    Some(root),
                    BoxStyle {
                        aspect_ratio: ratio,
                        size,
                        ..block()
                    },
                );
                tree.insert(Some(item), sized(35., 20.));
                tree.insert(Some(root), sized(10., 10.));
                let mut job = session(tree);
                job.start(root, space(180), Solver::Grid).unwrap();
                let id = finish(&mut job, budget).root;
                let parent = job.arena().get(id);
                let measured = job
                    .arena()
                    .get(parent.children.get(0).unwrap().fragment)
                    .size;
                assert_eq!(
                    [
                        measured.width,
                        measured.height,
                        parent.children.get(1).unwrap().offset.x
                    ],
                    [px(35), px(80), px(35)],
                    "{ratio:?} {size:?} budget {budget}"
                );
            }
        }
    }
}

#[test]
fn a_positioned_percentage_keeps_the_same_space_at_both_budgets() {
    use LengthValue::{Auto, Percent, Px};
    for (display, solver) in [
        (Display::Flex, Solver::Flex),
        (Display::Block, Solver::Block),
    ] {
        for right in [Auto, Px(20.)] {
            for margin in [0., 3.] {
                let layout = |budget| {
                    let mut tree = SimpleTree::default();
                    let root = tree.insert(
                        None,
                        BoxStyle {
                            display,
                            position: Position::Relative,
                            ..sized(180., 120.)
                        },
                    );
                    let item = tree.insert(
                        Some(root),
                        BoxStyle {
                            position: Position::Absolute,
                            inset: [Px(0.), right, Auto, Px(10.)],
                            margin: [Px(margin); 4],
                            size: [Percent(0.5), Px(20.)],
                            ..block()
                        },
                    );
                    if display == Display::Block {
                        tree.insert(Some(item), sized(10., 10.));
                    }
                    let mut job = session(tree);
                    job.start(root, space(180), solver).unwrap();
                    let id = finish(&mut job, budget).root;
                    let edge = *job.arena().get(id).children.get(0).unwrap();
                    let child = job.arena().get(edge.fragment);
                    assert_eq!(child.size.width, px(90));
                    assert_eq!(edge.offset.x, px(10 + margin as i32));
                    canonicalize_fragment_tree(job.arena(), id)
                };
                assert_eq!(
                    layout(1),
                    layout(u32::MAX),
                    "{display:?} {right:?} margin {margin}"
                );
            }
        }
    }
}

#[test]
fn an_intrinsic_limit_measures_a_collapsing_margin_without_passing_it_to_the_next_box() {
    use LengthValue::{Auto, Keyword, Percent, Px};
    let layout = |budget| {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, sized(180., 120.));
        let item = tree.insert(
            Some(root),
            BoxStyle {
                size: [Auto, Keyword(SizeKeyword::Stretch)],
                min_size: [Auto, Keyword(SizeKeyword::MinContent)],
                ..block()
            },
        );
        tree.insert(
            Some(item),
            BoxStyle {
                size: [Px(30.), Percent(1.)],
                margin: [Px(0.), Px(0.), Px(20.), Px(0.)],
                ..block()
            },
        );
        tree.insert(Some(root), sized(10., 10.));
        let mut job = session(tree);
        let id = run(&mut job, root, 180, budget).root;
        let parent = job.arena().get(id);
        let child = job.arena().get(parent.children.get(0).unwrap().fragment);
        assert_eq!(child.size.height, px(120));
        assert_eq!(parent.children.get(1).unwrap().offset.y, px(120));
        canonicalize_fragment_tree(job.arena(), id)
    };
    assert_eq!(layout(1), layout(u32::MAX));
}

#[test]
fn a_zero_height_stretch_item_keeps_only_its_own_overflow_width() {
    use LengthValue::{Auto, Keyword, Percent, Px};
    let stretch = Keyword(SizeKeyword::Stretch);
    for (direction, height, maximum) in [
        (FlexDirection::Row, Auto, stretch),
        (
            FlexDirection::Column,
            stretch,
            Keyword(SizeKeyword::MaxContent),
        ),
    ] {
        let layout = |budget| {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display: Display::Flex,
                    flex_direction: direction,
                    align_items: AlignItems::FlexStart,
                    ..sized(200., 200.)
                },
            );
            let item = tree.insert(
                Some(root),
                BoxStyle {
                    size: [Px(70.), height],
                    min_size: [Auto, Keyword(SizeKeyword::MinContent)],
                    max_size: [Auto, maximum],
                    ..block()
                },
            );
            tree.insert(
                Some(item),
                BoxStyle {
                    size: [Px(250.), Percent(1.5)],
                    ..block()
                },
            );
            let mut job = session(tree);
            job.start(root, space(200), Solver::Flex).unwrap();
            let id = finish(&mut job, budget).root;
            let edge = *job.arena().get(id).children.get(0).unwrap();
            let child = job.arena().get(edge.fragment);
            assert_eq!([child.size.width, child.size.height], [px(70), px(0)]);
            assert_eq!(
                [child.overflow.width, child.overflow.height],
                [px(70), px(0)],
                "{direction:?} budget {budget}"
            );
            canonicalize_fragment_tree(job.arena(), id)
        };
        assert_eq!(layout(1), layout(u32::MAX), "{direction:?}");
    }
}

#[test]
fn intrinsic_block_limits_use_the_original_offer_at_both_budgets() {
    use LengthValue::{Auto, Keyword, Percent, Px};
    let stretch = Keyword(SizeKeyword::Stretch);
    let min_content = Keyword(SizeKeyword::MinContent);
    for display in [Display::Block, Display::Grid, Display::Flex] {
        let short = if display == Display::Grid { 200 } else { 35 };
        for (height, minimum, maximum, expected) in [
            (Px(250.), min_content, stretch, 250),
            (Px(250.), min_content, Px(200.), 250),
            (Px(250.), Auto, stretch, 200),
            (Px(35.), min_content, stretch, 200),
            (Percent(0.5), min_content, stretch, 200),
            (Px(35.), Auto, min_content, short),
            (Px(35.), min_content, min_content, short),
        ] {
            let layout = |budget| {
                let mut tree = SimpleTree::default();
                let root = tree.insert(
                    None,
                    BoxStyle {
                        display: Display::Flex,
                        ..sized(200., 200.)
                    },
                );
                let item = tree.insert(
                    Some(root),
                    BoxStyle {
                        display,
                        size: [Px(50.), Auto],
                        min_size: [Auto, minimum],
                        max_size: [Auto, maximum],
                        ..block()
                    },
                );
                tree.insert(
                    Some(item),
                    BoxStyle {
                        size: [Px(10.), height],
                        ..block()
                    },
                );
                let mut job = session(tree);
                job.start(root, space(200), Solver::Flex).unwrap();
                let id = finish(&mut job, budget).root;
                let edge = *job.arena().get(id).children.get(0).unwrap();
                let child = job.arena().get(edge.fragment);
                assert_eq!(
                    child.size.height,
                    px(expected),
                    "{display:?} {maximum:?} {minimum:?} {height:?} budget {budget}"
                );
                canonicalize_fragment_tree(job.arena(), id)
            };
            assert_eq!(
                layout(1),
                layout(u32::MAX),
                "{display:?} {height:?} {maximum:?}"
            );
        }
    }
}

#[test]
fn stretch_subtracts_the_margins_kept_inside_the_parent_at_both_budgets() {
    use LengthValue::{Keyword, Px};
    for (display, top, bottom, height) in [
        (Display::Block, 0., 0., 100),
        (Display::Block, 1., 0., 96),
        (Display::Block, 0., 1., 94),
        (Display::FlowRoot, 0., 0., 90),
    ] {
        let layout = |budget| {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            let parent = tree.insert(
                Some(root),
                BoxStyle {
                    display,
                    padding: [Px(top), Px(0.), Px(bottom), Px(0.)],
                    ..sized(180., 100.)
                },
            );
            tree.insert(
                Some(parent),
                BoxStyle {
                    size: [Px(60.), Keyword(SizeKeyword::Stretch)],
                    margin: [Px(4.), Px(0.), Px(6.), Px(0.)],
                    ..block()
                },
            );
            let mut job = session(tree);
            let id = run(&mut job, root, 180, budget).root;
            let root = job.arena().get(id);
            let parent = job.arena().get(root.children.get(0).unwrap().fragment);
            let child = job.arena().get(parent.children.get(0).unwrap().fragment);
            assert_eq!(child.size.height, px(height), "budget {budget}");
            canonicalize_fragment_tree(job.arena(), id)
        };
        assert_eq!(layout(1), layout(u32::MAX));
    }
}

#[test]
fn a_grid_can_return_to_the_float_band_after_its_intrinsic_minimum_shrinks() {
    use LengthValue::{Auto, Keyword, Px};
    let layout = |budget, warm| {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, sized(200., 130.));
        tree.insert(
            Some(root),
            BoxStyle {
                float: FloatSide::Left,
                ..sized(50., 35.)
            },
        );
        let grid = tree.insert(
            Some(root),
            BoxStyle {
                display: Display::Grid,
                size: [Keyword(SizeKeyword::Stretch), Px(40.)],
                min_size: [Keyword(SizeKeyword::MinContent), Auto],
                ..block()
            },
        );
        let child = tree.insert(Some(grid), sized(220., 20.));
        let mut job = session(tree);
        let read = |job: &mut LayoutSession, [width, x, y]: [i32; 3]| {
            let id = run(job, root, 200, budget).root;
            let parent = job.arena().get(id);
            let placed = parent.children.get(1).unwrap();
            let size = job.arena().get(placed.fragment).size;
            assert_eq!(
                [size.width, placed.offset.x, placed.offset.y],
                [px(width), px(x), px(y)]
            );
            canonicalize_fragment_tree(job.arena(), id)
        };
        if warm {
            read(&mut job, [220, 0, 35]);
        }
        assert_eq!(
            job.write(move |tree| tree.set_style(child, sized(30., 20.))),
            WriteDisposition::Applied
        );
        read(&mut job, [150, 50, 0])
    };
    let fresh = layout(1, false);
    assert_eq!(layout(1, true), fresh);
    assert_eq!(layout(u32::MAX, true), fresh);
    assert_eq!(layout(u32::MAX, false), fresh);
}

#[test]
fn an_inherited_alignment_edit_preserves_the_offer_for_intrinsic_limits() {
    use AlignSelf::{Center, Normal, Stretch};
    use LengthValue::{Auto, Keyword, Px};
    let parent = |align| {
        let mut style = sized(180., 100.);
        style.grid_container.justify_items = GridAlignment::Standard(align);
        style
    };
    for display in [Display::Grid, Display::Flex, Display::Block] {
        for (ratio, next, width, x) in [(false, Normal, 60, 60), (true, Stretch, 100, 40)] {
            let layout = |budget, warm| {
                let mut tree = SimpleTree::default();
                let root = tree.insert(None, parent(Center));
                let item = tree.insert(
                    Some(root),
                    BoxStyle {
                        display,
                        size: [Auto, if ratio { Px(50.) } else { Auto }],
                        min_size: [Keyword(SizeKeyword::MinContent), Auto],
                        max_size: [Keyword(SizeKeyword::Stretch), Auto],
                        aspect_ratio: ratio.then_some(AspectRatio::new(2., 1.)),
                        ..block()
                    },
                );
                tree.insert(Some(item), sized(60., 20.));
                let solvers = registry().with_configured_factory(|q| {
                    (q.solver == Solver::Block).then(|| {
                        let frame =
                            exact_layout_block::BlockFrame::new(&q.kind).with_block_alignment();
                        Ok(Box::new(frame) as Box<dyn SolverFrame>)
                    })
                });
                let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
                let read = |job: &mut LayoutSession, expected: [i32; 2]| {
                    let id = run(job, root, 180, budget).root;
                    let container = job.arena().get(id);
                    let placed = container.children.get(0).unwrap();
                    let size = job.arena().get(placed.fragment).size;
                    assert_eq!(
                        [size.width, placed.offset.x],
                        expected.map(px),
                        "{display:?} ratio {ratio} budget {budget}"
                    );
                    canonicalize_fragment_tree(job.arena(), id)
                };
                if warm {
                    read(&mut job, [width, x]);
                }
                assert_eq!(
                    job.write(move |tree| tree.set_style(root, parent(next))),
                    WriteDisposition::Applied
                );
                read(&mut job, [180, 0])
            };
            let fresh = layout(1, false);
            assert_eq!(layout(1, true), fresh);
            assert_eq!(layout(u32::MAX, true), fresh);
            assert_eq!(layout(u32::MAX, false), fresh);
        }
    }
}

#[test]
fn an_orthogonal_fit_tracks_column_and_row_gap_edits_at_either_budget() {
    use GridLine::Line;
    use GridTrackSize::{Auto, Length};
    use LengthValue::{Keyword, Percent, Px};

    let grid = |column, gap| BoxStyle {
        display: Display::Grid,
        grid: GridStyle {
            columns: vec![column],
            rows: vec![Length(Px(40.)), Length(Px(50.))],
        },
        gap: [Px(0.), Px(gap)],
        ..sized(200., 120.)
    };
    let layout = |budget, warm| {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, grid(Length(Px(200.)), 10.));
        let mut item = BoxStyle {
            writing: Writing {
                mode: WritingMode::VerticalRl,
                ..Default::default()
            },
            size: [Keyword(SizeKeyword::Stretch), Px(50.)],
            max_size: [Px(130.), LengthValue::Auto],
            margin: [Percent(0.1); 4],
            ..block()
        };
        item.grid_item.placement[1] = [Line(1), Line(3)];
        item.grid_item.justify_self = GridAlignment::Standard(AlignSelf::Start);
        tree.insert(Some(root), item);
        let mut job = session(tree);
        let read = |job: &mut LayoutSession, height| {
            job.start(root, space(200), Solver::Grid).unwrap();
            let id = finish(job, budget).root;
            let parent = job.arena().get(id);
            let child = parent.children.get(0).unwrap();
            let size = job.arena().get(child.fragment).size;
            assert_eq!(
                [child.offset.x, child.offset.y, size.width, size.height],
                [20, 20, 50, height].map(px)
            );
            canonicalize_fragment_tree(job.arena(), id)
        };
        if warm {
            read(&mut job, 60);
        }
        for (gap, height) in [(10., 100), (30., 120)] {
            let updated = grid(Auto, gap);
            assert_eq!(
                job.write(move |tree| tree.set_style(root, updated)),
                WriteDisposition::Applied
            );
            if warm {
                read(&mut job, height);
            }
        }
        read(&mut job, 120)
    };
    let fresh = layout(1, false);
    assert_eq!(layout(1, true), fresh);
    assert_eq!(layout(u32::MAX, true), fresh);
    assert_eq!(layout(u32::MAX, false), fresh);
}
