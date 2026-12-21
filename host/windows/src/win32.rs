//! The window thread owns the STA and posts input, including during native
//! move and resize loops. It neither calls the engine nor borrows its state.
use crate::{Animation, Display, Frame, Held, Input, Message, Program, Quad, Targets, TextLayer};
use exact_plan::Plan;
use std::{
    ptr::{null, null_mut},
    sync::mpsc::{self, RecvTimeoutError, TrySendError},
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{DataExchange::*, Memory::*},
        System::{LibraryLoader::GetModuleHandleW, Ole::*},
        UI::{
            Controls::Dialogs::*,
            HiDpi::*,
            Input::{Ime::*, KeyboardAndMouse::*},
            WindowsAndMessaging::*,
        },
    },
};

const STOPPED: u32 = WM_APP + 1;
const INITIAL: (i32, i32) = (640, 480);

fn error(operation: &str) -> String {
    format!("{operation}: {}", std::io::Error::last_os_error())
}

#[cfg(feature = "warp")]
mod composition;
mod drag;
#[cfg(feature = "quads")]
mod quads;
#[cfg(feature = "warp")]
mod retained;

#[cfg(feature = "warp")]
mod alarm;
#[cfg(feature = "warp")]
use alarm::{channel, Receiver, Sender};
#[cfg(not(feature = "warp"))]
use mpsc::{sync_channel as channel, Receiver, SyncSender as Sender};

struct App {
    program: Program,
    animation: Option<Animation<crate::ModuleCalls, crate::FetchHttp>>,
}

pub fn run(plan: Plan) -> Result<(), String> {
    run_program(Program::admit(plan, "/")?)
}

pub fn run_program(program: Program) -> Result<(), String> {
    #[cfg(feature = "directwrite")]
    let program = program.with_directwrite();
    launch(App {
        program,
        animation: None,
    })
}

#[cfg(feature = "quads")]
pub fn run_animated(
    plan: Plan,
    animation: Animation<crate::ModuleCalls, crate::FetchHttp>,
) -> Result<(), String> {
    launch(App {
        program: Program::admit(plan, "/")?,
        animation: Some(animation),
    })
}

fn launch(app: App) -> Result<(), String> {
    let style = if cfg!(feature = "warp") {
        WS_EX_NOREDIRECTIONBITMAP
    } else {
        0
    };
    unsafe { window(Some(procedure), style, |hwnd| pump(hwnd, app)) }
}

/// Run one window on an OLE STA.
///
/// # Safety
/// Supply a window procedure that handles callbacks from creation through
/// destruction, including messages before the pump starts. It must never
/// unwind across the Win32 boundary.
pub unsafe fn with_window(
    proc: WNDPROC,
    pump: impl FnOnce(HWND) -> Result<(), String>,
) -> Result<(), String> {
    window(proc, 0, pump)
}

unsafe fn window(
    proc: WNDPROC,
    style: WINDOW_EX_STYLE,
    pump: impl FnOnce(HWND) -> Result<(), String>,
) -> Result<(), String> {
    let result = OleInitialize(null());
    if result < 0 {
        return Err(format!("OleInitialize failed ({result:#x})"));
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { OleUninitialize() }
        }
    }
    let _apartment = Apartment;
    if SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_null() {
        return Err(error("SetThreadDpiAwarenessContext"));
    }
    let class = WNDCLASSW {
        hInstance: GetModuleHandleW(null()),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: w!("ExactWindow"),
        lpfnWndProc: proc,
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 {
        return Err(error("RegisterClassW"));
    }
    let hwnd = CreateWindowExW(
        style,
        class.lpszClassName,
        w!("Exact"),
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        INITIAL.0,
        INITIAL.1,
        null_mut(),
        null_mut(),
        class.hInstance,
        null(),
    );
    if hwnd.is_null() {
        return Err(error("CreateWindowExW"));
    }
    let result = initial_size(hwnd).and_then(|()| pump(hwnd));
    DestroyWindow(hwnd);
    UnregisterClassW(class.lpszClassName, class.hInstance);
    result
}

unsafe fn client_size(hwnd: HWND) -> Result<(u32, u32), String> {
    let mut rect = RECT::default();
    if GetClientRect(hwnd, &mut rect) == 0 {
        return Err(error("GetClientRect"));
    }
    Ok((rect.right as u32, rect.bottom as u32))
}

struct Port {
    hwnd: HWND,
    targets: Targets,
    tx: Sender<Message>,
}

impl Drop for Port {
    fn drop(&mut self) {
        unsafe { SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0) };
    }
}

unsafe fn initial_size(hwnd: HWND) -> Result<(), String> {
    let dpi = GetDpiForWindow(hwnd);
    if dpi == 0 {
        return Err("GetDpiForWindow returned no DPI".into());
    }
    let physical = |n| (n * dpi as i32 + 48) / USER_DEFAULT_SCREEN_DPI as i32;
    let mut rect = RECT {
        right: physical(INITIAL.0),
        bottom: physical(INITIAL.1),
        ..Default::default()
    };
    if AdjustWindowRectExForDpi(&mut rect, WS_OVERLAPPEDWINDOW, 0, 0, dpi) == 0 {
        return Err(error("AdjustWindowRectExForDpi"));
    }
    if SetWindowPos(
        hwnd,
        null_mut(),
        0,
        0,
        rect.right - rect.left,
        rect.bottom - rect.top,
        SWP_NOZORDER | SWP_NOMOVE | SWP_NOACTIVATE,
    ) == 0
    {
        return Err(error("SetWindowPos"));
    }
    Ok(())
}

unsafe fn pump(hwnd: HWND, app: App) -> Result<(), String> {
    let dpi = GetDpiForWindow(hwnd);
    let size = client_size(hwnd)?;
    let handle = hwnd as usize;
    let targets = Targets::default();
    let (tx, rx) = channel(256);
    let port = Box::new(Port {
        hwnd,
        targets: targets.clone(),
        tx: tx.clone(),
    });
    SetLastError(0);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*port as *const Port as isize);
    if GetLastError() != 0 {
        return Err(error("SetWindowLongPtrW"));
    }
    // OLE drag and drop supersedes WM_DROPFILES: the shell
    // reports the drag while it hovers, not only the drop. The
    // target lives until the pump ends and revokes it.
    let mut drop_target = drag::Target::new(hwnd);
    let registered = RegisterDragDrop(hwnd, (&mut *drop_target as *mut drag::Target).cast());
    if registered < 0 {
        return Err(format!("RegisterDragDrop failed ({registered:#x})"));
    }
    ShowWindow(hwnd, SW_SHOWNORMAL);
    let worker = thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || {
            let result =
                std::panic::catch_unwind(move || engine(handle, app, size, dpi, targets, tx, rx));
            PostMessageW(handle as HWND, STOPPED, 0, 0);
            result.map_err(|_| "engine panicked".to_string())?
        })
        .map_err(|e| format!("engine thread: {e}"))?;
    let mut msg = MSG::default();
    let status = loop {
        match GetMessageW(&mut msg, null_mut(), 0, 0) {
            -1 => break Err(error("GetMessageW")),
            0 if msg.wParam == 0 => break Ok(()),
            0 if msg.wParam == 2 => break Err("Windows input queue exceeded 256 messages".into()),
            0 => break Err("window procedure failed".into()),
            _ => {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    };
    RevokeDragDrop(hwnd);
    drop(drop_target);
    drop(port);
    worker.join().map_err(|_| "worker failed")??;
    status
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    std::panic::catch_unwind(|| handle(hwnd, message, wparam, lparam)).unwrap_or_else(|_| {
        PostQuitMessage(1);
        0
    })
}

unsafe fn handle(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let sender = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Port;
    if sender.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let tx = (*sender).tx.clone();
    let targets = (*sender).targets.clone();
    let post = |input| {
        // Losing an up or cancel can leave a different control armed.
        if let Err(TrySendError::Full(_)) = tx.try_send(targets.capture(input)) {
            PostQuitMessage(2);
        }
    };
    let x = lparam as i16 as i32;
    let y = (lparam >> 16) as i16 as i32;
    match message {
        WM_CLOSE => post(Input::Close),
        WM_QUERYENDSESSION => return 1,
        WM_ENDSESSION if wparam != 0 => post(Input::Close),
        STOPPED => PostQuitMessage(0),
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            BeginPaint(hwnd, &mut paint);
            EndPaint(hwnd, &paint);
            // DirectComposition retains the visual across exposure.
            #[cfg(not(feature = "warp"))]
            post(Input::Expose);
        }
        WM_SIZE if wparam == SIZE_MINIMIZED as usize => post(Input::Size(0, 0)),
        WM_SIZE | WM_DPICHANGED => {
            if message == WM_DPICHANGED {
                let r = *(lparam as *const RECT);
                if SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                ) == 0
                {
                    PostQuitMessage(1);
                    return 0;
                }
            }
            // A DPI change need not resize the client. A nested WM_SIZE
            // may report the same extent and DPI, which dispatch ignores.
            match client_size(hwnd) {
                Ok(size) => post(Input::Resize(size, GetDpiForWindow(hwnd))),
                Err(_) => PostQuitMessage(1),
            }
        }
        WM_SETCURSOR if (lparam & 0xffff) as u32 == HTCLIENT => {
            // The hand over a Markdown link of the displayed
            // frame; the arrow everywhere else is the class
            // cursor, left to the default procedure.
            let mut point = POINT::default();
            if GetCursorPos(&mut point) != 0
                && ScreenToClient(hwnd, &mut point) != 0
                && targets.over_link(point.x, point.y)
            {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                return 1;
            }
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        WM_LBUTTONDOWN => {
            post(Input::Down(x, y));
            SetCapture(hwnd);
        }
        WM_MOUSEMOVE => {
            if wparam & 0x0001 != 0 {
                post(Input::Move(x, y));
            }
        }
        WM_LBUTTONUP => {
            post(Input::Up(x, y));
            if GetCapture() == hwnd {
                ReleaseCapture();
            }
        }
        WM_CAPTURECHANGED | WM_KILLFOCUS | WM_CANCELMODE => {
            post(Input::Cancel);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        WM_MOUSEWHEEL => {
            let mut point = POINT { x, y };
            if ScreenToClient(hwnd, &mut point) != 0 {
                let delta = (wparam >> 16) as i16 as f32;
                post(Input::Wheel(
                    point.x,
                    point.y,
                    -delta * 48.0 / WHEEL_DELTA as f32,
                ));
            }
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let held = Held {
                shift: GetKeyState(VK_SHIFT as i32) < 0,
                control: GetKeyState(VK_CONTROL as i32) < 0,
                alt: GetKeyState(VK_MENU as i32) < 0,
                meta: GetKeyState(VK_LWIN as i32) < 0 || GetKeyState(VK_RWIN as i32) < 0,
            };
            if wparam as u16 == VK_V && held.control && !held.alt {
                if let Some(text) = clipboard_text(hwnd) {
                    post(Input::Paste(text));
                }
                return 0;
            }
            // The IME owns keys while it composes; the field
            // hears the composition, not the strokes.
            if wparam as u16 == VK_PROCESSKEY {
                return 0;
            }
            if held.control && !held.alt {
                match wparam as u16 {
                    VK_C => {
                        post(Input::Copy);
                        return 0;
                    }
                    VK_X => {
                        post(Input::Cut);
                        return 0;
                    }
                    VK_A => {
                        post(Input::Stroke("a", held, lparam & (1 << 30) != 0));
                        return 0;
                    }
                    _ => {}
                }
            }
            let name = match wparam as u16 {
                VK_LEFT if held.alt => "BrowserBack",
                VK_BACK => "Backspace",
                VK_DELETE => "Delete",
                _ if message == WM_SYSKEYDOWN => {
                    return DefWindowProcW(hwnd, message, wparam, lparam)
                }
                VK_LEFT => "ArrowLeft",
                VK_RIGHT => "ArrowRight",
                VK_UP => "ArrowUp",
                VK_DOWN => "ArrowDown",
                VK_TAB => "Tab",
                VK_RETURN => "Enter",
                VK_ESCAPE => "Escape",
                VK_SPACE => " ",
                VK_HOME => "Home",
                VK_END => "End",
                VK_NEXT => "PageDown",
                VK_PRIOR => "PageUp",
                VK_BROWSER_BACK => "BrowserBack",
                _ => return DefWindowProcW(hwnd, message, wparam, lparam),
            };
            post(Input::Stroke(name, held, lparam & (1 << 30) != 0));
        }
        WM_CHAR => {
            // Typed text, layout and dead keys already resolved by
            // Windows. Control characters are keys, not text; the
            // keydown arm above owns them. Surrogate halves pair up.
            thread_local! {
                static HIGH: std::cell::Cell<u16> = const { std::cell::Cell::new(0) };
            }
            let unit = wparam as u16;
            if (0xD800..0xDC00).contains(&unit) {
                HIGH.with(|high| high.set(unit));
            } else {
                let high = HIGH.with(|high| high.replace(0));
                let units = if high != 0 && (0xDC00..0xE000).contains(&unit) {
                    [high, unit]
                } else {
                    [unit, 0]
                };
                for character in
                    char::decode_utf16(units.into_iter().filter(|&u| u != 0)).map_while(Result::ok)
                {
                    if !character.is_control() {
                        post(Input::Char(character));
                    }
                }
            }
        }
        // IME composition paints inline in the field, so the
        // IME's own composition window stays hidden; its
        // candidate window still shows, at the caret.
        WM_IME_SETCONTEXT => {
            const ISC_SHOWUICOMPOSITIONWINDOW: isize = 0x8000_0000u32 as i32 as isize;
            return DefWindowProcW(hwnd, message, wparam, lparam & !ISC_SHOWUICOMPOSITIONWINDOW);
        }
        WM_IME_STARTCOMPOSITION => ime_place(hwnd, &targets),
        WM_IME_COMPOSITION => {
            ime_place(hwnd, &targets);
            let flags = lparam as u32;
            if flags & GCS_RESULTSTR != 0 {
                if let Some(text) = ime_string(hwnd, GCS_RESULTSTR).filter(|t| !t.is_empty()) {
                    post(Input::Commit(text));
                }
            }
            if flags & GCS_COMPSTR != 0 {
                post(Input::Compose(
                    ime_string(hwnd, GCS_COMPSTR).unwrap_or_default(),
                ));
            } else if flags & GCS_RESULTSTR != 0 {
                post(Input::Compose(String::new()));
            }
        }
        WM_IME_ENDCOMPOSITION => post(Input::Compose(String::new())),
        // Committed text arrived as GCS_RESULTSTR above; the
        // per-character echo would insert it twice.
        WM_IME_CHAR => {}
        _ => return DefWindowProcW(hwnd, message, wparam, lparam),
    }
    0
}

/// One IME string (composition or result) as text. The length
/// query answers in bytes, without a terminator.
fn ime_string(hwnd: HWND, which: IME_COMPOSITION_STRING) -> Option<String> {
    unsafe {
        let context = ImmGetContext(hwnd);
        if context.is_null() {
            return None;
        }
        let bytes = ImmGetCompositionStringW(context, which, null_mut(), 0);
        let text = (bytes > 0).then(|| {
            let mut units = vec![0u16; bytes as usize / 2];
            let read =
                ImmGetCompositionStringW(context, which, units.as_mut_ptr().cast(), bytes as u32);
            units.truncate((read.max(0) as usize) / 2);
            String::from_utf16_lossy(&units)
        });
        ImmReleaseContext(hwnd, context);
        text
    }
}

/// Put the IME candidate window under the field's caret, where
/// the engine thread last reported it.
fn ime_place(hwnd: HWND, targets: &Targets) {
    unsafe {
        let context = ImmGetContext(hwnd);
        if context.is_null() {
            return;
        }
        let (x, y) = targets.caret();
        let candidate = CANDIDATEFORM {
            dwIndex: 0,
            dwStyle: CFS_CANDIDATEPOS,
            ptCurrentPos: POINT { x, y },
            rcArea: RECT::default(),
        };
        ImmSetCandidateWindow(context, &candidate);
        let composition = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT { x, y },
            rcArea: RECT::default(),
        };
        ImmSetCompositionWindow(context, &composition);
        ImmReleaseContext(hwnd, context);
    }
}

/// Clipboard text for Ctrl+V, newlines normalized. None when the
/// clipboard holds no text; the field keeps what it had.
fn clipboard_text(hwnd: HWND) -> Option<String> {
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return None;
        }
        let text = (|| {
            let block = GetClipboardData(CF_UNICODETEXT as u32);
            if block.is_null() {
                return None;
            }
            let data = GlobalLock(block) as *const u16;
            if data.is_null() {
                return None;
            }
            let units = GlobalSize(block) / 2;
            let slice = std::slice::from_raw_parts(data, units);
            let end = slice.iter().position(|&unit| unit == 0).unwrap_or(units);
            let text: String = char::decode_utf16(slice[..end].iter().copied())
                .map_while(Result::ok)
                .filter(|&character| character != '\r')
                .collect();
            GlobalUnlock(block);
            (!text.is_empty()).then_some(text)
        })();
        CloseClipboard();
        text
    }
}

fn engine(
    handle: usize,
    mut app: App,
    size: (u32, u32),
    dpi: u32,
    targets: Targets,
    tx: Sender<Message>,
    rx: Receiver<Message>,
) -> Result<(), String> {
    // Async answers wake the loop with a tick, which settles
    // the mailbox into the session.
    let wake_targets = targets.clone();
    let wake = move || {
        let _ = tx.try_send(wake_targets.capture(Input::Tick));
    };
    let mut display = Display::start(&app.program, size, dpi, targets.clone(), wake, None)?;
    #[cfg(feature = "quads")]
    if app.animation.is_none() {
        app.animation = Animation::from_contract(&mut display.host);
    }
    let start = Instant::now();
    let now = move || start.elapsed().as_secs_f64() * 1000.0;
    display.host.lend_clock(Box::new(now))?;

    #[cfg(feature = "warp")]
    let premultiplied = cfg!(feature = "quads")
        && retained::input_driven(&mut display.host, app.animation.as_ref());

    // One frame in flight. Only the engine thread waits for the result.
    let (frames, incoming) = mpsc::sync_channel::<(Frame, Vec<Quad>, (u32, u32), TextLayer)>(0);
    let (results, done) = mpsc::sync_channel(0);
    thread::scope(|scope| {
        scope.spawn(move || {
            let aware =
                unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            if aware.is_null() {
                let failure = error("SetThreadDpiAwarenessContext");
                if incoming.recv().is_ok() {
                    let _ = results.send(Err(failure));
                }
                return;
            }
            #[cfg(feature = "warp")]
            let mut present = composition::presenter(handle, premultiplied);
            #[cfg(not(feature = "warp"))]
            let present = |frame: &Frame, _: &[Quad], pixels, _: &TextLayer| {
                blit(handle as HWND, frame, pixels)
            };
            for (frame, batch, pixels, text) in incoming {
                if results
                    .send(present(&frame, &batch, pixels, &text).map(|_| (frame, batch)))
                    .is_err()
                {
                    break;
                }
            }
        });
        let show = move |frame: Frame, batch: Vec<Quad>, pixels, text| {
            frames
                .send((frame, batch, pixels, text))
                .map_err(|_| "presenter stopped")?;
            done.recv().map_err(|_| "presenter stopped")?
        };
        let mut input = targets.capture(Input::Tick);
        let mut pending = None;
        let mut minimized = false;
        loop {
            match input.input {
                Input::Size(w, h) | Input::Resize((w, h), _) => minimized = w == 0 || h == 0,
                _ => (),
            }
            if app.animation.is_none() {
                input = display.sample(input, &mut pending, || rx.try_recv().ok())?;
            }
            let running = if cfg!(feature = "quads") {
                let animation = app.animation.as_mut().map(|a| (a, start.elapsed()));
                display.composed_text(input, animation, &show)?
            } else {
                display.deliver(input, |frame, pixels| {
                    show(frame, Vec::new(), pixels, TextLayer::default()).map(|(f, _)| f)
                })?
            };
            if !running {
                break;
            }
            let clock = start.elapsed();
            let deadline = display
                .host
                .deadline()
                .map(|at| Duration::from_secs_f64(at / 1000.0));
            let sample = app
                .animation
                .as_ref()
                .filter(|_| !minimized)
                .and_then(Animation::deadline);
            input = if let Some(event) = pending.take() {
                event
            } else {
                match deadline.into_iter().chain(sample).min() {
                    Some(at) => {
                        let wait = at.saturating_sub(clock);
                        match rx.recv_timeout(wait) {
                            Ok(event) => event,
                            Err(RecvTimeoutError::Timeout) => targets.capture(Input::Tick),
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    }
                    None => match rx.recv() {
                        Ok(event) => event,
                        Err(_) => break,
                    },
                }
            };
            // Neither a continuous input stream nor a timer faster than
            // the display should starve the other.
            display.host.wake(now())?;
        }
        Ok(())
    })
}

// The shared painter stores opaque 0xFFRRGGBB pixels. A negative height
// selects top-down rows, so the DIB needs no conversion or row reversal.
#[cfg(not(feature = "warp"))]
fn blit(hwnd: HWND, frame: &Frame, (w, h): (u32, u32)) -> Result<(), String> {
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = frame.width as i32;
    info.bmiHeader.biHeight = -(frame.height as i32);
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    unsafe {
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return Err(error("GetDC"));
        }
        let mode = SetStretchBltMode(dc, COLORONCOLOR);
        let rows = StretchDIBits(
            dc,
            0,
            0,
            w as i32,
            h as i32,
            0,
            0,
            frame.width as i32,
            frame.height as i32,
            frame.pixels.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        ReleaseDC(hwnd, dc);
        if mode == 0 || (rows <= 0 && IsIconic(hwnd) == 0) {
            return Err("could not display the window frame".into());
        }
    }
    Ok(())
}

/// Write text to the clipboard for a committed `copyText`.
pub(crate) fn set_clipboard_text(text: &str) {
    unsafe {
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let block = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2);
        if block.is_null() {
            return;
        }
        let data = GlobalLock(block) as *mut u16;
        if data.is_null() {
            GlobalFree(block);
            return;
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), data, units.len());
        GlobalUnlock(block);
        if OpenClipboard(null_mut()) == 0 {
            GlobalFree(block);
            return;
        }
        EmptyClipboard();
        if SetClipboardData(CF_UNICODETEXT as u32, block).is_null() {
            GlobalFree(block);
        }
        CloseClipboard();
    }
}

/// The system open-file picker for `showOpenFilePicker`: chosen
/// paths, or None when cancelled. Multi-select returns the
/// directory followed by each name, NUL-separated.
pub(crate) fn open_file_picker(multiple: bool) -> Option<Vec<String>> {
    unsafe {
        let mut buffer = vec![0u16; 32768];
        let mut dialog: OPENFILENAMEW = std::mem::zeroed();
        dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        dialog.lpstrFile = buffer.as_mut_ptr();
        dialog.nMaxFile = buffer.len() as u32;
        dialog.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
        if multiple {
            dialog.Flags |= OFN_ALLOWMULTISELECT;
        }
        if GetOpenFileNameW(&mut dialog) == 0 {
            return None;
        }
        let mut parts: Vec<String> = Vec::new();
        let mut start = 0;
        for (i, &unit) in buffer.iter().enumerate() {
            if unit == 0 {
                if i == start {
                    break;
                }
                parts.push(String::from_utf16_lossy(&buffer[start..i]));
                start = i + 1;
            }
        }
        match parts.len() {
            0 => None,
            1 => Some(parts),
            _ => {
                let dir = parts.remove(0);
                Some(
                    parts
                        .into_iter()
                        .map(|name| format!("{dir}\\{name}"))
                        .collect(),
                )
            }
        }
    }
}
