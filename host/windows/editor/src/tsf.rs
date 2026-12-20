//! A single STA owns the document. No borrow crosses a call to a TSF sink.
mod binding;
mod conversion;
pub use conversion::CompositionEvent;
mod edge;
mod fallback;
mod font;
pub use font::Font;
mod history;
use history::{History, Kind, State};
mod line;
mod prepare;
mod scope;
mod span;
pub use span::{Span, SpanUnit};
mod viewport;
mod wheel;
mod word;
pub use crate::Decoration;
use crate::{Document, Edit, Refused};
pub use binding::{character, Binding};
#[cfg(feature = "gpu-fields")]
pub use line::FieldDevice;
pub use line::{field_offscreen, Contrast, Line};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};
use windows::Win32::{
    Foundation::*,
    System::{
        Com::{IDataObject, FORMATETC},
        Ole::{CONNECT_E_ADVISELIMIT, CONNECT_E_NOCONNECTION},
    },
    UI::TextServices::*,
};
use windows_core::{
    implement, ComObject, Error, IUnknown, Interface, Ref, Result, BOOL, GUID, HRESULT, PCWSTR,
    PWSTR,
};

const VIEW: u32 = 1;

#[derive(Clone, Copy)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    ParagraphUp,
    ParagraphDown,
    LineStart,
    LineEnd,
    Home,
    End,
    SelectAll,
    WordLeft,
    WordRight,
    WordAt(POINT),
    ExtendWord(POINT, [usize; 2]),
    ScreenPoint(POINT),
}

#[derive(Default, Clone, Copy)]
enum Reveal {
    #[default]
    Pinned,
    Reading {
        revision: u64,
        at: usize,
    },
    Caret,
    Page(f32),
    Left(f32),
    Text(usize, bool),
}

#[derive(PartialEq)]
pub struct EditTarget {
    revision: u64,
    selection: Range<usize>,
    style: TS_SELECTIONSTYLE,
    trailing: bool,
}

struct Subscription {
    identity: IUnknown,
    callback: ITextStoreACPSink,
    mask: u32,
}

mod object {
    use super::*;

    /// The TSF store exposes editing operations. Access raw callbacks through
    /// the COM interfaces, which carry the buffer and lifetime requirements.
    ///
    /// ```compile_fail,E0603
    /// use exact_windows_editor::tsf::Store_Impl;
    /// ```
    #[implement(ITextStoreACP, ITfContextOwnerCompositionSink)]
    pub struct Store {
        pub(super) hwnd: HWND,
        pub(super) document: RefCell<Document>,
        pub(super) read_only: bool,
        pub(super) style: Cell<TS_SELECTIONSTYLE>,
        pub(super) sink: RefCell<Option<Rc<Subscription>>>,
        pub(super) lock: Cell<u32>,
        pub(super) upgrade: Cell<bool>,
        pub(super) append_start: Cell<Option<usize>>,
        pub(super) deferred: Cell<u32>,
        pub(super) service_paints: Cell<bool>,
        pub(super) service_epoch: Cell<u64>,
        pub(super) input_scope: InputScope,
        pub(super) pending_scope: Cell<Option<bool>>,
        pub(super) before: Cell<(TS_SELECTIONSTYLE, bool, Option<Reveal>)>,
        pub(super) rejecting: Cell<bool>,
        pub(super) target: RefCell<Option<Range<usize>>>,
        pub(super) composition_events: RefCell<Option<Vec<CompositionEvent>>>,
        pub(super) edits: RefCell<Vec<Edit>>,
        pub(super) spans: RefCell<span::Spans>,
        pub(super) history: RefCell<Option<History>>,
        pub(super) words: RefCell<Option<word::Words>>,
        pub(super) direction_check: Cell<Option<(u64, usize, bool)>>,
        pub(super) multiline: bool,
        pub(super) wrap_dips: Cell<Option<i32>>,
        pub(super) text_scale: Cell<f32>,
        pub(super) font: RefCell<Option<Font>>,
        pub(super) column: Cell<Option<f32>>,
        pub(super) trailing: Cell<bool>,
        pub(super) reveal: Cell<Reveal>,
        pub(super) waiting: Cell<bool>,
        pub(super) wheel: Cell<wheel::Wheel>,
        pub(super) ready_rows: RefCell<Option<Rc<viewport::Layout>>>,
        pub(super) moved: Cell<bool>,
        pub(super) font_epoch: Cell<u64>,
        pub(super) layout: RefCell<Option<Rc<viewport::Layout>>>,
    }
}
pub use object::Store;
use object::Store_Impl;

fn position(reason: Refused) -> Error {
    match reason {
        Refused::Position => TS_E_INVALIDPOS.into(),
        Refused::TooLong => E_INVALIDARG.into(),
    }
}

fn range(start: i32, end: i32) -> Result<Range<usize>> {
    if start < 0 || end < start {
        return Err(TS_E_INVALIDPOS.into());
    }
    Ok(start as usize..end as usize)
}

fn require(valid: bool) -> Result<()> {
    if !valid {
        return Err(E_INVALIDARG.into());
    }
    Ok(())
}

fn text_change(old: &Range<usize>, end: usize) -> TS_TEXTCHANGE {
    TS_TEXTCHANGE {
        acpStart: old.start as i32,
        acpOldEnd: old.end as i32,
        acpNewEnd: end as i32,
    }
}

fn caret() -> TS_SELECTIONSTYLE {
    TS_SELECTIONSTYLE {
        ase: TS_AE_END,
        fInterimChar: false.into(),
    }
}

impl Store {
    pub fn new(hwnd: HWND, document: Document) -> ComObject<Self> {
        Self::open(hwnd, document, false, None)
    }

    pub fn multiline(hwnd: HWND, document: Document) -> ComObject<Self> {
        Self::open(hwnd, document, true, None)
    }

    pub fn open(
        hwnd: HWND,
        document: Document,
        multiline: bool,
        scope: Option<InputScope>,
    ) -> ComObject<Self> {
        Self::create(hwnd, document, multiline, scope, false)
    }

    pub fn read_only(hwnd: HWND, document: Document, multiline: bool) -> ComObject<Self> {
        Self::create(hwnd, document, multiline, None, true)
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    fn require_writable(&self) -> Result<()> {
        if self.read_only {
            return Err(TS_E_READONLY.into());
        }
        Ok(())
    }

    fn create(
        hwnd: HWND,
        document: Document,
        multiline: bool,
        scope: Option<InputScope>,
        read_only: bool,
    ) -> ComObject<Self> {
        ComObject::new(Self {
            hwnd,
            multiline,
            read_only,
            wrap_dips: Cell::default(),
            text_scale: Cell::new(1.),
            font: RefCell::default(),
            column: Cell::default(),
            trailing: Cell::default(),
            reveal: Cell::default(),
            document: RefCell::new(document),
            style: Cell::new(caret()),
            sink: RefCell::default(),
            lock: Cell::new(0),
            upgrade: Cell::new(false),
            append_start: Cell::default(),
            deferred: Cell::default(),
            service_paints: Cell::new(false),
            service_epoch: Cell::default(),
            input_scope: scope.unwrap_or(if multiline { IS_TEXT } else { IS_DEFAULT }),
            pending_scope: Cell::default(),
            before: Cell::new((caret(), false, None)),
            rejecting: Cell::default(),
            target: RefCell::default(),
            composition_events: RefCell::default(),
            edits: RefCell::default(),
            spans: RefCell::default(),
            history: RefCell::default(),
            words: RefCell::default(),
            direction_check: Cell::default(),
            waiting: Cell::default(),
            wheel: Cell::default(),
            ready_rows: RefCell::default(),
            moved: Cell::default(),
            font_epoch: Cell::default(),
            layout: RefCell::default(),
        })
    }

    /// Delay TSF notifications for consecutive host insertions at the end
    /// of a note. Each insertion still updates history, ranges and the app.
    pub fn with_appends<T>(&self, apply: impl FnOnce() -> Result<T>) -> Result<T> {
        self.finish_appends()?;
        if self.multiline && self.lock.get() == 0 && self.sink.borrow().is_some() {
            let doc = self.document.borrow();
            let end = doc.units();
            if doc.selection() == (end..end) && doc.composition().is_none() {
                self.append_start.set(Some(end));
            }
        }
        let result = apply();
        let reported = self.finish_appends();
        let value = result?;
        reported?;
        Ok(value)
    }

    /// End the group before a reentrant field message can change focus,
    /// the selection or the visible layout. A callback can request a lock.
    pub fn finish_appends(&self) -> Result<()> {
        let Some(start) = self.append_start.take() else {
            return Ok(());
        };
        let end = self.document.borrow().units();
        if start == end {
            return Ok(());
        }
        let change = text_change(&(start..start), end);
        let reported = self.notify(Some(change), true);
        let flags = self.deferred.take();
        if flags != 0 {
            if let Some(sink) = self.subscription() {
                self.grant_requested(&sink, flags)?.ok()?;
            }
        }
        reported
    }

    fn unreported(&self) -> bool {
        self.append_start
            .get()
            .is_some_and(|start| self.document.borrow().units() != start)
    }

    fn grant_requested(&self, sink: &Subscription, mut flags: u32) -> Result<HRESULT> {
        if flags & TS_LF_SYNC == 0 {
            flags |= self.deferred.take();
        }
        let result = self.grant(sink, flags);
        // Only a successful synchronous request supersedes an earlier
        // asynchronous one. A read-to-write upgrade belongs to this grant.
        let upgrade = self.upgrade.replace(false);
        if result.is_ok() || upgrade {
            self.deferred.set(0);
        }
        if upgrade {
            self.grant(sink, TS_LF_READWRITE.0).ok()?;
        }
        Ok(result)
    }

    pub fn set_limit(&self, units: usize) {
        self.document.borrow_mut().set_limit(units);
    }

    pub fn text_scale(&self) -> f32 {
        self.text_scale.get()
    }

    /// Install the Windows text preference with the field's new bounds.
    pub fn set_text_scale(&self, factor: f32) -> Result<()> {
        require((1.0..=2.25).contains(&factor))?;
        if self.text_scale.get() != factor {
            self.request_repaint()?;
            self.text_scale.set(factor);
            self.column.take();
            self.invalidate_layout();
        }
        Ok(())
    }

    /// The authored face, where the plan gave the field one.
    pub fn font(&self) -> Option<Font> {
        self.font.borrow().clone()
    }

    /// Install the field's authored face. Layout, caret, selection,
    /// and composition measure in it from the next paint; clearing
    /// it returns to the plain Segoe UI editor.
    pub fn set_font(&self, font: Option<Font>) -> Result<()> {
        if *self.font.borrow() != font {
            self.request_repaint()?;
            *self.font.borrow_mut() = font;
            self.column.take();
            self.invalidate_layout();
        }
        Ok(())
    }

    /// Keep the authored content width separate from the device pixel clip.
    pub fn set_wrap_width(&self, dips: i32) -> Result<()> {
        require(self.multiline && dips > 0)?;
        if self.wrap_dips.get() != Some(dips) {
            self.request_repaint()?;
            self.wrap_dips.set(Some(dips));
            self.invalidate_geometry();
        }
        Ok(())
    }

    pub fn is_composing(&self) -> bool {
        self.document.borrow().composition().is_some()
    }

    pub fn selection(&self) -> Range<usize> {
        self.document.borrow().selection()
    }

    /// Text services can move the active end without changing the range
    /// while a clipboard request or visual movement is outstanding.
    pub fn edit_target(&self) -> Option<EditTarget> {
        (self.lock.get() == 0 && !self.is_composing()).then(|| {
            let doc = self.document.borrow();
            EditTarget {
                revision: doc.revision(),
                selection: doc.selection(),
                style: self.style.get(),
                trailing: self.trailing.get(),
            }
        })
    }

    pub fn submit_target(&self) -> Option<(crate::Field, u64)> {
        if self.multiline || self.read_only {
            return None;
        }
        let target = self.edit_target()?;
        Some((self.document.borrow().field, target.revision))
    }

    pub fn selected_at(&self, point: POINT) -> Result<bool> {
        let range = self.selection();
        self.with_layout(|layout| {
            Ok(!range.is_empty()
                && layout
                    .hit(point, 0)
                    .is_ok_and(|hit| range.contains(&hit.at)))
        })
    }

    pub fn selection_bounds(&self) -> Result<RECT> {
        self.with_layout(|l| l.extent(self.selection()).map(|(bounds, _)| bounds))
    }

    pub fn can_select_all(&self) -> bool {
        let doc = self.document.borrow();
        doc.selection().len() < doc.units()
    }

    pub fn value(&self) -> Result<String> {
        let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
        Ok(doc.text.to_string())
    }

    /// Automation replaces a whole single-line field. Unlike typing,
    /// a refused replacement must return an error to the caller.
    pub fn set_value(&self, text: &str) -> Result<()> {
        self.require_writable()?;
        let units = {
            let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
            if self.lock.get() != 0 || doc.composition().is_some() {
                return Err(TS_E_SYNCHRONOUS.into());
            }
            require(!self.multiline && doc.fits(doc.units(), text.encode_utf16().count()))?;
            doc.units()
        };
        self.enable_history();
        self.service_write(|| self.host_edit(0..units, text, Kind::Atomic))
    }

    pub fn replacement_fits(&self, text: &str) -> bool {
        let doc = self.document.borrow();
        doc.fits(doc.selection().len(), text.encode_utf16().count())
    }

    pub fn selected_text(&self) -> Result<String> {
        Ok(self.selected_rope()?.to_string())
    }

    /// Share the selection without holding a document borrow across a clipboard call.
    pub fn selected_rope(&self) -> Result<ropey::Rope> {
        let doc = self.document.borrow();
        let range = doc.chars(&doc.selection()).map_err(position)?;
        Ok(doc.text.slice(range).into())
    }

    pub fn take_edits(&self) -> Vec<Edit> {
        self.edits.take()
    }

    fn subscription(&self) -> Option<Rc<Subscription>> {
        self.sink.borrow().clone()
    }

    fn access(&self, write: bool) -> Result<()> {
        if self.lock.get() == 0 || (write && self.lock.get() != TS_LF_READWRITE.0) {
            return Err(TS_E_NOLOCK.into());
        }
        Ok(())
    }

    /// A host that drains edits on WM_PAINT can receive service writes
    /// even when there is no accompanying keyboard or character message.
    pub fn repaint_on_service_edit(&self) {
        self.service_paints.set(true);
    }

    /// TSF and UI Automation can redirect input during a host notification.
    /// Host edits alone leave this counter unchanged.
    pub fn service_epoch(&self) -> u64 {
        self.service_epoch.get()
    }

    fn request_repaint(&self) -> Result<()> {
        unsafe { windows::Win32::Graphics::Gdi::InvalidateRect(Some(self.hwnd), None, false).ok() }
    }

    fn service_paint(&self) {
        if self.service_paints.get() && self.lock.get() == 0 && !self.hwnd.is_invalid() {
            let _ = self.request_repaint();
        }
    }

    fn service_write(&self, apply: impl FnOnce() -> Result<()>) -> Result<()> {
        let state = || {
            let doc = self.document.borrow();
            (
                doc.revision(),
                doc.selection(),
                doc.composition(),
                self.target.borrow().clone(),
                self.style.get(),
                self.trailing.get(),
            )
        };
        let before = state();
        let result = apply();
        if before != state() {
            self.service_epoch
                .set(self.service_epoch.get().wrapping_add(1));
            self.service_paint();
        }
        result
    }

    fn grant(&self, sink: &Subscription, flags: u32) -> HRESULT {
        let write = flags & TS_LF_READWRITE.0 == TS_LF_READWRITE.0;
        let grant = || {
            self.lock.set(flags & !TS_LF_SYNC);
            let callback = || unsafe { sink.callback.OnLockGranted(TEXT_STORE_LOCK_FLAGS(flags)) };
            let result = if write {
                self.with_service_history(callback)
            } else {
                callback()
            };
            self.lock.set(0);
            if self.rejecting.replace(false) {
                self.finish_composition()?;
            }
            result
        };
        let result = if write {
            self.service_write(grant)
        } else {
            grant()
        };
        result.err().map_or(S_OK, |e| e.code())
    }

    fn replace(&self, at: Range<usize>, text: &str, kind: Kind) -> Result<Option<TS_TEXTCHANGE>> {
        self.require_writable()?;
        require(!self.rejecting.get())?;
        require(self.multiline || !text.contains(['\r', '\n']))?;
        let mut doc = self.document.borrow_mut();
        let before = self
            .history
            .borrow()
            .as_ref()
            .map(|_| State::capture(self, &doc));
        let removed = self.composed_part(&doc, &at).map(String::from);
        let edit = match doc.replace(at.clone(), text) {
            Err(Refused::TooLong) => return Ok(None),
            other => other.map_err(position)?,
        };
        let change = text_change(&at, doc.selection().end);
        if edit.as_ref().is_some_and(|edit| edit.composing) {
            let inserted = self.composed_part(&doc, &(at.start..doc.selection().end));
            self.report_change(removed, inserted);
        }
        if self.lock.get() == 0 {
            doc.align_caret();
        }
        drop(doc);
        self.place_caret(caret());
        if let Some(edit) = edit {
            self.target.take();
            if let (Some(before), Some(history)) = (before, self.history.borrow_mut().as_mut()) {
                let after = State::capture(self, &self.document.borrow());
                history.record(before, after, edit.replaced.clone(), kind);
            }
            self.record_edit(edit);
        } else {
            self.stop_group();
        }
        Ok(Some(change))
    }

    fn place_caret(&self, style: TS_SELECTIONSTYLE) {
        self.style.set(style);
        self.trailing.set(false);
        self.column.take();
        self.reveal.set(Reveal::Caret);
    }

    pub fn navigate(&self, motion: Motion, extend: bool) -> Result<()> {
        self.advance(motion, extend, 1).map(|_| ())
    }

    /// Return the presses still to apply. A visual step can change
    /// the row or the side of a wrap needed by the next step.
    pub fn advance(&self, motion: Motion, extend: bool, count: u16) -> Result<u16> {
        use Motion::*;
        self.finish_appends()?;
        let steps = usize::from(count.max(1));
        let remaining = match motion {
            Left | Right | Up | Down | PageUp | PageDown => count.saturating_sub(1),
            _ => 0,
        };
        if self.lock.get() != 0 {
            return Err(TS_E_SYNCHRONOUS.into());
        }
        self.stop_group();
        let old = self.selection();
        let (mut anchor, point) = if self.style.get().ase == TS_AE_START {
            (old.end, old.start)
        } else {
            (old.start, old.end)
        };
        if !matches!(motion, Up | Down | PageUp | PageDown) {
            self.column.take();
        }
        let mut reveal = Reveal::Caret;
        let mut trailing = false;
        let next = match motion {
            Up | Down | PageUp | PageDown | LineStart | LineEnd | ScreenPoint(_) => {
                let bias = self.trailing.get();
                let view = match motion {
                    Up | Down | LineStart | LineEnd => self.key_layout(),
                    _ => self.painted_layout(),
                }
                .ok_or(TS_E_NOLAYOUT)?;
                let hit = match motion {
                    Up | Down | PageUp | PageDown => {
                        view.vertical(point, bias, motion, self, &mut reveal)
                    }
                    ScreenPoint(p) => view.hit(p, GXFPF_NEAREST | GXFPF_ROUND_NEAREST),
                    _ => view.edge(point, bias, matches!(motion, LineEnd)),
                }?;
                trailing = hit.trailing;
                self.document.borrow().grapheme_edge(hit.at, trailing)
            }
            WordLeft | WordRight => self.word_steps(point, matches!(motion, WordRight), steps)?,
            WordAt(p) | ExtendWord(p, _) => {
                let hit = self.with_layout(|l| l.hit(p, GXFPF_NEAREST))?;
                let word = self.word_at(hit.at)?;
                let [start, end] = match motion {
                    ExtendWord(_, origin) => origin,
                    _ => [word.start, word.end],
                };
                if word.start < start {
                    anchor = end;
                    word.start
                } else {
                    anchor = start;
                    word.end.max(end)
                }
            }
            ParagraphUp => self.span_paragraphs(point, -(steps as i32), false)?.0,
            ParagraphDown => self.span_paragraphs(point, steps as i32, false)?.0,
            Home => 0,
            End | SelectAll => self.document.borrow().units(),
            Left | Right => {
                let collapse = (!extend && !old.is_empty()).then_some(old.clone());
                let hit = self.arrow(point, matches!(motion, Right), &mut anchor, collapse)?;
                trailing = hit.trailing;
                hit.at
            }
        };
        if matches!(motion, SelectAll) {
            anchor = 0;
        } else if !extend && !matches!(motion, WordAt(_) | ExtendWord(..)) {
            anchor = next;
        }
        let mut style = caret();
        if next < anchor {
            style.ase = TS_AE_START;
        }
        let selection = anchor.min(next)..anchor.max(next);
        let same_side = self.trailing.replace(trailing) == trailing;
        self.reveal.set(reveal);
        if old == selection && self.style.get() == style {
            return Ok(if same_side { 0 } else { remaining });
        }
        self.document
            .borrow_mut()
            .select(selection)
            .map_err(position)?;
        self.style.set(style);
        // A text service can replace the selection in its callback.
        let target = (remaining > 0).then(|| self.edit_target());
        self.notify(None, true)?;
        if target.is_some_and(|at| at != self.edit_target()) {
            return Ok(0);
        }
        Ok(remaining)
    }

    pub fn delete(&self, forward: bool) -> Result<()> {
        self.delete_repeated(forward, 1)
    }

    pub fn delete_repeated(&self, forward: bool, count: u16) -> Result<()> {
        self.finish_appends()?;
        let at = self
            .document
            .borrow()
            .repeated_deletion(forward, count)
            .map_err(position)?;
        let kind = if forward {
            Kind::Delete
        } else {
            Kind::Backspace
        };
        self.host_edit(at, "", kind)
    }

    pub fn insert_breaks(&self, count: u16) -> Result<()> {
        self.insert_repeated('\n', count, Kind::Atomic)
    }

    fn insert_repeated(&self, ch: char, count: u16, kind: Kind) -> Result<()> {
        let mut bytes = [0; 4];
        let text = self.document.borrow().typed_text(ch, count, &mut bytes);
        self.insert_with_kind(&text, kind)
    }

    pub fn insert(&self, text: &str) -> Result<()> {
        self.insert_with_kind(text, Kind::Atomic)
    }

    fn insert_with_kind(&self, text: &str, kind: Kind) -> Result<()> {
        let at = self.document.borrow().host_selection(true);
        self.host_edit(at, text, kind)
    }

    /// Host edits notify TSF. TSF's own writes already return their change
    /// to the caller and must never be echoed back through OnTextChange.
    fn host_edit(&self, replace: Range<usize>, text: &str, kind: Kind) -> Result<()> {
        if self.lock.get() != 0 {
            return Err(TS_E_SYNCHRONOUS.into());
        }
        let at = self.selection();
        let rev = self.document.borrow().revision();
        let Some(change) = self.replace(replace, text, kind)? else {
            return Ok(());
        };
        if self.append_start.get().is_some() {
            debug_assert!(at.is_empty() && change.acpOldEnd == at.end as i32);
            debug_assert_eq!(change.acpNewEnd as usize, self.document.borrow().units());
            return Ok(());
        }
        let changed = self.document.borrow().revision() != rev;
        let moved = self.selection() != at;
        self.notify(changed.then_some(change), moved)
    }

    fn notify(&self, change: Option<TS_TEXTCHANGE>, moved: bool) -> Result<()> {
        let Some(sink) = self.subscription() else {
            return Ok(());
        };
        unsafe {
            if let Some(change) = change.filter(|_| sink.mask & TS_AS_TEXT_CHANGE != 0) {
                sink.callback.OnTextChange(TS_ST_NONE, &change)?;
            }
            if moved
                && sink.mask & TS_AS_SEL_CHANGE != 0
                && self.subscription().is_some_and(|s| Rc::ptr_eq(&s, &sink))
            {
                sink.callback.OnSelectionChange()?;
            }
        }
        Ok(())
    }
}

// The ABI supplies counted UTF-16 without a terminator. An empty replacement
// may use a null pointer. Reject unpaired surrogates before editing.
unsafe fn decode(p: PCWSTR, n: u32) -> Result<String> {
    if n == 0 {
        return Ok(String::new());
    }
    require(!p.is_null() && n <= i32::MAX as u32)?;
    String::from_utf16(std::slice::from_raw_parts(p.0, n as usize)).map_err(|_| E_INVALIDARG.into())
}

impl ITextStoreACP_Impl for Store_Impl {
    fn AdviseSink(&self, iid: *const GUID, unknown: Ref<IUnknown>, mask: u32) -> Result<()> {
        require(!iid.is_null() && unsafe { *iid } == ITextStoreACPSink::IID)?;
        let identity: IUnknown = unknown.ok()?.cast()?;
        let callback = identity.cast()?;
        if self
            .subscription()
            .is_some_and(|s| s.identity.as_raw() != identity.as_raw())
        {
            return Err(CONNECT_E_ADVISELIMIT.into());
        }
        self.sink.replace(Some(Rc::new(Subscription {
            identity,
            callback,
            mask,
        })));
        Ok(())
    }

    fn UnadviseSink(&self, unknown: Ref<IUnknown>) -> Result<()> {
        let identity: IUnknown = unknown.ok()?.cast()?;
        if !self
            .subscription()
            .is_some_and(|s| s.identity.as_raw() == identity.as_raw())
        {
            return Err(CONNECT_E_NOCONNECTION.into());
        }
        self.append_start.take();
        self.deferred.set(0);
        self.upgrade.set(false);
        self.pending_scope.take();
        self.sink.take();
        Ok(())
    }

    fn RequestLock(&self, flags: u32) -> Result<HRESULT> {
        let access = flags & !TS_LF_SYNC;
        require(access == TS_LF_READ.0 || access == TS_LF_READWRITE.0)?;
        let sink = self.subscription().ok_or(CONNECT_E_NOCONNECTION)?;
        if self.lock.get() != 0 {
            if flags & TS_LF_SYNC != 0 {
                return Ok(TS_E_SYNCHRONOUS);
            }
            if self.lock.get() == TS_LF_READ.0 && access == TS_LF_READWRITE.0 {
                self.upgrade.set(true);
                return Ok(TS_S_ASYNC);
            }
            return Err(E_UNEXPECTED.into());
        }
        // RequestLock cannot report the pending change itself.
        if self.unreported() {
            if flags & TS_LF_SYNC != 0 {
                return Ok(TS_E_SYNCHRONOUS);
            }
            self.deferred.set(self.deferred.get() | access);
            return Ok(TS_S_ASYNC);
        }
        self.append_start.take();
        self.grant_requested(&sink, flags)
    }

    fn GetStatus(&self) -> Result<TS_STATUS> {
        Ok(TS_STATUS {
            dwDynamicFlags: if self.read_only { TS_SD_READONLY } else { 0 },
            dwStaticFlags: TS_SS_NOHIDDENTEXT,
        })
    }

    fn QueryInsert(
        &self,
        start: i32,
        end: i32,
        units: u32,
        first: *mut i32,
        last: *mut i32,
    ) -> Result<()> {
        self.require_writable()?;
        require(!first.is_null() && !last.is_null())?;
        let at = range(start, end)?;
        let doc = self.document.borrow();
        doc.chars(&at).map_err(position)?;
        if self.rejecting.get() || !doc.fits(at.len(), units as usize) {
            return Err(E_FAIL.into());
        }
        unsafe {
            *first = start;
            *last = end;
        }
        Ok(())
    }

    fn GetSelection(
        &self,
        index: u32,
        count: u32,
        out: *mut TS_SELECTION_ACP,
        read: *mut u32,
    ) -> Result<()> {
        self.access(false)?;
        require(!read.is_null() && (count == 0 || !out.is_null()))?;
        unsafe {
            *read = 0;
            if count > 0 && (index == 0 || index == TS_DEFAULT_SELECTION) {
                let at = self.document.borrow().selection();
                *out = TS_SELECTION_ACP {
                    acpStart: at.start as i32,
                    acpEnd: at.end as i32,
                    style: self.style.get(),
                };
                *read = 1;
            }
        }
        Ok(())
    }

    fn SetSelection(&self, count: u32, input: *const TS_SELECTION_ACP) -> Result<()> {
        self.access(true)?;
        require(count == 1 && !input.is_null())?;
        let selection = unsafe { *input };
        self.document
            .borrow_mut()
            .select(range(selection.acpStart, selection.acpEnd)?)
            .map_err(position)?;
        self.stop_group();
        self.place_caret(selection.style);
        Ok(())
    }

    fn GetText(
        &self,
        start: i32,
        end: i32,
        out: PWSTR,
        capacity: u32,
        read: *mut u32,
        run: *mut TS_RUNINFO,
        runs: u32,
        run_count: *mut u32,
        next: *mut i32,
    ) -> Result<()> {
        self.access(false)?;
        require(
            !read.is_null()
                && !run_count.is_null()
                && !next.is_null()
                && (capacity == 0 || !out.is_null())
                && (runs == 0 || !run.is_null()),
        )?;
        let doc = self.document.borrow();
        let at = range(start, if end == -1 { doc.units() as i32 } else { end })?;
        if at.end > doc.units() {
            return Err(TS_E_INVALIDPOS.into());
        }
        let count = if capacity == 0 && runs > 0 {
            at.len()
        } else {
            at.len().min(capacity as usize)
        };
        unsafe {
            if capacity > 0 {
                let buf = std::slice::from_raw_parts_mut(out.0, count);
                doc.read(at, buf).map_err(position)?;
            }
            *read = if capacity > 0 { count as u32 } else { 0 };
            *run_count = u32::from(runs > 0 && count > 0);
            if *run_count > 0 {
                *run = TS_RUNINFO {
                    uCount: count as u32,
                    r#type: TS_RT_PLAIN,
                };
            }
            *next = start + count as i32;
        }
        Ok(())
    }

    fn SetText(
        &self,
        _: u32,
        start: i32,
        end: i32,
        text: &PCWSTR,
        n: u32,
    ) -> Result<TS_TEXTCHANGE> {
        self.access(true)?;
        let at = range(start, end)?;
        let text = unsafe { decode(*text, n)? };
        self.replace(at, &text, Kind::Atomic)?
            .ok_or_else(|| E_INVALIDARG.into())
    }

    fn InsertTextAtSelection(
        &self,
        flags: u32,
        text: &PCWSTR,
        n: u32,
        start: *mut i32,
        end: *mut i32,
        change: *mut TS_TEXTCHANGE,
    ) -> Result<()> {
        let query = flags == TS_IAS_QUERYONLY;
        self.access(!query)?;
        self.require_writable()?;
        require(flags == 0 || query || flags == TS_IAS_NOQUERY)?;
        require(
            (flags == TS_IAS_NOQUERY || (!start.is_null() && !end.is_null()))
                && (query || !change.is_null()),
        )?;
        let at = self.document.borrow().selection();
        require(!self.rejecting.get() && self.document.borrow().fits(at.len(), n as usize))?;
        let new_end = at.start + n as usize;
        unsafe {
            if !query {
                *change = self
                    .replace(at.clone(), &decode(*text, n)?, Kind::Atomic)?
                    .ok_or(E_INVALIDARG)?;
            }
            if flags != TS_IAS_NOQUERY {
                *start = at.start as i32;
                *end = new_end as i32;
            }
        }
        Ok(())
    }

    fn GetEndACP(&self) -> Result<i32> {
        self.access(false)?;
        Ok(self.document.borrow().units() as i32)
    }

    fn GetActiveView(&self) -> Result<u32> {
        Ok(VIEW)
    }
    fn GetWnd(&self, view: u32) -> Result<HWND> {
        require(view == VIEW)?;
        Ok(self.hwnd)
    }
    fn GetScreenExt(&self, view: u32) -> Result<RECT> {
        require(view == VIEW)?;
        if !self.visible() {
            return Ok(RECT::default());
        }
        self.with_layout(|l| Ok(l.visible))
    }
    fn GetTextExt(
        &self,
        view: u32,
        start: i32,
        end: i32,
        rect: *mut RECT,
        clipped: *mut BOOL,
    ) -> Result<()> {
        self.access(false)?;
        require(view == VIEW && !rect.is_null() && !clipped.is_null() && start != end)?;
        let at = range(start, end)?;
        if at.end > self.document.borrow().units() {
            return Err(TS_E_INVALIDPOS.into());
        }
        let (r, c) = self.with_layout(|l| l.extent(at))?;
        let visible = self.visible();
        unsafe {
            *rect = if visible { r } else { RECT::default() };
            *clipped = c;
        }
        Ok(())
    }
    fn GetACPFromPoint(&self, view: u32, point: *const POINT, flags: u32) -> Result<i32> {
        self.access(false)?;
        require(view == VIEW && !point.is_null())?;
        self.with_layout(|l| l.hit(unsafe { *point }, flags))
            .map(|hit| hit.at as i32)
    }

    fn RequestSupportedAttrs(&self, flags: u32, count: u32, ids: *const GUID) -> Result<()> {
        self.request_scope(count, ids, flags & TS_ATTR_FIND_WANT_VALUE != 0)
    }
    fn RequestAttrsAtPosition(&self, at: i32, count: u32, ids: *const GUID, _: u32) -> Result<()> {
        self.pending_scope.take();
        self.access(false)?;
        if at < 0 || at as usize > self.document.borrow().units() {
            return Err(TS_E_INVALIDPOS.into());
        }
        self.request_scope(count, ids, true)
    }
    fn RequestAttrsTransitioningAtPosition(
        &self,
        _: i32,
        _: u32,
        _: *const GUID,
        _: u32,
    ) -> Result<()> {
        self.pending_scope.take();
        self.access(false)
    }
    fn FindNextAttrTransition(
        &self,
        _: i32,
        halt: i32,
        _: u32,
        _: *const GUID,
        _: u32,
        next: *mut i32,
        found: *mut BOOL,
        offset: *mut i32,
    ) -> Result<()> {
        self.access(false)?;
        require(!next.is_null() && !found.is_null() && !offset.is_null())?;
        unsafe {
            *next = halt;
            *found = false.into();
            *offset = 0;
        }
        Ok(())
    }
    fn RetrieveRequestedAttrs(
        &self,
        capacity: u32,
        out: *mut TS_ATTRVAL,
        count: *mut u32,
    ) -> Result<()> {
        require(!count.is_null() && (capacity == 0 || !out.is_null()))?;
        unsafe {
            *count = 0;
            if capacity != 0 {
                if let Some(value) = self.pending_scope.take() {
                    out.write(self.attribute(value));
                    *count = 1;
                }
            }
        }
        Ok(())
    }
    fn QueryInsertEmbedded(&self, _: *const GUID, _: *const FORMATETC) -> Result<BOOL> {
        Ok(false.into())
    }
    fn GetEmbedded(&self, _: i32, _: *const GUID, _: *const GUID) -> Result<IUnknown> {
        Err(TS_E_NOOBJECT.into())
    }
    fn GetFormattedText(&self, _: i32, _: i32) -> Result<IDataObject> {
        Err(E_NOTIMPL.into())
    }
    fn InsertEmbedded(&self, _: u32, _: i32, _: i32, _: Ref<IDataObject>) -> Result<TS_TEXTCHANGE> {
        Err(TS_E_FORMAT.into())
    }
    fn InsertEmbeddedAtSelection(
        &self,
        _: u32,
        _: Ref<IDataObject>,
        _: *mut i32,
        _: *mut i32,
        _: *mut TS_TEXTCHANGE,
    ) -> Result<()> {
        Err(TS_E_FORMAT.into())
    }
}

fn extent(range: &ITfRange) -> Result<Range<usize>> {
    let acp: ITfRangeACP = range.cast()?;
    let (mut first, mut length) = (0, 0);
    unsafe {
        acp.GetExtent(&mut first, &mut length)?;
    }
    let end = first.checked_add(length).ok_or(TS_E_INVALIDPOS)?;
    self::range(first, end)
}

impl ITfContextOwnerCompositionSink_Impl for Store_Impl {
    fn OnStartComposition(&self, view: Ref<ITfCompositionView>) -> Result<BOOL> {
        if self.read_only || self.is_composing() || self.unreported() {
            return Ok(false.into());
        }
        self.OnUpdateComposition(view, windows_core::Ref::default())?;
        if let Some(history) = self.history.borrow_mut().as_mut() {
            history.begin(State::capture(self, &self.document.borrow()));
        }
        // A conversion can scroll the selection offscreen before the
        // service submits an overlong replacement.
        let reveal = self.painted_layout().and_then(|view| {
            let (_, at) = self.painted_selection()?;
            if !self.multiline {
                return Some(Reveal::Left(view.paragraphs[0].x));
            }
            let (_, y, _) = view.caret(at).ok()??;
            Some(Reveal::Page(view.row_top(y)))
        });
        self.before
            .set((self.style.get(), self.trailing.get(), reveal));
        Ok(true.into())
    }
    fn OnUpdateComposition(&self, view: Ref<ITfCompositionView>, new: Ref<ITfRange>) -> Result<()> {
        self.require_writable()?;
        if self.unreported() {
            return Err(TS_E_SYNCHRONOUS.into());
        }
        self.append_start.take();
        let at = match new.as_ref() {
            Some(r) => extent(r)?,
            None => extent(&unsafe { view.ok()?.GetRange()? })?,
        };
        self.target.take();
        self.document
            .borrow_mut()
            .mark(Some(at))
            .map_err(position)?;
        self.service_paint();
        Ok(())
    }
    fn OnEndComposition(&self, _: Ref<ITfCompositionView>) -> Result<()> {
        // The picker can still set its final caret or read its text in
        // this lock. Restore text and selection together after it returns.
        if self.lock.get() != 0 && self.document.borrow().rejects_commit() {
            self.rejecting.set(true);
            return Ok(());
        }
        self.finish_composition()
    }
}

impl Store {
    fn finish_composition(&self) -> Result<()> {
        self.target.take();
        let final_text = self.final_text()?;
        let edit = self.document.borrow_mut().mark(None).map_err(position)?;
        if let Some(text) = final_text {
            self.report(CompositionEvent::Finalized(text));
        }
        if let Some(history) = self.history.borrow_mut().as_mut() {
            let state = State::capture(self, &self.document.borrow());
            history.commit(state, edit.is_some());
        }
        self.service_paint();
        if let Some(edit) = edit {
            let end = edit.replaced.start + edit.inserted.encode_utf16().count();
            let change = text_change(&edit.replaced, end);
            self.record_edit(edit);
            self.column.take();
            let (style, trailing, reveal) = self.before.get();
            self.reveal.set(reveal.unwrap_or(Reveal::Caret));
            self.style.set(style);
            self.trailing.set(trailing);
            self.notify(Some(change), true)?;
        }
        Ok(())
    }
}
