#[path = "actions.rs"]
mod actions;
#[path = "held.rs"]
mod held;
#[path = "reflow.rs"]
mod reflow;
use super::*;
use exact_windows_form::Form;
use std::mem::ManuallyDrop;
use windows::Win32::{System::Com::*, UI::TextServices::*};
use windows_core::{implement, IUnknown, Interface};

#[derive(Clone, Copy)]
enum Service {
    Read,
    Insert,
    Select,
}

#[implement(ITfEditSession)]
struct Input {
    context: ITfContext,
    expected: InputScope,
    service: Service,
}

impl ITfEditSession_Impl for Input_Impl {
    fn DoEditSession(&self, cookie: u32) -> Result<()> {
        unsafe {
            let range = self.context.GetStart(cookie)?;
            let hint = self.context.GetAppProperty(&GUID_PROP_INPUTSCOPE)?;
            let value = hint.GetValue(cookie, &range)?;
            let scope: ITfInputScope = IUnknown::try_from(&value)?.cast()?;
            let mut ptr = std::ptr::null_mut();
            let mut count = 0;
            scope.GetInputScopes(&mut ptr, &mut count)?;
            let matches = count == 1 && !ptr.is_null() && *ptr == self.expected;
            CoTaskMemFree(Some(ptr.cast()));
            if !matches {
                return Err(E_UNEXPECTED.into());
            }
            match self.service {
                Service::Read => return Ok(()),
                Service::Insert => {
                    return range.SetText(cookie, 0, &"東京".encode_utf16().collect::<Vec<_>>())
                }
                Service::Select => {}
            }
            let mut moved = 0;
            range.ShiftEnd(cookie, 2, &mut moved, std::ptr::null())?;
            let at = TF_SELECTION {
                range: ManuallyDrop::new(Some(range)),
                style: TF_SELECTIONSTYLE {
                    ase: TF_AE_END,
                    ..Default::default()
                },
            };
            let result = self.context.SetSelection(cookie, std::slice::from_ref(&at));
            drop(ManuallyDrop::into_inner(at.range));
            result
        }
    }
}

#[test]
#[ignore = "needs exclusive use of an unlocked Windows desktop with TSF and SendInput"]
fn seeded_service_write_reaches_contract_without_a_key() {
    unsafe {
        let contact = include_str!("../../contact.contract");
        let other = contact
            .replace(r#"inputmode="email""#, r#"inputmode="text""#)
            .replace(r#"inputmode="tel""#, r#"inputmode="url""#)
            .replace(r#"inputmode="numeric""#, r#"inputmode="search""#)
            .replace(r#"inputmode="decimal""#, "");
        let reservation = [
            IS_EMAIL_SMTPEMAILADDRESS,
            IS_TELEPHONE_FULLTELEPHONENUMBER,
            IS_DIGITS,
            IS_NUMBER,
        ];
        let alternate = [IS_TEXT, IS_URL, IS_SEARCH, IS_DEFAULT];
        for (source, scopes) in [
            (contact, &reservation[..]),
            (other.as_str(), &alternate[..]),
            ("", &[]),
        ] {
            let plan = if source.is_empty() {
                FormPlan::profile().unwrap()
            } else {
                FormPlan::decode(&contract::compile(source).unwrap().encode()).unwrap()
            };
            exact_windows::with_window(Some(root), |hwnd| {
                check_form(HWND(hwnd), plan, Trial::Services(scopes)).map_err(|e| e.to_string())
            })
            .unwrap();
            UnregisterClassW(
                w!("ExactField"),
                Some(GetModuleHandleW(None).unwrap().into()),
            )
            .unwrap();
        }
    }
}

unsafe fn caret(field: HWND) -> Result<RECT> {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    GetGUIThreadInfo(GetWindowThreadProcessId(field, None), &mut info)?;
    assert_eq!(info.hwndFocus, field);
    assert_eq!(
        info.hwndCaret, field,
        "the focused editor must own the system caret"
    );
    let mut width = 0u32;
    SystemParametersInfoW(
        SPI_GETCARETWIDTH,
        0,
        Some(std::ptr::from_mut(&mut width).cast()),
        Default::default(),
    )?;
    let r = info.rcCaret;
    assert_eq!(r.right - r.left, width as i32);
    assert!(r.bottom > r.top);
    Ok(r)
}

unsafe fn paint(field: HWND) -> Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !GetUpdateRect(field, None, false).as_bool() {
        let remaining = deadline
            .saturating_duration_since(std::time::Instant::now())
            .as_millis();
        assert!(remaining > 0, "field did not request a repaint");
        MsgWaitForMultipleObjectsEx(None, remaining as u32, QS_PAINT, MWMO_INPUTAVAILABLE);
    }
    UpdateWindow(field).ok()
}

#[cfg(feature = "markdown")]
unsafe fn long_markdown(
    window: &Window,
    note: &Control,
    provider: &windows::Win32::UI::Accessibility::ITextProvider2,
) -> Result<()> {
    let store = note.store();
    let paragraph = "Latin עברית كتب ".repeat(4096) + "**Monday** *walk* ~~rain~~ 🦊";
    let source = format!("~~\n\n{paragraph}");
    store.select_span(0..store.value()?.encode_utf16().count())?;
    store.insert(&source)?;
    InvalidateRect(Some(note.hwnd), None, false).ok()?;
    UpdateWindow(note.hwnd).ok()?;
    assert!(store.preparing(), "paste measured on the window thread");
    let start = std::time::Instant::now();
    for ch in b"WX" {
        note.handle(window, WM_CHAR, WPARAM(*ch as usize), LPARAM(1))?;
        assert!(store.preparing());
        assert!(store.owned_caret()?.is_none());
        assert_eq!(store.selection_bounds().unwrap_err().code(), TS_E_NOLAYOUT);
    }
    let dispatch = start.elapsed();
    let end = source.encode_utf16().count() + 2;
    assert_eq!(store.selection(), end..end);
    assert_eq!(
        provider.DocumentRange()?.GetText(-1)?.to_string(),
        source + "WX"
    );
    let after = settle(note.hwnd)?;
    GdiFlush().ok()?;
    println!(
        "Markdown WX dispatch {dispatch:?}, through flush {:?}",
        start.elapsed()
    );
    assert!(!store.span_rects(end - 2..end)?.is_empty());
    assert!(store.undo()?);
    InvalidateRect(Some(note.hwnd), None, false).ok()?;
    paint(note.hwnd)?;
    settle(note.hwnd)?;
    assert_eq!(store.selection(), end - 2..end - 2);
    assert!(store.redo()?);
    InvalidateRect(Some(note.hwnd), None, false).ok()?;
    paint(note.hwnd)?;
    assert_eq!(settle(note.hwnd)?, after);
    Ok(())
}

unsafe fn settle(field: HWND) -> Result<RECT> {
    let restored = std::time::Instant::now();
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    loop {
        GetGUIThreadInfo(GetWindowThreadProcessId(field, None), &mut info)?;
        if info.hwndCaret == field {
            return caret(field);
        }
        assert!(
            restored.elapsed().as_secs() < 10,
            "missing caret after reflow"
        );
        paint(field)?;
    }
}

unsafe fn check_resize(
    window: &Window,
    form: &mut Form,
    events: &Receiver<Event>,
    show: impl Fn(&mut Form, Page, Option<Viewport>, bool) -> bool,
) -> Result<()> {
    let hwnd = window.hwnd;
    let initial = Viewport::read(hwnd)?;
    let mut outer = RECT::default();
    GetWindowRect(hwnd, &mut outer)?;
    let widen = |extra| {
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            outer.right - outer.left + extra,
            outer.bottom - outer.top,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
    let resize = || window.handle(hwnd, WM_SIZE, WPARAM(SIZE_RESTORED as usize), LPARAM(0));
    let next_size = || match events.try_recv() {
        Ok(Event::Paint(view)) => view,
        _ => panic!("expected one pending repaint"),
    };
    window.activate(0);
    let name = &window.children().fields[0];
    let start = caret(name.hwnd)?;
    let type_char = |ch: char| name.handle(window, WM_CHAR, WPARAM(ch as usize), LPARAM(0));

    // Hold the engine before dequeueing, then hold the presenter reply.
    let unrelated = form.stage().unwrap();
    resize()?;
    // Mark the inner stroke of the focus ring, outside the text clip.
    let edge = || held::pixel(name.hwnd, 1, false);
    let focused = edge();
    let marker = held::pixel(name.hwnd, 1, true);
    assert_ne!(focused, marker);
    type_char('A')?;
    assert_eq!(edge(), marker, "typing repainted the frame");
    name.handle(window, WM_PAINT, WPARAM(0), LPARAM(0))?;
    assert_eq!(edge(), focused);
    for _ in 0..512 {
        resize()?;
    }
    assert!(next_size() == initial);
    show(form, unrelated, Some(initial), false);
    let (pending, displayed) = held::frame(hwnd, form.stage().unwrap(), initial, || {
        widen(32)?;
        let first = caret(name.hwnd)?;
        assert!(first.left > start.left);
        type_char('B')?;
        widen(64)?;
        let second = caret(name.hwnd)?;
        assert!(second.left > first.left);
        window.activate(1);
        caret(window.children().fields[1].hwnd)?;
        assert_ne!(edge(), focused);
        window.activate(0);
        assert_eq!(edge(), focused);
        assert_eq!(caret(name.hwnd)?, second);
        Ok(())
    })?;
    let latest = Viewport::read(hwnd)?;
    assert_ne!(latest.pixels, initial.pixels);
    let second = caret(name.hwnd)?;

    // A stale frame still owes the new viewport a paint.
    show(form, pending, displayed, true);
    for expected in ["A", "B"] {
        let Event::Edit(edit) = events.try_recv().unwrap() else {
            panic!("redraw overtook edit")
        };
        assert_eq!(edit.inserted, expected);
        form.edit(edit).unwrap();
    }
    assert!(next_size() == latest);
    assert!(events.try_recv().is_err());

    let settle = |form: &mut Form, before: Viewport, view: Viewport, label| {
        form.resize(view.size()).unwrap();
        let mut requested = false;
        for _ in 0..3 {
            let page = form.stage().unwrap();
            let echoed = page.labels.iter().any(|l| l.text == label);
            let current = form.size() == view.size();
            let target = if current { view } else { before };
            assert_eq!(form.size(), target.size());
            let stale = show(form, page, Some(target), current && !requested);
            requested |= current;
            if !stale {
                assert!(requested);
                assert!(echoed);
                return;
            }
        }
        panic!("resize never settled");
    };
    settle(form, initial, latest, "AB");
    assert_eq!(caret(name.hwnd)?, second);
    assert!(events.try_recv().is_err());
    assert_eq!(name.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
    let Event::Edit(undo) = events.try_recv().unwrap() else {
        panic!("missing undo")
    };
    assert_eq!(undo.replaced, 0..2);
    form.edit(undo).unwrap();
    widen(0)?;
    assert!(next_size() == initial);
    settle(form, latest, initial, "Name preview");
    assert_eq!(caret(name.hwnd)?, start);
    let old_scale = Viewport {
        dpi: initial.dpi + 24,
        ..initial
    };
    let (stale, displayed) = held::frame(hwnd, form.stage().unwrap(), old_scale, || Ok(()))?;
    show(form, stale, displayed, false);
    assert!(next_size() == initial);
    // The window returns to the original size while the reply is in flight.
    let (mut skipped, displayed) = held::frame(hwnd, form.stage().unwrap(), initial, || widen(32))?;
    widen(0)?;
    let area = name.area.get();
    skipped.fields[0].area.x += 5;
    show(form, skipped, displayed, true);
    assert_eq!(
        name.area.get(),
        area,
        "installed a field from an unseen frame"
    );
    assert!(next_size() == initial);
    held::typing(window, form, events, initial, show)?;
    Ok(())
}

#[cfg(feature = "gpu-fields")]
unsafe fn paint_hidden(window: &Window) -> Result<()> {
    assert!(!IsWindowVisible(window.hwnd).as_bool() || IsIconic(window.hwnd).as_bool());
    assert!(
        !window.device.active(),
        "hidden form kept the hardware target"
    );
    for field in &window.children().fields {
        field.handle(window, WM_PAINT, WPARAM(0), LPARAM(0))?;
        assert!(!window.device.active(), "hidden paint created a target");
    }
    Ok(())
}

#[cfg(feature = "gpu-fields")]
unsafe fn restore_fields(
    window: &Window,
    selected: &[u32],
    pixels: impl Fn() -> Result<Vec<u32>>,
) -> Result<()> {
    let fields = &window.children().fields;
    let store = fields[1].store();
    let visible = store.visible_spans()?;
    assert!(visible.iter().any(|r| !r.is_empty()));
    for hide in [SW_HIDE, SW_SHOWMINNOACTIVE] {
        let _ = ShowWindow(window.hwnd, hide);
        paint_hidden(window)?;
        assert!(store.visible_spans()?.iter().all(|r| r.is_empty()));
        let _ = ShowWindow(window.hwnd, SW_RESTORE);
        assert_eq!(GetFocus(), fields[1].hwnd);
        assert!(pixels()? == selected, "changed ink on restore");
        assert!(window.device.active(), "restore stayed on software");
        assert_eq!(store.visible_spans()?, visible);
        assert_eq!(store.selection(), 0..3);
    }
    Ok(())
}

enum Trial<'a> {
    Services(&'a [InputScope]),
    Submit,
    Search,
    ReadOnly,
    Contrast,
    #[cfg(feature = "markdown")]
    Markdown,
    #[cfg(feature = "gpu-fields")]
    Recovery,
    TextSize,
    Scroll,
    Spelling,
    Drag,
    Split,
    Reflow,
}

unsafe fn check_form(hwnd: HWND, plan: FormPlan, trial: Trial<'_>) -> Result<()> {
    let (queue, events) = Queue::channel();
    let (send, received) = sync_channel(1);
    let window = Window {
        hwnd,
        routed: plan.routed(),
        settings: TextSettings::watch(hwnd).ok(),
        shown: Cell::default(),
        wheel: Cell::default(),
        outbox: RefCell::new(queue),
        received,
        children: RefCell::default(),
        installing: Cell::default(),
        #[cfg(feature = "gpu-fields")]
        device: Default::default(),
        #[cfg(feature = "gpu-fields")]
        session_events: watch_session(hwnd),
        last: Cell::default(),
        shutdown: Cell::new(Shutdown::Open),
        redraw: Cell::new(Redraw::Idle),
    };
    mount(&window)?;
    match trial {
        Trial::Services(_) => {
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        }
        Trial::Submit | Trial::Search => (),
        #[cfg(feature = "gpu-fields")]
        Trial::Recovery => (),
        _ => {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
    let view = Viewport::read(hwnd)?;
    let mut form = plan.open(view.size()).unwrap();
    let reply = |form: &mut Form, page: Page, view, requested| {
        let stale = form.present(page.painted).unwrap();
        send.try_send(PaintReply {
            content_height: page.content_height,
            fields: page.fields,
            buttons: page.buttons,
            revision: page.revision,
            view,
            requested,
        })
        .unwrap();
        window.install().unwrap();
        stale
    };
    let show = |form: &mut Form, page, view, requested| reply(form, page, Some(view), requested);
    let page = form.stage().unwrap();
    show(&mut form, page, view, false);
    let scopes = match trial {
        Trial::Split => return actions::check_split(&window, &events),
        Trial::Drag => return actions::check_release(&window, &events),
        Trial::Search => return actions::check_search(&window),
        Trial::Submit => return actions::check_submit(&window, &mut form, &events),
        Trial::Spelling => return reflow::check_spelling(&window, &events),
        Trial::Scroll => return reflow::check_scroll(&window, &mut form, &events, reply),
        #[cfg(feature = "gpu-fields")]
        Trial::Recovery => {
            paint_hidden(&window)?;
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            return reflow::check_recovery(&window);
        }
        Trial::TextSize => return reflow::check_text_size(&window),
        Trial::Contrast => return reflow::check_contrast(&window, form.stage().unwrap()),
        #[cfg(feature = "markdown")]
        Trial::Markdown => return reflow::check_markdown(&window),
        Trial::ReadOnly => return reflow::check_read_only(&window, &events),
        Trial::Reflow => return reflow::check(&window, &mut form, events),
        Trial::Services(scopes) => scopes,
    };
    if !scopes.is_empty() {
        let manager: ITfThreadMgr =
            CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)?;
        let client = manager.Activate()?;
        for i in (0..scopes.len()).chain([0]) {
            window.activate(i);
            assert_eq!(GetFocus(), window.children().fields[i].hwnd);
            let context = manager.GetFocus()?.GetTop()?;
            let input: ITfEditSession = Input {
                context: context.clone(),
                expected: scopes[i],
                service: Service::Read,
            }
            .into();
            context
                .RequestEditSession(client, &input, TF_ES_SYNC | TF_ES_READ)?
                .ok()?;
        }
        return manager.Deactivate();
    }
    check_resize(&window, &mut form, &events, reply)?;
    window.activate(2);
    let notes = window.children().fields[2].hwnd;
    assert_eq!(GetFocus(), notes);
    UpdateWindow(notes).ok()?;
    assert!(!GetUpdateRect(notes, None, false).as_bool());
    let manager: ITfThreadMgr = CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)?;
    let client = manager.Activate()?;
    let request = |client, service| -> Result<()> {
        let context = manager.GetFocus()?.GetTop()?;
        let input: ITfEditSession = Input {
            context: context.clone(),
            service,
            expected: IS_TEXT,
        }
        .into();
        context
            .RequestEditSession(client, &input, TF_ES_SYNC | TF_ES_READWRITE)?
            .ok()
    };
    let sample = |field| {
        let dc = GetDC(Some(field));
        assert!(!dc.is_invalid());
        let row: Vec<_> = (0..64 * 32)
            .map(|i| GetPixel(dc, 9 + i % 64, 6 + i / 64))
            .collect();
        ReleaseDC(Some(field), dc);
        row
    };
    let pixels = || sample(notes);
    let start = caret(notes)?;
    let blank = pixels();
    request(client, Service::Insert)?;
    assert!(
        GetUpdateRect(notes, None, false).as_bool(),
        "service edit needs a paint"
    );
    UpdateWindow(notes).ok()?;
    let end = caret(notes)?;
    assert!(end.left > start.left && end.top == start.top);
    let typed = pixels();
    assert!(typed != blank);
    request(client, Service::Select)?;
    assert!(
        GetUpdateRect(notes, None, false).as_bool(),
        "selection needs a paint"
    );
    UpdateWindow(notes).ok()?;
    assert!(pixels() != typed);
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    GetGUIThreadInfo(GetWindowThreadProcessId(notes, None), &mut info)?;
    assert!(
        info.hwndCaret.is_invalid(),
        "selection left a blinking caret"
    );
    request(client, Service::Select)?;
    assert!(
        !GetUpdateRect(notes, None, false).as_bool(),
        "unchanged selection requested a paint"
    );
    manager.Deactivate()?;
    let edits: Vec<_> = events
        .try_iter()
        .filter_map(|event| match event {
            Event::Edit(edit) => Some(edit),
            _ => None,
        })
        .collect();
    assert_eq!(edits.len(), 1);
    for edit in edits {
        assert_eq!(edit.inserted, "東京");
        form.edit(edit).unwrap();
    }
    let next = form.stage().unwrap();
    assert!(next.labels.iter().any(|label| label.text == "Notes added"));
    form.present(next.painted).unwrap();

    // A delayed renderer can move the caret or the focus before it replies.
    let fields = &window.children().fields;
    let note = &fields[2];
    let code = &fields[1];
    let next_edit = || {
        events.try_iter().find_map(|event| match event {
            Event::Edit(edit) => Some(edit),
            _ => None,
        })
    };
    // Re-enter the host while a menu is tracking a selected range.
    let disabled = |menu, id| GetMenuState(menu, id, MF_BYCOMMAND) & MF_GRAYED.0 != 0;
    note.menu_with(&window, LPARAM(-1), |menu, at| {
        assert!(!disabled(menu, WM_CUT));
        assert!(!disabled(menu, WM_COPY));
        assert!(!disabled(menu, WM_CLEAR));
        let mut rect = RECT::default();
        GetWindowRect(notes, &mut rect).unwrap();
        assert!(at.x > rect.left && at.y > rect.top);
        window.activate(0);
        window.activate(2);
        WM_CLEAR
    })?;
    assert!(next_edit().is_none(), "menu survived a focus round trip");
    let screen = |x| {
        let unit = |n| n * GetDpiForWindow(notes) as i32 / 96;
        let mut point = POINT {
            x: unit(x),
            y: unit(16),
        };
        ClientToScreen(notes, &mut point).ok().unwrap();
        LPARAM(((point.y as isize) << 16) | point.x as u16 as isize)
    };
    note.invalidate(WM_MOVE)?;
    note.menu_with(&window, screen(16), |menu, _| {
        assert!(
            !disabled(menu, WM_CLEAR),
            "right-click lost the selection after a move"
        );
        note.transfer_with(&window, WM_PASTE, |store| {
            use exact_windows_editor::tsf::Motion;
            store.navigate(Motion::Home, false)?;
            store.navigate(Motion::Right, true)?;
            assert_eq!(store.selection(), 0..1);
            Ok(None)
        })
        .unwrap();
        WM_CLEAR
    })?;
    assert!(
        next_edit().is_none(),
        "delete crossed a change of selection"
    );
    note.menu_with(&window, screen(4), |menu, _| {
        for command in [WM_CUT, WM_COPY, WM_CLEAR] {
            assert!(disabled(menu, command));
        }
        assert_eq!(
            GetMenuItemCount(Some(menu)),
            9,
            "no reconversion at a caret"
        );
        0
    })?;
    assert_eq!(caret(notes)?, start);
    note.transfer_with(&window, WM_PASTE, |store| {
        store.navigate(exact_windows_editor::tsf::Motion::End, false)?;
        Ok(Some("stale".into()))
    })?;
    assert!(next_edit().is_none());
    note.transfer_with(&window, WM_PASTE, |_| {
        window.activate(0);
        Ok(Some("stale".into()))
    })?;
    assert_eq!(GetFocus(), fields[0].hwnd);
    assert!(next_edit().is_none());

    window.activate(1);
    assert_eq!(GetFocus(), code.hwnd);
    let empty_caret = caret(code.hwnd)?;
    let empty = sample(code.hwnd);
    code.transfer_with(&window, WM_PASTE, |_| Ok(Some("🦊".into())))?;
    let edit = next_edit().expect("a single secure paste");
    assert!(edit.inserted == "🦊");
    form.edit(edit).unwrap();
    let masked_caret = caret(code.hwnd)?;
    assert!(masked_caret.left > empty_caret.left);
    let filled = sample(code.hwnd);
    assert!(filled != empty);
    let unicode =
        |hwnd, scalar, count| window.handle(hwnd, WM_UNICHAR, WPARAM(scalar), LPARAM(count));
    assert_eq!(unicode(code.hwnd, UNICODE_NOCHAR as usize, 0)?.0, 1);
    unicode(notes, 'Z' as usize, 1)?;
    assert!(
        next_edit().is_none(),
        "probe or unfocused field made an edit"
    );
    for command in [WM_COPY, WM_CUT] {
        code.transfer_with(&window, command, |_| {
            panic!("private transfer reached clipboard")
        })?;
    }
    assert_eq!(
        SendMessageW(code.hwnd, WM_UNDO, Some(WPARAM(0)), Some(LPARAM(0))).0,
        0
    );
    assert!(next_edit().is_none());
    assert!(sample(code.hwnd) == filled);
    unicode(code.hwnd, '界' as usize, 2)?;
    let repeated = next_edit().expect("private character input");
    assert_eq!(repeated.replaced, 2..2);
    assert!(repeated.inserted == "界界");
    form.edit(repeated).unwrap();
    assert!(caret(code.hwnd)?.left > masked_caret.left);
    SendMessageW(
        code.hwnd,
        WM_LBUTTONDBLCLK,
        Some(WPARAM(1)),
        Some(LPARAM(0x10000c)),
    );
    code.menu_with(&window, LPARAM(-1), |menu, _| {
        for forbidden in [WM_COPY, WM_CUT, WM_UNDO] {
            assert_eq!(GetMenuState(menu, forbidden, MF_BYCOMMAND), u32::MAX);
        }
        assert_eq!(
            GetMenuItemCount(Some(menu)),
            4,
            "paste, delete, separator, select all"
        );
        assert!(!disabled(menu, WM_CLEAR));
        WM_CUT
    })?;
    assert!(next_edit().is_none());
    code.transfer_with(&window, WM_PASTE, |_| Ok(Some("Z".into())))?;
    let edit = next_edit().expect("replacement of a selected code");
    assert_eq!(edit.replaced, 0..4);
    assert_eq!(caret(code.hwnd)?, masked_caret);
    assert!(
        sample(code.hwnd) == filled,
        "one grapheme should draw the same mask"
    );
    code.transfer_with(&window, WM_PASTE, |_| {
        window.activate(2);
        Ok(Some("stale".into()))
    })?;
    assert_eq!(GetFocus(), notes);
    assert!(next_edit().is_none());
    form.edit(edit).unwrap();

    // Fill the last slot after a refusal. A rejected paste must not
    // consume even a prefix, advance the revision or change selection.
    for (index, limit, used) in [(0, 48, 0), (1, 64, 1)] {
        window.activate(index);
        let field = &fields[index];
        assert_eq!(GetFocus(), field.hwnd);
        field.transfer_with(&window, WM_PASTE, |_| {
            Ok(Some("x".repeat(limit - used - 1)))
        })?;
        let filled = next_edit().unwrap();
        let revision = filled.revision;
        form.edit(filled).unwrap();
        field.transfer_with(&window, WM_PASTE, |_| Ok(Some("a🦊".into())))?;
        assert!(next_edit().is_none(), "oversized paste reached Contract");
        let type_text = |text: &str| -> Result<()> {
            for unit in text.encode_utf16() {
                window.handle(field.hwnd, WM_CHAR, WPARAM(unit as usize), LPARAM(0))?;
            }
            Ok(())
        };
        type_text("🦊")?;
        unicode(field.hwnd, '🦊' as usize, 1)?;
        assert!(next_edit().is_none(), "partial surrogate reached Contract");
        unicode(field.hwnd, 'Z' as usize, u16::MAX as isize)?;
        let last = next_edit().expect("held key should fill the last available unit");
        type_text("Q")?;
        assert_eq!(last.inserted, "Z");
        assert_eq!(last.replaced, limit - 1..limit - 1);
        assert_eq!(last.revision, revision + 1);
        form.edit(last).unwrap();
        assert!(next_edit().is_none());

        // A later frame can raise the limit without replacing the draft.
        let mut page = form.stage().unwrap();
        page.fields[index].max_length = Some(limit as u32 + 2);
        let displayed = page.revision;
        // A character burst can put the posted frame notification behind
        // every input. Free the reply slot without waiting for that message.
        form.present(page.painted).unwrap();
        send.try_send(PaintReply {
            content_height: page.content_height,
            fields: page.fields,
            buttons: page.buttons,
            revision: displayed,
            view: Some(view),
            requested: false,
        })
        .unwrap();
        let mut remaining = "🦊Q".encode_utf16();
        let mut first = true;
        let first_message = MSG {
            hwnd: field.hwnd,
            message: WM_CHAR,
            wParam: WPARAM('Q' as usize),
            lParam: LPARAM(0x40000002),
            ..Default::default()
        };
        let other = field.characters(&window, first_message, || {
            assert_eq!(index, 0, "private input read ahead");
            if first {
                first = false;
                assert!(next_edit().is_none(), "input used a future limit");
                assert_eq!(
                    field.revision.get(),
                    displayed,
                    "ready frame starved by typing"
                );
            }
            remaining.next().map(|u| MSG {
                hwnd: field.hwnd,
                message: WM_CHAR,
                wParam: WPARAM(u as usize),
                ..Default::default()
            })
        })?;
        assert!(other.is_none());
        if index == 1 {
            assert!(next_edit().is_none());
            assert_eq!(field.revision.get(), displayed);
            type_text("🦊Q")?;
        }
        assert_eq!(first, index == 1);
        let more = next_edit().unwrap();
        assert_eq!(more.inserted, "🦊");
        assert_eq!(more.replaced, limit..limit);
        assert_eq!(more.displayed, displayed);
        form.edit(more).unwrap();
        assert!(next_edit().is_none());
    }

    // The window must accept another edit before DirectWrite catches up.
    let code_caret = caret(code.hwnd)?;
    window.activate(2);
    let paragraph = "Latin עברית كتب ".repeat(4096);
    let end = 2 + paragraph.encode_utf16().count();
    note.transfer_with(&window, WM_PASTE, |_| Ok(Some(paragraph)))?;
    let pasted = next_edit().unwrap();
    assert_eq!(pasted.replaced, 2..2);
    GetGUIThreadInfo(GetWindowThreadProcessId(notes, None), &mut info)?;
    assert!(info.hwndCaret.is_invalid(), "stale caret during reflow");
    note.handle(&window, WM_CHAR, WPARAM('W' as usize), LPARAM(0))?;
    let typed = next_edit().unwrap();
    assert_eq!(typed.inserted, "W");
    assert_eq!(typed.replaced, end..end);
    assert_eq!(typed.revision, pasted.revision + 1);
    let home = MSG {
        hwnd: notes,
        message: WM_KEYDOWN,
        wParam: WPARAM(VK_HOME.0 as usize),
        ..Default::default()
    };
    let before = std::time::Instant::now();
    assert!(note.key(&window, &home)?);
    let home_time = before.elapsed();
    GetGUIThreadInfo(GetWindowThreadProcessId(notes, None), &mut info)?;
    assert!(
        info.hwndCaret.is_invalid(),
        "Home shaped the whole paragraph during dispatch"
    );
    let input = std::time::Instant::now();
    note.handle(&window, WM_CHAR, WPARAM('X' as usize), LPARAM(0))?;
    unicode(notes, '🦊' as usize, 2)?;
    let dispatch = input.elapsed();
    assert!(next_edit().is_none(), "X overtook Home");
    let placed = loop {
        assert!(
            before.elapsed().as_secs() < 10,
            "Home then X failed to settle"
        );
        paint(notes)?;
        if let Some(edit) = next_edit() {
            break edit;
        }
    };
    println!(
        "Home during reflow {home_time:?}, X and emoji dispatch {dispatch:?}, to edit {:?}",
        input.elapsed()
    );
    assert!(placed.replaced.start < end, "Home must precede X");
    assert!(placed.replaced.start > end - 200);
    assert_eq!(placed.inserted, "X");
    assert_eq!(placed.revision, typed.revision + 1);
    let after = next_edit().expect("held emoji after Home and X");
    let at = placed.replaced.start + 1;
    assert_eq!(after.replaced, at..at);
    assert_eq!(after.inserted, "🦊🦊");
    assert_eq!(after.revision, placed.revision + 1);
    assert!(settle(notes)?.left > start.left);
    GdiFlush().ok()?;
    println!("Home, X and emoji through paint {:?}", before.elapsed());
    window.activate(1);
    assert_eq!(caret(code.hwnd)?, code_caret);
    assert!(next_edit().is_none());
    window.activate(2);
    let undo = std::time::Instant::now();
    assert_eq!(note.handle(&window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
    GdiFlush().ok()?;
    println!(
        "Undo across focus change through flush {:?}",
        undo.elapsed()
    );
    assert_eq!(caret(notes)?.left, start.left);
    let undone = next_edit().expect("undo X and both emoji after focus transfer");
    assert_eq!(
        undone.replaced,
        placed.replaced.start..placed.replaced.start + 5
    );
    assert!(undone.inserted.is_empty());
    assert_eq!(undone.revision, after.revision + 1);
    assert!(next_edit().is_none());

    let replace_all = |text: String| -> Result<()> {
        note.transfer_with(&window, WM_PASTE, |store| {
            store.navigate(exact_windows_editor::tsf::Motion::SelectAll, false)?;
            Ok(None)
        })?;
        note.transfer_with(&window, WM_PASTE, |_| Ok(Some(text)))?;
        next_edit().expect("replace the note");
        Ok(())
    };
    let type_text = |text: &str| -> Result<()> {
        for unit in text.encode_utf16() {
            note.handle(&window, WM_CHAR, WPARAM(unit as usize), LPARAM(0))?;
        }
        Ok(())
    };
    let repeat = |key: VIRTUAL_KEY, flags| -> Result<()> {
        assert!(note.key(
            &window,
            &MSG {
                wParam: WPARAM(key.0 as usize),
                lParam: LPARAM(flags),
                ..home
            }
        )?);
        Ok(())
    };
    let press = |key| repeat(key, 0);

    replace_all("first".into())?;
    note.set_limit(Some(8));
    repeat(VK_RETURN, 0x40000005)?;
    note.set_limit(None);
    let breaks = next_edit().expect("held Enter");
    assert_eq!(breaks.replaced, 5..5);
    assert_eq!(breaks.inserted, "\n\n\n");
    assert!(next_edit().is_none());
    assert_eq!(note.handle(&window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
    assert_eq!(next_edit().unwrap().replaced, 5..8);

    // PeekMessage can dispatch a focus transfer before returning the next
    // queued character. The old field must give that message back.
    let unit = |ch: char, count: isize| MSG {
        hwnd: notes,
        message: WM_CHAR,
        wParam: WPARAM(ch as usize),
        lParam: LPARAM(count),
        ..Default::default()
    };
    note.set_limit(Some(6));
    let mut queued = [unit('B', 3), unit('C', 1)].into_iter();
    let returned = note.characters(&window, unit('A', 2), || {
        let msg = queued.next().expect("read past focus transfer");
        if queued.len() == 1 {
            note.set_limit(Some(8));
        } else {
            window.activate(0);
        }
        Some(msg)
    })?;
    assert_eq!(GetFocus(), fields[0].hwnd);
    assert_eq!(returned.unwrap().wParam.0, 'C' as usize);
    for (at, text) in [(5, "A"), (6, "BB")] {
        let edit = next_edit().expect("missing edit before focus transfer");
        assert_eq!(edit.inserted, text);
        assert_eq!(edit.replaced, at..at);
    }
    assert!(next_edit().is_none());
    window.activate(2);
    note.set_limit(None);
    assert_eq!(note.handle(&window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
    assert_eq!(next_edit().unwrap().replaced, 5..8);
    assert!(next_edit().is_none());

    let lines = "abc\ndefgh\n\n".repeat(80);
    for (key, count) in [(VK_UP, 23), (VK_PRIOR, 3), (VK_LEFT, 107)] {
        replace_all(lines.clone())?;
        repeat(key, 0x40000000 | count)?;
        type_text("!")?;
        let grouped = next_edit().expect("edit after held navigation");
        let grouped_caret = settle(notes)?;
        replace_all(lines.clone())?;
        for _ in 0..count {
            press(key)?;
        }
        type_text("!")?;
        assert_eq!(grouped.replaced, next_edit().unwrap().replaced, "{key:?}");
        assert_eq!(grouped_caret, settle(notes)?, "{key:?}");
    }

    // A rounded window edge must not move an insertion to a different word.
    for (phrase, width, position) in [("a א12ב כ 34 x ", 149, 100), ("Latin עברית كتب ", 153, 129)]
    {
        let mut page = form.stage().unwrap();
        page.fields[2].area.w = width + 20;
        show(&mut form, page, view, false);
        replace_all(format!("東京{}W", phrase.repeat(8)))?;
        press(VK_HOME)?;
        type_text("X")?;
        assert_eq!(
            next_edit().unwrap().replaced,
            position..position,
            "{width} DIPs"
        );
    }
    let page = form.stage().unwrap();
    show(&mut form, page, view, false);
    replace_all("red green blue".into())?;
    let at = |offset| -> Result<LPARAM> {
        press(VK_HOME)?;
        for _ in 0..offset {
            press(VK_RIGHT)?;
        }
        let rect = caret(notes)?;
        Ok(LPARAM(
            ((rect.top + rect.bottom) as isize / 2) << 16 | rect.left as isize,
        ))
    };
    let (red, green, blue) = (at(1)?, at(6)?, at(12)?);
    let pointer = |msg, position| -> Result<std::ops::Range<usize>> {
        note.handle(&window, msg, WPARAM(1), position)?;
        let mut range = None;
        note.transfer_with(&window, WM_PASTE, |store| {
            range = Some(store.selection());
            Ok(None)
        })?;
        Ok(range.unwrap())
    };
    assert_eq!(pointer(WM_LBUTTONDBLCLK, green)?, 4..10);
    assert_eq!(GetCapture(), notes, "word selection lost mouse capture");
    assert_eq!(pointer(WM_MOUSEMOVE, blue)?, 4..14);
    assert_eq!(pointer(WM_MOUSEMOVE, red)?, 0..10);
    assert_eq!(pointer(WM_MOUSEMOVE, green)?, 4..10);
    assert_eq!(pointer(WM_LBUTTONUP, green)?, 4..10);
    assert_ne!(GetCapture(), notes);
    assert_eq!(pointer(WM_MOUSEMOVE, red)?, 4..10);
    assert_eq!(pointer(WM_LBUTTONDOWN, red)?, 1..1);
    assert_eq!(pointer(WM_MOUSEMOVE, green)?, 1..6);
    pointer(WM_LBUTTONUP, green)?;
    assert_eq!(pointer(WM_LBUTTONDBLCLK, green)?, 4..10);
    press(VK_HOME)?;
    assert_eq!(pointer(WM_MOUSEMOVE, blue)?, 0..0);
    assert_ne!(GetCapture(), notes, "drag survived a changed selection");
    assert_eq!(pointer(WM_LBUTTONDBLCLK, green)?, 4..10);
    type_text("x")?;
    assert_eq!(next_edit().unwrap().replaced, 4..10);
    assert_eq!(pointer(WM_MOUSEMOVE, red)?, 5..5);
    assert_ne!(GetCapture(), notes, "drag survived a changed document");
    replace_all("abc\n".repeat(100))?;
    check_drag(&window, 2)?;
    assert!(next_edit().is_none());

    let long = "Latin עברית كتب ".repeat(4096);
    let end = long.encode_utf16().count();
    for tail in ["W", "Done.", "v2.0", "end)", "東京。"] {
        let before = std::time::Instant::now();
        replace_all(format!("{long}{tail}"))?;
        press(VK_LEFT)?;
        type_text("🦊")?;
        let immediate = next_edit();
        let dispatch = before.elapsed();
        let early = immediate.is_some();
        let final_caret = settle(notes)?;
        GdiFlush().ok()?;
        println!(
            "Wrapped Left after {tail}, dispatch {dispatch:?}, early {early}, paint {:?}",
            before.elapsed()
        );
        let edit = immediate.or_else(next_edit).unwrap();
        assert_eq!(edit.inserted, "🦊");
        let at = end + tail.encode_utf16().count() - 1;
        assert_eq!(edit.replaced, at..at);
        assert!(next_edit().is_none());
        assert_eq!(note.handle(&window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
        assert_eq!(next_edit().unwrap().replaced, at..at + 2);
        let restored = settle(notes)?;
        press(VK_RIGHT)?;
        press(VK_LEFT)?;
        assert_eq!(caret(notes)?, restored);
        type_text("🦊")?;
        assert_eq!(next_edit().unwrap().replaced, edit.replaced);
        assert_eq!(settle(notes)?, final_caret);
        assert!(early, "Left after {tail} waited for wrapping");
    }

    // Fill just the visible height with short rows below the paste.
    // One more row would put the long paragraph past the old margin.
    let mut area = RECT::default();
    GetClientRect(notes, &mut area)?;
    let dpi = GetDpiForWindow(notes) as usize;
    let scale = |dip: usize| (dip * dpi + 48) / 96;
    let rows = (area.bottom as usize - 2 * scale(8)).div_ceil(scale(22));
    let full = long.replacen("Latin", "Roman", 1) + &"\nabc".repeat(rows);
    let last = end + 4 * rows - 3;
    let before = std::time::Instant::now();
    replace_all(full.clone())?;
    press(VK_HOME)?;
    type_text("X")?;
    let edit = next_edit().expect("Home held by an invisible paragraph");
    assert_eq!(edit.replaced, last..last);
    assert_eq!(edit.inserted, "X");
    let bottom = caret(notes)?;
    GdiFlush().ok()?;
    println!(
        "hidden neighbor, {rows} short rows, paste and Home through paint {:?}",
        before.elapsed()
    );
    for _ in 1..rows {
        press(VK_UP)?;
    }
    assert!(caret(notes)?.top < bottom.top);
    let crossing = std::time::Instant::now();
    press(VK_UP)?;
    type_text("Y")?;
    let dispatched = crossing.elapsed();
    let immediate = next_edit();
    println!(
        "Up into a hidden paragraph and Y dispatch {dispatched:?}, immediate {}",
        immediate.is_some()
    );
    assert!(
        immediate.is_none(),
        "Up measured the hidden paragraph during dispatch"
    );
    GetGUIThreadInfo(GetWindowThreadProcessId(notes, None), &mut info)?;
    assert!(info.hwndCaret.is_invalid());
    let painted = settle(notes)?;
    let inserted = next_edit().expect("Y queued after Up");
    assert!(inserted.replaced.start < end);
    assert_eq!(inserted.inserted, "Y");
    assert!(next_edit().is_none());
    GdiFlush().ok()?;
    println!("Up and Y through paint {:?}", crossing.elapsed());
    assert_eq!(note.handle(&window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
    assert_eq!(next_edit().unwrap().replaced.start, inserted.replaced.start);
    let restored = settle(notes)?;
    press(VK_DOWN)?;
    press(VK_UP)?;
    assert_eq!(settle(notes)?, restored);
    type_text("Y")?;
    assert_eq!(next_edit().unwrap().replaced, inserted.replaced);
    assert_eq!(settle(notes)?, painted);

    // One message covers both the ready rows and the hidden paragraph.
    replace_all(full)?;
    press(VK_HOME)?;
    type_text("X")?;
    assert_eq!(next_edit().unwrap().replaced, last..last);
    repeat(VK_UP, 0x40000000 | rows as isize)?;
    type_text("Y")?;
    assert_eq!(settle(notes)?, painted);
    assert_eq!(next_edit().unwrap().replaced, inserted.replaced);
    assert!(next_edit().is_none());

    replace_all(format!("{long}W{}", "\nabc".repeat(rows)))?;
    press(VK_HOME)?;
    for _ in 1..rows {
        press(VK_UP)?;
    }
    let crossing = std::time::Instant::now();
    press(VK_LEFT)?;
    type_text("🦊")?;
    let immediate = next_edit();
    let dispatch = crossing.elapsed();
    let early = immediate.is_some();
    let painted = settle(notes)?;
    GdiFlush().ok()?;
    println!(
        "Left across a hard break and emoji, dispatch {dispatch:?}, early {early}, paint {:?}",
        crossing.elapsed()
    );
    let first_paint = pixels();
    let inserted = immediate.or_else(next_edit).unwrap();
    assert_eq!(inserted.replaced, end + 1..end + 1);
    assert_eq!(inserted.inserted, "🦊");
    assert_eq!(note.handle(&window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
    assert_eq!(next_edit().unwrap().replaced, end + 1..end + 3);
    settle(notes)?;
    press(VK_RIGHT)?;
    press(VK_LEFT)?;
    type_text("🦊")?;
    assert_eq!(next_edit().unwrap().replaced, inserted.replaced);
    assert_eq!(settle(notes)?, painted);
    assert!(pixels() == first_paint);
    assert!(early, "Left waited for the unedited paragraph");

    // The last paragraph can accept Home and typing independently of the first.
    let first = end + 1;
    let start_edit = std::time::Instant::now();
    replace_all(long + "\nabcdef")?;
    press(VK_HOME)?;
    press(VK_RIGHT)?;
    press(VK_RIGHT)?;
    type_text("🦊")?;
    let local = next_edit().expect("Home waited for the previous paragraph");
    let elapsed = start_edit.elapsed();
    assert_eq!(local.replaced, first + 2..first + 2);
    assert_eq!(local.inserted, "🦊");
    assert!(next_edit().is_none());
    GetGUIThreadInfo(GetWindowThreadProcessId(notes, None), &mut info)?;
    assert!(info.hwndCaret.is_invalid());
    settle(notes)?;
    GdiFlush().ok()?;
    println!(
        "65536-unit neighbor, paste and Home through edit {elapsed:?}, paint {:?}",
        start_edit.elapsed()
    );

    // Hold the previous pixels through every movement before typing.
    for (letter, keys, rights) in [("W", &[VK_HOME][..], 0), ("N", &[VK_UP, VK_HOME][..], 3)] {
        replace_all(letter.repeat(16384))?;
        let old = pixels();
        for key in keys {
            press(*key)?;
        }
        if rights > 0 {
            repeat(VK_RIGHT, 0x40000000 | rights)?;
        }
        type_text("🦊")?;
        assert!(next_edit().is_none());
        paint(notes)?;
        paint(notes)?;
        let queued = next_edit().expect("typing on the layout reply");
        assert_eq!(queued.inserted, "🦊");
        assert!(next_edit().is_none());
        GetGUIThreadInfo(GetWindowThreadProcessId(notes, None), &mut info)?;
        assert!(info.hwndCaret.is_invalid());
        assert!(
            pixels() == old,
            "painted the paste underneath queued typing after {keys:?}"
        );
        let final_caret = settle(notes)?;
        assert!(pixels() != old);
        assert_eq!(note.handle(&window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
        let restored = caret(notes)?;
        println!(
            "{keys:?} edited at {:?}, before {restored:?}, after {final_caret:?}",
            queued.replaced
        );
        if keys == [VK_HOME] {
            assert_eq!(restored.left, start.left);
            assert!(final_caret.left > start.left);
        }
        assert_eq!(
            next_edit().unwrap().replaced,
            queued.replaced.start..queued.replaced.start + 2
        );

        // Repeat with a painted view at every key. Inserting an emoji can
        // move the following word to a new line and change the caret side.
        note.transfer_with(&window, WM_PASTE, |store| {
            store.navigate(exact_windows_editor::tsf::Motion::End, false)?;
            Ok(None)
        })?;
        note.handle(&window, WM_PAINT, WPARAM(0), LPARAM(0))?;
        for key in keys {
            press(*key)?;
        }
        for _ in 0..rights {
            press(VK_RIGHT)?;
        }
        assert_eq!(caret(notes)?, restored);
        type_text("🦊")?;
        assert_eq!(next_edit().unwrap().replaced, queued.replaced);
        assert_eq!(settle(notes)?, final_caret);
    }

    // A refused character still has to display the paste and the movement.
    replace_all("M".repeat(16384))?;
    note.set_limit(Some(16384));
    press(VK_HOME)?;
    type_text("X")?;
    assert_eq!(settle(notes)?.left, start.left);
    assert!(next_edit().is_none());
    note.set_limit(None);

    // A queued key can become resolvable on the first worker reply.
    let prefix = "A".repeat(8192) + "\n";
    let first = prefix.len();
    replace_all(prefix + &"B".repeat(8192))?;
    note.transfer_with(&window, WM_PASTE, |store| {
        store.navigate(exact_windows_editor::tsf::Motion::ParagraphUp, false)?;
        Ok(None)
    })?;
    press(VK_HOME)?;
    type_text("Q")?;
    assert!(next_edit().is_none());
    paint(notes)?;
    paint(notes)?;
    let placed_early = next_edit().expect("the next paragraph held a ready key");
    assert_eq!(placed_early.replaced, first..first);
    assert_eq!(placed_early.inserted, "Q");
    settle(notes)?;
    assert!(next_edit().is_none());

    // Focus transfer must finish this field's input with its own decoder.
    replace_all("A".repeat(16384) + "\nabcdef")?;
    press(VK_UP)?;
    press(VK_DOWN)?;
    press(VK_HOME)?;
    repeat(VK_RIGHT, 0x40000002)?;
    type_text("🦊!")?;
    press(VK_LEFT)?;
    type_text("?")?;
    assert!(next_edit().is_none());
    window.activate(1);
    let first = 16385 + 2;
    for (at, expected) in [(first, "🦊"), (first + 2, "!"), (first + 2, "?")] {
        let edit = next_edit().unwrap();
        assert_eq!(edit.inserted, expected);
        assert_eq!(edit.replaced, at..at);
        assert_eq!(edit.field, placed.field);
    }
    assert_eq!(caret(code.hwnd)?, code_caret);
    assert!(next_edit().is_none());
    window.activate(2);

    // Input after a text service changes the target belongs to its new selection.
    replace_all("B".repeat(16384))?;
    press(VK_HOME)?;
    type_text("stale")?;
    let client = manager.Activate()?;
    request(client, Service::Select)?;
    manager.Deactivate()?;
    type_text("S")?;
    let fresh = next_edit().expect("the first character after a service selection");
    assert_eq!(fresh.inserted, "S");
    assert_eq!(fresh.replaced, 0..2);
    settle(notes)?;
    assert!(next_edit().is_none());

    // A supplied plan can also mount an input without a length limit.
    window.activate(0);
    let name = &fields[0];
    name.set_limit(None);
    let mut paste_arrow = |suffix: &str, early: bool| -> Result<usize> {
        name.transfer_with(&window, WM_PASTE, |store| {
            store.navigate(exact_windows_editor::tsf::Motion::SelectAll, false)?;
            Ok(None)
        })?;
        let long = "Latin עברית كتب ".repeat(4096) + suffix;
        let end = long.encode_utf16().count();
        let start = std::time::Instant::now();
        name.transfer_with(&window, WM_PASTE, |_| Ok(Some(long)))?;
        let pasted = next_edit().unwrap();
        let dispatch = start.elapsed();
        GetGUIThreadInfo(GetWindowThreadProcessId(name.hwnd, None), &mut info)?;
        assert!(info.hwndCaret.is_invalid(), "paste waited for a full line");
        assert!(name.key(
            &window,
            &MSG {
                hwnd: name.hwnd,
                wParam: WPARAM(VK_LEFT.0 as usize),
                ..home
            }
        )?);
        for unit in "🦊".encode_utf16() {
            name.handle(&window, WM_CHAR, WPARAM(unit as usize), LPARAM(0))?;
        }
        let immediate = next_edit();
        let typed_at = start.elapsed();
        assert_eq!(
            immediate.is_some(),
            early,
            "wrong layout dependency for {suffix}"
        );
        let restored = settle(name.hwnd)?;
        GdiFlush().ok()?;
        println!(
            "{end} units, paste {dispatch:?}, early {early}, input {typed_at:?}, paint {:?}",
            start.elapsed()
        );
        let typed = immediate.or_else(next_edit).unwrap();
        assert_eq!(typed.field, pasted.field);
        assert_eq!(typed.revision, pasted.revision + 1);
        assert_eq!(typed.replaced, end - 1..end - 1);
        assert_eq!(typed.inserted, "🦊");
        assert!(next_edit().is_none());
        assert_eq!(name.handle(&window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
        assert_eq!(next_edit().unwrap().replaced, end - 1..end + 1);
        assert!(settle(name.hwnd)?.left <= restored.left);
        Ok(end)
    };
    paste_arrow("tail", true)?;
    paste_arrow("tail!", true)?;
    paste_arrow("tail)", true)?;
    let end = paste_arrow(&format!("tail{}", "!".repeat(65)), false)?;
    name.transfer_with(&window, WM_PASTE, |store| {
        store.navigate(exact_windows_editor::tsf::Motion::SelectAll, false)?;
        Ok(None)
    })?;
    name.transfer_with(&window, WM_PASTE, |_| Ok(Some("W".repeat(512))))?;
    assert_eq!(next_edit().unwrap().replaced, 0..end);
    check_drag(&window, 0)?;
    assert!(next_edit().is_none());
    window.activate(1);
    assert_eq!(caret(code.hwnd)?, code_caret);
    held::burst(&window, &mut form, &events, reply)
}

unsafe fn check_drag(window: &Window, index: usize) -> Result<()> {
    use exact_windows_editor::tsf::Motion;
    let field = &window.children().fields[index];
    let hwnd = field.hwnd;
    let mut area = RECT::default();
    GetClientRect(hwnd, &mut area)?;
    let horizontal = index == 0;
    let edge = if horizontal { area.right } else { area.bottom };
    let pointer = |msg, along: i32| {
        let (x, y) = if horizontal {
            (along, area.bottom / 2)
        } else {
            (0, along)
        };
        let point = LPARAM((y as isize) << 16 | x as u16 as isize);
        field.handle(window, msg, WPARAM(usize::from(msg != WM_LBUTTONUP)), point)
    };
    let selection = || field.store().selection();
    let timer = || {
        let start = std::time::Instant::now();
        let mut msg = MSG::default();
        while !PeekMessageW(&mut msg, Some(hwnd), WM_TIMER, WM_TIMER, PM_REMOVE).as_bool() {
            assert!(start.elapsed().as_secs() < 2, "drag stopped at the edge");
            MsgWaitForMultipleObjectsEx(None, 100, QS_TIMER, MWMO_INPUTAVAILABLE);
        }
        msg
    };
    let tick = |msg: MSG| {
        DispatchMessageW(&msg);
    };
    let outside = edge + 30;
    if !horizontal {
        let store = field.store();
        store.navigate(Motion::Home, false)?;
        for _ in 0..50 {
            store.navigate(Motion::ParagraphDown, false)?;
        }
    }
    pointer(WM_LBUTTONDOWN, edge - 16)?;
    assert_eq!(GetCapture(), hwnd);
    pointer(WM_MOUSEMOVE, -30)?;
    let first = selection();
    let stale = timer();
    tick(stale);
    let second = selection();
    assert_eq!(first.end, second.end);
    assert!(second.start < first.start);
    pointer(WM_LBUTTONUP, -30)?;
    assert_ne!(GetCapture(), hwnd);
    tick(stale);
    assert_eq!(selection(), second);

    if horizontal {
        field.store().navigate(Motion::Home, false)?;
    }
    pointer(WM_LBUTTONDOWN, 20)?;
    pointer(WM_MOUSEMOVE, outside)?;
    let first = selection();
    for _ in 0..50 {
        pointer(WM_MOUSEMOVE, outside)?;
    }
    assert_eq!(selection(), first, "pointer rate changed the scroll speed");
    tick(stale);
    assert_eq!(selection(), first, "old tick advanced the new drag");
    tick(timer());
    let second = selection();
    assert_eq!(first.start, second.start);
    assert!(second.end > first.end);
    let queued = timer();
    pointer(WM_LBUTTONUP, 20)?;
    assert_ne!(GetCapture(), hwnd);
    let released = selection();
    assert_ne!(released, second);
    tick(queued);
    assert_eq!(selection(), released, "scroll continued after release");

    pointer(WM_LBUTTONDOWN, 20)?;
    pointer(WM_MOUSEMOVE, outside)?;
    let queued = timer();
    pointer(WM_MOUSEMOVE, 20)?;
    let inside = selection();
    tick(queued);
    assert_eq!(selection(), inside, "scroll continued inside");

    pointer(WM_MOUSEMOVE, outside)?;
    let queued = timer();
    SetCapture(window.hwnd);
    assert_eq!(GetCapture(), window.hwnd);
    let before = selection();
    tick(queued);
    assert_eq!(selection(), before);
    ReleaseCapture()?;
    pointer(WM_LBUTTONDOWN, 20)?;
    pointer(WM_MOUSEMOVE, outside)?;
    let queued = timer();
    pointer(WM_CANCELMODE, 0)?;
    assert_ne!(GetCapture(), hwnd);
    let before = selection();
    tick(queued);
    assert_eq!(selection(), before);
    pointer(WM_LBUTTONDOWN, 20)?;
    pointer(WM_MOUSEMOVE, outside)?;
    window.activate(if index == 1 { 0 } else { 1 });
    assert_ne!(GetCapture(), hwnd, "drag survived a focus switch");
    window.activate(index);
    Ok(())
}
