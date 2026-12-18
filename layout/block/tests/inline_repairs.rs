#![forbid(unsafe_code)]
//! Inline layout repairs, each reproduced here before it was made.
mod common;
#[path = "common/policies.rs"]
mod policies;
use common::*;
use exact_layout::*;

fn all_solvers() -> SolverRegistry {
    let mut r = registry();
    policies::register(&mut r);
    r
}

/// Runs to completion within `steps` slices, or fails: a layout that never
/// finishes is a failure, not a hang.
fn bounded(job: &mut LayoutJob, budget: u32, steps: u32) -> Result<AcceptedLayout, LayoutRefusal> {
    for _ in 0..steps {
        match job.step(&mut Budget::new(budget)) {
            Poll::Done(a) => return Ok(a),
            Poll::Refused(error) => return Err(error),
            Poll::Yielded => (),
            Poll::NeedsShaping(batch) => {
                for (ticket, input) in batch.requests {
                    let shaped = DeterministicShaper::default().shape(&input.request());
                    job.deliver_shaping(ticket, Ok(shaped)).unwrap();
                }
            }
        }
    }
    panic!("the layout did not finish in {steps} slices")
}

#[test]
fn an_undefined_central_baseline_refuses_the_paragraph() {
    let writing = Writing {
        mode: WritingMode::VerticalRl,
        ..Writing::default()
    };
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, BoxStyle { writing, ..block() });
    tree.set_text(root, "A".into());
    let mut solvers = registry();
    solvers.block = |_, kind| {
        Ok(Box::new(
            exact_layout_block::BlockFrame::new(kind)
                .with_font_services(Box::new(DeterministicShaper { em: f32::NAN })),
        ))
    };
    let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
    let mut offer = space(100);
    offer.writing = writing;
    job.start(root, offer, Solver::Block).unwrap();
    assert_eq!(
        bounded(&mut job, 1, 10_000).unwrap_err(),
        LayoutRefusal::InvalidLength(UnitDiagnostic::NanInput)
    );
    assert!(job.accepted_root().is_none());
}

#[test]
fn vertical_line_centers_split_odd_leading_from_the_right() {
    for (mode, height, first) in [
        (WritingMode::VerticalLr, 17, 9),
        (WritingMode::VerticalRl, 17, 8),
        (WritingMode::VerticalLr, 15, 8),
        (WritingMode::VerticalRl, 15, 7),
    ] {
        let mut tree = SimpleTree::default();
        let writing = Writing {
            mode,
            ..Writing::default()
        };
        let root = tree.insert(None, BoxStyle { writing, ..block() });
        tree.set_text(root, "A\u{2028}B".into());
        tree.set_text_style(
            root,
            TextStyle {
                line_height: Some(px(height)),
                ..TextStyle::default()
            },
        );
        let mut job = session(tree);
        let mut offer = space(100);
        offer.writing = writing;
        job.start(root, offer, Solver::Block).unwrap();
        let id = finish(&mut job, 1).root;
        let fragment = job.arena().get(id);
        assert_eq!(fragment.size.width, px(2 * height));
        assert_eq!(fragment.baselines.first, Some(px(first)));
        assert_eq!(fragment.baselines.last, Some(px(height + first)));
    }
}

/// A paragraph of zero width beside a float finishes, with shape
/// exclusions enabled and disabled, and both give the same lines.
#[test]
fn a_zero_width_paragraph_beside_a_float_finishes_with_shapes_on_and_off() {
    let mut lines = vec![];
    for solver in [Solver::Block, Solver::Shapes] {
        let mut t = SimpleTree::default();
        let root = t.insert(None, block());
        t.insert(
            Some(root),
            BoxStyle {
                float: FloatSide::Left,
                ..sized(40., 30.)
            },
        );
        let paragraph = t.insert(Some(root), sized(0., 0.));
        t.set_style(
            paragraph,
            BoxStyle {
                size: [LengthValue::Px(0.), LengthValue::Auto],
                ..block()
            },
        );
        t.set_text(paragraph, "ab cd".into());
        let releases = LayoutReleases::default();
        let mut job = releases.job(1, 1, t, all_solvers());
        job.start(root, space(100), solver).unwrap();
        let a = bounded(&mut job, 64, 10_000).unwrap();
        let root_fragment = job.arena().get(a.root);
        let p = job
            .arena()
            .get(root_fragment.children.get(1).unwrap().fragment);
        lines.push(line_summaries(job.arena(), &p));
    }
    assert_eq!(lines[0], lines[1]);
}

/// A float, a line of text beside it, then a cleared empty block with a top
/// margin as the last child: the parent ends at the cleared block's border
/// edge, the float's bottom (deep seed 13131: the pinned browser's parent
/// is as tall as the float).
#[test]
fn a_parent_ends_at_a_last_cleared_empty_block_after_a_line_beside_a_float() {
    let mut t = SimpleTree::default();
    let root = t.insert(None, block());
    let parent = t.insert(Some(root), block());
    t.insert(
        Some(parent),
        BoxStyle {
            float: FloatSide::Left,
            ..sized(20., 40.)
        },
    );
    let text = t.insert(Some(parent), block());
    t.set_text(text, "ab".into());
    let cleared = t.insert(
        Some(parent),
        BoxStyle {
            clear: ClearSide::Both,
            margin: [
                LengthValue::Px(12.),
                LengthValue::Px(0.),
                LengthValue::Px(0.),
                LengthValue::Px(0.),
            ],
            ..block()
        },
    );
    let mut job = session(t);
    let a = run(&mut job, root, 200, u32::MAX);
    let scene = fresh_walk(job.arena(), a.root);
    let edge = scene.records[&(cleared, 0)].placement.offset.y;
    assert_eq!(edge, px(40));
    assert_eq!(scene.records[&(parent, 0)].geometry.size.height, px(40));
}

/// `vertical-align: calc(5px + 50%)` on a 20 px line height is a 15 px
/// shift, and `50%` a 10 px one, as their pixel equivalents are.
#[test]
fn percentage_and_calc_vertical_alignment_resolve_against_the_line_height() {
    fn layout(align: impl Fn(&mut SimpleTree) -> VerticalAlign) -> SceneModel {
        let mut t = SimpleTree::default();
        let root = t.insert(None, block());
        t.set_text(root, "a ".into());
        let span = t.insert(Some(root), BoxStyle::default());
        t.set_text(span, "b".into());
        let value = align(&mut t);
        t.set_text_style(
            span,
            TextStyle {
                vertical_align: value,
                line_height: Some(px(20)),
                ..Default::default()
            },
        );
        let mut job = session(t);
        let a = run(&mut job, root, 200, u32::MAX);
        fresh_walk(job.arena(), a.root)
    }
    let calc = layout(|t| {
        let id = t.calc.insert(CalcExpression {
            px: 5.,
            percent: "50".parse::<AuthoredPercentage>().unwrap(),
            ..Default::default()
        });
        VerticalAlign::Length(LengthValue::Calc(id))
    });
    let pixels = layout(|_| VerticalAlign::Length(LengthValue::Px(15.)));
    assert_eq!(calc, pixels);
    let percent = layout(|_| {
        VerticalAlign::Length(LengthValue::AuthoredPercent(
            "50".parse::<AuthoredPercentage>().unwrap(),
        ))
    });
    let ten = layout(|_| VerticalAlign::Length(LengthValue::Px(10.)));
    assert_eq!(percent, ten);
    assert_ne!(ten, layout(|_| VerticalAlign::Baseline));
}

/// Margins seed 10374: a right float 20 px tall with a 1 px bottom margin, a
/// 1 px block, then an empty block with a 20 px top margin that clears the
/// float. The pinned browser places the cleared block at 21 px and makes
/// the parent 21 px tall: the parent ends at the cleared block's border edge.
#[test]
fn a_parent_ends_at_a_cleared_empty_block_whose_margin_clearance_overrides() {
    let mut t = SimpleTree::default();
    let root = t.insert(None, block());
    let parent = t.insert(Some(root), block());
    t.insert(
        Some(parent),
        BoxStyle {
            float: FloatSide::Right,
            margin: [
                LengthValue::Px(0.),
                LengthValue::Px(0.),
                LengthValue::Px(1.),
                LengthValue::Px(0.),
            ],
            ..sized(0., 20.)
        },
    );
    t.insert(
        Some(parent),
        BoxStyle {
            size: [LengthValue::Auto, LengthValue::Px(1.)],
            ..block()
        },
    );
    let cleared = t.insert(
        Some(parent),
        BoxStyle {
            clear: ClearSide::Right,
            margin: [
                LengthValue::Px(20.),
                LengthValue::Px(0.),
                LengthValue::Px(0.),
                LengthValue::Px(0.),
            ],
            ..block()
        },
    );
    let mut job = session(t);
    let a = run(&mut job, root, 800, u32::MAX);
    let scene = fresh_walk(job.arena(), a.root);
    assert_eq!(scene.records[&(cleared, 0)].placement.offset.y, px(21));
    assert_eq!(scene.records[&(parent, 0)].geometry.size.height, px(21));
}
