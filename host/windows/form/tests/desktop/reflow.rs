//! Compare keys sent during wrapping with the same keys on painted rows.
#[path = "../../../tests/desktop/isolated.rs"]
mod isolated;
#[path = "../../../tests/field/readback.rs"]
mod readback;
use super::*;
use exact_windows_editor::tsf::Motion;
use std::time::Instant;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::Accessibility::*;

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_edit_keys_wait_for_wrapped_movement() -> Result<()> {
    run(include_str!("../../letter.contract"), Trial::Reflow)
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_read_only_permits_only_selection_and_copy() -> Result<()> {
    let source = include_str!("../../letter.contract").replace("input=edit", "readonly=true");
    run(&source, Trial::ReadOnly)
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_contrast_change_keeps_the_selection_and_replaces_saved_ink() -> Result<()> {
    let source = include_str!("../../letter.contract").replace("Weekend plans", "");
    run(&source, Trial::Contrast)
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_text_size_keeps_a_live_edit_and_fits_the_field() -> Result<()> {
    for _ in 0..2 {
        thread::spawn(|| run(include_str!("../../letter.contract"), Trial::TextSize))
            .join()
            .unwrap()?;
    }
    Ok(())
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_scroll_reveals_keyboard_focus_at_large_text_sizes() -> Result<()> {
    run(include_str!("../../contact.contract"), Trial::Scroll)
}

pub(super) unsafe fn check_scroll(
    window: &Window,
    form: &mut Form,
    events: &Receiver<Event>,
    reply: impl Fn(&mut Form, Page, Option<Viewport>, bool) -> bool,
) -> Result<()> {
    let hwnd = window.hwnd;
    let settle = |form: &mut Form| -> Result<Viewport> {
        for _ in 0..8 {
            match events.try_recv() {
                Ok(Event::Paint(view)) => {
                    assert!(form.resize_scaled(view.size(), view.text_scale).unwrap());
                    form.scroll_root(view.offset as u32).unwrap();
                    let page = form.stage().unwrap();
                    reply(form, page, Some(view), true);
                }
                Ok(Event::Edit(edit)) => {
                    form.edit(edit).unwrap();
                    let page = form.stage().unwrap();
                    reply(form, page, window.shown.get(), false);
                }
                Ok(_) => panic!("unexpected action"),
                Err(_) => {
                    let view = Viewport::read(hwnd)?;
                    assert!(window.shown.get() == Some(view));
                    return Ok(view);
                }
            }
        }
        panic!("scrollbar and layout did not settle");
    };
    let mut outer = RECT::default();
    GetWindowRect(hwnd, &mut outer)?;
    let view = Viewport::read(hwnd)?;
    let px = |n: f32| (n * view.scale()).round() as i32;
    SetWindowPos(
        hwnd,
        None,
        0,
        0,
        outer.right - outer.left - view.pixels.0
            + px(420.)
            + GetSystemMetricsForDpi(SM_CXVSCROLL, view.dpi),
        outer.bottom - outer.top - view.pixels.1 + px(446.),
        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
    )?;
    window.change_text_size(1.)?;
    let initial = settle(form)?;
    assert_eq!(initial.size().1, 446);
    let children = window.children();
    let email = &children.fields[0];
    // Query both provider types against the same moving window.
    let plain = email.automation();
    let secure = exact_windows_password::Element::new(email.hwnd, "Private code".into());
    let check_visibility = |offscreen: bool| -> Result<()> {
        for provider in [&plain, secure.provider()] {
            assert_eq!(
                bool::try_from(&provider.GetPropertyValue(UIA_IsOffscreenPropertyId)?)?,
                offscreen
            );
        }
        Ok(())
    };
    let review = children.buttons[0].hwnd;
    let font_height = || {
        let font = SendMessageW(review, WM_GETFONT, None, None);
        let mut face = LOGFONTW::default();
        let bytes = size_of::<LOGFONTW>() as i32;
        assert_eq!(
            GetObjectW(HGDIOBJ(font.0 as _), bytes, Some((&raw mut face).cast())),
            bytes
        );
        face.lfHeight.abs()
    };
    let normal = font_height();
    window.activate(0);
    let store = email.store();
    store.insert("draft")?;
    store.select_span(1..4)?;
    let original = email.area.get();
    let (old, displayed) = held::frame(hwnd, form.stage().unwrap(), initial, || {
        window.change_text_size(2.)
    })?;
    assert!(displayed.is_none());
    reply(form, old, displayed, false);
    let visible = |target: HWND, view: Viewport| -> Result<()> {
        assert_eq!(GetFocus(), target);
        let mut bounds = RECT::default();
        GetWindowRect(target, &mut bounds)?;
        let mut start = POINT::default();
        ClientToScreen(hwnd, &mut start).ok()?;
        assert!(
            bounds.top >= start.y && bounds.bottom <= start.y + view.pixels.1,
            "{bounds:?} outside {:?}",
            view.pixels
        );
        Ok(())
    };
    for scale in [2., 2.25] {
        window.change_text_size(scale)?;
        let top = settle(form)?;
        assert_eq!(top.size(), (420, 446));
        // The enlarged notice can push the active field below the first page.
        assert!(top.offset == 0 || email.area.get().bottom >= top.pixels.1 - px(1.));
        assert_eq!(store.selection(), 1..4);
        assert!(email.area.get().bottom - email.area.get().top >= px(scale * 22.) + 4);
        visible(email.hwnd, top)?;
        let large = font_height();
        assert!(large >= px(12. * scale));
        // Change one dimension at a time without changing DPI or text size.
        let page = form.stage().unwrap();
        let mut face = page.buttons.into_iter().next().unwrap();
        let full = face.area;
        for (w, h) in [(60, full.h), (full.w, 26)] {
            face.area = Rect { w, h, ..full };
            children.buttons[0].install(top, &face, page.revision)?;
            let fitted = font_height();
            assert!(fitted >= normal && (normal == large || fitted < large));
            face.area = full;
            children.buttons[0].install(top, &face, page.revision)?;
            assert_eq!(font_height(), large);
        }
        for pair in children.order.windows(2) {
            window.tab(Some(pair[0]), false)?;
            visible(pair[1], settle(form)?)?;
        }
        let bar = scroll_info(hwnd);
        assert!(bar.nPos > 0);
        let step = bar.nPage as i32;
        let up = (bar.nPos - step).max(0);
        let down = (up + step).min(bar.nMax + 1 - step);
        for (key, offset) in [(VK_PRIOR, up), (VK_NEXT, down)] {
            assert!(window.page_key(&MSG {
                hwnd: review,
                message: WM_KEYDOWN,
                wParam: WPARAM(key.0 as usize),
                ..Default::default()
            })?);
            assert_eq!(settle(form)?.offset, offset);
        }
        let wheel = WPARAM((WHEEL_DELTA as usize / 2) << 16);
        let bottom = Viewport::read(hwnd)?;
        let (old, displayed) = held::frame(hwnd, form.stage().unwrap(), bottom, || {
            SendMessageW(hwnd, WM_MOUSEWHEEL, Some(wheel), None);
            assert_eq!(scroll_info(hwnd).nPos, bottom.offset);
            SendMessageW(hwnd, WM_MOUSEWHEEL, Some(wheel), None);
            let lines = wheel_lines(&Cell::new(0), WPARAM((WHEEL_DELTA as usize) << 16), 21)?;
            assert_eq!(scroll_info(hwnd).nPos, (bottom.offset + lines * 22).max(0));
            SendMessageW(hwnd, WM_VSCROLL, Some(WPARAM(SB_TOP.0 as usize)), None);
            Ok(())
        })?;
        assert!(displayed.is_none());
        reply(form, old, displayed, false);
        assert_eq!(settle(form)?.offset, 0);
        SendMessageW(hwnd, WM_VSCROLL, Some(WPARAM(SB_BOTTOM.0 as usize)), None);
        visible(review, settle(form)?)?;
        if scale == 2.25 {
            assert!(email.area.get().bottom <= 0);
            check_visibility(true)?;
            let text: ITextProvider2 = plain.GetPatternProvider(UIA_TextPattern2Id)?.cast()?;
            let range = text.DocumentRange()?;
            for align_top in [true, false] {
                range.ScrollIntoView(align_top)?;
                let view = settle(form)?;
                let r = email.area.get();
                assert_eq!(GetFocus(), review);
                assert_eq!(store.selection(), 1..4);
                assert_eq!(store.value()?, "draft");
                check_visibility(false)?;
                let gap = if align_top {
                    r.top
                } else {
                    view.pixels.1 - r.bottom
                };
                assert!((0..=px(1.)).contains(&gap), "range gap {gap}, {r:?}");
            }
            SendMessageW(hwnd, WM_VSCROLL, Some(WPARAM(SB_BOTTOM.0 as usize)), None);
            visible(review, settle(form)?)?;
        }
        for pair in children.order.windows(2).rev() {
            window.tab(Some(pair[1]), true)?;
            visible(pair[0], settle(form)?)?;
        }
        if scale == 2.25 {
            let hide = |form: &mut Form| -> Result<()> {
                SendMessageW(hwnd, WM_VSCROLL, Some(WPARAM(SB_BOTTOM.0 as usize)), None);
                settle(form)?;
                assert_eq!(GetFocus(), email.hwnd);
                assert!(email.area.get().bottom <= 0);
                Ok(())
            };
            hide(form)?;
            email.handle(window, WM_CHAR, WPARAM(b'X' as usize), LPARAM(1))?;
            visible(email.hwnd, settle(form)?)?;
            assert_eq!(store.value()?, "dXt");
            let paint = || email.handle(window, WM_PAINT, WPARAM(0), LPARAM(0));
            let tsf = store.to_interface::<ITextStoreACP>();
            let extent = || tsf.GetScreenExt(tsf.GetActiveView()?);
            paint()?;
            assert!(store.owned_caret()?.is_some());
            hide(form)?;
            assert_eq!(store.owned_caret()?, None, "retired frame");
            paint()?;
            assert_eq!(store.owned_caret()?, None);
            assert_eq!(extent()?, RECT::default());
            assert!(store.span_rects(0..3)?.is_empty());
            let spans = store.visible_spans()?;
            assert_eq!(spans.len(), 1);
            assert!(spans[0].is_empty());
            press_key(window, email, VK_LEFT, false, false, 1)?;
            let shown = settle(form)?;
            visible(email.hwnd, shown)?;
            assert_eq!(store.selection(), 1..1);
            paint()?;
            let full = extent()?;
            let visible_text = store.visible_spans()?;
            assert_eq!(visible_text.len(), 1);
            assert_eq!(visible_text[0], 0..3);
            // A page request in flight must not hide the next movement.
            SendMessageW(hwnd, WM_VSCROLL, Some(WPARAM(SB_BOTTOM.0 as usize)), None);
            assert!(scroll_info(hwnd).nPos > shown.offset);
            press_key(window, email, VK_END, false, false, 1)?;
            assert_eq!(settle(form)?.offset, shown.offset);
            assert_eq!(store.selection(), 3..3);
            // Scroll the top half of the field out of the window.
            let r = email.area.get();
            window.move_to(
                shown.offset + ((r.top + r.bottom) as f32 / (2. * shown.scale())).round() as i32,
            )?;
            settle(form)?;
            paint()?;
            let mut origin = POINT::default();
            ClientToScreen(hwnd, &mut origin).ok()?;
            let partial = extent()?;
            assert_eq!(partial.top, origin.y);
            check_visibility(false)?;
            assert!((1..full.bottom - full.top).contains(&(partial.bottom - partial.top)));
            let rects = store.span_rects(0..3)?;
            assert_eq!(rects.len(), 1);
            assert_eq!(rects[0].top, origin.y);
            assert_eq!(store.visible_spans()?, visible_text);
            assert_eq!(store.owned_caret()?.unwrap().top, -email.area.get().top);
            // The border remains on the page after the text disappears.
            let view = Viewport::read(hwnd)?;
            window.move_to(
                view.offset + (email.area.get().bottom as f32 / view.scale()).round() as i32 - 1,
            )?;
            settle(form)?;
            paint()?;
            assert!(email.area.get().bottom > 0);
            assert_eq!(extent()?, RECT::default());
            check_visibility(false)?;
            hide(form)?;
            press_key(window, email, VK_Z, true, false, 1)?;
            visible(email.hwnd, settle(form)?)?;
        }
        SendMessageW(hwnd, WM_VSCROLL, Some(WPARAM(SB_TOP.0 as usize)), None);
        settle(form)?;
    }
    window.change_text_size(1.)?;
    assert!(settle(form)? == initial);
    assert_eq!(email.area.get(), original);
    assert_eq!(font_height(), normal);
    assert_eq!(store.value()?, "draft");
    assert_eq!(store.selection(), 1..4);
    email.handle(window, WM_PAINT, WPARAM(0), LPARAM(0))?;
    assert!(!store.span_rects(0..5)?.is_empty());
    let _ = ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
    assert!(IsIconic(hwnd).as_bool());
    check_visibility(true)?;
    assert!(store.span_rects(0..5)?.is_empty());
    assert!(store.visible_spans()?.iter().all(|r| r.is_empty()));
    assert!(store.undo()?);
    assert_eq!(store.value()?, "");
    Ok(())
}

pub(super) unsafe fn check_text_size(window: &Window) -> Result<()> {
    let settings = window.settings.as_ref().unwrap();
    assert!(settings.token.is_some(), "missing text size subscription");
    let actual = settings.source.TextScaleFactor()? as f32;
    assert_eq!(Viewport::read(window.hwnd)?.text_scale, actual);
    let fields = &window.children().fields;
    let (subject, message) = (&fields[0], &fields[1]);
    window.change_text_size(1.)?;
    window.activate(1);
    let store = message.store();
    let start = store.value()?;
    store.select_span(0..0)?;
    store.insert("Hi ")?;
    store.select_span(0..3)?;
    UpdateWindow(message.hwnd).ok()?;
    let original = store.selection_bounds()?;
    for scale in [2., 2.25, 1.] {
        window.change_text_size(scale)?;
        assert!(store.selection_bounds().is_err(), "stale text bounds");
        UpdateWindow(message.hwnd).ok()?;
        assert_eq!(GetFocus(), message.hwnd);
        assert_eq!(store.selection(), 0..3);
        assert_eq!(store.value()?, format!("Hi {start}"));
        let bounds = store.selection_bounds()?;
        let height = bounds.bottom - bounds.top;
        let expected = ((original.bottom - original.top) as f32 * scale).round();
        assert!((height as f32 - expected).abs() <= 2.);
        if scale == 1. {
            assert_eq!(bounds, original);
        }
    }
    assert!(store.undo()?);
    assert_eq!(store.value()?, start);

    window.activate(0);
    UpdateWindow(subject.hwnd).ok()?;
    let before = caret(subject.hwnd)?;
    window.change_text_size(2.25)?;
    UpdateWindow(subject.hwnd).ok()?;
    let after = caret(subject.hwnd)?;
    let field = subject.area.get();
    assert!(after.bottom - after.top > before.bottom - before.top);
    assert!(after.top >= 2 && after.bottom <= field.bottom - field.top - 2);
    SendMessageW(window.hwnd, TEXT_SIZE, None, None);
    assert_eq!(Viewport::read(window.hwnd)?.text_scale, actual);
    Ok(())
}

#[cfg(feature = "gpu-fields")]
#[test]
#[ignore = "run alone in a signed-in Windows session with hardware Direct2D"]
fn seeded_display_change_recovers_the_field_device() -> Result<()> {
    run(include_str!("../../letter.contract"), Trial::Recovery)
}

#[cfg(feature = "gpu-fields")]
pub(super) unsafe fn check_recovery(window: &Window) -> Result<()> {
    assert!(window.session_events, "missing session subscription");
    let fields = &window.children().fields;
    let (subject, message) = (&fields[0], &fields[1]);
    window.activate(1);
    let store = message.store();
    let start = store.value()?;
    store.select_span(0..0)?;
    store.insert("Hi ")?;
    store.select_span(0..3)?;
    let pixels = || -> Result<_> {
        UpdateWindow(message.hwnd).ok()?;
        let mut area = RECT::default();
        GetClientRect(message.hwnd, &mut area)?;
        readback::pixels_across(message.hwnd, area, area.right)
    };
    UpdateWindow(subject.hwnd).ok()?;
    let selected = pixels()?;
    assert!(selected.contains(&GetSysColor(COLOR_HIGHLIGHT)));
    let bounds = store.selection_bounds()?;
    assert!(window.device.active());
    SendMessageW(
        window.hwnd,
        WM_WTSSESSION_CHANGE,
        Some(WPARAM(WTS_SESSION_LOCK as usize)),
        None,
    );
    assert!(window.device.active());
    for (event, connected) in [
        (0, true),
        (WTS_CONSOLE_DISCONNECT, false),
        (0, false),
        (WTS_REMOTE_CONNECT, true),
        (WTS_REMOTE_DISCONNECT, false),
        (WTS_CONSOLE_CONNECT, true),
    ] {
        let msg = if event == 0 {
            WM_DISPLAYCHANGE
        } else {
            WM_WTSSESSION_CHANGE
        };
        SendMessageW(window.hwnd, msg, Some(WPARAM(event as usize)), None);
        assert!(!window.device.active(), "retained target after {event}");
        assert!(store.selection_bounds().is_err(), "stale geometry");
        let after = pixels()?;
        assert_eq!(window.device.active(), connected);
        if connected {
            assert!(after == selected);
        }
        assert!(after.contains(&GetSysColor(COLOR_HIGHLIGHT)));
        assert_eq!(store.selection_bounds()?, bounds);
        assert_eq!(store.selection(), 0..3);
        assert_eq!(GetFocus(), message.hwnd);
        assert_eq!(store.value()?, format!("Hi {start}"));
    }
    restore_fields(window, &selected, pixels)?;
    assert!(store.undo()?);
    assert_eq!(store.value()?, start);
    Ok(())
}

pub(super) unsafe fn check_contrast(window: &Window, page: Page) -> Result<()> {
    let mut stale = Viewport::read(window.hwnd)?;
    stale.contrast = if stale.contrast.is_some() {
        None
    } else {
        Some(Contrast {
            paper: COLORREF(0),
            text: COLORREF(0xffffff),
        })
    };
    let (_, shown) = held::frame(window.hwnd, page, stale, || Ok(()))?;
    assert!(shown.is_none());
    let fields = &window.children().fields;
    let (hint, note) = (&fields[0], &fields[1]);
    let pixels = |field: &Control| -> Result<(usize, Vec<u32>)> {
        let mut area = RECT::default();
        GetClientRect(field.hwnd, &mut area)?;
        UpdateWindow(field.hwnd).ok()?;
        Ok((
            area.right as usize,
            readback::pixels_across(field.hwnd, area, area.right)?,
        ))
    };
    window.activate(1);
    let store = note.store();
    let original = store.value()?;
    let select = |range| -> Result<_> {
        store.select_span(range)?;
        InvalidateRect(Some(note.hwnd), None, false).ok()?;
        pixels(note)
    };
    let original_hint = pixels(hint)?;
    let before = select(0..6)?;
    let bounds = store.selection_bounds()?;
    for (paper, text) in [(0x26170c, 0xaaeaff), (0xb9f4ff, 0x421006)] {
        let colors = Contrast {
            paper: COLORREF(paper),
            text: COLORREF(text),
        };
        window.change_colors(Some(colors))?;
        assert_eq!(store.selection_bounds()?, bounds);
        let selected = pixels(note)?;
        assert_eq!(store.selection(), 0..6);
        assert_eq!(store.selection_bounds()?, bounds);
        assert_eq!(GetFocus(), note.hwnd);
        assert!(selected.1.contains(&GetSysColor(COLOR_HIGHLIGHT)));
        let hint_ink = pixels(hint)?;
        assert_eq!(hint_ink.1[1 + hint_ink.0], paper, "single border");
        assert_eq!(selected.1[1 + selected.0], text, "double focus border");
        for (width, image) in [&hint_ink, &selected, &select(0..2)?, &select(2..2)?] {
            assert_eq!(image[0], text, "field border");
            let rows = image.chunks_exact(*width);
            let inside = rows.len() - 6;
            let mut content = rows.skip(3).take(inside).flat_map(|row| &row[3..width - 3]);
            assert!(content.clone().filter(|&&p| p == paper).count() > image.len() / 2);
            assert!(
                content.any(|&p| p == text),
                "missing text inside the border"
            );
        }
        assert!(select(0..6)? == selected);
    }
    SendMessageW(window.hwnd, WM_SYSCOLORCHANGE, None, None);
    assert!(pixels(hint)? == original_hint);
    assert!(pixels(note)? == before);
    assert_eq!(store.value()?, original);
    Ok(())
}

#[cfg(feature = "markdown")]
#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_markdown_repaints_unchanged_text_after_a_fence_edit() -> Result<()> {
    let source = include_str!("../../letter.contract")
        .replace("textarea value", r#"textarea markup="markdown" value"#)
        .replace("A walk by the river?", r"``\n\n*future*");
    run(&source, Trial::Markdown)
}

#[cfg(feature = "markdown")]
pub(super) unsafe fn check_markdown(window: &Window) -> Result<()> {
    let note = &window.children().fields[1];
    window.activate(1);
    let store = note.store();
    let text: ITextProvider2 = note
        .automation()
        .GetPatternProvider(UIA_TextPattern2Id)?
        .cast()?;
    let row = |ticks: &str| -> Result<_> {
        InvalidateRect(Some(note.hwnd), None, false).ok()?;
        UpdateWindow(note.hwnd).ok()?;
        let expected = format!("{ticks}\n\n*future*");
        assert_eq!(store.value()?, expected);
        assert_eq!(text.DocumentRange()?.GetText(-1)?.to_string(), expected);
        let offset = ticks.len() + 2;
        let rows = store.span_rects(offset..offset + 8)?;
        assert_eq!(rows.len(), 1);
        let mut area = RECT::default();
        GetClientRect(note.hwnd, &mut area)?;
        let mut origin = POINT::default();
        ClientToScreen(note.hwnd, &mut origin).ok()?;
        area.top = rows[0].top - origin.y;
        area.bottom = rows[0].bottom - origin.y;
        assert!(area.top >= 0 && area.bottom > area.top);
        let pixels = readback::pixels_across(note.hwnd, area, area.right)?;
        let width = area.right as usize;
        assert!(pixels
            .chunks_exact(width)
            .any(|row| row[3..width - 3].iter().any(|&p| p != row[3])));
        Ok(pixels)
    };
    store.select_span(2..2)?;
    let before = row("``")?;
    store.insert("`")?;
    let code = row("```")?;
    assert!(code != before, "stale emphasis after opening a fence");
    assert!(store.undo()?);
    assert!(row("``")? == before);
    assert!(store.redo()?);
    assert!(row("```")? == code);
    long_markdown(window, note, &text)
}

pub(super) fn run(source: &str, trial: Trial<'_>) -> Result<()> {
    let plan = contract::compile(source).unwrap();
    run_plan(FormPlan::decode(&plan.encode()).unwrap(), trial)
}

pub(super) fn run_plan(plan: FormPlan, trial: Trial<'_>) -> Result<()> {
    let _desktop = isolated::enter()?;
    unsafe {
        exact_windows::with_window(Some(root), |hwnd| {
            check_form(HWND(hwnd), plan, trial).map_err(|e| e.to_string())
        })
        .unwrap();
        UnregisterClassW(w!("ExactField"), Some(GetModuleHandleW(None)?.into()))?;
    }
    Ok(())
}

pub(super) unsafe fn press_key(
    window: &Window,
    note: &Control,
    key: VIRTUAL_KEY,
    ctrl: bool,
    shift: bool,
    count: isize,
) -> Result<()> {
    let hwnd = note.hwnd;
    let mut saved = [0; 256];
    GetKeyboardState(&mut saved)?;
    let mut keys = [0; 256];
    if ctrl {
        keys[VK_CONTROL.0 as usize] = 0x80;
    }
    if shift {
        keys[VK_SHIFT.0 as usize] = 0x80;
    }
    SetKeyboardState(&keys)?;
    let result = note.key(
        window,
        &MSG {
            hwnd,
            message: WM_KEYDOWN,
            wParam: WPARAM(key.0 as usize),
            lParam: LPARAM(count),
            ..Default::default()
        },
    );
    SetKeyboardState(&saved)?;
    assert!(result?);
    Ok(())
}

#[test]
#[ignore = "run alone on Windows with TSF, an English keyboard and its spelling dictionary"]
fn seeded_spelling_replaces_only_the_menu_selection() -> Result<()> {
    let source = include_str!("../../letter.contract")
        .replace("Weekend plans", "speling")
        .replace("A walk by the river?", "A speling test.");
    run(&source, Trial::Spelling)
}

pub(super) unsafe fn check_spelling(window: &Window, events: &Receiver<Event>) -> Result<()> {
    let fields = &window.children().fields;
    struct Layout(HKL);
    impl Drop for Layout {
        fn drop(&mut self) {
            unsafe {
                let _ = ActivateKeyboardLayout(self.0, ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0));
            }
        }
    }
    let mut layouts = vec![HKL::default(); GetKeyboardLayoutList(None) as usize];
    let count = GetKeyboardLayoutList(Some(&mut layouts));
    let english = layouts[..count as usize]
        .iter()
        .find(|h| h.0 as u16 == 0x0409)
        .expect("US English keyboard is not loaded");
    let _restore = Layout(ActivateKeyboardLayout(
        *english,
        ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0),
    )?);
    let correction = |menu| {
        (0..GetMenuItemCount(Some(menu))).find_map(|i| {
            let mut name = [0; 128];
            let n = GetMenuStringW(menu, i as u32, Some(&mut name), MF_BYPOSITION);
            (String::from_utf16_lossy(&name[..n as usize]) == "spelling")
                .then(|| GetMenuItemID(menu, i))
        })
    };
    window.activate(0);
    fields[0].store().select_span(0..7)?;
    let no_suggestions = |menu, _| {
        assert_eq!(correction(menu), None);
        0
    };
    fields[0].menu_with(window, LPARAM(-1), no_suggestions)?;
    window.activate(1);
    let note = &fields[1];
    let store = note.store();
    store.select_span(0..9)?;
    note.menu_with(window, LPARAM(-1), no_suggestions)?;
    store.select_span(2..9)?;
    store.set_limit("A speling test.".len());
    note.menu_with(window, LPARAM(-1), no_suggestions)?;
    store.set_limit("A spelling test.".len());
    note.menu_with(window, LPARAM(-1), |menu, _| {
        let id = correction(menu).expect("English spelling suggestion");
        store.select_span(0..1).unwrap();
        id
    })?;
    assert_eq!(store.selected_text()?, "A");
    assert!(events.try_iter().all(|e| !matches!(e, Event::Edit(_))));
    let expect_edit = |range, word| {
        let mut edits = events.try_iter().filter_map(|event| match event {
            Event::Edit(edit) => Some(edit),
            _ => None,
        });
        let edit = edits.next().expect("one spelling edit");
        assert_eq!(edit.replaced, range);
        assert_eq!(edit.inserted, word);
        assert!(edits.next().is_none());
    };
    store.select_span(2..9)?;
    note.menu_with(window, LPARAM(-1), |menu, _| correction(menu).unwrap())?;
    expect_edit(2..9, "spelling");
    press_key(window, note, VK_Z, true, false, 1)?;
    expect_edit(2..10, "speling");
    press_key(window, note, VK_Y, true, false, 1)?;
    expect_edit(2..9, "spelling");
    Ok(())
}

pub(super) unsafe fn check_read_only(window: &Window, events: &Receiver<Event>) -> Result<()> {
    let fields = &window.children().fields;
    let note = &fields[1];
    window.activate(0);
    window.tab(Some(fields[0].hwnd), false)?;
    // The private desktop never becomes the input desktop. Its thread
    // can still hold focus and a selection in either field.
    let background = |field: &Control| -> Result<()> {
        assert_eq!(GetFocus(), field.hwnd);
        assert_ne!(GetForegroundWindow(), window.hwnd);
        let provider = field.automation();
        let focused = bool::try_from(&provider.GetPropertyValue(UIA_HasKeyboardFocusPropertyId)?)?;
        let text: ITextProvider2 = provider.GetPatternProvider(UIA_TextPattern2Id)?.cast()?;
        let mut active = Default::default();
        let caret = text.GetCaretRange(&mut active)?;
        assert_eq!((focused, active.as_bool()), (false, false));
        assert!(caret.GetText(-1)?.is_empty());
        let prefix = text.DocumentRange()?;
        prefix.MoveEndpointByRange(
            TextPatternRangeEndpoint_End,
            &caret,
            TextPatternRangeEndpoint_Start,
        )?;
        assert_eq!(prefix.GetText(-1)?.len(), field.store().caret_offset());
        Ok(())
    };
    let press = |key| press_key(window, note, key, false, false, 1);
    let selected = |expected| -> Result<()> {
        let mut copied = None;
        note.transfer_with(window, WM_COPY, |store| {
            copied = Some(store.selected_text()?);
            Ok(None)
        })?;
        assert_eq!(copied.as_deref(), Some(expected));
        Ok(())
    };
    press_key(window, note, VK_A, true, false, 1)?;
    background(note)?;
    selected("A walk by the river?")?;
    note.menu_with(window, LPARAM(-1), |menu, _| {
        let enabled = |id| GetMenuState(menu, id, MF_BYCOMMAND) & (MF_GRAYED | MF_DISABLED).0 == 0;
        assert!(enabled(WM_COPY));
        assert!(!enabled(WM_CUT) && !enabled(WM_CLEAR) && !enabled(WM_PASTE));
        WM_CUT
    })?;
    for command in [WM_CUT, WM_PASTE, WM_CLEAR] {
        note.transfer_with(window, command, |_| panic!("unexpected clipboard access"))?;
    }
    note.handle(window, WM_CHAR, WPARAM(65), LPARAM(1))?;
    note.handle(window, WM_UNICHAR, WPARAM(0x1f98a), LPARAM(1))?;
    for key in [VK_DELETE, VK_BACK, VK_RETURN] {
        press(key)?;
    }
    assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 0);
    selected("A walk by the river?")?;
    press(VK_LEFT)?;
    selected("")?;
    assert!(events
        .try_iter()
        .all(|event| matches!(event, Event::Paint(_))));
    press(VK_TAB)?;
    background(&fields[0])?;
    fields[0].handle(window, WM_CHAR, WPARAM(66), LPARAM(1))?;
    assert!(events
        .try_iter()
        .any(|event| matches!(event, Event::Edit(e) if e.inserted == "B")));
    Ok(())
}

pub(super) unsafe fn check(
    window: &Window,
    form: &mut Form,
    events: Receiver<Event>,
) -> Result<()> {
    // A pending paint anywhere on this thread would keep the wait for
    // the editor's next layout awake.
    UpdateWindow(window.hwnd).ok()?;
    for field in &window.children().fields {
        UpdateWindow(field.hwnd).ok()?;
    }
    window.activate(1);
    let note = &window.children().fields[1];
    let hwnd = note.hwnd;
    assert_eq!(GetFocus(), hwnd);
    let press = |key, ctrl, count| press_key(window, note, key, ctrl, false, count);
    let edits = || {
        events.try_iter().filter_map(|event| match event {
            Event::Edit(edit) => Some(edit),
            Event::Paint(_) => None,
            _ => panic!("unexpected form action"),
        })
    };
    let drain = |form: &mut Form, first: Option<Edit>| {
        let mut changes = Vec::new();
        for edit in first.into_iter().chain(edits()) {
            changes.push((edit.replaced.clone(), edit.inserted.clone()));
            form.edit(edit).unwrap();
        }
        changes
    };
    let paste = |form: &mut Form, text: &str| -> Result<()> {
        note.transfer_with(window, WM_PASTE, |store| {
            store.navigate(Motion::SelectAll, false)?;
            Ok(None)
        })?;
        note.transfer_with(window, WM_PASTE, |_| Ok(Some(text.to_owned())))?;
        assert_eq!(drain(form, None).len(), 1);
        Ok(())
    };
    let long = "Latin עברית كتب ".repeat(4096);
    let expected = long.encode_utf16().count();
    // Type before the paste is drawn. Backspace should restore WX
    // immediately and report just the deletion to the app.
    paste(form, &long)?;
    assert!(note.store().preparing());
    let mut carets = Vec::new();
    for (i, &ch) in b"WXY".iter().enumerate() {
        let at = expected + i;
        note.handle(window, WM_CHAR, WPARAM(ch as usize), LPARAM(1))?;
        assert_eq!(drain(form, None), [(at..at, char::from(ch).to_string())]);
        carets.push(settle(hwnd)?);
    }
    press(VK_BACK, false, 1)?;
    assert!(!note.store().preparing());
    assert_eq!(caret(hwnd)?, carets[1]);
    assert_eq!(
        drain(form, None),
        [(expected + 2..expected + 3, String::new())]
    );
    assert_eq!(note.store().value()?, format!("{long}WX"));

    // Leave room for both the pre-edit layout and the last paragraph.
    // Ctrl+End should restore the edited caret before another paint.
    note.store().invalidate_layout();
    let draft = "Latin עברית كتب ".repeat(512);
    let first = format!("A{draft}\n{}", "row\n".repeat(40));
    let text = format!("{first}B{draft}\n{draft}Z");
    let end = text.encode_utf16().count();
    paste(form, &text)?;
    let before = settle(hwnd)?;
    note.handle(window, WM_CHAR, WPARAM(b'W' as usize), LPARAM(1))?;
    assert_eq!(drain(form, None), [(end..end, "W".into())]);
    let edited = settle(hwnd)?;
    // Reverse the jump before submission, then before the reply is painted.
    for (submit, shift) in [(false, false), (true, true)] {
        press_key(window, note, VK_HOME, true, shift, 1)?;
        if submit {
            paint(hwnd)?;
        }
        assert!(note.store().preparing());
        assert_eq!(note.store().selection(), 0..if shift { end + 1 } else { 0 });
        press_key(window, note, VK_END, true, shift, 1)?;
        assert!(
            !note.store().preparing(),
            "return waited, submitted={submit}"
        );
        assert_eq!(caret(hwnd)?, edited);
        assert_eq!(
            note.store().painted_selection().unwrap().0,
            end + 1..end + 1
        );
        assert!(drain(form, None).is_empty());
    }
    // A jump to a different cold paragraph must request its own paint.
    press(VK_HOME, true, 1)?;
    paint(hwnd)?;
    ValidateRect(Some(hwnd), None).ok()?;
    press(VK_DOWN, true, 41)?;
    assert!(
        GetUpdateRect(hwnd, None, false).as_bool(),
        "missing redirect"
    );
    let middle = first.encode_utf16().count();
    assert_eq!(note.store().selection(), middle..middle);
    settle(hwnd)?;
    assert_eq!(note.store().painted_selection().unwrap().0, middle..middle);
    press(VK_END, true, 1)?;
    assert!(!note.store().preparing());
    assert_eq!(caret(hwnd)?, edited);
    press(VK_HOME, true, 1)?;
    settle(hwnd)?;
    press(VK_END, true, 1)?;
    assert!(!note.store().preparing());
    assert_eq!(caret(hwnd)?, edited);
    assert!(drain(form, None).is_empty());
    press(VK_Z, true, 1)?;
    assert_eq!(caret(hwnd)?, before);
    assert_eq!(drain(form, None), [(end..end + 1, String::new())]);
    assert_eq!(note.store().value()?, text);

    let mut late = Vec::new();
    for tail in [" ", "🦊", "👩‍🚒", "e\u{301}", "🇬🇧"] {
        let text = format!("{long}{tail}");
        let start = Instant::now();
        paste(form, &text)?;
        press(VK_LEFT, false, 1)?;
        note.handle(window, WM_CHAR, WPARAM(b'X' as usize), LPARAM(1))?;
        let first = edits().next();
        if first.is_none() {
            late.push(tail);
        }
        let placed = settle(hwnd)?;
        GdiFlush().ok()?;
        println!(
            "{expected} units before {tail}, through flush {:?}",
            start.elapsed()
        );
        assert_eq!(drain(form, first), [(expected..expected, "X".into())]);
        assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
        settle(hwnd)?;
        assert_eq!(drain(form, None), [(expected..expected + 1, String::new())]);
        press(VK_END, true, 1)?;
        press(VK_LEFT, false, 1)?;
        note.handle(window, WM_CHAR, WPARAM(b'X' as usize), LPARAM(1))?;
        assert_eq!(settle(hwnd)?, placed);
        assert_eq!(drain(form, None), [(expected..expected, "X".into())]);
    }
    assert!(late.is_empty(), "Left waited for layout before {late:?}");

    // Compare both active ends before and after layout, across a hard
    // break and with one visible left-to-right endpoint on the same line.
    for (i, (key, reverse)) in [
        (VK_LEFT, false),
        (VK_RIGHT, false),
        (VK_LEFT, true),
        (VK_RIGHT, true),
    ]
    .into_iter()
    .cycle()
    .take(8)
    .enumerate()
    {
        let body = "Latin עברית كتب ".repeat(256);
        let text = match i {
            0..4 => format!("אבג{i}{body}\n🦊{body}{i} كتب"),
            4 | 5 => format!("Αθήνα{i}{body} كتب"),
            _ => format!("אבג{i}{body}東京"),
        };
        let end = text.encode_utf16().count();
        let at = if key == VK_LEFT { 0 } else { end };
        paste(form, &text)?;
        let select = || {
            if reverse {
                press_key(window, note, VK_HOME, true, true, 1)
            } else {
                press(VK_A, true, 1)
            }
        };
        assert!(note.store().preparing());
        select()?;
        assert_eq!(note.store().selection(), 0..end);
        press(key, false, 1)?;
        assert_eq!(
            note.store().selection(),
            at..at,
            "waiting for {key:?}, reversed={reverse}"
        );
        assert!(note.store().preparing());
        assert_eq!(
            note.store().selection_bounds().unwrap_err().code(),
            TS_E_NOLAYOUT
        );
        note.handle(window, WM_CHAR, WPARAM(b'X' as usize), LPARAM(1))?;
        assert_eq!(drain(form, None), [(at..at, "X".into())]);
        let placed = settle(hwnd)?;
        assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
        settle(hwnd)?;
        assert_eq!(drain(form, None), [(at..at + 1, String::new())]);
        press(VK_END, true, 1)?;
        settle(hwnd)?;
        select()?;
        while note.store().preparing() {
            paint(hwnd)?;
        }
        assert_eq!(note.store().painted_selection().unwrap().0, 0..end);
        press(key, false, 1)?;
        note.handle(window, WM_CHAR, WPARAM(b'X' as usize), LPARAM(1))?;
        assert_eq!(settle(hwnd)?, placed);
        assert_eq!(drain(form, None), [(at..at, "X".into())]);
    }
    // Jump back to a word, step into it, then select that letter
    // from its other side. Replay with painted rows after Undo.
    for (prefix, first, rest, step, back) in [
        ("", "d", "raft", VK_RIGHT, VK_LEFT),
        ("", "ש", "לום", VK_LEFT, VK_RIGHT),
        ("", "ك", "تب", VK_LEFT, VK_RIGHT),
        ("\u{202e}ABC\r\n", "h", "ello", VK_RIGHT, VK_LEFT),
        ("\u{2067}ABC\n", "ע", "ברית", VK_LEFT, VK_RIGHT),
        ("\u{2067}123\u{2069} ", "d", "raft", VK_RIGHT, VK_LEFT),
        ("\u{2066}", "י", "רושלים", VK_LEFT, VK_RIGHT),
        ("\u{202b}", "d", "raft", VK_RIGHT, VK_LEFT),
        ("", "e\u{301}", "cole", VK_RIGHT, VK_LEFT),
        ("", "ס\u{5b5}", "פ\u{5b6}ר", VK_LEFT, VK_RIGHT),
        ("\u{2066}", "ك\u{64f}", "تب", VK_LEFT, VK_RIGHT),
    ] {
        let before = format!("{prefix}{}", "Latin עברית كتب ".repeat(256));
        let expected = before.encode_utf16().count();
        let letter = expected..expected + first.encode_utf16().count();
        let text = format!("{before}{first}{rest}");
        paste(form, &text)?;
        let replace = || -> Result<()> {
            press(VK_LEFT, true, 1)?;
            assert_eq!(note.store().selection(), expected..expected);
            press(step, false, 1)?;
            press_key(window, note, back, false, true, 1)?;
            assert_eq!(note.store().selection(), letter);
            note.handle(window, WM_CHAR, WPARAM(b'X' as usize), LPARAM(1))?;
            Ok(())
        };
        replace()?;
        assert!(note.store().preparing());
        assert_eq!(drain(form, None), [(letter.clone(), "X".into())]);
        let placed = settle(hwnd)?;
        assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
        // Undo restores the selected letter, so there is no caret.
        while note.store().preparing() {
            paint(hwnd)?;
        }
        assert_eq!(note.store().painted_selection().unwrap().0, letter);
        assert_eq!(
            drain(form, None),
            [(expected..expected + 1, first.to_owned())]
        );
        press(VK_END, true, 1)?;
        settle(hwnd)?;
        replace()?;
        assert_eq!(settle(hwnd)?, placed);
        assert_eq!(drain(form, None), [(letter, "X".into())]);
    }
    // The break before a selected paragraph is outside the selection.
    // Its endpoints may be in visual order only after layout.
    let text = format!("first\nאבג{long}");
    paste(form, &text)?;
    press_key(window, note, VK_UP, true, true, 1)?;
    let selected = note.store().selection();
    assert_eq!(selected, 6..text.encode_utf16().count());
    press(VK_LEFT, false, 1)?;
    assert_eq!(note.store().selection(), selected);
    settle(hwnd)?;
    assert_eq!(note.store().selection(), 6..6);

    let mut early = Vec::new();
    let mut times = Vec::new();
    for (index, (key, ctrl)) in [
        (VK_BACK, false),
        (VK_DELETE, false),
        (VK_RETURN, false),
        (VK_BACK, true),
        (VK_DELETE, true),
    ]
    .into_iter()
    .enumerate()
    {
        let text = format!(
            "{index} {}{}",
            "Latin עברית كتب ".repeat(4096),
            "alpha beta ".repeat(30)
        );
        paste(form, &text)?;
        let mut reference = None;
        for queued in [true, false] {
            if !queued {
                press(VK_END, true, 1)?;
                settle(hwnd)?;
            }
            press(VK_UP, false, 1)?;
            press(VK_HOME, false, 1)?;
            let before = (!queued).then(|| caret(hwnd).unwrap());
            let start = Instant::now();
            press(key, ctrl, 2)?;
            let dispatch = start.elapsed();
            // Keep engine work outside both timings, even on a failing build.
            let first = edits().next();
            if queued && first.is_some() {
                early.push((key, ctrl));
            }
            if !queued {
                settle(hwnd)?;
            }
            for unit in "🦊".encode_utf16() {
                note.handle(window, WM_CHAR, WPARAM(unit as usize), LPARAM(1))?;
            }
            let after = settle(hwnd)?;
            GdiFlush().ok()?;
            times.push((key, ctrl, queued, dispatch, start.elapsed()));
            let changes = drain(form, first);
            assert_eq!(changes.len(), 2);
            let (at, inserted) = &changes[0];
            if key == VK_RETURN {
                assert!(at.is_empty());
                assert_eq!(inserted, "\n\n");
            } else {
                assert!(inserted.is_empty());
                assert!(if ctrl { at.len() > 2 } else { at.len() == 2 });
            }
            assert_eq!(changes[1].1, "🦊");
            let point = at.start + inserted.len();
            assert_eq!(changes[1].0, point..point);

            for _ in 0..2 {
                assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
                settle(hwnd)?;
                assert_eq!(drain(form, None).len(), 1);
            }
            let restored = caret(hwnd)?;
            note.transfer_with(window, WM_PASTE, |store| {
                assert!(store.value()? == text);
                Ok(None)
            })?;
            if let Some(before) = before {
                assert_eq!(before, restored);
            }
            let result = (changes, after, restored);
            if queued {
                reference = Some(result);
            } else {
                assert_eq!(reference, Some(result));
            }
        }
    }
    for (key, ctrl, queued, dispatch, total) in times {
        println!(
            "{key:?} ctrl={ctrl} queued={queued} dispatch {dispatch:?}, through flush {total:?}"
        );
    }
    assert!(early.is_empty(), "shaped during key dispatch {early:?}");

    let text = format!("{long}{}", "alpha beta ".repeat(30));
    paste(form, &text)?;
    let mut reference = None;
    for queued in [true, false] {
        if !queued {
            press(VK_END, true, 1)?;
            settle(hwnd)?;
        }
        press(VK_UP, false, 1)?;
        press(VK_HOME, false, 1)?;
        press(VK_BACK, true, 2)?;
        let start = Instant::now();
        press(VK_Z, true, 1)?;
        press(VK_Y, true, 1)?;
        press(VK_Z, true, 1)?;
        press_key(window, note, VK_Z, true, true, 1)?;
        let dispatch = start.elapsed();
        if queued {
            assert!(edits().next().is_none(), "history forced pending rows");
        }
        let placed = settle(hwnd)?;
        GdiFlush().ok()?;
        println!(
            "history queued={queued} dispatch {dispatch:?}, through flush {:?}",
            start.elapsed()
        );
        let changes = drain(form, None);
        let [delete, undo, redo, again, shifted] = changes.as_slice() else {
            panic!("history lost a change");
        };
        assert!(delete.0.len() > 2 && delete.1.is_empty());
        assert_eq!(undo.0, delete.0.start..delete.0.start);
        let units = text.encode_utf16().collect::<Vec<_>>();
        assert_eq!(
            undo.1,
            String::from_utf16(&units[delete.0.clone()]).unwrap()
        );
        assert_eq!(delete, redo);
        assert_eq!(undo, again);
        assert_eq!(redo, shifted);
        assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
        let restored = settle(hwnd)?;
        assert_eq!(drain(form, None), std::slice::from_ref(undo));
        let result = (changes, placed, restored);
        if queued {
            reference = Some(result);
        } else {
            assert_eq!(reference, Some(result));
        }
    }

    // A synchronous Undo must see the result of the queued Redo.
    paste(form, &"A".repeat(16384))?;
    press(VK_HOME, false, 1)?;
    press(VK_BACK, false, 1)?;
    press(VK_Z, true, 2)?;
    press(VK_Y, true, 2)?;
    assert!(edits().next().is_none());
    assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
    let changes = drain(form, None);
    assert_eq!(changes.len(), 4);
    assert_eq!(changes[0], changes[2]);
    assert_eq!(changes[1], changes[3]);
    assert_eq!(changes[3].1, "A");
    settle(hwnd)?;

    // Tab must finish the old field's queue before handing off focus.
    paste(form, &"W".repeat(16384))?;
    press(VK_UP, false, 1)?;
    press(VK_HOME, false, 1)?;
    press(VK_DELETE, false, 3)?;
    press(VK_RETURN, false, 1)?;
    assert!(drain(form, None).is_empty());
    press(VK_TAB, false, 1)?;
    assert_eq!(GetFocus(), window.children().fields[0].hwnd);
    let changes = drain(form, None);
    let [(deleted, empty), (inserted, newline)] = &changes[..] else {
        panic!("lost edits during focus transfer");
    };
    assert!(deleted.len() == 3 && empty.is_empty());
    assert_eq!(*inserted, deleted.start..deleted.start);
    assert_eq!(newline, "\n");

    // A refused line break must still reveal the pending Home.
    window.activate(1);
    press(VK_HOME, true, 1)?;
    let left = settle(hwnd)?.left;
    paste(form, &"M".repeat(16384))?;
    note.set_limit(Some(16384));
    press(VK_HOME, false, 1)?;
    press(VK_RETURN, false, 2)?;
    assert_eq!(settle(hwnd)?.left, left);
    assert!(drain(form, None).is_empty());

    // Intercept the notification during movement or after X. Call
    // the live provider at that point, before the next queued key.
    note.set_limit(None);
    let manager: ITfThreadMgr = CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)?;
    manager.Activate()?;
    type Drain<'a> = Option<&'a dyn Fn() -> Result<()>>;
    let replay = |field: &Control, reply, mask, run_pump: Drain| -> Result<()> {
        let document = manager.GetFocus()?;
        let context = document.GetTop()?;
        let text = field.store().to_interface::<ITextStoreACP>();
        document.Pop(TF_POPF_ALL)?;
        let service = windows_core::ComObject::new(Listener {
            text: text.clone(),
            provider: field.automation(),
            reply,
            fired: Cell::new(false),
        });
        let sink = service.to_interface::<ITextStoreACPSink>();
        text.AdviseSink(&ITextStoreACPSink::IID, &sink, mask)?;
        let wait = || -> Result<()> {
            if let Some(run) = run_pump {
                return run();
            }
            if !matches!(reply, Reply::SelectAll) {
                return settle(field.hwnd).map(|_| ());
            }
            // A nonempty selection hides the system caret.
            let start = Instant::now();
            while !service.fired.get() || field.store().painted_selection().is_none() {
                assert!(start.elapsed().as_secs() < 10, "missing painted selection");
                paint(field.hwnd)?;
            }
            Ok(())
        };
        let placed = wait();
        text.UnadviseSink(&sink)?;
        document.Push(&context)?;
        manager.SetFocus(&document)?;
        placed?;
        assert!(service.fired.get());
        Ok(())
    };
    let store = note.store();
    for (sample, reply, mask, key, expected) in [
        ("B", Reply::Move, TS_AS_SEL_CHANGE, None, ""),
        ("C", Reply::Move, TS_AS_TEXT_CHANGE, None, "X"),
        ("D", Reply::Read, TS_AS_SEL_CHANGE, None, "XZ"),
        ("E", Reply::Repeat, TS_AS_SEL_CHANGE, None, "XZ"),
        ("F", Reply::Move, TS_AS_TEXT_CHANGE, Some(VK_DELETE), "X"),
        ("G", Reply::Move, TS_AS_TEXT_CHANGE, Some(VK_Z), "X"),
        ("H", Reply::Start, TS_AS_SEL_CHANGE, None, ""),
        ("I", Reply::SelectAll, TS_AS_SEL_CHANGE, None, ""),
        (
            "J",
            Reply::SelectAll,
            TS_AS_TEXT_CHANGE,
            Some(VK_DELETE),
            "X",
        ),
        ("K", Reply::SelectCaret, TS_AS_TEXT_CHANGE, None, "XZ"),
    ] {
        paste(form, &sample.repeat(16384))?;
        press(VK_HOME, false, 1)?;
        note.handle(window, WM_CHAR, WPARAM(b'X' as usize), LPARAM(1))?;
        if let Some(key) = key {
            press(key, key == VK_Z, 1)?;
        } else {
            note.handle(window, WM_CHAR, WPARAM(b'Z' as usize), LPARAM(1))?;
        }
        assert!(edits().next().is_none());
        replay(note, reply, mask, None)?;
        let delivered = drain(form, None);
        assert_eq!(delivered.len(), expected.len(), "splices for {sample}");
        let typed: String = delivered.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(typed, expected, "queued text for {sample}");
        let target = match reply {
            Reply::SelectAll => 0..16384 + expected.len(),
            Reply::Move => 1..1,
            _ => continue,
        };
        assert_eq!(store.selection(), target);
        note.handle(window, WM_CHAR, WPARAM(b'Y' as usize), LPARAM(1))?;
        assert_eq!(drain(form, None), [(target, "Y".to_owned())]);
    }

    // A single line also queues a visual Left at an uncertain bidi boundary.
    window.activate(0);
    let subject = &window.children().fields[0];
    subject.set_limit(None);
    for reply in [Reply::Replace, Reply::Invalid] {
        let text = "Latin עברית كتب ".repeat(1024) + &"!".repeat(65);
        let end = text.encode_utf16().count();
        subject.transfer_with(window, WM_PASTE, |store| {
            store.navigate(Motion::SelectAll, false)?;
            Ok(None)
        })?;
        subject.transfer_with(window, WM_PASTE, |_| Ok(Some(text)))?;
        assert_eq!(drain(form, None).len(), 1);
        press_key(window, subject, VK_LEFT, false, false, 1)?;
        for unit in b"XZ" {
            subject.handle(window, WM_CHAR, WPARAM(*unit as usize), LPARAM(1))?;
        }
        assert!(edits().next().is_none());
        replay(subject, reply, TS_AS_TEXT_CHANGE, None)?;
        let expected = if matches!(reply, Reply::Replace) {
            (0..end + 1, "Trip".to_owned())
        } else {
            (end..end, "Z".to_owned())
        };
        assert_eq!(
            drain(form, None),
            [(end - 1..end - 1, "X".to_owned()), expected]
        );
    }

    // Home needs the last wrapped row. The following surrogate pair
    // belongs in the draft even if the window closes before that paint.
    window.activate(1);
    paste(form, &"Q".repeat(16384))?;
    press(VK_HOME, false, 1)?;
    let character = |unit: u16| MSG {
        hwnd,
        message: WM_CHAR,
        wParam: WPARAM(unit as usize),
        lParam: LPARAM(1),
        ..Default::default()
    };
    let mut fox = "🦊".encode_utf16().map(character);
    note.characters(window, fox.next().unwrap(), || None)?;
    let mut late = Some(character(b'!' as u16));
    let following = note.characters(window, fox.next().unwrap(), || {
        SendMessageW(window.hwnd, WM_CLOSE, None, None);
        late.take()
    })?;
    assert_eq!(
        following.expect("read beyond close").wParam.0,
        b'!' as usize
    );
    assert!(edits().next().is_none());

    // Exit without posting a final message to the window.
    let worker = thread::spawn(move || {
        let mut inserted = None;
        loop {
            match events
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
            {
                Event::Paint(_) => (),
                Event::Edit(edit) => {
                    assert!(inserted.replace(edit).is_none());
                }
                Event::Close => break,
                _ => panic!("unexpected form action"),
            }
        }
        (inserted, events)
    });
    let close = || pump(window, &worker);
    replay(
        note,
        Reply::Close(window.hwnd),
        TS_AS_TEXT_CHANGE,
        Some(&close),
    )?;
    manager.Deactivate()?;
    let (edit, events) = worker.join().unwrap();
    let edit = edit.expect("close overtook the queued character");
    assert_eq!(edit.inserted, "🦊");
    assert!(edit.replaced.is_empty() && edit.replaced.start < 16384);
    form.edit(edit).unwrap();
    assert!(events.try_recv().is_err());
    Ok(())
}

#[derive(Clone, Copy)]
enum Reply {
    Close(HWND),
    Read,
    Repeat,
    Move,
    Start,
    SelectAll,
    SelectCaret,
    Replace,
    Invalid,
}

#[implement(ITextStoreACPSink, Agile = false)]
struct Listener {
    text: ITextStoreACP,
    provider: IRawElementProviderSimple,
    reply: Reply,
    fired: Cell<bool>,
}

impl ITextStoreACPSink_Impl for Listener_Impl {
    fn OnLockGranted(&self, _: TEXT_STORE_LOCK_FLAGS) -> Result<()> {
        unsafe {
            let mut selection = [TS_SELECTION_ACP::default()];
            let mut count = 0;
            self.text
                .GetSelection(TS_DEFAULT_SELECTION, &mut selection, &mut count)?;
            if count != 1 {
                return Err(E_UNEXPECTED.into());
            }
            match self.reply {
                Reply::Read => return Ok(()),
                Reply::Repeat => (),
                Reply::Start => selection[0].style.ase = TS_AE_START,
                Reply::Move => {
                    selection[0].acpStart = 1;
                    selection[0].acpEnd = 1;
                }
                _ => return Err(E_UNEXPECTED.into()),
            }
            self.text.SetSelection(&selection)
        }
    }

    fn OnSelectionChange(&self) -> Result<()> {
        if self.fired.replace(true) {
            return Ok(());
        }
        // An automation client can call the provider while the store
        // is notifying its sink, outside a TSF write lock.
        unsafe {
            match self.reply {
                Reply::Close(root) => {
                    SendMessageW(root, WM_CLOSE, None, None);
                    Ok(())
                }
                Reply::SelectAll | Reply::SelectCaret => {
                    let text: ITextProvider2 = self
                        .provider
                        .GetPatternProvider(UIA_TextPattern2Id)?
                        .cast()?;
                    let range = if matches!(self.reply, Reply::SelectAll) {
                        text.DocumentRange()?
                    } else {
                        text.GetCaretRange(&mut Default::default())?
                    };
                    range.Select()
                }
                Reply::Replace | Reply::Invalid => {
                    let value: IValueProvider = self
                        .provider
                        .GetPatternProvider(UIA_ValuePatternId)?
                        .cast()?;
                    if matches!(self.reply, Reply::Replace) {
                        return value.SetValue(w!("Trip"));
                    }
                    match value.SetValue(w!("one\ntwo")) {
                        Err(error) if error.code() == E_INVALIDARG => Ok(()),
                        _ => Err(E_UNEXPECTED.into()),
                    }
                }
                Reply::Read => self.text.RequestLock(TS_LF_SYNC | TS_LF_READ.0)?.ok(),
                _ => self.text.RequestLock(TS_LF_SYNC | TS_LF_READWRITE.0)?.ok(),
            }
        }
    }

    fn OnTextChange(&self, _: TEXT_STORE_TEXT_CHANGE_FLAGS, _: *const TS_TEXTCHANGE) -> Result<()> {
        self.OnSelectionChange()
    }
    fn OnLayoutChange(&self, _: TsLayoutCode, _: u32) -> Result<()> {
        Ok(())
    }
    fn OnStatusChange(&self, _: u32) -> Result<()> {
        Ok(())
    }
    fn OnAttrsChange(&self, _: i32, _: i32, _: u32, _: *const windows_core::GUID) -> Result<()> {
        Ok(())
    }
    fn OnStartEditTransaction(&self) -> Result<()> {
        Ok(())
    }
    fn OnEndEditTransaction(&self) -> Result<()> {
        Ok(())
    }
}
