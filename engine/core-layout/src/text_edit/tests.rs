use super::*;
use exact_core::layout_seam::{
    FontSize, MeasureFont, Measurement, SessionInputs, TextMeasurer, MONOSPACE,
};
use exact_core::style_ir::TypographyRows;
use exact_layout::LeafMetrics;
use std::task::Poll;

fn plain(size: FontSize) -> MeasureFont<'static> {
    MeasureFont {
        size,
        typography: None,
        runs: None,
    }
}

fn drive(text: &str, previous: Option<&DriverText>, grid: bool) -> (Option<DriverText>, usize) {
    let mut cursor = None::<TextEdit>;
    for polls in 1.. {
        let before = cursor
            .as_ref()
            .and_then(|edit| edit.copy.as_ref())
            .map(|copy| {
                let entries = copy.histogram.as_ref().map_or(0, |h| h.lengths.len());
                (copy.value.len(), entries)
            });
        let (bytes, entries) = before.unwrap_or_default();
        let next = TextEdit::poll(
            &mut cursor,
            "test",
            SlotId::initial(1),
            text,
            previous,
            grid,
        )
        .unwrap();
        match next {
            Poll::Pending => {
                let edit = cursor.as_ref().unwrap();
                if let Some(copy) = edit.copy.as_ref() {
                    assert!(copy.value.len() - bytes <= BYTES_PER_EDIT);
                    let collected = copy.histogram.as_ref().map_or(0, |h| h.lengths.len());
                    assert!(collected - entries <= 128);
                    if !grid {
                        assert!(copy.histogram.is_none());
                    }
                }
            }
            Poll::Ready(value) => {
                if let Some(value) = value.as_ref() {
                    assert!(value.len() - bytes <= BYTES_PER_EDIT);
                    assert!(value.summary_lengths().len() - entries <= 128);
                }
                return (value, polls);
            }
        }
    }
    unreachable!()
}

#[test]
fn copies_and_summarizes_at_most_one_part_per_edit_poll() {
    let source = TextSource::default();
    let font = font_size(LayoutKind::Text, &ComputedStyle::default());
    let mut previous = DriverText::default();
    for repeat in [2048, 16384, 2048] {
        let text = ("I\r\n日本語\n\n".repeat(repeat)) + "fin\n";
        let start = std::time::Instant::now();
        let (value, polls) = drive(&text, Some(&previous), true);
        let value = value.unwrap();
        assert_eq!(&*value, text);
        for width in [0, 12 * 64, 390 * 64, i32::MAX] {
            let measured = value.measure(&source, plain(font), width).unwrap().unwrap();
            assert_eq!(
                measured,
                MONOSPACE.receipt(&text, plain(font), width).unwrap().0
            );
        }
        println!(
            "{} bytes, {polls} polls, {} ns",
            text.len(),
            start.elapsed().as_nanos()
        );
        assert!((1 + text.len().div_ceil(BYTES_PER_EDIT)
            ..=1 + text.len().div_ceil(BYTES_PER_EDIT - 3))
            .contains(&polls));
        previous = value;
    }
}

#[test]
fn distinct_line_lengths_compact_in_parts_and_measure_as_the_grid() {
    let source = TextSource::default();
    let font = font_size(LayoutKind::Text, &ComputedStyle::default());
    for distinct in [175usize, 1400] {
        let text: String = (1..=distinct)
            .map(|len| format!("{}\n", "x".repeat(len)))
            .collect();
        let start = std::time::Instant::now();
        let (value, polls) = drive(&text, None, true);
        let value = value.unwrap();
        assert_eq!(value.summary_lengths().len(), distinct + 1);
        assert_eq!(
            polls,
            text.len().div_ceil(4096) + (distinct + 1).div_ceil(128)
        );
        for width in [0, 16 * 64, 390 * 64, i32::MAX] {
            assert_eq!(
                value.measure(&source, plain(font), width).unwrap().unwrap(),
                MONOSPACE.receipt(&text, plain(font), width).unwrap().0
            );
        }
        println!(
            "{distinct} distinct lengths, {polls} edit polls, {} ns",
            start.elapsed().as_nanos()
        );
    }
}

#[test]
fn a_linked_platform_measurer_keeps_no_grid_summary() {
    let mut inputs = SessionInputs::from(1);
    inputs.driver = Some(driver_all_without_inline);
    let replies = Rc::new(Cell::new(0));
    let seen = replies.clone();
    inputs.measure = Some(Rc::new(move |_| {
        seen.set(seen.get() + 1);
        [16., 16., 12.]
    }));
    let mut session = inputs.session();
    let text = "long line\n".repeat(4096);
    let slot = session
        .turn(|turn| {
            turn.layout_node(
                &text,
                None,
                LayoutKind::Text,
                Constraints::new(390 * 64, 640 * 64),
                Default::default(),
            )
        })
        .unwrap();
    let driver = (session.layout_driver().unwrap() as &dyn std::any::Any)
        .downcast_ref::<CoreLayoutDriver>()
        .unwrap();
    let source = driver.measurer.borrow();
    assert!(!source.uses_default_grid());
    assert!(replies.get() > 0);
    let kept = &driver.nodes.find(&slot_key(slot)).unwrap().text;
    assert_eq!(&**kept, text);
    assert!(kept.summary_lengths().is_empty());
    let (value, polls) = drive(&text, None, source.uses_default_grid());
    assert_eq!(polls, text.len().div_ceil(4096));
    assert!(value.unwrap().summary_lengths().is_empty());
}

#[test]
#[cfg(debug_assertions)]
fn a_pending_mount_guards_each_argument_before_advancing() {
    let mut driver = inspectable_driver();
    let id = SlotId::initial(1);
    let style = ComputedStyle::default();
    let mut changed = style.clone();
    changed.width = exact_core::style_ir::StyleValue::Length(64);
    let text = "x".repeat(5000);
    let space = Some(Constraints::new(390 * 64, 640 * 64));
    let kind = LayoutKind::Text;
    driver.begin();
    assert!(!driver.mount(id, None, kind, &style, &text, space).unwrap());
    for (parent, kind, style, space) in [
        (Some(SlotId::initial(2)), kind, &style, space),
        (None, LayoutKind::Container, &style, space),
        (None, kind, &changed, space),
        (None, kind, &style, None),
    ] {
        let denied = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            driver.mount(id, parent, kind, style, &text, space)
        }));
        let message = denied.unwrap_err();
        assert_eq!(
            message.downcast_ref::<&str>(),
            Some(&"pending mount arguments changed")
        );
        assert!(driver.solver_box(id).is_none());
    }
    while !driver.mount(id, None, kind, &style, &text, space).unwrap() {}
    assert!(driver.solver_box(id).is_some());
}

#[test]
fn multiline_fields_build_no_line_length_histogram() {
    let first = "first line\n".repeat(4096);
    let replacement = "replacement\nother length\n".repeat(2048);
    for kind in [
        LayoutKind::TextArea,
        LayoutKind::Field,
        LayoutKind::Text,
        LayoutKind::AbsentText,
    ] {
        let fields = matches!(kind, LayoutKind::TextArea | LayoutKind::Field);
        let mut driver = inspectable_driver();
        let id = SlotId::initial(1);
        let style = ComputedStyle::default();
        let constraints = Some(Constraints::new(390 * 64, 640 * 64));
        driver.begin();
        let check = |driver: &CoreLayoutDriver, expected: &str| {
            let text = &driver.nodes.find(&slot_key(id)).unwrap().text;
            assert_eq!(&**text, expected);
            assert_eq!(text.summary_lengths().is_empty(), fields);
        };
        let check_pending = |driver: &CoreLayoutDriver| {
            if let Some(copy) = &driver.text_edit.as_ref().unwrap().copy {
                assert_eq!(
                    copy.histogram.is_none(),
                    fields,
                    "{kind:?} has the wrong histogram"
                );
            }
        };
        while !driver
            .mount(id, None, kind, &style, &first, constraints)
            .unwrap()
        {
            check_pending(&driver);
        }
        check(&driver, &first);
        while !driver.set_text(id, &replacement).unwrap() {
            check_pending(&driver);
        }
        check(&driver, &replacement);
    }
}

#[test]
fn a_long_native_button_caption_only_copies_its_text() {
    for rows in [512, 4096] {
        caption_copy_and_promotion(rows);
    }
}

fn caption_copy_and_promotion(rows: usize) {
    let mut driver = inspectable_driver();
    let button = SlotId::initial(1);
    let caption = SlotId::initial(2);
    let style = ComputedStyle::default();
    let space = Some(Constraints::new(390 * 64, 640 * 64));
    let before = "long caption\n".repeat(rows);
    let after = before.clone() + "last line";
    driver.begin();
    assert!(driver
        .mount(button, None, LayoutKind::Button, &style, "", space)
        .unwrap());
    let start = std::time::Instant::now();
    for polls in 1.. {
        if driver
            .mount(
                caption,
                Some(button),
                LayoutKind::Text,
                &style,
                &before,
                None,
            )
            .unwrap()
        {
            assert_eq!(polls, before.len().div_ceil(BYTES_PER_EDIT));
            println!(
                "{} caption bytes, {polls} mount polls, {} ns",
                before.len(),
                start.elapsed().as_nanos()
            );
            break;
        }
    }
    let start = std::time::Instant::now();
    for polls in 1.. {
        if driver.set_text(caption, &after).unwrap() {
            assert_eq!(polls, after.len().div_ceil(BYTES_PER_EDIT));
            println!(
                "{} caption bytes, {polls} update polls, {} ns",
                after.len(),
                start.elapsed().as_nanos()
            );
            break;
        }
    }
    let meta = driver.nodes.find(&slot_key(caption)).unwrap();
    assert!(meta.is_caption);
    assert_eq!(&*meta.text, after);
    assert!(meta.text.summary_lengths().is_empty());

    use std::pin::pin;
    let source = TextSource::default();
    let slices = LayoutCheckpoints::default();
    let mut emit = |_| Ok(());
    {
        let mut flush = pin!(driver.flush_at(&source, &mut emit, &slices));
        loop {
            if let Poll::Ready(result) = slices.poll(flush.as_mut(), &mut Budget::new(u32::MAX)) {
                result.unwrap();
                break;
            }
        }
    }
    while !driver.commit() {}

    driver.begin();
    while !driver.unmount(button).unwrap() {}
    {
        let mut flush = pin!(driver.flush_at(&source, &mut emit, &slices));
        assert!(slices
            .poll(flush.as_mut(), &mut Budget::new(1))
            .is_pending());
    }
    while driver.rollback().is_none() {}
    let kept = driver.nodes.find(&slot_key(caption)).unwrap();
    assert!(kept.is_caption);
    assert_eq!(&*kept.text, after);
    assert!(kept.text.summary_lengths().is_empty());

    driver.begin();
    while !driver.unmount(button).unwrap() {}
    {
        let mut flush = pin!(driver.flush_at(&source, &mut emit, &slices));
        loop {
            if let Poll::Ready(result) = slices.poll(flush.as_mut(), &mut Budget::new(u32::MAX)) {
                result.unwrap();
                break;
            }
        }
    }
    let promoted = driver.nodes.find(&slot_key(caption)).unwrap();
    assert!(!promoted.is_caption);
    let font = font_size(LayoutKind::Text, &style);
    assert_eq!(
        promoted
            .text
            .measure(&source, plain(font), 390 * 64)
            .unwrap()
            .unwrap(),
        MONOSPACE.receipt(&after, plain(font), 390 * 64).unwrap().0,
    );
    while !driver.commit() {}
}

/// The hostless grid's typography combinations a styled leaf measures under: each
/// `white-space` keyword (2 is `nowrap`, 4 is `pre`), letter spacing of either sign and a
/// line clamp.
fn typographies() -> Vec<TypographyRows> {
    let mut all = Vec::new();
    for whitespace in 0..=5 {
        for spacing in [0., 1.5, -2.] {
            for clamp in [0, 3] {
                all.push(TypographyRows {
                    spacing: f32::to_bits(spacing),
                    clamp,
                    whitespace,
                    ..Default::default()
                });
            }
        }
    }
    all
}

/// A text of `bytes` bytes or just under with runs of spaces and tabs, trailing spaces,
/// CRLF and LF breaks, blank lines and wide characters.
fn styled_text(bytes: usize) -> String {
    let unit = "lorem  ipsum\tdolor \r\n\n  sit amet, 日本語  \nconsectetur\r\n";
    let text = unit.repeat(bytes.div_ceil(unit.len()));
    text[..text.floor_char_boundary(bytes)].into()
}

/// Every answer the selected typographic leaf gives over `text` at the widths it is
/// offered and its intrinsic sizes, beside the grid's answer over `reference`.
fn styled_answers(text: &DriverText, reference: &str) -> Vec<(LeafMetrics, LeafMetrics)> {
    use exact_layout::LayoutUnit;
    let font = font_size(LayoutKind::Text, &ComputedStyle::default());
    let source = Rc::new(RefCell::new(TextSource::default()));
    let mut answers = Vec::new();
    for rows in typographies() {
        let asked = Rc::new(Cell::new(0));
        let leaf = CoreLeaf::new(LayoutKind::Text, text.clone(), font, source.clone(), asked);
        let leaf = crate::leaf::styled(leaf, rows);
        let monospace = MONOSPACE.0;
        let grid = |width| {
            let font = MeasureFont {
                size: font,
                typography: Some(&rows),
                runs: None,
            };
            exact_core::layout_seam::GridMeasure::measure(&monospace, reference, font, width)
                .unwrap()
        };
        for width in [0, 7 * 64, 390 * 64, 1 << 24] {
            let got = leaf
                .measure([Some(LayoutUnit::from_raw(width)), None])
                .unwrap();
            let want = grid(width + 1);
            assert_eq!(got.size[0].raw(), width);
            answers.push((got, fixed(width, want)));
        }
        let got = leaf.measure([None, None]).unwrap();
        let (nat, min) = (grid(i32::MAX), grid(0));
        let mut want = fixed(nat.width, nat);
        want.contributions[0].min_content = LayoutUnit::from_raw(min.width.min(nat.width));
        answers.push((got, want));
    }
    answers
}

/// The metrics a measured text leaf reports for a grid measurement at a settled width.
fn fixed(width: i32, m: Measurement) -> LeafMetrics {
    use exact_layout::{LayoutUnit, MinMaxSizes};
    let u = LayoutUnit::from_raw;
    let mut out = LeafMetrics::fixed([u(width), u(m.height)]);
    out.baseline = Some(u(m.baseline).min(u(m.height)));
    out.contributions[0] = MinMaxSizes {
        min_content: u(width),
        max_content: u(width),
    };
    out.contributions[1] = MinMaxSizes {
        min_content: u(m.height),
        max_content: u(m.height),
    };
    out
}

/// The same summary over an empty string: a leaf that reads its string answers for "".
fn summary_only(text: &DriverText) -> DriverText {
    let data = text.summary().unwrap();
    DriverText::Summarized(Rc::new(TextData {
        value: String::new(),
        lengths: data.lengths.clone(),
        collapsed: data.collapsed,
    }))
}

#[test]
fn a_styled_leaf_at_the_product_limit_measures_from_its_summary() {
    // Cost law: one measurement visits each distinct line length once, never the string.
    // At 128 KiB and at the 1 MiB product limit the summary holds the same 5 entries.
    for bytes in [1 << 17, 1 << 20] {
        let text = styled_text(bytes);
        let (value, polls) = drive(&text, None, true);
        let value = value.unwrap();
        let data = value.summary().unwrap();
        assert_eq!(data.lengths.len(), 5);
        // One poll per part, shorter where a part would split a wide character, and one
        // that compacts the five entries.
        assert!((1 + text.len().div_ceil(BYTES_PER_EDIT)
            ..=1 + text.len().div_ceil(BYTES_PER_EDIT - 3))
            .contains(&polls));
        let start = std::time::Instant::now();
        let answers = styled_answers(&summary_only(&value), &text);
        assert_eq!(answers.len(), typographies().len() * 5);
        for (got, want) in &answers {
            assert_eq!(got, want);
        }
        assert_eq!(styled_answers(&value, &text), answers);
        println!(
            "{} bytes, {} styled answers from 5 entries, {} ns",
            text.len(),
            answers.len(),
            start.elapsed().as_nanos()
        );
    }
}

/// Seed: a leaf that discards the summary and measures its string is refused by the same
/// comparison, because the string it reads is not the text the summary describes.
#[test]
fn the_summary_check_refuses_a_leaf_that_reads_its_string() {
    let text = styled_text(1 << 17);
    let unsummarized = DriverText::Empty;
    let answers = styled_answers(&unsummarized, &text);
    // Every combination is refused: at least its intrinsic sizes differ.
    for each in answers.chunks(5) {
        assert!(each.iter().any(|(got, want)| got != want));
        assert_ne!(each[4].0, each[4].1);
    }
}
