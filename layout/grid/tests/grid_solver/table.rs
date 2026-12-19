use super::*;

#[test]
fn table_baselines_come_from_the_edge_rows_even_with_captions() {
    for budget in [1, u32::MAX] {
        let mut style = source(vec![length(30.)], vec![]);
        style.display = Display::Table;
        let (mut tree, root, items) = fixture(style, 4);
        for (item, display, height, align_self) in [
            (items[0], Display::Block, 16., AlignSelf::Auto),
            (items[1], Display::TableCell, 10., AlignSelf::Baseline),
            (items[2], Display::TableCell, 12., AlignSelf::Auto),
            (items[3], Display::Block, 14., AlignSelf::Auto),
        ] {
            tree.set_style(
                item,
                BoxStyle {
                    display,
                    size: [LengthValue::Auto, LengthValue::Px(height)],
                    align_self,
                    ..Default::default()
                },
            );
        }
        let mut solvers = registry();
        solvers.table = solvers.grid;
        let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
        let layout = |job: &mut LayoutJob| {
            job.start(root, ConstraintSpace::default(), Solver::Table)
                .unwrap();
            let (id, _, spent) = finish(job, budget);
            assert!(spent <= budget);
            job.arena().get(id)
        };
        let table = layout(&mut job);
        assert_eq!(table.size.height, px(52));
        assert_eq!(table.baselines.first, Some(px(23)));
        assert_eq!(table.baselines.last, Some(px(38)));

        let cell = items[2];
        for (alignment, last) in [
            (AlignSelf::Baseline, 33),
            (AlignSelf::Auto, 38),
            (AlignSelf::LastBaseline, 33),
        ] {
            let mut updated = job.tree().style(cell).clone();
            updated.align_self = alignment;
            assert_eq!(
                job.write(move |tree| tree.set_style(cell, updated)),
                WriteDisposition::Applied
            );
            let edited = layout(&mut job);
            assert_eq!(edited.size, table.size);
            assert_eq!(edited.baselines.first, Some(px(23)));
            assert_eq!(edited.baselines.last, Some(px(last)));
        }

        // Host tables represent cells as ordinary blocks and export grid baselines.
        assert_eq!(
            job.write(move |tree| {
                for cell in [items[1], items[2]] {
                    let mut style = tree.style(cell).clone();
                    style.display = Display::Block;
                    tree.set_style(cell, style);
                }
            }),
            WriteDisposition::Applied
        );
        let blocks = layout(&mut job);
        assert_eq!(blocks.size, table.size);
        assert_eq!(blocks.baselines.first, Some(px(7)));
        assert_eq!(blocks.baselines.last, Some(px(45)));
    }
}

fn grid_with_table(
    grid: BoxStyle,
    table: BoxStyle,
    cell: Option<[f32; 2]>,
    budget: u32,
) -> (LayoutSize, LayoutSize) {
    let (mut tree, root, items) = fixture(grid, 1);
    tree.set_style(items[0], table);
    if let Some(size) = cell {
        tree.insert(
            Some(items[0]),
            BoxStyle {
                size: size.map(LengthValue::Px),
                ..Default::default()
            },
        );
    }
    let mut solvers = registry();
    solvers.table = solvers.grid;
    let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
    let (id, _, _) = run(&mut job, root, budget);
    (job.arena().get(id).size, geometry(&job, id)[0].1)
}

fn check_grid_table(size: [f32; 2], row: GridTrackSize, table: BoxStyle, expected: [i32; 2]) {
    for budget in [1, u32::MAX] {
        let mut style = source(vec![GridTrackSize::Auto], vec![row.clone()]);
        style.size = size.map(LengthValue::Px);
        let (_, item) = grid_with_table(style, table.clone(), None, budget);
        assert_eq!([item.width, item.height], expected.map(px));
    }
}

#[test]
fn a_table_fits_the_offer_between_intrinsic_limits() {
    for width in [
        LengthValue::Auto,
        LengthValue::Keyword(SizeKeyword::FitContent),
    ] {
        for register in [register_grid, register_measured_grid] {
            for budget in [1, u32::MAX] {
                let mut solvers = registry();
                register(&mut solvers);
                solvers.table = solvers.grid;
                let mut style = source(vec![GridTrackSize::Auto], vec![]);
                style.display = Display::Table;
                style.size[0] = width;
                let (mut tree, root, cells) = fixture(style, 1);
                tree.set_text(cells[0], "four six".into());
                let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
                for (offer, expected) in [(24, 40), (60, 60), (120, 80), (24, 40)] {
                    let space = ConstraintSpace {
                        available: [Available::Definite(px(offer)), Available::MaxContent],
                        ..Default::default()
                    };
                    job.start(root, space, Solver::Table).unwrap();
                    let (id, _, spent) = finish(&mut job, budget);
                    assert!(spent <= budget);
                    assert_eq!(job.arena().get(id).size.width, px(expected), "{offer}");
                }
            }
        }
    }
}

#[test]
fn table_columns_can_require_more_than_the_specified_width_and_maximum() {
    for (display, solver, expected) in [
        (Display::Table, Solver::Table, 40),
        (Display::Grid, Solver::Grid, 24),
    ] {
        for budget in [1, u32::MAX] {
            let mut style = source(vec![GridTrackSize::Auto], vec![]);
            style.display = display;
            style.size[0] = LengthValue::Px(32.);
            style.max_size[0] = LengthValue::Px(24.);
            let (mut tree, root, children) = fixture(style, 1);
            tree.set_text(children[0], "four six".into());
            let mut solvers = registry();
            solvers.table = solvers.grid;
            let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
            job.start(root, ConstraintSpace::default(), solver).unwrap();
            let (id, _, _) = finish(&mut job, budget);
            assert_eq!(job.arena().get(id).size.width, px(expected));
            assert_eq!(geometry(&job, id)[0].1.width, px(40));
        }
    }
}

#[test]
fn a_table_can_report_its_content_range_before_or_after_width_constraints() {
    let mut style = source(vec![GridTrackSize::Auto], vec![]);
    style.display = Display::Table;
    style.size[0] = LengthValue::Px(65.);
    style.max_size[0] = LengthValue::Px(50.);
    let (mut tree, root, cells) = fixture(style, 1);
    tree.set_text(cells[0], "four six".into());
    for (ignore_preferred_inline_size, ignore_inline_bounds, expected) in [
        (false, false, [50, 50]),
        (false, true, [65, 65]),
        (true, false, [40, 50]),
        (true, true, [40, 80]),
    ] {
        let intrinsic = QuestionKind::Intrinsic(IntrinsicInput {
            ignore_preferred_inline_size,
            ignore_inline_bounds,
            ..Default::default()
        });
        let FrameAnswer::Intrinsic(sizes) =
            run_frame(&tree, root, intrinsic, &FragmentArena::default())
        else {
            panic!("expected a table width range");
        };
        assert_eq!([sizes.min_content, sizes.max_content], expected.map(px));
    }
}

#[test]
fn a_table_transfers_its_block_minimum_to_both_intrinsic_widths() {
    let mut style = source(vec![GridTrackSize::Auto], vec![]);
    style.display = Display::Table;
    style.aspect_ratio = Some(AspectRatio::new(2., 1.));
    style.min_size[1] = LengthValue::Px(40.);
    for budget in [1, u32::MAX] {
        let (mut tree, root, cells) = fixture(style.clone(), 1);
        tree.set_text(cells[0], "a bc".into());
        let intrinsic = QuestionKind::Intrinsic(IntrinsicInput::default());
        let sizes = run_frame(&tree, root, intrinsic, &FragmentArena::default());
        let FrameAnswer::Intrinsic(sizes) = sizes else {
            panic!("expected a table width range");
        };
        assert_eq!([sizes.min_content, sizes.max_content], [px(80); 2]);
        let mut solvers = registry();
        solvers.table = solvers.grid;
        let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
        for (fixed, expected) in [(None, 80), (Some(50), 50)] {
            let space = ConstraintSpace {
                available: [Available::Definite(px(60)), Available::MaxContent],
                fixed: [fixed.map(|width| (px(width), Definite(true))), None],
                ..Default::default()
            };
            job.start(root, space, Solver::Table).unwrap();
            let (id, _, _) = finish(&mut job, budget);
            let size = job.arena().get(id).size;
            assert_eq!([size.width, size.height], [px(expected), px(40)]);
            assert_eq!(geometry(&job, id)[0].1, size);
        }
    }
}

#[test]
fn an_explicit_intrinsic_table_width_uses_columns_before_the_block_minimum() {
    for keyword in [
        SizeKeyword::MinContent,
        SizeKeyword::MaxContent,
        SizeKeyword::FitContent,
    ] {
        let mut table = source(vec![GridTrackSize::Auto], vec![]);
        table.display = Display::Table;
        table.size[0] = LengthValue::Keyword(keyword);
        table.aspect_ratio = Some(AspectRatio::new(2., 1.));
        table.min_size[1] = LengthValue::Px(40.);
        for budget in [1, u32::MAX] {
            let (mut tree, root, cells) = fixture(table.clone(), 1);
            tree.set_style(
                cells[0],
                BoxStyle {
                    size: [8., 10.].map(LengthValue::Px),
                    ..Default::default()
                },
            );
            for (content_only, expected) in [(true, 8), (false, 80)] {
                let intrinsic = QuestionKind::Intrinsic(IntrinsicInput {
                    ignore_preferred_inline_size: content_only,
                    ignore_inline_bounds: content_only,
                    ..Default::default()
                });
                let FrameAnswer::Intrinsic(sizes) =
                    run_frame(&tree, root, intrinsic, &FragmentArena::default())
                else {
                    panic!("expected a table width range");
                };
                assert_eq!(sizes, MinMaxSizes::fixed(px(expected)));
            }
            let mut solvers = registry();
            solvers.table = solvers.grid;
            let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
            let space = ConstraintSpace {
                available: [Available::Definite(px(120)), Available::MaxContent],
                ..Default::default()
            };
            job.start(root, space, Solver::Table).unwrap();
            let (id, _, _) = finish(&mut job, budget);
            let size = job.arena().get(id).size;
            assert_eq!([size.width, size.height], [px(8), px(40)]);
        }
    }
}

#[test]
fn a_table_sizes_the_rows_from_its_used_width_and_keeps_their_minimums() {
    let auto = LengthValue::Auto;
    let forty = LengthValue::Px(40.);
    for (height, min, max, content, expected) in [
        (auto, forty, auto, 10, 55),
        (forty, auto, auto, 10, 40),
        (forty, auto, auto, 90, 90),
        (auto, auto, LengthValue::Px(4.), 10, 10),
    ] {
        for budget in [1, u32::MAX] {
            let mut style = source(vec![GridTrackSize::Auto], vec![]);
            style.display = Display::Table;
            style.aspect_ratio = Some(AspectRatio::new(2., 1.));
            style.size = [LengthValue::Px(60.), height];
            style.min_size[1] = min;
            style.max_size[1] = max;
            let (mut tree, root, cells) = fixture(style, 1);
            tree.set_text(cells[0], "abcdefghijk".into());
            tree.set_style(
                cells[0],
                BoxStyle {
                    size: [auto, LengthValue::Px(content as f32)],
                    ..Default::default()
                },
            );
            let mut solvers = registry();
            solvers.table = solvers.grid;
            let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
            job.start(root, ConstraintSpace::default(), Solver::Table)
                .unwrap();
            let (id, _, _) = finish(&mut job, budget);
            let size = job.arena().get(id).size;
            assert_eq!([size.width, size.height], [px(110), px(expected)]);
        }
    }
}

#[test]
fn outer_border_spacing_uses_room_inside_the_table_content_box() {
    for budget in [1, u32::MAX] {
        let mut style = source(vec![GridTrackSize::Auto], vec![]);
        style.display = Display::Table;
        style.box_sizing = BoxSizing::ContentBox;
        style.gap = [LengthValue::Px(1.), LengthValue::Px(3.)];
        style.padding = [LengthValue::Px(4.); 4];
        style.size = [LengthValue::Px(80.), LengthValue::Px(40.)];
        let (tree, root, _) = fixture(style, 1);
        let mut solvers = registry();
        solvers.table = solvers.grid;
        let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
        job.start(root, ConstraintSpace::default(), Solver::Table)
            .unwrap();
        let (id, _, _) = finish(&mut job, budget);
        let table = job.arena().get(id);
        assert_eq!([table.size.width, table.size.height], [px(88), px(48)]);
        assert_eq!(table.padding.top, px(4));
        let (origin, size) = geometry(&job, id)[0];
        assert_eq!(origin, point(5, 7));
        assert_eq!([size.width, size.height], [px(78), px(34)]);
    }
}

#[test]
fn automatic_table_columns_interpolate_then_share_excess_by_max_content() {
    let words = ["XX XX", "X X", "XXX"];
    for (width, content, expected) in [
        (55, words, [1280, 640, 1920]),
        (85, words, [2240, 1280, 1920]),
        (101, words, [2854, 1689, 1921]),
        (130, words, [3781, 2269, 2270]),
        (110, ["XX", "X", ""], [4693, 2346, 1]),
        (101, [""; 3], [2154, 2154, 2156]),
    ] {
        for budget in [1, u32::MAX] {
            let mut style = source(vec![GridTrackSize::Auto; 3], vec![]);
            style.display = Display::Table;
            style.size[0] = LengthValue::Px(width as f32);
            let (mut tree, root, cells) = fixture(style, 3);
            for (cell, text) in cells.into_iter().zip(content) {
                tree.set_text(cell, text.into());
            }
            let mut solvers = registry();
            solvers.table = solvers.grid;
            let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
            job.start(root, ConstraintSpace::default(), Solver::Table)
                .unwrap();
            let (id, _, _) = finish(&mut job, budget);
            let columns: Vec<_> = geometry(&job, id)
                .into_iter()
                .map(|(_, size)| size.width.raw())
                .collect();
            assert_eq!(columns, expected, "table width {width}, cells {content:?}");
        }
    }
}

#[test]
fn extra_table_height_follows_the_row_minimums() {
    for budget in [1, u32::MAX] {
        let mut style = source(vec![GridTrackSize::Auto], vec![]);
        style.display = Display::Table;
        style.gap = [LengthValue::Px(2.); 2];
        style.size[1] = LengthValue::Px(80.);
        let (mut tree, root, cells) = fixture(style, 2);
        for (cell, height) in cells.into_iter().zip([14., 32.]) {
            tree.set_style(
                cell,
                BoxStyle {
                    min_size: [LengthValue::Auto, LengthValue::Px(height)],
                    ..Default::default()
                },
            );
        }
        let mut solvers = registry();
        solvers.table = solvers.grid;
        let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
        job.start(root, ConstraintSpace::default(), Solver::Table)
            .unwrap();
        let (id, _, _) = finish(&mut job, budget);
        let rows = geometry(&job, id);
        assert_eq!(
            [rows[0].1.height.raw(), rows[1].1.height.raw()],
            [1441, 3295]
        );
        assert_eq!(rows[1].0.y, px(4) + rows[0].1.height);
    }
}

#[test]
fn a_ratio_table_accounts_for_the_row_during_column_review() {
    for (size, align_self, expected) in [
        ([20., 70.], AlignSelf::Normal, [35, 70]),
        ([20., 70.], AlignSelf::Start, [20, 40]),
        ([24., 32.], AlignSelf::Stretch, [24, 48]),
    ] {
        let table = BoxStyle {
            display: Display::Table,
            aspect_ratio: Some(AspectRatio::new(1., 2.)),
            align_self,
            ..Default::default()
        };
        check_grid_table(size, GridTrackSize::Auto, table, expected);
    }
}

#[test]
fn a_ratio_table_contributes_to_the_row_before_percent_height_resolves() {
    let auto = GridTrackSize::Auto;
    let definite = GridTrackSize::Length(LengthValue::Px(32.));
    for (row, align, percent, expected) in [
        (auto.clone(), AlignSelf::Normal, 1., [24, 48]),
        (auto.clone(), AlignSelf::Normal, 0.5, [12, 24]),
        (auto.clone(), AlignSelf::Stretch, 0.5, [24, 24]),
        (auto, AlignSelf::Start, 1., [16, 32]),
        (definite, AlignSelf::Normal, 1., [16, 32]),
    ] {
        let mut table = BoxStyle {
            display: Display::Table,
            aspect_ratio: Some(AspectRatio::new(1., 2.)),
            size: [LengthValue::Auto, LengthValue::Percent(percent)],
            ..Default::default()
        };
        table.grid_item.justify_self = GridAlignment::Standard(align);
        check_grid_table([24., 32.], row.clone(), table.clone(), expected);
        table.writing.mode = WritingMode::VerticalRl;
        table.size.swap(0, 1);
        check_grid_table([24., 32.], row, table, expected);
    }
}

#[test]
fn an_orthogonal_ratio_table_counts_its_margins_once_per_row_pass() {
    let mut table = BoxStyle {
        display: Display::Table,
        aspect_ratio: Some(AspectRatio::new(1., 2.)),
        size: [LengthValue::Percent(1.), LengthValue::Auto],
        margin: [LengthValue::Px(3.); 4],
        ..Default::default()
    };
    table.writing.mode = WritingMode::VerticalRl;
    check_grid_table([20., 70.], GridTrackSize::Auto, table, [38, 76]);
}

#[test]
fn a_ratio_table_uses_its_row_as_the_percentage_basis() {
    let mut table = BoxStyle {
        display: Display::Table,
        aspect_ratio: Some(AspectRatio::new(2., 1.)),
        size: [LengthValue::Auto, LengthValue::Percent(0.5)],
        ..Default::default()
    };
    table.grid_item.justify_self = GridAlignment::Standard(AlignSelf::Stretch);
    let row = GridTrackSize::Length(LengthValue::Px(32.));
    check_grid_table([17., 51.], row, table, [32, 16]);
}

#[test]
fn a_tall_cell_sets_the_row_before_the_table_resolves_its_percentage_height() {
    for budget in [1, u32::MAX] {
        let mut grid = source(vec![GridTrackSize::Auto], vec![GridTrackSize::Auto]);
        grid.size = [24., 32.].map(LengthValue::Px);
        let mut table = source(vec![GridTrackSize::Auto], vec![]);
        table.display = Display::Table;
        table.aspect_ratio = Some(AspectRatio::new(2., 1.));
        table.size[1] = LengthValue::Percent(1.);
        let (_, item) = grid_with_table(grid, table, Some([15., 45.]), budget);
        assert_eq!([item.width, item.height], [px(90), px(45)]);
    }
}

#[test]
fn the_column_review_keeps_the_cell_minimum_above_the_transferred_width() {
    for budget in [1, u32::MAX] {
        let mut grid = source(vec![GridTrackSize::Auto], vec![]);
        grid.size[0] = LengthValue::Keyword(SizeKeyword::MaxContent);
        let mut table = source(vec![GridTrackSize::Auto], vec![]);
        table.display = Display::Table;
        table.aspect_ratio = Some(AspectRatio::new(2., 1.));
        table.size[1] = LengthValue::Px(35.);
        table.max_size[0] = LengthValue::Px(50.);
        let (parent, item) = grid_with_table(grid, table, Some([110., 10.]), budget);
        assert_eq!([parent.width, item.width], [px(110); 2]);
    }
}
