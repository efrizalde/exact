#![cfg(debug_assertions)]

mod common;
use common::*;
use exact_layout::*;
use std::time::{Duration, Instant};

const SLICE: u32 = 8;

#[derive(Clone, Copy, Debug)]
enum Operation {
    Lines,
    GridRatio,
    GridGrowthLimits,
    FlexColumns,
    FlexBaseline,
    FlexRatioCross,
    BlockAlignment,
    Clearance,
    CyclicLeaf { preferred: bool },
    PositionedRatio,
    ScrollRectangles,
}

impl Operation {
    fn count(self, work: &LayoutWork) -> u32 {
        match self {
            Self::Lines => work.line_boxes,
            Self::GridRatio => work.grid_ratio_items,
            Self::GridGrowthLimits => work.grid_limit_tracks,
            Self::FlexColumns => work.flex_items,
            Self::FlexBaseline => work.flex_baseline_items,
            Self::BlockAlignment => work.aligned_block_records,
            Self::Clearance | Self::FlexRatioCross | Self::PositionedRatio => work.child_questions,
            Self::CyclicLeaf { preferred: false } => work.cyclic_leaf_maxima,
            Self::CyclicLeaf { preferred: true } => work.cyclic_leaf_preferred,
            Self::ScrollRectangles => work.scroll_rectangles,
        }
    }
}

struct RepeatedTraversal {
    frame: Box<dyn SolverFrame>,
    seed: Option<Operation>,
    /// The clearance seed asks each of the solver's child questions three
    /// times, through the job, before the solver reads its answer.
    repeat: Option<(Question, u8)>,
}

/// Repeats the scroll accumulation over a finished fragment's placement
/// records through the production rectangle counter.
fn repeat_scroll_rectangles(ctx: &StepContext<'_>, id: FragmentId, budget: &mut Budget) {
    let mut content = ScrollContent::default();
    let fragment = ctx.arena.get(id);
    for item in fragment.children.iter() {
        let child = ctx.arena.get(item.fragment);
        let none = LayoutSides::default();
        content.include_flow(item.offset, child.size, none, none, [false; 2]);
        content.include(child.overflow, item.offset);
    }
    if fragment.lines.is_some() {
        for (_, x, y, width) in line_summaries(ctx.arena, &fragment) {
            content.include(
                LayoutRect {
                    x,
                    y,
                    width,
                    height: px(1),
                },
                LayoutPoint::default(),
            );
        }
    }
    budget.layout_work.scroll_rectangles += content.visits();
}

impl SolverFrame for RepeatedTraversal {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        if matches!(self.seed, Some(Operation::Clearance)) {
            if let Some((question, left)) = self.repeat.take() {
                if left > 0 {
                    self.repeat = Some((question.clone(), left - 1));
                    return FrameStep::Ask(question);
                }
            }
            let step = self.frame.step(ctx, budget);
            if let FrameStep::Ask(question) = &step {
                self.repeat = Some((question.clone(), 2));
            }
            return step;
        }
        if matches!(self.seed, Some(Operation::ScrollRectangles)) {
            let step = self.frame.step(ctx, budget);
            if let FrameStep::Finish(FrameAnswer::Layout(id)) = step {
                repeat_scroll_rectangles(ctx, id, budget);
            }
            return step;
        }
        if let Some(operation) = self.seed.take() {
            let repeats = if matches!(operation, Operation::Clearance) {
                6
            } else {
                2
            };
            for _ in 0..repeats {
                match operation {
                    Operation::Lines => {
                        for line in ctx.tree.text(ctx.node).lines() {
                            std::hint::black_box(line);
                            budget.layout_work.line_boxes += 1;
                        }
                    }
                    Operation::CyclicLeaf { preferred } => {
                        for &wrapper in ctx.tree.children(ctx.node) {
                            for &leaf in ctx.tree.children(wrapper) {
                                let visits = if preferred {
                                    &mut budget.layout_work.cyclic_leaf_preferred
                                } else {
                                    &mut budget.layout_work.cyclic_leaf_maxima
                                };
                                std::hint::black_box(ctx.tree.style(leaf).min_size[0]);
                                *visits += 1;
                            }
                        }
                    }
                    _ => {
                        let visits = match operation {
                            Operation::GridRatio => &mut budget.layout_work.grid_ratio_items,
                            Operation::GridGrowthLimits => {
                                &mut budget.layout_work.grid_limit_tracks
                            }
                            Operation::FlexColumns => &mut budget.layout_work.flex_items,
                            Operation::FlexBaseline => &mut budget.layout_work.flex_baseline_items,
                            Operation::Clearance
                            | Operation::FlexRatioCross
                            | Operation::PositionedRatio => &mut budget.layout_work.child_questions,
                            _ => unreachable!(),
                        };
                        for &child in ctx.tree.children(ctx.node) {
                            std::hint::black_box(ctx.tree.style(child));
                            *visits += 1;
                        }
                    }
                }
            }
        }
        self.frame.step(ctx, budget)
    }
}

fn seeded_registry(operation: Operation) -> SolverRegistry {
    registry().with_configured_factory(move |question| {
        let factory = match (operation, question.solver) {
            (
                Operation::Lines
                | Operation::Clearance
                | Operation::PositionedRatio
                | Operation::ScrollRectangles,
                Solver::Block,
            ) => exact_layout_block::block_factory,
            (
                Operation::GridRatio | Operation::GridGrowthLimits | Operation::ScrollRectangles,
                Solver::Grid,
            ) => registry().grid,
            (
                Operation::FlexColumns
                | Operation::FlexBaseline
                | Operation::FlexRatioCross
                | Operation::CyclicLeaf { .. }
                | Operation::ScrollRectangles,
                Solver::Flex,
            ) => exact_layout_flex::flex_factory,
            _ => return None,
        };
        Some(factory(question.node, &question.kind).map(|frame| {
            Box::new(RepeatedTraversal {
                frame,
                seed: Some(operation),
                repeat: None,
            }) as Box<dyn SolverFrame>
        }))
    })
}

#[derive(Debug, Default)]
struct Reading {
    charges: u32,
    questions: u32,
    peak_questions: u32,
    visits: u32,
    peak_visits: u32,
    time: Duration,
}

fn measure(
    job: &mut LayoutJob,
    root: NodeKey,
    solver: Solver,
    width: i32,
    operation: Operation,
) -> (FragmentId, Reading) {
    job.start(root, space(width), solver).unwrap();
    let start = Instant::now();
    let mut reading = Reading::default();
    let fragment = loop {
        let mut budget = Budget::new(SLICE);
        let result = job.step(&mut budget);
        let visits = operation.count(&budget.layout_work);
        reading.visits += visits;
        reading.peak_visits = reading.peak_visits.max(visits);
        reading.charges += budget.spent;
        reading.questions += budget.layout_work.child_questions;
        reading.peak_questions = reading
            .peak_questions
            .max(budget.layout_work.child_questions);
        match result {
            Poll::Yielded => assert!(budget.spent > 0),
            Poll::Done(accepted) => break accepted.root,
            Poll::NeedsShaping(batch) => {
                let mut shaper = DeterministicShaper::default();
                for (ticket, input) in batch.requests {
                    job.deliver_shaping(ticket, Ok(shaper.shape(&input.request())))
                        .unwrap();
                }
            }
            other => panic!("{other:?}"),
        }
    };
    reading.time = start.elapsed();
    (fragment, reading)
}

fn check_bound(
    reading: &Reading,
    visits: std::ops::RangeInclusive<u32>,
    charge_bound: u32,
    seeded: bool,
) {
    let accepted = visits.contains(&reading.visits)
        && reading.peak_visits <= SLICE
        && reading.peak_questions <= SLICE
        && reading.charges <= charge_bound;
    if seeded {
        assert!(
            reading.peak_visits > SLICE,
            "seed failed to repeat a traversal: {reading:?}"
        );
    }
    assert_eq!(accepted, !seeded, "{reading:?}");
}

#[test]
fn positioned_replaced_auto_width_asks_only_for_the_layout() {
    use std::rc::Rc;
    let operation = Operation::PositionedRatio;
    for n in [8, 64] {
        for seeded in [false, true] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, BoxStyle::default());
            let mut image = LeafMetrics::fixed([px(300), px(150)]);
            image.ratio = Some(73. / 31.);
            image.has_natural_size = false;
            for _ in 0..n {
                let leaf = tree.insert(
                    Some(root),
                    BoxStyle {
                        position: Position::Absolute,
                        leaf_sizing: LeafSizing::Replaced {
                            ratio_from_host: true,
                        },
                        ..Default::default()
                    },
                );
                tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(Rc::new(image)))
                    .unwrap();
            }
            let mut factories = if seeded {
                seeded_registry(operation)
            } else {
                registry()
            };
            factories.register_measured_leaves();
            let releases = LayoutReleases::default();
            let mut job = releases.job(1, 1, tree, factories);
            let (first, cold) = measure(&mut job, root, Solver::Block, 500, operation);
            let (again, retained) = measure(&mut job, root, Solver::Block, 500, operation);
            assert_eq!(first, again);
            assert_eq!(retained.visits, 0);
            println!("positioned ratio {n} leaves, seed {seeded}: {cold:?}, retained {retained:?}");
            check_bound(&cold, n..=n, 16 * n + 32, seeded);
        }
    }
}

#[test]
fn flexed_ratio_cross_uses_the_existing_child_questions() {
    let operation = Operation::FlexRatioCross;
    for n in [8, 64] {
        for seeded in [false, true] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Start,
                    ..Default::default()
                },
            );
            for _ in 0..n {
                let item = tree.insert(
                    Some(root),
                    BoxStyle {
                        aspect_ratio: Some(AspectRatio::new(3., 2.)),
                        ..Default::default()
                    },
                );
                tree.set_text(item, "XX XX".into());
            }
            let factories = if seeded {
                seeded_registry(operation)
            } else {
                registry()
            };
            let releases = LayoutReleases::default();
            let mut job = releases.job(1, 1, tree, factories);
            let (first, cold) = measure(&mut job, root, Solver::Flex, 500, operation);
            let (again, retained) = measure(&mut job, root, Solver::Flex, 500, operation);
            assert_eq!(first, again);
            assert_eq!(retained.visits, 0);
            println!("ratio cross {n} items, seed {seeded}: {cold:?}, retained {retained:?}");
            check_bound(&cold, n..=4 * n, 100 * n + 32, seeded);
        }
    }
}

#[test]
fn cyclic_maximum_reads_inline_minimum_once_per_requested_leaf() {
    cyclic_leaf_reads_inline_minimum_once_per_requested_leaf(false);
}

#[test]
fn cyclic_preferred_reads_inline_minimum_once_per_requested_leaf() {
    cyclic_leaf_reads_inline_minimum_once_per_requested_leaf(true);
}

fn cyclic_leaf_reads_inline_minimum_once_per_requested_leaf(preferred: bool) {
    use std::rc::Rc;
    let operation = Operation::CyclicLeaf { preferred };
    for n in [8, 64] {
        for seeded in [false, true] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display: Display::Flex,
                    ..Default::default()
                },
            );
            for _ in 0..n {
                let wrapper = tree.insert(Some(root), BoxStyle::default());
                let leaf = tree.insert(
                    Some(wrapper),
                    BoxStyle {
                        display: Display::Block,
                        size: [
                            if preferred {
                                LengthValue::Percent(1.)
                            } else {
                                LengthValue::Px(77.)
                            },
                            LengthValue::Auto,
                        ],
                        max_size: [
                            if preferred {
                                LengthValue::Auto
                            } else {
                                LengthValue::Percent(1.)
                            },
                            LengthValue::Auto,
                        ],
                        leaf_sizing: LeafSizing::Replaced {
                            ratio_from_host: true,
                        },
                        ..Default::default()
                    },
                );
                tree.set_measured_leaf(
                    leaf,
                    tree.epoch(leaf),
                    Some(Rc::new(LeafMetrics::fixed([px(80), px(21)]))),
                )
                .unwrap();
            }
            let mut factories = if seeded {
                seeded_registry(operation)
            } else {
                registry()
            };
            factories.register_measured_leaves();
            let releases = LayoutReleases::default();
            let mut job = releases.job(1, 1, tree, factories);
            let (first, cold) = measure(&mut job, root, Solver::Flex, 500, operation);
            let (again, retained) = measure(&mut job, root, Solver::Flex, 500, operation);
            assert_eq!(first, again);
            assert_eq!(retained.visits, 0);
            println!(
                "cyclic leaf {n} leaves, preferred {preferred}, seed {seeded}: {cold:?}, retained {retained:?}"
            );
            check_bound(&cold, n..=n, 80 * n + 32, seeded);
        }
    }
}

#[test]
fn line_overflow_has_constant_work_per_published_line() {
    let operation = Operation::Lines;
    for n in [8, 64] {
        for seeded in [false, true] {
            let text = |word| {
                std::iter::repeat_n(word, n as usize)
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, sized(50., 5.));
            tree.set_text(root, text("x"));
            tree.set_text_style(
                root,
                TextStyle {
                    white_space: WhiteSpace::Pre,
                    line_height: Some(px(20)),
                    ..Default::default()
                },
            );
            let factories = if seeded {
                seeded_registry(operation)
            } else {
                registry()
            };
            let releases = LayoutReleases::default();
            let mut job = releases.job(1, 1, tree, factories);
            for word in ["x", "y"] {
                if word == "y" {
                    let edited = text(word);
                    assert_eq!(
                        job.write(move |tree| tree.set_text(root, edited)),
                        WriteDisposition::Applied
                    );
                }
                let (id, reading) = measure(&mut job, root, Solver::Block, 50, operation);
                let fragment = job.arena().get(id);
                assert_eq!(fragment.overflow.height, px(20 * n as i32));
                assert_eq!(fragment.size.height, px(5));
                println!("{n} lines, seed {seeded}, text {word}: {reading:?}");
                check_bound(&reading, n..=n, 128 + 96 * n, seeded);
            }
        }
    }
}

#[test]
fn grid_ratio_column_review_bounds_the_work_of_each_turn() {
    let operation = Operation::GridRatio;
    for n in [8, 64] {
        for seeded in [false, true] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display: Display::Grid,
                    size: [LengthValue::Px(50.), LengthValue::Auto],
                    ..block()
                },
            );
            let children: Vec<_> = (0..n)
                .map(|_| {
                    let item = tree.insert(
                        Some(root),
                        BoxStyle {
                            aspect_ratio: Some(AspectRatio::new(1., 1.)),
                            ..block()
                        },
                    );
                    tree.insert(Some(item), sized(10., 70.))
                })
                .collect();
            let factories = if seeded {
                seeded_registry(operation)
            } else {
                registry()
            };
            let releases = LayoutReleases::default();
            let mut job = releases.job(1, 1, tree, factories);
            for size in [70, 90] {
                if size == 90 {
                    let first = children[0];
                    assert_eq!(
                        job.write(move |tree| tree.set_style(first, sized(10., 90.))),
                        WriteDisposition::Applied
                    );
                }
                let (id, reading) = measure(&mut job, root, Solver::Grid, 50, operation);
                let grid = job.arena().get(id);
                assert_eq!(grid.children.len(), n as usize);
                let item = job.arena().get(grid.children.get(0).unwrap().fragment);
                assert_eq!(item.size.width, px(size));
                assert!(reading.questions >= n);
                println!("{n} grid items, seed {seeded}, width {size}: {reading:?}");
                check_bound(&reading, n..=n, 160 + 256 * n, seeded);
            }
        }
    }
}

#[test]
fn capped_column_work_is_bounded_in_cold_and_restarted_layouts() {
    capped_column_work(Operation::FlexColumns, AlignItems::Normal);
}

#[test]
fn column_baseline_work_is_bounded_in_cold_and_restarted_layouts() {
    capped_column_work(Operation::FlexBaseline, AlignItems::Baseline);
}

fn capped_column_work(operation: Operation, align_items: AlignItems) {
    for n in [8, 64] {
        for seeded in [false, true] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, sized(3000., 300.));
            let columns = tree.insert(
                Some(root),
                BoxStyle {
                    display: Display::Flex,
                    position: Position::Absolute,
                    flex_direction: FlexDirection::ColumnReverse,
                    flex_wrap: FlexWrap::Wrap,
                    align_items,
                    max_size: [LengthValue::Auto, LengthValue::Px(100.)],
                    ..block()
                },
            );
            let item = BoxStyle {
                flex_shrink: 0.,
                ..sized(30., 60.)
            };
            let first = tree.insert(Some(columns), item.clone());
            for _ in 1..n {
                tree.insert(Some(columns), item.clone());
            }
            let factories = if seeded {
                seeded_registry(operation)
            } else {
                registry()
            };
            let releases = LayoutReleases::default();
            let mut job = releases.job(1, 1, tree, factories);
            for delta in [0, 10] {
                if delta == 10 {
                    let mut smaller = item.clone();
                    smaller.size[0] = LengthValue::Px(20.);
                    assert_eq!(
                        job.write(move |tree| tree.set_style(first, smaller)),
                        WriteDisposition::Applied
                    );
                }
                let (id, reading) = measure(&mut job, root, Solver::Block, 3000, operation);
                let parent = job.arena().get(id);
                let flex = job.arena().get(parent.children.get(0).unwrap().fragment);
                assert_eq!(flex.size.width, px(30 * n as i32 - delta));
                assert!(reading.questions >= n);
                println!(
                    "{operation:?}, {n} flex items, seed {seeded}, delta {delta}: {reading:?}"
                );
                let max_visits = if matches!(operation, Operation::FlexBaseline) {
                    2 * n
                } else {
                    4 * n
                };
                check_bound(&reading, n..=max_visits, 160 + 100 * n, seeded);
            }
            let (_, unchanged) = measure(&mut job, root, Solver::Block, 3000, operation);
            assert_eq!(unchanged.visits, 0);
        }
    }
}

#[test]
fn clearance_floor_uses_only_the_existing_block_questions() {
    let operation = Operation::Clearance;
    // `nested`: the cleared block's one child holds the k blocks.
    for nested in [false, true] {
        for k in [8u32, 64] {
            // In-flow block boxes in the cleared block's formatting context.
            let n = k + u32::from(nested);
            for seeded in [false, true] {
                let mut tree = SimpleTree::default();
                let root = tree.insert(None, block());
                tree.insert(
                    Some(root),
                    BoxStyle {
                        float: FloatSide::Left,
                        ..sized(53., 143.)
                    },
                );
                let parent = tree.insert(
                    Some(root),
                    BoxStyle {
                        clear: ClearSide::Left,
                        padding: [
                            LengthValue::Px(7.),
                            LengthValue::Auto,
                            LengthValue::Auto,
                            LengthValue::Auto,
                        ],
                        ..block()
                    },
                );
                let holder = if nested {
                    tree.insert(
                        Some(parent),
                        BoxStyle {
                            padding: [
                                LengthValue::Px(1.),
                                LengthValue::Auto,
                                LengthValue::Auto,
                                LengthValue::Auto,
                            ],
                            ..block()
                        },
                    )
                } else {
                    parent
                };
                let item = |margin| BoxStyle {
                    margin: [
                        LengthValue::Px(margin),
                        LengthValue::Px(0.),
                        LengthValue::Px(0.),
                        LengthValue::Px(0.),
                    ],
                    ..sized(200., 10.)
                };
                let first = tree.insert(Some(holder), item(-31.));
                for _ in 1..k {
                    tree.insert(Some(holder), item(-31.));
                }
                let factories = if seeded {
                    seeded_registry(operation)
                } else {
                    registry()
                };
                let releases = LayoutReleases::default();
                let mut job = releases.job(1, 1, tree, factories);
                for edited in [false, true] {
                    if edited {
                        assert_eq!(
                            job.write(move |tree| tree.set_style(first, item(-41.))),
                            WriteDisposition::Applied
                        );
                    }
                    let (id, reading) = measure(&mut job, root, Solver::Block, 367, operation);
                    let fragment = job.arena().get(id);
                    let placed = fragment.children.get(1).unwrap();
                    assert_eq!(placed.offset.y, px(143));
                    let cleared = job.arena().get(placed.fragment);
                    let items = if nested {
                        let holder = cleared.children.get(0).unwrap();
                        assert_eq!(holder.offset.y, px(7));
                        job.arena().get(holder.fragment)
                    } else {
                        cleared
                    };
                    assert_eq!(items.children.len(), k as usize);
                    // Every item's negative margin stops at the float's edge:
                    // the cleared block's border edge, 7 px above the holder.
                    let floor = if nested { px(-7) } else { px(0) };
                    assert!(items.children.iter().all(|child| child.offset.y == floor));
                    println!(
                        "clearance floor, nested {nested}, {n} descendants, seed {seeded}, edit {edited}: {reading:?}"
                    );
                    // Each in-flow block is asked once provisionally and once
                    // placed, again for each ancestor re-laid out when its
                    // offset resolves: depth h costs 2(h + 1) questions.
                    let depth = 1 + u32::from(nested);
                    let bound = 2 * (depth + 1) * n + 16;
                    if seeded {
                        assert!(reading.visits > bound, "seed stayed in bound: {reading:?}");
                    } else {
                        assert!(
                            (n..=bound).contains(&reading.visits)
                                && reading.peak_visits <= SLICE
                                && reading.charges <= 192 + 80 * n,
                            "{reading:?}"
                        );
                    }
                }
                let (_, unchanged) = measure(&mut job, root, Solver::Block, 367, operation);
                assert_eq!(unchanged.visits, 0);
            }
        }
    }
}

#[test]
fn intrinsic_growth_limit_work_follows_contributions() {
    // `Mixed`: each item spans one auto row and seven fixed rows with a zero
    // contribution; the scan visits all eight tracks.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Shape {
        Single,
        Span,
        Mixed,
    }
    for shape in [Shape::Single, Shape::Span, Shape::Mixed] {
        let operation = Operation::GridGrowthLimits;
        for n in [8, 64] {
            for seeded in [false, true] {
                let mut tree = SimpleTree::default();
                let mut grid = BoxStyle {
                    display: Display::Grid,
                    ..sized(648., 512.)
                };
                if shape == Shape::Mixed {
                    grid.grid.rows = std::iter::once(GridTrackSize::Auto)
                        .chain(std::iter::repeat_n(
                            GridTrackSize::Length(LengthValue::Px(3.)),
                            7,
                        ))
                        .collect();
                }
                let root = tree.insert(None, grid);
                let item = move |width| {
                    let mut style = sized(width, if shape == Shape::Single { 4. } else { 0. });
                    match shape {
                        Shape::Single => {}
                        Shape::Span => {
                            style.grid_item.placement[1] = [GridLine::Line(1), GridLine::Line(3)];
                        }
                        Shape::Mixed => {
                            style.grid_item.placement[0] = [GridLine::Line(1), GridLine::Line(2)];
                            style.grid_item.placement[1] = [GridLine::Line(1), GridLine::Line(9)];
                        }
                    }
                    style
                };
                let first = tree.insert(Some(root), item(54.));
                for _ in 1..n {
                    tree.insert(Some(root), item(54.));
                }
                let factories = if seeded {
                    seeded_registry(operation)
                } else {
                    registry()
                };
                let releases = LayoutReleases::default();
                let mut job = releases.job(1, 1, tree, factories);
                for edited in [false, true] {
                    if edited {
                        assert_eq!(
                            job.write(move |tree| tree.set_style(first, item(55.))),
                            WriteDisposition::Applied
                        );
                    }
                    let (id, reading) = measure(&mut job, root, Solver::Grid, 648, operation);
                    let fragment = job.arena().get(id);
                    assert_eq!(fragment.children.len(), n as usize);
                    println!(
                        "grid limits, {n} items, {shape:?}, seed {seeded}, edit {edited}: {reading:?}"
                    );
                    // Single-track `auto` axes coalesce per track and skip `MinLimit` (only
                    // `min-content` max or spanning items participate); spanning axes scan
                    // both growth-limit stages.
                    let visits = match shape {
                        Shape::Single => 1 + n,
                        Shape::Span => (1 + 2 * 2) * n,
                        Shape::Mixed => 1 + 2 * 8 * n,
                    };
                    check_bound(&reading, visits..=visits, 200 + 192 * n, seeded);
                }
                let (_, unchanged) = measure(&mut job, root, Solver::Grid, 648, operation);
                assert_eq!(unchanged.visits, 0);
            }
        }
    }
}

/// The seed that repeats the translation is `content_alignment::work_seed`,
/// beside the private records it moves.
#[test]
fn block_content_alignment_visits_each_record_once() {
    for n in [8, 64] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(
            None,
            BoxStyle {
                align_content: AlignContent::End,
                ..sized(200., n as f32 + 20.)
            },
        );
        let first = tree.insert(Some(root), sized(2., 1.));
        for _ in 1..n {
            tree.insert(Some(root), sized(2., 1.));
        }
        let operation = Operation::BlockAlignment;
        let releases = LayoutReleases::default();
        let mut job = releases.job(1, 1, tree, registry());
        for edited in [false, true] {
            if edited {
                assert_eq!(
                    job.write(move |tree| tree.set_style(first, sized(3., 1.))),
                    WriteDisposition::Applied
                );
            }
            let (id, reading) = measure(&mut job, root, Solver::Block, 200, operation);
            let fragment = job.arena().get(id);
            assert_eq!(fragment.children.get(0).unwrap().offset.y, px(20));
            println!("block alignment {n}, edit {edited}: {reading:?}");
            check_bound(&reading, n..=n, 100 + 24 * n, false);
        }
        let (_, unchanged) = measure(&mut job, root, Solver::Block, 200, operation);
        assert_eq!(unchanged.visits, 0);
    }
}

#[test]
fn scroll_geometry_visits_two_rectangles_per_in_flow_box() {
    for (display, solver) in [
        (Display::Block, Solver::Block),
        (Display::Flex, Solver::Flex),
        (Display::Grid, Solver::Grid),
    ] {
        for n in [8, 64] {
            for seeded in [false, true] {
                let mut tree = SimpleTree::default();
                let root = tree.insert(
                    None,
                    BoxStyle {
                        display,
                        position: Position::Relative,
                        overflow: [Overflow::Auto; 2],
                        ..sized(200., 200.)
                    },
                );
                let first = tree.insert(Some(root), sized(2., 1.));
                let pending_end = solver == Solver::Block;
                for index in 1..n {
                    let mut child = sized(2., 1.);
                    if pending_end && index == n - 1 {
                        child.size[1] = LengthValue::Px(0.);
                        child.margin[2] = LengthValue::Px(5.);
                    }
                    tree.insert(Some(root), child);
                }
                let positioned = n / 2;
                for _ in 0..positioned {
                    tree.insert(
                        Some(root),
                        BoxStyle {
                            position: Position::Absolute,
                            ..sized(2., 1.)
                        },
                    );
                }
                let operation = Operation::ScrollRectangles;
                let factories = if seeded {
                    seeded_registry(operation)
                } else {
                    registry()
                };
                let releases = LayoutReleases::default();
                let mut job = releases.job(1, 1, tree, factories);
                for edited in [false, true] {
                    if edited {
                        assert_eq!(
                            job.write(move |tree| tree.set_style(first, sized(3., 1.))),
                            WriteDisposition::Applied
                        );
                    }
                    let (id, reading) = measure(&mut job, root, solver, 200, operation);
                    let fragment = job.arena().get(id);
                    assert_eq!(fragment.scroll.as_deref().unwrap().overflow.width, px(200));
                    // Placement can contribute a visual and a margin rectangle in a single step.
                    assert!(reading.peak_visits <= 2 * SLICE || seeded);
                    println!("{display:?} scroll {n}, seed {seeded}, edit {edited}: {reading:?}");
                    // One extra contribution for grid tracks or a pending block end.
                    let bound =
                        2 * n + positioned + u32::from(solver == Solver::Grid || pending_end);
                    let seed = 2 * (n + positioned);
                    assert_eq!(reading.visits, bound + if seeded { seed } else { 0 });
                    assert_eq!(
                        reading.visits <= bound && reading.charges <= 200 + 150 * n,
                        !seeded
                    );
                }
                let (_, unchanged) = measure(&mut job, root, solver, 200, operation);
                assert_eq!(unchanged.visits, 0);
            }
        }
    }
}

#[test]
fn scroll_overflow_visits_each_emitted_line_once() {
    for n in [8, 64] {
        for seeded in [false, true] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    overflow: [Overflow::Hidden; 2],
                    ..sized(80., 0.)
                },
            );
            let style = TextStyle {
                white_space: WhiteSpace::Pre,
                line_height: Some(px(8)),
                ..Default::default()
            };
            tree.set_text_style(root, style);
            tree.set_text(root, vec!["X"; n].join("\n"));
            let operation = Operation::ScrollRectangles;
            let registry = if seeded {
                seeded_registry(operation)
            } else {
                registry()
            };
            let releases = LayoutReleases::default();
            let mut job = releases.job(1, 1, tree, registry);
            for edit in [false, true] {
                if edit {
                    assert_eq!(
                        job.write(move |tree| tree.set_text(root, vec!["XX"; n].join("\n"))),
                        WriteDisposition::Applied
                    );
                }
                let (id, reading) = measure(&mut job, root, Solver::Block, 80, operation);
                let f = job.arena().get(id);
                assert_eq!(line_summaries(job.arena(), &f).len(), n);
                assert!(f.scroll.as_deref().unwrap().overflow.height > px(8 * n as i32));
                let bound = n as u32;
                println!("scroll lines {n}, edit {edit}, seed {seeded}: {reading:?}");
                assert_eq!(reading.visits, if seeded { 2 * bound } else { bound });
                assert_eq!(reading.visits <= bound, !seeded);
            }
            let (_, cached) = measure(&mut job, root, Solver::Block, 80, operation);
            assert_eq!(cached.visits, 0);
        }
    }
}

#[test]
fn the_standard_clamp_commits_only_the_requested_lines() {
    let limit = 2u32;
    for n in [8, 64] {
        for seeded in [false, true] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, sized(50., 5.));
            tree.set_text_style(
                root,
                TextStyle {
                    white_space: WhiteSpace::Pre,
                    ..Default::default()
                },
            );
            tree.set_text(root, vec!["x"; n].join("\n"));
            tree.set_paragraph_limit(root, (!seeded).then(|| limit.try_into().unwrap()));
            let reg = registry().with_configured_factory(|question| {
                Some(Ok(Box::new(
                    exact_layout_block::BlockFrame::new(&question.kind).with_paragraph_clamping(),
                )))
            });
            let releases = LayoutReleases::default();
            let mut job = releases.job(1, 1, tree, reg);
            let (_, reading) = measure(&mut job, root, Solver::Block, 50, Operation::Lines);
            println!("{n} source lines, limit {limit}, seed {seeded}: {reading:?}");
            assert_eq!(reading.visits <= limit, !seeded);
            assert_eq!(reading.visits, if seeded { n as u32 } else { limit });
            assert!(reading.charges <= 128 + 96 * n as u32);
            let (_, retained) = measure(&mut job, root, Solver::Block, 50, Operation::Lines);
            assert_eq!(retained.visits, 0);
            assert_eq!(
                job.write(move |tree| tree.set_paragraph_limit(root, std::num::NonZeroU32::new(1))),
                WriteDisposition::Applied
            );
            let (id, edited) = measure(&mut job, root, Solver::Block, 50, Operation::Lines);
            assert_eq!(edited.visits, 1);
            assert_eq!(line_summaries(job.arena(), &job.arena().get(id)).len(), 1);
        }
    }
}

#[test]
fn an_unread_block_minimum_reuses_the_layout() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, sized(30., 17.));
    let mut job = session(tree);
    let mut previous = None;
    for block in [
        Available::MaxContent,
        Available::MinContent,
        Available::MaxContent,
    ] {
        let mut offer = space(30);
        offer.available[1] = block;
        job.start(root, offer, Solver::Block).unwrap();
        let current = finish(&mut job, 8).root;
        if let Some(previous) = previous {
            assert_eq!(
                current, previous,
                "the block size and its inputs are unchanged"
            );
        }
        previous = Some(current);
    }
}

#[test]
fn intrinsic_flex_item_bounds_use_the_existing_item_visits() {
    for n in [8u32, 64] {
        for seeded in [false, true] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, sized(4096., 40.));
            let row = tree.insert(
                Some(root),
                BoxStyle {
                    display: Display::Flex,
                    position: Position::Absolute,
                    ..block()
                },
            );
            for _ in 0..n {
                let item = tree.insert(
                    Some(row),
                    BoxStyle {
                        size: [LengthValue::Px(7.5), LengthValue::Auto],
                        max_size: [LengthValue::Px(43.), LengthValue::Auto],
                        flex_grow: 2.,
                        ..block()
                    },
                );
                tree.set_text(item, "northbound".into());
            }
            let factories = if seeded {
                seeded_registry(Operation::FlexColumns)
            } else {
                registry()
            };
            let releases = LayoutReleases::default();
            let mut job = releases.job(1, 1, tree, factories);
            let (result, reading) =
                measure(&mut job, root, Solver::Block, 4096, Operation::FlexColumns);
            let row = job.arena().get(result).children.get(0).unwrap().fragment;
            assert_eq!(job.arena().get(row).size.width.raw(), 480 * n as i32);
            println!("{n} preferred flex items, seed {seeded}: {reading:?}");
            check_bound(&reading, n..=8 * n, 512 + 512 * n, seeded);
            assert_eq!(
                measure(&mut job, root, Solver::Block, 4096, Operation::FlexColumns)
                    .1
                    .visits,
                0
            );
        }
    }
}

#[test]
fn a_replaced_item_repeats_grid_tracks_only_when_its_contribution_changes() {
    use std::rc::Rc;
    use LengthValue::{Keyword, Percent, Px};

    let operation = Operation::GridGrowthLimits;
    for n in [8, 64] {
        for limit in [Percent(1.), Keyword(SizeKeyword::Stretch)] {
            let grid = move |row| BoxStyle {
                display: Display::Grid,
                grid: GridStyle {
                    columns: vec![GridTrackSize::MaxContent; n as usize],
                    rows: vec![GridTrackSize::Length(Px(row))],
                },
                justify_content: JustifyContent::Start,
                ..block()
            };
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, grid(40.));
            let mut style = block();
            style.leaf_sizing = LeafSizing::Replaced {
                ratio_from_host: true,
            };
            style.max_size[1] = limit;
            let leaf = tree.insert(Some(root), style);
            let mut image = LeafMetrics::fixed([px(40), px(20)]);
            image.ratio = Some(2.);
            tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(Rc::new(image)))
                .unwrap();
            for _ in 1..n {
                tree.insert(Some(root), sized(4., 4.));
            }
            let mut factories = registry();
            factories.register_measured_leaves();
            let releases = LayoutReleases::default();
            let mut job = releases.job(1, 1, tree, factories);
            for (row, width, passes) in [(None, 40, 1), (Some(10.), 20, 2), (Some(20.), 40, 1)] {
                if let Some(height) = row {
                    assert_eq!(
                        job.write(move |tree| tree.set_style(root, grid(height))),
                        WriteDisposition::Applied
                    );
                }
                let (id, reading) = measure(&mut job, root, Solver::Grid, 500, operation);
                let fragment = job.arena().get(id);
                assert_eq!(fragment.children.get(1).unwrap().offset.x, px(width));
                // Each pass visits the growth limit of each column once.
                assert_eq!(reading.visits, n * passes, "{limit:?} {row:?} {reading:?}");
                assert!(reading.peak_visits <= SLICE);
            }
        }
    }
}
