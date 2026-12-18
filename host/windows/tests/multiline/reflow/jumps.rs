use super::*;

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_jump_between_long_paragraphs_preserves_undo() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let body = "Latin עברית كتب ".repeat(4095);
    let text = format!(
        "Start {body}A\r\n{}Second{body}W",
        "short line\n".repeat(20)
    );
    let last = text.encode_utf16().count() as i32 - 1;
    let (store, binding, line) = shown(hwnd, &text)?;
    let jump = |top| -> Result<_> {
        let start = Instant::now();
        store.navigate(if top { Motion::Home } else { Motion::End }, false)?;
        let shaped = draw(hwnd, &line, &store)?;
        let elapsed = start.elapsed();
        let index = if top { 0 } else { last };
        let hit = query(&binding, index)?;
        assert_eq!(hit.2, Some(index));
        assert_eq!(
            query(&binding, last - index)?,
            (RECT::default(), true, None)
        );
        let caret = store.owned_caret()?.unwrap();
        store.clear_caret()?;
        Ok((
            shaped,
            elapsed,
            (caret, hit, pixels_across(hwnd, RECTANGLE, 406)?),
        ))
    };
    let (_, _, first) = jump(true)?;
    let (cold, _, second) = jump(false)?;
    assert_eq!(cold, 1);
    assert!(first.2 != second.2);
    let mut cost = Vec::new();
    let mut layouts = 0;
    for i in 0..12 {
        let top = i % 2 == 0;
        // Moving inside the current paragraph must not evict the other one.
        store.navigate(if top { Motion::Left } else { Motion::Right }, false)?;
        assert_eq!(draw(hwnd, &line, &store)?, 0);
        let (count, elapsed, actual) = jump(top)?;
        assert!(&actual == if top { &first } else { &second });
        cost.push(elapsed);
        layouts += count;
    }
    println!("12 jumps through flush {cost:?}, layouts={layouts}");
    assert_eq!(layouts, 0, "jump repeated layout");

    // The initial size of a drag takes priority over the previous location.
    let narrow = RECT {
        right: 320,
        ..RECTANGLE
    };
    store.invalidate_geometry();
    for motion in [Motion::End, Motion::Home, Motion::End] {
        store.navigate(motion, false)?;
        if let Err(e) = line.paint(&store, narrow, 96) {
            assert_eq!(e.code(), TS_E_NOLAYOUT);
            finish(hwnd, &line, &store, narrow, 96)?;
        }
    }
    store.invalidate_geometry();
    let (restored, _, image) = jump(false)?;
    assert_eq!(restored, 0, "jump replaced the initial size");
    assert!(image == second);

    binding.character(u16::from(b'X'))?;
    assert_eq!(draw(hwnd, &line, &store)?, 1);
    store.navigate(Motion::Home, false)?;
    draw(hwnd, &line, &store)?;
    assert!(store.undo()?);
    assert_eq!(draw(hwnd, &line, &store)?, 0, "jump evicted undo");
    let end = last as usize + 1;
    assert_eq!(store.selection(), end..end);
    assert!(jump(false)?.2 == second);
    store.invalidate_layout();
    assert_eq!(jump(true)?.0, 1);
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_jump_after_editing_short_rows_maps_the_moved_paragraph() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text = format!(
        "{}{}Z",
        "short line\r\n".repeat(30),
        "Latin עברית كتب ".repeat(512)
    );
    let mut doc = Document::new(FIELD, 1, &text).unwrap();
    let end = text.encode_utf16().count();
    doc.select(end..end).unwrap();
    let store = Store::multiline(hwnd, doc);
    store.enable_history();
    let binding = Binding::focus(&store)?;
    let line = Line::interactive(hwnd)?;
    assert_eq!(draw(hwnd, &line, &store)?, 1);
    let initial = query(&binding, end as i32 - 1)?;
    let original = store.owned_caret()?.unwrap();
    store.navigate(Motion::Home, false)?;
    draw(hwnd, &line, &store)?;
    store.insert("🦊\r\n")?;
    draw(hwnd, &line, &store)?;
    store.navigate(Motion::End, false)?;
    let count = draw(hwnd, &line, &store)?;
    let shifted = query(&binding, end as i32 + 3)?;
    assert_eq!(shifted, (initial.0, false, Some(end as i32 + 3)));
    assert_eq!(store.owned_caret()?, Some(original));
    assert_eq!(count, 0, "lost the unchanged paragraph after a short edit");
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_long_selection_matches_the_visible_rows() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    for (name, text) in [
        ("mixed", "Latin עברית كتب ".repeat(4096)),
        ("alternating", "Lא".repeat(32768)),
    ] {
        let units = text.encode_utf16().count();
        let (store, binding, line) = shown(hwnd, &text)?;
        for anchor in [0, units / 2, units] {
            let select = |range| -> Result<_> {
                store.select_span(range)?;
                store.reveal_span(anchor..anchor, anchor != units)?;
                assert_eq!(draw(hwnd, &line, &store)?, 0);
                pixels_across(hwnd, RECTANGLE, 406)
            };
            let all = select(0..units)?;
            let visible = store.visible_spans()?;
            let rects = store.span_rects(0..units)?;
            assert!(!rects.is_empty());
            let bounds = store.selection_bounds()?;
            assert!(bounds.right > bounds.left);
            let (screen, clipped, _) = geometry::query_span(&binding, 0, units as i32)?;
            assert_eq!(screen, bounds);
            assert!(clipped);
            let outside = if anchor == 0 { units / 2 } else { 0 };
            assert_eq!(
                geometry::query_span(&binding, outside as i32, 4096)?,
                (RECT::default(), true, None)
            );
            if anchor == units / 2 {
                let mut costs = Vec::new();
                for _ in 0..21 {
                    let start = Instant::now();
                    let spans = store.visible_spans()?;
                    let boxes = store.span_rects(0..units)?;
                    let selected = store.selection_bounds()?;
                    costs.push(start.elapsed());
                    assert_eq!(spans, visible);
                    assert_eq!(boxes, rects);
                    assert_eq!(selected, bounds);
                }
                costs.sort();
                println!(
                    "{name} visible spans, document rectangles and selection bounds n=21 median={:?} p95={:?}",
                    costs[10],costs[19]
                );
            }
            // Leave a line on either side so boundary ink is present.
            let start = visible[0].start.saturating_sub(96);
            let end = (visible.last().unwrap().end + 96).min(units);
            let part = start..end;
            assert!(part.len() < 1024);
            let local = select(part.clone())?;
            assert!(all == local, "{name} pixels at {anchor}");
            assert_eq!(store.span_rects(part)?, rects);
            assert_eq!(store.selection_bounds()?, bounds);
            assert_eq!(store.visible_spans()?, visible);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a focused Windows desktop"]
fn seeded_edit_between_long_paragraphs_keeps_the_other_reply() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let first = format!("W{}W", "Latin עברית كتب ".repeat(4096));
    let second = first.encode_utf16().count() + 2;
    let text = format!("{first}\r\nB{}", "Latin עברית كتب ".repeat(1024));
    let mut waits = Vec::new();
    for (again, resize) in [(false, false), (true, false), (true, true)] {
        let mut doc = Document::new(FIELD, 1, &text).unwrap();
        doc.select(second..second).unwrap();
        let store = Store::multiline(hwnd, doc);
        let binding = Binding::focus(&store)?;
        let line = Line::interactive(hwnd)?;
        wait_for_reply(hwnd, &line, &store)?;
        // Consume the second paragraph and let the first finish before typing.
        assert_eq!(
            line.paint(&store, RECTANGLE, 96).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        await_paint(hwnd, Instant::now() + Duration::from_secs(10))?;

        if again {
            store.insert("W")?;
            wait_for_reply(hwnd, &line, &store)?;
        }
        if resize {
            store.set_wrap_width(153)?;
        }
        let start = Instant::now();
        store.insert("X🦊")?;
        wait_for_reply(hwnd, &line, &store)?;
        let repeated = match line.paint(&store, RECTANGLE, 96) {
            Err(e) if e.code() == TS_E_NOLAYOUT => {
                finish(hwnd, &line, &store, RECTANGLE, 96)?;
                true
            }
            result => {
                result?;
                false
            }
        };
        unsafe { GdiFlush().ok()? };
        println!(
            "again={again} resize={resize}, extra wait={repeated}, edit to flush {:?}",
            start.elapsed()
        );
        let capture = || -> Result<_> {
            let caret = store.owned_caret()?.unwrap();
            store.clear_caret()?;
            let above = query(&binding, second as i32 - 3)?;
            let below = query(&binding, second as i32)?;
            assert_eq!(above.2, Some(second as i32 - 3));
            assert_eq!(below.2, Some(second as i32));
            Ok((caret, above, below, pixels_across(hwnd, RECTANGLE, 406)?))
        };
        let actual = capture()?;
        store.invalidate_layout();
        Line::new()?.paint(&store, RECTANGLE, 96)?;
        assert!(capture()? == actual);
        waits.push(repeated);
    }
    assert_eq!(
        waits,
        [false, false, true],
        "unexpected waits for the first paragraph"
    );
    Ok(())
}

#[test]
#[ignore = "requires an interactive Windows desktop with TSF"]
fn seeded_burst_retains_only_the_final_paragraph() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    for (phrase, copies, wrapped) in [
        ("Latin עברית كتب ", 4096, true),
        ("ordinary letters", 65536, true),
        ("ordinary letters", 4096, false),
    ] {
        let mut large = String::new();
        if wrapped {
            large.push_str("before\r\n");
        }
        large.push_str(&phrase.repeat(copies));
        let start = large.encode_utf16().count();
        large.push_str("🦊B");
        if wrapped {
            large.push_str("\r\nafter");
        }
        let mut doc = Document::new(FIELD, 1, &large).unwrap();
        doc.select(start..start).unwrap();
        let store = if wrapped {
            Store::multiline(hwnd, doc)
        } else {
            Store::new(hwnd, doc)
        };
        let binding = Binding::focus(&store)?;
        let line = Line::interactive(hwnd)?;
        draw(hwnd, &line, &store)?;
        let mut times = Vec::new();
        for i in 0..44 {
            let now = Instant::now();
            binding.character(u16::from(b'a' + (i % 26) as u8))?;
            let pending = line.paint(&store, RECTANGLE, 96);
            if i >= 4 {
                times.push(now.elapsed());
            }
            assert_eq!(pending.unwrap_err().code(), TS_E_NOLAYOUT);
            let edits = store.take_edits();
            assert_eq!(edits.len(), 1);
            let at = start + i;
            assert_eq!(edits[0].replaced, at..at);
            assert_eq!(
                edits[0].inserted,
                char::from(b'a' + (i % 26) as u8).to_string()
            );
        }
        let last = start + 44;
        let wait = Instant::now();
        finish(hwnd, &line, &store, RECTANGLE, 96)?;
        unsafe {
            GdiFlush().ok()?;
        }
        times.sort();
        println!(
            "burst start={start} wrapped={wrapped}, dispatch p50={}ns p95={}ns, final paint {:?}",
            times[19].as_nanos(),
            times[37].as_nanos(),
            wait.elapsed()
        );
        assert_eq!(store.selection(), last..last);
        let image = || -> Result<_> {
            let caret = store.owned_caret()?.unwrap();
            store.clear_caret()?;
            let hit = query(&binding, (last - 1) as i32)?;
            assert_eq!(hit.2, Some((last - 1) as i32));
            Ok((caret, hit, pixels_across(hwnd, RECTANGLE, 406)?))
        };
        let right = |renderer: &Line| -> Result<_> {
            store.navigate(Motion::Right, false)?;
            assert_eq!(store.selection(), last + 2..last + 2);
            assert_eq!(draw(hwnd, renderer, &store)?, 0);
            image()
        };
        let actual = image()?;
        let trailing = right(&line)?;
        assert!(trailing != actual);
        store.navigate(Motion::Left, false)?;
        assert_eq!(store.selection(), last..last);
        store.invalidate_layout();
        let fresh = Line::new()?;
        fresh.paint(&store, RECTANGLE, 96)?;
        assert!(image()? == actual);
        assert!(right(&fresh)? == trailing);
        if !wrapped {
            store.navigate(Motion::Left, false)?;
            for step in 1..=16 {
                store.navigate(Motion::Left, false)?;
                let at = last - step;
                assert_eq!(store.selection(), at..at);
                fresh.paint(&store, RECTANGLE, 96)?;
                assert_eq!(query(&binding, at as i32)?.2, Some(at as i32));
            }
            for step in (0..16).rev() {
                store.navigate(Motion::Right, false)?;
                let at = last - step;
                assert_eq!(store.selection(), at..at);
            }
        }
    }
    Ok(())
}

fn history_view(hwnd: HWND, store: &Store, binding: &Binding) -> Result<impl PartialEq> {
    let caret = store.owned_caret()?.unwrap();
    store.clear_caret()?;
    Ok((
        store.selection(),
        caret,
        query(binding, 2)?,
        pixels_across(hwnd, RECTANGLE, 406)?,
    ))
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_return_to_an_edited_paragraph_keeps_undo() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let body = "Latin עברית كتب ".repeat(4096);
    let text = format!("{}\r\n{body}Z", body.trim_end());
    for edit in ["WX", "WXY"] {
        let (store, binding, line) = shown(hwnd, &text)?;
        let snapshot = || history_view(hwnd, &store, &binding);
        let original = snapshot()?;
        store.insert(edit)?;
        assert_eq!(draw(hwnd, &line, &store)?, 1);
        let edited = snapshot()?;
        assert!(edited != original);

        let jump = |motion| -> Result<_> {
            store.navigate(motion, false)?;
            draw(hwnd, &line, &store)
        };
        assert_eq!(jump(Motion::Home)?, 0);
        let top = snapshot()?;
        assert_eq!(jump(Motion::End)?, 1);
        let bottom = snapshot()?;
        assert!(top != bottom);
        // The original and WX total 131,072 units. WXY cannot stay with it.
        assert_eq!(jump(Motion::Home)?, usize::from(edit == "WXY"));
        assert!(snapshot()? == top);
        assert_eq!(jump(Motion::End)?, 0);
        assert!(snapshot()? == bottom);
        assert_eq!(jump(Motion::Home)?, usize::from(edit == "WXY"));
        assert!(snapshot()? == top);

        assert!(store.undo()?);
        assert_eq!(draw(hwnd, &line, &store)?, 0);
        assert!(snapshot()? == original);
        assert!(store.redo()?);
        assert_eq!(draw(hwnd, &line, &store)?, 0);
        assert!(snapshot()? == edited);
    }

    // With one prior view, keep the start of a resize. A second
    // undo group needs that slot even when both paragraphs fit.
    let short = "Latin עברית كتب ".repeat(512);
    let (store, binding, line) = shown(hwnd, &format!("{short}\n{short}Z"))?;
    let snapshot = || history_view(hwnd, &store, &binding);
    let original = snapshot()?;
    store.insert("P")?;
    assert_eq!(draw(hwnd, &line, &store)?, 1);
    let first = snapshot()?;
    for width in [328, 270, 406] {
        store.invalidate_geometry();
        let area = RECT {
            right: RECTANGLE.left + width,
            ..RECTANGLE
        };
        assert_eq!(
            draw_at(hwnd, &line, &store, area, 96)?,
            usize::from(width != 406)
        );
    }
    assert!(snapshot()? == first);
    store.insert("W")?;
    assert_eq!(draw(hwnd, &line, &store)?, 1);
    for motion in [Motion::End, Motion::Home] {
        store.navigate(motion, false)?;
        assert_eq!(draw(hwnd, &line, &store)?, 1);
    }
    for expected in [first, original] {
        assert!(store.undo()?);
        assert_eq!(draw(hwnd, &line, &store)?, 0);
        assert!(snapshot()? == expected);
    }
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_two_undo_groups_share_the_layout_budget() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let body = "Latin עברית كتب ".repeat(4095);
    let length = body.encode_utf16().count();
    // The two edited views total 131,072 units. With one more unit
    // even the original and the last view cannot both stay after Undo.
    for units in [65_534, 65_535] {
        let text = body.clone() + &"a".repeat(units - length);
        let (store, binding, line) = shown(hwnd, &text)?;
        let snapshot = || history_view(hwnd, &store, &binding);
        let mut views = vec![snapshot()?];
        for edit in ["W", "🦊"] {
            store.insert(edit)?;
            assert_eq!(draw(hwnd, &line, &store)?, 1);
            views.push(snapshot()?);
        }
        assert!(views[0] != views[1] && views[1] != views[2]);
        for (redo, index) in [(false, 1), (false, 0), (true, 1), (true, 2)] {
            assert!(if redo { store.redo()? } else { store.undo()? });
            let count = draw(hwnd, &line, &store)?;
            assert!(snapshot()? == views[index]);
            let miss = units == 65_535 && index != 1;
            assert_eq!(count, usize::from(miss), "units={units}, target={index}");
        }
        store.invalidate_layout();
        for _ in 0..2 {
            assert!(store.undo()?);
            assert_eq!(draw(hwnd, &line, &store)?, 1, "stale font metrics");
        }
    }
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_history_counts_both_views_at_the_paragraph_limit() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    unsafe {
        SetWindowPos(hwnd, None, 40, 40, 540, 800, SWP_NOZORDER | SWP_NOACTIVATE)?;
    }
    show(hwnd)?;
    let prefix = "x\r\n".repeat(50);
    let at = prefix.len() + 2;
    let text = prefix + &"Latin עברית كتب ".repeat(512);
    // The view includes the line above the clip. Only the first
    // view changes height, so the pair totals 64 or 65 paragraphs.
    for first in [32, 33] {
        let mut doc = Document::new(FIELD, 1, &text).unwrap();
        doc.select(at..at).unwrap();
        let store = Store::multiline(hwnd, doc);
        store.enable_history();
        let _binding = Binding::focus(&store)?;
        let line = Line::interactive(hwnd)?;
        let paint = |rows| {
            let area = RECT {
                bottom: RECTANGLE.top + 22 * rows,
                ..RECTANGLE
            };
            draw_at(hwnd, &line, &store, area, 96)
        };
        assert_eq!(paint(first - 1)?, first as usize);
        for edit in ["W", "X"] {
            store.insert(edit)?;
            assert_eq!(paint(31)?, 1);
        }
        assert!(store.undo()?);
        assert_eq!(paint(31)?, 0);
        assert!(store.undo()?);
        assert_eq!(paint(31)?, usize::from(first == 33));
        assert_eq!(store.selection(), at..at);
    }
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_backspace_reuses_the_previous_keystroke() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let body = "Latin עברית كتب ".repeat(4095);
    let length = body.encode_utf16().count();
    for units in [65_533, 65_535, 65_536] {
        let text = body.clone() + &"a".repeat(units - length);
        let (store, binding, line) = shown(hwnd, &text)?;
        let snapshot = || history_view(hwnd, &store, &binding);
        let mut views = vec![snapshot()?];
        for unit in "WXY".encode_utf16() {
            binding.character(unit)?;
            assert_eq!(draw(hwnd, &line, &store)?, 1);
            views.push(snapshot()?);
        }
        let start = Instant::now();
        store.delete(false)?;
        let count = draw(hwnd, &line, &store)?;
        println!(
            "{units} units Backspace through flush {:?}",
            start.elapsed()
        );
        assert!(snapshot()? == views[2]);
        // At 65,535 units the original and WX exactly fill the two slots.
        assert_eq!(count, usize::from(units > 65_535), "units={units}");
        if units == 65_533 {
            for (redo, index) in [(false, 3), (false, 0), (true, 3), (true, 2)] {
                assert!(if redo { store.redo()? } else { store.undo()? });
                assert_eq!(draw(hwnd, &line, &store)?, 0);
                assert!(snapshot()? == views[index]);
            }
        }
    }
    // An earlier undo group takes precedence over the previous letter.
    let (store, binding, line) = shown(hwnd, &body)?;
    let original = history_view(hwnd, &store, &binding)?;
    store.insert("P")?;
    assert_eq!(draw(hwnd, &line, &store)?, 1);
    for unit in "WX".encode_utf16() {
        binding.character(unit)?;
        assert_eq!(draw(hwnd, &line, &store)?, 1);
    }
    for _ in 0..2 {
        assert!(store.undo()?);
        assert_eq!(draw(hwnd, &line, &store)?, 0);
    }
    assert!(history_view(hwnd, &store, &binding)? == original);
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_backspace_after_typing_before_the_paste_is_drawn() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let first = "b".repeat(4096);
    for text in [
        "Latin עברית كتب ".repeat(4096),
        "a".repeat(126_974),
        "a".repeat(126_975),
    ] {
        let units = text.encode_utf16().count();
        let (store, binding, line) = shown(hwnd, &first)?;
        store.insert("P")?;
        let before_paste = store.value()?;
        assert_eq!(draw(hwnd, &line, &store)?, 1);
        store.navigate(Motion::SelectAll, false)?;
        store.insert(&text)?;
        assert_eq!(
            line.paint(&store, RECTANGLE, 96).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        store.navigate(Motion::Home, false)?;
        let snapshot = || history_view(hwnd, &store, &binding);
        let mut views = Vec::new();
        for unit in "WXY".encode_utf16() {
            binding.character(unit)?;
            assert_eq!(draw(hwnd, &line, &store)?, 1);
            views.push(snapshot()?);
        }
        store.delete(false)?;
        let shaped = draw(hwnd, &line, &store)?;
        assert!(snapshot()? == views[1]);
        // The paste has no layout. The first view and WX share the budget.
        let miss = first.len() + units + 2 > 131_072;
        assert_eq!(shaped, usize::from(miss), "units={units}");
        assert!(store.undo()?);
        draw(hwnd, &line, &store)?;
        assert!(snapshot()? == views[2]);
        assert!(store.undo()?);
        assert_eq!(store.value()?, text);
        assert!(store.undo()?);
        assert_eq!(store.value()?, before_paste);
        assert!(store.undo()?);
        assert_eq!(store.value()?, first);
    }
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_copies_reuse_only_whole_paragraphs() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let body = "Latin עברית كتب ".repeat(4096);
    let other = format!("{}Z", body.trim_end());
    let gap = "\r\n🦊\n";
    let step = body.encode_utf16().count() + gap.encode_utf16().count();
    let text = format!("{body}{gap}{body}{gap}{other}{gap}{body}");
    let (store, binding, line) = shown(hwnd, &text)?;
    let visit = |start: usize, expected| -> Result<_> {
        let at = start + 2050;
        store.select_span(at..at)?;
        store.reveal_span(at..at, true)?;
        assert_eq!(draw(hwnd, &line, &store)?, expected);
        assert_eq!(store.painted_selection(), Some((at..at, at)));
        let (rect, clipped, hit) = query(&binding, at as i32)?;
        assert!(!clipped);
        assert_eq!(hit, Some(at as i32));
        let caret = store.owned_caret()?.unwrap();
        store.clear_caret()?;
        Ok((caret, rect, pixels_across(hwnd, RECTANGLE, 406)?))
    };
    let original = visit(0, 0)?;
    assert!(visit(step, 0)? == original);
    assert_eq!(query(&binding, 2050)?, (RECT::default(), true, None));
    // Only the last character differs, well outside the clip.
    visit(2 * step, 1)?;
    assert!(visit(3 * step, 0)? == original);
    store.invalidate_layout();
    assert!(visit(0, 1)? == original);

    // A replacement can move the same text away from both ends.
    store.select_span(0..text.encode_utf16().count())?;
    store.insert(&format!("x\n{body}\ny"))?;
    assert!(visit(2, 0)? == original);
    assert!(store.undo()?);
    assert_eq!(store.value()?, text);
    assert!(visit(0, 0)? == original);
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_three_way_jumps_respect_the_shared_limit() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let body = "Latin עברית كتب ".repeat(4096);
    let b = body.replace("Latin", "Black");
    let c = body.replace("Latin", "Cloud");
    for extra in ["", "X"] {
        let text = format!("{body}{extra}\n{b}\n{b}\n{c}");
        let (store, binding, line) = shown(hwnd, &text)?;
        let visit = |number: usize, expected| -> Result<()> {
            let offset = if number == 0 { 0 } else { extra.len() };
            let at = number * 65_537 + offset + 2050;
            store.select_span(at..at)?;
            store.reveal_span(at..at, true)?;
            assert_eq!(
                draw(hwnd, &line, &store)?,
                expected,
                "paragraph {number}, extra {extra:?}"
            );
            assert_eq!(query(&binding, at as i32)?.2, Some(at as i32));
            Ok(())
        };
        // With X, the first paragraph cannot share the two saved views.
        let miss = usize::from(!extra.is_empty());
        visit(1, 1)?;
        visit(3, 1)?;
        visit(0, miss)?;
        visit(1, 0)?;
        visit(2, 0)?;
        visit(3, miss)?;
        visit(0, miss)?;
    }
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_shorter_field_keeps_the_caret_or_the_reading_position() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let tall = RECT {
        bottom: RECTANGLE.bottom + 27,
        ..RECTANGLE
    };
    let line = Line::new()?;
    for text in ["line\n".repeat(40) + "W", "🎶🤝 ".repeat(200) + "W"] {
        let end = text.encode_utf16().count();
        let doc = Document::new(FIELD, 1, &text).unwrap();
        let store = Store::multiline(hwnd, doc);
        let binding = Binding::focus(&store)?;
        for dpi in [96, 144] {
            store.navigate(Motion::End, false)?;
            line.paint(&store, RECTANGLE, dpi)?;
            let caret = store.owned_caret()?.unwrap();
            let last = query(&binding, end as i32 - 1)?;
            assert_eq!(last.2, Some(end as i32 - 1));
            line.paint(&store, tall, dpi)?;
            assert!(store.owned_caret()?.unwrap().top > caret.top);
            line.paint(&store, RECTANGLE, dpi)?;
            assert_eq!(store.owned_caret()?, Some(caret));
            assert_eq!(query(&binding, end as i32 - 1)?, last);

            line.paint(&store, tall, dpi)?;
            line.draw(&store, tall, dpi, -4)?;
            assert_eq!(store.owned_caret()?, None);
            let top = store.visible_spans()?[0].start;
            let first = query(&binding, top as i32)?;
            assert!(top > 0 && first.1, "expected a clipped row after scrolling");
            line.paint(&store, RECTANGLE, dpi)?;
            assert_eq!(store.visible_spans()?[0].start, top);
            assert_eq!(query(&binding, top as i32)?, first);
            assert_eq!(store.owned_caret()?, None);
            assert_eq!(store.selection(), end..end);
        }
    }
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_wrapped_reading_position_survives_reflow() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text: String = (0..640).map(|i| format!("Word{i} ")).collect();
    let (store, binding, line) = shown(hwnd, &text)?;
    for _ in 0..3 {
        assert_eq!(line.draw(&store, RECTANGLE, 96, 4)?, 0);
    }
    let at = store.visible_spans()?[0].start;
    assert!(at > 2);
    let original = pixels_across(hwnd, RECTANGLE, 406)?;
    let initial_hit = query(&binding, at as i32)?;
    assert_eq!(initial_hit.2, Some(at as i32));
    for (right, dpi) in [(313, 96), (256, 144), (367, 120), (420, 96)] {
        let area = RECT { right, ..RECTANGLE };
        store.invalidate_geometry();
        assert!(store.painted_selection().is_none());
        let count = draw_at(hwnd, &line, &store, area, dpi)?;
        assert_eq!(store.painted_selection(), Some((2..2, 2)));
        assert_eq!(store.owned_caret()?, None);
        let hit = query(&binding, at as i32)?;
        assert_eq!((hit.1, hit.2), (false, Some(at as i32)));
        assert_eq!(hit.0.top, initial_hit.0.top);
        assert_eq!(query(&binding, 2)?, (RECT::default(), true, None));
        if right == RECTANGLE.right {
            assert_eq!(count, 0);
            assert_eq!(hit, initial_hit);
            assert!(pixels_across(hwnd, area, 406)? == original);
        }
    }
    store.invalidate_layout();
    assert_eq!(draw(hwnd, &line, &store)?, 1);
    assert_eq!(query(&binding, at as i32)?, initial_hit);
    binding.character(u16::from(b'X'))?;
    draw(hwnd, &line, &store)?;
    assert!(store.value()?.starts_with("WoXrd0 "));
    assert_eq!(store.selection(), 3..3);
    assert!(store.owned_caret()?.is_some());
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_scrolling_keeps_the_selection_across_text_size_changes() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let prefix = "🦊\r\none\r\ntwo\r\n";
    let text = format!("{prefix}\r\n{}", "word\r\n".repeat(30));
    let mut doc = Document::new(FIELD, 1, &text).unwrap();
    doc.select(0..2).unwrap();
    let store = Store::multiline(hwnd, doc);
    let binding = Binding::focus(&store)?;
    let line = Line::interactive(hwnd)?;
    draw(hwnd, &line, &store)?;
    line.draw(&store, RECTANGLE, 96, 3)?;
    let blank = prefix.encode_utf16().count();
    assert_eq!(store.visible_spans()?[0].start, blank);
    store.set_text_scale(1.5)?;
    draw(hwnd, &line, &store)?;
    assert_eq!(store.visible_spans()?[0].start, blank);
    let word = blank + 2;
    let below = query(&binding, word as i32)?;
    assert_eq!(below.2, Some(word as i32));
    line.draw(&store, RECTANGLE, 96, 1)?;
    assert_eq!(query(&binding, word as i32)?.0.top, below.0.top - 33);
    store.set_text_scale(1.)?;
    draw(hwnd, &line, &store)?;
    assert_eq!(store.visible_spans()?[0].start, word);
    assert_eq!(store.painted_selection(), Some((0..2, 2)));
    store.reveal_span(word + 60..word + 60, true)?;
    draw(hwnd, &line, &store)?;
    store.set_wrap_width(234)?;
    draw(hwnd, &line, &store)?;
    assert_eq!(store.visible_spans()?[0].start, word + 60);
    store.navigate(Motion::Home, false)?;
    draw(hwnd, &line, &store)?;
    assert_eq!(store.visible_spans()?[0].start, 0);
    assert_eq!(store.selection(), 0..0);
    assert!(store.owned_caret()?.is_some());
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_wheel_turn_during_reflow_moves_the_new_rows() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let (store, binding, line) = shown(hwnd, &"Latin עברית كتب ".repeat(512))?;
    let area = RECT {
        right: 340,
        ..RECTANGLE
    };
    store.invalidate_geometry();
    assert_eq!(
        line.paint(&store, area, 96).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    assert_eq!(
        line.draw(&store, area, 96, 3).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    finish(hwnd, &line, &store, area, 96)?;
    let scrolled = store.visible_spans()?;
    assert!(scrolled[0].start > 2);
    let pixels = pixels_across(hwnd, area, 326)?;
    // Compare with a wheel turn after the new rows have been drawn.
    store.navigate(Motion::Home, false)?;
    line.paint(&store, area, 96)?;
    line.draw(&store, area, 96, 3)?;
    assert_eq!(store.visible_spans()?, scrolled);
    assert!(pixels_across(hwnd, area, 326)? == pixels);

    let at = scrolled
        .into_iter()
        .flatten()
        .find(|i| i % 16 == 2)
        .unwrap();
    let (rect, _, hit) = query(&binding, at as i32)?;
    assert_eq!(hit, Some(at as i32));
    let click = Motion::ScreenPoint(POINT {
        x: rect.left + 1,
        y: rect.top + 5,
    });
    store.invalidate_layout();
    line.paint_for_navigation(&store, area, 96, click)?;
    store.navigate(click, false)?;
    assert_eq!(store.selection(), at..at);
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_pending_wheel_turns_keep_distance_and_direction() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text: String = (0..700).map(|i| format!("Word{i} ")).collect();
    let text = format!("First row\r\n{text}\r\nLast row");
    for (turns, dpi, font, from_end) in [
        ([3, 3, 3], 96, false, false),
        ([-3, 2, 1], 96, false, false),
        ([i32::MAX, i32::MAX, -1], 144, false, false),
        ([3, 1, -2], 120, true, false),
        ([3, -3, -2], 96, false, true),
        ([-3, -3, -2], 144, true, true),
    ] {
        let (store, binding, line) = shown(hwnd, &text)?;
        if from_end {
            store.navigate(Motion::End, false)?;
            draw(hwnd, &line, &store)?;
        }
        let selection = store.selection();
        // A new width defers the first measurement without starting
        // the worker. No race with its reply determines the input order.
        for (i, turn) in turns.into_iter().enumerate() {
            if font && i == 1 {
                store.invalidate_layout();
            }
            store.invalidate_geometry();
            let rect = RECT {
                right: 342 - i as i32,
                ..RECTANGLE
            };
            assert_eq!(
                line.draw(&store, rect, dpi, turn).unwrap_err().code(),
                TS_E_NOLAYOUT
            );
            assert!(store.painted_selection().is_none());
        }
        let area = RECT {
            right: 340,
            ..RECTANGLE
        };
        finish(hwnd, &line, &store, area, dpi)?;
        let rows = store.visible_spans()?;
        let pixels = pixels_across(hwnd, area, 326)?;
        let at = rows[0].start + 1;
        let hit = query(&binding, at as i32)?;
        assert_eq!(store.selection(), selection);
        assert!(store.take_edits().is_empty());

        // Replay the same turns after reflow, including any motion
        // clipped by either document edge or the height of a page.
        store.select_span(selection)?;
        line.paint(&store, area, dpi)?;
        for turn in turns {
            line.draw(&store, area, dpi, turn)?;
        }
        assert_eq!(rows, store.visible_spans()?, "turns {turns:?} at {dpi} DPI");
        assert!(pixels_across(hwnd, area, 326)? == pixels);
        assert_eq!(query(&binding, at as i32)?, hit);
        assert_eq!(hit.2, Some(at as i32));
        assert!(store.owned_caret()?.is_none());
        let click = Motion::ScreenPoint(POINT {
            x: hit.0.left + 1,
            y: hit.0.top + 5,
        });
        store.navigate(click, false)?;
        assert_eq!(store.selection(), at..at);
    }
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_pointer_hit_finishes_the_pending_wheel_turn() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let (store, binding, line) = shown(hwnd, &"English letters ".repeat(512))?;
    line.draw(&store, RECTANGLE, 96, 3)?;
    let at = store.visible_spans()?[0].start + 1;
    let (rect, _, hit) = query(&binding, at as i32)?;
    assert_eq!(hit, Some(at as i32));
    let click = Motion::ScreenPoint(POINT {
        x: rect.left + 1,
        y: rect.top + 5,
    });
    store.select_span(2..2)?;
    line.paint(&store, RECTANGLE, 96)?;
    store.invalidate_layout();
    assert_eq!(
        line.draw(&store, RECTANGLE, 96, 3).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    line.paint_for_navigation(&store, RECTANGLE, 96, click)?;
    store.navigate(click, false)?;
    assert_eq!(store.selection(), at..at);
    binding.character(u16::from(b'X'))?;
    draw(hwnd, &line, &store)?;
    assert_eq!(store.value()?.as_bytes()[at], b'X');
    assert!(store.undo()?);
    assert_eq!(store.selection(), at..at);
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_wheel_burst_is_bounded_and_yields_to_typing() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text: String = (0..1000).map(|i| format!("Word{i} ")).collect();
    let (store, binding, line) = shown(hwnd, &text)?;
    let area = RECT {
        right: 300,
        ..RECTANGLE
    };
    for i in 1..64 {
        let rect = RECT {
            right: area.right + i,
            ..area
        };
        store.invalidate_geometry();
        assert_eq!(
            line.draw(&store, rect, 96, 1).unwrap_err().code(),
            TS_E_NOLAYOUT
        );
    }
    store.invalidate_geometry();
    assert_eq!(
        line.draw(&store, area, 96, 1).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    assert!(store.preparing());
    assert!(store.painted_selection().is_none());
    finish(hwnd, &line, &store, area, 96)?;
    let rows = store.visible_spans()?;
    store.select_span(2..2)?;
    line.paint(&store, area, 96)?;
    for _ in 0..64 {
        line.draw(&store, area, 96, 1)?;
    }
    assert_eq!(rows, store.visible_spans()?);
    store.invalidate_layout();
    assert_eq!(
        line.draw(&store, area, 96, 2).unwrap_err().code(),
        TS_E_NOLAYOUT
    );
    binding.character(u16::from(b'X'))?;
    draw_at(hwnd, &line, &store, area, 96)?;
    assert_eq!(store.selection(), 3..3);
    assert!(store.value()?.starts_with("WoXrd0 "));
    assert!(store.owned_caret()?.is_some());
    assert_eq!(store.visible_spans()?[0].start, 0);
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_long_wheel_reversals_wait_for_the_new_width() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text: String = (0..1400).map(|i| format!("Word{i} ")).collect();
    let area = RECT {
        right: 300,
        ..RECTANGLE
    };
    for (pattern, dpi) in [
        (&[1][..], 96),
        (&[-3, 3][..], 120),
        (&[2, 2, -2, -2, 2, 2][..], 96),
        (&[i32::MAX, -i32::MAX, i32::MAX][..], 144),
    ] {
        let (store, binding, line) = shown(hwnd, &text)?;
        store.invalidate_layout();
        let turns = || pattern.iter().copied().cycle().take(144);
        for (i, turn) in turns().enumerate() {
            let rect = RECT {
                right: area.right + 143 - i as i32,
                ..area
            };
            store.invalidate_geometry();
            assert_eq!(
                line.draw(&store, rect, dpi, turn).unwrap_err().code(),
                TS_E_NOLAYOUT,
                "turn {i} of {pattern:?}"
            );
        }
        assert!(store.painted_selection().is_none());
        finish(hwnd, &line, &store, area, dpi)?;
        assert_eq!(store.selection(), 2..2);
        let rows = store.visible_spans()?;
        assert!(rows[0].start > 2);
        let hit = query(&binding, rows[0].start as i32)?;
        let pixels = pixels_across(hwnd, area, area.right - area.left)?;
        store.select_span(2..2)?;
        line.paint(&store, area, dpi)?;
        for turn in turns() {
            line.draw(&store, area, dpi, turn)?;
        }
        assert_eq!(store.visible_spans()?, rows, "{pattern:?} at {dpi}");
        assert_eq!(query(&binding, rows[0].start as i32)?, hit);
        assert!(pixels_across(hwnd, area, area.right - area.left)? == pixels);
        assert!(store.take_edits().is_empty());
    }
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_distinct_turns_keep_the_pending_queue_bounded() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text: String = (0..700).map(|i| format!("Word{i} ")).collect();
    let (store, _binding, line) = shown(hwnd, &text)?;
    let area = RECT {
        right: 300,
        ..RECTANGLE
    };
    let turns = || (1..=65).map(|i| if i % 2 == 0 { -i } else { i });
    for (i, turn) in turns().enumerate() {
        let rect = RECT {
            right: area.right + 64 - i as i32,
            ..area
        };
        store.invalidate_geometry();
        let result = line.draw(&store, rect, 96, turn);
        if i < 64 {
            assert_eq!(result.unwrap_err().code(), TS_E_NOLAYOUT);
        } else {
            result?;
        }
    }
    assert!(!store.preparing());
    let rows = store.visible_spans()?;
    store.select_span(2..2)?;
    line.paint(&store, area, 96)?;
    for turn in turns() {
        line.draw(&store, area, 96, turn)?;
    }
    assert_eq!(store.visible_spans()?, rows);
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_backspace_restores_the_previous_wrapped_emoji() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text = "불🔥떡🍡호랑이🐯콩🌱".repeat(55);
    let end = text.encode_utf16().count();
    let store = Store::multiline(hwnd, Document::new(FIELD, 1, &text).unwrap());
    store.enable_history();
    let binding = Binding::focus(&store)?;
    let line = Line::interactive(hwnd)?;
    let picture = || -> Result<_> {
        let caret = store.owned_caret()?.unwrap();
        store.clear_caret()?;
        Ok((
            caret,
            query(&binding, end as i32 - 2)?,
            store.selection(),
            store.visible_spans()?,
            pixels_across(hwnd, RECTANGLE, 406)?,
        ))
    };
    for dpi in [96, 144] {
        store.navigate(Motion::End, false)?;
        assert_eq!(line.draw_cost(&store, RECTANGLE, dpi, 0)?, (1, false));
        let initial = picture()?;
        assert!(initial.3[0].start > 0);
        for letter in *b"WX" {
            binding.character(u16::from(letter))?;
            assert_eq!(line.draw_cost(&store, RECTANGLE, dpi, 0)?, (1, false));
            assert!(picture()?.4 != initial.4);
            store.delete(false)?;
            assert_eq!(line.draw_cost(&store, RECTANGLE, dpi, 0)?, (0, true));
            assert!(picture()? == initial);
            assert_eq!(store.value()?, text);
        }
    }
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_color_views_restore_pixels_without_painting_again() -> Result<()> {
    use exact_windows_editor::tsf::Contrast;

    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let (store, binding, line) = shown(hwnd, &"👍👍🏾👍🏻❤️🎶🤝".repeat(400))?;
    let picture = |right| -> Result<_> {
        let caret = store.owned_caret()?.unwrap();
        store.clear_caret()?;
        let area = RECT { right, ..RECTANGLE };
        let image = pixels_across(hwnd, area, right - area.left)?;
        assert!(image.windows(2).any(|p| p[0] != p[1]));
        Ok((caret, query(&binding, 2)?, store.visible_spans()?, image))
    };
    let visit = |right, dpi| -> Result<_> {
        store.invalidate_geometry();
        assert_eq!(
            draw_at(hwnd, &line, &store, RECT { right, ..RECTANGLE }, dpi)?,
            1
        );
        picture(right)
    };
    let restore = |right, dpi, expected| -> Result<()> {
        store.invalidate_geometry();
        let area = RECT { right, ..RECTANGLE };
        assert_eq!(line.draw_cost(&store, area, dpi, 0)?, (0, true));
        assert!(
            &picture(right)? == expected,
            "changed pixels or geometry at {right}"
        );
        Ok(())
    };
    let first = picture(420)?;
    visit(342, 96)?;
    let middle = visit(310, 96)?;
    let small = visit(248, 144)?;
    restore(310, 96, &middle)?;
    restore(420, 96, &first)?;
    restore(248, 144, &small)?;

    // A change of palette keeps layouts but must discard the saved pixels.
    line.set_contrast(Some(Contrast {
        paper: COLORREF(0x241100),
        text: COLORREF(0xffffff),
    }));
    store.invalidate_geometry();
    assert_eq!(line.draw_cost(&store, RECTANGLE, 96, 0)?, (0, false));
    let dark = picture(420)?;
    assert!(dark.3 != first.3);
    binding.character(b'Z' as u16)?;
    assert_eq!(draw(hwnd, &line, &store)?, 1);
    let typed = picture(420)?;
    assert!(typed.3 != dark.3);
    assert!(store.undo()?);
    restore(420, 96, &dark)?;
    assert!(store.redo()?);
    restore(420, 96, &typed)?;
    line.set_contrast(None);
    assert!(store.undo()?);
    assert_eq!(line.draw_cost(&store, RECTANGLE, 96, 0)?, (0, false));
    assert!(picture(420)? == first);

    // Clear the undo and redo views before testing the two resize slots.
    store.invalidate_layout();
    assert_eq!(draw(hwnd, &line, &store)?, 1);
    assert!(picture(420)? == first);

    // The same paragraph layout at a different scroll position has different ink.
    let tall = RECT {
        right: 414,
        bottom: RECTANGLE.top + 656,
        ..RECTANGLE
    };
    store.invalidate_geometry();
    assert_eq!(draw_at(hwnd, &line, &store, tall, 96)?, 1);
    store.navigate(Motion::End, false)?;
    store.invalidate_geometry();
    assert_eq!(line.draw_cost(&store, RECTANGLE, 96, 0)?, (0, false));
    let end = picture(420)?;
    assert!(end.2 != first.2);
    // The tall bitmap exceeds 1 MiB by 256 pixels. Return to its original origin.
    store.select_span(2..2)?;
    store.invalidate_geometry();
    assert_eq!(line.draw_cost(&store, tall, 96, 0)?, (0, false));
    store.invalidate_layout();
    store.navigate(Motion::End, false)?;
    assert_eq!(draw(hwnd, &line, &store)?, 1);
    assert!(picture(420)? == end);
    Ok(())
}

#[test]
#[ignore = "requires an interactive Windows desktop with TSF"]
fn seeded_long_field_hits_and_clicks_follow_the_visible_letter() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let prefix = "The quick brown fox jumps over the lazy dog. ".repeat(3000);
    let text = format!("{} {}", &prefix[..131_072], "e\u{301}w".repeat(6));
    let end = text.encode_utf16().count();
    let mut doc = Document::new(FIELD, 1, &text).unwrap();
    doc.select(end..end).unwrap();
    let store = Store::new(hwnd, doc);
    let binding = Binding::focus(&store)?;
    Line::new()?.paint(&store, RECTANGLE, 120)?;
    for at in (end - 18..end).step_by(3) {
        let (rect, clipped, _) = geometry::query_span(&binding, at as i32, 2)?;
        assert!(!clipped);
        let next = at as i32 + 2;
        assert_eq!(query(&binding, next)?.2, Some(next));
        for (x, offset) in [
            (rect.left + 2, at),
            (rect.right - 2, at + 2),
            (rect.right, at + 2),
        ] {
            let point = POINT {
                x,
                y: (rect.top + rect.bottom) / 2,
            };
            store.navigate(Motion::ScreenPoint(point), false)?;
            assert_eq!(store.selection(), offset..offset);
        }
    }
    Ok(())
}
