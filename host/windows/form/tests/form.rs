use exact_windows_editor::{Document, Field};
use exact_windows_form::Form;

#[test]
fn seeded_stale_or_replayed_input_cannot_replace_the_name() {
    let mut form = Form::open((640, 480)).unwrap();
    let first = form.stage().unwrap();
    assert_eq!(first.fields.len(), 3);
    let name = first.fields[0].field;
    let code = first.fields[1].field;
    assert!(!first.fields[0].secure && first.fields[1].secure);
    assert_eq!(first.fields[0].label, "Display name");
    assert_eq!(first.fields[1].label, "Private demo code");
    let shown = first.revision;
    form.present(first.painted).unwrap();
    let mut doc = Document::new(name, shown, "").unwrap();
    let edit = doc.replace(0..0, "Mira 🦊").unwrap().unwrap();
    for field in [
        Field {
            session: name.session + 1,
            ..name
        },
        Field {
            generation: name.generation + 1,
            ..name
        },
        Field {
            node: u32::MAX,
            ..name
        },
    ] {
        let mut other = edit.clone();
        other.field = field;
        assert!(form.edit(other).is_err());
    }
    let mut future = edit.clone();
    future.displayed += 1;
    assert!(form.edit(future).is_err());
    form.edit(edit.clone()).unwrap();
    let second = form.stage().unwrap();
    assert!(second.labels.iter().any(|l| l.text == "Mira 🦊"));
    form.present(second.painted).unwrap();
    assert!(form.edit(edit).is_err());
    let mut hidden = Document::new(code, shown, "").unwrap();
    form.edit(hidden.replace(0..0, "synthetic-123").unwrap().unwrap())
        .unwrap();
    let final_page = form.stage().unwrap();
    assert!(final_page.labels.iter().any(|l| l.text == "Code entered"));
    assert!(final_page
        .labels
        .iter()
        .all(|l| !l.text.contains("synthetic")));
    assert_eq!(final_page.fields[1].field, code);
}

#[test]
fn seeded_cut_cannot_recombine_halves_of_different_emoji() {
    let mut form = Form::open((640, 480)).unwrap();
    let first = form.stage().unwrap();
    let mut name = Document::new(first.fields[0].field, first.revision, "").unwrap();
    form.present(first.painted).unwrap();
    form.edit(name.replace(0..0, "東🦊😀é").unwrap().unwrap())
        .unwrap();
    let page = form.stage().unwrap();
    form.present(page.painted).unwrap();
    let cut = name.replace(1..5, "").unwrap().unwrap();
    // The middle cut would leave a valid surrogate pair from two emoji.
    let reversed = std::ops::Range { start: 5, end: 1 };
    for range in [2..4, 1..4, 2..5, 6..7, 2..2, 4..4, reversed] {
        let mut bad = cut.clone();
        bad.replaced = range.clone();
        assert!(form.edit(bad).is_err(), "accepted {range:?}");
    }
    form.edit(cut).unwrap();
    let page = form.stage().unwrap();
    assert!(page.labels.iter().any(|l| l.text == "東é"));
}

#[test]
fn seeded_password_bytes_never_reach_the_background() {
    for length in [8, 64] {
        let mut form = Form::open((640, 480)).unwrap();
        let first = form.stage().unwrap();
        let field = first.fields[1].field;
        let mut doc = Document::new(field, first.revision, "").unwrap();
        form.present(first.painted).unwrap();
        form.edit(doc.replace(0..0, &"x".repeat(length)).unwrap().unwrap())
            .unwrap();
        let one = form.stage().unwrap();
        let ink = one.painted.frame.pixels.clone();
        form.present(one.painted).unwrap();
        form.edit(doc.replace(0..length, "q").unwrap().unwrap())
            .unwrap();
        let two = form.stage().unwrap();
        assert!(ink == two.painted.frame.pixels);
        assert!(two.labels.iter().any(|l| l.text == "Code entered"));
    }
}

#[test]
fn a_burst_across_focus_and_resize_settles_without_another_key() {
    let mut form = Form::open((640, 480)).unwrap();
    let first = form.stage().unwrap();
    let mut name = Document::new(first.fields[0].field, first.revision, "").unwrap();
    let mut code = Document::new(first.fields[1].field, first.revision, "").unwrap();
    form.present(first.painted).unwrap();
    for ch in ["A", "🦊", "B"] {
        let at = name.units();
        form.edit(name.replace(at..at, ch).unwrap().unwrap())
            .unwrap();
    }
    let change = code.replace(0..0, "ab").unwrap().unwrap();
    let mut outside = change.clone();
    outside.replaced = 1..1;
    assert!(form.edit(outside).is_err());
    form.edit(change).unwrap();
    form.resize((500, 460)).unwrap();
    let fix = name.replace(3..4, "C").unwrap().unwrap();
    let mut split = fix.clone();
    split.replaced = 2..3;
    assert!(form.edit(split).is_err());
    form.edit(fix).unwrap();
    for _ in 0..3 {
        let page = form.stage().unwrap();
        let frame = &page.painted.frame;
        assert!(page
            .fields
            .iter()
            .all(|f| f.area.x + f.area.w <= frame.width as i32));
        if !form.present(page.painted).unwrap() {
            assert_eq!(form.size(), (500, 460));
            assert!(page.labels.iter().any(|l| l.text == "A🦊C"));
            assert!(page.labels.iter().any(|l| l.text == "Code entered"));
            assert!(page.fields.iter().all(|f| f.area.x + f.area.w <= 500));
            return;
        }
    }
    panic!("the form did not settle");
}

#[test]
#[ignore = "measure Contract edits in an optimized build"]
fn engine_splice_cost() {
    for lines in [2048, 16384] {
        for near_end in [false, true] {
            let mut form = Form::open((640, 480)).unwrap();
            let page = form.stage().unwrap();
            let mut doc = Document::new(page.fields[2].field, page.revision, "").unwrap();
            form.present(page.painted).unwrap();
            let row = format!("{}🦊東\n", "a".repeat(56));
            assert_eq!(row.len(), 64);
            form.edit(doc.replace(0..0, &row.repeat(lines)).unwrap().unwrap())
                .unwrap();
            let page = form.stage().unwrap();
            form.present(page.painted).unwrap();
            let at = if near_end { doc.units() - 2 } else { 2 };
            let mut times = Vec::new();
            for i in 0..110 {
                let edit = if i % 2 == 0 {
                    doc.replace(at..at, "🦊")
                } else {
                    doc.replace(at..at + 2, "")
                };
                let edit = edit.unwrap().unwrap();
                let start = std::time::Instant::now();
                form.edit(edit).unwrap();
                let elapsed = start.elapsed();
                if i >= 10 {
                    times.push(elapsed);
                }
                if i % 10 == 9 && form.present(form.stage().unwrap().painted).unwrap() {
                    assert!(!form.present(form.stage().unwrap().painted).unwrap());
                }
            }
            times.sort_unstable();
            println!(
                "{lines} rows, offset={at}, n=100 p50={:?} p95={:?}",
                times[49], times[94]
            );
            form.edit(doc.replace(0..doc.units(), "").unwrap().unwrap())
                .unwrap();
            assert!(form
                .stage()
                .unwrap()
                .labels
                .iter()
                .any(|l| l.text == "No notes"));
        }
    }
}

#[test]
fn seeded_notes_keep_hard_breaks_and_have_room_to_edit() {
    for size in [(420, 446), (640, 480), (900, 720)] {
        let mut form = Form::open(size).unwrap();
        let first = form.stage().unwrap();
        assert_eq!(first.fields.len(), 3);
        let [name, code, notes] = &first.fields[..] else {
            unreachable!()
        };
        assert_eq!(
            [name.max_length, code.max_length, notes.max_length],
            [Some(48), Some(64), None]
        );
        assert_eq!(notes.label, "Notes");
        assert!(!name.multiline && !code.multiline && notes.multiline);
        assert!(!notes.secure);
        assert!(name.area.x + name.area.w <= code.area.x);
        assert!(name.area.y + name.area.h < notes.area.y);
        assert!(notes.area.h >= 80 && notes.area.y + notes.area.h < size.1 as i32);
        assert!(notes.area.w > name.area.w);
        let mut doc = Document::new(notes.field, first.revision, "").unwrap();
        form.present(first.painted).unwrap();
        let note = "First\n二\n\n🦊";
        form.edit(doc.replace(0..0, note).unwrap().unwrap())
            .unwrap();
        let second = form.stage().unwrap();
        assert!(second.labels.iter().any(|l| l.text == "Notes added"));
        form.present(second.painted).unwrap();
        form.edit(doc.replace(0..doc.units(), "").unwrap().unwrap())
            .unwrap();
        assert!(form
            .stage()
            .unwrap()
            .labels
            .iter()
            .any(|l| l.text == "No notes"));
    }
}

#[test]
fn seeded_limit_change_without_new_text_reaches_the_shown_policy() {
    let plan = contract::compile(
        r#"
component App:
  state closed = false
  action toggle():
    closed = !closed
  view:
    column:
      input maxlength=(closed ? 0 : -1) aria-label="Name" testId="name"
      button "Change limit" press=toggle testId="toggle"
"#,
    )
    .unwrap();
    let mut host: display::Host = display::Host::boot(plan, "/", (), (), (640, 480)).unwrap();
    let field = host.find("name").unwrap();
    let button = host.find("toggle").unwrap();
    for limit in [None, Some(0), None] {
        assert_eq!(
            host.companion().nodes[&field]
                .preferences
                .as_ref()
                .and_then(|p| p.max_length),
            limit
        );
        assert_eq!(host.companion().revision, host.snapshot().header.revision);
        host.present(host.stage()).unwrap();
        host.press(button).unwrap();
    }
}

#[test]
fn seeded_keyboard_change_alone_publishes_the_new_mode() {
    let plan = contract::compile(
        r#"
component App:
  state closed = false
  action toggle():
    closed = !closed
  view:
    column:
      input inputmode=(closed ? "email" : "numeric") aria-label="Name" testId="name"
      button "Change keyboard" press=toggle testId="toggle"
"#,
    )
    .unwrap();
    let mut host: display::Host = display::Host::boot(plan, "/", (), (), (640, 480)).unwrap();
    let field = host.find("name").unwrap();
    let button = host.find("toggle").unwrap();
    for mode in ["numeric", "email", "numeric"] {
        assert_eq!(
            host.companion().nodes[&field]
                .preferences
                .as_ref()
                .and_then(|p| p.input_mode.as_deref()),
            Some(mode)
        );
        assert_eq!(host.companion().revision, host.snapshot().header.revision);
        host.present(host.stage()).unwrap();
        host.press(button).unwrap();
    }
}

#[test]
fn seeded_placeholder_colour_alone_changes_the_display_revision() {
    let plan = contract::compile(
        r##"
component App:
  state tinted = false
  action toggle():
    tinted = !tinted
  view:
    column:
      input placeholder="Example" aria-label="Name" testId="name":
        ::placeholder:
          color=(tinted ? "light-dark(#12345680, #abcdef00)" : none)
      button "Change hint" press=toggle testId="toggle"
"##,
    )
    .unwrap();
    let mut host: display::Host = display::Host::boot(plan, "/", (), (), (640, 480)).unwrap();
    let field = host.find("name").unwrap();
    let button = host.find("toggle").unwrap();
    for pair in [None, Some([0x12345680, 0xabcdef00]), None] {
        assert_eq!(
            host.companion().nodes[&field]
                .preferences
                .as_ref()
                .and_then(|p| p.placeholder_colour),
            pair
        );
        assert_eq!(host.companion().revision, host.snapshot().header.revision);
        host.present(host.stage()).unwrap();
        host.press(button).unwrap();
    }
}
