//! Hold a real page on the presentation thread while the fields stay live.
#[path = "../../../tests/field/echo.rs"]
mod echo;
#[path = "../../../tests/field/keys.rs"]
mod keys;
use super::*;
use exact_windows_editor::tsf::Motion;
use keys::send;
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(20);

pub(super) unsafe fn pixel(hwnd: HWND, x: i32, mark: bool) -> COLORREF {
    let dc = GetDC(Some(hwnd));
    assert!(!dc.is_invalid());
    let marker = COLORREF(0xff00ff);
    if mark {
        SetPixel(dc, x, 4, marker);
    }
    let value = GetPixel(dc, x, 4);
    ReleaseDC(Some(hwnd), dc);
    assert_ne!(value.0, u32::MAX);
    if mark {
        assert_eq!(value, marker);
    }
    value
}

pub(super) unsafe fn frame(
    hwnd: HWND,
    page: Page,
    view: Viewport,
    during: impl FnOnce() -> Result<()>,
) -> Result<(Page, Option<Viewport>)> {
    let (held, waiting) = sync_channel(0);
    let (release, resume) = sync_channel(0);
    let (done, received) = sync_channel(1);
    let handle = hwnd.0 as usize;
    let presenter = thread::spawn(move || {
        let pages = std::iter::once_with(|| {
            held.send(()).unwrap();
            resume.recv_timeout(LIMIT).unwrap();
            (page, view)
        });
        paint::present(handle, pages, done)?;
        GdiFlush().ok()
    });
    waiting.recv_timeout(LIMIT).unwrap();
    let start = Instant::now();
    during()?;
    let client = Viewport::read(hwnd)?;
    let marker = pixel(hwnd, 4, true);
    let held = start.elapsed();
    release.send(()).unwrap();
    let (page, shown) = received.recv_timeout(LIMIT).unwrap();
    presenter.join().unwrap()?;
    let copied = pixel(hwnd, 4, false) != marker;
    println!(
        "Presenter held {:?}, size match {}, DPI match {}, copied {copied}",
        held,
        view.pixels == client.pixels,
        view.dpi == client.dpi
    );
    assert_eq!(copied, client == view, "wrong frame reached the window");
    assert!(
        shown == copied.then_some(view),
        "reply disagreed with the visible frame"
    );
    Ok((page, shown))
}

pub(super) unsafe fn typing(
    window: &Window,
    form: &mut Form,
    events: &Receiver<Event>,
    view: Viewport,
    show: impl Fn(&mut Form, Page, Option<Viewport>, bool) -> bool,
) -> Result<()> {
    let name = &window.fields.get().unwrap()[0];
    let hwnd = name.hwnd;
    let _ = SetForegroundWindow(window.hwnd);
    window.activate(0);
    let start = caret(hwnd)?;
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect)?;
    rect.left = start.left;
    rect.top = start.top.min(rect.bottom - 24);
    let select = || {
        name.transfer_with(window, WM_PASTE, |store| {
            store.navigate(Motion::SelectAll, false)?;
            Ok(None)
        })
    };
    let mut expected = Vec::new();
    let mut final_caret = start;
    let mut ink = None;
    let (page, displayed) = frame(window.hwnd, form.stage().unwrap(), view, || {
        let held = Instant::now();
        ink = Some(echo::exercise(
            hwnd,
            rect,
            select,
            |ch| {
                echo::type_character(
                    hwnd,
                    ch,
                    |msg| name.key(window, msg),
                    |unit, _| {
                        name.handle(window, WM_CHAR, WPARAM(unit as usize), LPARAM(0))?;
                        Ok(())
                    },
                )
            },
            |ch| expected.push(ch),
        )?);
        assert!(held.elapsed() >= Duration::from_millis(200));
        final_caret = caret(hwnd)?;
        window.activate(1);
        caret(window.fields.get().unwrap()[1].hwnd)?;
        // Exercise DPI invalidation without changing the monitor's scale.
        let mut outer = RECT::default();
        GetWindowRect(window.hwnd, &mut outer)?;
        let dpi = view.dpi as usize + 24;
        window.handle(
            window.hwnd,
            WM_DPICHANGED,
            WPARAM(dpi | (dpi << 16)),
            LPARAM(std::ptr::from_ref(&outer) as isize),
        )?;
        window.activate(0);
        assert_eq!(caret(hwnd)?, final_caret);
        Ok(())
    })?;
    show(form, page, displayed, true);
    assert_eq!(caret(hwnd)?, final_caret);
    ink.unwrap().check()?;
    let mut expected = expected.into_iter();
    let mut previous = 0;
    let mut repaint = false;
    for event in events.try_iter() {
        match event {
            Event::Edit(edit) => {
                let ch = expected.next().expect("extra edit");
                assert_eq!(edit.inserted, ch.to_string());
                assert_eq!(edit.replaced, 0..previous);
                previous = ch.len_utf16();
                form.edit(edit).unwrap();
            }
            Event::Paint(next) => {
                assert!(!repaint && next == view);
                repaint = true;
            }
            Event::Press { .. } | Event::Submit { .. } => panic!("typing submitted the form"),
            Event::Close => panic!("form closed during local echo"),
        }
    }
    assert!(expected.next().is_none(), "lost an edit");
    for _ in 0..5 {
        let page = form.stage().unwrap();
        let echoed = page.labels.iter().any(|label| label.text == "🦊");
        if !show(form, page, Some(view), std::mem::take(&mut repaint)) {
            assert!(echoed, "the last edit did not reach Contract");
            select()?;
            name.handle(window, WM_CLEAR, WPARAM(0), LPARAM(0))?;
            let Event::Edit(clear) = events.try_recv().unwrap() else {
                panic!("missing clear")
            };
            assert_eq!(clear.replaced, 0..2);
            form.edit(clear).unwrap();
            let cleared = form.stage().unwrap();
            assert!(cleared
                .labels
                .iter()
                .any(|l| l.text == "Your name will appear here"));
            assert!(!show(form, cleared, Some(view), false));
            assert_eq!(caret(hwnd)?, start);
            return Ok(());
        }
    }
    panic!("the delayed frame did not settle");
}

unsafe fn adjacent(window: &Window, field: &Control, events: &Receiver<Event>) -> Result<u64> {
    let hwnd = field.hwnd;
    let start = caret(hwnd)?;
    let unit = |u: u16| MSG {
        hwnd,
        message: WM_CHAR,
        wParam: WPARAM(u as usize),
        ..Default::default()
    };
    let send = |message, w, l| window.handle(hwnd, message, WPARAM(w), LPARAM(l));
    let probe = || send(WM_UNICHAR, UNICODE_NOCHAR as usize, 0);
    let high = "🦊".encode_utf16().next().unwrap();
    let low = "🦊".encode_utf16().last().unwrap();
    send(WM_CHAR, high as usize, 1)?;
    assert_eq!(probe()?.0, 1, "whole-character input unavailable");
    assert!(events.try_recv().is_err());
    send(WM_CHAR, low as usize, 1)?;
    for invalid in [0, 13, 0xd800, 0xdc00, 0x110000, usize::MAX] {
        assert_eq!(send(WM_UNICHAR, invalid, 1)?.0, 0);
    }
    assert_eq!(send(WM_UNICHAR, '🦊' as usize, 0x1e0002)?.0, 0);
    // A, BBB and the high surrogate fit. The low surrogate would
    // complete fifteen emoji in one edit and must start the next draw.
    let repeat = |u, flags| MSG {
        lParam: LPARAM(flags),
        ..unit(u)
    };
    let mut queue = [
        repeat('B' as u16, 0x300003),
        unit(high),
        repeat(low, 0x30000f),
    ]
    .into_iter();
    let before = caret(hwnd)?;
    let next = field
        .characters(window, unit('A' as u16), || {
            assert_eq!(caret(hwnd).unwrap(), before, "redrew between repeats");
            queue.next()
        })?
        .expect("split a repeated character across draws");
    assert_eq!(
        next.wParam.0, low as usize,
        "short repeats should share a draw"
    );
    assert_eq!(next.lParam.0, 0x30000f);
    assert!(queue.next().is_none());
    window.handle(hwnd, next.message, next.wParam, next.lParam)?;
    let copies = "🦊".repeat(15);
    for (at, text) in [(0, "🦊"), (2, "🦊🦊"), (6, "A"), (7, "BBB"), (10, &copies)] {
        let Event::Edit(edit) = events.try_recv().expect("missing typed text") else {
            panic!("expected an edit")
        };
        assert_eq!(edit.inserted, text);
        assert_eq!(edit.replaced, at..at);
    }
    assert!(events.try_recv().is_err());
    assert_eq!(send(WM_UNDO, 0, 0)?.0, 1);
    let Event::Edit(undo) = events.try_recv().unwrap() else {
        panic!("missing undo")
    };
    assert_eq!(undo.replaced, 0..40);
    assert_eq!(caret(hwnd)?, start);

    let mut exact = Some(repeat('q' as u16, 0x4000001f));
    let rest = field.characters(window, unit('p' as u16), || {
        Some(exact.take().expect("peeked past 32 units"))
    })?;
    assert!(rest.is_none() && exact.is_none());
    for (at, text) in [(0, "p".to_owned()), (1, "q".repeat(31))] {
        let Event::Edit(edit) = events.try_recv().unwrap() else {
            panic!("missing edit at {at}")
        };
        assert_eq!(edit.inserted, text);
        assert_eq!(edit.replaced, at..at);
    }
    assert_eq!(send(WM_UNDO, 0, 0)?.0, 1);
    let Event::Edit(undo) = events.try_recv().unwrap() else {
        panic!("missing repeat undo")
    };
    assert_eq!(undo.replaced, 0..32);
    assert_eq!(caret(hwnd)?, start);

    let key = |vk: VIRTUAL_KEY, flags| {
        field.key(
            window,
            &MSG {
                hwnd,
                message: WM_KEYDOWN,
                wParam: WPARAM(vk.0 as usize),
                lParam: LPARAM(flags),
                ..Default::default()
            },
        )
    };

    for forward in [false, true] {
        field.transfer_with(window, WM_PASTE, |_| Ok(Some("A🦊👩‍🚀B".into())))?;
        assert!(matches!(events.try_recv(), Ok(Event::Edit(_))));
        let arrow = if forward { VK_RIGHT } else { VK_LEFT };
        let edge = if forward { VK_HOME } else { VK_END };
        assert!(key(edge, 1)?);
        assert!(key(arrow, 0x40000002)?);
        field.transfer_with(window, WM_PASTE, |store| {
            assert_eq!(
                store.selection(),
                3..3,
                "held arrow split or skipped a cluster"
            );
            store.navigate(Motion::Right, true)?;
            assert_eq!(store.selection(), 3..8);
            Ok(None)
        })?;
        assert!(key(arrow, 0x40000002)?);
        field.transfer_with(window, WM_PASTE, |store| {
            let at = if forward { 9 } else { 1 };
            assert_eq!(store.selection(), at..at);
            Ok(None)
        })?;
        assert!(key(edge, 1)?);
        assert!(key(if forward { VK_DELETE } else { VK_BACK }, 0x40000002)?);
        let Event::Edit(deleted) = events.try_recv().unwrap() else {
            panic!("missing repeated deletion")
        };
        assert_eq!(deleted.replaced, if forward { 0..3 } else { 3..9 });
        assert!(deleted.inserted.is_empty());
        assert!(events.try_recv().is_err());
        assert_eq!(send(WM_UNDO, 0, 0)?.0, 1);
        let Event::Edit(restored) = events.try_recv().unwrap() else {
            panic!("missing repeated deletion undo")
        };
        assert_eq!(restored.inserted, if forward { "A🦊" } else { "👩‍🚀B" });
        assert_eq!(send(WM_UNDO, 0, 0)?.0, 1);
        let Event::Edit(cleared) = events.try_recv().unwrap() else {
            panic!("missing paste undo")
        };
        assert_eq!(cleared.replaced, 0..9);
        assert_eq!(caret(hwnd)?, start);
    }

    let mut messages = "🦊B".encode_utf16().map(unit).chain([MSG {
        hwnd,
        message: WM_KEYDOWN,
        wParam: WPARAM(VK_LEFT.0 as usize),
        ..Default::default()
    }]);
    let mut offset = 0;
    let mut expected = "A🦊B".chars();
    let boundary = field.characters(window, unit('A' as u16), || {
        if let Ok(event) = events.try_recv() {
            let Event::Edit(edit) = event else {
                panic!("expected an edit")
            };
            let ch = expected.next().unwrap();
            assert_eq!(edit.inserted, ch.to_string());
            assert_eq!(edit.replaced, offset..offset);
            offset += ch.len_utf16();
        }
        assert_eq!(caret(hwnd).unwrap(), start, "drew an intermediate caret");
        messages.next()
    })?;
    assert!(expected.next().is_none());
    assert_eq!(offset, 4);
    let key = boundary.expect("lost the following key");
    assert_eq!(key.message, WM_KEYDOWN);
    let after = caret(hwnd)?;
    assert!(after.left > start.left);
    assert!(field.key(window, &key)?);
    assert!(caret(hwnd)?.left < after.left);
    assert_eq!(field.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
    let Event::Edit(undo) = events.try_recv().unwrap() else {
        panic!("missing undo")
    };
    assert_eq!(undo.replaced, 0..4);
    assert_eq!(caret(hwnd)?, start);
    // The 32nd unit is half an emoji. Keep the high surrogate across
    // redraw, then return the character addressed to the other field.
    let mut queued = std::iter::repeat_n('x' as u16, 30)
        .chain("🦊".encode_utf16())
        .map(unit);
    assert!(field
        .characters(window, unit('x' as u16), || queued.next())?
        .is_none());
    let low = queued.next().expect("read past the input budget");
    assert!(queued.next().is_none());
    let mut other = Some(MSG {
        hwnd: window.fields.get().unwrap()[2].hwnd,
        ..unit('z' as u16)
    });
    let returned = field.characters(window, low, || other.take())?.unwrap();
    assert_eq!(returned.hwnd, window.fields.get().unwrap()[2].hwnd);
    assert_eq!(returned.wParam.0, 'z' as usize);
    for i in 0..32 {
        let Event::Edit(edit) = events.try_recv().unwrap() else {
            panic!("lost character")
        };
        assert_eq!(edit.replaced, i..i);
        assert_eq!(edit.inserted, if i == 31 { "🦊" } else { "x" });
    }
    assert_eq!(field.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
    let Event::Edit(undo) = events.try_recv().unwrap() else {
        panic!("missing burst undo")
    };
    assert_eq!(undo.replaced, 0..33);
    assert_eq!(caret(hwnd)?, start);
    Ok(undo.revision)
}

pub(super) unsafe fn burst(
    window: &Window,
    form: &mut Form,
    events: &Receiver<Event>,
    show: impl Fn(&mut Form, Page, Option<Viewport>, bool) -> bool,
) -> Result<()> {
    window.activate(0);
    let field = &window.fields.get().unwrap()[0];
    field.transfer_with(window, WM_PASTE, |store| {
        store.navigate(Motion::SelectAll, false)?;
        Ok(None)
    })?;
    field.handle(window, WM_CLEAR, WPARAM(0), LPARAM(0))?;
    let Event::Edit(clear) = events.try_recv().unwrap() else {
        panic!("missing initial clear")
    };
    assert!(events.try_recv().is_err());
    let revision = adjacent(window, field, events)?;
    window.redraw.set(Redraw::Idle);
    let hwnd = window.hwnd;
    let view = Viewport::read(hwnd)?;
    let text = "a🦊".repeat(192);
    let resize_at = 280;
    let (held, displayed) = frame(hwnd, form.stage().unwrap(), view, || {
        for (i, ch) in text.chars().enumerate() {
            if i == resize_at {
                let mut outer = RECT::default();
                GetWindowRect(hwnd, &mut outer)?;
                SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    outer.right - outer.left + 16,
                    outer.bottom - outer.top,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
                window.activate(1);
                caret(window.fields.get().unwrap()[1].hwnd)?;
                window.activate(0);
            }
            for unit in ch.encode_utf16(&mut [0; 2]) {
                window.handle(field.hwnd, WM_CHAR, WPARAM(*unit as usize), LPARAM(0))?;
            }
        }
        for _ in 0..2 {
            window.handle(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0))?;
        }
        Ok(())
    })?;
    assert!(displayed.is_none());
    show(form, held, displayed, false);
    let latest = Viewport::read(hwnd)?;
    let mut offset = 0;
    for (i, ch) in text.chars().enumerate() {
        if i > 0 && i % TURN == 0 {
            let page = form.stage().unwrap();
            show(form, page, None, false);
        }
        if i == resize_at {
            assert!(matches!(events.try_recv(), Ok(Event::Paint(size)) if size == latest));
        }
        let Event::Edit(edit) = events.try_recv().unwrap() else {
            panic!("missing edit at {i}")
        };
        assert_eq!(edit.field, clear.field);
        assert_eq!(edit.displayed, clear.displayed);
        assert_eq!(edit.revision, revision + 1 + i as u64);
        assert_eq!(edit.replaced, offset..offset);
        assert_eq!(edit.inserted, ch.to_string());
        offset += ch.len_utf16();
    }
    assert!(matches!(events.try_recv(), Ok(Event::Close)));
    assert!(events.try_recv().is_err());
    println!("Delivered {offset} UTF-16 units, resize and one close after a held frame");
    Ok(())
}
