//! Use only a loaded Japanese keyboard on this thread. Keep the profile,
//! input mode and window scoped to the dedicated desktop test.
#![cfg(windows)]
#[path = "field/desktop.rs"]
mod desktop;
#[path = "field/geometry.rs"]
mod geometry;
#[path = "field/layout.rs"]
mod layout;
use desktop::*;
use exact_windows_editor::{
    tsf::{Binding, Line, Motion, Store},
    Document, Field,
};
use std::time::{Duration, Instant};
use windows::{
    core::Interface,
    Win32::{System::Variant::VARIANT, UI::TextServices::*},
};
use windows::{
    core::Result,
    Win32::{
        Foundation::*,
        System::Com::*,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

struct Layout(HKL);
impl Drop for Layout {
    fn drop(&mut self) {
        unsafe {
            let _ = ActivateKeyboardLayout(self.0, ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0));
        }
    }
}

struct Mode(ITfCompartment, VARIANT, u32);
impl Drop for Mode {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.SetValue(self.2, &self.1);
        }
    }
}

fn mode(manager: &ITfCompartmentMgr, client: u32, key: windows::core::GUID) -> Result<Mode> {
    unsafe {
        let compartment = manager.GetCompartment(&key)?;
        let old = compartment.GetValue()?;
        Ok(Mode(compartment, old, client))
    }
}

#[test]
#[ignore = "requires a loaded Japanese IME and exclusive use of an unlocked Windows desktop"]
fn japanese_ime_converts_commits_and_cancels() -> Result<()> {
    exercise(Case::Typing)?;
    exercise(Case::Reconvert).map(|_| ())
}

#[test]
#[ignore = "requires a loaded Japanese IME and exclusive use of an unlocked Windows desktop"]
fn seeded_japanese_reconversion_preserves_horizontal_scroll() -> Result<()> {
    exercise(Case::Scrolled).map(|_| ())
}

#[test]
#[ignore = "requires a loaded Japanese IME and exclusive use of an unlocked Windows desktop"]
fn japanese_conversion_ends_on_transfer_to_private_input() -> Result<()> {
    exercise(Case::Leave { limit: 1 })?;
    exercise(Case::Leave { limit: 0 }).map(|_| ())
}

#[test]
#[ignore = "requires a loaded Japanese IME and exclusive use of an unlocked Windows desktop"]
fn japanese_candidate_window_follows_the_composition() -> Result<()> {
    let (first, popup) = exercise(Case::Candidates(POINT { x: 16, y: 16 }))?.unwrap();
    let (second, moved) = exercise(Case::Candidates(POINT { x: 206, y: 67 }))?.unwrap();
    let delta = |a: RECT, b: RECT| (b.left - a.left, b.top - a.top);
    assert_eq!(delta(first, second), (190, 51));
    assert_eq!(delta(popup, moved), delta(first, second));
    assert!(!anchored(second, popup), "accepted the old window position");
    Ok(())
}

#[test]
#[ignore = "requires a loaded Japanese IME and exclusive use of an unlocked Windows desktop"]
fn seeded_japanese_clauses_move_the_target_underline() -> Result<()> {
    exercise(Case::Clauses).map(|_| ())
}

#[test]
#[ignore = "requires a loaded Japanese IME and exclusive use of an unlocked Windows desktop"]
fn seeded_japanese_ime_reuses_the_previous_candidate() -> Result<()> {
    exercise(Case::LongCandidates).map(|_| ())
}

fn underlines(hwnd: HWND, binding: &Binding, units: usize) -> Result<Vec<usize>> {
    use windows::Win32::Graphics::Gdi::*;
    let mut strokes = Vec::new();
    for i in 0..units {
        let (r, clipped, _) = geometry::query(binding, i as i32)?;
        assert!(!clipped && r.right - r.left > 3);
        let mut origin = POINT {
            x: r.left,
            y: r.bottom,
        };
        unsafe {
            ScreenToClient(hwnd, &mut origin).ok()?;
            let dc = GetDC(Some(hwnd));
            assert!(!dc.is_invalid());
            let count = (1..=2)
                .take_while(|dy| {
                    (1..r.right - r.left - 1)
                        .all(|x| GetPixel(dc, origin.x + x, origin.y - dy) == COLORREF(0))
                })
                .count();
            ReleaseDC(Some(hwnd), dc);
            strokes.push(count);
        }
    }
    Ok(strokes)
}

enum Case {
    Clauses,
    Typing,
    Reconvert,
    Scrolled,
    Candidates(POINT),
    LongCandidates,
    Leave { limit: usize },
}

fn exercise(case: Case) -> Result<Option<(RECT, RECT)>> {
    let scrolled = matches!(case, Case::Scrolled);
    let multiline = matches!(case, Case::Reconvert);
    let reconvert = multiline || scrolled;
    let long = matches!(case, Case::LongCandidates);
    let popup = match case {
        Case::LongCandidates => Some(POINT { x: 16, y: 16 }),
        Case::Candidates(at) => Some(at),
        _ => None,
    };
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let _layout = unsafe {
        let mut loaded = vec![HKL::default(); GetKeyboardLayoutList(None) as usize];
        let read = GetKeyboardLayoutList(Some(&mut loaded));
        assert!(read > 0);
        let jp = loaded[..read as usize]
            .iter()
            .find(|h| h.0 as usize & 0xffff == 0x0411)
            .expect("Japanese keyboard is not loaded");
        Layout(ActivateKeyboardLayout(
            *jp,
            ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0),
        )?)
    };
    let field = Field {
        session: 1,
        generation: 1,
        node: 1,
    };
    let (prefix, suffix) = if scrolled {
        ("🦊 wide ".repeat(24), " last")
    } else {
        ("🦊\r\nFirst\nSecond\n".to_owned(), "\nLast")
    };
    let offset = prefix.encode_utf16().count();
    let initial = if long {
        "Latin עברית كتب ".repeat(512)
    } else if reconvert {
        format!("{prefix}カ{suffix}")
    } else {
        String::new()
    };
    let mut doc = Document::new(field, 1, &initial).unwrap();
    let store = if long {
        doc.select(0..0).unwrap();
        Store::new(hwnd, doc)
    } else if scrolled {
        let end = doc.units();
        doc.select(end..end).unwrap();
        Store::new(hwnd, doc)
    } else if reconvert {
        doc.select(offset..offset + 1).unwrap();
        Store::multiline(hwnd, doc)
    } else {
        let limit = match case {
            Case::Leave { limit } => limit,
            Case::Clauses => 128,
            _ => 1,
        };
        Store::new(hwnd, doc.with_limit(limit))
    };
    store.enable_history();
    let binding = Binding::focus(&store)?;
    let line = if long {
        Line::interactive(hwnd)?
    } else {
        Line::new()?
    };
    let top = popup.map_or(16, |p| p.y);
    let rect = RECT {
        left: popup.map_or(16, |p| p.x),
        top,
        right: 464,
        bottom: top + if multiline { 66 } else { 38 },
    };
    let paint = || {
        if long {
            layout::draw_at(hwnd, &line, &store, rect, 96)
        } else {
            line.draw(&store, rect, 96, 0)
        }
    };
    paint()?;
    let stationary = if scrolled {
        let before = geometry::query(&binding, offset as i32 - 2)?;
        assert_eq!(before.2, Some(offset as i32 - 2));
        for _ in suffix.chars() {
            store.navigate(Motion::Left, false)?;
        }
        store.navigate(Motion::Left, true)?;
        assert_eq!(store.selection(), offset..offset + 1);
        line.paint(&store, rect, 96)?;
        Some(before)
    } else {
        None
    };
    // Sample the 64 pixels that contain the composition.
    let mut sample = rect;
    if scrolled {
        sample.left = rect.right - 64;
    }
    let blank = pixels(hwnd, sample);
    let manager: ITfThreadMgr =
        unsafe { CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)? };
    let compartments: ITfCompartmentMgr = manager.cast()?;
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let profiles: ITfInputProcessorProfileMgr =
            CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)?;
        let mut p = TF_INPUTPROCESSORPROFILE::default();
        profiles.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut p)?;
        assert_eq!(p.langid, 0x0411);
        assert_eq!(p.dwProfileType, TF_PROFILETYPE_INPUTPROCESSOR);
    }
    let open = mode(
        &compartments,
        binding.client(),
        GUID_COMPARTMENT_KEYBOARD_OPENCLOSE,
    )?;
    let _conversion = mode(
        &compartments,
        binding.client(),
        GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION,
    )?;
    unsafe {
        open.0.SetValue(binding.client(), &VARIANT::from(1i32))?;
    }
    // Let the IME select its native mode before sending the first letter.
    let mut text = initial.encode_utf16().collect::<Vec<_>>();
    let mut marked = Vec::new();
    let mut committed = Vec::new();
    let mut corrections = 0;
    let mut observed: Option<(RECT, RECT)> = None;
    let mut candidate = Vec::new();
    let mut spaces = 0;
    let mut initial_strokes = Vec::new();
    let clauses = matches!(case, Case::Clauses);
    let mut sentence = Vec::new();
    let steps = if clauses {
        sentence.push((VK_DBE_HIRAGANA, false, Some("")));
        for key in b"KYOUHAIITENKIDESU" {
            sentence.push((VIRTUAL_KEY(*key as u16), true, None));
        }
        sentence.extend([
            (VK_SPACE, true, None),
            (VK_RIGHT, true, None),
            (VK_LEFT, true, None),
            (VK_RETURN, false, None),
        ]);
        &sentence[..]
    } else if popup.is_some() {
        &[
            (VK_DBE_HIRAGANA, false, Some("")),
            (VK_K, true, None),
            (VK_A, true, Some("か")),
            (VK_SPACE, true, None),
            (VK_SPACE, true, None),
            (VK_DOWN, true, None),
            (VK_UP, true, None),
            (VK_F7, true, Some("カ")),
            (VK_RETURN, false, Some("カ")),
        ][..]
    } else if matches!(case, Case::Leave { .. }) {
        &[
            (VK_DBE_HIRAGANA, false, Some("")),
            (VK_K, true, None),
            (VK_A, true, Some("か")),
            (VK_F7, true, Some("カ")),
        ][..]
    } else if reconvert {
        &[
            (VK_DBE_HIRAGANA, false, Some("カ")),
            (VK_CONVERT, true, None),
            (VK_F6, true, Some("か")),
            (VK_RETURN, false, Some("か")),
        ][..]
    } else {
        &[
            (VK_DBE_HIRAGANA, false, Some("")),
            (VK_K, true, None),
            (VK_A, true, Some("か")),
            (VK_F7, true, Some("カ")),
            (VK_RETURN, false, Some("カ")),
            (VK_K, true, None),
            (VK_A, true, Some("カか")),
            (VK_ESCAPE, false, Some("カ")),
            (VK_K, true, None),
            (VK_A, true, Some("カか")),
            (VK_RETURN, false, Some("カ")),
            (VK_K, true, None),
            (VK_A, true, Some("カか")),
            (VK_ESCAPE, false, Some("カ")),
        ][..]
    };
    for &(key, composing, expected) in steps {
        send(
            hwnd,
            KEYBDINPUT {
                wVk: key,
                ..Default::default()
            },
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut released = false;
        let mut layouts = 0;
        unsafe {
            loop {
                assert!(
                    Instant::now() < deadline,
                    "Japanese key {key:?}, released={released}, composing={}",
                    store.is_composing()
                );
                let was_composing = store.is_composing();
                let previous = store.conversion_target();
                let mut msg = MSG::default();
                let received = PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool();
                let ours = msg.hwnd == hwnd;
                let keyboard = ours && matches!(msg.message, WM_KEYDOWN | WM_KEYUP);
                if keyboard && msg.message == WM_KEYUP && msg.wParam.0 == key.0 as usize {
                    released = true;
                }
                if ours && msg.message == WM_CHAR {
                    binding.character(msg.wParam.0 as u16)?;
                } else if received
                    && !(keyboard
                        && binding.key(msg.message == WM_KEYDOWN, msg.wParam, msg.lParam)?)
                {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let edits = store.take_edits();
                let target = store.conversion_target();
                if !edits.is_empty()
                    || keyboard
                    || was_composing != store.is_composing()
                    || target != previous
                {
                    layouts += paint()?;
                }
                for edit in edits {
                    if reconvert {
                        assert!(edit.composing);
                        assert!(edit.replaced.start >= offset);
                        assert!(edit.replaced.end <= text.len() - suffix.encode_utf16().count());
                    } else if !edit.composing {
                        assert_eq!(key, VK_RETURN);
                        assert_eq!(edit.replaced, 1..2);
                        assert!(edit.inserted.is_empty());
                        corrections += 1;
                    }
                    text.splice(edit.replaced, edit.inserted.encode_utf16());
                }
                // Conversion can change the range after the key release.
                // PeekMessage can dispatch a service write without a queued MSG.
                let updated = match key {
                    VK_SPACE | VK_LEFT if clauses => target.is_some_and(|r| r.start == 0),
                    VK_RIGHT if clauses => target.is_some_and(|r| r.start > 0),
                    VK_DOWN => text != candidate,
                    VK_UP => text == candidate,
                    _ => true,
                };
                if released && store.is_composing() == composing && updated {
                    break;
                }
                if !received {
                    MsgWaitForMultipleObjectsEx(None, 50, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                }
            }
        }
        if long && matches!(key, VK_UP | VK_RETURN) {
            assert_eq!(layouts, 0, "measured the whole field after {key:?}");
            if key == VK_UP {
                let (glyph, _) = observed.unwrap();
                assert_eq!(geometry::query(&binding, 0)?, (glyph, false, Some(0)));
            }
        }
        if composing {
            store.undo()?;
            assert!(store.take_edits().is_empty());
        }
        if let Some(value) = expected {
            let value = if long {
                format!("{value}{initial}")
            } else if reconvert {
                format!("{prefix}{value}{suffix}")
            } else {
                value.into()
            };
            assert_eq!(String::from_utf16(&text).unwrap(), value, "after {key:?}");
        }
        if clauses && matches!(key, VK_SPACE | VK_LEFT | VK_RIGHT | VK_RETURN) {
            let strokes = underlines(hwnd, &binding, text.len())?;
            println!("Clause strokes {key:?} {strokes:?}");
            match key {
                VK_SPACE => {
                    assert_eq!(strokes.first(), Some(&2));
                    assert!(strokes.contains(&1) && !strokes.contains(&0));
                    candidate = text.clone();
                    initial_strokes = strokes;
                }
                VK_RIGHT => {
                    assert_eq!(text, candidate);
                    assert_eq!(strokes.first(), Some(&1));
                    assert!(strokes.contains(&2) && !strokes.contains(&0));
                    assert!(strokes
                        .iter()
                        .zip(&initial_strokes)
                        .all(|(&a, &b)| a + b <= 3));
                }
                VK_LEFT => {
                    assert_eq!(text, candidate);
                    assert_eq!(strokes, initial_strokes);
                    marked = pixels(hwnd, sample);
                }
                _ => assert!(strokes.iter().all(|&s| s == 0)),
            }
        }
        if reconvert {
            let (glyph, clipped, hit) = geometry::query(&binding, offset as i32)?;
            let bounds = unsafe { binding.context().GetActiveView()?.GetScreenExt()? };
            assert!(!clipped);
            assert_eq!(hit, Some(offset as i32));
            if let Some(before) = stationary {
                assert_eq!(geometry::query(&binding, offset as i32 - 2)?, before);
                assert!(glyph.left >= bounds.right - 64 && glyph.right < bounds.right);
            } else {
                assert!(glyph.top >= bounds.top + 40 && glyph.bottom <= bounds.bottom);
            }
            assert_eq!(geometry::query(&binding, 0)?, (RECT::default(), true, None));
        }
        if key == VK_SPACE {
            spaces += 1;
            if spaces == 2 {
                let (glyph, clipped, hit) = geometry::query(&binding, 0)?;
                assert_eq!((clipped, hit), (false, Some(0)));
                let bounds = unsafe { observe(hwnd, glyph, true)? };
                println!("Japanese conversion text {glyph:?}, window {bounds:?}");
                observed = Some((glyph, bounds));
                candidate = text.clone();
            }
        }
        match key {
            VK_A => assert_ne!(pixels(hwnd, sample), blank),
            VK_F6 | VK_F7 => marked = pixels(hwnd, sample),
            VK_RETURN if committed.is_empty() => {
                committed = pixels(hwnd, sample);
                assert_ne!(committed, marked, "composition underline should retire");
            }
            VK_ESCAPE | VK_RETURN => assert_eq!(
                pixels(hwnd, sample),
                committed,
                "cancellation or an overlong commit must restore the committed line"
            ),
            _ => (),
        }
    }
    assert_eq!(corrections, usize::from(matches!(case, Case::Typing)));
    let rebound;
    if let Case::Leave { limit } = case {
        assert!(store.is_composing());
        let next = desktop::window()?;
        show(next.0)?;
        assert!(!store.is_composing(), "marked range survived focus loss");
        drop(_conversion);
        drop(open);
        drop(binding);
        let private = exact_windows_password::Focus::acquire(next.0)?;
        let edits = store.take_edits();
        assert_eq!(edits.len(), usize::from(limit == 0));
        for edit in edits {
            assert!(!edit.composing);
            assert_eq!(edit.replaced, 0..1);
            assert!(edit.inserted.is_empty());
            text.splice(edit.replaced, edit.inserted.encode_utf16());
        }
        assert_eq!(store.selection(), limit..limit);
        let mask = exact_windows_password::Password::new(field, 1, "", 1)
            .unwrap()
            .display(next.0)?;
        assert_eq!(private.character('x' as u16, &mask)?, Some('x'));
        assert!(store.take_edits().is_empty());
        drop(private);
        show(hwnd)?;
        rebound = Binding::focus(&store)?;
        line.paint(&store, rect, 96)?;
        let after = pixels(hwnd, sample);
        assert_ne!(after, marked);
        if limit == 0 {
            assert_eq!(after, blank);
            assert!(text.is_empty());
            store.undo()?;
            store.redo()?;
            assert!(store.take_edits().is_empty());
            return Ok(None);
        }
        assert_eq!(String::from_utf16(&text).unwrap(), "カ");
        let (_, clipped, hit) = geometry::query(&rebound, 0)?;
        assert_eq!((clipped, hit), (false, Some(0)));
    }
    if let Some((glyph, _)) = observed {
        unsafe {
            observe(hwnd, glyph, false)?;
        }
    }
    let committed = text.clone();
    for redo in [false, true] {
        if redo {
            store.redo()?;
        } else {
            store.undo()?;
        }
        if long {
            assert_eq!(
                paint()?,
                0,
                "replaying the composition measured the whole field"
            );
        }
        let edits = store.take_edits();
        assert_eq!(edits.len(), 1);
        let edit = &edits[0];
        assert!(!edit.composing);
        text.splice(edit.replaced.clone(), edit.inserted.encode_utf16());
        if redo {
            assert_eq!(text, committed);
        } else {
            assert_eq!(String::from_utf16(&text).unwrap(), initial);
            if reconvert {
                assert_eq!(store.selection(), offset..offset + 1);
            }
            if scrolled {
                line.paint(&store, rect, 96)?;
                assert!(
                    pixels(hwnd, sample) == blank,
                    "undo changed the scrolled view"
                );
            }
            store.undo()?;
            assert!(store.take_edits().is_empty());
        }
    }
    Ok(observed)
}

// The popup frame extends left and above the candidate rows on
// Windows 11. Bound the margin and check the displacement separately.
fn anchored(glyph: RECT, bounds: RECT) -> bool {
    let height = glyph.bottom - glyph.top;
    (bounds.left - glyph.left).abs() <= 2 * height
        && (bounds.top - glyph.bottom).abs() <= height
        && bounds.bottom - bounds.top > 5 * height
}

unsafe fn observe(hwnd: HWND, glyph: RECT, showing: bool) -> Result<RECT> {
    let height = glyph.bottom - glyph.top;
    let point = POINT {
        x: glyph.left + height,
        y: glyph.bottom + height,
    };
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut bounds = RECT::default();
    loop {
        assert!(
            Instant::now() < deadline,
            "candidate visible={showing}, glyph {glyph:?}, last bounds {bounds:?}"
        );
        assert_eq!(GetForegroundWindow(), hwnd);
        let frame = GetAncestor(WindowFromPoint(point), GA_ROOT);
        let mut name = [0; 64];
        let len = GetClassNameW(frame, &mut name) as usize;
        let popup = name[..len]
            .iter()
            .copied()
            .eq("ApplicationFrameWindow".encode_utf16());
        if popup {
            GetWindowRect(frame, &mut bounds)?;
        }
        if (!showing && !popup) || (showing && popup && anchored(glyph, bounds)) {
            return Ok(bounds);
        }
        let mut msg = MSG::default();
        if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        } else {
            MsgWaitForMultipleObjectsEx(None, 50, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}
