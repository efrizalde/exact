mod access;
mod menu;
use super::*;
use exact_windows_editor::{
    tsf::{Binding, EditTarget, Font, Line, Motion, Store},
    Document, Refused,
};
use exact_windows_form::FaceFont;
use exact_windows_password::{Element, Focus, Password};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use windows::Win32::{System::Diagnostics::Debug::MessageBeep, UI::TextServices::TS_E_NOLAYOUT};
use windows_core::{ComObject, PCWSTR};

const HORIZONTAL_PADDING: i32 = 10;

struct Private {
    password: RefCell<Password>,
    access: Element,
}

enum Active {
    Plain(Binding),
    Secure(Focus),
}

enum Input {
    Move(Motion, bool, u16),
    Unit(u16, u16),
    Key(EditKey, u16),
}

#[derive(Clone, Copy)]
enum EditKey {
    Break,
    Delete { forward: bool },
    DeleteWord { forward: bool },
    History { redo: bool },
}

impl EditKey {
    // An unavailable history step needs no edit notification or repaint.
    fn apply(self, store: &Store, count: u16) -> Result<bool> {
        match self {
            Self::Break => store.insert_breaks(count)?,
            Self::Delete { forward } => store.delete_repeated(forward, count)?,
            Self::DeleteWord { forward } => store.delete_words(forward, count)?,
            Self::History { redo } => return if redo { store.redo() } else { store.undo() },
        }
        Ok(true)
    }
}

struct Pending {
    target: EditTarget,
    inputs: VecDeque<Input>,
}

enum Draw<'a> {
    Full,
    Text,
    Replay(&'a Pending),
    Navigate(Motion),
    Scroll(i32),
}

impl Pending {
    fn key(&self, store: &Store) -> Option<(Motion, bool)> {
        let Input::Move(motion, ..) = self.inputs.front()? else {
            return None;
        };
        (store.edit_target().as_ref() == Some(&self.target))
            .then(|| (*motion, self.moves_before_edit(store)))
    }

    fn moves_before_edit(&self, store: &Store) -> bool {
        use Motion::{Down, Left, LineEnd, LineStart, Right, Up};

        if !store.preparing() {
            return false;
        }
        for input in &self.inputs {
            match input {
                Input::Move(Left | Right | Up | Down | LineStart | LineEnd, ..) => (),
                Input::Move(..) => return false,
                Input::Unit(..) | Input::Key(..) => return true,
            }
        }
        false
    }
}

pub(super) struct Control {
    pub id: exact_windows_editor::Field,
    pub hwnd: HWND,
    pub area: Cell<RECT>,
    pub revision: Cell<u64>,
    active: RefCell<Option<Rc<Active>>>,
    private: Option<Private>,
    access: Option<access::Access>,
    store: RefCell<ComObject<Store>>,
    font: Cell<Option<FaceFont>>,
    resolved: RefCell<Option<Font>>,
    multiline: bool,
    submit: bool,
    spellcheck: bool,
    pending: Cell<Option<Pending>>,
    wheel: Cell<i32>,
    drag_point: Cell<Option<LPARAM>>,
    drag_timer: Cell<usize>,
    word_drag: Cell<Option<([usize; 2], EditTarget)>>,
    pub(super) line: Line,
}

impl Control {
    pub unsafe fn new(
        parent: HWND,
        face: &Face,
        revision: u64,
        measure: &exact_windows::LabelMeasurer,
        #[cfg(feature = "gpu-fields")] device: &exact_windows_editor::tsf::FieldDevice,
    ) -> Result<Self> {
        let title: Vec<_> = face.label.encode_utf16().chain([0]).collect();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("ExactField"),
            PCWSTR(title.as_ptr()),
            WS_CHILD | WS_TABSTOP,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )?;
        let private = if face.secure {
            let password =
                Password::new(face.field, revision, "", i32::MAX as usize).map_err(|_| E_FAIL)?;
            Some(Private {
                password: RefCell::new(password),
                access: Element::new(hwnd, face.label.clone()),
            })
        } else {
            None
        };
        let document = Document::new(face.field, revision, &face.initial).map_err(|_| E_FAIL)?;
        #[cfg(feature = "markdown")]
        let document = if face.markdown {
            document.with_markdown()
        } else {
            document
        };
        let scope = face.keyboard.map(|mode| {
            use exact_windows_form::Keyboard;
            use windows::Win32::UI::TextServices::*;
            match mode {
                Keyboard::Text => IS_TEXT,
                Keyboard::Digits => IS_DIGITS,
                Keyboard::Decimal => IS_NUMBER,
                Keyboard::Email => IS_EMAIL_SMTPEMAILADDRESS,
                Keyboard::Tel => IS_TELEPHONE_FULLTELEPHONENUMBER,
                Keyboard::Url => IS_URL,
                Keyboard::Search => IS_SEARCH,
            }
        });
        let store = if face.read_only {
            Store::read_only(hwnd, document, face.multiline)
        } else {
            Store::open(hwnd, document, face.multiline, scope)
        };
        let resolved = Self::resolved(face.font, measure);
        store.set_font(resolved.clone())?;
        let access = (!face.secure).then(|| access::Access::new(hwnd, face, store.clone()));
        // Decorations use the software target that owns their brushes.
        let line = if face.secure {
            Line::new()?
        } else if face.markdown {
            Line::interactive(hwnd)?
        } else {
            #[cfg(feature = "gpu-fields")]
            let line = device.line(hwnd)?;
            #[cfg(not(feature = "gpu-fields"))]
            let line = Line::interactive(hwnd)?;
            line
        };
        Ok(Self {
            id: face.field,
            hwnd,
            private,
            access,
            revision: Cell::new(revision),
            area: Cell::default(),
            active: RefCell::default(),
            store: RefCell::new(store),
            font: Cell::new(face.font),
            resolved: RefCell::new(resolved),
            multiline: face.multiline,
            submit: face.submit,
            spellcheck: face.spellcheck,
            pending: Cell::default(),
            wheel: Cell::default(),
            drag_point: Cell::default(),
            drag_timer: Cell::default(),
            word_drag: Cell::default(),
            line: match &face.placeholder {
                Some((text, color)) if !face.secure => line.with_placeholder(text, *color)?,
                _ => line,
            },
        })
    }

    pub(super) fn set_width(&self, dips: i32) -> Result<()> {
        if self.multiline {
            self.store()
                .set_wrap_width((dips - 2 * HORIZONTAL_PADDING).max(1))?;
        }
        Ok(())
    }

    /// Resolve an authored face through the plan's shipped fonts.
    /// A missing family arrives as its Windows fallback face.
    fn resolved(font: Option<FaceFont>, measure: &exact_windows::LabelMeasurer) -> Option<Font> {
        font.map(|font| {
            let (family, collection, keepalive) = measure.resolved_family(font.family);
            Font::new(
                &family,
                collection,
                keepalive,
                font.size,
                font.weight,
                font.italic,
                font.line_height,
                font.spacing,
            )
        })
    }

    pub(super) fn set_font(
        &self,
        face: &Face,
        measure: &exact_windows::LabelMeasurer,
    ) -> Result<()> {
        if self.font.get() != face.font {
            let resolved = Self::resolved(face.font, measure);
            self.store().set_font(resolved.clone())?;
            self.font.set(face.font);
            *self.resolved.borrow_mut() = resolved;
        }
        Ok(())
    }

    pub(super) fn fit_text(&self, scale: f32, dpi: u32, area: RECT) -> Result<()> {
        // A fixed box must still show a full row between its focus borders.
        let room = (area.bottom - area.top - 4) as f32;
        let pitch = self.font.get().map_or(22., |font| font.pitch());
        let limit = room / (pitch * dpi as f32 / 96.);
        self.store().set_text_scale(scale.min(limit.max(1.)))
    }

    pub(super) fn set_limit(&self, limit: Option<u32>) {
        let units = limit.map_or(i32::MAX as usize, |n| n as usize);
        match &self.private {
            Some(private) => private.password.borrow_mut().set_limit(units),
            None => self.store().set_limit(units),
        }
    }

    pub(super) fn store(&self) -> ComObject<Store> {
        self.store.borrow().clone()
    }

    fn still_active(&self, binding: &Rc<Active>) -> bool {
        self.active
            .borrow()
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, binding))
    }

    fn post(&self, window: &Window, mut edit: Edit) -> Result<()> {
        edit.displayed = self.revision.get();
        window.post(Event::Edit(edit))?;
        if self.active.borrow().is_some() {
            unsafe { window.reveal_area(self.area.get(), None)? };
        }
        Ok(())
    }

    fn flush(&self, window: &Window) -> Result<()> {
        let store = self.store();
        let edits = store.take_edits();
        let changed = !edits.is_empty();
        for edit in edits {
            self.post(window, edit)?;
        }
        if let Some(access) = &self.access {
            access.composition(&store);
            if changed {
                access.changed();
            }
        }
        Ok(())
    }

    fn change(
        &self,
        window: &Window,
        private: &Private,
        apply: impl FnOnce(&mut Password) -> std::result::Result<Option<Edit>, Refused>,
    ) -> Result<()> {
        let edit = match apply(&mut private.password.borrow_mut()) {
            Err(Refused::TooLong) => return Ok(()),
            other => other.map_err(|_| E_INVALIDARG)?,
        };
        if let Some(edit) = edit {
            self.post(window, edit)?;
        }
        let display = private.password.borrow().display(self.hwnd)?;
        display.set_text_scale(self.store().text_scale())?;
        display.set_font(self.resolved.borrow().clone())?;
        self.store.replace(display);
        Ok(())
    }

    unsafe fn take_pending(&self, store: &Store) -> Option<Pending> {
        let pending = self.pending.take()?;
        if store.edit_target().as_ref() == Some(&pending.target) {
            return Some(pending);
        }
        let _ = MessageBeep(MB_ICONWARNING);
        None
    }

    // Only a visual movement needs the missing geometry. Apply edits
    // directly to the live store until such a movement arrives.
    unsafe fn buffer(&self, window: &Window, mut input: Input) -> Result<bool> {
        if self.private.is_some() {
            return Ok(false);
        }
        let store = self.store();
        let mut request_rows = false;
        let mut pending = match self.take_pending(&store) {
            Some(pending) => pending,
            None => {
                let Input::Move(motion, extend, ref mut count) = input else {
                    return Ok(false);
                };
                request_rows = !store.preparing();
                if store.is_composing() || (request_rows && !self.multiline) {
                    return Ok(false);
                }
                if Self::try_move(&store, motion, extend, count)? {
                    if request_rows || store.caret_in_last_view() {
                        self.paint()?;
                    } else {
                        // Let the next paint redirect the worker without
                        // submitting intermediate positions in a key burst.
                        InvalidateRect(Some(self.hwnd), None, false).ok()?;
                    }
                    return Ok(true);
                }
                let Some(target) = store.edit_target() else {
                    return Ok(true);
                };
                Pending {
                    target,
                    inputs: VecDeque::new(),
                }
            }
        };
        pending.inputs.push_back(input);
        let full = pending.inputs.len() >= 64;
        self.pending.set(Some(pending));
        if full {
            self.resume(window, true)?;
        } else if request_rows {
            // A movement past the painted margin can be the first
            // request for an otherwise invisible paragraph.
            self.paint()?;
            if !store.preparing() {
                self.resume(window, false)?;
            }
        }
        Ok(true)
    }

    unsafe fn resume(&self, window: &Window, force: bool) -> Result<()> {
        let store = self.store();
        let Some(mut pending) = self.take_pending(&store) else {
            return Ok(());
        };
        let Some(active) = self.active.borrow().clone() else {
            return Ok(());
        };
        let Active::Plain(binding) = active.as_ref() else {
            return Ok(());
        };
        let service = store.service_epoch();
        while let Some(input) = pending.inputs.pop_front() {
            match input {
                Input::Move(motion, extend, mut count) => {
                    if force || !store.preparing() {
                        self.navigate(motion, extend, count)?;
                    } else if !Self::try_move(&store, motion, extend, &mut count)? {
                        let Some(target) = store.edit_target() else {
                            return self.paint();
                        };
                        pending.target = target;
                        pending
                            .inputs
                            .push_front(Input::Move(motion, extend, count));
                        self.pending.set(Some(pending));
                        return Ok(());
                    }
                }
                Input::Unit(unit, count) => {
                    binding.repeated_character(unit, count)?;
                    self.flush(window)?;
                }
                Input::Key(key, count) => {
                    if key.apply(&store, count)? {
                        self.flush(window)?;
                    }
                }
            }
            if !pending.inputs.is_empty() && store.service_epoch() != service {
                let _ = MessageBeep(MB_ICONWARNING);
                return self.paint();
            }
            if matches!(pending.inputs.front(), Some(Input::Move(..))) {
                let Some(target) = store.edit_target() else {
                    return self.paint();
                };
                pending.target = target;
                self.draw(if force {
                    Draw::Text
                } else {
                    Draw::Replay(&pending)
                })?;
                if store.edit_target().as_ref() != Some(&pending.target) {
                    let _ = MessageBeep(MB_ICONWARNING);
                    return Ok(());
                }
            }
            if !self.still_active(&active) {
                return Ok(());
            }
        }
        self.paint()
    }

    fn try_move(store: &Store, motion: Motion, extend: bool, count: &mut u16) -> Result<bool> {
        loop {
            match store.advance(motion, extend, *count) {
                Ok(0) => return Ok(true),
                Ok(left) => *count = left,
                Err(e) if e.code() == TS_E_NOLAYOUT => return Ok(false),
                Err(e) => return Err(e),
            }
            // A page step depends on the caret's new position on screen.
            if matches!(motion, Motion::PageUp | Motion::PageDown) {
                return Ok(false);
            }
        }
    }

    unsafe fn navigate(&self, motion: Motion, extend: bool, mut count: u16) -> Result<()> {
        let store = self.store();
        let mut retried = None;
        while !Self::try_move(&store, motion, extend, &mut count)? {
            if retried == Some(count) {
                return Err(TS_E_NOLAYOUT.into());
            }
            retried = Some(count);
            self.draw(Draw::Navigate(motion))?;
        }
        if let Some(private) = &self.private {
            private
                .password
                .borrow_mut()
                .select_mask(store.selection())
                .map_err(|_| E_INVALIDARG)?;
        }
        Ok(())
    }

    unsafe fn paint(&self) -> Result<()> {
        self.draw(Draw::Text)
    }

    unsafe fn draw(&self, request: Draw<'_>) -> Result<()> {
        let mut rect = RECT::default();
        GetClientRect(self.hwnd, &mut rect)?;
        if rect.right <= 0 || rect.bottom <= 0 {
            return self.store().clear_caret();
        }
        let dpi = GetDpiForWindow(self.hwnd);
        let unit = |n: i32| (n * dpi as i32 + 48) / 96;
        let mut content = rect;
        content.left = unit(HORIZONTAL_PADDING);
        let store = self.store();
        let text = store.text_scale() * dpi as f32 / 96.;
        let center = |height: f32| ((rect.bottom - (height * text).round() as i32) / 2).max(2);
        let pitch = self.font.get().map_or(22., |font| font.pitch());
        content.top = match (self.multiline, store.text_scale() > 1., self.font.get()) {
            (true, true, _) => unit(8).min(center(pitch)),
            (true, false, _) => unit(8),
            (false, _, Some(_)) => center(pitch),
            (false, _, None) => center(21.),
        };
        content.right -= unit(HORIZONTAL_PADDING);
        content.bottom -= if self.multiline { content.top } else { 2 };
        let visible = content.right > content.left && content.bottom > content.top;
        if matches!(request, Draw::Full) {
            let dc = GetDC(Some(self.hwnd));
            if dc.is_invalid() {
                return Err(E_FAIL.into());
            }
            if visible {
                ExcludeClipRect(dc, content.left, content.top, content.right, content.bottom);
            }
            let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
            let colors = self.line.contrast();
            SetDCBrushColor(dc, colors.map_or(COLORREF(0xffffff), |c| c.paper));
            FillRect(dc, &rect, brush);
            let focused = GetFocus() == self.hwnd;
            let border = COLORREF(if focused { 0x765f16 } else { 0xd6cbc2 });
            SetDCBrushColor(dc, colors.map_or(border, |c| c.text));
            FrameRect(dc, &rect, brush);
            if focused {
                let _ = InflateRect(&mut rect, -1, -1);
                FrameRect(dc, &rect, brush);
            }
            ReleaseDC(Some(self.hwnd), dc);
        }
        if visible {
            let (scroll, key) = match request {
                Draw::Navigate(motion) => {
                    return self.line.paint_for_navigation(&store, content, dpi, motion)
                }
                Draw::Scroll(lines) => (lines, None),
                Draw::Replay(tail) => (0, tail.key(&store)),
                Draw::Text | Draw::Full => {
                    let pending = self.pending.take();
                    let queued = pending.as_ref().and_then(|p| p.key(&store));
                    self.pending.set(pending);
                    (0, queued)
                }
            };
            let result = if let Some((motion, editing)) = key {
                self.line
                    .prepare_for_key(&store, content, dpi, motion, editing)
            } else {
                self.line.draw(&store, content, dpi, scroll).map(|_| ())
            };
            if let Err(err) = result {
                if err.code() != TS_E_NOLAYOUT {
                    return Err(err);
                }
            } else if let Some(access) = &self.access {
                access.selection_changed(&store);
            }
        } else {
            self.store().clear_caret()?;
        }
        Ok(())
    }

    pub unsafe fn invalidate(&self, msg: u32) -> Result<()> {
        if self.active.borrow().is_some() {
            self.store().clear_caret()?;
        }
        if matches!(msg, WM_FONTCHANGE | WM_SETTINGCHANGE) {
            self.store().invalidate_layout();
        } else {
            self.store().invalidate_geometry();
        }
        InvalidateRect(Some(self.hwnd), None, false).ok()
    }

    unsafe fn point(&self, l: LPARAM, extend: bool, word: bool) -> Result<()> {
        let mut point = POINT {
            x: l.0 as i16 as i32,
            y: (l.0 >> 16) as i16 as i32,
        };
        ClientToScreen(self.hwnd, &mut point).ok()?;
        let store = self.store();
        let motion = match self.word_drag.take() {
            Some((origin, expected)) if store.edit_target().as_ref() == Some(&expected) => {
                Motion::ExtendWord(point, origin)
            }
            Some(_) => return ReleaseCapture(),
            None if !word => Motion::ScreenPoint(point),
            None if self.private.is_some() => Motion::SelectAll,
            None => Motion::WordAt(point),
        };
        self.navigate(motion, extend, 1)?;
        if GetCapture() == self.hwnd && matches!(motion, Motion::WordAt(_) | Motion::ExtendWord(..))
        {
            if let Some(target) = store.edit_target() {
                let origin = if let Motion::ExtendWord(_, origin) = motion {
                    origin
                } else {
                    let word = store.selection();
                    [word.start, word.end]
                };
                self.word_drag.set(Some((origin, target)));
            } else {
                ReleaseCapture()?;
            }
        }
        self.paint()
    }

    unsafe fn stop_scroll(&self) -> Result<()> {
        if self.drag_point.take().is_some() {
            KillTimer(Some(self.hwnd), self.drag_timer.get())?;
        }
        Ok(())
    }

    unsafe fn drag(&self, point: LPARAM, tick: bool) -> Result<()> {
        let mut area = RECT::default();
        GetClientRect(self.hwnd, &mut area)?;
        let (along, edge) = if self.multiline {
            (point.0 >> 16, area.bottom)
        } else {
            (point.0, area.right)
        };
        if (0..edge).contains(&(along as i16 as i32)) {
            self.stop_scroll()?;
            return self.point(point, true, false);
        }
        // Mouse report rates vary. Advance on a timer while outside.
        if !tick {
            if self.drag_point.replace(Some(point)).is_some() {
                return Ok(());
            }
            // A canceled timer can still have a message waiting.
            let id = self.drag_timer.get().wrapping_add(1).max(1);
            self.drag_timer.set(id);
            if SetTimer(Some(self.hwnd), id, 50, None) == 0 {
                self.drag_point.take();
            }
        }
        let before = self.store().selection();
        self.point(point, true, false)?;
        if before == self.store().selection() {
            self.stop_scroll()?;
        }
        Ok(())
    }

    unsafe fn transfer(&self, window: &Window, command: u32) -> Result<()> {
        self.transfer_with(window, command, |store| {
            clipboard::replacement(self.hwnd, store, command, self.multiline)
        })
    }

    pub(super) unsafe fn transfer_with(
        &self,
        window: &Window,
        command: u32,
        resolve: impl FnOnce(&Store) -> Result<Option<String>>,
    ) -> Result<()> {
        self.resume(window, true)?;
        let Some(active) = self.active.borrow().clone() else {
            return Ok(());
        };
        let store = self.store();
        if store.is_read_only() && command != WM_COPY {
            return Ok(());
        }
        let Some(target) = store.edit_target() else {
            return Ok(());
        };
        let guarded = if let Active::Secure(focus) = active.as_ref() {
            if !matches!(command, WM_PASTE | WM_CLEAR) {
                return Ok(());
            }
            focus.check()?;
            Some(focus)
        } else {
            None
        };
        if GetFocus() != self.hwnd {
            return Ok(());
        }
        let result = resolve(&store);
        let text = match result {
            Ok(Some(text)) => text,
            Ok(None) => return Ok(()),
            Err(_) => {
                let _ = MessageBeep(MB_ICONWARNING);
                return Ok(());
            }
        };
        if GetFocus() != self.hwnd
            || !self.still_active(&active)
            || !std::ptr::eq(self.store().as_ref(), store.as_ref())
            || store.edit_target() != Some(target)
        {
            return Ok(());
        }
        if let Some(private) = &self.private {
            guarded.ok_or(E_UNEXPECTED)?.check()?;
            self.change(window, private, |p| p.insert(&text))?;
        } else {
            store.insert(&text)?;
            self.flush(window)?;
        }
        self.paint()
    }

    // Menu commands and WM_UNDO require the result before returning.
    unsafe fn history(&self, window: &Window, redo: bool) -> Result<bool> {
        self.resume(window, true)?;
        self.edit_key(window, EditKey::History { redo }, 1)
    }

    unsafe fn edit_key(&self, window: &Window, key: EditKey, count: u16) -> Result<bool> {
        if self.private.is_some() || self.store.borrow().is_read_only() {
            return Ok(false);
        }
        if self.buffer(window, Input::Key(key, count))? || !key.apply(&self.store(), count)? {
            return Ok(false);
        }
        self.flush(window)?;
        self.paint()?;
        Ok(true)
    }

    unsafe fn character(&self, window: &Window, unit: u16, count: u16) -> Result<bool> {
        let active = self.active.borrow().clone();
        match active.as_deref() {
            Some(Active::Plain(binding)) => {
                if self.buffer(window, Input::Unit(unit, count))?
                    || !binding.repeated_character(unit, count)?
                {
                    return Ok(false);
                }
                self.flush(window)?;
            }
            Some(Active::Secure(focus)) => {
                let Some(ch) = focus.character(unit)? else {
                    return Ok(false);
                };
                let private = self.private.as_ref().ok_or(E_UNEXPECTED)?;
                self.change(window, private, |p| p.type_character(ch, count))?;
            }
            None => return Ok(false),
        }
        Ok(true)
    }

    pub(super) unsafe fn characters(
        &self,
        window: &Window,
        msg: MSG,
        next: impl FnMut() -> Option<MSG>,
    ) -> Result<Option<MSG>> {
        let (following, changed) = self
            .store()
            .with_appends(|| self.collect_characters(window, msg, next))?;
        if changed {
            // A text service can write in response to the combined change.
            if self.multiline {
                self.flush(window)?;
            }
            self.paint()?;
        }
        Ok(following)
    }

    unsafe fn collect_characters(
        &self,
        window: &Window,
        mut msg: MSG,
        mut next: impl FnMut() -> Option<MSG>,
    ) -> Result<(Option<MSG>, bool)> {
        const MAX_UNITS: usize = 32;
        let mut remaining = MAX_UNITS;
        let mut changed = false;
        let following = loop {
            let unit = msg.wParam.0 as u16;
            let count = (msg.lParam.0 as u16).max(1);
            // The high surrogate already cost one unit. Each extra
            // copy completed by the low surrogate needs both halves.
            let width = if (0xdc00..=0xdfff).contains(&unit) {
                2
            } else {
                1
            };
            let units = 1 + usize::from(count - 1) * width;
            if units > remaining && remaining != MAX_UNITS {
                break Some(msg);
            }
            changed |= self.character(window, unit, count)?;
            // Each edit belongs to the frame shown before this input.
            window.install()?;
            if units >= remaining || self.private.is_some() || window.closing() {
                break None;
            }
            remaining -= units;
            let Some(peeked) = next() else { break None };
            // A sent close or focus change can run inside PeekMessage.
            if window.closing()
                || peeked.hwnd != self.hwnd
                || peeked.message != WM_CHAR
                || GetFocus() != self.hwnd
            {
                break Some(peeked);
            }
            msg = peeked;
        };
        Ok((following, changed))
    }

    pub(super) unsafe fn finish_input(&self, window: &Window) -> Result<()> {
        self.resume(window, true)?;
        self.flush(window)
    }

    pub(super) unsafe fn prepare_back(&self, window: &Window) -> Result<bool> {
        self.finish_input(window)?;
        let store = self.store();
        if GetFocus() != self.hwnd || store.edit_target().is_none() {
            return Ok(false);
        }
        store.stop_group();
        Ok(true)
    }

    pub unsafe fn key(&self, window: &Window, msg: &MSG) -> Result<bool> {
        if !matches!(msg.message, WM_KEYDOWN | WM_KEYUP) {
            return Ok(false);
        }
        if GetFocus() != self.hwnd {
            return Ok(true);
        }
        let down = msg.message == WM_KEYDOWN;
        // A service can end composition inside TestKeyDown without eating Enter.
        let displayed = self.revision.get();
        let submit = self.submit
            && down
            && msg.wParam.0 == VK_RETURN.0 as usize
            && msg.lParam.0 & (1 << 30) == 0
            && !self.store().is_composing();
        let active = self.active.borrow().clone();
        if let Some(Active::Plain(binding)) = active.as_deref() {
            if binding.key(down, msg.wParam, msg.lParam)? {
                ValidateRect(Some(self.hwnd), None).ok()?;
                self.flush(window)?;
                self.draw(Draw::Full)?;
                self.resume(window, false)?;
                return Ok(true);
            }
        }
        if !down {
            return Ok(false);
        }
        let shift = GetKeyState(VK_SHIFT.0.into()) < 0;
        let ctrl = GetKeyState(VK_CONTROL.0.into()) < 0 && GetKeyState(VK_MENU.0.into()) >= 0;
        let key = VIRTUAL_KEY(msg.wParam.0 as u16);
        let count = (msg.lParam.0 as u16).max(1);
        // Shift+Delete cuts only if the preceding keys left a selection.
        if (key == VK_DELETE && shift && !ctrl) || (key == VK_RETURN && !self.multiline) {
            self.resume(window, true)?;
        }
        match key {
            VK_C | VK_INSERT if ctrl => self.transfer(window, WM_COPY)?,
            VK_X if ctrl => self.transfer(window, WM_CUT)?,
            VK_V if ctrl => self.transfer(window, WM_PASTE)?,
            VK_INSERT if shift => self.transfer(window, WM_PASTE)?,
            VK_DELETE if shift && !ctrl && !self.store().selection().is_empty() => {
                self.transfer(window, WM_CUT)?
            }
            VK_Z | VK_Y if ctrl => {
                let redo = key == VK_Y || shift;
                self.edit_key(window, EditKey::History { redo }, 1)?;
            }
            VK_TAB => {
                drop(active);
                window.tab(Some(self.hwnd), shift)?;
            }
            VK_RETURN if self.multiline => {
                self.edit_key(window, EditKey::Break, count)?;
            }
            VK_RETURN if self.submit => {
                if !submit || ctrl || shift {
                    return Ok(true);
                }
                self.flush(window)?;
                if GetFocus() != self.hwnd || !active.as_ref().is_some_and(|a| self.still_active(a))
                {
                    return Ok(true);
                }
                let store = self.store();
                if let Some((field, revision)) = store.submit_target() {
                    store.stop_group();
                    window.post(Event::Submit {
                        field,
                        displayed,
                        revision,
                    })?;
                }
            }
            VK_DELETE | VK_BACK => {
                let forward = key == VK_DELETE;
                if let Some(private) = &self.private {
                    self.change(window, private, |p| p.delete_key(forward, ctrl, count))?;
                    self.paint()?;
                } else {
                    let edit = if ctrl {
                        EditKey::DeleteWord { forward }
                    } else {
                        EditKey::Delete { forward }
                    };
                    self.edit_key(window, edit, count)?;
                }
            }
            _ => {
                let motion = match key {
                    VK_A if ctrl => Motion::SelectAll,
                    VK_LEFT if ctrl && self.private.is_some() => Motion::Home,
                    VK_RIGHT if ctrl && self.private.is_some() => Motion::End,
                    VK_LEFT if ctrl => Motion::WordLeft,
                    VK_RIGHT if ctrl => Motion::WordRight,
                    VK_LEFT => Motion::Left,
                    VK_RIGHT => Motion::Right,
                    VK_PRIOR if self.multiline && !ctrl => Motion::PageUp,
                    VK_NEXT if self.multiline && !ctrl => Motion::PageDown,
                    VK_UP if self.multiline && ctrl => Motion::ParagraphUp,
                    VK_DOWN if self.multiline && ctrl => Motion::ParagraphDown,
                    VK_UP if self.multiline => Motion::Up,
                    VK_DOWN if self.multiline => Motion::Down,
                    VK_HOME if self.multiline && !ctrl => Motion::LineStart,
                    VK_END if self.multiline && !ctrl => Motion::LineEnd,
                    VK_HOME => Motion::Home,
                    VK_END => Motion::End,
                    _ => return Ok(false),
                };
                window.reveal_area(self.area.get(), None)?;
                if !self.buffer(window, Input::Move(motion, shift, count))? {
                    self.navigate(motion, shift, count)?;
                    self.paint()?;
                }
            }
        }
        Ok(true)
    }

    pub unsafe fn handle(
        &self,
        window: &Window,
        msg: u32,
        w: WPARAM,
        l: LPARAM,
    ) -> Result<LRESULT> {
        self.store().finish_appends()?;
        if msg == WM_GETOBJECT {
            if let Some(result) = self.access.as_ref().and_then(|v| v.message(w, l)) {
                return Ok(result);
            }
        }
        if let Some(result) = self
            .private
            .as_ref()
            .and_then(|p| p.access.message(msg, w, l))
        {
            return Ok(result);
        }
        if matches!(
            msg,
            WM_KILLFOCUS | WM_CANCELMODE | WM_CAPTURECHANGED | WM_LBUTTONUP
        ) {
            self.word_drag.take();
            self.stop_scroll()?;
            if msg != WM_CAPTURECHANGED && GetCapture() == self.hwnd {
                ReleaseCapture()?;
            }
        }
        if matches!(
            msg,
            WM_KILLFOCUS | WM_MOUSEWHEEL | WM_LBUTTONDOWN | WM_LBUTTONDBLCLK
        ) || (msg == WM_MOUSEMOVE && GetCapture() == self.hwnd)
            || (msg == WM_TIMER && w.0 == self.drag_timer.get() && self.drag_point.get().is_some())
        {
            self.resume(window, true)?;
        }
        match msg {
            REVEAL_RANGE => {
                window.reveal_area(self.area.get(), Some(w.0 != 0))?;
                InvalidateRect(Some(self.hwnd), None, false).ok()?;
                return Ok(LRESULT(1));
            }
            WM_SETFOCUS => {
                window.last.set(self.hwnd);
                window.reveal()?;
                let active = if self.private.is_some() {
                    Active::Secure(Focus::acquire(self.hwnd)?)
                } else {
                    let store = self.store();
                    if !store.is_read_only() {
                        store.enable_history();
                    }
                    store.repaint_on_service_edit();
                    Active::Plain(Binding::focus(&store)?)
                };
                if GetFocus() == self.hwnd {
                    self.active.replace(Some(Rc::new(active)));
                }
                self.draw(Draw::Full)?;
            }
            WM_CONTEXTMENU => self.menu_with(window, l, |menu, at| {
                TrackPopupMenuEx(
                    menu,
                    (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY).0,
                    at.x,
                    at.y,
                    self.hwnd,
                    None,
                )
                .0 as u32
            })?,
            WM_COPY | WM_CUT | WM_PASTE | WM_CLEAR => self.transfer(window, msg)?,
            WM_UNDO if GetFocus() == self.hwnd => {
                return Ok(LRESULT(self.history(window, false)? as isize))
            }
            WM_KILLFOCUS => {
                self.store().clear_caret()?;
                drop(self.active.take());
                self.flush(window)?;
                self.draw(Draw::Full)?;
            }
            WM_UNICHAR if w.0 == UNICODE_NOCHAR as usize => return Ok(LRESULT(1)),
            WM_CHAR | WM_UNICHAR => {
                if GetFocus() != self.hwnd {
                    return Ok(LRESULT(0));
                }
                let mut units = [0; 2];
                let text = if msg == WM_UNICHAR {
                    let Some(ch) = u32::try_from(w.0).ok().and_then(char::from_u32) else {
                        return Ok(LRESULT(0));
                    };
                    ch.encode_utf16(&mut units)
                } else {
                    units[0] = w.0 as u16;
                    &mut units[..1]
                };
                let mut changed = false;
                for &unit in text.iter() {
                    changed |= self.character(window, unit, l.0 as u16)?;
                }
                if changed {
                    self.paint()?;
                }
            }
            WM_MOUSEWHEEL if self.multiline => {
                let lines = wheel_lines(&self.wheel, w, i32::MAX)?;
                if lines != 0 {
                    self.draw(Draw::Scroll(lines))?;
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let _ = SetFocus(Some(self.hwnd));
                if GetFocus() == self.hwnd {
                    self.paint()?;
                    let word = msg == WM_LBUTTONDBLCLK;
                    self.word_drag.take();
                    if !word || self.private.is_none() {
                        SetCapture(self.hwnd);
                    }
                    self.point(l, GetKeyState(VK_SHIFT.0.into()) < 0, word)?;
                }
            }
            WM_MOUSEMOVE if GetCapture() == self.hwnd => self.drag(l, false)?,
            WM_TIMER if w.0 == self.drag_timer.get() => {
                if let Some(point) = self.drag_point.get() {
                    if GetCapture() == self.hwnd && GetFocus() == self.hwnd {
                        self.drag(point, true)?;
                    } else {
                        self.stop_scroll()?;
                    }
                }
            }
            WM_MOVE | WM_SIZE => self.invalidate(msg)?,
            WM_PAINT => {
                ValidateRect(Some(self.hwnd), None).ok()?;
                self.flush(window)?;
                self.draw(Draw::Full)?;
                self.resume(window, false)?;
            }
            _ => return Ok(DefWindowProcW(self.hwnd, msg, w, l)),
        }
        Ok(LRESULT(0))
    }
}
