#![allow(dead_code)]
use exact_layout::*;
pub fn px(n: i32) -> LayoutUnit {
    LayoutUnit::from_raw(n * 64)
}
pub fn block() -> BoxStyle {
    BoxStyle {
        display: Display::Block,
        ..Default::default()
    }
}
pub fn sized(w: f32, h: f32) -> BoxStyle {
    BoxStyle {
        size: [LengthValue::Px(w), LengthValue::Px(h)],
        ..block()
    }
}
pub fn registry() -> SolverRegistry {
    let mut r = SolverRegistry::new(exact_layout_block::block_factory);
    exact_layout_block::register_block(&mut r);
    exact_layout_flex::register_flex(&mut r);
    exact_layout_grid::register_grid(&mut r);
    r.table = r.grid;
    r
}
pub fn session(t: SimpleTree) -> LayoutSession {
    LayoutReleases::default().into_job(1, 1, t, registry())
}
pub fn space(w: i32) -> ConstraintSpace {
    ConstraintSpace::root(
        [Available::Definite(px(w)), Available::MaxContent],
        EnvRevision(1),
    )
}
pub fn run(job: &mut LayoutJob, root: NodeKey, w: i32, budget: u32) -> AcceptedLayout {
    job.start(root, space(w), Solver::Block).unwrap();
    finish(job, budget)
}
pub fn finish(job: &mut LayoutJob, limit: u32) -> AcceptedLayout {
    loop {
        let mut budget = Budget::new(limit);
        let poll = job.step(&mut budget);
        assert!(budget.spent <= limit);
        match poll {
            Poll::Done(a) => return a,
            Poll::Refused(error) => panic!("unexpected layout refusal: {error:?}"),
            Poll::Yielded => assert!(budget.spent > 0),
            Poll::NeedsShaping(batch) => {
                for (ticket, input) in batch.requests {
                    let shaped = DeterministicShaper::default().shape(&input.request());
                    job.deliver_shaping(ticket, Ok(shaped)).unwrap();
                }
            }
        }
    }
}

pub fn line_summaries(
    arena: &FragmentArena,
    f: &Fragment,
) -> Vec<(usize, LayoutUnit, LayoutUnit, LayoutUnit)> {
    arena.with_lines(f.lines.unwrap(), |lines| {
        lines
            .iter()
            .map(|l| (l.bytes.end, l.origin.x, l.origin.y, l.used))
            .collect()
    })
}
