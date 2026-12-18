//! A kept job over one page, its turns made as the driver makes them.
use super::worlds::{self, block, leaf, leaf_of, sized};
use exact_layout::*;
use std::rc::Rc;

/// The boxes above the rows that held: the ends of a turn take their chain apart in
/// parts, 64 boxes a record.
const DEPTH: usize = 130;
const ROWS: usize = 14;
/// The children of the box whose removal takes several steps.
const WIDE: usize = 150;
/// The parts of the line the plain layout publishes: two polls hash them.
const PARTS: usize = 300;

pub fn solvers() -> SolverRegistry {
    let mut r = SolverRegistry::new(exact_layout_block::block_factory);
    exact_layout_flex::register_flex(&mut r);
    exact_layout_grid::register_grid(&mut r);
    exact_layout_columns::register_columns(&mut r);
    r.register_measured_leaves();
    r
}

pub fn space(width: i32) -> ConstraintSpace {
    ConstraintSpace::root(
        [
            Available::Definite(LayoutUnit::from_raw(width * 64)),
            Available::MaxContent,
        ],
        EnvRevision(1),
    )
}

/// What a flush answered, but for what it cost.
#[derive(Clone, Debug, PartialEq)]
pub struct Flushed {
    pub receipts: Vec<(NodeKey, bool, LayoutReceipt)>,
    pub retired: Vec<SceneKey>,
    pub full_roots: u32,
    pub short_circuits: u32,
    pub nodes_revalidated: u32,
    pub child_questions: u32,
}

/// Polls the layout in flight to its end and answers with its canonical tree.
pub fn polled(job: &mut LayoutJob, units: u32) -> CanonicalTree {
    for _ in 0..100_000 {
        match job.step(&mut Budget::new(units)) {
            Poll::Yielded => {}
            Poll::NeedsShaping(batch) => {
                for (ticket, input) in batch.requests {
                    let run = DeterministicShaper::default().shape(&input.request());
                    job.deliver_shaping(ticket, Ok(run)).unwrap();
                }
            }
            Poll::Done(accepted) => return canonicalize_fragment_tree(job.arena(), accepted.root),
            Poll::Refused(refusal) => panic!("the layout is refused: {refusal:?}"),
        }
    }
    panic!("the layout does not end")
}

/// What the driver reclaims after a flush and after a turn.
fn reclaimed(job: &mut LayoutSession) {
    job.releases().step(&mut Budget::new(1));
    job.drain_releases(32);
}

pub fn committed(job: &mut LayoutSession, units: u32) {
    while !job.commit_txn(&mut Budget::new(units)) {}
    reclaimed(job);
}

pub fn rolled_back(job: &mut LayoutSession, units: u32) -> usize {
    loop {
        if let Some(replayed) = job.rollback_txn(&mut Budget::new(units)) {
            reclaimed(job);
            return replayed;
        }
    }
}

pub struct Page {
    pub job: LayoutSession,
    pub roots: Vec<(NodeKey, ConstraintSpace, Solver)>,
    /// The box above the rows that held, whose restyle takes their chain back.
    pub above: NodeKey,
    pub rows: Vec<NodeKey>,
    pub leaves: Vec<NodeKey>,
    /// Leaves a turn gives another height, each alone in two boxes: the box around it
    /// changes size, and its layout is kept until the box above asks for it.
    pub tall: Vec<NodeKey>,
    pub spare: NodeKey,
    pub loose: NodeKey,
    pub wide: NodeKey,
    /// A second root, which a turn gives a parent or removes.
    pub annex: NodeKey,
    /// A page no turn lays out, whose one line a plain layout shapes and publishes.
    pub text: NodeKey,
    /// A page of sized boxes that no turn lays out.
    pub plain: NodeKey,
}

impl Page {
    /// A job laid out in a turn kept, and the rows' leaves replaced in another: each row
    /// is a boundary that held under the chain.
    pub fn new() -> Page {
        let worlds::World {
            mut tree,
            roots,
            solver,
            edits,
            prelude: leaves,
            ..
        } = worlds::deep_rows(DEPTH, ROWS);
        let (root, above) = (roots[0], edits[0]);
        let spare = tree.insert(Some(root), sized(3., 4.));
        let loose = tree.insert(Some(root), sized(3., 4.));
        let tall = (0..6).map(|_| {
            let above = tree.insert(Some(root), block());
            let parent = tree.insert(Some(above), block());
            let node = tree.insert(Some(parent), block());
            let at = tree.epoch(node);
            tree.set_measured_leaf(node, at, Some(leaf(12))).unwrap();
            node
        });
        let tall = tall.collect();
        let wide = tree.insert(Some(root), block());
        for _ in 0..WIDE {
            tree.insert(Some(wide), sized(3., 4.));
        }
        // The arena keeps a record of a container's columns, which holds their pieces.
        let mut columns = block();
        columns.column_style_mut().count = std::num::NonZeroU16::new(4);
        let columns = tree.insert(Some(root), columns);
        for _ in 0..8 {
            tree.insert(Some(columns), sized(3., 4.));
        }
        let annex = tree.insert(None, block());
        tree.insert(Some(annex), sized(4., 6.));
        let text = tree.insert(None, block());
        tree.set_text(text, format!("a{}", "\u{200e}".repeat(PARTS)));
        let plain = tree.insert(None, block());
        for _ in 0..20 {
            tree.insert(Some(plain), sized(3., 4.));
        }
        let rows = leaves.iter().map(|&l| tree.parent(l).unwrap()).collect();
        let job = LayoutReleases::default().into_job(1, 1, tree, solvers());
        let mut page = Page {
            job,
            roots: vec![
                (root, space(390), solver),
                (annex, space(200), Solver::Block),
            ],
            above,
            rows,
            leaves,
            tall,
            spare,
            loose,
            wide,
            annex,
            text,
            plain,
        };
        page.job.begin_txn();
        page.flush(1, usize::MAX).unwrap().unwrap();
        committed(&mut page.job, 1);
        page.job.begin_txn();
        for &node in &page.leaves {
            page.job.txn_set_leaf(node, Some(leaf(12)));
        }
        let held = page.flush(1, usize::MAX).unwrap().unwrap();
        assert_eq!((held.full_roots, held.short_circuits), (0, ROWS as u32));
        committed(&mut page.job, 1);
        page
    }

    /// A revalidation, each poll offered `units`, and dropped after `limit` of them
    /// where it has not answered by then.
    pub fn flush(&mut self, units: u32, limit: usize) -> Option<Result<Flushed, LayoutRefusal>> {
        let slices = LayoutCheckpoints::default();
        // A box removed or given a parent is no root.
        let tree = self.job.tree();
        let is_root = |node| tree.contains(node) && tree.parent(node).is_none();
        let mut roots = self.roots.clone();
        roots.retain(|&(node, ..)| is_root(node));
        let mut work = self.job.txn_revalidate_roots(&roots, &slices);
        let answer =
            (0..limit).find_map(
                |_| match slices.poll(work.as_mut(), &mut Budget::new(units)) {
                    std::task::Poll::Ready(answer) => Some(answer),
                    std::task::Poll::Pending => None,
                },
            )?;
        drop(work);
        reclaimed(&mut self.job);
        Some(answer.map(|r| Flushed {
            receipts: r.receipts,
            retired: r.retired,
            full_roots: r.full_roots,
            short_circuits: r.short_circuits,
            nodes_revalidated: r.nodes_revalidated,
            child_questions: r.child_questions,
        }))
    }

    /// Restyles the box above the rows: the chain is laid out again and each row's
    /// record is taken back.
    pub fn restyle(&mut self, padding: f32) {
        let mut style = self.job.tree().style(self.above).clone();
        style.padding[0] = LengthValue::Px(padding);
        self.job.txn_set_style(self.above, style);
    }

    /// The edits of a turn that leave a root's layout out of date, one of each kind.
    pub fn edit(&mut self, turn: usize) {
        self.restyle(5. + turn as f32);
        let root = self.roots[0].0;
        self.job
            .txn_set_leaf(self.leaves[0], Some(leaf(14 + turn as i32)));
        for &node in &self.tall {
            self.job
                .txn_set_leaf(node, Some(leaf_of(12, 30 + turn as i32)));
        }
        self.job.txn_insert(Some(self.above), sized(8., 9.));
        let shared = Rc::new(sized(6., 5. + turn as f32));
        let added = self.job.txn_insert_shared(Some(root), shared.clone());
        self.job.txn_set_shared_style(self.spare, shared);
        self.job.txn_insert(Some(added), sized(2., 2.));
        self.job.txn_reparent(self.spare, self.above, 0);
        self.job.txn_set_text(added, String::new());
        let mut text = self.job.tree().text_style(added).clone();
        text.font.size += 1.;
        self.job.txn_set_text_style(added, text);
        self.job
            .txn_set_paragraph_limit(added, std::num::NonZeroU32::new(2));
        self.job.mark_dirty(self.loose);
        self.job.intern_calc(CalcExpression {
            px: 5. + turn as f64,
            fraction: 0.5,
            ..Default::default()
        });
        self.job
            .intern_calc_value(exact_layout::CalcValue::Linear(CalcExpression::default()));
    }

    /// Removes a box, as the driver does: to its end.
    pub fn remove(&mut self, node: NodeKey) {
        self.job.txn_remove_begin(node);
        while !self.job.txn_remove_step() {}
    }

    /// A layout of the text's page polled to its first batch and cancelled: the batch's
    /// last ticket, never answered.
    pub fn ask(&mut self) -> (ShapeTicket, ShapeInput) {
        let started = self.job.start(self.text, space(390), Solver::Block);
        started.unwrap();
        loop {
            if let Poll::NeedsShaping(mut batch) = self.job.step(&mut Budget::new(1)) {
                self.job.cancel();
                return batch.requests.pop().unwrap();
            }
        }
    }

    /// The canonical tree of every root that is laid out.
    pub fn trees(&self) -> Vec<CanonicalTree> {
        let laid_out = |(root, ..): &(NodeKey, _, _)| {
            let id = self.job.accepted_fragment(*root)?;
            Some(canonicalize_fragment_tree(self.job.arena(), id))
        };
        self.roots.iter().filter_map(laid_out).collect()
    }

    /// Drops the job: a step of its owner at a time frees it, and nothing of it is left.
    pub fn drop_bounded(self) -> usize {
        let arena = self.job.arena().clone();
        let steps = super::drops::drained(self.job.retire());
        assert_eq!(arena.fragment_count(), 0, "fragments of no job are left");
        steps
    }
}
