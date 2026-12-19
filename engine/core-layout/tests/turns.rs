//! The contract of LLP 1186 §3.1: the job is its driver's.
//!
//! - Every shape of turn the driver makes ends alike, polled a unit a call or run to
//!   its end (`shapes.rs`, at the job and at the driver).
//! - A job or a driver dropped where an operation returns unfinished leaks nothing, and
//!   its release owner frees it a bounded part a step (`drops.rs`; `lists.rs` for a list
//!   of children and a column that reads the rows that held).
//! - A call out of the driver's order is refused by name in a development build.
//! - Every public call has a place in this test (`census.rs`).
mod heap {
    //! A heap that counts what the thread holds, so that a test sees what it leaks.
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static HELD: Cell<isize> = const { Cell::new(0) };
        static FREED: Cell<usize> = const { Cell::new(0) };
        static ALLOCATED: Cell<usize> = const { Cell::new(0) };
    }
    thread_local! {
        static WATCH: Cell<([usize; 2], usize)> = const { Cell::new(([0; 2], 0)) };
    }

    fn record_size(bytes: usize) {
        let (sizes, count) = WATCH.get();
        if sizes.contains(&bytes) {
            WATCH.set((sizes, count + 1));
        }
    }

    pub fn allocations_of_sizes<T>(sizes: [usize; 2], f: impl FnOnce() -> T) -> (T, usize) {
        assert_eq!(WATCH.replace((sizes, 0)), ([0; 2], 0));
        let result = f();
        (result, WATCH.replace(([0; 2], 0)).1)
    }

    struct Counted;
    // Every call is the system's; the counts are the thread's own.
    unsafe impl GlobalAlloc for Counted {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            record_size(layout.size());
            HELD.set(HELD.get() + 1);
            ALLOCATED.set(ALLOCATED.get() + layout.size());
            System.alloc(layout)
        }
        unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
            HELD.set(HELD.get() - 1);
            FREED.set(FREED.get() + 1);
            System.dealloc(block, layout)
        }
        unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            record_size(size);
            ALLOCATED.set(ALLOCATED.get() + size);
            System.realloc(block, layout, size)
        }
    }
    #[global_allocator]
    static HEAP: Counted = Counted;

    /// The blocks the thread holds.
    pub fn held() -> isize {
        HELD.get()
    }
    /// The blocks `f` frees.
    pub fn freed<T>(f: impl FnOnce() -> T) -> (T, usize) {
        let before = FREED.get();
        let value = f();
        (value, FREED.get() - before)
    }

    pub fn allocated<T>(f: impl FnOnce() -> T) -> (T, usize) {
        let before = ALLOCATED.get();
        let value = f();
        (value, ALLOCATED.get() - before)
    }
}
#[path = "turns/census.rs"]
mod census;
#[path = "turns/drops.rs"]
mod drops;
#[path = "growth/fallback.rs"]
mod fallback;
#[path = "turns/lists.rs"]
mod lists;
#[path = "turns/page.rs"]
mod page;
#[path = "turns/shapes.rs"]
mod shapes;
#[path = "turns/stage.rs"]
mod stage;
#[allow(dead_code)]
#[path = "growth/worlds.rs"]
mod worlds;

use exact_layout::*;
use page::{rolled_back, space, Page};
use stage::Stage;
use worlds::{block, leaf, sized};

/// A turn opened by one that is not finished is refused, and so on for the others: each
/// message names the operation its caller left.
#[cfg(debug_assertions)]
mod out_of_order {
    use super::*;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    /// `call` is refused by a development build in exactly these words.
    fn refused(words: &str, call: impl FnOnce()) {
        let refusal = catch_unwind(AssertUnwindSafe(call)).expect_err("nothing refused the call");
        let said = refusal.downcast_ref::<String>().map(String::as_str);
        assert_eq!(said.or(refusal.downcast_ref().copied()), Some(words));
    }

    #[test]
    fn an_edit_inside_a_removal() {
        let mut page = Page::new();
        page.job.begin_txn();
        page.job.txn_remove_begin(page.wide);
        assert!(!page.job.txn_remove_step());
        let words = "`txn_set_style` before the removal is finished";
        refused(words, || page.restyle(7.));
    }

    #[test]
    fn a_plain_layout_inside_a_turn() {
        let mut page = Page::new();
        page.job.begin_txn();
        let (root, at, solver) = page.roots[0].clone();
        refused("`start` before the turn is finished", || {
            let _ = page.job.start(root, at, solver);
        });
    }

    #[test]
    fn a_commit_behind_a_dropped_revalidation() {
        let mut page = Page::new();
        page.job.begin_txn();
        page.restyle(7.);
        assert!(page.flush(1, 2).is_none());
        refused("`commit_txn` before the revalidation is finished", || {
            let _ = page.job.commit_txn(&mut Budget::new(1));
        });
    }

    #[test]
    fn a_rollback_inside_a_commit() {
        let mut page = Page::new();
        page.job.begin_txn();
        page.restyle(7.);
        page.flush(1, usize::MAX).unwrap().unwrap();
        assert!(!page.job.commit_txn(&mut Budget::new(1)));
        refused("`rollback_txn` before the commit is finished", || {
            let _ = page.job.rollback_txn(&mut Budget::new(1));
        });
    }

    /// An edit that changes something is a part of a turn: with none open it would leave
    /// the root's accepted answer standing over it.
    #[test]
    fn a_changing_edit_with_no_turn_open() {
        let mut page = Page::new();
        let started = page.job.start(page.plain, space(390), Solver::Block);
        started.unwrap();
        page::polled(&mut page.job, 1);
        refused("`txn_set_text` with no turn open", || {
            let spare = page.spare;
            page.job.txn_set_text(spare, "other".into());
        });
    }

    /// The driver's commit is not finished while it holds records of the turn, though
    /// the job's is.
    #[test]
    fn a_begin_behind_the_drivers_own_records() {
        use exact_core::layout_seam::LayoutDriver;
        let mut stage = Stage::new();
        stage.driver.begin();
        stage.edit(0);
        stage.flush(1);
        while stage.driver.state_text().contains("turn active true") {
            assert!(!stage.driver.commit_step(&mut Budget::new(1)));
        }
        refused("`begin` before the turn is finished", || {
            stage.driver.begin()
        });
    }

    #[test]
    fn a_flush_waits_for_the_drivers_text_edit() {
        use exact_core::layout_seam::LayoutDriver;
        let mut stage = Stage::new();
        stage.driver.begin();
        let text = "é".repeat(9000);
        assert!(!stage.driver.set_text(stage.texts[0], &text).unwrap());
        refused("`flush` before the set_text is finished", || {
            stage.flush(1);
        });
        while !stage.driver.set_text(stage.texts[0], &text).unwrap() {}
        stage.flush(1);
        while stage.driver.rollback().is_none() {}
    }

    /// The driver asserts the same of its own unmount, whose box is out of the job while
    /// its children are still to be made roots.
    #[test]
    fn an_edit_inside_a_drivers_unmount() {
        use exact_core::layout_seam::LayoutDriver;
        let mut stage = Stage::new();
        stage.driver.begin();
        for _ in 0..8 {
            assert!(!stage.driver.unmount(stage.wide).unwrap());
        }
        refused("`set_text` before the unmount is finished", || {
            let _ = stage.driver.set_text(stage.texts[0], "other");
        });
        refused(
            "`set_intrinsic_size` before the unmount is finished",
            || {
                let _ = stage
                    .driver
                    .set_intrinsic_size(stage.texts[0], Some((1., 2.)));
            },
        );
        refused("`set_table_span` before the unmount is finished", || {
            let _ = stage.driver.set_table_span(stage.texts[0], false, Some(2));
        });
    }
}

/// The driver keeps the records that undo its turn until the job has kept the turn, and
/// discards them 32 a charge, the call that finishes the commit among them.
#[test]
fn the_driver_discards_its_records_once_the_jobs_commit_has_finished() {
    use exact_core::layout_seam::LayoutDriver;
    let mut stage = Stage::new();
    stage.driver.begin();
    for at in 0..stage.texts.len() {
        stage.driver.set_text(stage.texts[at], "longer").unwrap();
    }
    stage.unmount(stage.wide);
    stage.flush(1);
    let count = |stage: &Stage| {
        let state = stage.driver.state_text();
        let open = state.lines().any(|l| l.starts_with("turn active true"));
        let line = state.lines().find(|l| l.contains(" releafed ")).unwrap();
        let undo = line.split(" undo ").nth(1).unwrap();
        let undo: usize = undo.split(' ').next().unwrap().parse().unwrap();
        (open, undo)
    };
    let (_, all) = count(&stage);
    assert!(all > 100, "the turn leaves {all} records");
    let (mut last, mut kept, mut discarding) = (all, 0, 0);
    let mut finished = false;
    while !finished {
        finished = stage.driver.commit_step(&mut Budget::new(1));
        let (open, undo) = count(&stage);
        if open {
            assert_eq!(undo, all, "a record is gone before the turn is kept");
            kept += 1;
        } else {
            assert!(last - undo <= 32, "{} records in one charge", last - undo);
            discarding += 1;
        }
        last = undo;
    }
    assert_eq!(last, 0, "a record outlives the turn");
    assert!(kept > 1 && discarding > 1, "{kept} {discarding}");
}

/// A shaping reply that arrives after a revalidation was dropped, and before its turn is
/// rolled back, is late: it resumes nothing, at whichever poll the revalidation stopped.
#[test]
fn a_reply_after_a_dropped_revalidation_is_late() {
    for polls in 0.. {
        let mut page = Page::new();
        let (ticket, input) = page.ask();
        let before = page.trees();
        page.job.begin_txn();
        page.restyle(7.);
        let answered = page.flush(1, polls).is_some();
        let reply = DeterministicShaper::default().shape(&input.request());
        let reply = page.job.deliver_shaping(ticket, Ok(reply));
        assert_eq!(reply, Err(Stale), "after {polls} polls");
        rolled_back(&mut page.job, 1);
        assert!(page.trees() == before);
        page.job.begin_txn();
        page.restyle(7.);
        page.flush(1, usize::MAX).unwrap().unwrap();
        if answered {
            assert!(polls > 100, "the revalidation takes {polls} polls");
            return;
        }
    }
}

/// With no turn open a box is marked by its key, and so is the text of one: the key of
/// an anonymous text names its box.
#[test]
fn an_anonymous_text_is_marked_with_no_turn_open() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, block());
    let flex = BoxStyle {
        display: Display::Flex,
        ..block()
    };
    let item = tree.insert(Some(root), flex);
    tree.set_text(item, "the words of a line".into());
    let mut job = LayoutReleases::default().into_job(1, 1, tree, page::solvers());
    let layout = |job: &mut LayoutJob| {
        job.start(root, space(390), Solver::Block).unwrap();
        page::polled(job, 1)
    };
    let first = layout(&mut job);
    assert!(job.tree().contains(item.anonymous_text()));
    job.mark_dirty(item.anonymous_text());
    assert!(layout(&mut job) == first);
    job.begin_txn();
    rolled_back(&mut job, 1);
    assert!(layout(&mut job) == first);
}

/// A leaf source posted again, and the absence of one, leaves the layout in flight: it
/// goes on at each of its unfinished returns and is accepted at the same poll.
#[test]
fn a_leaf_edit_that_changes_nothing_leaves_the_layout() {
    let run = |edited: bool| {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        let source = leaf(12);
        let measured = tree.insert(Some(root), block());
        let at = tree.epoch(measured);
        tree.set_measured_leaf(measured, at, Some(source.clone()))
            .unwrap();
        let bare = tree.insert(Some(root), sized(4., 4.));
        for _ in 0..20 {
            tree.insert(Some(root), sized(3., 4.));
        }
        let mut job = LayoutReleases::default().into_job(1, 1, tree, page::solvers());
        job.start(root, space(390), Solver::Block).unwrap();
        for polls in 1..10_000 {
            match job.step(&mut Budget::new(1)) {
                Poll::Done(accepted) => {
                    let tree = canonicalize_fragment_tree(job.arena(), accepted.root);
                    return (polls, job.consecutive_cancellations(), tree);
                }
                Poll::Refused(refusal) => panic!("{refusal:?}"),
                _ if edited => {
                    job.txn_set_leaf(measured, Some(source.clone()));
                    job.txn_set_leaf(bare, None);
                }
                _ => {}
            }
        }
        panic!("the layout does not end")
    };
    let (edited, alone) = (run(true), run(false));
    assert!(edited.0 > 20, "the layout takes {} polls", edited.0);
    assert!(edited == alone);
}

/// A turn begun while a layout is in flight cancels it, at each of its unfinished
/// returns, whether or not a write is queued behind it; another layout begun there is
/// refused and leaves it. The write waits out the turn and is applied by a poll after.
#[test]
fn a_turn_cancels_the_layout_in_flight_and_another_layout_does_not() {
    for writes in [0, 1] {
        let mut page = Page::new();
        let (start, before) = (page.plain, page.trees());
        for polls in 0.. {
            // Behind two cancellations a layout holds a write.
            for _ in 0..2 * writes {
                page.job.start(start, space(390), Solver::Block).unwrap();
                page.job.cancel();
            }
            page.job.start(start, space(390), Solver::Block).unwrap();
            let ended =
                (0..polls).any(|_| !matches!(page.job.step(&mut Budget::new(1)), Poll::Yielded));
            if ended {
                assert!(polls > 20, "the layout takes {polls} polls");
                break;
            }
            let another = page.job.start(page.text, space(390), Solver::Block);
            assert_eq!(another, Err(LayoutRefusal::Busy));
            for _ in 0..writes {
                let queued = page.job.write(|tree| {
                    tree.insert(None, sized(1., 1.));
                });
                assert_eq!(queued, WriteDisposition::Queued);
            }
            page.job.begin_txn();
            page.restyle(7.);
            page.flush(1, usize::MAX).unwrap().unwrap();
            rolled_back(&mut page.job, 1);
            assert!(page.trees() == before, "after {polls} polls");
            assert_eq!(page.job.queued_writes(), writes);
            while page.job.queued_writes() != 0 {
                assert!(matches!(page.job.step(&mut Budget::new(1)), Poll::Yielded));
            }
        }
    }
}

#[test]
fn sparse_marks_distinguish_generations_and_reuse_a_cleared_turn() {
    for size in [8_192u32, 65_536] {
        let mut marks = NodeMarks::default();
        let keys = (0..size).flat_map(|i| {
            [1, 2].map(move |generation| NodeKey {
                index: i.reverse_bits(),
                generation,
            })
        });
        for _ in 0..2 {
            for key in keys.clone() {
                assert!(marks.insert(key));
                assert!(marks.insert(key.anonymous_text()));
                assert!(!marks.insert(key));
            }
            for key in keys.clone() {
                assert!(marks.contains(&key));
                assert!(marks.contains(&key.anonymous_text()));
                assert!(!marks.contains(&NodeKey {
                    generation: 0,
                    ..key
                }));
            }
            assert_eq!(marks.len(), 4 * size as usize);
            marks.clear();
            assert!(marks.is_empty());
            assert!(keys.clone().all(|key| !marks.contains(&key)));
        }
    }
}

#[test]
fn css_whitespace_is_classified_across_byte_blocks() {
    for size in [131_072, 1_048_576] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        let mut blank: String = " \t\r\x0c\n".chars().cycle().take(size).collect();
        tree.set_text(root, blank.clone());
        assert!(!rendered_text(&tree, root));
        tree.set_text_style(
            root,
            TextStyle {
                white_space: WhiteSpace::PreLine,
                ..Default::default()
            },
        );
        assert!(rendered_text(&tree, root));
        blank = blank.replace('\n', " ");
        tree.set_text(root, blank.clone());
        assert!(!rendered_text(&tree, root));
        for offset in [0, 63, 64, size - 1] {
            let mut text = blank.clone();
            text.replace_range(offset..offset + 1, "\u{a0}");
            tree.set_text(root, text);
            assert!(rendered_text(&tree, root));
        }
    }
}

#[test]
fn a_wide_refusal_follows_source_order_and_rollback_restores_it() {
    for size in [8_192, 65_536] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        let children: Vec<_> = (0..size)
            .map(|_| tree.insert(Some(root), block()))
            .collect();
        let (first, last) = (children[0], children[size - 1]);
        let mut vertical = block();
        vertical.writing.mode = WritingMode::SidewaysRl;
        let mut keyword = block();
        keyword.size[0] = LengthValue::Keyword(SizeKeyword::Content);
        tree.set_style(first, keyword);
        tree.set_style(last, vertical);
        let mut job = LayoutReleases::default().into_job(1, 1, tree, page::solvers());
        let first_reason = LayoutRefusal::UnlinkedSolver(SizeKeyword::Content.name());
        assert_eq!(
            job.start(root, space(390), Solver::Block),
            Err(first_reason)
        );
        job.begin_txn();
        job.txn_reparent(last, root, 0);
        assert_eq!(job.tree().child_index(last), Some(0));
        assert_eq!(
            job.tree().check_subtree(root),
            Err(LayoutRefusal::UnsupportedWritingMode)
        );
        job.txn_remove_begin(last);
        while !job.txn_remove_step() {}
        assert_eq!(job.tree().check_subtree(root), Err(first_reason));
        while job.rollback_txn(&mut Budget::new(1)).is_none() {}
        assert_eq!(job.tree().children(root), children);
        for (i, &child) in children.iter().enumerate() {
            assert_eq!(job.tree().child_index(child), Some(i));
        }
        assert_eq!(
            job.start(root, space(390), Solver::Block),
            Err(first_reason)
        );
    }
}

#[test]
fn removing_a_table_yields_while_restoring_its_flattened_rows() {
    use exact_core::layout_seam::{LayoutDriver, LayoutKind};
    use exact_core::style_ir::ComputedStyle;

    let mut stage = Stage::new();
    stage.driver.begin();
    let style = ComputedStyle::default();
    let table = stage.mount(None, LayoutKind::Table, &style, "");
    let body = stage.mount(Some(table), LayoutKind::TableBody, &style, "");
    for _ in 0..32 {
        let row = stage.mount(Some(body), LayoutKind::TableRow, &style, "");
        stage.mount(Some(row), LayoutKind::TableCell, &style, "");
    }
    stage.flush(1);
    while !stage.driver.commit_step(&mut Budget::new(1)) {}
    let flattened = |stage: &Stage| {
        let (job, key) = stage.driver.solver_box(body).unwrap();
        job.tree().children(key).len()
    };
    assert_eq!(flattened(&stage), 0);
    stage.driver.begin();
    assert!(!stage.driver.unmount(table).unwrap());
    stage.unmount(table);
    assert_eq!(flattened(&stage), 32);
    while stage.driver.rollback_step(&mut Budget::new(1)).is_none() {}
    assert_eq!(flattened(&stage), 0);
}

#[test]
fn the_driver_restores_wide_child_order() {
    use exact_core::layout_seam::{LayoutDriver, LayoutKind};
    use exact_core::style_ir::ComputedStyle;
    use exact_core_layout::CoreLayoutDriver;

    for size in [8_192, 65_536] {
        let mut stage = Stage::new();
        let parent = stage.wide;
        stage.driver.begin();
        while stage.kids.len() < size {
            let child = stage.mount(
                Some(parent),
                LayoutKind::Container,
                &ComputedStyle::default(),
                "",
            );
            stage.kids.push(child);
        }
        let mut driver = stage.driver;
        while !driver.commit_step(&mut Budget::new(1)) {}
        let child = stage.kids[0];
        let expected: Vec<_> = stage
            .kids
            .iter()
            .map(|&slot| driver.solver_box(slot).unwrap().1)
            .collect();
        let assert_order = |driver: &CoreLayoutDriver, expected: &[NodeKey]| {
            let (job, key) = driver.solver_box(parent).unwrap();
            assert_eq!(job.tree().children(key), expected);
        };
        assert_order(&driver, &expected);

        driver.begin();
        while !driver.unmount(child).unwrap() {}
        assert_order(&driver, &expected[1..]);
        while driver.rollback_step(&mut Budget::new(1)).is_none() {}
        assert_order(&driver, &expected);

        driver.begin();
        driver.place_before(child, parent, None).unwrap();
        let mut moved = expected.clone();
        moved.rotate_left(1);
        assert_order(&driver, &moved);
        while driver.rollback_step(&mut Budget::new(1)).is_none() {}
        assert_order(&driver, &expected);
    }
}

#[test]
fn a_long_ascii_run_keeps_one_grapheme_table() {
    for scalars in [8192, 65_536] {
        let world = worlds::shifted(scalars);
        let mut job = LayoutReleases::default().into_job(1, 1, world.tree, page::solvers());
        job.start(world.roots[0], space(390), world.solver).unwrap();
        let bytes = (scalars + 1) * std::mem::size_of::<usize>();
        let start = std::time::Instant::now();
        let (tree, tables) =
            heap::allocations_of_sizes([bytes; 2], || page::polled(&mut job, u32::MAX));
        assert_eq!(
            tree.lines
                .iter()
                .flat_map(|lines| lines.iter())
                .map(|line| line.glyphs.len())
                .sum::<usize>(),
            scalars
        );
        // Plain ASCII needs one grapheme table and no line-break projection.
        // The advance prefix (f64) matches its size on 64-bit hosts. Both
        // trim tables (u32) match it on 32-bit hosts.
        let expected = if usize::BITS == 64 { 2 } else { 3 };
        assert_eq!(tables, expected, "{bytes}-byte allocations");
        println!(
            "{scalars} scalars, {tables} allocations of {bytes} bytes, {} ns",
            start.elapsed().as_nanos()
        );
    }
}

#[test]
fn set_text_runs_rolls_back_and_commits_whole() {
    use exact_core::{
        layout_seam::{LayoutDriver, LayoutKind, OwnedTextRun},
        style_ir::TextFace,
        CoreFault, SlotId,
    };
    let mut driver = Stage::new().driver;
    let slot = SlotId::initial(99);
    let style = exact_core::style_ir::ComputedStyle::default();
    driver.begin();
    while !driver
        .mount(slot, None, LayoutKind::Text, &style, "hello", None)
        .unwrap()
    {}
    while !driver.commit_step(&mut Budget::new(1)) {}
    let before = driver.state_text();

    let runs = vec![OwnedTextRun {
        text: "hello".into(),
        size: 20.,
        weight: 700,
        face: TextFace::default(),
        leading: None,
        letter_spacing: 0.,
        ..Default::default()
    }]
    .into_boxed_slice();
    driver.begin();
    driver.set_text_runs(slot, Some(runs.clone())).unwrap();
    assert_eq!(
        driver.set_text_runs(
            slot,
            Some(
                vec![OwnedTextRun {
                    text: "bad".into(),
                    size: 0.,
                    weight: 400,
                    face: TextFace::default(),
                    leading: None,
                    letter_spacing: 0.,
                    ..Default::default()
                }]
                .into_boxed_slice()
            )
        ),
        Err(CoreFault::MalformedStyle)
    );
    while driver.rollback_step(&mut Budget::new(1)).is_none() {}
    assert_eq!(driver.state_text(), before);

    driver.begin();
    driver.set_text_runs(slot, Some(runs)).unwrap();
    while !driver.commit_step(&mut Budget::new(1)) {}
    assert_ne!(driver.state_text(), before);
}

#[test]
fn isolated_rows_reuse_question_storage_after_rollback() {
    let mut page = Page::new();
    let rows = page.leaves.len();
    // Each row's child walk and a single ObservedEntry have the same size.
    // The second size also catches CacheOverflow on 64-bit hosts.
    let sizes = if usize::BITS == 64 {
        [16, 24]
    } else {
        [12, 16]
    };
    let mut previous = None;
    for units in [1, u32::MAX] {
        page.job.begin_txn();
        for &node in &page.leaves {
            page.job.txn_set_leaf(node, Some(leaf(13)));
        }
        let (result, allocations) =
            heap::allocations_of_sizes(sizes, || page.flush(units, usize::MAX).unwrap().unwrap());
        assert_eq!((result.full_roots, result.short_circuits), (0, rows as u32));
        println!("{allocations} allocations of {sizes:?} bytes for {rows} rows");
        assert!(
            allocations <= rows + 2,
            "{allocations} allocations for {rows} rows"
        );
        // Each attempt mints fresh fragment ids for the same geometry.
        let changes: Vec<_> = result
            .receipts
            .into_iter()
            .map(|(node, root, r)| (node, root, r.base_root, r.ops))
            .collect();
        assert_eq!(changes.len(), rows);
        if let Some(prior) = &previous {
            assert_eq!(&changes, prior);
        }
        previous = Some(changes);
        rolled_back(&mut page.job, units);
    }
}

#[test]
fn equal_measured_leaves_finish_before_the_receipt_walk() {
    let mut page = Page::new();
    let count = page.tall.len();
    for units in [1, u32::MAX] {
        for height in [16, 19, 16] {
            page.job.begin_txn();
            for &node in &page.tall {
                page.job
                    .txn_set_leaf(node, Some(worlds::leaf_of(12, height)));
            }
            if height == 16 {
                // Two polls per leaf plus three for the batch. A separate
                // receipt walk would cost another poll for every leaf.
                let result = page
                    .flush(units, 2 * count + 3)
                    .expect("unchanged leaves started receipt walks")
                    .unwrap();
                assert!(result.receipts.is_empty());
                assert_eq!(result.short_circuits, count as u32);
            } else {
                let result = page.flush(units, usize::MAX).unwrap().unwrap();
                assert!(result.receipts.iter().any(|(_, _, r)| !r.ops.is_empty()));
            }
            rolled_back(&mut page.job, units);
        }
    }
}

#[test]
fn replacing_a_leaf_keeps_its_first_line_with_the_source() {
    use exact_core::layout_seam::LayoutDriver;
    let mut stage = Stage::new();
    let before = stage.driver.state_text();
    let slot = stage.texts[0];
    let bytes = 3 * std::mem::size_of::<usize>();
    stage.driver.begin();
    stage.driver.set_text(slot, "warm the text edit").unwrap();
    let (_, cells) = heap::allocations_of_sizes([bytes; 2], || {
        for text in ["first replacement", "second replacement"] {
            assert!(stage.driver.set_text(slot, text).unwrap());
        }
    });
    assert_eq!(cells, 0, "separate first-line cells");
    stage.flush(1);
    while stage.driver.rollback_step(&mut Budget::new(1)).is_none() {}
    assert_eq!(stage.driver.state_text(), before);
}

#[test]
fn removing_rows_keeps_their_storage_through_rollback() {
    use exact_core::layout_seam::LayoutDriver;
    let mut stage = Stage::new();
    let before = stage.driver.state_text();
    stage.driver.begin();
    let mut children = stage.kids.clone().into_iter().rev();
    // Warm the turn's records, then remove siblings in the same order group.
    stage.unmount(children.next().unwrap());
    let mut freed = [0; 16];
    for count in &mut freed {
        *count = heap::freed(|| stage.unmount(children.next().unwrap())).1;
    }
    assert_eq!(freed, [0; 16], "temporary removal records");
    while stage.driver.rollback_step(&mut Budget::new(1)).is_none() {}
    assert_eq!(stage.driver.state_text(), before);
}

#[test]
fn adjacent_flex_buttons_reuse_only_finished_solver_storage() {
    use exact_core::{
        layout_seam::{LayoutDriver, LayoutKind},
        style_ir::{ComputedStyle, Display, StyleValue},
    };
    let mut stage = Stage::new();
    let before = stage.driver.state_text();
    let mut flex = ComputedStyle::default();
    flex.display = Display::Flex;
    flex.height = StyleValue::Length(48 * 64);
    for units in [1, u32::MAX] {
        stage.driver.begin();
        let mut buttons = Vec::new();
        for width in 100..116 {
            flex.width = StyleValue::Length(width * 64);
            let button = stage.mount(Some(stage.root), LayoutKind::ButtonBox, &flex, "");
            buttons.push((button, width));
            stage.mount(
                Some(button),
                LayoutKind::Text,
                &ComputedStyle::default(),
                "press",
            );
        }
        let bytes = std::mem::size_of::<exact_layout_flex::FlexFrame>();
        let (deltas, frames) = heap::allocations_of_sizes([bytes; 2], || stage.flush(units));
        assert!(deltas.len() >= 32);
        for (id, width) in buttons {
            let delta = deltas.iter().find(|d| d.id == id).unwrap();
            assert_eq!(delta.rect.width, width * 64);
        }
        while stage.driver.rollback_step(&mut Budget::new(1)).is_none() {}
        assert_eq!(stage.driver.state_text(), before);
        assert!(frames <= 1, "{frames} allocations for 16 sibling buttons");
    }
}

#[test]
fn direct_button_labels_check_their_scope_without_a_heap_stack() {
    let mut tree = SimpleTree::default();
    let plain = BoxStyle {
        display: Display::Block,
        ..BoxStyle::default()
    };
    let mut style = plain.clone();
    exact_layout_block::configure_button_content(&mut style).unwrap();
    let button = tree.insert(None, style);
    for _ in 0..16 {
        let child = tree.insert(Some(button), plain.clone());
        tree.set_text(child, "label".into());
    }
    let (result, bytes) =
        heap::allocated(|| exact_layout_block::check_button_contents(&tree, button));
    result.unwrap();
    assert_eq!(bytes, 0);
}
