//! The IME can move the conversion target without replacing any text.
use super::{extent, Store};
use std::{ops::Range, ptr::null_mut};
use windows::Win32::{
    Foundation::E_UNEXPECTED,
    System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    UI::TextServices::*,
};
use windows_core::{implement, ComObject, Interface, Ref, Result};

pub(super) struct Watch(ITfSource, u32);

impl Watch {
    pub fn new(context: &ITfContext, store: &ComObject<Store>) -> Result<Self> {
        let source: ITfSource = context.cast()?;
        let sink: ITfTextEditSink = Listener(store.clone()).into();
        let cookie = unsafe { source.AdviseSink(&ITfTextEditSink::IID, &sink)? };
        Ok(Self(source, cookie))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.UnadviseSink(self.1);
        }
    }
}

#[implement(ITfTextEditSink, Agile = false)]
struct Listener(ComObject<Store>);

impl ITfTextEditSink_Impl for Listener_Impl {
    fn OnEndEdit(
        &self,
        context: Ref<ITfContext>,
        cookie: u32,
        _: Ref<ITfEditRecord>,
    ) -> Result<()> {
        let store = &self.0;
        let state = || {
            let doc = store.document.borrow();
            (doc.revision(), doc.composition())
        };
        let (revision, Some(mark)) = state() else {
            return Ok(());
        };
        // A missing display property leaves the ordinary composition underline.
        let next = unsafe { target(context.ok()?, cookie, &mark) }.unwrap_or_default();
        if state() == (revision, Some(mark)) && *store.target.borrow() != next {
            store.target.replace(next);
            store.service_paint();
        }
        Ok(())
    }
}

unsafe fn target(
    context: &ITfContext,
    cookie: u32,
    mark: &Range<usize>,
) -> Result<Option<Range<usize>>> {
    if mark.is_empty() {
        return Ok(None);
    }
    let range = context.GetStart(cookie)?;
    range
        .cast::<ITfRangeACP>()?
        .SetExtent(mark.start as i32, mark.len() as i32)?;
    let property = context.GetProperty(&GUID_PROP_ATTRIBUTE)?;
    let mut parts = None;
    property.EnumRanges(cookie, &mut parts, &range)?;
    let parts = parts.ok_or(E_UNEXPECTED)?;
    let category: ITfCategoryMgr =
        CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)?;
    let display: ITfDisplayAttributeMgr =
        CoCreateInstance(&CLSID_TF_DisplayAttributeMgr, None, CLSCTX_INPROC_SERVER)?;
    loop {
        let mut part = [None];
        let mut fetched = 0;
        parts.Next(&mut part, &mut fetched)?;
        let [Some(part)] = part else { return Ok(None) };
        let value = property.GetValue(cookie, &part)?;
        if value.is_empty() {
            continue;
        }
        let guid = category.GetGUID(i32::try_from(&value)? as u32)?;
        let mut info = None;
        display.GetDisplayAttributeInfo(&guid, &mut info, null_mut())?;
        let mut attribute = TF_DISPLAYATTRIBUTE::default();
        info.ok_or(E_UNEXPECTED)?.GetAttributeInfo(&mut attribute)?;
        if matches!(
            attribute.bAttr,
            TF_ATTR_TARGET_CONVERTED | TF_ATTR_TARGET_NOTCONVERTED
        ) {
            let at = extent(&part)?;
            return Ok(
                (mark.start <= at.start && at.end <= mark.end && !at.is_empty()).then_some(at),
            );
        }
    }
}

pub enum CompositionEvent {
    Changed(String),
    Finalized(String),
}

impl Store {
    pub fn composition(&self) -> Option<Range<usize>> {
        self.document.borrow().composition()
    }

    pub fn conversion_target(&self) -> Option<Range<usize>> {
        self.target.borrow().clone()
    }

    pub fn observe_compositions(&self) {
        self.composition_events
            .borrow_mut()
            .get_or_insert_with(Vec::new);
    }

    pub fn take_composition_events(&self) -> Vec<CompositionEvent> {
        self.composition_events
            .borrow_mut()
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    // A splice can also replace text on either side of the composition.
    pub(super) fn composed_part<'a>(
        &self,
        doc: &'a crate::Document,
        at: &Range<usize>,
    ) -> Option<ropey::RopeSlice<'a>> {
        let mark = doc.composition()?;
        self.composition_events.borrow().as_ref()?;
        let overlap = mark.start.max(at.start)..mark.end.min(at.end);
        if overlap.is_empty() {
            return None;
        }
        Some(doc.text.slice(doc.chars(&overlap).ok()?))
    }

    // A service may replace the entire marked range to change a single syllable.
    pub(super) fn report_change(&self, old: Option<String>, new: Option<ropey::RopeSlice<'_>>) {
        if old.is_none() && new.is_none() {
            return;
        }
        let old = old.as_deref().unwrap_or_default();
        let new = new.unwrap_or_else(|| "".into());
        let prefix = old
            .chars()
            .zip(new.chars())
            .take_while(|(a, b)| a == b)
            .count();
        let length = old.chars().count();
        if prefix == length && prefix == new.len_chars() {
            return;
        }
        let suffix = old
            .chars()
            .rev()
            .zip(new.chars_at(new.len_chars()).reversed())
            .take(length.min(new.len_chars()) - prefix)
            .take_while(|(a, b)| a == b)
            .count();
        let text = new.slice(prefix..new.len_chars() - suffix).to_string();
        self.report(CompositionEvent::Changed(text));
    }

    pub(super) fn final_text(&self) -> Result<Option<String>> {
        if self.composition_events.borrow().is_none() {
            return Ok(None);
        }
        let doc = self.document.borrow();
        let Some(mark) = doc.composition() else {
            return Ok(None);
        };
        if doc.rejects_commit() {
            return Ok(Some(String::new()));
        }
        Ok(Some(
            doc.text
                .slice(doc.chars(&mark).map_err(super::position)?)
                .to_string(),
        ))
    }

    pub(super) fn report(&self, event: CompositionEvent) {
        if let Some(events) = self.composition_events.borrow_mut().as_mut() {
            events.push(event);
        }
    }
}
