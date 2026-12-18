use super::*;
use exact_windows_editor::tsf::{Span, SpanUnit};
use std::ops::Range;
use windows::Win32::{
    Foundation::SysAllocStringLen,
    Globalization::{FindStringOrdinal, FIND_FROMEND, FIND_FROMSTART},
    System::{
        Com::SAFEARRAY,
        Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement},
        Variant::{VARENUM, VT_BSTR, VT_R8, VT_UNKNOWN},
    },
};
use windows_core::Ref;

fn range(owner: ComObject<Provider>, at: Option<Range<usize>>) -> Result<ITextRangeProvider> {
    let span = owner.live()?.track(at)?;
    Ok(Text {
        owner,
        span: RefCell::new(span),
    }
    .into())
}

// SafeArrayPutElement takes interface and string pointers directly.
// Only the VT_R8 caller passes the address of a scalar.
unsafe fn array(
    kind: VARENUM,
    count: usize,
    item: impl Fn(usize) -> *const c_void,
) -> Result<*mut SAFEARRAY> {
    let count = i32::try_from(count)?;
    let list = SafeArrayCreateVector(kind, 0, count as u32);
    if list.is_null() {
        return Err(E_OUTOFMEMORY.into());
    }
    for index in 0..count {
        if let Err(error) = SafeArrayPutElement(list, &index, item(index as usize)) {
            let _ = SafeArrayDestroy(list);
            return Err(error);
        }
    }
    Ok(list)
}

pub(super) fn notify(
    provider: &IRawElementProviderSimple,
    kind: TextEditChangeType,
    text: &str,
) -> Result<()> {
    unsafe {
        // UI Automation needs a string even for a cancelled composition.
        let raw = SysAllocStringLen(Some(&text.encode_utf16().collect::<Vec<_>>())).into_raw();
        if raw.is_null() {
            return Err(E_OUTOFMEMORY.into());
        }
        let _string = BSTR::from_raw(raw);
        let data = array(VT_BSTR, 1, |_| raw.cast())?;
        let result = UiaRaiseTextEditTextChangedEvent(provider, kind, data);
        SafeArrayDestroy(data)?;
        result
    }
}

fn ranges(items: &[ITextRangeProvider]) -> Result<*mut SAFEARRAY> {
    unsafe { array(VT_UNKNOWN, items.len(), |i| items[i].as_raw()) }
}

impl ITextProvider_Impl for Provider_Impl {
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        ranges(&[range(self.to_object(), Some(self.live()?.selection()))?])
    }
    fn GetVisibleRanges(&self) -> Result<*mut SAFEARRAY> {
        let visible = self.live()?.visible_spans()?;
        let items = visible
            .into_iter()
            .map(|at| range(self.to_object(), Some(at)))
            .collect::<Result<Vec<_>>>()?;
        ranges(&items)
    }
    fn RangeFromChild(&self, _: Ref<IRawElementProviderSimple>) -> Result<ITextRangeProvider> {
        Err(E_INVALIDARG.into())
    }
    fn RangeFromPoint(&self, point: &UiaPoint) -> Result<ITextRangeProvider> {
        if !point.x.is_finite() || !point.y.is_finite() {
            return Err(E_INVALIDARG.into());
        }
        let at = self.live()?.span_at(POINT {
            x: point.x.round() as i32,
            y: point.y.round() as i32,
        })?;
        range(self.to_object(), Some(at..at))
    }
    fn DocumentRange(&self) -> Result<ITextRangeProvider> {
        range(self.to_object(), None)
    }
    fn SupportedTextSelection(&self) -> Result<SupportedTextSelection> {
        Ok(SupportedTextSelection_Single)
    }
}

impl ITextProvider2_Impl for Provider_Impl {
    fn RangeFromAnnotation(&self, _: Ref<IRawElementProviderSimple>) -> Result<ITextRangeProvider> {
        Err(E_INVALIDARG.into())
    }
    fn GetCaretRange(&self, active: *mut BOOL) -> Result<ITextRangeProvider> {
        if active.is_null() {
            return Err(E_POINTER.into());
        }
        let at = self.live()?.caret_offset();
        unsafe {
            *active = self.has_keyboard_focus().into();
        }
        range(self.to_object(), Some(at..at))
    }
}

impl ITextEditProvider_Impl for Provider_Impl {
    fn GetActiveComposition(&self) -> Result<ITextRangeProvider> {
        let at = self.live()?.composition().ok_or_else(Error::empty)?;
        range(self.to_object(), Some(at))
    }

    fn GetConversionTarget(&self) -> Result<ITextRangeProvider> {
        let at = self.live()?.conversion_target().ok_or_else(Error::empty)?;
        range(self.to_object(), Some(at))
    }
}

#[implement(ITextRangeProvider, Agile = false)]
struct Text {
    owner: ComObject<Provider>,
    span: RefCell<Span>,
}

fn invalid_operation() -> Error {
    HRESULT(UIA_E_INVALIDOPERATION as i32).into()
}

#[allow(non_upper_case_globals)]
fn endpoint(at: &Range<usize>, which: TextPatternRangeEndpoint) -> Result<usize> {
    match which {
        TextPatternRangeEndpoint_Start => Ok(at.start),
        TextPatternRangeEndpoint_End => Ok(at.end),
        _ => Err(E_INVALIDARG.into()),
    }
}

#[allow(non_upper_case_globals)]
fn unit(kind: TextUnit) -> Result<SpanUnit> {
    Ok(match kind {
        TextUnit_Character => SpanUnit::Character,
        TextUnit_Format | TextUnit_Word => SpanUnit::Word,
        TextUnit_Line => SpanUnit::Line,
        TextUnit_Paragraph => SpanUnit::Paragraph,
        TextUnit_Page | TextUnit_Document => SpanUnit::Document,
        _ => return Err(E_INVALIDARG.into()),
    })
}

fn enclosing(store: &Store, point: usize, kind: SpanUnit) -> Result<Range<usize>> {
    let end = store.span_step(point, kind, true)?;
    Ok(store.span_step(end, kind, false)?..end)
}

fn advance(
    store: &Store,
    mut point: usize,
    kind: SpanUnit,
    count: i32,
    expand: bool,
) -> Result<(usize, i32)> {
    match kind {
        SpanUnit::Character => return store.span_characters(point, count, expand),
        SpanUnit::Word => return store.span_words(point, count, expand),
        _ => {}
    }
    let mut moved = 0;
    while moved != count {
        let next = store.span_step(point, kind, count > 0)?;
        if next == point || (expand && count > 0 && store.span_step(next, kind, true)? == next) {
            break;
        }
        point = next;
        moved += count.signum();
    }
    Ok((point, moved))
}

impl Text {
    #[allow(non_upper_case_globals)]
    fn attribute(&self, id: UIA_TEXTATTRIBUTE_ID) -> Result<Option<bool>> {
        let store = self.owner.live()?;
        Ok(match id {
            UIA_IsReadOnlyAttributeId => Some(store.is_read_only()),
            UIA_IsHiddenAttributeId | UIA_IsItalicAttributeId => Some(false),
            _ => None,
        })
    }

    fn at(&self) -> Range<usize> {
        self.span.borrow().range()
    }

    fn set(&self, at: Range<usize>) -> Result<()> {
        self.span.replace(self.owner.live()?.track(Some(at))?);
        Ok(())
    }
    fn peer(&self, other: Ref<ITextRangeProvider>) -> Result<Range<usize>> {
        self.owner.live()?;
        let other = other
            .ok()?
            .cast_object_ref::<Text>()
            .map_err(|_| E_INVALIDARG)?;
        if !std::ptr::eq(self.owner.get(), other.owner.get()) {
            return Err(E_INVALIDARG.into());
        }
        Ok(other.at())
    }
    fn change(&self, which: TextPatternRangeEndpoint, point: usize) -> Result<()> {
        let at = self.at();
        if which == TextPatternRangeEndpoint_Start {
            self.set(point..at.end.max(point))
        } else if which == TextPatternRangeEndpoint_End {
            self.set(at.start.min(point)..point)
        } else {
            Err(E_INVALIDARG.into())
        }
    }
}

impl ITextRangeProvider_Impl for Text_Impl {
    fn Clone(&self) -> Result<ITextRangeProvider> {
        range(
            self.owner.clone(),
            (!self.span.borrow().is_document()).then(|| self.at()),
        )
    }
    fn Compare(&self, other: Ref<ITextRangeProvider>) -> Result<BOOL> {
        Ok((self.at() == self.peer(other)?).into())
    }
    fn CompareEndpoints(
        &self,
        which: TextPatternRangeEndpoint,
        other: Ref<ITextRangeProvider>,
        target: TextPatternRangeEndpoint,
    ) -> Result<i32> {
        let a = endpoint(&self.at(), which)?;
        let b = endpoint(&self.peer(other)?, target)?;
        Ok(a.cmp(&b) as i32)
    }
    fn ExpandToEnclosingUnit(&self, kind: TextUnit) -> Result<()> {
        let store = self.owner.live()?;
        self.set(enclosing(&store, self.at().start, unit(kind)?)?)
    }
    fn FindAttribute(
        &self,
        id: UIA_TEXTATTRIBUTE_ID,
        value: &VARIANT,
        _: BOOL,
    ) -> Result<ITextRangeProvider> {
        match self.attribute(id)? {
            Some(actual) if actual == bool::try_from(value)? => self.Clone(),
            _ => Err(Error::empty()),
        }
    }
    fn FindText(&self, text: &BSTR, backward: BOOL, ignore: BOOL) -> Result<ITextRangeProvider> {
        let at = self.at();
        let content = self.owner.live()?.span_text(at.clone(), -1)?;
        if text.is_empty() {
            return Err(E_INVALIDARG.into());
        }
        let flags = if backward.as_bool() {
            FIND_FROMEND
        } else {
            FIND_FROMSTART
        };
        let found = unsafe { FindStringOrdinal(flags, &content, text, ignore.as_bool()) };
        if found < 0 {
            // A successful search without a match returns a null interface.
            return Err(Error::empty());
        }
        let start = at.start + found as usize;
        range(self.owner.clone(), Some(start..start + text.len()))
    }
    fn GetAttributeValue(&self, id: UIA_TEXTATTRIBUTE_ID) -> Result<VARIANT> {
        Ok(match self.attribute(id)? {
            Some(value) => value.into(),
            None => unsafe { UiaGetReservedNotSupportedValue()? }.into(),
        })
    }
    fn GetBoundingRectangles(&self) -> Result<*mut SAFEARRAY> {
        let list = self.owner.live()?.span_rects(self.at())?;
        let coords = list
            .into_iter()
            .flat_map(|r| {
                [
                    r.left as f64,
                    r.top as f64,
                    (r.right - r.left) as f64,
                    (r.bottom - r.top) as f64,
                ]
            })
            .collect::<Vec<_>>();
        unsafe {
            array(VT_R8, coords.len(), |i| {
                std::ptr::from_ref(&coords[i]).cast()
            })
        }
    }
    fn GetEnclosingElement(&self) -> Result<IRawElementProviderSimple> {
        self.owner.live()?;
        Ok(self.owner.to_interface())
    }
    fn GetText(&self, max: i32) -> Result<BSTR> {
        Ok(BSTR::from_wide(
            &self.owner.live()?.span_text(self.at(), max)?,
        ))
    }
    fn Move(&self, kind: TextUnit, count: i32) -> Result<i32> {
        let store = self.owner.live()?;
        if count == 0 {
            return Ok(0);
        }
        let at = self.at();
        let kind = unit(kind)?;
        let expand = !at.is_empty();
        let start = if expand {
            enclosing(&store, at.start, kind)?.start
        } else {
            at.start
        };
        let (next, moved) = advance(&store, start, kind, count, expand)?;
        if moved == 0 {
            return Ok(0);
        }
        let end = if expand {
            store.span_step(next, kind, true)?
        } else {
            next
        };
        self.set(next..end)?;
        Ok(moved)
    }
    fn MoveEndpointByUnit(
        &self,
        which: TextPatternRangeEndpoint,
        kind: TextUnit,
        count: i32,
    ) -> Result<i32> {
        let store = self.owner.live()?;
        let point = endpoint(&self.at(), which)?;
        let (next, moved) = advance(&store, point, unit(kind)?, count, false)?;
        if moved != 0 {
            self.change(which, next)?;
        }
        Ok(moved)
    }
    fn MoveEndpointByRange(
        &self,
        which: TextPatternRangeEndpoint,
        other: Ref<ITextRangeProvider>,
        target: TextPatternRangeEndpoint,
    ) -> Result<()> {
        self.change(which, endpoint(&self.peer(other)?, target)?)
    }
    fn Select(&self) -> Result<()> {
        self.owner.live()?.select_span(self.at())?;
        unsafe { InvalidateRect(Some(self.owner.hwnd), None, false).ok() }
    }
    fn AddToSelection(&self) -> Result<()> {
        Err(invalid_operation())
    }
    fn RemoveFromSelection(&self) -> Result<()> {
        Err(invalid_operation())
    }
    fn ScrollIntoView(&self, top: BOOL) -> Result<()> {
        self.owner.live()?.reveal_span(self.at(), top.as_bool())?;
        let align = WPARAM(usize::from(top.as_bool()));
        if unsafe { SendMessageW(self.owner.hwnd, REVEAL_RANGE, Some(align), None) }.0 == 0 {
            return Err(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into());
        }
        Ok(())
    }
    fn GetChildren(&self) -> Result<*mut SAFEARRAY> {
        ranges(&[])
    }
}
