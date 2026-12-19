use super::*;

#[test]
fn a_named_span_needs_an_anchor_to_count_matching_lines() {
    use GridLine::*;
    let (_, lines) = GridLineNames::split_template("[x] 30px [x] 40px [x] 50px").unwrap();
    for span in ["span 2 x", "span x 2", "2 x span", "x 2 span"] {
        assert_eq!(
            lines.resolve_pair(["1", span], 3, true),
            Ok([Line(1), Span(2)])
        );
        assert_eq!(
            lines.resolve_pair(["auto", span], 3, true),
            Ok([Auto, Span(1)])
        );
        assert_eq!(
            lines.resolve_pair([span, "span 3"], 3, true),
            Ok([Span(1), Auto])
        );
    }
}

#[test]
fn repeated_names_follow_the_count_before_collapse() {
    let mut style = source(vec![length(10.), length(10.)], vec![]);
    style.grid_container.auto_repeat[0] = Some(GridAutoRepeat {
        at: 1,
        tracks: vec![length(10.), length(20.)],
        fit: true,
    });
    style.gap[0] = LengthValue::Px(5.);
    let template = "10px [a] repeat(auto-fit, [a] 10px [b c] 20px [a]) repeat(1, [a] 10px [tail])";
    for (width, copies) in [(0, 1), (104, 1), (105, 2), (145, 3)] {
        let kind = QuestionKind::Layout(ConstraintSpace {
            fixed: [Some((px(width), Definite(true))), None],
            ..Default::default()
        });
        let count = auto_repeat_count(&style, 0, &kind, &CalcTable::default()).unwrap();
        assert_eq!(count, copies);
        let (sizes, names) = GridLineNames::split_repeated_template(template, count).unwrap();
        assert_eq!(sizes, "10px repeat(auto-fit, 10px 20px) repeat(1, 10px)");
        let last = 2 * copies as i32 + 2;
        assert_eq!(names.resolve("tail"), Ok(GridLine::Line(last + 1)));
        assert_eq!(
            names.resolve_nth("c", -1, 0, false),
            Ok(GridLine::Line(last - 1))
        );
        assert_eq!(
            names.resolve_nth("a", copies as i32 + 1, 0, false),
            Ok(GridLine::Line(last))
        );
        assert_eq!(
            names.resolve_nth("a", copies as i32 + 2, 0, true),
            Ok(GridLine::Line(last + 2))
        );
        assert_eq!(
            names.resolve_pair(["-2", "span b"], 0, true),
            Ok([GridLine::Line(-2), GridLine::Span(2)])
        );
    }
}

#[test]
fn repeat_names_reject_unbounded_or_nested_groups() {
    for template in [
        "repeat(0, [x] 1px)",
        "repeat(4096, [x] 1px) 1px",
        "repeat(auto-fit, [x] 1px) repeat(auto-fill, 1px)",
        "repeat(auto-fill, [x])",
        "repeat(2, repeat(2, [x] 1px))",
        "repeat(auto-fit, [span] 1px)",
        "repeat(2, [SpAn] 1px)",
        "repeat(2, [-] 1px)",
        "repeat(2, [-1] 1px)",
        "repeat(2, [default] 1px)",
        "repeat(2, [x] [y] 1px)",
        "repeat(2, minmax(1px, [x] 2px))",
    ] {
        assert_eq!(
            GridLineNames::split_repeated_template(template, 2).unwrap_err(),
            "grid-line",
            "{template}"
        );
    }
    let auto = "repeat(auto-fit, 1px [x])";
    for copies in [0, MAX_GRID_TRACKS + 1, usize::MAX] {
        assert!(GridLineNames::split_repeated_template(auto, copies).is_err());
    }
}

#[test]
fn intrinsic_auto_fill_counts_the_same_tracks_at_every_budget() {
    let intrinsic = GridTrackSize::MinMax(Box::new((length(40.), GridTrackSize::MaxContent)));
    for (maximum, track, width) in [
        (784., length(40.), 760),
        (200., length(40.), 200),
        (200., intrinsic, 200),
    ] {
        for budget in [1, u32::MAX] {
            let mut grid = source(vec![], vec![]);
            grid.size[0] = LengthValue::Keyword(SizeKeyword::FitContent);
            grid.max_size[0] = LengthValue::Px(maximum);
            grid.grid_container.auto_repeat[0] = Some(GridAutoRepeat {
                at: 0,
                tracks: vec![track.clone()],
                fit: false,
            });
            let (mut tree, root, items) = fixture(grid, 2);
            tree.set_text(items[0], "XXXXXX".into());
            tree.set_text(items[1], "X".into());
            let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
            let (id, _, spent) = run(&mut job, root, budget);
            assert!(spent <= budget);
            assert_eq!(job.arena().get(id).size.width, px(width));
            assert_eq!(geometry(&job, id)[1].0.y, px(0));
        }
    }
}
