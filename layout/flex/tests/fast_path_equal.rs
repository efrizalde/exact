#![forbid(unsafe_code)]

mod support;
use exact_layout::*;
use exact_layout_flex::{diagnose_fast_path_exit, flex_factory, general_flex_factory};
use support::*;

#[test]
fn childless_flex_charges_each_whitespace_scan_part() {
    for (direction, factory) in [
        (FlexDirection::Row, general_flex_factory as SolverFactory),
        (FlexDirection::Column, flex_factory as SolverFactory),
    ] {
        let solve = |bytes, slice| {
            let mut style = container();
            style.flex_direction = direction;
            let (mut tree, root) = flat(style, &[]);
            tree.set_text(root, " ".repeat(bytes));
            run(tree, root, ConstraintSpace::default(), factory, slice)
        };
        let (empty, baseline) = solve(0, 1);
        for bytes in [131_072, 1_048_576] {
            let start = std::time::Instant::now();
            let (sliced, yields) = solve(bytes, 1);
            assert_eq!(sliced, empty);
            assert_eq!(solve(bytes, u32::MAX).0, empty);
            assert_eq!(
                yields - baseline,
                bytes / 16_384,
                "{direction:?} at {bytes} bytes"
            );
            println!(
                "{direction:?} at {bytes} bytes, {} extra polls, {:?}",
                yields - baseline,
                start.elapsed()
            );
        }
    }
}

struct Random(u64);
impl Random {
    fn pick(&mut self, n: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 32) as u32) % n
    }
    fn length(&mut self, limit: u32) -> LengthValue {
        LengthValue::Px(self.pick(limit * 64) as f32 / 64.)
    }
}
fn tree(seed: u64) -> (SimpleTree, NodeKey, ConstraintSpace) {
    let mut r = Random(seed);
    let mut t = SimpleTree::default();
    let calc = t.calc.insert(CalcExpression {
        px: 3.,
        fraction: 0.125,
        ..Default::default()
    });
    let mut parent = container();
    let a = r.pick(2) as usize;
    parent.flex_direction = [
        FlexDirection::Row,
        FlexDirection::RowReverse,
        FlexDirection::Column,
        FlexDirection::ColumnReverse,
    ][2 * a + r.pick(2) as usize];
    parent.size = [r.length(175), r.length(120)];
    let admitted_group = !seed.is_multiple_of(3);
    // Keep overflowing, indefinite and comfortably sized mains in the same corpus.
    if admitted_group && seed % 4 != 1 {
        parent.size[a] = LengthValue::Px(360.);
    }
    if r.pick(3) == 0 {
        parent.size[1 - a] = LengthValue::Auto;
    }
    parent.box_sizing = if r.pick(2) == 0 {
        BoxSizing::BorderBox
    } else {
        BoxSizing::ContentBox
    };
    parent.gap = [r.length(5), r.length(7)];
    parent.padding = [r.length(3); 4];
    parent.justify_content = [
        JustifyContent::FlexEnd,
        JustifyContent::SpaceBetween,
        JustifyContent::Center,
    ][r.pick(3) as usize];
    if !admitted_group && r.pick(2) == 0 {
        parent.flex_wrap = FlexWrap::WrapReverse;
    }
    parent.align_items = if r.pick(2) == 0 {
        AlignItems::FlexStart
    } else {
        AlignItems::Center
    };
    let cross = parent.size[1 - a];
    let root = t.insert(None, parent);
    let mut space = ConstraintSpace::default();
    if r.pick(2) == 0 {
        space.fixed[1 - a] = Some((px(40.), Definite(true)));
    }
    if r.pick(3) == 0 {
        space.available[a] = Available::Definite(px(120.));
    }
    for _ in 0..1 + r.pick(7) {
        let mut child = item(0.);
        child.flex_basis = match r.pick(6) {
            0 => LengthValue::Auto,
            1 => LengthValue::Percent(0.125),
            2 => LengthValue::Calc(calc),
            _ => r.length(60),
        };
        child.flex_grow = [0., 1., 1.3, 2.5][r.pick(4) as usize];
        child.flex_shrink = [0., 0.3, 1., 2.][r.pick(4) as usize];
        child.size = [LengthValue::Auto; 2];
        if r.pick(2) == 0 {
            child.size[1 - a] = r.length(28);
        }
        child.padding = [r.length(4); 4];
        child.box_sizing = if r.pick(2) == 0 {
            BoxSizing::BorderBox
        } else {
            BoxSizing::ContentBox
        };
        child.margin = [r.length(3); 4];
        if !admitted_group {
            match r.pick(7) {
                0 => child.min_size[a] = r.length(20),
                1 => child.max_size[a] = r.length(35),
                2 => child.align_self = AlignSelf::Baseline,
                3 => child.order = r.pick(5) as i32 - 2,
                4 => child.margin[1] = LengthValue::Auto,
                5 => child.aspect_ratio = Some(AspectRatio::new(1.25, 1.)),
                _ => child.min_size[a] = LengthValue::Auto,
            }
        } else if cross != LengthValue::Auto && r.pick(2) == 0 {
            child.align_self = AlignSelf::Stretch;
        }
        let child = t.insert(Some(root), child);
        if r.pick(2) == 0 {
            let mut inner = item(8.);
            inner.size[1] = r.length(12);
            t.insert(Some(child), inner);
        }
    }
    (t, root, space)
}

#[test]
#[ignore = "hourly: compares 600 generated flex trees"]
fn fast_path_equal_600_trees() {
    #[cfg(debug_assertions)]
    let (mut actual_paths, mut forced_paths) = ([0; 2], [0; 2]);
    for seed in 0..600 {
        let run_factory = |factory, slice| {
            let (t, root, space) = tree(seed);
            #[cfg(debug_assertions)]
            {
                let mut counts = FlexPathCounts {
                    node: root,
                    stack: 0,
                    general: 0,
                };
                let canonical = run_with(t, root, space, factory, |job| {
                    let mut budget = Budget::new(slice);
                    budget.flex_paths = Some(counts);
                    let result = job.step(&mut budget);
                    counts = budget.flex_paths.unwrap();
                    result
                })
                .0;
                assert!(
                    counts.stack + counts.general > 0,
                    "seed {seed} did not select a root path"
                );
                (canonical, usize::from(counts.general > 0))
            }
            #[cfg(not(debug_assertions))]
            run(t, root, space, factory, slice)
        };
        let (actual, path) = run_factory(flex_factory as SolverFactory, 1);
        let (general, forced) = run_factory(general_flex_factory as SolverFactory, u32::MAX);
        assert!(equal(&actual, &general), "1186/fast-path-equal seed {seed}");
        #[cfg(debug_assertions)]
        {
            actual_paths[path] += 1;
            forced_paths[forced] += 1;
        }
        #[cfg(not(debug_assertions))]
        let _ = (path, forced);
    }
    #[cfg(debug_assertions)]
    {
        let meets_floor = |[stack, general]: [usize; 2]| stack >= 300 && general >= 100;
        println!("stack/general trees: {actual_paths:?}; forced general: {forced_paths:?}");
        assert!(meets_floor(actual_paths), "{actual_paths:?}");
        assert_eq!(forced_paths, [0, 600]);
        assert!(!meets_floor(forced_paths));
    }
}

// During item enumeration this boundary double removes one declaration from
// the admission read. Base sizing and both layout passes see the original tree.
struct AdmissionView<'a> {
    tree: &'a dyn LayoutTree,
    scanning: std::cell::Cell<bool>,
    key: NodeKey,
    replacement: BoxStyle,
}
impl LayoutTree for AdmissionView<'_> {
    fn retire_slot(&mut self) -> bool {
        false
    }
    fn check_subtree(&self, _: NodeKey) -> Result<(), LayoutRefusal> {
        unreachable!("only a solver frame receives this view")
    }
    fn has_leaf_storage(&self) -> bool {
        unreachable!("only a solver frame receives this view")
    }
    fn leaf_source(&self, _: NodeKey) -> Option<Option<&std::rc::Rc<dyn MeasureLeaf>>> {
        unreachable!("only a solver frame receives this view")
    }
    fn mutations(&mut self) -> Option<&mut dyn TreeMutations> {
        None
    }
    fn has_unread_keywords(&self, root: NodeKey) -> bool {
        self.tree.has_unread_keywords(root)
    }
    fn contains(&self, n: NodeKey) -> bool {
        self.tree.contains(n)
    }
    fn has_measured_leaf(&self, n: NodeKey) -> bool {
        self.tree.has_measured_leaf(n)
    }
    fn children(&self, n: NodeKey) -> &[NodeKey] {
        self.scanning.set(true);
        self.tree.children(n)
    }
    fn style(&self, n: NodeKey) -> &BoxStyle {
        if n == self.key && self.scanning.get() {
            &self.replacement
        } else {
            self.tree.style(n)
        }
    }
    fn parent(&self, n: NodeKey) -> Option<NodeKey> {
        self.tree.parent(n)
    }
    fn text_style(&self, n: NodeKey) -> &TextStyle {
        self.tree.text_style(n)
    }
    fn paragraph_limit(&self, n: NodeKey) -> Option<std::num::NonZeroU32> {
        self.tree.paragraph_limit(n)
    }
    fn text(&self, n: NodeKey) -> &str {
        self.tree.text(n)
    }
    fn text_source(&self, n: NodeKey) -> (&str, Option<TextVersion>, &TextSourceId) {
        self.tree.text_source(n)
    }
    fn epoch(&self, n: NodeKey) -> Epoch {
        self.tree.epoch(n)
    }
    fn deps(&self, n: NodeKey) -> &SubtreeDeps {
        self.tree.deps(n)
    }
    fn hints(&self, n: NodeKey) -> SubtreeHints {
        self.tree.hints(n)
    }
    fn calc_table(&self) -> &CalcTable {
        self.tree.calc_table()
    }
}

struct DropExclusion(Box<dyn SolverFrame>);
impl SolverFrame for DropExclusion {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        let Some(&key) = ctx.tree.children(ctx.node).first() else {
            return self.0.step(ctx, budget);
        };
        let mut replacement = ctx.tree.style(key).clone();
        if replacement.max_size[0] != LengthValue::Auto {
            replacement.max_size[0] = LengthValue::Auto;
        } else {
            replacement.align_self = AlignSelf::FlexStart;
        }
        let view = AdmissionView {
            tree: ctx.tree,
            key,
            replacement,
            scanning: false.into(),
        };
        self.0.step(
            &mut StepContext {
                prior: None,
                tree: &view,
                ..*ctx
            },
            budget,
        )
    }
}
fn dropped_fast(node: NodeKey, q: &QuestionKind) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(DropExclusion(flex_factory(node, q)?)))
}
fn dropped_general(node: NodeKey, q: &QuestionKind) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(DropExclusion(general_flex_factory(node, q)?)))
}
fn equal(candidate: &CanonicalTree, reference: &CanonicalTree) -> bool {
    candidate == reference
}
#[test]
fn indefinite_cross_stretch_needs_the_line_before_placement() {
    use LengthValue::{Auto, Keyword, Px};
    let stretch = Keyword(SizeKeyword::Stretch);
    for (size, min, max, property, expected) in [
        (stretch, Auto, Auto, "height", 30.),
        (Px(10.), stretch, Auto, "min-height", 30.),
        (Px(50.), Auto, stretch, "max-height", 50.),
    ] {
        let child = BoxStyle {
            size: [Auto, size],
            min_size: [Px(0.), min],
            max_size: [Auto, max],
            align_self: AlignSelf::FlexStart,
            ..item(20.)
        };
        let tall = BoxStyle {
            size: [LengthValue::Auto, LengthValue::Px(30.)],
            ..item(20.)
        };
        let items = [child, tall];
        let build = || flat(container(), &items);
        let (tree, root) = build();
        let space = ConstraintSpace::default();
        let exit = diagnose_fast_path_exit(&tree, root, &space).unwrap();
        assert_eq!(
            exit.map(|e| (e.node.index, e.property)),
            Some((1, property))
        );
        let reference = run(tree, root, space, general_flex_factory, 1).0;
        let first = reference.fragments[reference.root.0 as usize]
            .children
            .iter()
            .next()
            .unwrap()
            .fragment;
        assert_eq!(
            reference.fragments[first.0 as usize].size.height,
            px(expected)
        );
        for budget in [1, u32::MAX] {
            let (tree, root) = build();
            assert_eq!(run(tree, root, space, flex_factory, budget).0, reference);
        }
    }
}

#[test]
fn a_stretched_item_with_an_intrinsic_maximum_needs_general_distribution() {
    use LengthValue::{Auto, Keyword, Px};
    for (direction, axis, property) in [
        (FlexDirection::Row, 0, "max-width"),
        (FlexDirection::Column, 1, "max-height"),
    ] {
        let build = || {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    size: [Px(120.); 2],
                    flex_direction: direction,
                    ..container()
                },
            );
            let mut child = BoxStyle {
                flex_basis: Auto,
                size: [Px(70.); 2],
                ..item(0.)
            };
            child.size[axis] = Keyword(SizeKeyword::Stretch);
            child.max_size[axis] = Keyword(SizeKeyword::MaxContent);
            let key = tree.insert(Some(root), child);
            tree.insert(
                Some(key),
                BoxStyle {
                    size: [Px(40.); 2],
                    ..item(40.)
                },
            );
            (tree, root)
        };
        let space = ConstraintSpace::default();
        let (tree, root) = build();
        let exit = diagnose_fast_path_exit(&tree, root, &space).unwrap();
        let reference = run(tree, root, space, general_flex_factory, 1).0;
        let first = reference.fragments[reference.root.0 as usize]
            .children
            .iter()
            .next()
            .unwrap()
            .fragment;
        let size = reference.fragments[first.0 as usize].size;
        assert_eq!([size.width, size.height][axis], px(40.));
        for budget in [1, u32::MAX] {
            let (tree, root) = build();
            assert_eq!(run(tree, root, space, flex_factory, budget).0, reference);
        }
        assert_eq!(
            exit.map(|e| (e.node.index, e.property)),
            Some((1, property))
        );
    }
}

#[test]
fn a_ratio_limits_the_hypothetical_main_size_at_both_budgets() {
    use LengthValue::{Auto, Keyword, Px};
    let stretch = Keyword(SizeKeyword::Stretch);
    for (size, width) in [([stretch, Px(40.)], 80.), ([Auto, stretch], 180.)] {
        let solve = |factory, budget| {
            let parent = BoxStyle {
                size: [Px(180.), Px(120.)],
                ..container()
            };
            let child = BoxStyle {
                aspect_ratio: Some(AspectRatio::new(2., 1.)),
                size,
                flex_basis: Auto,
                max_size: [Keyword(SizeKeyword::MaxContent), Auto],
                ..item(0.)
            };
            let (tree, root) = flat(parent, &[child]);
            run(tree, root, ConstraintSpace::default(), factory, budget).0
        };
        let tree = solve(general_flex_factory, 1);
        let child = tree.fragments[tree.root.0 as usize]
            .children
            .iter()
            .next()
            .unwrap()
            .fragment;
        assert_eq!(tree.fragments[child.0 as usize].size.width, px(width));
        for budget in [1, u32::MAX] {
            assert_eq!(solve(flex_factory, budget), tree);
        }
    }
}

#[test]
fn a_ratio_limits_the_stretched_cross_size_at_both_budgets() {
    use LengthValue::{Auto, Keyword, Px};
    for (grow, height) in [(0., 100.), (1., 200.)] {
        let solve = |factory, budget| {
            let parent = BoxStyle {
                size: [Px(400.), Px(300.)],
                ..container()
            };
            let child = BoxStyle {
                size: [Px(200.), Auto],
                flex_grow: grow,
                aspect_ratio: Some(AspectRatio::new(2., 1.)),
                max_size: [Auto, Keyword(SizeKeyword::MaxContent)],
                ..container()
            };
            let (tree, root) = flat(parent, &[child]);
            run(tree, root, ConstraintSpace::default(), factory, budget).0
        };
        let reference = solve(general_flex_factory, 1);
        let child = reference.fragments[reference.root.0 as usize]
            .children
            .get(0)
            .unwrap()
            .fragment;
        assert_eq!(
            reference.fragments[child.0 as usize].size.height,
            px(height)
        );
        for budget in [1, u32::MAX] {
            assert_eq!(solve(flex_factory, budget), reference, "{grow} {budget}");
        }
    }
}

#[test]
fn equality_refuses_dropped_maximum_and_indefinite_stretch() {
    let grow = BoxStyle {
        flex_grow: 1.,
        ..item(20.)
    };
    let max = BoxStyle {
        max_size: [LengthValue::Px(30.), LengthValue::Auto],
        ..grow.clone()
    };
    let stretch = BoxStyle {
        align_self: AlignSelf::Stretch,
        size: [LengthValue::Auto; 2],
        ..item(20.)
    };
    let tall = BoxStyle {
        size: [LengthValue::Auto, LengthValue::Px(30.)],
        ..item(20.)
    };
    for (items, reason) in [([max, grow], "max-width"), ([stretch, tall], "align-self")] {
        let build = || flat(container(), &items);
        let (tree, root) = build();
        assert_eq!(
            diagnose_fast_path_exit(&tree, root, &ConstraintSpace::default())
                .unwrap()
                .unwrap()
                .property,
            reason
        );
        let reference = run(
            tree,
            root,
            ConstraintSpace::default(),
            general_flex_factory,
            1,
        )
        .0;
        for (factory, expected) in [
            (flex_factory as SolverFactory, true),
            (dropped_general, true),
            (dropped_fast, false),
        ] {
            let (tree, root) = build();
            let candidate = run(tree, root, ConstraintSpace::default(), factory, 1).0;
            assert_eq!(equal(&candidate, &reference), expected, "{reason}");
        }
    }
}

#[test]
fn exits_identify_the_owning_css_property() {
    let base = BoxStyle {
        size: [LengthValue::Px(100.), LengthValue::Px(80.)],
        ..container()
    };
    let exit = |parent: BoxStyle, child: BoxStyle| {
        let (t, root) = flat(parent, &[child]);
        diagnose_fast_path_exit(&t, root, &ConstraintSpace::default())
            .unwrap()
            .map(|r| (r.node.index, r.property))
    };
    assert_eq!(exit(base.clone(), item(5.)), None);
    assert_eq!(
        exit(
            BoxStyle {
                flex_wrap: FlexWrap::Wrap,
                ..base.clone()
            },
            item(5.)
        ),
        Some((0, "flex-wrap"))
    );
    assert_eq!(
        exit(
            BoxStyle {
                align_items: AlignItems::Baseline,
                ..base.clone()
            },
            item(5.)
        ),
        Some((0, "align-items"))
    );
    for (child, property) in [
        (
            BoxStyle {
                order: -1,
                ..item(5.)
            },
            "order",
        ),
        (
            BoxStyle {
                aspect_ratio: Some(AspectRatio::new(1., 1.)),
                ..item(5.)
            },
            "aspect-ratio",
        ),
        (
            BoxStyle {
                flex_grow: 0.3,
                ..item(5.)
            },
            "flex-grow",
        ),
        (
            BoxStyle {
                align_self: AlignSelf::Baseline,
                ..item(5.)
            },
            "align-self",
        ),
        (
            BoxStyle {
                min_size: [LengthValue::Auto; 2],
                ..item(5.)
            },
            "min-width",
        ),
        (
            BoxStyle {
                max_size: [LengthValue::Percent(1.); 2],
                ..item(5.)
            },
            "max-width",
        ),
        (
            BoxStyle {
                margin: [LengthValue::Auto; 4],
                ..item(5.)
            },
            "margin-top",
        ),
        (item(200.), "flex-shrink"),
    ] {
        assert_eq!(exit(base.clone(), child), Some((1, property)));
    }
    assert_eq!(
        exit(
            container(),
            BoxStyle {
                size: [LengthValue::Auto, LengthValue::Percent(0.5)],
                ..item(5.)
            }
        ),
        Some((1, "height"))
    );
    assert_eq!(
        exit(
            container(),
            BoxStyle {
                size: [LengthValue::Auto; 2],
                ..item(5.)
            }
        ),
        Some((0, "align-items"))
    );
    let col = BoxStyle {
        flex_direction: FlexDirection::Column,
        ..base
    };
    assert_eq!(
        exit(
            col,
            BoxStyle {
                max_size: [LengthValue::Auto, LengthValue::Px(80.)],
                ..item(5.)
            }
        ),
        Some((1, "max-height"))
    );
}

#[test]
fn infinite_percentage_with_zero_basis_refuses_in_flex_job() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, container());
    let releases = LayoutReleases::default();
    let mut job = releases.job(1, 1, tree, SolverRegistry::new(flex_factory));
    let space = ConstraintSpace {
        percent_basis: [Some(LayoutUnit::ZERO); 2],
        ..Default::default()
    };
    job.start(root, space.clone(), Solver::Block).unwrap();
    let Poll::Done(accepted) = job.step(&mut Budget::new(100)) else {
        panic!("valid layout did not produce an accepted root");
    };
    assert_eq!(
        job.write(move |tree| {
            tree.set_style(
                root,
                BoxStyle {
                    padding: [LengthValue::Percent(f32::INFINITY); 4],
                    ..container()
                },
            )
        }),
        WriteDisposition::Applied
    );
    let refused = match job.start(root, space, Solver::Block) {
        Err(error) => error,
        Ok(()) => match job.step(&mut Budget::new(100)) {
            Poll::Refused(error) => error,
            _ => panic!("layout accepted an invalid percentage"),
        },
    };
    assert_eq!(
        refused,
        LayoutRefusal::InvalidLength(UnitDiagnostic::NanInput)
    );
    assert_eq!(job.accepted_root(), Some(accepted.root));
}

#[test]
fn nan_padding_refuses_in_fast_path_diagnostic() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        BoxStyle {
            padding: [LengthValue::Px(f32::NAN); 4],
            ..container()
        },
    );
    assert_eq!(
        diagnose_fast_path_exit(&tree, root, &ConstraintSpace::default()),
        Err(UnitDiagnostic::NanInput)
    );
}

#[test]
fn column_rechecks_fit_content_width_when_the_leaf_height_stays_fixed() {
    use std::{pin::pin, rc::Rc};

    struct Text {
        min: f32,
        max: f32,
    }
    impl MeasureLeaf for Text {
        fn natural_block_is_final(&self) -> bool {
            true
        }
        fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
            let mut metrics = LeafMetrics::fixed([px(self.max), px(16.)]);
            metrics.contributions[0].min_content = px(self.min);
            metrics.measure(known)
        }
    }

    let mut style = container();
    style.flex_direction = FlexDirection::Column;
    style.align_items = AlignItems::Start;
    let mut label = BoxStyle::default();
    label.padding[3] = LengthValue::Percent(0.25);
    let (tree, root) = flat(style, &[label]);
    let child = tree.children(root)[0];
    let mut registry = SolverRegistry::new(exact_layout_block::block_factory_without_inline);
    registry.flex = flex_factory;
    registry.register_measured_leaves();
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
    let roots = [(root, ConstraintSpace::default(), Solver::Flex)];
    let slices = LayoutCheckpoints::default();
    // The second content width equals the first padded width.
    for (min, max, expected) in [
        (25., 25., 50.),
        (50., 50., 75.),
        (8., 120., 100.),
        (8., 32., 57.),
        (8., 24., 49.),
    ] {
        job.begin_txn();
        job.txn_set_leaf(child, Some(Rc::new(Text { min, max })));
        {
            let mut task = pin!(job.txn_revalidate_roots(&roots, &slices));
            slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
        }
        .unwrap();
        while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
        let leaf = job.arena().get(job.accepted_fragment(child).unwrap());
        assert_eq!(leaf.size.width, px(expected));
    }
}

#[test]
fn tx_cold_inline_wrapped_and_column_flex_patches_match_fresh_and_rollback() {
    use core::pin::pin;
    let make_registry = || {
        let mut r = SolverRegistry::new(exact_layout_block::block_factory_without_inline);
        r.flex = flex_factory;
        r.register_measured_leaves();
        r
    };
    let build_tree = |wrap: FlexWrap, dir: FlexDirection, override_h: Option<f32>| {
        let mut tree = SimpleTree::default();
        let mut root_s = container();
        root_s.flex_direction = dir;
        root_s.flex_wrap = wrap;
        root_s.size = [LengthValue::Px(460.), LengthValue::Auto];
        root_s.gap = [LengthValue::Px(8.), LengthValue::Px(8.)];
        let root = tree.insert(None, root_s);
        let mut cards = Vec::new();
        for i in 0..30 {
            let mut cs = container();
            cs.flex_direction = FlexDirection::Column;
            cs.flex_basis = if wrap == FlexWrap::Wrap {
                LengthValue::Px(140.)
            } else {
                LengthValue::Auto
            };
            let h = if i == 12 {
                override_h.unwrap_or(40. + (i % 3) as f32 * 10.)
            } else {
                40. + (i % 3) as f32 * 10.
            };
            cs.size = [LengthValue::Auto, LengthValue::Px(h)];
            let card = tree.insert(Some(root), cs);
            let mut inner = BoxStyle::default();
            inner.display = Display::Block;
            inner.size = [LengthValue::Px(100.), LengthValue::Px(20.)];
            tree.insert(Some(card), inner);
            cards.push(card);
        }
        (tree, root, cards)
    };
    let strip_epochs = |mut c: CanonicalTree| {
        for f in &mut c.fragments {
            f.key.1 = Epoch(0);
        }
        c
    };
    let solve_fresh = |wrap: FlexWrap, dir: FlexDirection, override_h: Option<f32>, sp| {
        let (tree, root, _) = build_tree(wrap, dir, override_h);
        let mut job = LayoutReleases::default().into_job(1, 1, tree, make_registry());
        let slices = LayoutCheckpoints::default();
        job.begin_txn();
        let roots = [(root, sp, Solver::Flex)];
        {
            let mut task = pin!(job.txn_revalidate_roots(&roots, &slices));
            slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
        }
        .unwrap();
        while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
        strip_epochs(canonicalize_fragment_tree(
            job.arena(),
            job.accepted_fragment(root).unwrap(),
        ))
    };
    for (wrap, dir) in [
        (FlexWrap::Wrap, FlexDirection::Row),
        (FlexWrap::Nowrap, FlexDirection::Column),
    ] {
        let (tree, root, cards) = build_tree(wrap, dir, None);
        let sp = ConstraintSpace {
            available: [Available::Definite(px(460.)), Available::Definite(px(800.))],
            percent_basis: [Some(px(460.)), Some(px(800.))],
            ..Default::default()
        };
        let mut job = LayoutReleases::default().into_job(1, 1, tree, make_registry());
        let slices = LayoutCheckpoints::default();
        let roots = [(root, sp, Solver::Flex)];
        job.begin_txn();
        {
            let mut task = pin!(job.txn_revalidate_roots(&roots, &slices));
            slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
        }
        .unwrap();
        while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
        assert_eq!(
            strip_epochs(canonicalize_fragment_tree(
                job.arena(),
                job.accepted_fragment(root).unwrap()
            )),
            solve_fresh(wrap, dir, None, sp)
        );
        let target = cards[12];
        // Grow edit -> commit -> shrink edit -> commit -> rolled-back edit.
        for (h, commit) in [(110., true), (45., true), (150., false)] {
            let before = strip_epochs(canonicalize_fragment_tree(
                job.arena(),
                job.accepted_fragment(root).unwrap(),
            ));
            let mut st = job.tree().style(target).clone();
            st.size[1] = LengthValue::Px(h);
            job.begin_txn();
            job.txn_set_style(target, st);
            {
                let mut task = pin!(job.txn_revalidate_roots(&roots, &slices));
                slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
            }
            .unwrap();
            if commit {
                while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
                assert_eq!(
                    strip_epochs(canonicalize_fragment_tree(
                        job.arena(),
                        job.accepted_fragment(root).unwrap()
                    )),
                    solve_fresh(wrap, dir, Some(h), sp),
                    "{dir:?} {wrap:?} h={h}"
                );
            } else {
                while job.rollback_txn(&mut Budget::new(u32::MAX)).is_none() {}
                assert_eq!(
                    strip_epochs(canonicalize_fragment_tree(
                        job.arena(),
                        job.accepted_fragment(root).unwrap()
                    )),
                    before,
                    "rollback {dir:?} {wrap:?}"
                );
            }
        }
    }
}

#[test]
fn style_edit_self_only_relative_inset_and_margin_patch_parity() {
    use core::pin::pin;
    let strip_epochs = |mut c: CanonicalTree| {
        for f in &mut c.fragments {
            f.key.1 = Epoch(0);
        }
        c
    };
    let sp = ConstraintSpace {
        available: [Available::Definite(px(460.)), Available::MaxContent],
        percent_basis: [Some(px(460.)), None],
        ..Default::default()
    };
    let build = |pad_x: f32, pad_y: f32, gap: f32, rel_top: f32, margin_b: f32| {
        let mut t = SimpleTree::default();
        let root = t.insert(
            None,
            BoxStyle {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                gap: [LengthValue::Px(0.), LengthValue::Px(8.)],
                ..Default::default()
            },
        );
        let mut cards = Vec::new();
        for i in 0..24 {
            let is_target = i == 6;
            let card = t.insert(
                Some(root),
                BoxStyle {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    box_sizing: BoxSizing::BorderBox,
                    size: [LengthValue::Auto, LengthValue::Px(64.)],
                    padding: if is_target {
                        [
                            LengthValue::Px(pad_y),
                            LengthValue::Px(pad_x),
                            LengthValue::Px(pad_y),
                            LengthValue::Px(pad_x),
                        ]
                    } else {
                        [LengthValue::Px(8.); 4]
                    },
                    gap: [
                        LengthValue::Px(if is_target { gap } else { 6. }),
                        LengthValue::Px(0.),
                    ],
                    margin: [
                        LengthValue::Px(0.),
                        LengthValue::Px(0.),
                        LengthValue::Px(if i == 10 { margin_b } else { 4. }),
                        LengthValue::Px(0.),
                    ],
                    position: if i == 14 {
                        Position::Relative
                    } else {
                        Position::Static
                    },
                    inset: if i == 14 {
                        [
                            LengthValue::Px(rel_top),
                            LengthValue::Auto,
                            LengthValue::Auto,
                            LengthValue::Px(4.),
                        ]
                    } else {
                        [LengthValue::Auto; 4]
                    },
                    ..Default::default()
                },
            );
            for _ in 0..2 {
                t.insert(
                    Some(card),
                    BoxStyle {
                        display: Display::Flex,
                        size: [LengthValue::Px(50.), LengthValue::Px(20.)],
                        ..Default::default()
                    },
                );
            }
            cards.push(card);
        }
        (t, root, cards)
    };
    let make_reg = || {
        let mut reg = SolverRegistry::new(exact_layout_block::block_factory_without_inline);
        reg.flex = flex_factory;
        reg.register_measured_leaves();
        reg
    };
    let solve_fresh = |pad_x: f32, pad_y: f32, gap: f32, rel_top: f32, margin_b: f32| {
        let (t, r, _) = build(pad_x, pad_y, gap, rel_top, margin_b);
        let mut job = LayoutReleases::default().into_job(1, 1, t, make_reg());
        let slices = LayoutCheckpoints::default();
        let roots = [(r, sp, Solver::Flex)];
        job.begin_txn();
        {
            let mut task = pin!(job.txn_revalidate_roots(&roots, &slices));
            slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
        }
        .unwrap();
        while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
        strip_epochs(canonicalize_fragment_tree(
            job.arena(),
            job.accepted_fragment(r).unwrap(),
        ))
    };

    // 1. Verify relative inset in simple_inline matches GeneralFlexFrame bit-for-bit.
    let (t_rel, r_rel, _) = build(8., 8., 6., 9., 4.);
    let general_canon = run(t_rel, r_rel, sp, general_flex_factory, 1).0;
    assert_eq!(solve_fresh(8., 8., 6., 9., 4.), strip_epochs(general_canon));

    // 2. Verify SelfOnly interior horizontal padding + gap edit short-circuits with full_roots == 0,
    //    and vertical margin edit on column flex patches accurately + supports rollback!
    let (tree, root, cards) = build(8., 8., 6., 9., 4.);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, make_reg());
    let slices = LayoutCheckpoints::default();
    let roots = [(root, sp, Solver::Flex)];
    job.begin_txn();
    {
        let mut task = pin!(job.txn_revalidate_roots(&roots, &slices));
        slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
    }
    .unwrap();
    while !job.commit_txn(&mut Budget::new(u32::MAX)) {}

    // Interior border-box horizontal padding + gap edit within 64px fixed height -> SelfOnly short-circuit!
    let mut st6 = job.tree().style(cards[6]).clone();
    st6.padding[1] = LengthValue::Px(14.);
    st6.padding[3] = LengthValue::Px(14.);
    st6.gap[0] = LengthValue::Px(16.);
    job.begin_txn();
    job.txn_set_style(cards[6], st6);
    let res_int = {
        let mut task = pin!(job.txn_revalidate_roots(&roots, &slices));
        slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
    }
    .unwrap();
    assert_eq!(
        res_int.full_roots, 0,
        "SelfOnly padding+gap edit must short-circuit"
    );
    assert_eq!(res_int.short_circuits, 1);
    while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
    let card6_after = job.arena().get(job.accepted_fragment(cards[6]).unwrap());
    assert_eq!(card6_after.padding.left, px(14.));
    assert_eq!(card6_after.children.get(0).unwrap().offset.x, px(14.));
    assert_eq!(card6_after.children.get(1).unwrap().offset.x, px(80.));

    // Growing padding past border-box height (2*40=80 > 64) must propagate and NOT leave stale parent!
    let mut st6_big = job.tree().style(cards[6]).clone();
    st6_big.padding = [LengthValue::Px(40.); 4];
    job.begin_txn();
    job.txn_set_style(cards[6], st6_big);
    {
        let mut task = pin!(job.txn_revalidate_roots(&roots, &slices));
        slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
    }
    .unwrap();
    while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
    assert_eq!(
        strip_epochs(canonicalize_fragment_tree(
            job.arena(),
            job.accepted_fragment(root).unwrap()
        )),
        solve_fresh(40., 40., 16., 9., 4.)
    );

    // Vertical margin edit on column flex item + rollback check!
    let mut st10 = job.tree().style(cards[10]).clone();
    st10.margin[2] = LengthValue::Px(22.);
    job.begin_txn();
    job.txn_set_style(cards[10], st10);
    {
        let mut task = pin!(job.txn_revalidate_roots(&roots, &slices));
        slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
    }
    .unwrap();
    while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
    assert_eq!(
        strip_epochs(canonicalize_fragment_tree(
            job.arena(),
            job.accepted_fragment(root).unwrap()
        )),
        solve_fresh(40., 40., 16., 9., 22.)
    );

    let mut st10_rb = job.tree().style(cards[10]).clone();
    st10_rb.margin[2] = LengthValue::Px(4.);
    job.begin_txn();
    job.txn_set_style(cards[10], st10_rb);
    {
        let mut task = pin!(job.txn_revalidate_roots(&roots, &slices));
        slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
    }
    .unwrap();
    while job.rollback_txn(&mut Budget::new(u32::MAX)).is_none() {}
    assert_eq!(
        strip_epochs(canonicalize_fragment_tree(
            job.arena(),
            job.accepted_fragment(root).unwrap()
        )),
        solve_fresh(40., 40., 16., 9., 22.)
    );
}

#[test]
fn flex_patcher_rejects_container_gap_and_align_items_edits_with_child_edit() {
    use core::pin::pin;

    let strip_epochs = |mut c: CanonicalTree| {
        for f in &mut c.fragments {
            f.key.1 = Epoch(0);
        }
        c
    };
    let make_reg = || {
        let mut reg = SolverRegistry::new(exact_layout_block::block_factory_without_inline);
        reg.flex = flex_factory;
        reg.register_measured_leaves();
        reg
    };
    let build = |row_gap: f32, align: AlignItems, first_h: f32| {
        let mut tree = SimpleTree::default();
        let root = tree.insert(
            None,
            BoxStyle {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                flex_wrap: FlexWrap::Nowrap,
                gap: [LengthValue::Px(0.), LengthValue::Px(row_gap)],
                align_items: align,
                ..Default::default()
            },
        );
        let mut items = Vec::new();
        for i in 0..16 {
            let h = if i == 0 { first_h } else { 20. };
            let item = tree.insert(
                Some(root),
                BoxStyle {
                    display: Display::Block,
                    size: [LengthValue::Px(50.), LengthValue::Px(h)],
                    ..Default::default()
                },
            );
            tree.insert(
                Some(item),
                BoxStyle {
                    display: Display::Block,
                    size: [LengthValue::Px(10.), LengthValue::Px(10.)],
                    ..Default::default()
                },
            );
            items.push(item);
        }
        (tree, root, items)
    };

    let sp = ConstraintSpace {
        available: [Available::Definite(px(200.)), Available::MaxContent],
        percent_basis: [Some(px(200.)), None],
        ..Default::default()
    };
    let (tree, root, items) = build(10., AlignItems::FlexStart, 20.);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, make_reg());
    let slices = LayoutCheckpoints::default();
    let roots = [(root, sp, Solver::Flex)];

    job.begin_txn();
    {
        let mut task = pin!(job.txn_revalidate_roots(&roots, &slices));
        slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
    }
    .unwrap();
    while !job.commit_txn(&mut Budget::new(u32::MAX)) {}

    let mut new_container = job.tree().style(root).clone();
    new_container.gap[1] = LengthValue::Px(30.);
    new_container.align_items = AlignItems::FlexEnd;
    let mut new_item0 = job.tree().style(items[0]).clone();
    new_item0.size[1] = LengthValue::Px(25.);

    job.begin_txn();
    job.txn_set_style(root, new_container);
    job.txn_set_style(items[0], new_item0);
    {
        let mut task = pin!(job.txn_revalidate_roots(&roots, &slices));
        slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
    }
    .unwrap();
    while !job.commit_txn(&mut Budget::new(u32::MAX)) {}

    let (fresh_tree, fresh_root, _) = build(30., AlignItems::FlexEnd, 25.);
    let mut fresh_job = LayoutReleases::default().into_job(1, 1, fresh_tree, make_reg());
    fresh_job.start(fresh_root, sp, Solver::Flex).unwrap();
    let fresh_id = loop {
        match fresh_job.step(&mut Budget::new(u32::MAX)) {
            Poll::Done(res) => break res.root,
            Poll::Yielded => (),
            other => panic!("unexpected poll {other:?}"),
        }
    };
    let tx_canon = strip_epochs(canonicalize_fragment_tree(
        job.arena(),
        job.accepted_fragment(root).unwrap(),
    ));
    let fresh_canon = strip_epochs(canonicalize_fragment_tree(fresh_job.arena(), fresh_id));
    assert_eq!(
        tx_canon, fresh_canon,
        "flex container gap + align-items edit paired with child edit must match fresh"
    );
}

#[test]
fn zero_gutter_scroll_flex_and_shrink_block_children_match_reference() {
    struct WrapLeaf(i32, i32, i32);
    impl MeasureLeaf for WrapLeaf {
        fn natural_block_is_final(&self) -> bool {
            true
        }
        fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
            let max_w = LayoutUnit::from_raw(self.0 * 64);
            let min_w = LayoutUnit::from_raw(self.1 * 64);
            let w = known[0].unwrap_or(max_w);
            let lines = if w.raw() <= 0 {
                2
            } else {
                (max_w.raw() + w.raw() - 1) / w.raw()
            }
            .max(1);
            let h = LayoutUnit::from_raw(lines * self.2 * 64);
            let mut measured = LeafMetrics::fixed([max_w, h]);
            measured.contributions[0].min_content = min_w.min(max_w);
            measured.size = [w, known[1].unwrap_or(h)];
            measured.baseline = Some(px(12.).min(measured.size[1]));
            Ok(measured)
        }
    }

    let solve = |flex: SolverFactory, sliced: bool| {
        let mut reg = SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
        reg.flex = flex;
        reg.register_measured_leaves();
        let mut job = LayoutReleases::default().into_job(1, 1, SimpleTree::default(), reg);
        job.begin_txn();
        let scroll = job.txn_insert(
            None,
            BoxStyle {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                box_sizing: BoxSizing::BorderBox,
                size: [LengthValue::Px(260.), LengthValue::Px(120.)],
                padding: [LengthValue::Px(8.); 4],
                gap: [LengthValue::Px(6.); 2],
                overflow: [Overflow::Hidden, Overflow::Auto],
                ..Default::default()
            },
        );
        let mut clipped = None;
        for i in 0..4 {
            let mut row_s = BoxStyle {
                display: Display::Flex,
                flex_direction: FlexDirection::Row,
                flex_wrap: if i == 2 {
                    FlexWrap::Wrap
                } else {
                    FlexWrap::Nowrap
                },
                align_items: if i == 3 {
                    AlignItems::Stretch
                } else {
                    AlignItems::Center
                },
                gap: [LengthValue::Px(8.), LengthValue::Px(4.)],
                ..Default::default()
            };
            if i == 1 {
                row_s.position = Position::Relative;
                row_s.inset = [
                    LengthValue::Px(3.),
                    LengthValue::Auto,
                    LengthValue::Auto,
                    LengthValue::Px(5.),
                ];
            }
            let row = job.txn_insert(Some(scroll), row_s);
            let chip = job.txn_insert(
                Some(row),
                BoxStyle {
                    display: Display::Block,
                    box_sizing: BoxSizing::BorderBox,
                    padding: [
                        LengthValue::Px(2.),
                        LengthValue::Px(6.),
                        LengthValue::Px(2.),
                        LengthValue::Px(6.),
                    ],
                    ..Default::default()
                },
            );
            let mut label = BoxStyle {
                display: Display::Block,
                ..Default::default()
            };
            if i == 1 {
                label.size[1] = LengthValue::Px(6.);
            }
            let leaf = job.txn_insert(Some(chip), label);
            if i == 1 {
                clipped = Some(leaf);
            }
            job.txn_set_leaf(leaf, Some(std::rc::Rc::new(WrapLeaf(44 + i * 10, 24, 16))));
            if i == 2 {
                let child = job.txn_insert(
                    Some(row),
                    BoxStyle {
                        display: Display::Block,
                        ..Default::default()
                    },
                );
                job.txn_set_leaf(child, Some(std::rc::Rc::new(WrapLeaf(30, 12, 16))));
            }
            let grow = job.txn_insert(
                Some(row),
                BoxStyle {
                    display: Display::Block,
                    flex_grow: 1.,
                    min_size: [LengthValue::Px(0.), LengthValue::Auto],
                    ..Default::default()
                },
            );
            job.txn_set_leaf(grow, Some(std::rc::Rc::new(WrapLeaf(180 + i * 40, 36, 18))));
        }
        let sp = ConstraintSpace {
            available: [Available::Definite(px(260.)), Available::Definite(px(120.))],
            percent_basis: [Some(px(260.)), Some(px(120.))],
            ..Default::default()
        };
        let slices = LayoutCheckpoints::default();
        let roots = [(scroll, sp, Solver::Flex)];
        {
            let mut task = std::pin::pin!(job.txn_revalidate_roots(&roots, &slices));
            if sliced {
                loop {
                    if let core::task::Poll::Ready(result) =
                        slices.poll(task.as_mut(), &mut Budget::new(1))
                    {
                        break result;
                    }
                }
            } else {
                slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
            }
        }
        .unwrap();
        while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
        let tree = canonicalize_fragment_tree(job.arena(), job.accepted_fragment(scroll).unwrap());
        let label = tree
            .fragments
            .iter()
            .find(|f| Some(f.node) == clipped)
            .unwrap();
        assert_eq!(label.baselines.first, Some(px(6.)));
        tree
    };

    let fast = solve(exact_layout_flex::measured_flex_factory, false);
    let reference = solve(general_flex_factory, true);
    assert_eq!(fast, reference);
}

#[test]
fn scrolling_flex_respects_the_content_minimum() {
    let solve = |factory, slice, column| {
        let mut tree = SimpleTree::default();
        let root = tree.insert(
            None,
            BoxStyle {
                flex_direction: if column {
                    FlexDirection::Column
                } else {
                    FlexDirection::Row
                },
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Stretch,
                size: [
                    LengthValue::Px(if column { 40. } else { 100. }),
                    LengthValue::Px(100.),
                ],
                overflow: [Overflow::Hidden, Overflow::Auto],
                ..container()
            },
        );
        let block = tree.insert(
            Some(root),
            BoxStyle {
                display: Display::Block,
                flex_basis: if column {
                    LengthValue::Auto
                } else {
                    LengthValue::Px(20.)
                },
                ..Default::default()
            },
        );
        tree.insert(
            Some(block),
            BoxStyle {
                display: Display::Block,
                min_size: [LengthValue::Px(80.), LengthValue::Auto],
                size: [LengthValue::Auto, LengthValue::Px(20.)],
                ..Default::default()
            },
        );
        let mut registry =
            SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
        registry.flex = factory;
        let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
        job.start(root, ConstraintSpace::default(), Solver::Flex)
            .unwrap();
        loop {
            match job.step(&mut Budget::new(slice)) {
                Poll::Done(answer) => break canonicalize_fragment_tree(job.arena(), answer.root),
                Poll::Yielded => (),
                _ => panic!("expected layout"),
            }
        }
    };
    for column in [true, false] {
        let fast = solve(flex_factory, u32::MAX, column);
        let reference = solve(general_flex_factory, 1, column);
        assert_eq!(reference.fragments[1].size.width, px(80.));
        assert_eq!(fast.fragments[1].size.width, px(80.));
        assert_eq!(fast, reference);
    }
}

#[test]
fn scroll_column_keeps_the_fitted_width_of_a_non_stretched_item() {
    let parent = BoxStyle {
        flex_direction: FlexDirection::Column,
        size: [LengthValue::Px(100.); 2],
        align_items: AlignItems::FlexStart,
        overflow: [Overflow::Hidden, Overflow::Auto],
        ..container()
    };
    let child = BoxStyle {
        display: Display::Flex,
        padding: [LengthValue::Px(2.); 4],
        ..Default::default()
    };
    for nested in [false, true] {
        let solve = |factory, slice| {
            let (mut tree, root) = flat(parent.clone(), core::slice::from_ref(&child));
            if nested {
                tree.insert(Some(tree.children(root)[0]), item(20.));
            }
            run(tree, root, ConstraintSpace::default(), factory, slice).0
        };
        assert_eq!(
            solve(flex_factory, u32::MAX),
            solve(general_flex_factory, 1)
        );
    }
}
