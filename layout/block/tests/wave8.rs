//! Regression and seeded verification tests for LLP 1186.001 (Wave 8A, 8B, 8D):
//! fixed-width resize firewall, block bookmark resume + 4-condition margin-strut
//! early stop + `simple_inline` chunk-shared patch, placement-only style diffing +
//! rollback, O(1) float clearance + zero-relayout BFC expansion, normalized
//! `IntrinsicInput` caching, flex single-line definite-cross skip, and single-pass
//! non-destructive inline min/max intrinsics.
#![forbid(unsafe_code)]
mod common;
use common::{block, finish, px as u_px, registry, run, space};
use exact_layout::*;
use std::rc::Rc;

fn lpx(v: f32) -> LengthValue {
    LengthValue::Px(v)
}
fn lpct(v: f32) -> LengthValue {
    LengthValue::Percent(v)
}
fn u(v: i32) -> LayoutUnit {
    u_px(v)
}

struct FixedTextLeaf {
    chars: usize,
    line_h: i32,
}
impl MeasureLeaf for FixedTextLeaf {
    fn natural_block_is_final(&self) -> bool {
        true
    }
    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        let char_w = 8;
        let max_w = (self.chars as i32) * char_w;
        let min_w = char_w * 4;
        let used_w = known[0]
            .map_or(max_w, |w| (w.raw() / 64).max(min_w))
            .max(min_w);
        let lines = ((max_w + used_w - 1) / used_w).max(1);
        let h = lines * self.line_h;
        let nat_h = known[1].unwrap_or_else(|| u(h));
        let used_u = known[0].unwrap_or_else(|| u(max_w));
        Ok(LeafMetrics {
            size: [used_u, nat_h],
            has_natural_size: true,
            contributions: [
                MinMaxSizes {
                    min_content: u(min_w),
                    max_content: u(max_w),
                },
                MinMaxSizes {
                    min_content: nat_h,
                    max_content: nat_h,
                },
            ],
            ratio: None,
            baseline: Some(u(self.line_h - 4)),
        })
    }
}

#[derive(Clone, Copy, Debug)]
enum StretchItem {
    Empty,
    Container,
    Measured,
}

fn stretch_item_height(
    solver: Solver,
    item: StretchItem,
    align: AlignSelf,
    budget: u32,
    lengths: [LengthValue; 3],
) -> LayoutUnit {
    let [height, min, max] = lengths;
    let mut tree = SimpleTree::default();
    let mut parent = common::sized(100., 100.);
    if solver == Solver::Grid {
        parent.display = Display::Grid;
        parent.grid.columns = vec![GridTrackSize::Length(lpx(100.))];
        parent.grid.rows = vec![if max.is_stretch() {
            GridTrackSize::Length(lpx(100.))
        } else {
            GridTrackSize::Auto
        }];
    }
    let root = tree.insert(None, parent);
    let node = tree.insert(
        Some(root),
        BoxStyle {
            leaf_sizing: match item {
                StretchItem::Measured => LeafSizing::BlockText,
                _ => LeafSizing::Intrinsic,
            },
            align_self: align,
            size: [LengthValue::Auto, height],
            min_size: [LengthValue::Auto, min],
            max_size: [LengthValue::Auto, max],
            margin: [lpx(5.); 4],
            padding: [lpx(3.); 4],
            ..block()
        },
    );
    match item {
        StretchItem::Measured => tree
            .set_measured_leaf(
                node,
                tree.epoch(node),
                Some(Rc::new(FixedTextLeaf {
                    chars: 4,
                    line_h: 20,
                })),
            )
            .unwrap(),
        StretchItem::Container => {
            tree.insert(Some(node), common::sized(10., 10.));
        }
        StretchItem::Empty => {}
    }
    let mut job = new_session(tree);
    job.start(root, space(100), solver).unwrap();
    let id = finish(&mut job, budget).root;
    let child = job.arena().get(id).children.get(0).unwrap().fragment;
    job.arena().get(child).size.height
}

#[test]
fn stretch_sizes_and_limits_use_the_final_offer_at_both_budgets() {
    let stretch = LengthValue::Keyword(SizeKeyword::Stretch);
    let auto = LengthValue::Auto;
    for (solver, item) in [
        (Solver::Block, StretchItem::Measured),
        (Solver::Grid, StretchItem::Measured),
        (Solver::Grid, StretchItem::Container),
        (Solver::Grid, StretchItem::Empty),
    ] {
        for lengths in [
            [stretch, auto, auto],
            [auto, stretch, auto],
            [lpx(150.), auto, stretch],
            [auto, stretch, lpx(50.)],
        ] {
            for align in [AlignSelf::Start, AlignSelf::Stretch] {
                for budget in [1, u32::MAX] {
                    let height = stretch_item_height(solver, item, align, budget, lengths);
                    assert_eq!(
                        height,
                        u(90),
                        "{solver:?} {item:?} {lengths:?} {align:?} budget {budget}"
                    );
                }
            }
        }
    }
}

fn assert_same_box(fa: &Fragment, fb: &Fragment) {
    assert_eq!(fa.node, fb.node);
    assert_eq!(fa.size, fb.size, "size mismatch on {:?}", fa.node);
    assert_eq!(
        fa.overflow, fb.overflow,
        "overflow mismatch on {:?}",
        fa.node
    );
    assert_eq!(
        fa.baselines, fb.baselines,
        "baselines mismatch on {:?}",
        fa.node
    );
    assert_eq!(fa.scroll, fb.scroll);
    assert_eq!(fa.padding, fb.padding);
    assert_eq!(fa.border, fb.border);
    assert_eq!(fa.bfc_block_offset, fb.bfc_block_offset);
    assert_eq!(fa.self_collapsing, fb.self_collapsing);
    assert_eq!(fa.end_margin_strut, fb.end_margin_strut);
    assert_eq!(fa.proof, fb.proof);
    assert_eq!(fa.children.len(), fb.children.len());
}

fn assert_same_geometry(a: &FragmentArena, aid: FragmentId, b: &FragmentArena, bid: FragmentId) {
    let fa = a.get(aid);
    let fb = b.get(bid);
    assert_same_box(&fa, &fb);
    for i in 0..fa.children.len() {
        let ca = fa.children.get(i).unwrap();
        let cb = fb.children.get(i).unwrap();
        assert_eq!(ca.offset, cb.offset, "child {i} offset mismatch");
        assert_same_geometry(a, ca.fragment, b, cb.fragment);
    }
}

fn new_session(t: SimpleTree) -> LayoutSession {
    let mut r = registry();
    r.register_measured_leaves();
    LayoutReleases::default().into_job(1, 1, t, r)
}

fn run_solver(job: &mut LayoutJob, root: NodeKey, w: i32, solver: Solver) -> (FragmentId, u64) {
    let mut spent = 0u64;
    job.start(root, space(w), solver).unwrap();
    loop {
        let mut budget = Budget::new(u32::MAX);
        let poll = job.step(&mut budget);
        spent += u64::from(budget.spent);
        match poll {
            Poll::Done(a) => return (a.root, spent),
            Poll::Refused(e) => panic!("unexpected refusal: {e:?}"),
            Poll::Yielded => {}
            Poll::NeedsShaping(batch) => {
                for (ticket, input) in batch.requests {
                    let shaped = DeterministicShaper::default().shape(&input.request());
                    job.deliver_shaping(ticket, Ok(shaped)).unwrap();
                }
            }
        }
    }
}

fn txn_run(job: &mut LayoutJob, root: NodeKey, w: i32, solver: Solver) -> (FragmentId, u64) {
    let slices = LayoutCheckpoints::default();
    let roots = [(root, space(w), solver)];
    let mut spent = 0u64;
    {
        let mut fut = job.txn_revalidate_roots(&roots, &slices);
        loop {
            let mut budget = Budget::new(u32::MAX);
            let p = slices.poll(fut.as_mut(), &mut budget);
            spent += u64::from(budget.spent);
            if let std::task::Poll::Ready(res) = p {
                res.unwrap();
                break;
            }
        }
    }
    let id = job.accepted_root().expect("accepted root");
    (id, spent)
}

#[test]
fn an_edited_table_cell_changes_the_intrinsic_width_of_its_parent() {
    let leaf = |width| Rc::new(LeafMetrics::fixed([u(width), u(10)]));
    for (display, solver) in [
        (Display::Block, Solver::Block),
        (Display::Flex, Solver::Flex),
        (Display::Grid, Solver::Grid),
    ] {
        let build = |width| {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display,
                    size: [
                        LengthValue::Keyword(SizeKeyword::MaxContent),
                        LengthValue::Auto,
                    ],
                    ..block()
                },
            );
            let mut table = BoxStyle {
                display: Display::Table,
                size: [lpx(40.), LengthValue::Auto],
                ..block()
            };
            table.grid.columns.push(GridTrackSize::Auto);
            let table = tree.insert(Some(root), table);
            let cell = tree.insert(Some(table), block());
            tree.set_measured_leaf(cell, tree.epoch(cell), Some(leaf(width)))
                .unwrap();
            (new_session(tree), root, cell)
        };
        let (mut job, root, cell) = build(10);
        let (initial, _) = run_solver(&mut job, root, 200, solver);
        assert_eq!(job.arena().get(initial).size.width, u(40));
        for (width, expected) in [(110, 110), (15, 40)] {
            job.begin_txn();
            job.txn_set_leaf(cell, Some(leaf(width)));
            let (id, _) = txn_run(&mut job, root, 200, solver);
            while !job.commit_txn(&mut Budget::new(1)) {}
            assert_eq!(job.arena().get(id).size.width, u(expected), "{display:?}");
            let (mut fresh, root, _) = build(width);
            fresh.start(root, space(200), solver).unwrap();
            let other = finish(&mut fresh, 1).root;
            assert_same_geometry(job.arena(), id, fresh.arena(), other);
        }
    }
}

#[test]
fn the_fieldset_repositions_its_legend_when_only_text_alignment_changes() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, block());
    let legend = tree.insert(
        Some(root),
        BoxStyle {
            rendered_legend: true,
            ..common::sized(30., 10.)
        },
    );
    let mut job = new_session(tree);
    for (text_align, x) in [
        (TextAlign::Start, 0),
        (TextAlign::Center, 35),
        (TextAlign::Right, 70),
    ] {
        job.begin_txn();
        job.txn_set_text_style(
            legend,
            TextStyle {
                text_align,
                ..TextStyle::default()
            },
        );
        let (id, _) = txn_run(&mut job, root, 100, Solver::Block);
        assert_eq!(job.arena().get(id).children.get(0).unwrap().offset.x, u(x));
        while !job.commit_txn(&mut Budget::new(1)) {}
    }
}

#[test]
fn a_fieldset_patch_never_exports_baselines_from_an_unchanged_legend() {
    let build = |height| {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        let legend = tree.insert(
            Some(root),
            BoxStyle {
                rendered_legend: true,
                padding: [lpx(2.); 4],
                ..common::sized(40., 30.)
            },
        );
        tree.set_text(legend, "a".into());
        // Sixteen siblings allow a patch to reuse the unchanged prefix.
        let children: [_; 16] = std::array::from_fn(|i| {
            let h = if i == 4 { height } else { 10. };
            tree.insert(Some(root), common::sized(40., h))
        });
        (new_session(tree), root, children[4])
    };
    for budget in [1, u32::MAX] {
        let (mut job, root, target) = build(10.);
        let first = run(&mut job, root, 100, budget).root;
        assert_eq!(job.arena().get(first).baselines, Baselines::default());
        assert_eq!(
            job.write(move |tree| tree.set_style(target, common::sized(40., 20.))),
            WriteDisposition::Applied
        );
        let edited = run(&mut job, root, 100, budget).root;
        let (mut fresh, root, _) = build(20.);
        let cold = run(&mut fresh, root, 100, budget).root;
        assert_same_geometry(job.arena(), edited, fresh.arena(), cold);
    }
}

/// Wave 8A: Fixed-width resize firewall preserves the exact `FragmentId` of a
/// `width: 240px` sidebar containing percentage children across viewport resizes.
#[test]
fn fixed_width_resize_firewall_reuses_sidebar_across_viewports() {
    let mut t = SimpleTree::default();
    let root = t.insert(
        None,
        BoxStyle {
            display: Display::Flex,
            ..Default::default()
        },
    );
    let sidebar = t.insert(
        Some(root),
        BoxStyle {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            size: [lpx(240.0), LengthValue::Auto],
            flex_shrink: 0.0,
            ..Default::default()
        },
    );
    for _ in 0..8 {
        t.insert(
            Some(sidebar),
            BoxStyle {
                display: Display::Block,
                size: [lpct(50.0), lpx(24.0)],
                ..Default::default()
            },
        );
    }
    let main = t.insert(
        Some(root),
        BoxStyle {
            display: Display::Block,
            flex_grow: 1.0,
            ..Default::default()
        },
    );
    t.insert(
        Some(main),
        BoxStyle {
            display: Display::Block,
            size: [lpct(100.0), lpx(120.0)],
            ..Default::default()
        },
    );

    let mut job = new_session(t);
    let (r1, _) = run_solver(&mut job, root, 1200, Solver::Flex);
    let s1 = job
        .arena()
        .with(r1, |f| f.children.get(0).unwrap().fragment);
    assert_eq!(job.arena().with(s1, |f| f.node), sidebar);

    let (r2, _) = run_solver(&mut job, root, 900, Solver::Flex);
    let s2 = job
        .arena()
        .with(r2, |f| f.children.get(0).unwrap().fragment);
    assert_eq!(
        s1, s2,
        "fixed-width sidebar fragment must be reused across viewport resize"
    );

    let (r3, _) = run_solver(&mut job, root, 720, Solver::Flex);
    let s3 = job
        .arena()
        .with(r3, |f| f.children.get(0).unwrap().fragment);
    assert_eq!(s1, s3);
}

/// Wave 8D (D1): Block bookmark resume + 4-condition margin-strut early stop +
/// `simple_inline` chunk-shared patch match fresh cold layout canonically on
/// same-height edit, height-growing edit, and margin-changing edit.
#[test]
fn block_resume_and_simple_patch_match_fresh_and_bound_work() {
    let build = |chars_mid: usize, margin_mid: f32| {
        let mut t = SimpleTree::default();
        let root = t.insert(
            None,
            BoxStyle {
                display: Display::Block,
                padding: [lpx(16.0); 4],
                ..Default::default()
            },
        );
        let mut mid_wrap = NodeKey::default();
        let mut mid_leaf = NodeKey::default();
        for i in 0..80 {
            let mb = if i == 40 { margin_mid } else { 10.0 };
            let wrap = t.insert(
                Some(root),
                BoxStyle {
                    display: Display::Block,
                    padding: [lpx(8.0); 4],
                    margin: [lpx(6.0), lpx(0.0), lpx(mb), lpx(0.0)],
                    ..Default::default()
                },
            );
            let leaf = t.insert(
                Some(wrap),
                BoxStyle {
                    display: Display::Block,
                    leaf_sizing: LeafSizing::BlockText,
                    ..Default::default()
                },
            );
            let c = if i == 40 { chars_mid } else { 24 };
            let ep = t.epoch(leaf);
            t.set_measured_leaf(
                leaf,
                ep,
                Some(Rc::new(FixedTextLeaf {
                    chars: c,
                    line_h: 20,
                })),
            )
            .unwrap();
            if i == 40 {
                mid_wrap = wrap;
                mid_leaf = leaf;
            }
        }
        (new_session(t), root, mid_wrap, mid_leaf)
    };

    // 1. Transactional (Bookmark / Resume) path:
    let (mut tx, root, mid_wrap, mid_leaf) = build(24, 10.0);
    let (_, cold_charges) = txn_run(&mut tx, root, 600, Solver::Block);

    // 1a. Same-height edit -> early stop with O(1) work vs cold!
    tx.begin_txn();
    tx.txn_set_leaf(
        mid_leaf,
        Some(Rc::new(FixedTextLeaf {
            chars: 20,
            line_h: 20,
        })),
    );
    let (same_id, same_charges) = txn_run(&mut tx, root, 600, Solver::Block);
    while !tx.commit_txn(&mut Budget::new(u32::MAX)) {}
    let (mut fresh_same, fr, _, _) = build(20, 10.0);
    let (fresh_same_id, _) = run_solver(&mut fresh_same, fr, 600, Solver::Block);
    assert_same_geometry(tx.arena(), same_id, fresh_same.arena(), fresh_same_id);
    assert!(
        same_charges * 4 < cold_charges,
        "expected O(1) early stop on same-height block edit: same={same_charges} cold={cold_charges}"
    );

    // 1b. Height-growing edit -> slides tail without re-laying out tail children!
    tx.begin_txn();
    tx.txn_set_leaf(
        mid_leaf,
        Some(Rc::new(FixedTextLeaf {
            chars: 240,
            line_h: 20,
        })),
    );
    let (grow_id, _) = txn_run(&mut tx, root, 600, Solver::Block);
    while !tx.commit_txn(&mut Budget::new(u32::MAX)) {}
    let (mut fresh_grow, fr2, _, _) = build(240, 10.0);
    let (fresh_grow_id, _) = run_solver(&mut fresh_grow, fr2, 600, Solver::Block);
    assert_same_geometry(tx.arena(), grow_id, fresh_grow.arena(), fresh_grow_id);

    // 1c. Margin-changing edit (changes collapsed margin into non-BFC child #41!) -> exact match!
    tx.begin_txn();
    let mut new_wrap = tx.tree().style(mid_wrap).clone();
    new_wrap.margin[2] = lpx(28.0);
    tx.txn_set_style(mid_wrap, new_wrap);
    let (margin_id, _) = txn_run(&mut tx, root, 600, Solver::Block);
    while !tx.commit_txn(&mut Budget::new(u32::MAX)) {}
    let (mut fresh_m, fr3, _, _) = build(240, 28.0);
    let (fresh_m_id, _) = run_solver(&mut fresh_m, fr3, 600, Solver::Block);
    assert_same_geometry(tx.arena(), margin_id, fresh_m.arena(), fresh_m_id);

    // 2. Non-transactional (`EX` / `simple_inline` `try_patch_prev_block`) path:
    let (mut ex, eroot, _, eleaf) = build(24, 10.0);
    let _ = run_solver(&mut ex, eroot, 600, Solver::Block);
    let _ = ex.write(move |t| {
        let ep = t.epoch(eleaf);
        t.set_measured_leaf(
            eleaf,
            ep,
            Some(Rc::new(FixedTextLeaf {
                chars: 240,
                line_h: 20,
            })),
        )
        .unwrap();
    });
    let (ex_grow_id, _) = run_solver(&mut ex, eroot, 600, Solver::Block);
    assert_same_geometry(ex.arena(), ex_grow_id, fresh_grow.arena(), fresh_grow_id);
}

/// Wave 8D (D2): Placement-only inset edits on `position: relative` and
/// fixed-size `position: absolute` children keep the child's epoch unchanged,
/// reuse the child's cached `FragmentId` directly, match a fresh solve, and
/// roll back cleanly.
#[test]
fn placement_only_inset_edit_reuses_child_fragment_and_rolls_back() {
    let mut t = SimpleTree::default();
    let root = t.insert(
        None,
        BoxStyle {
            display: Display::Block,
            position: Position::Relative,
            size: [lpx(400.0), lpx(300.0)],
            ..Default::default()
        },
    );
    let rel_box = t.insert(
        Some(root),
        BoxStyle {
            display: Display::Flex,
            position: Position::Relative,
            inset: [lpx(10.0), LengthValue::Auto, LengthValue::Auto, lpx(12.0)],
            size: [lpx(160.0), lpx(60.0)],
            ..Default::default()
        },
    );
    for _ in 0..6 {
        t.insert(
            Some(rel_box),
            BoxStyle {
                display: Display::Block,
                size: [lpx(20.0), lpx(20.0)],
                ..Default::default()
            },
        );
    }
    let abs_box = t.insert(
        Some(root),
        BoxStyle {
            display: Display::Block,
            position: Position::Absolute,
            inset: [lpx(20.0), LengthValue::Auto, LengthValue::Auto, lpx(30.0)],
            size: [lpx(120.0), lpx(50.0)],
            ..Default::default()
        },
    );
    t.insert(
        Some(abs_box),
        BoxStyle {
            display: Display::Block,
            size: [lpx(40.0), lpx(20.0)],
            ..Default::default()
        },
    );

    let mut job = new_session(t);
    let (r0, _) = txn_run(&mut job, root, 400, Solver::Block);
    let rel_ep0 = job.tree().epoch(rel_box);
    let abs_ep0 = job.tree().epoch(abs_box);
    let rel_f0 = job
        .arena()
        .with(r0, |f| f.children.get(0).unwrap().fragment);
    let abs_f0 = job
        .arena()
        .with(r0, |f| f.children.get(1).unwrap().fragment);

    // Move both boxes via inset-only edits inside a transaction.
    job.begin_txn();
    let mut rel_s = job.tree().style(rel_box).clone();
    rel_s.inset = [lpx(25.0), LengthValue::Auto, LengthValue::Auto, lpx(40.0)];
    job.txn_set_style(rel_box, rel_s);
    let mut abs_s = job.tree().style(abs_box).clone();
    abs_s.inset = [lpx(80.0), LengthValue::Auto, LengthValue::Auto, lpx(90.0)];
    job.txn_set_style(abs_box, abs_s);

    assert_eq!(
        job.tree().epoch(rel_box),
        rel_ep0,
        "relative inset-only edit must not bump child epoch"
    );
    assert_eq!(
        job.tree().epoch(abs_box),
        abs_ep0,
        "fixed-size abspos inset-only edit must not bump child epoch"
    );

    let (r1, _) = txn_run(&mut job, root, 400, Solver::Block);
    let (rel_f1, rel_off1) = job.arena().with(r1, |f| {
        let p = f.children.get(0).unwrap();
        (p.fragment, p.offset)
    });
    let (abs_f1, abs_off1) = job.arena().with(r1, |f| {
        let p = f.children.get(1).unwrap();
        (p.fragment, p.offset)
    });
    assert_eq!(
        rel_f0, rel_f1,
        "relative box fragment must be reused verbatim"
    );
    assert_eq!(
        abs_f0, abs_f1,
        "fixed-size abspos box fragment must be reused verbatim"
    );
    assert_eq!(rel_off1, LayoutPoint { x: u(40), y: u(25) });
    assert_eq!(abs_off1, LayoutPoint { x: u(90), y: u(80) });

    // Roll back and confirm exact style restoration.
    let mut rb = Budget::new(u32::MAX);
    while job.rollback_txn(&mut rb).is_none() {}
    assert_eq!(job.tree().style(rel_box).inset[0], lpx(10.0));
    assert_eq!(job.tree().style(abs_box).inset[0], lpx(20.0));

    // Seeded counterexample: changing size alongside inset MUST bump child epoch!
    job.begin_txn();
    let mut abs_resized = job.tree().style(abs_box).clone();
    abs_resized.inset[0] = lpx(50.0);
    abs_resized.size[0] = lpx(150.0);
    job.txn_set_style(abs_box, abs_resized);
    assert_ne!(
        job.tree().epoch(abs_box),
        abs_ep0,
        "size change must invalidate child epoch"
    );
    let mut rb2 = Budget::new(u32::MAX);
    while job.rollback_txn(&mut rb2).is_none() {}
}

/// Wave 8D (D3): O(1) float clearance and zero-relayout BFC expansion beside floats
/// produce identical geometry under Budget::new(1) and unbounded budgets.
#[test]
fn float_clear_and_bfc_expansion_match_across_budgets() {
    let build = || {
        let mut t = SimpleTree::default();
        let root = t.insert(None, block());
        for i in 0..16 {
            t.insert(
                Some(root),
                BoxStyle {
                    display: Display::Block,
                    float: if i % 2 == 0 {
                        FloatSide::Left
                    } else {
                        FloatSide::Right
                    },
                    size: [lpx(60.0), lpx(20.0 + (i as f32) * 4.0)],
                    ..Default::default()
                },
            );
        }
        let bfc = t.insert(
            Some(root),
            BoxStyle {
                display: Display::Block,
                overflow: [Overflow::Hidden; 2],
                ..Default::default()
            },
        );
        t.insert(
            Some(bfc),
            BoxStyle {
                display: Display::Block,
                size: [LengthValue::Auto, lpx(90.0)],
                ..Default::default()
            },
        );
        t.insert(
            Some(root),
            BoxStyle {
                display: Display::Block,
                clear: ClearSide::Both,
                size: [LengthValue::Auto, lpx(30.0)],
                ..Default::default()
            },
        );
        (new_session(t), root)
    };

    let (mut j1, r1) = build();
    let a1 = run(&mut j1, r1, 400, u32::MAX);
    let (mut j2, r2) = build();
    let a2 = run(&mut j2, r2, 400, 1);
    assert_eq!(
        canonicalize_fragment_tree(j1.arena(), a1.root),
        canonicalize_fragment_tree(j2.arena(), a2.root),
    );
}

#[test]
fn a_column_measures_an_orthogonal_items_inline_basis_before_stretch() {
    let writing = Writing {
        mode: WritingMode::VerticalRl,
        ..Default::default()
    };
    let stretch = LengthValue::Keyword(SizeKeyword::Stretch);
    let auto = LengthValue::Auto;
    for (min, max, width) in [(stretch, auto, 190), (auto, stretch, 55)] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display: Display::Flex,
                    writing,
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Stretch,
                    ..common::sized(100., 200.)
                },
            );
            let item = tree.insert(
                Some(root),
                BoxStyle {
                    padding: [lpct(0.1); 4],
                    margin: [lpct(0.05); 4],
                    min_size: [min, auto],
                    max_size: [max, auto],
                    ..block()
                },
            );
            tree.insert(Some(item), common::sized(35., 20.));
            let mut job = new_session(tree);
            let mut offer = space(100);
            offer.writing = writing;
            job.start(root, offer, Solver::Flex).unwrap();
            let id = finish(&mut job, budget).root;
            let parent = job.arena().get(id);
            let child = parent.children.get(0).unwrap();
            let size = job.arena().get(child.fragment).size;
            assert_eq!((size.width, size.height), (u(width), u(90)));
            assert_eq!((child.offset.x, child.offset.y), (u(195 - width), u(5)));
        }
    }
}

/// Wave 8D (D4a): Single-pass non-destructive inline min/max intrinsics produce
/// exact results under Budget::new(1) for both pure text and mixed inline-block text.
#[test]
fn single_pass_inline_intrinsics_match_under_step_budget() {
    let build = |with_varying_atomic: bool| {
        let mut t = SimpleTree::default();
        let root = t.insert(
            None,
            BoxStyle {
                display: Display::Flex,
                ..Default::default()
            },
        );
        let item = t.insert(Some(root), block());
        t.set_text(item, "hello world from single pass intrinsic".into());
        if with_varying_atomic {
            let ib = t.insert(
                Some(item),
                BoxStyle {
                    display: Display::InlineBlock,
                    ..Default::default()
                },
            );
            t.set_text(ib, "two words".into());
        }
        (new_session(t), root)
    };
    for varying in [false, true] {
        let (mut j1, r1) = build(varying);
        j1.start(r1, space(300), Solver::Flex).unwrap();
        let a1 = finish(&mut j1, u32::MAX);
        let (mut j2, r2) = build(varying);
        j2.start(r2, space(300), Solver::Flex).unwrap();
        let a2 = finish(&mut j2, 1);
        assert_eq!(
            canonicalize_fragment_tree(j1.arena(), a1.root),
            canonicalize_fragment_tree(j2.arena(), a2.root),
        );
    }
}

#[test]
fn recycled_children_start_with_the_same_layout_work_as_appended_children() {
    fn mount(recycle: bool) -> u64 {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        if recycle {
            let slots: Vec<_> = (0..64).map(|_| tree.insert(Some(root), block())).collect();
            for slot in slots {
                tree.remove(slot);
            }
        }
        let mut job = new_session(tree);
        job.begin_txn();
        let mut children = Vec::new();
        for _ in 0..64 {
            let child = job.txn_insert(Some(root), common::sized(100., 10.));
            assert_eq!(child.generation != 0, recycle);
            children.push(child);
        }
        let (id, charges) = txn_run(&mut job, root, 600, Solver::Block);
        assert_eq!(job.arena().get(id).size.height, u(640));
        job.txn_set_style(children[12], common::sized(100., 30.));
        let (changed, _) = txn_run(&mut job, root, 600, Solver::Block);
        assert_eq!(job.arena().get(changed).size.height, u(660));
        while !job.commit_txn(&mut Budget::new(1)) {}
        job.begin_txn();
        job.txn_set_style(children[12], common::sized(100., 20.));
        let (edited, _) = txn_run(&mut job, root, 600, Solver::Block);
        assert_eq!(job.arena().get(edited).size.height, u(650));
        while job.rollback_txn(&mut Budget::new(1)).is_none() {}
        assert_eq!(job.accepted_root(), Some(changed));
        assert_eq!(job.tree().style(children[12]).size[1], lpx(30.));
        charges
    }
    let appended = mount(false);
    let recycled = mount(true);
    eprintln!("layout charges: appended {appended}, recycled {recycled}");
    assert_eq!(recycled, appended);
}

#[test]
fn a_flex_item_keeps_its_parent_for_intrinsic_sizing_on_later_edits() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        BoxStyle {
            display: Display::Flex,
            ..Default::default()
        },
    );
    let mut style = block();
    style
        .flex_item_keywords
        .set_preferred(0, Some(IntrinsicSizeKeyword::MinContent));
    let item = tree.insert(Some(root), style);
    tree.insert(Some(item), common::sized(40., 12.));
    let mut job = new_session(tree);
    let (before, _) = txn_run(&mut job, root, 600, Solver::Flex);
    assert_eq!(job.arena().get(before).size.height, u(12));
    job.begin_txn();
    job.txn_insert(Some(item), common::sized(60., 20.));
    let (id, _) = txn_run(&mut job, root, 600, Solver::Flex);
    assert_eq!(job.arena().get(id).size.height, u(32));
    while job.rollback_txn(&mut Budget::new(1)).is_none() {}
    assert_eq!(job.accepted_root(), Some(before));
}

#[test]
fn absolute_inset_reaches_the_containing_block_across_static_wrappers() {
    for (depth, position) in [
        (1, Position::Absolute),
        (3, Position::Absolute),
        (2, Position::Fixed),
    ] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(
            None,
            BoxStyle {
                display: Display::Block,
                position: Position::Relative,
                size: [lpx(400.), lpx(600.)],
                ..Default::default()
            },
        );
        let mut parent = root;
        for _ in 0..depth {
            parent = tree.insert(
                Some(parent),
                BoxStyle {
                    display: Display::Block,
                    size: [lpx(320.), lpx(400.)],
                    ..Default::default()
                },
            );
        }
        let overlay = tree.insert(
            Some(parent),
            BoxStyle {
                display: Display::Block,
                position,
                inset: [lpx(16.), LengthValue::Auto, LengthValue::Auto, lpx(8.)],
                size: [lpx(120.), lpx(44.)],
                ..Default::default()
            },
        );
        let mut job = new_session(tree);
        let check = |job: &mut LayoutJob, x, y| {
            let (answer, _) = txn_run(job, root, 400, Solver::Block);
            let fragment = job.arena().get(answer);
            let placed = fragment.children.get(1).unwrap();
            assert_eq!(job.arena().get(placed.fragment).node, overlay);
            assert_eq!(
                placed.offset,
                LayoutPoint { x: u(x), y: u(y) },
                "{position:?} beneath {depth} static ancestors"
            );
        };
        check(&mut job, 8, 16);
        for (x, y, rollback) in [(17, 63, true), (22, 40, false), (-14, 16, false)] {
            job.begin_txn();
            let mut style = job.tree().style(overlay).clone();
            style.inset[0] = lpx(y as f32);
            style.inset[3] = lpx(x as f32);
            job.txn_set_style(overlay, style);
            check(&mut job, x, y);
            let mut budget = Budget::new(u32::MAX);
            if rollback {
                while job.rollback_txn(&mut budget).is_none() {}
                check(&mut job, 8, 16);
            } else {
                while !job.commit_txn(&mut budget) {}
            }
        }
    }
}

#[test]
fn scrolling_block_reuses_fixed_rows_and_rebuilds_the_native_range() {
    check_scroll_rows(LengthValue::Auto);
    check_scroll_rows(lpct(1.));
}

fn check_scroll_rows(port_height: LengthValue) {
    let build = |relative: bool, chars: usize| {
        let mut tree = SimpleTree::default();
        let root = tree.insert(
            None,
            BoxStyle {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                ..Default::default()
            },
        );
        let port = tree.insert(
            Some(root),
            BoxStyle {
                overflow: [Overflow::Auto; 2],
                size: [LengthValue::Auto, port_height],
                flex_grow: 1.,
                flex_shrink: 1.,
                flex_basis: lpx(0.),
                min_size: [lpx(0.); 2],
                padding: [lpx(4.); 4],
                ..block()
            },
        );
        let leaf = tree.insert(
            Some(port),
            BoxStyle {
                leaf_sizing: LeafSizing::BlockText,
                ..block()
            },
        );
        tree.set_measured_leaf(
            leaf,
            tree.epoch(leaf),
            Some(Rc::new(FixedTextLeaf { chars, line_h: 20 })),
        )
        .unwrap();
        for i in 0..128 {
            let height = if relative && i == 80 {
                lpct(0.5)
            } else {
                lpx(12.)
            };
            tree.insert(
                Some(port),
                BoxStyle {
                    size: [LengthValue::Auto, height],
                    margin: [lpx(1.), lpx(0.), lpx(2.), lpx(0.)],
                    ..block()
                },
            );
        }
        (new_session(tree), root, leaf)
    };
    fn at(job: &mut LayoutJob, root: NodeKey, h: i32, units: u32) -> (FragmentId, u64) {
        let mut sp = space(320);
        sp.fixed = [Some((u(320), Definite(true))), Some((u(h), Definite(true)))];
        sp.available[1] = Available::Definite(u(h));
        let slices = LayoutCheckpoints::default();
        let roots = [(root, sp, Solver::Flex)];
        let mut spent = 0;
        {
            let mut fut = job.txn_revalidate_roots(&roots, &slices);
            loop {
                let mut b = Budget::new(units);
                let poll = slices.poll(fut.as_mut(), &mut b);
                spent += u64::from(b.spent);
                if let std::task::Poll::Ready(r) = poll {
                    r.unwrap();
                    break;
                }
                assert!(spent < 500_000);
            }
        }
        (job.accepted_root().unwrap(), spent)
    }
    for relative in [true, false] {
        let (mut job, root, leaf) = build(relative, 20);
        let (_, full) = at(&mut job, root, 2200, 256);
        let mut chars = 20;
        let mut worst = 0;
        for (h, edit, cancel) in [
            (440, None, false),
            (440, Some(21), false),
            (480, None, false),
            (2180, None, false),
            (400, Some(400), true),
            (460, None, false),
            (400, Some(300), false),
            (0, None, false),
            (2060, None, false),
        ] {
            job.begin_txn();
            if let Some(value) = edit {
                job.txn_set_leaf(
                    leaf,
                    Some(Rc::new(FixedTextLeaf {
                        chars: value,
                        line_h: 20,
                    })),
                );
            }
            let (got, cost) = at(&mut job, root, h, 7);
            let (mut fresh, other, _) = build(relative, edit.unwrap_or(chars));
            let (expected, _) = at(&mut fresh, other, h, u32::MAX);
            assert_same_geometry(job.arena(), got, fresh.arena(), expected);
            // A patched row or rollback can require a full pass first.
            if edit.is_none() && !matches!(h, 460 | 480) {
                worst = worst.max(cost);
            }
            if cancel {
                while job.rollback_txn(&mut Budget::new(1)).is_none() {}
            } else {
                chars = edit.unwrap_or(chars);
                while !job.commit_txn(&mut Budget::new(1)) {}
            }
        }
        if !relative {
            assert!(
                worst * 4 < full,
                "height change cost {worst}, initial layout {full}"
            );
        }
    }

    // The host can change either clearance without resizing the document.
    // Compare every placement, baseline and scroll range with a fresh layout.
    for relative in [false, true] {
        let (mut job, root, _) = build(relative, 20);
        let port = job.tree().children(root)[0];
        let (_, full) = at(&mut job, root, 440, 256);
        for (top, bottom, h, rollback) in [
            (106., 34., 440, false),
            (98., 34., 440, false),
            (47., 34., 2200, false),
            (47., 0., 440, true),
            (106., 0., 520, false),
            (106., 34., 520, false),
            (0., 0., 400, false),
        ] {
            let mut style = job.tree().style(port).clone();
            style.padding[0] = lpx(top);
            style.padding[2] = lpx(bottom);
            job.begin_txn();
            job.txn_set_style(port, style.clone());
            let (got, cost) = at(&mut job, root, h, 7);
            let (mut fresh, other, _) = build(relative, 20);
            fresh.begin_txn();
            fresh.txn_set_style(port, style);
            let (expected, _) = at(&mut fresh, other, h, u32::MAX);
            assert_same_geometry(job.arena(), got, fresh.arena(), expected);
            if !relative && (top == 98. || rollback) {
                assert!(
                    cost * 4 < full,
                    "padding change cost {cost}, initial layout {full}"
                );
            }
            if rollback {
                while job.rollback_txn(&mut Budget::new(1)).is_none() {}
            } else {
                while !job.commit_txn(&mut Budget::new(1)) {}
            }
        }
    }

    // A sidebar can trade space with the opposite edge as the title moves.
    // Reuse only the rows whose available width is unchanged.
    let (mut job, root, _) = build(false, 20);
    let port = job.tree().children(root)[0];
    let (_, full) = at(&mut job, root, 440, 256);
    for (left, right, top, reuse, rollback) in [
        (0., 84., 106., false, false),
        (84., 0., 106., true, false),
        (42., 42., 98., true, false),
        (0., 84., 98., true, false),
        (42.25, 41.75, 47., true, false),
        (84., 0., 106., true, true),
        // The discarded epoch cannot supply the next layout.
        (42., 42., 98., false, false),
        (84., 84., 47., false, false),
        (168., 0., 47., true, false),
        (0., 168.015625, 47., false, false),
        (168., 0.015625, 47., true, false),
    ] {
        let mut style = job.tree().style(port).clone();
        style.padding = [lpx(top), lpx(right), lpx(34.), lpx(left)];
        job.begin_txn();
        job.txn_set_style(port, style.clone());
        let (got, cost) = at(&mut job, root, 440, 7);
        let (mut fresh, other, _) = build(false, 20);
        fresh.begin_txn();
        fresh.txn_set_style(port, style);
        let (expected, _) = at(&mut fresh, other, 440, u32::MAX);
        assert_same_geometry(job.arena(), got, fresh.arena(), expected);
        if reuse {
            assert!(
                cost * 4 < full,
                "left {left} right {right} cost {cost}, initial {full}"
            );
        }
        if rollback {
            while job.rollback_txn(&mut Budget::new(1)).is_none() {}
        } else {
            while !job.commit_txn(&mut Budget::new(1)) {}
        }
    }

    // A simultaneous width or content edit must invalidate the old placements.
    for edit_text in [false, true] {
        let (mut job, root, leaf) = build(false, 20);
        let port = job.tree().children(root)[0];
        at(&mut job, root, 440, 256);
        job.begin_txn();
        let mut style = job.tree().style(port).clone();
        style.padding[0] = lpx(51.);
        if !edit_text {
            style.padding[1] = lpx(260.);
        }
        job.txn_set_style(port, style.clone());
        if edit_text {
            job.txn_set_leaf(
                leaf,
                Some(Rc::new(FixedTextLeaf {
                    chars: 400,
                    line_h: 20,
                })),
            );
        }
        let (got, _) = at(&mut job, root, 440, 7);
        let (mut fresh, other, _) = build(false, if edit_text { 400 } else { 20 });
        fresh.begin_txn();
        fresh.txn_set_style(port, style);
        let (expected, _) = at(&mut fresh, other, 440, u32::MAX);
        assert_same_geometry(job.arena(), got, fresh.arena(), expected);
    }

    // A newly relative row must see the latest height even if the previous
    // resize reused each of the old placements.
    let (mut job, root, _) = build(false, 20);
    at(&mut job, root, 2200, 256);
    job.begin_txn();
    at(&mut job, root, 450, 7);
    while !job.commit_txn(&mut Budget::new(1)) {}
    let port = job.tree().children(root)[0];
    let row = job.tree().children(port)[81];
    job.begin_txn();
    let mut style = job.tree().style(row).clone();
    style.size[1] = lpct(0.5);
    job.txn_set_style(row, style);
    let (got, _) = at(&mut job, root, 450, 7);
    let (mut fresh, other, _) = build(true, 20);
    let (expected, _) = at(&mut fresh, other, 450, u32::MAX);
    // A port can keep its place in the root and publish new contents independently.
    let page = job.arena().get(got);
    let other_page = fresh.arena().get(expected);
    assert_same_box(&page, &other_page);
    let placement = other_page.children.get(0).unwrap();
    assert_eq!(page.children.get(0).unwrap().offset, placement.offset);
    assert_same_geometry(
        job.arena(),
        job.accepted_fragment(port).unwrap(),
        fresh.arena(),
        placement.fragment,
    );
}
