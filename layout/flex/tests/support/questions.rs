//! Flex questions observed before cache lookup and at the leaf boundary.
use super::*;
use exact_layout_flex::register_flex;
use std::{cell::Cell, rc::Rc};

struct Leaf {
    kind: QuestionKind,
    reports: u8,
}
fn leaf(_: NodeKey, kind: &QuestionKind) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(Leaf {
        kind: kind.clone(),
        reports: 1,
    }))
}
impl SolverFrame for Leaf {
    fn step(&mut self, ctx: &mut StepContext<'_>, _: &mut Budget) -> FrameStep {
        if self.reports != 0 {
            self.reports -= 1;
            let paragraph: ShapeParagraph = format!("{:?}", self.kind).into();
            return FrameStep::Shape(vec![(
                ctx.node,
                ShapeInput {
                    paragraph,
                    target: 0..0,
                    context: 0..0,
                    font: FontId(0),
                    features: FeatureSetId(0),
                    level: BidiLevel(0),
                    script: Script(0),
                    lang: Lang(0),
                    metric_revision: u64::from(ctx.node.index) * 2 + u64::from(self.reports),
                },
            )]);
        }
        let answer = match &self.kind {
            QuestionKind::Intrinsic(input) => {
                let style = ctx.tree.style(ctx.node);
                let content = if ctx.tree.text(ctx.node).is_empty()
                    && style.padding.iter().any(|&p| p != LengthValue::Px(0.))
                {
                    let calc = ctx.tree.calc_table();
                    let padding = resolve_lengths(style.padding, [None; 4], calc).unwrap();
                    let edges = padding[1].unwrap_or_default() + padding[3].unwrap_or_default();
                    let width = resolve_length(style.size[0], None, calc).unwrap().unwrap();
                    let size = if input.ignore_preferred_inline_size {
                        edges
                    } else {
                        width + edges
                    };
                    MinMaxSizes {
                        min_content: size,
                        max_content: size,
                    }
                } else {
                    MinMaxSizes {
                        min_content: px(40.),
                        max_content: px(80.),
                    }
                };
                FrameAnswer::Intrinsic(content)
            }
            QuestionKind::Layout(s) | QuestionKind::Measure(s) => {
                let size = LayoutSize {
                    width: s.fixed[0].map_or(px(80.), |p| p.0),
                    height: s.fixed[1].map_or(px(25.), |p| p.0),
                };
                FrameAnswer::Layout(ctx.arena.insert(Fragment {
                    node: ctx.node,
                    key: ctx.key.unwrap(),
                    size,
                    baselines: Baselines {
                        first: Some(px(10.)),
                        last: Some(px(15.)),
                    },
                    proof: HeightProof::Unproved,
                    ..Default::default()
                }))
            }
        };
        FrameStep::Finish(answer)
    }
}
fn observe(
    t: SimpleTree,
    root: NodeKey,
    registry: SolverRegistry,
    solver: Solver,
    space: ConstraintSpace,
) -> (CanonicalTree, Vec<String>) {
    let releases = LayoutReleases::default();
    let mut job = releases.job(1, 1, t, registry);
    job.start(root, space, solver).unwrap();
    let mut requests = Vec::new();
    loop {
        match job.step(&mut Budget::new(1)) {
            Poll::Refused(error) => panic!("unexpected layout refusal: {error:?}"),
            Poll::Yielded => (),
            Poll::Done(a) => return (canonicalize_fragment_tree(job.arena(), a.root), requests),
            Poll::NeedsShaping(b) => {
                for (ticket, input) in b.requests {
                    requests.push(input.paragraph.to_string());
                    let run = DeterministicShaper::default().shape(&input.request());
                    job.deliver_shaping(ticket, Ok(run)).unwrap();
                }
            }
        }
    }
}
fn registry() -> SolverRegistry {
    let mut r = SolverRegistry::new(leaf);
    register_flex(&mut r);
    r
}
#[test]
fn eight_levels_bound_leaf_questions_and_propagate_proof() {
    let mut t = SimpleTree::default();
    let root = t.insert(None, container());
    let mut n = root;
    for _ in 1..8 {
        n = t.insert(
            Some(n),
            BoxStyle {
                display: Display::Flex,
                ..Default::default()
            },
        );
    }
    t.insert(
        Some(n),
        BoxStyle {
            display: Display::Block,
            ..Default::default()
        },
    );
    let (result, requests) = observe(
        t,
        root,
        registry(),
        Solver::Flex,
        ConstraintSpace::default(),
    );
    let counts = |prefix: &str| requests.iter().filter(|r| r.starts_with(prefix)).count();
    assert!(counts("Layout") > 0);
    assert!(counts("Layout") + counts("Measure") <= 4, "{requests:#?}");
    assert!(counts("Intrinsic") <= 1, "{requests:#?}");
    assert_eq!(
        result.fragments[result.root.0 as usize].proof,
        HeightProof::Unproved
    );
}
#[test]
fn automatic_minimum_question_is_deferred_only_for_a_safe_base() {
    for (width, basis, expected_query, expected_width) in [
        (100., LengthValue::Auto, false, 60.),
        (30., LengthValue::Auto, true, 40.),
        (100., LengthValue::Px(20.), true, 40.),
    ] {
        let mut parent = container();
        parent.size[0] = LengthValue::Px(width);
        let child = BoxStyle {
            display: Display::Block,
            size: [LengthValue::Px(60.), LengthValue::Px(20.)],
            flex_basis: basis,
            ..Default::default()
        };
        let (mut t, root) = flat(parent, &[child]);
        let child = t.children(root)[0];
        t.set_text(child, "word".into());
        let (result, requests) = observe(
            t,
            root,
            registry(),
            Solver::Flex,
            ConstraintSpace::default(),
        );
        assert_eq!(
            requests.iter().any(|r| r.starts_with("Intrinsic")),
            expected_query
        );
        assert_eq!(children(&result)[0].1.width, px(expected_width));
    }
}
#[test]
fn negative_space_reuses_the_base_answer() {
    for width in [50., 120.] {
        let parent = BoxStyle {
            size: [LengthValue::Px(width), LengthValue::Px(50.)],
            ..container()
        };
        let child = BoxStyle {
            display: Display::Block,
            flex_grow: 1.,
            flex_basis: LengthValue::Auto,
            ..item(0.)
        };
        let (t, root) = flat(parent, &[child]);
        let (result, requests) = observe(
            t,
            root,
            registry(),
            Solver::Flex,
            ConstraintSpace::default(),
        );
        assert!(requests.len() <= 2, "{requests:#?}");
        assert_eq!(
            requests.iter().filter(|r| r.starts_with("Layout")).count(),
            1
        );
        assert_eq!(children(&result)[0].1.width, px(width));
    }
}
struct IntrinsicRoot(bool);
impl SolverFrame for IntrinsicRoot {
    fn step(&mut self, ctx: &mut StepContext<'_>, _: &mut Budget) -> FrameStep {
        if !self.0 {
            self.0 = true;
            let node = ctx.tree.children(ctx.node)[0];
            return FrameStep::Ask(Question {
                node,
                solver: Solver::Flex,
                kind: QuestionKind::Intrinsic(IntrinsicInput {
                    epoch: ctx.tree.epoch(node),
                    ..Default::default()
                }),
            });
        }
        let Some(Ok(FrameAnswer::Intrinsic(s))) = ctx.child else {
            panic!("expected intrinsic answer")
        };
        FrameStep::Finish(FrameAnswer::Layout(ctx.arena.insert(Fragment {
            node: ctx.node,
            key: ctx.key.unwrap(),
            size: LayoutSize {
                width: s.min_content,
                height: s.max_content,
            },
            ..Default::default()
        })))
    }
}
#[test]
fn intrinsic_questions_combine_min_and_max_separately() {
    for (wrap, expected) in [
        (FlexWrap::Wrap, [40., 165.]),
        (FlexWrap::Nowrap, [85., 165.]),
    ] {
        let mut t = SimpleTree::default();
        let root = t.insert(None, BoxStyle::default());
        let parent = t.insert(
            Some(root),
            BoxStyle {
                display: Display::Flex,
                flex_wrap: wrap,
                gap: [LengthValue::Px(5.); 2],
                ..Default::default()
            },
        );
        for _ in 0..2 {
            t.insert(
                Some(parent),
                BoxStyle {
                    display: Display::Block,
                    flex_grow: 1.,
                    ..Default::default()
                },
            );
        }
        let mut r = registry();
        r.table = |_, _| Ok(Box::new(IntrinsicRoot(false)));
        let (result, requests) = observe(t, root, r, Solver::Table, ConstraintSpace::default());
        assert_eq!(requests.len(), 2);
        assert_eq!(
            result.fragments[result.root.0 as usize].size,
            LayoutSize {
                width: px(expected[0]),
                height: px(expected[1])
            }
        );
    }
}

fn padded_zero_basis_widths(text: &str, wrap: FlexWrap) -> [LayoutUnit; 2] {
    let parent = BoxStyle {
        size: [LengthValue::Auto; 2],
        flex_wrap: wrap,
        ..container()
    };
    let child = BoxStyle {
        display: Display::Block,
        size: [LengthValue::Px(100.), LengthValue::Px(20.)],
        flex_basis: LengthValue::Px(0.),
        padding: [LengthValue::Px(10.); 4],
        ..Default::default()
    };
    let (mut tree, root) = flat(parent, &[child]);
    let child = tree.children(root)[0];
    tree.set_text(child, text.into());
    let (result, _) = observe(
        tree,
        root,
        registry(),
        Solver::Flex,
        ConstraintSpace::default(),
    );
    [
        result.fragments[result.root.0 as usize].size.width,
        children(&result)[0].1.width,
    ]
}

#[test]
fn empty_padded_item_keeps_its_zero_content_basis() {
    assert_eq!(
        padded_zero_basis_widths("", FlexWrap::Nowrap),
        [px(20.), px(20.)]
    );
    assert_eq!(
        padded_zero_basis_widths("", FlexWrap::Wrap),
        [px(120.), px(20.)]
    );
}

#[test]
fn zero_basis_seed_refuses_the_content_minimum_of_a_nonempty_item() {
    assert_ne!(
        padded_zero_basis_widths("word", FlexWrap::Nowrap),
        [px(20.), px(20.)]
    );
}

fn column_text_tree(offer: f32, width: LengthValue, count: usize) -> (SimpleTree, NodeKey) {
    let parent = BoxStyle {
        size: [LengthValue::Px(offer), LengthValue::Px(100.)],
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexEnd,
        ..container()
    };
    let child = BoxStyle {
        display: Display::Block,
        size: [width, LengthValue::Auto],
        min_size: [LengthValue::Px(0.); 2],
        flex_shrink: 0.,
        ..Default::default()
    };
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, parent);
    for _ in 0..count {
        let child = tree.insert(Some(root), child.clone());
        tree.set_text(child, "word".into());
    }
    (tree, root)
}

fn column_text_geometry(offer: f32, width: LengthValue) -> (LayoutUnit, LayoutUnit) {
    let (tree, root) = column_text_tree(offer, width, 1);
    let (result, _) = observe(
        tree,
        root,
        registry(),
        Solver::Flex,
        ConstraintSpace::default(),
    );
    let (point, size) = children(&result)[0];
    (point.x, size.width)
}

#[test]
fn column_text_fits_between_its_intrinsic_widths_before_alignment() {
    for (offer, width) in [(30., 40.), (65., 65.), (100., 80.)] {
        assert_eq!(
            column_text_geometry(offer, LengthValue::Auto),
            (px(offer - width), px(width)),
            "offer {offer}"
        );
    }
}

#[test]
fn column_text_seed_refuses_the_offered_width_in_place_of_fit_content() {
    assert_ne!(
        column_text_geometry(100., LengthValue::Percent(1.)),
        (px(20.), px(80.))
    );
}

struct QuestionTap {
    inner: Box<dyn SolverFrame>,
    counts: Rc<Cell<[usize; 2]>>,
    repeat: fn(&QuestionKind) -> bool,
    repeated: Option<Question>,
}

impl SolverFrame for QuestionTap {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        let step = if let Some(question) = self.repeated.take() {
            FrameStep::Ask(question)
        } else {
            let step = self.inner.step(ctx, budget);
            if let FrameStep::Ask(question) = &step {
                if (self.repeat)(&question.kind) {
                    self.repeated = Some(question.clone());
                }
            }
            step
        };
        if let FrameStep::Ask(question) = &step {
            let [intrinsic, total] = self.counts.get();
            self.counts.set([
                intrinsic + usize::from(matches!(question.kind, QuestionKind::Intrinsic(_))),
                total + 1,
            ]);
        }
        step
    }
}

fn observe_flex_questions(
    r: SolverRegistry,
    root: NodeKey,
    repeat: fn(&QuestionKind) -> bool,
) -> (SolverRegistry, Rc<Cell<[usize; 2]>>) {
    let counts_at_frame = Rc::new(Cell::new([0; 2]));
    let tally = counts_at_frame.clone();
    let factory = r.flex;
    let registry = r.with_configured_factory(move |question| {
        (question.node == root && question.solver == Solver::Flex).then(|| {
            factory(question.node, &question.kind).map(|inner| {
                Box::new(QuestionTap {
                    inner,
                    counts: tally.clone(),
                    repeat,
                    repeated: None,
                }) as Box<dyn SolverFrame>
            })
        })
    });
    (registry, counts_at_frame)
}

fn column_text_work(
    count: usize,
    force_general: bool,
    excess: bool,
    keyword: Option<IntrinsicSizeKeyword>,
) -> [usize; 2] {
    let (mut tree, root) = column_text_tree(65., LengthValue::Auto, count);
    if let Some(value) = keyword {
        for child in tree.children(root).to_vec() {
            let mut style = tree.style(child).clone();
            style.flex_item_keywords.set_preferred(0, Some(value));
            tree.set_style(child, style);
        }
    }
    let expected = match keyword {
        Some(IntrinsicSizeKeyword::MinContent) => 40.,
        Some(IntrinsicSizeKeyword::MaxContent) => 80.,
        _ => 65.,
    };
    let space = ConstraintSpace::default();
    assert_eq!(
        exact_layout_flex::diagnose_fast_path_exit(&tree, root, &space).unwrap(),
        None
    );
    let mut r = registry();
    if force_general {
        r.flex = exact_layout_flex::general_flex_factory;
    }
    let (r, counts_at_frame) = observe_flex_questions(
        r,
        root,
        if excess {
            |kind| matches!(kind, QuestionKind::Intrinsic(_))
        } else {
            |_| false
        },
    );
    let start = std::time::Instant::now();
    let (result, requests) = observe(tree, root, r, Solver::Flex, space);
    let counts = counts_at_frame.get();
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.starts_with("Intrinsic"))
            .count(),
        count
    );
    assert_eq!(children(&result).len(), count);
    assert!(children(&result)
        .iter()
        .all(|(_, size)| size.width == px(expected)));
    println!(
        "{count} items, {keyword:?}, general={force_general}, seed={excess}: {counts:?} in {:?}",
        start.elapsed()
    );
    counts
}

fn column_text_within_work_bound(items: usize, [intrinsic, total]: [usize; 2]) -> bool {
    intrinsic == items && total <= 3 * items
}

#[test]
fn column_text_uses_at_most_three_questions_per_item() {
    for force_general in [false, true] {
        for items in [8, 64] {
            for keyword in [
                None,
                Some(IntrinsicSizeKeyword::MinContent),
                Some(IntrinsicSizeKeyword::MaxContent),
                Some(IntrinsicSizeKeyword::FitContent),
            ] {
                assert!(column_text_within_work_bound(
                    items,
                    column_text_work(items, force_general, false, keyword)
                ));
            }
        }
    }
}

#[test]
fn column_text_work_seed_refuses_a_repeated_intrinsic_question() {
    for items in [8, 64] {
        for keyword in [None, Some(IntrinsicSizeKeyword::MinContent)] {
            assert!(!column_text_within_work_bound(
                items,
                column_text_work(items, false, true, keyword)
            ));
        }
    }
}

#[test]
fn automatic_minimum_uses_the_replaced_item_size_suggestion() {
    for (replaced, expected) in [(false, 60.), (true, 40.)] {
        let parent = BoxStyle {
            size: [LengthValue::Px(30.), LengthValue::Auto],
            ..container()
        };
        let child = BoxStyle {
            display: Display::Block,
            leaf_sizing: if replaced {
                LeafSizing::Replaced {
                    ratio_from_host: false,
                }
            } else {
                LeafSizing::Intrinsic
            },
            aspect_ratio: Some(AspectRatio::new(2., 1.)),
            size: [LengthValue::Auto, LengthValue::Px(30.)],
            ..Default::default()
        };
        let (t, root) = flat(parent, &[child]);
        let (result, _) = observe(
            t,
            root,
            registry(),
            Solver::Flex,
            ConstraintSpace::default(),
        );
        assert_eq!(children(&result)[0].1.width, px(expected));
    }
}

#[test]
fn alignment_uses_the_childs_reported_baseline() {
    let (mut t, root) = flat(
        BoxStyle {
            align_items: AlignItems::Baseline,
            ..container()
        },
        &[],
    );
    t.insert(
        Some(root),
        BoxStyle {
            display: Display::Block,
            ..item(20.)
        },
    );
    t.insert(
        Some(root),
        BoxStyle {
            size: [LengthValue::Auto, LengthValue::Px(20.)],
            ..item(20.)
        },
    );
    let (result, _) = observe(
        t,
        root,
        registry(),
        Solver::Flex,
        ConstraintSpace::default(),
    );
    let boxes = children(&result);
    assert_eq!(boxes[0].0.y, px(10.));
    assert_eq!(boxes[1].0.y, px(0.));
    assert_eq!(
        result.fragments[result.root.0 as usize].baselines.first,
        Some(px(20.))
    );
}

#[test]
fn an_inline_flex_measured_under_min_content_uses_the_min_content_base() {
    for (offer, expected) in [
        (Available::MinContent, 40.),
        (Available::MaxContent, 80.),
        (Available::Definite(px(60.)), 60.),
    ] {
        let parent = BoxStyle {
            display: Display::InlineFlex,
            align_items: AlignItems::FlexStart,
            ..Default::default()
        };
        let (tree, root) = flat(
            parent,
            &[BoxStyle {
                display: Display::Block,
                flex_shrink: 1.,
                ..Default::default()
            }],
        );
        let space = ConstraintSpace {
            available: [offer, Available::MaxContent],
            ..Default::default()
        };
        let (result, _) = observe(tree, root, registry(), Solver::Flex, space);
        assert_eq!(
            result.fragments[result.root.0 as usize].size.width,
            px(expected)
        );
    }
}

/// Both zero bases are definite here. This counts collection and child questions
/// on the fixed-size path. Intrinsic resolution is checked by the nested controls.
#[cfg(debug_assertions)]
#[test]
fn fixed_container_visits_each_item_once() {
    for n in [8, 64] {
        for general in [false, true] {
            for position in [Position::Static, Position::Absolute] {
                for basis in [LengthValue::Px(0.), LengthValue::Percent(0.)] {
                    for excess in [false, true] {
                        let child = BoxStyle {
                            display: Display::Block,
                            position,
                            flex_basis: basis,
                            size: [LengthValue::Px(5.); 2],
                            min_size: [LengthValue::Px(0.); 2],
                            ..Default::default()
                        };
                        let parent = BoxStyle {
                            size: [LengthValue::Px(129.015625); 2],
                            position: Position::Relative,
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            ..container()
                        };
                        let (tree, root) = flat(parent, &vec![child; n]);
                        let mut registry = SolverRegistry::new(exact_layout_block::block_factory);
                        register_flex(&mut registry);
                        if general {
                            registry.flex = exact_layout_flex::general_flex_factory;
                        }
                        let (registry, _) = observe_flex_questions(
                            registry,
                            root,
                            if excess { |_| true } else { |_| false },
                        );
                        let releases = LayoutReleases::default();
                        let mut job = releases.job(1, 1, tree, registry);
                        job.start(root, ConstraintSpace::default(), Solver::Flex)
                            .unwrap();
                        let mut budget = Budget::new(u32::MAX);
                        let start = std::time::Instant::now();
                        let Poll::Done(answer) = job.step(&mut budget) else {
                            panic!("a fixed-size empty child must finish synchronously")
                        };
                        let fragment = job.arena().get(answer.root);
                        assert_eq!(fragment.children.len(), n);
                        let work = budget.layout_work;
                        println!("{n} {position:?} {basis:?} general={general} repeated={excess}: {} visits, {} questions in {:?}", work.flex_items, work.child_questions, start.elapsed());
                        assert_eq!(work.flex_items as usize, n);
                        assert_eq!(
                            work.child_questions as usize,
                            if excess { 2 * n } else { n }
                        );
                        assert_eq!(work.child_questions as usize <= n, !excess);
                    }
                }
            }
        }
    }
}

#[test]
fn vertical_columns_ask_orthogonal_items_for_their_inline_contribution() {
    for mode in [WritingMode::VerticalLr, WritingMode::VerticalRl] {
        let parent = BoxStyle {
            writing: Writing {
                mode,
                ..Default::default()
            },
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Baseline,
            size: [LengthValue::Auto; 2],
            ..container()
        };
        let child = BoxStyle {
            display: Display::Block,
            ..Default::default()
        };
        let (tree, root) = flat(parent, &[child]);
        let (result, requests) = observe(
            tree,
            root,
            registry(),
            Solver::Flex,
            ConstraintSpace::default(),
        );
        assert!(requests[0].starts_with("Intrinsic"), "{requests:#?}");
        assert_eq!(children(&result)[0].1.width, px(80.));
        assert_eq!(children(&result)[0].1.height, px(25.));
    }
}

#[test]
fn horizontal_baseline_export_uses_the_aligned_orthogonal_edge() {
    let vertical = BoxStyle {
        display: Display::Block,
        writing: Writing {
            mode: WritingMode::VerticalLr,
            ..Default::default()
        },
        ..item(20.)
    };
    let (tree, root) = flat(
        BoxStyle {
            align_items: AlignItems::Baseline,
            ..container()
        },
        &[vertical],
    );
    let (result, _) = observe(
        tree,
        root,
        registry(),
        Solver::Flex,
        ConstraintSpace::default(),
    );
    let row = &result.fragments[result.root.0 as usize];
    let bottom = children(&result)[0].1.height;
    assert_eq!(row.baselines.first, Some(bottom));
    assert_eq!(row.baselines.last, Some(bottom));
}
