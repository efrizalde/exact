use exact_layout::*;
use exact_layout_grid::*;

fn px(n: i32) -> LayoutUnit {
    LayoutUnit::from_raw(n * 64)
}

fn length(n: f32) -> GridTrackSize {
    GridTrackSize::Length(LengthValue::Px(n))
}

fn point(x: i32, y: i32) -> LayoutPoint {
    LayoutPoint { x: px(x), y: px(y) }
}

struct Leaf(QuestionKind);

impl SolverFrame for Leaf {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        assert!(budget.charge(1));
        let text = ctx.tree.text(ctx.node);
        let sizes = MinMaxSizes {
            min_content: px(text.split_whitespace().map(str::len).max().unwrap_or(0) as i32 * 10),
            max_content: px(text.len() as i32 * 10),
        };
        let style = ctx.tree.style(ctx.node);
        let space = match &self.0 {
            QuestionKind::Intrinsic(_) => return FrameStep::Finish(FrameAnswer::Intrinsic(sizes)),
            QuestionKind::Layout(space) | QuestionKind::Measure(space) => space,
        };
        let size = |axis: usize, fallback| {
            space.fixed[axis]
                .map(|(size, _)| size)
                .unwrap_or_else(|| match style.size[axis] {
                    LengthValue::Px(value) => LayoutUnit::from_f32(value, Rounding::Trunc).unwrap(),
                    LengthValue::Percent(value) => {
                        resolve_percent(space.percent_basis[axis].unwrap(), value, Rounding::Trunc)
                            .unwrap()
                    }
                    _ => fallback,
                })
        };
        let size = LayoutSize {
            width: size(0, sizes.max_content),
            height: size(1, px(10)),
        };
        let f = Fragment {
            node: ctx.node,
            key: ctx.key.unwrap(),
            size,
            proof: HeightProof::Measured,
            baselines: Baselines {
                first: Some(px(7)),
                last: Some(px(7)),
            },
            overflow: LayoutRect {
                width: size.width,
                height: size.height,
                ..Default::default()
            },
            ..Default::default()
        };
        FrameStep::Finish(FrameAnswer::Layout(ctx.arena.insert(f)))
    }
}

fn registry() -> SolverRegistry {
    let mut registry = SolverRegistry::new(|_, kind| Ok(Box::new(Leaf(kind.clone()))));
    register_grid(&mut registry);
    registry
}

fn run(job: &mut LayoutJob, root: NodeKey, budget: u32) -> (FragmentId, u64, u32) {
    let space = ConstraintSpace {
        writing: job.tree().style(root).writing,
        ..Default::default()
    };
    job.start(root, space, Solver::Grid).unwrap();
    finish(job, budget)
}

fn finish(job: &mut LayoutJob, budget: u32) -> (FragmentId, u64, u32) {
    let mut total = 0;
    let mut max = 0;
    loop {
        let mut slice = Budget::new(budget);
        let result = job.step(&mut slice);
        total += u64::from(slice.spent);
        max = max.max(slice.spent);
        match result {
            Poll::Done(accepted) => return (accepted.root, total, max),
            Poll::Refused(error) => panic!("unexpected layout refusal: {error:?}"),
            Poll::Yielded => assert!(slice.spent > 0),
            Poll::NeedsShaping(_) => panic!("leaf double performs no shaping"),
        }
    }
}

fn source(columns: Vec<GridTrackSize>, rows: Vec<GridTrackSize>) -> BoxStyle {
    BoxStyle {
        display: Display::Grid,
        grid: GridStyle { columns, rows },
        ..Default::default()
    }
}

fn fixture(style: BoxStyle, count: usize) -> (SimpleTree, NodeKey, Vec<NodeKey>) {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, style);
    let children = (0..count)
        .map(|_| tree.insert(Some(root), BoxStyle::default()))
        .collect();
    (tree, root, children)
}

fn geometry(job: &LayoutJob, root: FragmentId) -> Vec<(LayoutPoint, LayoutSize)> {
    job.arena()
        .get(root)
        .children
        .iter()
        .map(|child| (child.offset, job.arena().get(child.fragment).size))
        .collect()
}

fn run_frame(
    tree: &SimpleTree,
    root: NodeKey,
    kind: QuestionKind,
    arena: &FragmentArena,
) -> FrameAnswer {
    let key = match &kind {
        QuestionKind::Layout(space) | QuestionKind::Measure(space) => {
            Some((arena.intern_space(space, tree.deps(root)), tree.epoch(root)))
        }
        QuestionKind::Intrinsic(_) => None,
    };
    let mut frame = GridFrame::new(&kind);
    let mut ctx = StepContext {
        prior: None,
        tree,
        arena,
        node: root,
        key,
        child: None,
        child_proof: None,
        provisional: None,
        shaping: &[],
        inline_cache: None,
    };
    let mut old_answer = None;
    loop {
        let mut budget = Budget::new(16);
        match frame.step(&mut ctx, &mut budget) {
            FrameStep::Continue => assert_eq!(budget.spent, 16),
            FrameStep::Ask(question) => {
                if let Some(id) = old_answer.take() {
                    arena.release(id);
                }
                let key = match &question.kind {
                    QuestionKind::Layout(space) | QuestionKind::Measure(space) => Some((
                        arena.intern_space(space, tree.deps(question.node)),
                        tree.epoch(question.node),
                    )),
                    QuestionKind::Intrinsic(_) => None,
                };
                let mut context = StepContext {
                    prior: None,
                    node: question.node,
                    key,
                    child: None,
                    ..ctx
                };
                let FrameStep::Finish(answer) =
                    Leaf(question.kind).step(&mut context, &mut Budget::new(1))
                else {
                    panic!("leaf finishes in one step");
                };
                if let Some((space, _)) = key {
                    arena.release_space(space);
                }
                if let FrameAnswer::Layout(id) = answer {
                    old_answer = Some(id);
                }
                ctx.child = Some(Ok(answer));
            }
            FrameStep::Finish(answer) => {
                if let Some(id) = old_answer {
                    arena.release(id);
                }
                if let Some((space, _)) = key {
                    arena.release_space(space);
                }
                return answer;
            }
            FrameStep::Shape(_) => panic!("grid asks children to shape"),
            FrameStep::Refuse(error) => panic!("unexpected grid refusal: {error:?}"),
        }
    }
}

fn measure(tree: &SimpleTree, root: NodeKey) -> (FragmentArena, FragmentId) {
    let arena = FragmentArena::default();
    let kind = QuestionKind::Measure(ConstraintSpace::default());
    let FrameAnswer::Layout(id) = run_frame(tree, root, kind, &arena) else {
        panic!("measurement must return a fragment");
    };
    (arena, id)
}

fn place(start: Option<i32>, span: u32) -> [GridLine; 2] {
    [
        start.map_or(GridLine::Auto, |n| GridLine::Line(n.saturating_add(1))),
        GridLine::Span(span),
    ]
}

fn item_style(tree: &mut SimpleTree, node: NodeKey, grid_item: GridItemStyle) {
    tree.set_style(
        node,
        BoxStyle {
            grid_item,
            ..tree.style(node).clone()
        },
    );
}

#[test]
fn registered_grid_reads_item_placement_and_container_style() {
    let mut container = source(vec![length(30.); 2], vec![length(10.)]);
    container.grid_container.auto_tracks[1] = vec![length(24.)];
    container.grid_container.justify_items = GridAlignment::Standard(AlignSelf::End);
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, container);
    let mut item = BoxStyle {
        size: [LengthValue::Px(10.), LengthValue::Auto],
        ..Default::default()
    };
    item.grid_item.placement = [
        [GridLine::Line(-2), GridLine::Auto],
        [GridLine::Line(2), GridLine::Auto],
    ];
    tree.insert(Some(root), item);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 16);
    assert_eq!(
        geometry(&job, id),
        [(
            point(50, 10),
            LayoutSize {
                width: px(10),
                height: px(24)
            }
        )]
    );
}

#[test]
fn static_grid_forwards_descendants_at_the_placed_item_offset() {
    let mut tree = SimpleTree::default();
    let parent = tree.insert(None, BoxStyle::default());
    let root = tree.insert(
        Some(parent),
        source(vec![length(40.); 2], vec![length(20.)]),
    );
    let mut inner = source(vec![], vec![]);
    inner.grid_item.placement[0] = place(Some(1), 1);
    inner.padding[3] = LengthValue::Px(6.);
    inner.padding[0] = LengthValue::Px(4.);
    let item = tree.insert(Some(root), inner);
    let absolute = tree.insert(
        Some(item),
        BoxStyle {
            position: Position::Absolute,
            ..Default::default()
        },
    );
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let placed = |job: &LayoutJob, id| {
        let f = job.arena().get(id);
        let item = f
            .children
            .iter()
            .find(|c| job.arena().get(c.fragment).node == absolute)
            .expect("the containing block places the descendant");
        (item.offset, f.out_of_flow.is_empty())
    };
    // The nested item grid forwards the descendant at its placed offset; the
    // root grid, though it has a parent, is the containing block of last resort.
    let (id, _, _) = run(&mut job, root, 16);
    assert_eq!(placed(&job, id), (point(46, 4), true));
}

#[test]
fn positioned_grid_uses_its_padding_box_and_rtl_static_rectangle() {
    let mut style = source(vec![], vec![]);
    style.position = Position::Relative;
    style.writing.direction = Direction::Rtl;
    style.size = [LengthValue::Px(100.), LengthValue::Px(50.)];
    style.padding[1] = LengthValue::Px(8.);
    style.padding[0] = LengthValue::Px(5.);
    let (mut tree, root, _) = fixture(style, 0);
    let mut child = BoxStyle {
        position: Position::Absolute,
        size: [LengthValue::Px(20.), LengthValue::Px(10.)],
        ..Default::default()
    };
    child.writing.direction = Direction::Rtl;
    tree.insert(Some(root), child.clone());
    child.inset[0] = LengthValue::Percent(0.5);
    child.inset[3] = LengthValue::Px(3.);
    tree.insert(Some(root), child.clone());
    child.inset = [LengthValue::Auto; 4];
    child.grid_item.justify_self = GridAlignment::Standard(AlignSelf::Center);
    tree.insert(Some(root), child);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 16);
    let positions = geometry(&job, id);
    assert_eq!(positions.len(), 3);
    assert_eq!(positions[0].0, point(88, 0));
    assert_eq!(
        positions[1].0,
        LayoutPoint {
            x: px(3),
            y: LayoutUnit::from_raw(1760)
        }
    );
    assert_eq!(positions[2].0, point(44, 0));
    assert!(job.arena().get(id).out_of_flow.is_empty());
}

#[test]
fn grid_transfers_its_definite_width_through_aspect_ratio() {
    for (box_sizing, expected) in [
        (
            BoxSizing::ContentBox,
            LayoutSize {
                width: px(220),
                height: px(110),
            },
        ),
        (
            BoxSizing::BorderBox,
            LayoutSize {
                width: px(200),
                height: px(100),
            },
        ),
    ] {
        let mut style = source(vec![], vec![]);
        style.box_sizing = box_sizing;
        style.aspect_ratio = Some(AspectRatio::new(2., 1.));
        style.size[0] = LengthValue::Px(200.);
        style.padding = [
            LengthValue::Px(5.),
            LengthValue::Px(10.),
            LengthValue::Px(5.),
            LengthValue::Px(10.),
        ];
        let (tree, root, _) = fixture(style, 0);
        let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
        let (id, _, _) = run(&mut job, root, 16);
        assert_eq!(job.arena().get(id).size, expected);
    }
}

#[test]
fn grid_transfers_item_block_minimum_into_intrinsic_inline_tracks() {
    let (mut tree, root, children) = fixture(source(vec![GridTrackSize::MaxContent], vec![]), 1);
    tree.set_style(
        children[0],
        BoxStyle {
            aspect_ratio: Some(AspectRatio::new(2., 1.)),
            min_size: [LengthValue::Auto, LengthValue::Px(50.)],
            ..Default::default()
        },
    );
    tree.set_text(children[0], "x".into());
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 16);
    assert_eq!(job.arena().get(id).size.width, px(100));
}

#[test]
fn grid_stretch_preserves_item_minimum_and_maximum() {
    let (mut tree, root, children) = fixture(source(vec![length(60.)], vec![length(60.)]), 1);
    tree.set_style(
        children[0],
        BoxStyle {
            min_size: [LengthValue::Px(100.), LengthValue::Auto],
            max_size: [LengthValue::Px(75.), LengthValue::Px(35.)],
            ..Default::default()
        },
    );
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 16);
    assert_eq!(
        geometry(&job, id),
        [(
            point(0, 0),
            LayoutSize {
                width: px(100),
                height: px(35)
            }
        )]
    );
}

#[test]
fn distributed_grid_content_alignment_starts_on_overflow() {
    for (justify, align) in [
        (JustifyContent::SpaceAround, AlignContent::SpaceAround),
        (JustifyContent::SpaceEvenly, AlignContent::SpaceEvenly),
    ] {
        for (direction, x) in [(Direction::Ltr, 0), (Direction::Rtl, -30)] {
            let mut style = source(vec![length(60.); 2], vec![length(60.); 2]);
            style.size = [LengthValue::Px(30.); 2];
            style.writing.direction = direction;
            style.justify_content = justify;
            style.align_content = align;
            let (tree, root, _) = fixture(style, 1);
            let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
            let (id, _, _) = run(&mut job, root, 16);
            assert_eq!(geometry(&job, id)[0].0, point(x, 0));
        }
    }
}

#[test]
fn grid_auto_repeat_reserves_fill_tracks_and_collapses_fit_gutters() {
    for (fit, size, next) in [(false, 20, 25), (true, 45, 50)] {
        let mut style = source(vec![], vec![length(10.)]);
        style.size[0] = LengthValue::Px(95.);
        style.gap[0] = LengthValue::Px(5.);
        style.grid_container.auto_repeat[0] = Some(GridAutoRepeat {
            at: 0,
            tracks: vec![GridTrackSize::MinMax(Box::new((
                length(20.),
                GridTrackSize::Fr(1.),
            )))],
            fit,
        });
        let (tree, root, _) = fixture(style, 2);
        let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
        let (id, _, _) = run(&mut job, root, 16);
        let geometry = geometry(&job, id);
        assert_eq!((geometry[0].1.width, geometry[1].0.x), (px(size), px(next)));
    }
}

fn repeated_positioned_grid(tracks: usize, fit: Option<bool>) -> BoxStyle {
    let mut style = source(vec![], vec![length(10.)]);
    style.position = Position::Relative;
    style.size[0] = LengthValue::Px(tracks as f32 * 20.);
    if let Some(fit) = fit {
        style.grid_container.auto_repeat[0] = Some(GridAutoRepeat {
            at: 0,
            tracks: vec![GridTrackSize::MinMax(Box::new((
                length(20.),
                GridTrackSize::Fr(1.),
            )))],
            fit,
        });
    } else {
        style.grid.columns = vec![length(20.); tracks];
    }
    style
}

fn absolute_leaf() -> BoxStyle {
    BoxStyle {
        position: Position::Absolute,
        size: [LengthValue::Px(10.); 2],
        ..Default::default()
    }
}

struct ExtraWork(GridFrame);

impl SolverFrame for ExtraWork {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        assert!(budget.charge(2_000));
        self.0.step(ctx, budget)
    }
}

#[test]
fn grid_repeat_and_position_work_stays_within_the_charged_track_bound() {
    // Two cells and one absolute item cost a fixed number of transitions.
    // Each fixed track is initialized, summarized, expanded and aligned.
    let within_bound = |tracks, cost| cost <= 96 + 12 * tracks as u64;
    for fit in [None, Some(false), Some(true)] {
        for tracks in [8, 64] {
            let (mut tree, root, _) = fixture(repeated_positioned_grid(tracks, fit), 2);
            tree.insert(Some(root), absolute_leaf());
            let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
            let (id, cold, _) = run(&mut job, root, u32::MAX);
            let (cached_id, cached, _) = run(&mut job, root, u32::MAX);
            assert_eq!(job.arena().get(id).children.len(), 3);
            assert_eq!(cached_id, id);
            assert!(cached <= 1, "cached grid layout charged {cached}");
            assert!(
                within_bound(tracks, cold),
                "{fit:?}, {tracks} tracks charged {cold}"
            );
            println!("{fit:?}, {tracks} tracks: cold {cold}, cached {cached}");
        }
    }
    let (mut tree, root, _) = fixture(repeated_positioned_grid(64, Some(true)), 2);
    tree.insert(Some(root), absolute_leaf());
    let mut solvers = registry();
    solvers.grid = |_, kind| Ok(Box::new(ExtraWork(GridFrame::new(kind))));
    let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
    let (_, seeded, _) = run(&mut job, root, u32::MAX);
    assert!(!within_bound(64, seeded), "extra work escaped the bound");
    println!("overcharged solve: {seeded}");
}

#[test]
fn grid_style_edit_matches_a_fresh_solve_and_refusal_preserves_the_old_fragment() {
    let make = |fit| {
        let (mut tree, root, _) = fixture(repeated_positioned_grid(8, Some(fit)), 2);
        tree.insert(Some(root), absolute_leaf());
        (tree, root)
    };
    let (tree, root) = make(true);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (first, _, _) = run(&mut job, root, 16);
    let first_bytes = canonicalize_fragment_tree(job.arena(), first).to_bytes();
    let first_geometry = geometry(&job, first);

    assert_eq!(
        job.write(move |tree| tree.set_style(root, repeated_positioned_grid(8, Some(false)))),
        WriteDisposition::Applied
    );
    job.start(root, ConstraintSpace::default(), Solver::Grid)
        .unwrap();
    assert!(matches!(job.step(&mut Budget::new(1)), Poll::Yielded));
    job.cancel();
    assert_eq!(job.accepted_root(), Some(first));
    assert_eq!(
        canonicalize_fragment_tree(job.arena(), first).to_bytes(),
        first_bytes
    );

    assert_eq!(
        job.write(move |tree| {
            tree.set_style(
                root,
                repeated_positioned_grid(MAX_GRID_TRACKS + 1, Some(false)),
            )
        }),
        WriteDisposition::Applied
    );
    job.start(root, ConstraintSpace::default(), Solver::Grid)
        .unwrap();
    let mut budget = Budget::new(128);
    assert!(matches!(
        job.step(&mut budget),
        Poll::Refused(LayoutRefusal::GridTrackLimit { .. })
    ));
    assert_eq!(job.accepted_root(), Some(first));
    assert_eq!(
        canonicalize_fragment_tree(job.arena(), first).to_bytes(),
        first_bytes
    );

    assert_eq!(
        job.write(move |tree| tree.set_style(root, repeated_positioned_grid(8, Some(false)))),
        WriteDisposition::Applied
    );
    let (replacement, _, _) = run(&mut job, root, 16);
    let (tree, fresh_root) = make(false);
    let releases = LayoutReleases::default();
    let mut fresh = releases.job(2, 1, tree, registry());
    let (rebuilt, _, _) = run(&mut fresh, fresh_root, 16);
    assert_eq!(geometry(&job, replacement), geometry(&fresh, rebuilt));
    assert_ne!(geometry(&job, replacement), first_geometry);
    assert_ne!(
        canonicalize_fragment_tree(job.arena(), replacement).to_bytes(),
        first_bytes
    );
}

#[test]
fn empty_grid_sizes_its_tracks_and_gaps() {
    let (tree, root, _) = fixture(
        BoxStyle {
            gap: [LengthValue::Px(2.), LengthValue::Px(3.)],
            ..source(vec![length(10.); 2], vec![length(20.); 3])
        },
        0,
    );
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 16);
    let f = job.arena().get(id);
    assert_eq!(
        f.size,
        LayoutSize {
            width: px(22),
            height: px(66)
        }
    );
    assert_eq!(f.proof, HeightProof::Measured);
}

#[test]
fn sized_tracks_fit_limits_and_stretch() {
    let columns = vec![
        length(20.),
        GridTrackSize::Length(LengthValue::Percent(0.1)),
        GridTrackSize::MinMax(Box::new((length(10.), length(30.)))),
        GridTrackSize::Fr(1.),
        GridTrackSize::Auto,
    ];
    let (mut tree, root, children) = fixture(
        BoxStyle {
            size: [LengthValue::Px(200.), LengthValue::Px(25.)],
            gap: [LengthValue::Px(5.), LengthValue::Px(0.)],
            ..source(columns, vec![length(25.)])
        },
        5,
    );
    tree.set_text(children[4], "abc".into());
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 16);
    let layout = geometry(&job, id);
    assert_eq!(
        layout.iter().map(|entry| entry.1.width).collect::<Vec<_>>(),
        [20, 20, 30, 80, 30].map(px)
    );
    assert_eq!(
        layout.iter().map(|entry| entry.0.x).collect::<Vec<_>>(),
        [0, 25, 50, 85, 170].map(px)
    );
    assert_eq!(job.arena().get(id).proof, HeightProof::Definite);
}

#[test]
fn fractional_tracks_partially_fill_and_freeze_minimums() {
    for (columns, expected) in [
        (vec![GridTrackSize::Fr(0.25); 2], [25, 25]),
        (
            vec![
                GridTrackSize::MinMax(Box::new((length(80.), GridTrackSize::Fr(1.)))),
                GridTrackSize::Fr(1.),
            ],
            [80, 20],
        ),
        (
            vec![
                GridTrackSize::MinMax(Box::new((length(80.), GridTrackSize::Fr(0.25)))),
                GridTrackSize::Fr(0.25),
            ],
            [80, 5],
        ),
    ] {
        let (tree, root, _) = fixture(
            BoxStyle {
                size: [LengthValue::Px(100.), LengthValue::Auto],
                justify_content: JustifyContent::Start,
                ..source(columns, vec![length(10.)])
            },
            2,
        );
        let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
        let (id, _, _) = run(&mut job, root, 16);
        assert_eq!(
            geometry(&job, id)
                .iter()
                .map(|entry| entry.1.width)
                .collect::<Vec<_>>(),
            expected.map(px)
        );
    }
}

#[test]
fn spanning_contribution_and_intrinsic_min_max() {
    let (mut tree, root, children) = fixture(
        source(vec![GridTrackSize::Auto; 2], vec![length(10.); 2]),
        3,
    );
    tree.set_text(children[0], "four six".into());
    item_style(
        &mut tree,
        children[0],
        GridItemStyle {
            placement: [place(Some(0), 2), place(Some(0), 1)],
            ..Default::default()
        },
    );
    let (arena, id) = measure(&tree, root);
    let f = arena.get(id);
    assert_eq!(f.size.width, px(80));
    assert_eq!(f.children.get(2).unwrap().offset, point(40, 10));
    let answer = run_frame(
        &tree,
        root,
        QuestionKind::Intrinsic(IntrinsicInput::default()),
        &arena,
    );
    assert_eq!(
        answer,
        FrameAnswer::Intrinsic(MinMaxSizes {
            min_content: px(40),
            max_content: px(80)
        })
    );
}

#[test]
fn fit_content_cap_redistributes_span_growth() {
    let columns = vec![
        GridTrackSize::FitContent(LengthValue::Px(60.)),
        GridTrackSize::Auto,
    ];
    let (mut tree, root, children) = fixture(source(columns, vec![length(10.); 2]), 3);
    tree.set_text(children[0], "one two three".into());
    item_style(
        &mut tree,
        children[0],
        GridItemStyle {
            placement: [place(Some(0), 2), place(Some(0), 1)],
            ..Default::default()
        },
    );
    let (arena, id) = measure(&tree, root);
    let f = arena.get(id);
    assert_eq!(f.size.width, px(130));
    assert_eq!(f.children.get(2).unwrap().offset, point(60, 10));
}

#[test]
fn dense_placement_fills_earlier_holes_and_column_flow_transposes() {
    for (axis, packing, expected) in [
        (
            GridFlowAxis::Row,
            GridPacking::Sparse,
            [(0, 0), (0, 10), (20, 10)],
        ),
        (
            GridFlowAxis::Row,
            GridPacking::Dense,
            [(0, 0), (0, 10), (20, 0)],
        ),
        (
            GridFlowAxis::Column,
            GridPacking::Dense,
            [(0, 0), (10, 0), (0, 20)],
        ),
    ] {
        let mut style = source(vec![length(10.); 3], vec![length(10.); 3]);
        style.grid_container.auto_flow = GridAutoFlow { axis, packing };
        let (mut tree, root, children) = fixture(style, 3);
        let span = [place(None, 2), place(None, 1)];
        for &node in &children[..2] {
            item_style(
                &mut tree,
                node,
                GridItemStyle {
                    placement: if axis == GridFlowAxis::Row {
                        span
                    } else {
                        [span[1], span[0]]
                    },
                    ..Default::default()
                },
            );
        }
        let (arena, id) = measure(&tree, root);
        let f = arena.get(id);
        assert_eq!(
            f.children.iter().map(|c| c.offset).collect::<Vec<_>>(),
            expected.map(|(x, y)| point(x, y))
        );
    }
}

#[test]
fn definite_axes_take_their_placement_phases() {
    let (mut tree, root, children) = fixture(source(vec![length(10.); 3], vec![length(10.); 3]), 4);
    for (node, placement) in [
        (children[1], [place(Some(0), 2), place(Some(0), 1)]),
        (children[2], [place(None, 1), place(Some(0), 1)]),
        (children[3], [place(Some(2), 1), place(None, 1)]),
    ] {
        item_style(
            &mut tree,
            node,
            GridItemStyle {
                placement,
                ..Default::default()
            },
        );
    }
    let (arena, id) = measure(&tree, root);
    let f = arena.get(id);
    assert_eq!(
        f.children
            .iter()
            .map(|child| child.offset)
            .collect::<Vec<_>>(),
        [point(0, 10), point(0, 0), point(20, 0), point(20, 10)]
    );
}

#[test]
fn area_bases_item_alignment_and_replaced_items() {
    let (mut tree, root, children) = fixture(
        BoxStyle {
            size: [LengthValue::Px(100.), LengthValue::Px(70.)],
            justify_content: JustifyContent::SpaceBetween,
            align_content: AlignContent::Center,
            align_items: AlignItems::End,
            grid_container: GridContainerStyle {
                justify_items: GridAlignment::Standard(AlignSelf::Center),
                ..Default::default()
            },
            ..source(vec![length(30.); 2], vec![length(30.)])
        },
        2,
    );
    tree.set_style(
        children[0],
        BoxStyle {
            size: [LengthValue::Percent(0.5), LengthValue::Percent(0.5)],
            align_self: AlignSelf::Center,
            ..Default::default()
        },
    );
    tree.set_text(children[1], "x".into());
    let mut replaced = tree.style(children[1]).clone();
    replaced.leaf_sizing = LeafSizing::Replaced {
        ratio_from_host: false,
    };
    tree.set_style(children[1], replaced);
    item_style(
        &mut tree,
        children[1],
        GridItemStyle {
            justify_self: GridAlignment::Standard(AlignSelf::End),
            ..Default::default()
        },
    );
    let (arena, id) = measure(&tree, root);
    let f = arena.get(id);
    let a = f.children.get(0).unwrap();
    let b = f.children.get(1).unwrap();
    assert_eq!(
        a.offset,
        LayoutPoint {
            x: LayoutUnit::from_raw(480),
            y: LayoutUnit::from_raw(1760)
        }
    );
    assert_eq!(
        arena.get(a.fragment).size,
        LayoutSize {
            width: px(15),
            height: px(15)
        }
    );
    assert_eq!(b.offset, point(90, 40));
    assert_eq!(
        arena.get(b.fragment).size,
        LayoutSize {
            width: px(10),
            height: px(10)
        }
    );
    assert_eq!(f.baselines.first, Some(LayoutUnit::from_raw(2208)));
    assert_eq!(f.baselines.last, Some(px(47)));
}

fn workload(dense: bool, columns: usize, children: usize, budget: u32) -> (Vec<u8>, u64, u32) {
    let (mut tree, root, keys) = fixture(
        BoxStyle {
            size: [LengthValue::Px((columns * 12) as f32), LengthValue::Auto],
            grid_container: GridContainerStyle {
                auto_flow: GridAutoFlow {
                    axis: GridFlowAxis::Row,
                    packing: if dense {
                        GridPacking::Dense
                    } else {
                        GridPacking::Sparse
                    },
                },
                ..Default::default()
            },
            ..source(vec![GridTrackSize::Fr(1.); columns], vec![])
        },
        children,
    );
    for &key in &keys {
        tree.set_text(key, "x".into());
    }
    if dense {
        // Anchor a two-cell item after an implicit row gap.
        item_style(
            &mut tree,
            keys[0],
            GridItemStyle {
                placement: [place(Some(1), 2), place(Some(2_100), 1)],
                ..Default::default()
            },
        );
    }
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, spent, max) = run(&mut job, root, budget);
    assert_eq!(job.arena().get(id).children.len(), children);
    (
        canonicalize_fragment_tree(job.arena(), id).to_bytes(),
        spent,
        max,
    )
}

#[test]
fn checkpointed_100_by_20_grid_matches_unlimited() {
    let (expected, _, _) = workload(false, 100, 2000, u32::MAX);
    let (actual, cost, max) = workload(false, 100, 2000, 16);
    assert_eq!(actual, expected);
    assert_eq!(max, 16);
    assert!((20_000..150_000).contains(&cost), "unexpected work {cost}");
}

#[test]
#[ignore = "hourly: compares dense placement on 2,000 items"]
fn checkpointed_dense_grid_matches_unlimited_and_charges_probes() {
    const ITEMS: usize = 2000;
    let (expected, _, _) = workload(true, 3, ITEMS, u32::MAX);
    let (actual, cost, max) = workload(true, 3, ITEMS, 16);
    let (_, sparse_cost, _) = workload(false, 3, ITEMS, 16);
    assert_eq!(actual, expected);
    assert_eq!(max, 16);
    // `dense` also anchors `keys[0]` at row 2,100 (1,433 extra empty tracks over `sparse`),
    // so linear dense placement stays well below the quadratic `N*(N-1)/2/64` probe bound.
    assert!(
        cost < sparse_cost + 10_000,
        "dense cursor should keep homogeneous auto-placement linear: {cost} vs {sparse_cost}"
    );
}

#[test]
fn changing_one_cells_text_reuses_the_other_cell_fragments() {
    let (mut tree, root, keys) = fixture(source(vec![length(40.); 4], vec![length(20.)]), 4);
    for &key in &keys {
        tree.set_text(key, "a".into());
    }
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (before, _, _) = run(&mut job, root, 16);
    let before: Vec<_> = job
        .arena()
        .get(before)
        .children
        .iter()
        .map(|child| child.fragment)
        .collect();
    let edited = keys[1];
    assert_eq!(
        job.write(move |tree| tree.set_text(edited, "changed".into())),
        WriteDisposition::Applied
    );
    let (after, _, _) = run(&mut job, root, 16);
    for (i, child) in job.arena().get(after).children.iter().enumerate() {
        assert_eq!(child.fragment == before[i], i != 1);
    }
}

#[test]
fn cyclic_percentage_tracks_resolve_after_intrinsic_container_sizing() {
    let (tree, root, _) = fixture(
        source(
            vec![
                length(40.),
                GridTrackSize::Length(LengthValue::Percent(0.5)),
            ],
            vec![length(10.)],
        ),
        2,
    );
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 16);
    let f = job.arena().get(id);
    assert_eq!(f.size.width, px(40));
    assert_eq!(f.overflow.width, px(60));
    assert_eq!(geometry(&job, id)[1].1.width, px(20));
}

#[test]
fn baseline_alignment_preserves_ascent_and_descent_in_auto_rows() {
    let (mut tree, root, children) = fixture(
        BoxStyle {
            align_items: AlignItems::Baseline,
            ..source(vec![length(20.); 2], vec![GridTrackSize::Auto])
        },
        2,
    );
    let mut margin = [LengthValue::Px(0.); 4];
    margin[0] = LengthValue::Px(4.);
    tree.set_style(
        children[0],
        BoxStyle {
            margin,
            ..Default::default()
        },
    );
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 16);
    let f = job.arena().get(id);
    assert_eq!(f.size.height, px(14));
    assert_eq!(f.baselines.first, Some(px(11)));
    assert_eq!(geometry(&job, id)[1].0, point(20, 4));
}

#[test]
fn intrinsic_track_keywords_use_distinct_child_contributions() {
    let (mut tree, root, children) = fixture(
        source(
            vec![GridTrackSize::MinContent, GridTrackSize::MaxContent],
            vec![length(10.)],
        ),
        2,
    );
    for child in children {
        tree.set_text(child, "four six".into());
    }
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 16);
    let layout = geometry(&job, id);
    assert_eq!(layout[0].1.width, px(40));
    assert_eq!(layout[1].0, point(40, 0));
    assert_eq!(layout[1].1.width, px(80));
}

#[test]
fn replaced_items_keep_their_ratio_under_explicit_stretch() {
    let (mut tree, root, children) = fixture(
        BoxStyle {
            align_items: AlignItems::Stretch,
            grid_container: GridContainerStyle {
                justify_items: GridAlignment::Standard(AlignSelf::Stretch),
                ..Default::default()
            },
            ..source(vec![length(50.)], vec![length(50.)])
        },
        1,
    );
    let child = children[0];
    tree.set_text(child, "xx".into());
    tree.set_style(
        child,
        BoxStyle {
            aspect_ratio: Some(AspectRatio::new(2., 1.)),
            leaf_sizing: LeafSizing::Replaced {
                ratio_from_host: false,
            },
            ..Default::default()
        },
    );
    let (arena, id) = measure(&tree, root);
    let f = arena.get(id);
    let child = arena.get(f.children.get(0).unwrap().fragment);
    assert_eq!(
        child.size,
        LayoutSize {
            width: px(20),
            height: px(10)
        }
    );
}

#[test]
fn enormous_implicit_grid_refuses_before_reserving_tracks() {
    let expected = LayoutRefusal::GridTrackLimit {
        maximum: MAX_GRID_TRACKS,
    };
    for bad in [
        place(Some(i32::MAX), 1),
        place(Some(i32::MIN), 1),
        place(None, u32::MAX),
        place(Some(MAX_GRID_TRACKS as i32), 1),
    ] {
        let (mut tree, root, children) = fixture(source(vec![], vec![]), 1);
        item_style(
            &mut tree,
            children[0],
            GridItemStyle {
                placement: [bad, place(Some(0), 1)],
                ..Default::default()
            },
        );
        assert_grid_refusal(tree, root, expected);
    }
    let (mut tree, root, children) = fixture(source(vec![length(1.)], vec![]), 2);
    item_style(
        &mut tree,
        children[0],
        GridItemStyle {
            placement: [place(Some(0), 1), place(Some(0), MAX_GRID_TRACKS as u32)],
            ..Default::default()
        },
    );
    assert_grid_refusal(tree, root, expected);

    let (tree, root, _) = fixture(source(vec![length(1.); MAX_GRID_TRACKS + 1], vec![]), 0);
    assert_grid_refusal(tree, root, expected);
}

#[test]
fn non_finite_fractional_tracks_refuse_before_layout() {
    for (factor, diagnostic) in [
        (f32::NAN, UnitDiagnostic::NanInput),
        (f32::INFINITY, UnitDiagnostic::Saturated),
        (f32::NEG_INFINITY, UnitDiagnostic::Saturated),
    ] {
        let expected = LayoutRefusal::InvalidLength(diagnostic);
        let (tree, root, _) = fixture(source(vec![GridTrackSize::Fr(factor)], vec![]), 1);
        assert_grid_refusal(tree, root, expected);

        let mut style = source(vec![], vec![]);
        style.grid_container.auto_tracks[0] = vec![GridTrackSize::Fr(factor)];
        let (tree, root, _) = fixture(style, 1);
        assert_grid_refusal(tree, root, expected);
    }
}

#[test]
fn invalid_track_refuses_at_resolution() {
    let columns = vec![GridTrackSize::Length(LengthValue::Percent(f32::NAN))];
    let (tree, root, _) = fixture(source(columns, vec![]), 0);
    assert_grid_refusal(
        tree,
        root,
        LayoutRefusal::InvalidLength(UnitDiagnostic::NanInput),
    );
}

fn assert_grid_refusal(tree: SimpleTree, root: NodeKey, expected: LayoutRefusal) {
    let arena = FragmentArena::default();
    let space = ConstraintSpace::default();
    let key = arena.intern_space(&space, tree.deps(root));
    let mut frame = GridFrame::new(&QuestionKind::Layout(space));
    let mut context = StepContext {
        prior: None,
        tree: &tree,
        arena: &arena,
        node: root,
        key: Some((key, tree.epoch(root))),
        child: None,
        child_proof: None,
        provisional: None,
        shaping: &[],
        inline_cache: None,
    };
    for _ in 0..160 {
        match frame.step(&mut context, &mut Budget::new(1)) {
            FrameStep::Continue => {}
            FrameStep::Refuse(error) => {
                assert_eq!(error, expected);
                arena.release_space(key);
                return;
            }
            _ => panic!("extent must be refused before child layout"),
        }
    }
    panic!("missing grid extent refusal");
}

#[test]
fn content_growth_does_not_publish_a_definite_ratio_height() {
    let mut grid = source(vec![], vec![length(80.)]);
    grid.size[0] = LengthValue::Px(100.);
    grid.aspect_ratio = Some(AspectRatio::new(2., 1.));
    let (tree, root, _) = fixture(grid, 0);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 1);
    let fragment = job.arena().get(id);
    assert_eq!(fragment.size.height, px(80));
    assert_eq!(fragment.proof, HeightProof::Measured);
}

#[test]
fn completing_inline_tracks_does_not_restore_an_ignored_height() {
    let mut grid = source(vec![], vec![]);
    grid.aspect_ratio = Some(AspectRatio::new(2., 1.));
    let (tree, root, _) = fixture(grid, 0);
    let arena = FragmentArena::default();
    let kind = QuestionKind::Measure(ConstraintSpace {
        fixed: [Some((px(100), Definite(true))), None],
        ignore_own_size: [false, true],
        ..Default::default()
    });
    let FrameAnswer::Layout(id) = run_frame(&tree, root, kind, &arena) else {
        panic!("measurement must return a fragment");
    };
    assert_eq!(arena.get(id).size.height, px(0));
}

#[test]
fn an_absolute_grid_margin_absorbs_free_space_before_alignment() {
    let mut root_style = source(vec![], vec![]);
    root_style.size = [LengthValue::Px(100.); 2];
    root_style.position = Position::Relative;
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, root_style);
    let style = BoxStyle {
        position: Position::Absolute,
        inset: [LengthValue::Px(0.); 4],
        size: [LengthValue::Px(20.); 2],
        margin: [
            LengthValue::Px(0.),
            LengthValue::Auto,
            LengthValue::Auto,
            LengthValue::Px(0.),
        ],
        grid_item: GridItemStyle {
            justify_self: GridAlignment::Standard(AlignSelf::Center),
            align_self: GridAlignment::Standard(AlignSelf::Center),
            ..Default::default()
        },
        ..Default::default()
    };
    tree.insert(Some(root), style);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 1);
    assert_eq!(geometry(&job, id)[0].0, point(0, 0));
}

#[test]
fn a_vertical_grid_is_refused_at_dispatch() {
    for mode in [WritingMode::SidewaysRl, WritingMode::SidewaysLr] {
        let mut grid = source(vec![], vec![]);
        grid.writing.mode = mode;
        let (tree, root, _) = fixture(grid, 0);
        let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
        assert_eq!(
            job.start(root, ConstraintSpace::default(), Solver::Grid),
            Err(LayoutRefusal::UnsupportedWritingMode)
        );
    }
}

#[test]
fn an_auto_grid_inline_size_takes_the_transferred_block_minimum() {
    let mut grid = source(vec![], vec![]);
    grid.min_size[1] = LengthValue::Px(80.);
    grid.aspect_ratio = Some(AspectRatio::new(2., 1.));
    let (tree, root, _) = fixture(grid, 0);
    let arena = FragmentArena::default();
    let kind = QuestionKind::Layout(ConstraintSpace {
        available: [Available::Definite(px(100)), Available::MaxContent],
        ..Default::default()
    });
    let FrameAnswer::Layout(id) = run_frame(&tree, root, kind, &arena) else {
        panic!("layout must return a fragment");
    };
    assert_eq!(
        arena.get(id).size,
        LayoutSize {
            width: px(160),
            height: px(80)
        }
    );
}

#[test]
fn an_interior_auto_fit_hole_retains_one_gutter() {
    let mut grid = source(vec![], vec![length(10.)]);
    grid.size[0] = LengthValue::Px(220.);
    grid.gap[0] = LengthValue::Px(20.);
    grid.justify_content = JustifyContent::Start;
    grid.grid_container.auto_repeat[0] = Some(GridAutoRepeat {
        at: 0,
        tracks: vec![length(40.)],
        fit: true,
    });
    let (mut tree, root, items) = fixture(grid, 2);
    for (node, start) in items.into_iter().zip([0, 2]) {
        item_style(
            &mut tree,
            node,
            GridItemStyle {
                placement: [place(Some(start), 1), [GridLine::Auto; 2]],
                ..Default::default()
            },
        );
    }
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 1);
    assert_eq!(geometry(&job, id)[1].0.x, px(60));
}

#[test]
fn percentage_auto_repeat_counts_against_a_definite_maximum() {
    let mut grid = source(vec![], vec![length(10.); 2]);
    grid.display = Display::InlineGrid;
    grid.max_size[0] = LengthValue::Px(5000.);
    grid.grid_container.auto_repeat[0] = Some(GridAutoRepeat {
        at: 0,
        tracks: vec![GridTrackSize::Length(LengthValue::Percent(0.5))],
        fit: false,
    });
    let (tree, root, _) = fixture(grid, 3);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 1);
    let children = geometry(&job, id);
    assert_eq!(
        [children[0].0.y, children[1].0.y, children[2].0.y],
        [px(0), px(0), px(10)]
    );
}

#[test]
fn an_empty_auto_fit_track_is_validated_before_collapse() {
    let (tree, root, _) = fixture(source(vec![], vec![]), 0);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (accepted, _, _) = run(&mut job, root, 1);
    assert_eq!(
        job.write(move |tree| {
            let mut style = tree.style(root).clone();
            style.grid_container.auto_repeat[0] = Some(GridAutoRepeat {
                at: 0,
                tracks: vec![GridTrackSize::MinMax(Box::new((
                    length(10.),
                    GridTrackSize::Fr(f32::NAN),
                )))],
                fit: true,
            });
            tree.set_style(root, style);
        }),
        WriteDisposition::Applied
    );
    job.start(root, ConstraintSpace::default(), Solver::Grid)
        .unwrap();
    loop {
        match job.step(&mut Budget::new(1)) {
            Poll::Yielded => {}
            Poll::Refused(LayoutRefusal::InvalidLength(UnitDiagnostic::NanInput)) => break,
            other => panic!("invalid track reached publication: {other:?}"),
        }
    }
    assert_eq!(job.accepted_root(), Some(accepted));
}

#[test]
fn absolute_grid_lines_define_the_inset_and_percentage_basis() {
    let mut root_style = source(vec![length(50.); 2], vec![length(40.); 2]);
    root_style.size = [LengthValue::Px(110.), LengthValue::Px(80.)];
    root_style.gap[0] = LengthValue::Px(10.);
    root_style.position = Position::Relative;
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, root_style);
    for (start, end) in [
        (GridLine::Line(2), GridLine::Line(3)),
        (GridLine::Line(-2), GridLine::Span(1)),
        (GridLine::Line(2), GridLine::Line(300)),
    ] {
        let style = BoxStyle {
            position: Position::Absolute,
            inset: [
                LengthValue::Px(0.),
                LengthValue::Auto,
                LengthValue::Auto,
                LengthValue::Px(0.),
            ],
            size: [LengthValue::Percent(0.5), LengthValue::Percent(0.5)],
            grid_item: GridItemStyle {
                placement: [[start, end], [GridLine::Line(2), GridLine::Line(3)]],
                ..Default::default()
            },
            ..Default::default()
        };
        tree.insert(Some(root), style);
    }
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 1);
    assert_eq!(
        geometry(&job, id),
        vec![
            (
                point(60, 40),
                LayoutSize {
                    width: px(25),
                    height: px(20)
                }
            );
            3
        ]
    );
}

#[test]
fn grid_alignment_quantizes_the_shared_gap_before_repeating_it() {
    let cases: &[(AlignContent, &[i32])] = &[
        (AlignContent::SpaceAround, &[5, 15, 25, 35, 45, 55]),
        (AlignContent::SpaceBetween, &[0, 12, 24, 36, 48, 60]),
        (AlignContent::SpaceEvenly, &[9, 18, 27, 36, 45, 54]),
    ];
    for &(align_content, expected) in cases {
        let style = BoxStyle {
            align_content,
            size: [LengthValue::Px(20.), LengthValue::Px(1.)],
            ..source(vec![length(20.)], vec![length(0.); expected.len()])
        };
        let (mut tree, root, children) = fixture(style, expected.len());
        for child in children {
            tree.set_style(
                child,
                BoxStyle {
                    size: [LengthValue::Px(4.), LengthValue::Px(0.)],
                    ..Default::default()
                },
            );
        }
        let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
        let (id, _, _) = run(&mut job, root, 1);
        let offsets = geometry(&job, id)
            .iter()
            .map(|(position, _)| position.y.raw())
            .collect::<Vec<_>>();
        assert_eq!(offsets, expected, "{align_content:?}");
    }
}

#[test]
fn grid_center_truncates_an_odd_negative_half_to_the_layout_unit() {
    let style = BoxStyle {
        align_content: AlignContent::Center,
        size: [LengthValue::Px(1.); 2],
        ..source(vec![length(1.)], vec![length(65. / 64.)])
    };
    let (mut tree, root, children) = fixture(style, 1);
    tree.set_style(
        children[0],
        BoxStyle {
            size: [LengthValue::Px(65. / 64.), LengthValue::Px(0.)],
            grid_item: GridItemStyle {
                justify_self: GridAlignment::Standard(AlignSelf::Center),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 1);
    assert_eq!(geometry(&job, id)[0].0, LayoutPoint::default());
}

#[test]
fn a_block_min_content_offer_keeps_flexible_rows_at_their_bases() {
    let row = GridTrackSize::Fr(1.);
    let (mut tree, root, children) = fixture(source(vec![], vec![row.clone(), row]), 2);
    for (node, height) in children.into_iter().zip([10., 30.]) {
        let mut style = tree.style(node).clone();
        style.size[1] = LengthValue::Px(height);
        tree.set_style(node, style);
    }
    assert_eq!(
        tree.deps(root).available_block,
        0,
        "only the grid rule retains this offer"
    );
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    for (offer, expected) in [
        (Available::MaxContent, 60),
        (Available::MinContent, 40),
        (Available::MaxContent, 60),
    ] {
        job.start(
            root,
            ConstraintSpace {
                available: [Available::Definite(px(50)), offer],
                ..Default::default()
            },
            Solver::Grid,
        )
        .unwrap();
        let (id, _, _) = finish(&mut job, 128);
        assert_eq!(job.arena().get(id).size.height, px(expected), "{offer:?}");
    }
}

#[path = "grid_solver/empty_baseline.rs"]
mod empty_baseline;
#[path = "grid_solver/fractional_tracks.rs"]
mod fractional_tracks;
#[path = "grid_solver/incremental_patch.rs"]
mod incremental_patch;
#[path = "grid_solver/repeated_lines.rs"]
mod repeated_lines;
#[path = "grid_solver/table.rs"]
mod table;
