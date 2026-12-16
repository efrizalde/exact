mod button;
mod clipboard;
mod field;
mod paint;
#[cfg(test)]
#[path = "../tests/desktop/services.rs"]
mod services;

use crate::delivery::{Event, Queue, Viewport, TURN};
use button::PushButton;
use display::Rect;
use exact_windows_editor::Edit;
use exact_windows_form::{Button, Face, FormPlan, Page};
use field::Control;
use std::{
    cell::{Cell, OnceCell, RefCell},
    ffi::c_void,
    sync::mpsc::{sync_channel, Receiver, SyncSender},
    thread,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use windows_core::{w, Error, Result};

const READY: u32 = WM_APP + 1;
const DONE: u32 = WM_APP + 2;

impl Viewport {
    unsafe fn read(hwnd: HWND) -> Result<Self> {
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r)?;
        Ok(Self {
            pixels: (r.right, r.bottom),
            dpi: GetDpiForWindow(hwnd).max(1),
        })
    }

    fn scale(self) -> f32 {
        self.dpi as f32 / 96.
    }

    fn size(self) -> (u32, u32) {
        let unit = |n| (n as f32 / self.scale()).round().max(1.) as u32;
        (unit(self.pixels.0), unit(self.pixels.1))
    }

    fn physical(self, r: Rect) -> RECT {
        let px = |n| (n as f32 * self.scale()).round() as i32;
        RECT {
            left: px(r.x),
            top: px(r.y),
            right: px(r.x + r.w),
            bottom: px(r.y + r.h),
        }
    }
}

#[derive(Clone, Copy)]
enum Redraw {
    Idle,
    Pending,
    Again,
}

struct PaintReply {
    requested: bool,
    fields: Vec<Face>,
    buttons: Vec<Button>,
    revision: u64,
    view: Option<Viewport>,
}

fn engine(
    plan: FormPlan,
    handle: usize,
    mut view: Viewport,
    incoming: Receiver<Event>,
    published: SyncSender<PaintReply>,
) -> std::result::Result<(), String> {
    let mut form = plan.open(view.size())?;
    let (frames, pages) = sync_channel(0);
    let (done, results) = sync_channel(0);
    thread::scope(|scope| {
        let presenter = scope.spawn(move || paint::present(handle, pages, done));
        let mut next = None;
        let mut pending = None;
        'running: loop {
            if pending.is_none() {
                let available = next.take().into_iter().chain(incoming.try_iter());
                for event in available.take(TURN) {
                    match event {
                        Event::Edit(edit) => form.edit(edit)?,
                        Event::Submit {
                            field,
                            displayed,
                            revision,
                        } => form.submit(field, displayed, revision)?,
                        Event::Press { button, displayed } => form.press(button, displayed)?,
                        Event::Paint(size) => pending = Some(size),
                        Event::Close => break 'running,
                    }
                }
            }
            let mut requested = false;
            if let Some(size) = pending {
                form.resize(size.size())?;
                if form.size() == size.size() {
                    requested = true;
                    view = size;
                    pending = None;
                }
            }
            if frames.send((form.stage()?, view)).is_err() {
                break;
            }
            let Ok((page, displayed)) = results.recv() else {
                break;
            };
            // Retire the engine revision at its original size. Only a
            // copied page may advance the fields on the window thread.
            let stale = form.present(page.painted)?;
            if published
                .send(PaintReply {
                    requested,
                    fields: page.fields,
                    buttons: page.buttons,
                    revision: page.revision,
                    view: displayed,
                })
                .is_err()
            {
                break;
            }
            unsafe {
                PostMessageW(Some(HWND(handle as _)), READY, WPARAM(0), LPARAM(0))
                    .map_err(|e| e.to_string())?;
            }
            if !stale && pending.is_none() {
                let Ok(event) = incoming.recv() else { break };
                next = Some(event);
            }
        }
        drop(frames);
        presenter
            .join()
            .map_err(|_| "form presenter panicked")?
            .map_err(|e| e.to_string())
    })
}

struct Window {
    hwnd: HWND,
    outbox: RefCell<Queue>,
    received: Receiver<PaintReply>,
    fields: OnceCell<Vec<Control>>,
    buttons: OnceCell<Vec<PushButton>>,
    last: Cell<HWND>,
    closing: Cell<bool>,
    redraw: Cell<Redraw>,
}

unsafe fn place(hwnd: HWND, r: RECT) -> Result<()> {
    SetWindowPos(
        hwnd,
        None,
        r.left,
        r.top,
        r.right - r.left,
        r.bottom - r.top,
        SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
    )
}

impl Window {
    fn post(&self, event: Event) -> Result<()> {
        if !self.closing.get() {
            self.outbox
                .borrow_mut()
                .post(event)
                .map_err(|msg| Error::new(E_FAIL, msg))?;
        }
        Ok(())
    }

    unsafe fn request_paint(&self) -> Result<()> {
        match self.redraw.get() {
            Redraw::Idle if !IsIconic(self.hwnd).as_bool() => {
                self.redraw.set(Redraw::Pending);
                self.post(Event::Paint(Viewport::read(self.hwnd)?))?;
            }
            Redraw::Idle => (),
            Redraw::Pending | Redraw::Again => self.redraw.set(Redraw::Again),
        }
        Ok(())
    }

    fn field(&self, hwnd: HWND) -> Option<&Control> {
        self.fields.get()?.iter().find(|c| c.hwnd == hwnd)
    }

    unsafe fn tab(&self, from: Option<HWND>, back: bool) -> Result<()> {
        let next = GetNextDlgTabItem(self.hwnd, from, back)?;
        let _ = SetFocus(Some(next));
        Ok(())
    }

    #[cfg(test)]
    unsafe fn activate(&self, index: usize) {
        if let Some(control) = self.fields.get().and_then(|v| v.get(index)) {
            let _ = SetFocus(Some(control.hwnd));
        }
    }

    unsafe fn install(&self) -> Result<()> {
        let Ok(page) = self.received.try_recv() else {
            return Ok(());
        };
        self.outbox
            .borrow_mut()
            .ready()
            .map_err(|msg| Error::new(E_FAIL, msg))?;
        if self.closing.get() {
            return Ok(());
        }
        let again = page.requested && matches!(self.redraw.replace(Redraw::Idle), Redraw::Again);
        let view = Viewport::read(self.hwnd)?;
        let current = page.view == Some(view);
        if again || (!current && matches!(self.redraw.get(), Redraw::Idle)) {
            self.request_paint()?;
        }
        if !current {
            return Ok(());
        }
        let first = self.fields.get().is_none();
        if first {
            // Tab and the native accessibility tree follow child creation order.
            let mut fields = Vec::new();
            let mut buttons = Vec::new();
            #[cfg(feature = "gpu-fields")]
            let device = exact_windows_editor::tsf::FieldDevice::default();
            let mut actions = page.buttons.iter().peekable();
            for index in 0..page.fields.len() + page.buttons.len() {
                if let Some(button) = actions.next_if(|b| b.index == index) {
                    buttons.push(PushButton::new(self.hwnd, button)?);
                } else {
                    fields.push(Control::new(
                        self.hwnd,
                        &page.fields[fields.len()],
                        page.revision,
                        #[cfg(feature = "gpu-fields")]
                        &device,
                    )?);
                }
            }
            self.fields.set(fields).map_err(|_| E_UNEXPECTED)?;
            self.buttons.set(buttons).map_err(|_| E_UNEXPECTED)?;
        }
        for (field, face) in self.fields.get().unwrap().iter().zip(page.fields) {
            let r = view.physical(face.area);
            field.set_width(face.area.w)?;
            field.set_limit(face.max_length);
            field.revision.set(page.revision);
            if field.area.replace(r) != r {
                SetWindowLongPtrW(field.hwnd, GWLP_USERDATA, self as *const Self as isize);
                place(field.hwnd, r)?;
            }
        }
        for (button, face) in self.buttons.get().unwrap().iter().zip(page.buttons) {
            button.install(view, face.area, page.revision)?;
        }
        if first && GetFocus() == self.hwnd {
            self.tab(None, false)?;
        }
        Ok(())
    }

    unsafe fn handle(&self, hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Result<LRESULT> {
        if let Some(control) = self.field(hwnd) {
            let result = control.handle(self, msg, w, l)?;
            // A burst can leave READY behind hundreds of character messages.
            // Take an available reply after applying this input at its original revision.
            if matches!(msg, WM_CHAR | WM_UNICHAR) && result.0 == 0 {
                self.install()?;
            }
            return Ok(result);
        }
        match msg {
            READY => self.install()?,
            DONE => PostQuitMessage(0),
            WM_QUERYENDSESSION => return Ok(LRESULT(1)),
            WM_CLOSE | WM_ENDSESSION if msg == WM_CLOSE || w.0 != 0 => {
                self.post(Event::Close)?;
                self.closing.set(true);
                // Leave the menu loop so the main pump can finish shutdown.
                let _ = EndMenu();
            }
            WM_COMMAND => self.command(w, l)?,
            WM_SETFOCUS if !self.last.get().is_invalid() => {
                let _ = SetFocus(Some(self.last.get()));
            }
            WM_SETFOCUS if self.fields.get().is_some() => self.tab(None, false)?,
            WM_GETMINMAXINFO => {
                let view = Viewport::read(hwnd)?;
                let mut r = view.physical(Rect {
                    x: 0,
                    y: 0,
                    w: 420,
                    h: 446,
                });
                AdjustWindowRectExForDpi(
                    &mut r,
                    WS_OVERLAPPEDWINDOW,
                    false,
                    WINDOW_EX_STYLE::default(),
                    view.dpi,
                )?;
                (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT {
                    x: r.right - r.left,
                    y: r.bottom - r.top,
                };
            }
            WM_MOVE | WM_FONTCHANGE | WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
                if matches!(msg, WM_FONTCHANGE | WM_SETTINGCHANGE) {
                    for button in self.buttons.get().into_iter().flatten() {
                        button.set_font(GetDpiForWindow(hwnd))?;
                    }
                }
                for field in self.fields.get().into_iter().flatten() {
                    field.invalidate(msg)?;
                }
            }
            WM_DPICHANGED => {
                for field in self.fields.get().into_iter().flatten() {
                    field.invalidate(msg)?;
                }
                let r = *(l.0 as *const RECT);
                SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
                self.request_paint()?;
            }
            WM_SIZE if w.0 != SIZE_MINIMIZED as usize => self.request_paint()?,
            WM_PAINT => {
                ValidateRect(Some(hwnd), None).ok()?;
                self.request_paint()?;
            }
            _ => return Ok(DefWindowProcW(hwnd, msg, w, l)),
        }
        Ok(LRESULT(0))
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            for field in self.fields.get().into_iter().flatten() {
                SetWindowLongPtrW(field.hwnd, GWLP_USERDATA, 0);
            }
        }
    }
}

unsafe extern "system" fn dispatch(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Window;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, w, l);
    }
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        (*ptr).handle(hwnd, msg, w, l)
    })) {
        Ok(Ok(result)) => result,
        failure => {
            if let Ok(Err(error)) = failure {
                eprintln!(
                    "Failed to process window message {msg:#x} ({:?})",
                    error.code()
                );
            }
            PostQuitMessage(1);
            LRESULT(0)
        }
    }
}

pub(super) unsafe extern "system" fn root(
    hwnd: *mut c_void,
    msg: u32,
    w: usize,
    l: isize,
) -> isize {
    dispatch(HWND(hwnd), msg, WPARAM(w), LPARAM(l)).0
}

unsafe fn mount(window: &Window) -> Result<()> {
    let instance = GetModuleHandleW(None)?;
    let class = WNDCLASSW {
        style: CS_DBLCLKS,
        hInstance: instance.into(),
        hCursor: LoadCursorW(None, IDC_IBEAM)?,
        lpfnWndProc: Some(dispatch),
        lpszClassName: w!("ExactField"),
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 {
        return Err(Error::from_thread());
    }
    SetWindowTextW(window.hwnd, w!("Exact   ·   Form preview"))?;
    SetWindowLongPtrW(window.hwnd, GWLP_USERDATA, window as *const _ as isize);
    Ok(())
}

unsafe fn pump(window: &Window) -> Result<()> {
    use std::time::{Duration, Instant};

    mount(window)?;
    let _ = ShowWindow(window.hwnd, SW_SHOWNORMAL);
    let mut following = None;
    loop {
        let mut msg = MSG::default();
        if let Some(saved) = following.take() {
            msg = saved;
        } else if GetMessageW(&mut msg, None, 0, 0).0 == -1 {
            return Err(Error::from_thread());
        }
        if msg.message == WM_QUIT {
            return if msg.wParam.0 == 0 {
                Ok(())
            } else {
                Err(E_FAIL.into())
            };
        }
        if let Some(field) = window.field(msg.hwnd) {
            if field.key(window, &msg)? {
                continue;
            }
            if msg.message == WM_CHAR && GetFocus() == msg.hwnd {
                let start = Instant::now();
                following = field.characters(window, msg, || {
                    let mut next = MSG::default();
                    (start.elapsed() < Duration::from_millis(4)
                        && PeekMessageW(&mut next, None, 0, 0, PM_REMOVE).as_bool())
                    .then_some(next)
                })?;
                continue;
            }
        } else if window.button_key(&msg)? {
            continue;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

pub(super) unsafe fn run(hwnd: HWND, plan: FormPlan) -> std::result::Result<(), String> {
    let view = Viewport::read(hwnd).map_err(|e| e.to_string())?;
    let handle = hwnd.0 as usize;
    let (queue, rx) = Queue::channel();
    let (publish, received) = sync_channel(1);
    let window = Box::new(Window {
        hwnd,
        outbox: RefCell::new(queue),
        received,
        fields: OnceCell::new(),
        buttons: OnceCell::new(),
        last: Cell::default(),
        closing: Cell::new(false),
        redraw: Cell::new(Redraw::Idle),
    });
    let worker = thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || {
            let r = std::panic::catch_unwind(move || engine(plan, handle, view, rx, publish));
            let _ = PostMessageW(Some(HWND(handle as _)), DONE, WPARAM(0), LPARAM(0));
            r.map_err(|_| "form engine panicked".to_owned())?
        })
        .map_err(|e| e.to_string())?;
    let status = pump(&window);
    drop(window);
    worker.join().map_err(|_| "form worker panicked")??;
    status.map_err(|e| e.to_string())
}
