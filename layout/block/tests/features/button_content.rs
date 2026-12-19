use super::common;
use common::*;
use exact_layout::*;
use exact_layout_block::configure_button_content;

#[test]
fn button_contents_and_host_measured_sizing_have_distinct_offers() {
    let bytes = std::mem::size_of::<exact_layout_block::ButtonFrame>();
    assert!(
        bytes <= 4 * std::mem::size_of::<usize>(),
        "button frame held {bytes} bytes"
    );
    for sizing in [
        LeafSizing::Block { em: [10, 1] },
        LeafSizing::Replaced {
            ratio_from_host: true,
        },
    ] {
        let mut style = BoxStyle {
            display: Display::Block,
            leaf_sizing: sizing,
            ..Default::default()
        };
        let before = style.clone();
        assert_eq!(
            configure_button_content(&mut style),
            Err("button-content-layout")
        );
        assert_eq!(style, before);
    }
}

fn button(children: u32, edit: Option<u32>) -> (SimpleTree, NodeKey, Vec<NodeKey>) {
    let mut tree = SimpleTree::default();
    let mut style = sized(300., 360.);
    configure_button_content(&mut style).unwrap();
    assert!(
        style.columns.is_none(),
        "a button without column properties allocated a column style"
    );
    let root = tree.insert(None, style);
    let keys = (0..children)
        .map(|i| {
            let height = if edit == Some(i) { 5. } else { 2. };
            tree.insert(Some(root), sized(10. + (i % 7) as f32, height))
        })
        .collect();
    (tree, root, keys)
}

#[test]
fn painted_button_incremental_layout_equals_fresh() {
    for count in [8, 64] {
        for edit in [0, count / 2, count - 1] {
            let (tree, root, keys) = button(count, None);
            let mut job = session(tree);
            run(&mut job, root, 500, 8);
            assert_eq!(
                job.write(move |tree| {
                    tree.set_style(keys[edit as usize], sized(10. + (edit % 7) as f32, 5.));
                }),
                WriteDisposition::Applied
            );
            let got = run(&mut job, root, 500, 8).root;

            let (mut tree, fresh_root, fresh_keys) = button(count, Some(edit));
            tree.begin_turn();
            tree.touch(fresh_keys[edit as usize]);
            let mut fresh = session(tree);
            let expected = run(&mut fresh, fresh_root, 500, 128).root;
            assert_eq!(
                canonicalize_fragment_tree(job.arena(), got),
                canonicalize_fragment_tree(fresh.arena(), expected)
            );
        }
    }
}

#[cfg(debug_assertions)]
fn placements(job: &mut LayoutJob, root: NodeKey) -> u32 {
    job.start(root, space(500), Solver::Block).unwrap();
    let mut count = 0;
    loop {
        let mut budget = Budget::new(8);
        let poll = job.step(&mut budget);
        count += budget.layout_work.aligned_block_records;
        match poll {
            Poll::Done(_) => return count,
            Poll::Yielded => (),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
#[cfg(debug_assertions)]
fn painted_button_counts_each_translation_once_per_layout() {
    for children in [8, 64] {
        let start = std::time::Instant::now();
        let (tree, root, keys) = button(children, None);
        let mut job = session(tree);
        // A settled flow has one record to translate per child. An unchanged
        // offer translates none. A changed child may move all siblings.
        let law =
            |initial, cached, edited| initial == children && cached == 0 && edited == children;
        let initial = placements(&mut job, root);
        let cached = placements(&mut job, root);
        assert_eq!(
            job.write(move |tree| tree.set_style(keys[0], sized(10., 5.))),
            WriteDisposition::Applied
        );
        let edited = placements(&mut job, root);
        println!(
            "{children} children: {initial} initial, {cached} cached, {edited} after edit; {:?}",
            start.elapsed()
        );
        assert!(law(initial, cached, edited));

        // A second forced reflow repeats the translations for the same input.
        assert_eq!(
            job.write(move |tree| tree.touch(root)),
            WriteDisposition::Applied
        );
        let repeated = placements(&mut job, root);
        assert!(!law(initial, cached, edited + repeated));
    }
}

#[cfg(debug_assertions)]
mod fitted {
    use super::*;
    use exact_layout_block::{BlockFrame, ButtonFrame};

    /// A registry whose frame for `button` is a fitted button frame, which
    /// counts each frame it builds for another box (a question no cache
    /// answered); `repeat` is the excess-work seed: the button's frame is
    /// built twice over.
    fn fitted_registry(
        button: NodeKey,
        repeat: bool,
        built: std::rc::Rc<std::cell::Cell<u32>>,
    ) -> SolverRegistry {
        let base = registry();
        let (flex, grid) = (base.flex, base.grid);
        base.with_configured_factory(move |q| {
            let make =
                |kind: &QuestionKind| Box::new(BlockFrame::new(kind)) as Box<dyn SolverFrame>;
            // A flex or grid button is fitted around its own solver's frame.
            if q.node == button && matches!(q.solver, Solver::Flex | Solver::Grid) {
                let factory = if q.solver == Solver::Flex { flex } else { grid };
                let node = q.node;
                return Some(Ok(Box::new(ButtonFrame::new(&q.kind, true, move |kind| {
                    factory(node, kind)
                }))));
            }
            if q.solver != Solver::Block {
                return None;
            }
            if q.node != button {
                built.set(built.get() + 1);
                return Some(Ok(make(&q.kind)));
            }
            let frame: Box<dyn SolverFrame> = if repeat {
                Box::new(ButtonFrame::new(&q.kind, true, move |kind| {
                    Ok(Box::new(Twice {
                        again: Some(make(kind)),
                        frame: make(kind),
                    }) as Box<dyn SolverFrame>)
                }))
            } else {
                Box::new(ButtonFrame::new(&q.kind, true, move |kind| Ok(make(kind))))
            };
            Some(Ok(frame))
        })
    }

    /// Lays the box out once and discards it before answering: every pass
    /// asks each child twice.
    struct Twice {
        again: Option<Box<dyn SolverFrame>>,
        frame: Box<dyn SolverFrame>,
    }

    impl SolverFrame for Twice {
        fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
            if let Some(frame) = &mut self.again {
                return match frame.step(ctx, budget) {
                    FrameStep::Finish(answer) => {
                        if let FrameAnswer::Layout(id) = answer {
                            ctx.arena.release(id);
                        }
                        self.again = None;
                        FrameStep::Continue
                    }
                    step => step,
                };
            }
            self.frame.step(ctx, budget)
        }
    }

    #[derive(Clone, Debug)]
    enum Edit {
        Size(usize, f32),
        Padding(f32),
        Add,
        Remove(usize),
        /// The button's display: block, flex or grid.
        Display(Display),
    }

    struct Built {
        tree: SimpleTree,
        root: NodeKey,
        button: NodeKey,
        children: Vec<NodeKey>,
    }

    fn build(children: usize) -> Built {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        let mut style = block();
        style.padding = [1., 6., 1., 6.].map(LengthValue::Px);
        configure_button_content(&mut style).unwrap();
        let button = tree.insert(Some(root), style);
        let children = (0..children)
            .map(|i| tree.insert(Some(button), sized(10. + (i % 7) as f32 * 9., 2.)))
            .collect();
        Built {
            tree,
            root,
            button,
            children,
        }
    }

    fn apply(tree: &mut SimpleTree, button: NodeKey, children: &mut Vec<NodeKey>, edit: &Edit) {
        match edit {
            Edit::Size(at, width) => tree.set_style(children[*at], sized(*width, 3.)),
            Edit::Padding(left) => {
                let mut style = tree.style(button).clone();
                style.padding[3] = LengthValue::Px(*left);
                tree.set_style(button, style);
            }
            Edit::Add => children.push(tree.insert(Some(button), sized(77., 4.))),
            Edit::Remove(at) => tree.remove(children.remove(*at)),
            Edit::Display(display) => {
                let mut style = tree.style(button).clone();
                style.display = *display;
                style.align_content = AlignContent::Normal;
                configure_button_content(&mut style).unwrap();
                tree.set_style(button, style);
            }
        }
    }

    fn lay_out(job: &mut LayoutJob, root: NodeKey, width: i32) -> (FragmentId, u32) {
        job.start(root, space(width), Solver::Block).unwrap();
        let mut questions = 0;
        loop {
            let mut budget = Budget::new(64);
            let poll = job.step(&mut budget);
            questions += budget.layout_work.child_questions;
            match poll {
                Poll::Done(accepted) => return (accepted.root, questions),
                Poll::Yielded => (),
                other => panic!("{other:?}"),
            }
        }
    }

    fn law(children: usize, repeat: bool) -> [[u32; 2]; 3] {
        let Built {
            tree,
            root,
            button,
            children: keys,
        } = build(children);
        let built = std::rc::Rc::new(std::cell::Cell::new(0));
        let releases = LayoutReleases::default();
        let mut job = releases.job(1, 1, tree, fitted_registry(button, repeat, built.clone()));
        let count = |job: &mut LayoutJob| {
            let before = built.get();
            let (_, questions) = lay_out(job, root, 300);
            [built.get() - before, questions]
        };
        let cold = count(&mut job);
        let cached = count(&mut job);
        let last = *keys.last().unwrap();
        assert_eq!(
            job.write(move |tree| tree.set_style(last, sized(31., 3.))),
            WriteDisposition::Applied
        );
        let edited = count(&mut job);
        [cold, cached, edited]
    }

    /// The law: a fitted button's children are laid out at most three times
    /// each cold (the max-content pass, the min-content pass when that does
    /// not fit, and the fitted size), none on a cached layout, and after one
    /// child changes only that child, at most three times, while the fitted
    /// size holds (the button's own box is counted with its children). Each
    /// layout of the button asks each child at most three questions, answered
    /// or not from cache, and the root one. Seed: each pass of the button
    /// laid out twice.
    #[test]
    fn fitted_button_questions_are_bounded() {
        for count in [8, 64] {
            let start = std::time::Instant::now();
            let reading = law(count, false);
            println!(
                "{count} children: cold, cached, edited questions {reading:?} in {:?}",
                start.elapsed()
            );
            let n = count as u32;
            let admissible = |[cold, cached, edited]: [[u32; 2]; 3]| {
                cold[0] <= 3 * n + 1
                    && cached[0] == 0
                    && edited[0] <= 4
                    && [cold, cached, edited].iter().all(|r| r[1] <= 3 * n + 2)
            };
            assert!(admissible(reading), "{count}: {reading:?}");
            let seeded = law(count, true);
            assert!(
                !admissible(seeded),
                "the uncached passes are refused: {seeded:?}"
            );
        }
    }

    /// Generated edits: child sizes, the button's own padding, children added
    /// and removed, the container resized, a cancelled layout and the
    /// button's display (block, flex, grid); each
    /// edited layout equals a fresh layout of a tree built by the same edits.
    #[test]
    fn edited_fitted_buttons_equal_fresh_layouts() {
        let Built {
            tree,
            root,
            button,
            children,
        } = build(5);
        let built = std::rc::Rc::new(std::cell::Cell::new(0));
        let releases = LayoutReleases::default();
        let mut job = releases.job(1, 1, tree, fitted_registry(button, false, built.clone()));
        let shared = std::rc::Rc::new(std::cell::RefCell::new(children));
        let mut log = Vec::new();
        let mut width = 300;
        let mut state = 0x2545_f491_u32;
        let mut next = |below: u32| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) % below
        };
        let mut kinds = [0usize; 7];
        for _ in 0..90 {
            let kind = next(7) as usize;
            let count = shared.borrow().len();
            let at = next(count as u32) as usize;
            let edit = match kind {
                0 => Some(Edit::Size(at, 5. + next(90) as f32)),
                1 => Some(Edit::Padding(next(9) as f32)),
                2 if count < 9 => Some(Edit::Add),
                3 if count > 2 => Some(Edit::Remove(at)),
                4 => {
                    width = 40 + 30 * next(10) as i32;
                    None
                }
                5 => {
                    job.start(root, space(width + 3), Solver::Block).unwrap();
                    let _ = job.step(&mut Budget::new(4));
                    job.cancel();
                    None
                }
                6 => Some(Edit::Display(
                    [Display::Block, Display::Flex, Display::Grid][next(3) as usize],
                )),
                _ => continue,
            };
            kinds[kind] += 1;
            if let Some(edit) = edit {
                let (keys, applied) = (shared.clone(), edit.clone());
                assert_eq!(
                    job.write(move |tree| apply(tree, button, &mut keys.borrow_mut(), &applied)),
                    WriteDisposition::Applied
                );
                log.push(edit);
            }
            let (id, _) = lay_out(&mut job, root, width);
            let edited = canonicalize_fragment_tree(job.arena(), id);
            let Built {
                mut tree,
                mut children,
                ..
            } = build(5);
            for edit in &log {
                tree.begin_turn();
                apply(&mut tree, button, &mut children, edit);
            }
            let releases = LayoutReleases::default();
            let mut fresh = releases.job(1, 1, tree, fitted_registry(button, false, built.clone()));
            let (id, _) = lay_out(&mut fresh, root, width);
            assert_eq!(
                edited,
                canonicalize_fragment_tree(fresh.arena(), id),
                "edit kind {kind}"
            );
        }
        assert!(
            kinds.iter().all(|&n| n > 0),
            "each kind of edit ran: {kinds:?}"
        );
    }
}
