//! A list of children is written by its frame as it places them, and a column laid out
//! again from the layout it kept reads the rows that held a part a poll, its frame waiting
//! in the job's running work (LLP 1186 §3.3). Each is one operation's own, so each is
//! dropped here at every unfinished return of it: a job dropped there leaks nothing, its
//! owner frees it a bounded part a step, and a turn given up there leaves the job it
//! began from.
use super::drops::{drained, dropped, unfinished};
use super::page::{committed, rolled_back, solvers, space};
use super::worlds::{self, leaf};
use exact_layout::*;
use std::cell::RefCell;
use std::rc::Rc;

/// The children of a container laid out: a list of two chunks.
const CHILDREN: usize = 40;
/// The rows of a column written over its kept list: four chunks.
const ROWS: usize = 100;
/// The rows that held in a column that waits: more than two parts of them.
const HELD: usize = 600;

#[derive(Clone, Copy, Debug)]
pub enum Op {
    /// A plain layout of a block, of a grid and of a flex container.
    Block,
    Grid,
    Flex,
    /// Of a flex container whose every child is a line.
    Lines,
    /// A layout cancelled there, and the job's next.
    Cancelled,
    /// The revalidation of a turn that adds a row to a column whose rows all held, in
    /// which the column's frame waits for them.
    Added,
    /// Of one that changes the first row's height, by which every row moves.
    Shifted,
    /// Of one that removes a row, by which the rows after it are placed again.
    Fewer,
    /// `Added`, and the turn rolled back before the job is dropped.
    Given,
}
use Op::*;

fn built(name: &str, size: usize) -> worlds::World {
    let axis = worlds::AXES.iter().find(|axis| axis.name == name);
    (axis.expect("a world").build)(size)
}

/// Drops the job: a step of its owner at a time frees it, and nothing of it is left.
fn freed(job: LayoutSession) {
    let arena = job.arena().clone();
    drained(job.retire());
    assert_eq!(arena.fragment_count(), 0, "fragments of no job are left");
}

/// A plain layout polled a unit a call, `n` times at most, and the job dropped there.
fn plain(name: &str, again: bool, n: usize) -> bool {
    let world = built(name, CHILDREN);
    let (root, solver) = (world.roots[0], world.solver);
    let mut job = LayoutReleases::default().into_job(1, 1, world.tree, solvers());
    let step = |job: &mut LayoutJob| match job.step(&mut Budget::new(1)) {
        Poll::Yielded => false,
        Poll::Done(_) => true,
        other => panic!("{other:?}"),
    };
    job.start(root, space(390), solver).unwrap();
    let stopped = unfinished(n, || step(&mut job));
    if again && stopped {
        job.cancel();
        job.start(root, space(390), solver).unwrap();
        while !step(&mut job) {}
        let tree = canonicalize_fragment_tree(job.arena(), job.accepted_root().unwrap());
        assert_eq!(tree.fragments.len(), CHILDREN + 1);
    }
    freed(job);
    stopped
}

/// A column of rows of a fixed size, laid out in a turn kept, and the text of each row
/// replaced in another: each row is a boundary that held, and the column keeps its
/// layout.
struct Column {
    job: LayoutSession,
    roots: Vec<(NodeKey, ConstraintSpace, Solver)>,
    rows: Vec<NodeKey>,
}
impl Column {
    fn new(rows: usize) -> Column {
        Column::of(rows, solvers())
    }
    fn of(rows: usize, registry: SolverRegistry) -> Column {
        Column::held(rows, 1, registry)
    }
    /// The first text of each `nth` rows replaced, of a column of `rows`.
    fn held(rows: usize, nth: usize, registry: SolverRegistry) -> Column {
        Column::warm(built("sibling-overlays", rows), nth, registry)
    }
    fn from_tree(
        tree: SimpleTree,
        root: NodeKey,
        solver: Solver,
        registry: SolverRegistry,
    ) -> Self {
        Self {
            rows: tree.children(root).to_vec(),
            job: LayoutReleases::default().into_job(1, 1, tree, registry),
            roots: vec![(root, space(390), solver)],
        }
    }
    fn warm(world: worlds::World, nth: usize, registry: SolverRegistry) -> Column {
        let mut column = Self::from_tree(world.tree, world.roots[0], world.solver, registry);
        column.job.begin_txn();
        assert!(column.flush(usize::MAX));
        committed(&mut column.job, 1);
        column.job.begin_txn();
        for node in world.prelude.into_iter().step_by(nth) {
            column.job.txn_set_leaf(node, Some(leaf(12)));
        }
        assert!(column.flush(usize::MAX));
        committed(&mut column.job, 1);
        column
    }
    /// A revalidation polled a unit a poll, dropped after `limit` of them; whether it
    /// was laid out by then. One that is refused ends no case.
    fn flush(&mut self, limit: usize) -> bool {
        let slices = LayoutCheckpoints::default();
        let mut work = self.job.txn_revalidate_roots(&self.roots, &slices);
        (0..limit).any(|_| match slices.poll(work.as_mut(), &mut Budget::new(1)) {
            std::task::Poll::Ready(Ok(_)) => true,
            std::task::Poll::Ready(Err(refusal)) => panic!("the turn is refused: {refusal:?}"),
            std::task::Poll::Pending => false,
        })
    }
    fn edit(&mut self, op: Op) {
        let root = self.roots[0].0;
        self.job.begin_txn();
        match op {
            Shifted => {
                let mut style = self.job.tree().style(self.rows[0]).clone();
                style.size[1] = LengthValue::Px(33.);
                self.job.txn_set_style(self.rows[0], style);
            }
            Fewer => {
                self.job.txn_remove_begin(self.rows[40]);
                while !self.job.txn_remove_step() {}
            }
            _ => {
                let row = self.job.tree().style(self.rows[0]).clone();
                self.job.txn_insert(Some(root), row);
            }
        }
    }
    fn tree(&self) -> CanonicalTree {
        let id = self.job.accepted_fragment(self.roots[0].0).unwrap();
        canonicalize_fragment_tree(self.job.arena(), id)
    }
}

/// The revalidation of `op`'s turn stopped after `n` polls of it, and the job dropped.
/// A column keeps its bookmark until its frame is asked, and no turn given up after
/// that leaves it one: what the column saved is used once.
fn column(op: Op, n: usize) -> bool {
    let rows = if let Added | Given = op { HELD } else { ROWS };
    let (registry, offers) = offering();
    let mut column = Column::of(rows, registry);
    offers.0.borrow_mut().clear();
    let before = (column.tree(), column.job.state_text());
    column.edit(op);
    let stopped = !column.flush(n);
    if let Given = op {
        rolled_back(&mut column.job, 1);
        let saved = column.job.accepted_child_layout(column.roots[0].0);
        let unasked = offers.0.borrow().is_empty();
        assert_eq!(saved.unwrap().2, unasked, "the bookmark after {n} polls");
        assert!(column.tree() == before.0, "the layout is back");
        assert_eq!(column.job.state_text(), before.1, "the job is back");
    }
    freed(column.job);
    stopped
}

fn run(op: Op, n: usize) -> bool {
    match op {
        Block => plain("children:first", false, n),
        Grid => plain("grid-children", false, n),
        Flex => plain("flex-children", false, n),
        Lines => plain("flex-lines", false, n),
        Cancelled => ["children:first", "grid-children", "flex-children"]
            .map(|name| plain(name, true, n))
            .contains(&true),
        _ => column(op, n),
    }
}

#[test]
fn a_job_dropped_while_a_container_places_its_children_leaks_nothing() {
    dropped(&[Block, Grid, Flex, Lines, Cancelled], run);
}

#[test]
fn a_job_dropped_while_a_column_reads_the_rows_that_held_leaks_nothing() {
    dropped(&[Added, Given], run);
}

#[test]
fn a_job_dropped_while_a_column_is_written_over_its_kept_list_leaks_nothing() {
    dropped(&[Shifted, Fewer], run);
}

/// What a flex frame was offered: the calls of `resume`, and what each answered.
#[derive(Default)]
struct Offers(RefCell<Vec<bool>>);

/// A flex frame that tells what it was offered, and is that frame in everything else.
struct Offered(Box<dyn SolverFrame>, Rc<Offers>);
impl SolverFrame for Offered {
    fn finished_children(&self, run: CompletedChildren<'_>) {
        self.0.finished_children(run)
    }
    fn resume(&mut self, saved: &SavedChildren<'_>) -> bool {
        let resumed = self.0.resume(saved);
        self.1 .0.borrow_mut().push(resumed);
        resumed
    }
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        self.0.step(ctx, budget)
    }
}

/// Every solver, each flex frame telling what it was offered. The rows' frames have no
/// bookmark and are offered nothing.
fn offering() -> (SolverRegistry, Rc<Offers>) {
    let offers = Rc::new(Offers::default());
    let (seen, inner) = (offers.clone(), solvers());
    let registry = solvers().with_configured_factory(move |q| {
        let layout = matches!(q.kind, QuestionKind::Layout(_));
        (q.solver == Solver::Flex && layout).then(|| {
            let frame = (inner.factory(q.solver))(q.node, &q.kind)?;
            Ok(Box::new(Offered(frame, seen.clone())) as Box<dyn SolverFrame>)
        })
    });
    (registry, offers)
}

/// The polls a column of `rows` rows waits in, in the turn that gives a text to every
/// `nth` of them and adds a row: its frame is asked again in each, and is laid out from
/// the layout it kept once the last part is read.
fn waits(rows: usize, nth: usize) -> usize {
    let (registry, offers) = offering();
    let mut column = Column::held(rows, nth, registry);
    offers.0.borrow_mut().clear();
    column.edit(Added);
    assert!(column.flush(usize::MAX));
    let offered = offers.0.borrow();
    let (last, before) = offered.split_last().expect("the column is offered");
    assert!(*last && !before.contains(&true), "{offered:?}");
    before.len()
}

/// Rows one after another share their chunks: 200 are read in one poll, and the rows past
/// them a part a poll.
#[test]
fn a_column_waits_a_poll_for_each_part_of_the_rows_that_held() {
    let consecutive = |rows| waits(rows, 1);
    assert_eq!([1, 200, 400, 600, 1_200].map(consecutive), [0, 0, 1, 2, 5]);
}

/// A row in a chunk of its own costs five of the 256 a call reads, so 51 of them and one
/// more are read in one poll, and the 53rd waits for another.
#[test]
fn a_column_waits_for_the_53rd_row_that_held_in_a_chunk_of_its_own() {
    let sparse = |rows: usize| waits(rows * CHUNK_SIZE, CHUNK_SIZE);
    assert_eq!([1, 51, 52, 53, 104, 105].map(sparse), [0, 0, 0, 1, 1, 2]);
}

#[test]
fn a_kept_column_charges_each_whitespace_scan_part_when_it_resumes() {
    let shifted_style = |tree: &SimpleTree, root| {
        let row = tree.children(root)[0];
        let mut style = tree.style(row).clone();
        style.size[1] = LengthValue::Px(33.);
        (row, style)
    };
    let cold = |bytes| {
        let mut world = built("sibling-overlays", 2);
        let root = world.roots[0];
        world.tree.set_text(root, " ".repeat(bytes));
        for node in world.prelude {
            let epoch = world.tree.epoch(node);
            world
                .tree
                .set_measured_leaf(node, epoch, Some(leaf(12)))
                .unwrap();
        }
        let (row, style) = shifted_style(&world.tree, root);
        world.tree.set_style(row, style);

        let (registry, offers) = offering();
        let mut column = Column::from_tree(world.tree, root, world.solver, registry);
        assert!(column.job.accepted_fragment(root).is_none());
        column.job.begin_txn();
        assert!(column.flush(1000), "the cold column finishes");
        committed(&mut column.job, 1);
        let answer = column.tree();
        assert!(offers.0.borrow().is_empty());
        freed(column.job);
        answer
    };
    let solve = |bytes| {
        let (registry, offers) = offering();
        let mut world = built("sibling-overlays", 2);
        let root = world.roots[0];
        world.tree.set_text(root, " ".repeat(bytes));
        let mut column = Column::warm(world, 1, registry);
        offers.0.borrow_mut().clear();
        column.edit(Shifted);
        let pending = {
            let slices = LayoutCheckpoints::default();
            let mut work = column.job.txn_revalidate_roots(&column.roots, &slices);
            (0..1000)
                .find(|_| match slices.poll(work.as_mut(), &mut Budget::new(1)) {
                    std::task::Poll::Ready(result) => {
                        result.unwrap();
                        true
                    }
                    std::task::Poll::Pending => false,
                })
                .expect("the column finishes")
        };
        assert_eq!(&*offers.0.borrow(), &[true]);
        committed(&mut column.job, 1);
        (column.tree(), pending)
    };
    let without_epochs = |mut tree: CanonicalTree| {
        // The fresh job has its own turn history.
        for fragment in &mut tree.fragments {
            fragment.key.1 = Epoch(0);
        }
        tree
    };
    let (empty, baseline) = solve(0);
    for bytes in [131_072, 1_048_576] {
        let start = std::time::Instant::now();
        let (resumed, pending) = solve(bytes);
        assert_eq!(resumed, empty);
        assert_eq!(without_epochs(resumed), without_epochs(cold(bytes)));
        assert_eq!(pending - baseline, bytes / 16_384);
        println!(
            "{bytes} bytes, {} extra resume polls, {:?}",
            pending - baseline,
            start.elapsed()
        );
    }
}

/// Each turn ends the same however it is polled, and as a fresh job lays its tree out.
#[test]
fn a_column_written_over_its_kept_list_is_the_one_a_fresh_job_lays_out() {
    for op in [Added, Shifted, Fewer] {
        let mut kept = Column::new(ROWS);
        kept.edit(op);
        assert!(kept.flush(usize::MAX));
        committed(&mut kept.job, 1);
        let mut fresh = Column::new(ROWS);
        fresh.edit(op);
        // A column given a layout again for its own sake is laid out whole.
        fresh.job.mark_dirty(fresh.roots[0].0);
        assert!(fresh.flush(usize::MAX));
        committed(&mut fresh.job, 1);
        assert!(kept.tree() == fresh.tree(), "{op:?}");
        freed(kept.job);
        freed(fresh.job);
    }
}

/// Siblings share positioning scratch. Each one's new offsets still belong to its own box.
#[test]
fn positioned_siblings_share_storage_across_yields() {
    use exact_layout_block::positioned::PositionedBox;
    for (display, solver) in [
        (Display::Block, Solver::Block),
        (Display::Flex, Solver::Flex),
    ] {
        for units in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display,
                    ..worlds::sized(390., 480.)
                },
            );
            for i in 0..CHILDREN {
                let mut row = worlds::sized(80., 8.);
                row.position = Position::Absolute;
                row.inset[0] = LengthValue::Px((i * 10) as f32);
                row.inset[3] = LengthValue::Px(i as f32);
                tree.insert(Some(root), row);
            }
            let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers());
            job.start(root, space(390), solver).unwrap();
            let (layout, allocations) = super::heap::allocations_of_sizes(
                [core::mem::size_of::<PositionedBox>(); 2],
                || super::page::polled(&mut job, units),
            );
            let positions = &layout.fragments[layout.root.0 as usize].children;
            assert_eq!(positions.len(), CHILDREN);
            for (i, placement) in positions.iter().enumerate() {
                assert_eq!(placement.offset.x.raw(), i as i32 * 64);
                assert_eq!(placement.offset.y.raw(), i as i32 * 640);
            }
            // Other heap objects may have the same size. A box per child cannot pass.
            assert!(allocations < CHILDREN, "{display:?} {allocations}");
            freed(job);
        }
    }
}
