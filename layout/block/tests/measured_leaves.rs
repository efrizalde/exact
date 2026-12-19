//! Measured leaves positioned, beside floats and in lines.
mod common;
use common::*;
use exact_layout::*;
use std::rc::Rc;

fn leaf_registry() -> SolverRegistry {
    let mut r = registry();
    r.register_measured_leaves();
    r
}

fn layout(tree: SimpleTree, root: NodeKey, width: i32) -> (LayoutSession, FragmentId) {
    let solver = match tree.style(root).display {
        Display::Flex => Solver::Flex,
        Display::Grid => Solver::Grid,
        _ => Solver::Block,
    };
    let mut job = LayoutReleases::default().into_job(1, 1, tree, leaf_registry());
    job.start(root, space(width), solver).unwrap();
    let id = finish(&mut job, 1).root;
    (job, id)
}

fn child_of(job: &LayoutJob, id: FragmentId, node: NodeKey) -> (LayoutPoint, LayoutSize) {
    let f = job.arena().get(id);
    let item = f
        .children
        .iter()
        .find(|c| job.arena().get(c.fragment).node == node)
        .expect("the child is placed");
    (item.offset, job.arena().get(item.fragment).size)
}

#[test]
fn ratio_only_leaf_uses_the_offer_or_transfers_a_definite_height() {
    let auto = LengthValue::Auto;
    let intrinsic = LengthValue::Keyword(SizeKeyword::MaxContent);
    for (display, size, margin, width, height) in [
        (Display::Block, [intrinsic, auto], 0., 240, 60),
        (Display::Block, [auto, intrinsic], 0., 240, 60),
        (
            Display::Block,
            [intrinsic, LengthValue::Px(30.)],
            0.,
            120,
            30,
        ),
        (Display::Flex, [auto, auto], 10., 220, 55),
    ] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, BoxStyle { display, ..block() });
        let leaf = tree.insert(
            Some(root),
            BoxStyle {
                size,
                margin: [LengthValue::Px(margin); 4],
                flex_shrink: 0.,
                leaf_sizing: LeafSizing::Replaced {
                    ratio_from_host: true,
                },
                ..block()
            },
        );
        let mut metrics = LeafMetrics::fixed([px(300), px(150)]);
        metrics.has_natural_size = false;
        metrics.ratio = Some(4.);
        tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(Rc::new(metrics)))
            .unwrap();
        let (job, id) = layout(tree, root, 240);
        let (_, size) = child_of(&job, id, leaf);
        assert_eq!(
            (size.width, size.height),
            (px(width), px(height)),
            "{display:?}"
        );
    }
}

/// A replaced box keeps its natural size between opposing insets; a
/// non-replaced box stretches between them (CSS Position 3 §5.1, §5.2).
#[test]
fn opposing_insets_stretch_only_a_non_replaced_leaf_by_default() {
    for (replaced, display) in [true, false]
        .into_iter()
        .flat_map(|r| [Display::Block, Display::Flex, Display::Grid].map(|d| (r, d)))
    {
        for (vertical, horizontal) in [(true, false), (false, true), (true, true)] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display,
                    position: Position::Relative,
                    ..sized(100., 100.)
                },
            );
            let zero = LengthValue::Px(0.);
            let mut style = BoxStyle {
                position: Position::Absolute,
                leaf_sizing: if replaced {
                    LeafSizing::Replaced {
                        ratio_from_host: false,
                    }
                } else {
                    LeafSizing::Intrinsic
                },
                ..block()
            };
            if vertical {
                (style.inset[0], style.inset[2]) = (zero, zero);
            }
            if horizontal {
                (style.inset[1], style.inset[3]) = (zero, zero);
            }
            let leaf = tree.insert(Some(root), style);
            let metrics = LeafMetrics::fixed([px(20), px(20)]);
            tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(Rc::new(metrics)))
                .unwrap();
            let (job, id) = layout(tree, root, 100);
            let (_, size) = child_of(&job, id, leaf);
            let stretched = |axis| if axis && !replaced { px(100) } else { px(20) };
            assert_eq!(
                (size.width, size.height),
                (stretched(horizontal), stretched(vertical)),
                "{display:?}: replaced {replaced}, vertical {vertical}, horizontal {horizontal}"
            );
        }
    }
}

#[test]
fn a_positioned_table_fits_its_cell_except_on_an_explicitly_stretched_axis() {
    let stretch = GridAlignment::Standard(AlignSelf::Stretch);
    let normal = GridAlignment::Standard(AlignSelf::Normal);
    for display in [Display::Block, Display::Flex, Display::Grid] {
        for (justify_self, align_self, expected) in [
            (normal, normal, [10, 20]),
            (stretch, normal, [30, 20]),
            (normal, stretch, [10, 30]),
            (stretch, stretch, [30, 30]),
        ] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display,
                    position: Position::Relative,
                    ..sized(40., 40.)
                },
            );
            let mut table = BoxStyle {
                display: Display::Table,
                position: Position::Absolute,
                inset: [LengthValue::Px(5.); 4],
                ..Default::default()
            };
            table.grid.columns.push(GridTrackSize::Auto);
            table.grid_item.justify_self = justify_self;
            table.grid_item.align_self = align_self;
            let table = tree.insert(Some(root), table);
            let cell = tree.insert(Some(table), block());
            let metrics = LeafMetrics::fixed([px(10), px(20)]);
            tree.set_measured_leaf(cell, tree.epoch(cell), Some(Rc::new(metrics)))
                .unwrap();
            let (job, id) = layout(tree, root, 40);
            let (at, size) = child_of(&job, id, table);
            assert_eq!([at.x, at.y], [px(5); 2]);
            assert_eq!([size.width, size.height], expected.map(px), "{display:?}");
        }
    }
}

#[test]
fn explicit_stretch_precedes_a_positioned_leafs_natural_ratio() {
    let stretch = GridAlignment::Standard(AlignSelf::Stretch);
    let normal = GridAlignment::Standard(AlignSelf::Normal);
    for display in [Display::Block, Display::Flex, Display::Grid] {
        for (justify_self, align_self, width, height) in [
            (normal, normal, 10, 10),
            (stretch, normal, 40, 40),
            (normal, stretch, 50, 50),
            (stretch, stretch, 40, 50),
        ] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display,
                    position: Position::Relative,
                    ..sized(60., 60.)
                },
            );
            let leaf = tree.insert(
                Some(root),
                BoxStyle {
                    position: Position::Absolute,
                    inset: [5., 10., 5., 10.].map(LengthValue::Px),
                    grid_item: GridItemStyle {
                        justify_self,
                        align_self,
                        ..Default::default()
                    },
                    leaf_sizing: LeafSizing::Replaced {
                        ratio_from_host: true,
                    },
                    ..block()
                },
            );
            let mut metrics = LeafMetrics::fixed([px(10), px(10)]);
            metrics.ratio = Some(1.);
            tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(Rc::new(metrics)))
                .unwrap();
            let (job, id) = layout(tree, root, 60);
            let (at, size) = child_of(&job, id, leaf);
            assert_eq!((at.x, at.y), (px(10), px(5)));
            assert_eq!(
                (size.width, size.height),
                (px(width), px(height)),
                "{display:?} {justify_self:?} {align_self:?}"
            );
        }
    }
}

/// A flex container's static rectangle bounds the fit-content offer of an
/// automatic-width absolute child, whichever box is its containing block
/// (CSS Flexbox 1 §4.1, CSS Position 3 §4).
#[test]
fn a_forwarded_static_rectangle_bounds_the_offer_in_every_containing_block() {
    for display in [Display::Block, Display::Grid, Display::Flex] {
        for direction in [Direction::Ltr, Direction::Rtl] {
            let writing = Writing {
                direction,
                ..Default::default()
            };
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display,
                    writing,
                    position: Position::Relative,
                    grid: GridStyle {
                        columns: vec![GridTrackSize::Length(LengthValue::Px(200.))],
                        rows: vec![],
                    },
                    justify_content: JustifyContent::Start,
                    align_items: AlignItems::Start,
                    ..sized(200., 100.)
                },
            );
            let mut row = sized(60., 20.);
            row.display = Display::Flex;
            row.writing = writing;
            row.justify_content = JustifyContent::FlexEnd;
            row.flex_shrink = 0.;
            // Start-aligned in its grid area; in block flow a box without
            // the alignment rules refuses an alignment by name.
            if display == Display::Grid {
                row.grid_item.justify_self = GridAlignment::Standard(AlignSelf::Start);
            }
            let flex = tree.insert(Some(root), row);
            let child = tree.insert(
                Some(flex),
                BoxStyle {
                    position: Position::Absolute,
                    writing,
                    ..block()
                },
            );
            tree.set_text(child, "ab ab ab ab ab ab ab ab ab ab".into());
            let mut constraint = space(200);
            constraint.writing = writing;
            let solver = match display {
                Display::Grid => Solver::Grid,
                Display::Flex => Solver::Flex,
                _ => Solver::Block,
            };
            let releases = LayoutReleases::default();
            let mut job = releases.job(1, 1, tree, leaf_registry());
            job.start(root, constraint, solver).unwrap();
            let id = finish(&mut job, 1).root;
            let (flex_at, _) = child_of(&job, id, flex);
            let (at, size) = child_of(&job, id, child);
            assert_eq!(size.width, px(60), "{display:?} {direction:?}");
            assert_eq!(at.x, flex_at.x, "{display:?} {direction:?}");
        }
    }
}

fn leaf_metrics(min: i32, natural: i32) -> LeafMetrics {
    LeafMetrics {
        size: [px(natural), px(10)],
        has_natural_size: true,
        contributions: [
            MinMaxSizes {
                min_content: px(min),
                max_content: px(natural),
            },
            MinMaxSizes {
                min_content: px(10),
                max_content: px(10),
            },
        ],
        ratio: None,
        baseline: None,
    }
}

/// A measured block is an independent formatting context, so its used
/// border box must fit beside a float or move below it (CSS 2 §9.5).
#[test]
fn a_measured_block_never_overlaps_a_float() {
    for direction in [Direction::Ltr, Direction::Rtl] {
        for (natural, below) in [(80, true), (40, false), (30, false)] {
            let writing = Writing {
                direction,
                ..Default::default()
            };
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    writing,
                    ..sized(100., 100.)
                },
            );
            tree.insert(
                Some(root),
                BoxStyle {
                    float: FloatSide::InlineEnd,
                    writing,
                    ..sized(60., 30.)
                },
            );
            let leaf = tree.insert(Some(root), BoxStyle { writing, ..block() });
            let metrics = leaf_metrics(20, natural);
            tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(Rc::new(metrics)))
                .unwrap();
            let mut constraint = space(100);
            constraint.writing = writing;
            let releases = LayoutReleases::default();
            let mut job = releases.job(1, 1, tree, leaf_registry());
            job.start(root, constraint, Solver::Block).unwrap();
            let id = finish(&mut job, 1).root;
            let (at, size) = child_of(&job, id, leaf);
            let x = if direction == Direction::Rtl {
                100 - size.width.raw() / 64
            } else {
                0
            };
            let y = if below { 30 } else { 0 };
            assert_eq!((at.x, at.y), (px(x), px(y)), "{direction:?} {natural}");
            // Beside the float the border box stays inside the 40 px band.
            assert!(below || size.width <= px(40), "{direction:?} {natural}");
        }
    }
}

/// Relative positioning moves an inline measured leaf after its line is
/// laid out; its advance, the line and the paragraph stay (CSS 2 §9.4.3).
#[test]
fn a_relatively_positioned_inline_leaf_moves_after_line_layout() {
    for direction in [Direction::Ltr, Direction::Rtl] {
        let layout_with = |inset: [LengthValue; 4], position: Position| {
            let writing = Writing {
                direction,
                ..Default::default()
            };
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    writing,
                    ..sized(200., 100.)
                },
            );
            let text = tree.insert(Some(root), BoxStyle::default());
            tree.set_text(text, "ab".into());
            let leaf = tree.insert(
                Some(root),
                BoxStyle {
                    position,
                    inset,
                    writing,
                    ..Default::default()
                },
            );
            let metrics = LeafMetrics::fixed([px(60), px(40)]);
            tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(Rc::new(metrics)))
                .unwrap();
            let mut constraint = space(200);
            constraint.writing = writing;
            let releases = LayoutReleases::default();
            let mut job = releases.job(1, 1, tree, leaf_registry());
            job.start(root, constraint, Solver::Block).unwrap();
            let id = finish(&mut job, 1).root;
            let (at, _) = child_of(&job, id, leaf);
            let root = job.arena().get(id);
            let lines = line_summaries(job.arena(), &root);
            (at, lines, root.overflow)
        };
        let auto = LengthValue::Auto;
        let (static_at, static_lines, static_overflow) = layout_with([auto; 4], Position::Static);
        for (inset, dx, dy) in [
            ([px_f(5.), auto, auto, px_f(30.)], 30, 5),
            ([auto, px_f(30.), px_f(5.), auto], -30, -5),
        ] {
            let (at, lines, overflow) = layout_with(inset, Position::Relative);
            assert_eq!(
                (at.x - static_at.x, at.y - static_at.y),
                (px(dx), px(dy)),
                "{direction:?}"
            );
            assert_eq!(lines, static_lines, "{direction:?}");
            // The overflow follows the moved box.
            assert!(overflow.y <= at.y.min(static_overflow.y), "{direction:?}");
        }
    }
}

fn px_f(v: f32) -> LengthValue {
    LengthValue::Px(v)
}

/// A font edit leaves the measured leaf in its table while it awaits a new
/// post: the paragraph asks the leaf, which refuses as unavailable, and the
/// accepted layout stays until the host posts again.
#[test]
fn a_text_style_edit_keeps_an_inline_leaf_atomic_until_it_is_reposted() {
    for display in [Display::Inline, Display::Block] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, sized(200., 100.));
        let text = tree.insert(Some(root), BoxStyle::default());
        tree.set_text(text, "ab".into());
        let leaf = tree.insert(
            Some(root),
            BoxStyle {
                display,
                ..Default::default()
            },
        );
        let metrics = LeafMetrics::fixed([px(60), px(40)]);
        tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(Rc::new(metrics)))
            .unwrap();
        let releases = LayoutReleases::default();
        let mut job = releases.job(1, 1, tree, leaf_registry());
        job.start(root, space(200), Solver::Block).unwrap();
        let accepted = finish(&mut job, 1).root;
        let (before, size) = child_of(&job, accepted, leaf);
        assert_eq!(
            size,
            LayoutSize {
                width: px(60),
                height: px(40)
            }
        );
        assert_eq!(
            job.write(move |tree| {
                let mut style = tree.text_style(leaf).clone();
                style.font.size *= 2.;
                tree.set_text_style(leaf, style);
            }),
            WriteDisposition::Applied
        );
        assert!(job.tree().has_measured_leaf(leaf), "{display:?}");
        assert!(job.tree().measured_leaf(leaf).is_none());
        job.start(root, space(200), Solver::Block).unwrap();
        let refused = loop {
            match job.step(&mut Budget::new(64)) {
                Poll::Refused(reason) => break reason,
                Poll::Yielded => (),
                Poll::NeedsShaping(batch) => {
                    for (ticket, input) in batch.requests {
                        let shaped = DeterministicShaper::default().shape(&input.request());
                        job.deliver_shaping(ticket, Ok(shaped)).unwrap();
                    }
                }
                Poll::Done(_) => panic!("{display:?}: published without the leaf"),
            }
        };
        assert_eq!(refused, LayoutRefusal::Leaf(LeafFailure::Unavailable));
        assert_eq!(job.accepted_root(), Some(accepted));
        assert_eq!(
            job.write(move |tree| {
                let metrics = LeafMetrics::fixed([px(70), px(40)]);
                tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(Rc::new(metrics)))
                    .unwrap();
            }),
            WriteDisposition::Applied
        );
        job.start(root, space(200), Solver::Block).unwrap();
        let id = finish(&mut job, 1).root;
        let (after, size) = child_of(&job, id, leaf);
        assert_eq!((size.width, after.y), (px(70), before.y), "{display:?}");
    }
}

#[test]
fn measured_block_frame_recycle_preserves_export_all_oof() {
    let mut reg = SolverRegistry::new(
        exact_layout_block::block_factory_with_measured_leaves_and_alignment_exporting_oof,
    );
    reg.register_measured_leaves();

    let mut tree = SimpleTree::default();
    let root = tree.insert(None, block());
    for _ in 0..2 {
        let rel = tree.insert(
            Some(root),
            BoxStyle {
                position: Position::Relative,
                ..sized(100., 40.)
            },
        );
        tree.insert(
            Some(rel),
            BoxStyle {
                position: Position::Absolute,
                ..sized(10., 10.)
            },
        );
    }

    let mut job = LayoutReleases::default().into_job(1, 1, tree, reg);
    job.start(root, space(200), Solver::Block).unwrap();
    let root_id = finish(&mut job, 1).root;
    let root_f = job.arena().get(root_id);
    assert_eq!(root_f.children.len(), 2);
    assert_eq!(
        root_f.out_of_flow.len(),
        2,
        "both sibling relative boxes must export their absolute children through pooled frames"
    );
    for i in 0..2 {
        let box_id = root_f.children.get(i).unwrap().fragment;
        let box_f = job.arena().get(box_id);
        assert_eq!(
            box_f.children.len(),
            0,
            "box {i} must not position its absolute child locally"
        );
        assert_eq!(
            box_f.out_of_flow.len(),
            1,
            "box {i} must export its absolute child"
        );
    }
}

#[test]
fn a_replaced_grid_item_recomputes_its_contribution_after_a_row_edit() {
    use LengthValue::{Auto, Keyword, Px};
    let layout = |budget, warm| {
        let mut tree = SimpleTree::default();
        let grid = |row| BoxStyle {
            display: Display::Grid,
            grid: GridStyle {
                columns: vec![GridTrackSize::MaxContent, GridTrackSize::Length(Px(10.))],
                rows: vec![row],
            },
            ..sized(180., 100.)
        };
        let root = tree.insert(None, grid(GridTrackSize::Length(Px(100.))));
        let leaf = tree.insert(
            Some(root),
            BoxStyle {
                size: [Keyword(SizeKeyword::MaxContent), Auto],
                min_size: [Auto, Keyword(SizeKeyword::Stretch)],
                leaf_sizing: LeafSizing::Replaced {
                    ratio_from_host: true,
                },
                ..block()
            },
        );
        let mut metrics = LeafMetrics::fixed([px(60), px(40)]);
        metrics.ratio = Some(1.5);
        tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(Rc::new(metrics)))
            .unwrap();
        let next = tree.insert(Some(root), sized(10., 10.));
        let mut job = LayoutReleases::default().into_job(1, 1, tree, leaf_registry());
        let read = |job: &mut LayoutJob, width, column| {
            job.start(root, space(180), Solver::Grid).unwrap();
            let id = finish(job, budget).root;
            assert_eq!(child_of(job, id, leaf).1.width, px(width));
            assert_eq!(child_of(job, id, next).0.x, px(column));
            canonicalize_fragment_tree(job.arena(), id)
        };
        if warm {
            read(&mut job, 150, 150);
        }
        assert_eq!(
            job.write(move |tree| tree.set_style(root, grid(GridTrackSize::Length(Px(40.))))),
            WriteDisposition::Applied
        );
        if warm {
            read(&mut job, 60, 60);
        }
        assert_eq!(
            job.write(move |tree| tree.set_style(root, grid(GridTrackSize::Auto))),
            WriteDisposition::Applied
        );
        read(&mut job, 150, 60)
    };
    let fresh = layout(1, false);
    assert_eq!(layout(1, true), fresh);
    assert_eq!(layout(u32::MAX, true), fresh);
}
