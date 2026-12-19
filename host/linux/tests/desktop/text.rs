use super::*;
use exact_scene::text::{Paragraph, ResolvedStyle, TextRun};

#[test]
fn seeded_letter_spacing_fits_at_the_reported_width() {
    let font = Font {
        row: 36.,
        round: true,
        description: "Sans 10".into(),
    }
    .measurer();
    for spacing in [0.0, 0.8, 1., 2.5] {
        let style = ResolvedStyle {
            font_size: 12.,
            font_weight: 700,
            letter_spacing: spacing,
            ..ResolvedStyle::initial()
        };
        let runs = [TextRun::new("Matches", style)];
        let measure = |width| {
            font.measure(&Measurement {
                runs: &runs,
                paragraph: Paragraph::initial(style),
                width,
                height: AxisOffer::MaxContent,
                exclusions: &[],
                atoms: Default::default(),
            })
        };
        let natural = measure(AxisOffer::MaxContent);
        let roomy = measure(AxisOffer::Definite(300.));
        assert_eq!(roomy.width, natural.width);
        let offered = measure(AxisOffer::Definite(natural.width));
        assert_eq!(
            offered.height, natural.height,
            "spacing {spacing}, width {}",
            natural.width
        );
        assert!(measure(AxisOffer::Definite(natural.width / 2.)).height > natural.height);
    }
}

#[test]
fn seeded_label_measurements_follow_the_run_and_font_context() {
    let font = Font {
        row: 36.,
        round: true,
        description: "Sans 10".into(),
    }
    .prepare(&list_plan("list virtualized=true estimated-item-height=24"))
    .unwrap();
    let style = ResolvedStyle {
        font_size: 16.,
        ..ResolvedStyle::initial()
    };
    let runs = [TextRun::new("Résumé 中文", style)];
    let mut request = Measurement {
        runs: &runs,
        paragraph: Paragraph::initial(style),
        width: AxisOffer::MaxContent,
        height: AxisOffer::MaxContent,
        exclusions: &[],
        atoms: Default::default(),
    };
    let misses = Cell::new(0);
    let check = |m: &Measurement<'_>, hit: bool| {
        misses.set(0);
        let fresh = font.layout(m, 24.);
        let measured = font.label(m, || {
            misses.set(misses.get() + 1);
            fresh
        });
        assert_eq!(measured, fresh);
        assert_eq!(misses.get() == 0, hit, "unexpected reuse for {m:?}");
    };
    font.measure_field(&request);
    let labels = font.labels.as_ref().unwrap();
    assert!(labels.borrow().pages.iter().all(HashMap::is_empty));
    assert_eq!(font.measure(&request), font.layout(&request, 24.));
    check(&request, true);
    assert_eq!(
        font.measure_field(&request),
        font.layout(&request, font.row)
    );
    request.width = AxisOffer::MinContent;
    check(&request, false);
    check(&request, true);
    request.width = AxisOffer::Definite(45.);
    check(&request, false);
    check(&request, false);
    request.width = AxisOffer::MaxContent;
    check(&request, true);
    request.height = AxisOffer::Definite(24.);
    check(&request, false);
    request.height = AxisOffer::MaxContent;
    request.atoms.kinds = "a";
    check(&request, false);
    request.atoms = Default::default();
    request.exclusions = &[()];
    check(&request, false);
    request.exclusions = &[];
    let mut padded = runs.clone();
    padded[0].edges.start = 5.;
    request.runs = &padded;
    check(&request, false);
    request.runs = &runs;
    check(&request, true);
    font.context.changed();
    check(&request, false);
    check(&request, true);
    font.context.font_map().unwrap().changed();
    check(&request, false);
    check(&request, true);
    request.paragraph.line_clamp = 1;
    check(&request, false);
    let mut heavier = runs.clone();
    heavier[0].style.font_weight = 800;
    request.runs = &heavier;
    check(&request, false);
    check(&request, true);
    let split = [TextRun::new("Résumé ", style), TextRun::new("中文", style)];
    request.runs = &split;
    check(&request, false);
    check(&request, false);
    let long = [TextRun::new("é".repeat(65), style)];
    request.runs = &long;
    check(&request, false);
    check(&request, false);
    request.runs = &heavier;
    let row = |n| {
        let item = [TextRun::new(format!("Row {n}"), style)];
        check(
            &Measurement {
                runs: &item,
                ..request.clone()
            },
            false,
        );
    };
    row(0);
    row(1);
    {
        let cache = labels.borrow();
        let rows = &cache.pages[0];
        assert!(Rc::ptr_eq(&rows["Row 0"].key, &rows["Row 1"].key));
    }
    for n in 2..512 {
        row(n);
    }
    check(&request, true);
    for n in 512..1024 {
        row(n);
    }
    check(&request, false);
}

fn list_plan(container: &str) -> exact_plan::Plan {
    contract::compile(&format!(
        "component App:\n  view:\n    {container} height=96 width=120:\n      for i in [1, 2] key=i:\n        text(`Count ${{i}}`)\n"
    ))
    .unwrap()
}

#[test]
fn seeded_label_measurements_require_a_virtual_list() {
    let font = Font {
        row: 36.,
        round: true,
        description: "Sans 10".into(),
    };
    let style = ResolvedStyle::initial();
    let runs = [TextRun::new("Count 1", style)];
    let request = Measurement {
        runs: &runs,
        paragraph: Paragraph::initial(style),
        width: AxisOffer::MaxContent,
        height: AxisOffer::MaxContent,
        exclusions: &[],
        atoms: Default::default(),
    };
    for (container, reuse) in [
        ("scroll", false),
        ("list virtualized=false", false),
        ("list virtualized=true estimated-item-height=24", true),
    ] {
        let plan = list_plan(container);
        let worker = font.prepare(&plan).unwrap();
        assert_eq!(worker.labels.is_some(), reuse);
        let shaped = worker.measure(&request);
        let hit = Cell::new(true);
        assert_eq!(
            worker.label(&request, || {
                hit.set(false);
                shaped
            }),
            shaped
        );
        assert_eq!(hit.get(), reuse, "{container}");
    }
}

#[test]
fn seeded_text_projection_sizes_the_leaf_and_keeps_run_order() {
    let plan = contract::compile(
        r#"component App:
  view:
    column testId="group":
      text "Résumé   中文  au départ" testId="one"
      text "  terminus  " testId="two" white-space="pre"
"#,
    )
    .unwrap();
    let mut host: crate::Host = crate::Host::boot(plan, "/", (), (), (400, 180)).unwrap();
    host.frame().unwrap();
    let view = host.view();
    let read = |id| {
        let mut title = String::new();
        let styles = runs(
            view.snapshot,
            view.companion,
            Default::default(),
            host.find(id).unwrap(),
            &mut title,
        );
        (title, styles)
    };
    let (title, first) = read("one");
    assert_eq!(title, "Résumé 中文 au départ");
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].end as usize, title.len());
    assert_eq!(first.capacity(), 1);
    assert!(title.capacity() <= "Résumé   中文  au départ".len());

    let (suffix, second) = read("two");
    assert_eq!(suffix, "  terminus  ");
    let (both, together) = read("group");
    assert_eq!(both, "Résumé 中文 au départ  terminus");
    let mut last = second[0];
    last.end += first[0].end;
    assert!(together == [first[0], last]);
}
