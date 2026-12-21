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
use exact_windows_editor::{tsf::Contrast, Edit};
use exact_windows_form::{Button, Face, FormPlan, Page};
use field::Control;
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    rc::Rc,
    sync::mpsc::{sync_channel, Receiver, SyncSender},
    thread,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::SetScrollInfo, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use windows::{Foundation::TypedEventHandler, UI::ViewManagement::UISettings};
use windows_core::{w, Error, Result};

const READY: u32 = WM_APP + 1;
const TEXT_SIZE: u32 = WM_APP + 3;
const REVEAL_RANGE: u32 = WM_APP + 4;

struct TextSettings {
    source: UISettings,
    token: Option<i64>,
}

impl TextSettings {
    fn watch(hwnd: HWND) -> Result<Self> {
        use windows::Win32::System::WinRT::IActivationFactory;
        use windows_core::{factory, Interface};

        // UISettings::new caches the activation factory beyond OLE shutdown.
        let activation = factory::<UISettings, IActivationFactory>()?;
        let source: UISettings = unsafe { activation.ActivateInstance()?.cast()? };
        // Windows can notify on another thread. Read the latest value
        // on the owner thread even if several changes arrive together.
        let handle = hwnd.0 as usize;
        let token = source
            .TextScaleFactorChanged(&TypedEventHandler::new(move |_, _| unsafe {
                PostMessageW(Some(HWND(handle as _)), TEXT_SIZE, WPARAM(0), LPARAM(0))
            }))
            .ok();
        Ok(Self { source, token })
    }
}

impl Drop for TextSettings {
    fn drop(&mut self) {
        if let Some(token) = self.token {
            let _ = self.source.RemoveTextScaleFactorChanged(token);
        }
    }
}

unsafe fn contrast() -> Result<Option<Contrast>> {
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    let mut state = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    SystemParametersInfoW(
        SPI_GETHIGHCONTRAST,
        state.cbSize,
        Some((&raw mut state).cast()),
        Default::default(),
    )?;
    Ok(state
        .dwFlags
        .contains(HCF_HIGHCONTRASTON)
        .then(|| Contrast {
            paper: COLORREF(GetSysColor(COLOR_WINDOW)),
            text: COLORREF(GetSysColor(COLOR_WINDOWTEXT)),
        }))
}

const TEXT_SCALE: windows_core::PCWSTR = w!("Exact.Form.TextScale");

unsafe fn scroll_info(hwnd: HWND) -> SCROLLINFO {
    let mut info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_ALL,
        ..Default::default()
    };
    let _ = GetScrollInfo(hwnd, SB_VERT, &mut info);
    info
}

unsafe fn wheel_lines(remainder: &Cell<i32>, w: WPARAM, page: i32) -> Result<i32> {
    let units = remainder.get() - (w.0 >> 16) as i16 as i32;
    remainder.set(units % WHEEL_DELTA as i32);
    let steps = units / WHEEL_DELTA as i32;
    if steps == 0 {
        return Ok(0);
    }
    let mut lines = 0u32;
    SystemParametersInfoW(
        SPI_GETWHEELSCROLLLINES,
        0,
        Some((&raw mut lines).cast()),
        Default::default(),
    )?;
    Ok(steps.saturating_mul(lines.min(page as u32) as i32))
}

impl Viewport {
    unsafe fn read(hwnd: HWND) -> Result<Self> {
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r)?;
        Ok(Self {
            pixels: (r.right, r.bottom),
            dpi: GetDpiForWindow(hwnd).max(1),
            contrast: contrast()?,
            // The presenter reads the same size preference without touching the window thread's fields.
            text_scale: f32::from_bits(GetPropW(hwnd, TEXT_SCALE).0 as u32).max(1.),
            offset: scroll_info(hwnd).nPos,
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
    content_height: i32,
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
                    // A turn can retire a target while its old frame still accepts input.
                    match event {
                        Event::Edit(edit) if form.accepts_field(edit.field, edit.displayed) => {
                            form.edit(edit)?
                        }
                        Event::Submit {
                            field,
                            displayed,
                            revision,
                        } if form.accepts_field(field, displayed) => {
                            form.submit(field, displayed, revision)?
                        }
                        Event::Press { button, displayed }
                            if form.accepts_button(button, displayed) =>
                        {
                            form.press(button, displayed)?
                        }
                        Event::Edit(_) | Event::Press { .. } | Event::Submit { .. } => (),
                        Event::Back => form.back()?,
                        Event::Paint(size) => pending = Some(size),
                        Event::Close => break 'running,
                    }
                }
            }
            let mut requested = false;
            if let Some(size) = pending {
                if form.resize_scaled(size.size(), size.text_scale)? {
                    form.scroll_root(size.offset as u32)?;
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
                    content_height: page.content_height,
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

#[derive(Default)]
struct Children {
    fields: Vec<Rc<Control>>,
    buttons: Vec<Rc<PushButton>>,
    order: Vec<HWND>,
}

#[derive(Clone, Copy, PartialEq)]
enum Shutdown {
    Open,
    Requested,
    Sent,
}

struct Window {
    hwnd: HWND,
    settings: Option<TextSettings>,
    shown: Cell<Option<Viewport>>,
    wheel: Cell<i32>,
    routed: bool,
    outbox: RefCell<Queue>,
    received: Receiver<PaintReply>,
    children: RefCell<Rc<Children>>,
    measure: exact_windows::LabelMeasurer,
    installing: Cell<bool>,
    #[cfg(feature = "gpu-fields")]
    device: exact_windows_editor::tsf::FieldDevice,
    #[cfg(feature = "gpu-fields")]
    session_events: bool,
    last: Cell<HWND>,
    shutdown: Cell<Shutdown>,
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
    fn closing(&self) -> bool {
        self.shutdown.get() != Shutdown::Open
    }

    // A text service or the menu loop can deliver WM_CLOSE inside a key.
    // Return to the pump before finishing that field and closing the queue.
    unsafe fn finish_close(&self) -> Result<()> {
        if self.shutdown.get() == Shutdown::Requested {
            if let Some(field) = self.field(GetFocus()) {
                field.finish_input(self)?;
            }
            self.post(Event::Close)?;
            self.shutdown.set(Shutdown::Sent);
        }
        Ok(())
    }

    fn post(&self, event: Event) -> Result<()> {
        if self.shutdown.get() != Shutdown::Sent {
            self.outbox
                .borrow_mut()
                .post(event)
                .map_err(|msg| Error::new(E_FAIL, msg))?;
        }
        Ok(())
    }

    unsafe fn back_key(&self, msg: &MSG) -> Result<bool> {
        if !self.routed {
            return Ok(false);
        }
        match (msg.message, VIRTUAL_KEY(msg.wParam.0 as u16)) {
            (WM_SYSKEYDOWN, VK_LEFT) if msg.lParam.0 & (1 << 29) != 0 => (),
            (WM_KEYDOWN, VK_BROWSER_BACK) => (),
            _ => return Ok(false),
        }
        if msg.hwnd == GetFocus() && msg.lParam.0 & (1 << 30) == 0 {
            if let Some(field) = self.field(msg.hwnd) {
                if !field.prepare_back(self)? {
                    return Ok(true);
                }
            } else if msg.hwnd != self.hwnd && self.button(msg.hwnd).is_none() {
                return Ok(false);
            }
            self.post(Event::Back)?;
        }
        Ok(true)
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

    // Window calls may synchronously dispatch another message.
    fn children(&self) -> Rc<Children> {
        self.children.borrow().clone()
    }

    fn field(&self, hwnd: HWND) -> Option<Rc<Control>> {
        self.children
            .borrow()
            .fields
            .iter()
            .find(|c| c.hwnd == hwnd)
            .cloned()
    }

    unsafe fn move_to(&self, offset: i32) -> Result<()> {
        let mut bar = scroll_info(self.hwnd);
        let old = bar.nPos;
        if bar.nPage != 0 && old != offset {
            bar.fMask = SIF_POS;
            bar.nPos = offset;
            if SetScrollInfo(self.hwnd, SB_VERT, &bar, true) != old {
                self.request_paint()?;
            }
        }
        Ok(())
    }

    unsafe fn scroll(&self, command: SCROLLBAR_COMMAND) -> Result<()> {
        let bar = scroll_info(self.hwnd);
        let position = match command {
            SB_TOP => 0,
            SB_BOTTOM => bar.nMax,
            SB_LINEUP => bar.nPos.saturating_sub(22),
            SB_LINEDOWN => bar.nPos.saturating_add(22),
            SB_PAGEUP => bar.nPos.saturating_sub(bar.nPage as i32),
            SB_PAGEDOWN => bar.nPos.saturating_add(bar.nPage as i32),
            SB_THUMBTRACK | SB_THUMBPOSITION => bar.nTrackPos,
            _ => return Ok(()),
        };
        self.move_to(position)
    }

    unsafe fn page_key(&self, msg: &MSG) -> Result<bool> {
        if msg.message != WM_KEYDOWN
            || msg.hwnd != GetFocus()
            || GetKeyState(VK_CONTROL.0.into()) < 0
        {
            return Ok(false);
        }
        match VIRTUAL_KEY(msg.wParam.0 as u16) {
            VK_PRIOR => self.scroll(SB_PAGEUP)?,
            VK_NEXT => self.scroll(SB_PAGEDOWN)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    unsafe fn reveal(&self) -> Result<()> {
        let focus = GetFocus();
        if let Some(field) = self.field(focus) {
            self.reveal_area(field.area.get(), None)?;
        } else if let Some(button) = self.children().buttons.iter().find(|b| b.hwnd == focus) {
            self.reveal_area(button.area.get(), None)?;
        }
        Ok(())
    }

    unsafe fn reveal_area(&self, r: RECT, align_top: Option<bool>) -> Result<()> {
        let Some(view) = self.shown.get() else {
            return Ok(());
        };
        // The child rectangles belong to the installed frame. The thumb
        // may already point at a page that will hide this control.
        let bottom = r.bottom - view.pixels.1;
        let delta = if align_top.unwrap_or(r.top < 0) {
            (r.top as f32 / view.scale()).floor()
        } else if align_top.is_some() || bottom > 0 {
            (bottom as f32 / view.scale()).ceil()
        } else if matches!(self.redraw.get(), Redraw::Idle) {
            return Ok(());
        } else {
            0.
        };
        self.move_to(view.offset.saturating_add(delta as i32))
    }

    unsafe fn tab(&self, from: Option<HWND>, back: bool) -> Result<()> {
        let next = GetNextDlgTabItem(self.hwnd, from, back)?;
        let _ = SetFocus(Some(next));
        Ok(())
    }

    #[cfg(test)]
    unsafe fn activate(&self, index: usize) {
        if let Some(control) = self.children().fields.get(index) {
            let _ = SetFocus(Some(control.hwnd));
        }
    }

    unsafe fn install(&self) -> Result<()> {
        if self.installing.replace(true) {
            return Ok(());
        }
        while let Ok(page) = self.received.try_recv() {
            self.apply(page)?;
        }
        self.installing.set(false);
        Ok(())
    }

    unsafe fn apply(&self, page: PaintReply) -> Result<()> {
        self.outbox
            .borrow_mut()
            .ready()
            .map_err(|msg| Error::new(E_FAIL, msg))?;
        if self.closing() {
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
        let mut bar = scroll_info(self.hwnd);
        let height = view.size().1;
        let max = page.content_height - 1;
        if (page.content_height > height as i32 || bar.nPage != 0)
            && (bar.nMax != max || bar.nPage != height)
        {
            bar.fMask = SIF_RANGE | SIF_PAGE;
            bar.nMax = max;
            bar.nPage = height;
            SetScrollInfo(self.hwnd, SB_VERT, &bar, true);
            // Showing the bar changes the client width. Shrinking the content
            // can also clamp the scroll position without a size message.
            if Viewport::read(self.hwnd)? != view {
                return self.request_paint();
            }
        }
        let old = self.children();
        let changed = old
            .fields
            .iter()
            .map(|f| f.id)
            .ne(page.fields.iter().map(|f| f.field))
            || old
                .buttons
                .iter()
                .map(|b| b.id)
                .ne(page.buttons.iter().map(|b| b.id));
        let mut focus = None;
        if changed {
            let next = self.reconcile(&old, &page)?;
            let active = GetFocus();
            let retired: Vec<_> = old
                .order
                .iter()
                .copied()
                .filter(|h| !next.order.contains(h))
                .collect();
            if retired.contains(&active) {
                // Finish the old binding while its window still receives focus messages.
                let _ = SetFocus(None);
                let index = old.order.iter().position(|&hwnd| hwnd == active).unwrap();
                focus = Some(
                    next.order
                        .get(index)
                        .or(next.order.last())
                        .copied()
                        .unwrap_or(self.hwnd),
                );
            }
            if retired.contains(&self.last.get()) {
                self.last.set(HWND::default());
            }
            self.children.replace(Rc::new(next));
            for &hwnd in &retired {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            drop(old);
            for hwnd in retired {
                DestroyWindow(hwnd)?;
            }
        }
        let previous = self.shown.replace(Some(view));
        let children = self.children();
        for (field, face) in children.fields.iter().zip(page.fields) {
            let r = view.physical(face.area);
            field.line.set_contrast(view.contrast);
            field.set_width(face.area.w)?;
            field.set_font(&face, &self.measure)?;
            field.fit_text(view.text_scale, view.dpi, r)?;
            field.set_limit(face.max_length);
            field.revision.set(page.revision);
            let clipped = field.line.set_vertical_clip(r, view.pixels.1);
            if field.area.replace(r) != r {
                SetWindowLongPtrW(field.hwnd, GWLP_USERDATA, self as *const Self as isize);
                place(field.hwnd, r)?;
            } else if clipped {
                // Resizing the page need not move the field.
                field.invalidate(WM_SIZE)?;
            }
        }
        for (button, face) in children.buttons.iter().zip(page.buttons) {
            button.install(view, &face, page.revision)?;
        }
        if changed {
            // Tab and accessibility follow sibling order, including an insertion
            // between two controls that kept their original windows.
            for &hwnd in children.order.iter().rev() {
                SetWindowPos(
                    hwnd,
                    Some(HWND_TOP),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
                )?;
            }
            if let Some(target) = focus {
                let _ = SetFocus(Some(target));
            } else if GetFocus() == self.hwnd && !children.order.is_empty() {
                self.tab(None, false)?;
            }
        }
        if changed
            || previous
                .is_none_or(|old| old.size() != view.size() || old.text_scale != view.text_scale)
        {
            self.reveal()?;
        }
        Ok(())
    }

    unsafe fn reconcile(&self, old: &Children, page: &PaintReply) -> Result<Children> {
        let mut next = Children::default();
        let mut actions = page.buttons.iter().peekable();
        for index in 0..page.fields.len() + page.buttons.len() {
            if let Some(button) = actions.next_if(|b| b.index == index) {
                let child = match old.buttons.iter().find(|b| b.id == button.id) {
                    Some(b) => b.clone(),
                    None => Rc::new(PushButton::new(self.hwnd, button)?),
                };
                next.order.push(child.hwnd);
                next.buttons.push(child);
            } else {
                let face = &page.fields[next.fields.len()];
                let child = match old.fields.iter().find(|f| f.id == face.field) {
                    Some(f) => f.clone(),
                    None => Rc::new(Control::new(
                        self.hwnd,
                        face,
                        page.revision,
                        &self.measure,
                        #[cfg(feature = "gpu-fields")]
                        &self.device,
                    )?),
                };
                next.order.push(child.hwnd);
                next.fields.push(child);
            }
        }
        Ok(next)
    }

    unsafe fn refresh_text_size(&self) -> Result<()> {
        if let Some(settings) = &self.settings {
            if let Ok(scale) = settings.source.TextScaleFactor() {
                self.change_text_size(scale as f32)?;
            }
        }
        Ok(())
    }

    unsafe fn change_text_size(&self, scale: f32) -> Result<()> {
        if (1.0..=2.25).contains(&scale) && Viewport::read(self.hwnd)?.text_scale != scale {
            SetPropW(
                self.hwnd,
                TEXT_SCALE,
                Some(HANDLE(scale.to_bits() as usize as _)),
            )?;
            let dpi = GetDpiForWindow(self.hwnd);
            for field in &self.children().fields {
                field.fit_text(scale, dpi, field.area.get())?;
            }
            self.request_paint()?;
        }
        Ok(())
    }

    unsafe fn change_colors(&self, colors: Option<Contrast>) -> Result<()> {
        for field in &self.children().fields {
            field.line.set_contrast(colors);
            InvalidateRect(Some(field.hwnd), None, false).ok()?;
        }
        self.request_paint()
    }

    unsafe fn handle(&self, hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Result<LRESULT> {
        if let Some(control) = self.field(hwnd) {
            let result = control.handle(self, msg, w, l)?;
            drop(control);
            // A burst can leave READY behind hundreds of character messages.
            // Take an available reply after applying this input at its original revision.
            if matches!(msg, WM_CHAR | WM_UNICHAR) && result.0 == 0 {
                self.install()?;
            }
            return Ok(result);
        }
        match msg {
            READY => self.install()?,
            TEXT_SIZE => self.refresh_text_size()?,
            WM_QUERYENDSESSION => return Ok(LRESULT(1)),
            WM_CLOSE | WM_ENDSESSION if msg == WM_CLOSE || w.0 != 0 => {
                if !self.closing() {
                    self.shutdown.set(Shutdown::Requested);
                    let _ = EndMenu();
                }
            }
            WM_COMMAND => self.command(w, l)?,
            WM_VSCROLL if l.0 == 0 => self.scroll(SCROLLBAR_COMMAND(w.0 as u16 as i32))?,
            WM_MOUSEWHEEL => {
                let bar = scroll_info(hwnd);
                let page = bar.nPage as i32;
                let lines = wheel_lines(&self.wheel, w, (page + 21) / 22)?;
                self.move_to(
                    bar.nPos
                        .saturating_add(lines.saturating_mul(22).clamp(-page, page)),
                )?;
            }
            WM_SETFOCUS if !self.last.get().is_invalid() => {
                let _ = SetFocus(Some(self.last.get()));
            }
            WM_SETFOCUS if !self.children().order.is_empty() => self.tab(None, false)?,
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
            #[cfg(feature = "gpu-fields")]
            WM_DISPLAYCHANGE | WM_WTSSESSION_CHANGE => {
                if msg == WM_DISPLAYCHANGE {
                    self.device.display_changed();
                } else {
                    match w.0 as u32 {
                        WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => {
                            self.device.session_changed(true)
                        }
                        WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => {
                            self.device.session_changed(false)
                        }
                        _ => return Ok(LRESULT(0)),
                    }
                }
                for field in &self.children().fields {
                    field.invalidate(msg)?;
                }
            }
            WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
                if msg == WM_SYSCOLORCHANGE {
                    for button in &self.children().buttons {
                        SendMessageW(button.hwnd, msg, Some(w), Some(l));
                    }
                }
                self.change_colors(contrast()?)?;
            }
            WM_MOVE | WM_FONTCHANGE | WM_SETTINGCHANGE => {
                if matches!(msg, WM_FONTCHANGE | WM_SETTINGCHANGE) {
                    for button in &self.children().buttons {
                        button.invalidate_font();
                    }
                }
                for field in &self.children().fields {
                    field.invalidate(msg)?;
                }
                if msg == WM_FONTCHANGE {
                    self.request_paint()?;
                }
                if msg == WM_SETTINGCHANGE {
                    self.refresh_text_size()?;
                    self.change_colors(contrast()?)?;
                }
            }
            WM_DPICHANGED => {
                for field in &self.children().fields {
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

#[cfg(feature = "gpu-fields")]
unsafe fn watch_session(hwnd: HWND) -> bool {
    use windows::Win32::System::RemoteDesktop::{
        WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
    };
    if let Err(error) = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) {
        eprintln!("Session notifications unavailable ({:?})", error.code());
        return false;
    }
    true
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            #[cfg(feature = "gpu-fields")]
            if self.session_events {
                let _ = windows::Win32::System::RemoteDesktop::WTSUnRegisterSessionNotification(
                    self.hwnd,
                );
            }
            let _ = RemovePropW(self.hwnd, TEXT_SCALE);
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            for field in &self.children().fields {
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
    window.refresh_text_size()
}

unsafe fn pump<T>(window: &Window, worker: &thread::JoinHandle<T>) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use std::time::{Duration, Instant};

    let handle = HANDLE(worker.as_raw_handle());
    let mut following = None;
    loop {
        window.finish_close()?;
        let mut msg = MSG::default();
        if let Some(saved) = following.take() {
            msg = saved;
        } else {
            // A full message queue can refuse the engine's last PostMessage.
            // Keep processing READY while the worker drains the edit backlog.
            let ready = MsgWaitForMultipleObjectsEx(
                Some(&[handle]),
                u32::MAX,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
            if ready == WAIT_OBJECT_0 {
                return Ok(());
            }
            if ready == WAIT_FAILED {
                return Err(Error::from_thread());
            }
            if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                continue;
            }
        }
        if msg.message == WM_QUIT {
            return if msg.wParam.0 == 0 {
                Ok(())
            } else {
                Err(E_FAIL.into())
            };
        }
        // PeekMessage can dispatch a sent close before returning a posted key.
        if window.closing() && (msg.hwnd == window.hwnd || IsChild(window.hwnd, msg.hwnd).as_bool())
        {
            if msg.message == READY && msg.hwnd == window.hwnd {
                window.install()?;
            } else if msg.message == WM_PAINT {
                ValidateRect(Some(msg.hwnd), None).ok()?;
            }
            continue;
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
        if window.page_key(&msg)? || window.back_key(&msg)? {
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
    let measure = plan.measurer()?;
    let window = Box::new(Window {
        hwnd,
        measure,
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
    });
    mount(&window).map_err(|e| e.to_string())?;
    let worker = thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || engine(plan, handle, view, rx, publish))
        .map_err(|e| e.to_string())?;
    let _ = ShowWindow(window.hwnd, SW_SHOWNORMAL);
    let status = pump(&window, &worker);
    drop(window);
    worker.join().map_err(|_| "form worker panicked")??;
    status.map_err(|e| e.to_string())
}
