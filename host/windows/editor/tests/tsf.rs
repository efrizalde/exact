#![cfg(windows)]
use exact_windows_editor::{
    tsf::{Binding, Line, Motion, Store},
    Document, Field,
};
use std::{
    cell::{Cell, RefCell},
    mem::ManuallyDrop,
    ptr::null_mut,
    rc::Rc,
};
use windows::Win32::{
    Foundation::*,
    System::Com::*,
    UI::{TextServices::*, WindowsAndMessaging::*},
};
use windows_core::{implement, w, ComObject, IUnknown, Interface, Result, BOOL, GUID};

#[path = "../src/tsf/edge.rs"]
mod edge;

#[test]
fn seeded_wrapped_edge_accepts_visible_ascii_beside_a_latin_letter() {
    for c in ' '..='~' {
        let expected = c.is_ascii_graphic().then_some(false);
        let out = |letter| [c, letter].into_iter();
        assert_eq!(edge::rtl(out('A'), 1, true), expected, "{c:?}");
        if !c.is_ascii_alphabetic() {
            assert_eq!(edge::rtl(out('א'), 1, true), None, "{c:?}");
        }
        assert_eq!(edge::rtl(out('A'), 2, true), None, "{c:?}");
    }
}

#[test]
fn seeded_edge_requires_a_direction_inside_the_search_limit() {
    for word in [
        "東京",
        "かな",
        "カナ",
        "été",
        "Ελλάδα",
        "имя",
        "。東",
        "「東",
        "」A",
        ")A",
        "[42]",
        "(())",
        "}...{x",
    ] {
        assert_eq!(edge::rtl(word.chars(), 1, true), Some(false), "{word}");
    }
    for word in ["(אב", ")(٣", ")\u{202e}A", "。א", "]\tZ", "。「\u{2067}」"] {
        assert_eq!(edge::rtl(word.chars(), 1, true), None, "{word}");
    }
    for (unit, text) in [(2, "か\u{3099}"), (2, "𠀀"), (1, "א!")] {
        assert_ne!(edge::rtl(text.chars(), unit, true), Some(false), "{text}");
    }
    let bound = "(".repeat(64);
    assert_eq!(edge::rtl(bound.chars(), 1, true), Some(false));
    assert_eq!(edge::rtl((bound + ")").chars(), 1, true), None);
}

#[test]
fn seeded_paragraph_edge_distinguishes_neutral_emoji_from_digits_and_marks() {
    for cluster in [" ", "e\u{301}", "𠀀", "🦊", "👩‍🚒", "🇬🇧", "❤️", "👍🏾"]
    {
        assert!(edge::outer_grapheme(cluster.chars()), "{cluster:?}");
    }
    for cluster in ["", "\t", " \u{301}", "א\u{301}", "1️⃣", "!", "\u{301}"] {
        assert!(!edge::outer_grapheme(cluster.chars()), "{cluster:?}");
    }
}

fn field() -> Document {
    Document::new(
        Field {
            session: 3,
            generation: 1,
            node: 5,
        },
        12,
        "ab",
    )
    .unwrap()
}

#[test]
fn seeded_only_changes_to_the_composition_reach_text_edit() -> Result<()> {
    use exact_windows_editor::tsf::CompositionEvent::*;
    for (selection, replacement, event) in [
        (0..1, "外", None),
        (1..2, "🦊", None),
        (4..5, "外", None),
        (5..6, "外", None),
        (1..5, "x東京y", None),
        (1..5, "x大阪y", Some("大阪")),
        (1..5, "🎨駅y", Some("駅")),
        (1..5, "x東🎨", Some("")),
        (1..5, "x", Some("")),
        (2..4, "西京", Some("西")),
        (2..4, "", Some("")),
        (4..4, "駅", Some("駅")),
    ] {
        let mut doc = field().projection("ab東京cd").unwrap();
        doc.mark(Some(2..4)).unwrap();
        doc.select(selection.clone()).unwrap();
        let store = Store::new(HWND::default(), doc);
        store.observe_compositions();
        store.insert(replacement)?;
        let events = store.take_composition_events();
        match event {
            Some(expected) => assert!(matches!(events.as_slice(), [Changed(s)] if s == expected)),
            None => assert!(events.is_empty(), "{selection:?}"),
        }
    }
    Ok(())
}

#[test]
fn seeded_value_replacement_preserves_a_refused_selection() -> Result<()> {
    let mut doc = field().with_limit(2);
    doc.select(0..1).unwrap();
    let store = Store::new(HWND::default(), doc);
    for invalid in ["🦊a", "\n", "\r"] {
        assert_eq!(store.set_value(invalid).unwrap_err().code(), E_INVALIDARG);
        assert_eq!(store.selection(), 0..1);
        assert_eq!(store.value()?, "ab");
        assert!(store.take_edits().is_empty());
    }
    store.set_value("🦊")?;
    assert_eq!(store.selection(), 2..2);
    let first = store.take_edits().remove(0);
    assert_eq!(first.replaced, 0..2);
    assert_eq!(store.submit_target(), Some((first.field, first.revision)));
    assert!(Store::multiline(HWND::default(), field())
        .submit_target()
        .is_none());
    assert!(store.undo()?);
    assert_eq!(store.selection(), 0..1);
    assert_eq!(store.value()?, "ab");
    assert!(!store.undo()?);

    let mut doc = field();
    doc.mark(Some(0..1)).unwrap();
    let marked = Store::new(HWND::default(), doc);
    assert_eq!(marked.set_value("").unwrap_err().code(), TS_E_SYNCHRONOUS);
    assert!(marked.is_composing());
    assert!(marked.submit_target().is_none());
    assert_eq!(marked.value()?, "ab");
    assert!(marked.take_edits().is_empty());
    Ok(())
}

#[test]
fn seeded_same_value_separates_backspaces() -> Result<()> {
    let mut doc = field().projection("a🦊bc").unwrap();
    doc.select(3..3).unwrap();
    let store = Store::new(HWND::default(), doc);
    store.enable_history();
    let b = store.track(Some(3..4))?;
    store.delete(false)?;
    assert_eq!(store.value()?, "abc");
    assert_eq!(store.selection(), 1..1);
    store.set_value("abc")?;
    assert_eq!(store.selection(), 3..3);
    assert_eq!(store.take_edits().len(), 1);

    store.delete(false)?;
    assert_eq!(store.value()?, "ab");
    assert!(store.undo()?);
    assert_eq!(b.range(), 1..2);
    assert_eq!(store.value()?, "abc");
    assert_eq!(store.selection(), 3..3);
    assert!(store.undo()?);
    assert_eq!(b.range(), 3..4);
    assert_eq!(store.value()?, "a🦊bc");
    assert_eq!(store.selection(), 3..3);
    assert!(store.redo()?);
    assert_eq!(store.selection(), 1..1);
    assert!(store.redo()?);
    assert_eq!(store.value()?, "ab");
    assert_eq!(store.selection(), 2..2);
    Ok(())
}

fn check(cond: bool) -> Result<()> {
    if !cond {
        return Err(E_UNEXPECTED.into());
    }
    Ok(())
}

unsafe fn read_scope(value: IUnknown) -> Result<InputScope> {
    let scope = value.cast::<ITfInputScope>()?;
    let mut ptr = null_mut();
    let mut count = 0;
    scope.GetInputScopes(&mut ptr, &mut count)?;
    check(count == 1 && !ptr.is_null())?;
    let result = *ptr;
    CoTaskMemFree(Some(ptr.cast()));
    Ok(result)
}

#[test]
fn seeded_scope_queries_are_filtered_and_consumed_once() -> Result<()> {
    let store = Store::multiline(HWND::default(), field());
    let text = store.to_interface::<ITextStoreACP>();
    let fetch = || -> Result<Option<TS_ATTRVAL>> {
        let mut out = [TS_ATTRVAL::default()];
        let mut count = 99;
        unsafe {
            text.RetrieveRequestedAttrs(&mut out, &mut count)?;
        }
        assert!(count <= 1);
        let [attr] = out;
        Ok((count == 1).then_some(attr))
    };
    unsafe {
        let ids = [GUID::zeroed(), GUID_PROP_INPUTSCOPE, GUID_PROP_INPUTSCOPE];
        text.RequestSupportedAttrs(TS_ATTR_FIND_WANT_VALUE, &ids)?;
        assert_eq!(
            text.RequestAttrsAtPosition(0, &ids, 0).unwrap_err().code(),
            TS_E_NOLOCK
        );
        assert!(fetch()?.is_none());
        text.RequestSupportedAttrs(0, &ids)?;
        let supported = fetch()?.expect("missing input scope");
        assert_eq!(supported.idAttr, GUID_PROP_INPUTSCOPE);
        assert_eq!(supported.dwOverlapId, 0);
        assert_eq!(
            supported.varValue.Anonymous.Anonymous.vt,
            windows::Win32::System::Variant::VT_EMPTY
        );
        assert!(fetch()?.is_none());
        text.RequestSupportedAttrs(TS_ATTR_FIND_WANT_VALUE, &ids)?;
        let mut count = 99;
        text.RetrieveRequestedAttrs(&mut [], &mut count)?;
        assert_eq!(count, 0);
        let value = fetch()?.unwrap().varValue;
        let scope = IUnknown::try_from(&value)?;
        drop(value);
        assert_eq!(read_scope(scope.clone())?, IS_TEXT);
        assert_eq!(read_scope(scope)?, IS_TEXT);
        assert!(fetch()?.is_none());
        text.RequestSupportedAttrs(TS_ATTR_FIND_WANT_VALUE, &ids)?;
        text.RequestSupportedAttrs(TS_ATTR_FIND_WANT_VALUE, &ids[..1])?;
        assert!(fetch()?.is_none(), "attribute leaked across requests");
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
enum Call {
    Change(i32, i32, i32),
    Selection,
    Grant(u32, i32),
}

#[derive(Clone, Copy, PartialEq)]
enum Reply {
    Normal,
    Read,
    FailedRead,
    Reject,
    Correct,
    Select,
    ReadOnly,
    Insert(&'static [u16]),
}

#[implement(ITextStoreACPSink)]
struct Listener {
    text: ITextStoreACP,
    calls: RefCell<Vec<Call>>,
    reply: Cell<Reply>,
}

impl ITextStoreACPSink_Impl for Listener_Impl {
    fn OnLockGranted(&self, flags: TEXT_STORE_LOCK_FLAGS) -> Result<()> {
        unsafe {
            let end = self.text.GetEndACP()?;
            self.calls.borrow_mut().push(Call::Grant(flags.0, end));
            if let Reply::Insert(units) = self.reply.get() {
                let query = flags == TS_LF_READ;
                let mut start = -1;
                let mut last = -1;
                let mut change = TS_TEXTCHANGE::default();
                self.text.InsertTextAtSelection(
                    if query { TS_IAS_QUERYONLY } else { 0 },
                    units,
                    &mut start,
                    &mut last,
                    if query { null_mut() } else { &mut change },
                )?;
                check(start == 1 && last == 1 + units.len() as i32)?;
                return check(
                    query || (change.acpStart, change.acpOldEnd, change.acpNewEnd) == (1, 2, last),
                );
            }
            if self.reply.get() == Reply::Correct {
                self.text.SetText(0, 0, 1, &[0x41])?;
                self.text.SetText(0, 1, 2, &[0x42])?;
            }
            if matches!(
                self.reply.get(),
                Reply::Correct | Reply::Select | Reply::ReadOnly
            ) {
                let text = &self.text;
                text.SetSelection(&[TS_SELECTION_ACP {
                    acpStart: 0,
                    acpEnd: end,
                    style: TS_SELECTIONSTYLE {
                        ase: TS_AE_END,
                        ..Default::default()
                    },
                }])?;
                if self.reply.get() != Reply::ReadOnly {
                    return Ok(());
                }
                let mut start = 0;
                let mut last = 0;
                check(
                    text.QueryInsert(0, end, 1, &mut start, &mut last)
                        .err()
                        .map(|e| e.code())
                        == Some(TS_E_READONLY),
                )?;
                for flags in [TS_IAS_QUERYONLY, 0] {
                    let result = text.InsertTextAtSelection(
                        flags,
                        &[33],
                        &mut start,
                        &mut last,
                        &mut TS_TEXTCHANGE::default(),
                    );
                    check(result.err().map(|e| e.code()) == Some(TS_E_READONLY))?;
                }
                return text.SetText(0, 0, end, &[33]).map(|_| ());
            }
            if flags == TS_LF_READWRITE {
                self.text.SetText(0, end, end, &[33])?;
            }
            check(self.reply.get() != Reply::FailedRead || flags.0 & TS_LF_SYNC == 0)
        }
    }

    fn OnTextChange(
        &self,
        _: TEXT_STORE_TEXT_CHANGE_FLAGS,
        change: *const TS_TEXTCHANGE,
    ) -> Result<()> {
        unsafe {
            let c = *change;
            self.calls
                .borrow_mut()
                .push(Call::Change(c.acpStart, c.acpOldEnd, c.acpNewEnd));
            match self.reply.get() {
                Reply::Read | Reply::FailedRead => {
                    let result = self.text.RequestLock(TS_LF_READ.0 | TS_LF_SYNC)?;
                    check(result.is_ok() == (self.reply.get() == Reply::Read))
                }
                Reply::Reject | Reply::ReadOnly => Err(E_FAIL.into()),
                Reply::Normal | Reply::Correct | Reply::Select | Reply::Insert(_) => Ok(()),
            }
        }
    }

    fn OnSelectionChange(&self) -> Result<()> {
        self.calls.borrow_mut().push(Call::Selection);
        Ok(())
    }
    fn OnLayoutChange(&self, _: TsLayoutCode, _: u32) -> Result<()> {
        Ok(())
    }
    fn OnStatusChange(&self, _: u32) -> Result<()> {
        Ok(())
    }
    fn OnAttrsChange(&self, _: i32, _: i32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnStartEditTransaction(&self) -> Result<()> {
        Ok(())
    }
    fn OnEndEditTransaction(&self) -> Result<()> {
        Ok(())
    }
}

fn listen(text: &ITextStoreACP) -> Result<ComObject<Listener>> {
    let sink = ComObject::new(Listener {
        text: text.clone(),
        calls: RefCell::default(),
        reply: Cell::new(Reply::Normal),
    });
    unsafe {
        text.AdviseSink(
            &ITextStoreACPSink::IID,
            &sink.to_interface::<ITextStoreACPSink>(),
            TS_AS_TEXT_CHANGE | TS_AS_SEL_CHANGE,
        )?;
    }
    Ok(sink)
}

#[test]
fn seeded_service_can_redirect_a_split_character_without_moving_the_range() -> Result<()> {
    let store = Store::new(HWND::default(), field());
    store.select_span(2..2)?;
    store.navigate(Motion::Home, true)?;
    let text = store.to_interface::<ITextStoreACP>();
    let sink = listen(&text)?;
    sink.reply.set(Reply::Select);
    let pending = Default::default();
    let decode = |unit| exact_windows_editor::tsf::character(&pending, unit, &store);
    // The first write reverses the active end. The second repeats it.
    for expected in [None, Some('🦊')] {
        assert_eq!(store.selection(), 0..2);
        assert_eq!(decode(0xd83e), None);
        unsafe { text.RequestLock(TS_LF_READWRITE.0)?.ok()? };
        assert_eq!(store.selection(), 0..2);
        assert_eq!(decode(0xdd8a), expected);
    }
    unsafe { text.UnadviseSink(&sink.to_interface::<ITextStoreACPSink>()) }
}

#[test]
fn seeded_service_insertion_queries_agree_with_writes() -> Result<()> {
    for (units, replacement, multiline) in [
        (&[13][..], None, false),
        (&[10], None, false),
        (&[0xd83e], None, true),
        (&[0xdd8a], None, false),
        (&[13, 10], Some("\r\n"), true),
        (&[0xd83e, 0xdd8a], Some("🦊"), false),
        (&[], Some(""), false),
    ] {
        let mut doc = field().with_limit(3);
        doc.select(1..2).unwrap();
        let store = Store::open(HWND::default(), doc, multiline, None);
        store.enable_history();
        store.insert("Z")?;
        assert!(store.undo()?);
        assert_eq!(store.take_edits().len(), 2);
        let text = store.to_interface::<ITextStoreACP>();
        let sink = listen(&text)?;
        sink.reply.set(Reply::Insert(units));
        let expected = if replacement.is_some() {
            S_OK
        } else {
            E_INVALIDARG
        };
        unsafe {
            assert_eq!(text.RequestLock(TS_LF_READ.0)?, expected, "query {units:?}");
            assert_eq!(store.value()?, "ab");
            assert_eq!(store.selection(), 1..2);
            assert_eq!(store.history_steps(), (false, true));
            assert!(store.take_edits().is_empty());
            assert_eq!(
                text.RequestLock(TS_LF_READWRITE.0)?,
                expected,
                "write {units:?}"
            );
            text.UnadviseSink(&sink.to_interface::<ITextStoreACPSink>())?;
        }
        if let Some(inserted) = replacement {
            assert_eq!(store.value()?, format!("a{inserted}"));
            let end = 1 + units.len();
            assert_eq!(store.selection(), end..end);
            assert_eq!(store.take_edits().len(), 1);
            assert!(store.undo()?);
        } else {
            assert!(store.take_edits().is_empty());
        }
        assert_eq!(store.value()?, "ab");
        assert_eq!(store.selection(), 1..2);
        assert!(!store.undo()?);
        assert!(store.redo()?);
        assert_eq!(store.value()?, format!("a{}", replacement.unwrap_or("Z")));
    }
    Ok(())
}

#[test]
fn seeded_only_the_last_service_edit_takes_the_final_selection() -> Result<()> {
    let store = Store::new(HWND::default(), field());
    store.enable_history();
    let text = store.to_interface::<ITextStoreACP>();
    let sink = listen(&text)?;
    unsafe {
        sink.reply.set(Reply::Correct);
        text.RequestLock(TS_LF_READWRITE.0)?.ok()?;
        assert_eq!(store.selection(), 0..2);
        store.navigate(Motion::Home, false)?;
        assert!(store.undo()?);
        assert_eq!(store.value()?, "Ab");
        assert_eq!(store.selection(), 1..1);
        sink.reply.set(Reply::Select);
        text.RequestLock(TS_LF_READWRITE.0)?.ok()?;
        assert_eq!(store.selection(), 0..2);
        text.UnadviseSink(&sink.to_interface::<ITextStoreACPSink>())?;
    }
    assert!(store.undo()?);
    assert_eq!(store.value()?, "ab");
    assert!(store.redo()?);
    assert_eq!(store.selection(), 1..1);
    assert!(store.redo()?);
    assert_eq!(store.value()?, "AB");
    assert_eq!(store.selection(), 0..2);
    Ok(())
}

#[test]
fn seeded_read_only_text_store_keeps_selection_under_a_write_lock() -> Result<()> {
    let store = Store::read_only(HWND::default(), field(), false);
    let text = store.to_interface::<ITextStoreACP>();
    let sink = listen(&text)?;
    sink.reply.set(Reply::ReadOnly);
    unsafe {
        assert_eq!(
            text.GetStatus()?.dwDynamicFlags & TS_SD_READONLY,
            TS_SD_READONLY
        );
        assert_eq!(text.RequestLock(TS_LF_READWRITE.0)?, TS_E_READONLY);
        text.UnadviseSink(&sink.to_interface::<ITextStoreACPSink>())?;
        let composition = store.to_interface::<ITfContextOwnerCompositionSink>();
        assert!(!composition.OnStartComposition(None)?.as_bool());
    }
    assert!(store.submit_target().is_none());
    assert_eq!(store.insert("X").unwrap_err().code(), TS_E_READONLY);
    assert_eq!(store.delete(true).unwrap_err().code(), TS_E_READONLY);
    assert_eq!(store.set_value("wrong").unwrap_err().code(), TS_E_READONLY);
    assert_eq!(store.selected_text()?, "ab");
    assert!(store.take_edits().is_empty());
    assert_eq!(store.history_steps(), (false, false));
    Ok(())
}

#[test]
fn seeded_append_locks_see_only_reported_text() -> Result<()> {
    use Call::*;
    let read = TS_LF_READ.0;
    let sync = TS_LF_SYNC | read;
    let write = TS_LF_READWRITE.0;
    for reply in [Reply::Normal, Reply::Read, Reply::FailedRead, Reply::Reject] {
        let store = Store::multiline(HWND::default(), field());
        let text = store.to_interface::<ITextStoreACP>();
        store.select_span(2..2)?;
        let sink = listen(&text)?;
        sink.reply.set(reply);
        unsafe {
            let result = store.with_appends(|| {
                store.insert("a")?;
                store.insert("🦊")?;
                assert_eq!(store.take_edits().len(), 2);
                assert!(sink.calls.borrow().is_empty());
                for flags in [read, write, read] {
                    assert_eq!(text.RequestLock(flags)?, TS_S_ASYNC);
                }
                assert_eq!(text.RequestLock(sync)?, TS_E_SYNCHRONOUS);
                assert!(sink.calls.borrow().is_empty());
                Ok(())
            });
            text.UnadviseSink(&sink.to_interface::<ITextStoreACPSink>())?;
            let mut expected = vec![Change(2, 2, 5)];
            if matches!(reply, Reply::Read | Reply::FailedRead) {
                expected.push(Grant(sync, 5));
            }
            if reply == Reply::Reject {
                assert_eq!(result.unwrap_err().code(), E_FAIL);
            } else {
                result?;
                expected.push(Selection);
            }
            if reply != Reply::Read {
                expected.push(Grant(write, 5));
                assert_eq!(store.value()?, "aba🦊!");
            } else {
                assert_eq!(store.value()?, "aba🦊");
            }
            assert_eq!(sink.calls.take(), expected);
        }
    }
    Ok(())
}

#[test]
fn seeded_append_boundaries_cover_limits_selection_and_disconnect() -> Result<()> {
    use Call::*;
    let store = Store::multiline(HWND::default(), field().with_limit(5));
    let text = store.to_interface::<ITextStoreACP>();
    store.select_span(2..2)?;
    let sink = listen(&text)?;
    let interface = sink.to_interface::<ITextStoreACPSink>();
    store.with_appends(|| {
        store.insert("a")?;
        store.insert("b")?;
        store.insert("🦊")?;
        assert!(sink.calls.borrow().is_empty());
        store.select_span(0..1)?;
        assert_eq!(sink.calls.take(), [Change(2, 2, 4), Selection, Selection]);
        store.insert("X")?;
        assert_eq!(sink.calls.take(), [Change(0, 1, 1), Selection]);
        Ok(())
    })?;
    store.select_span(4..4)?;
    sink.calls.take();
    store.enable_history();
    store.with_appends(|| {
        store.insert("c")?;
        assert!(store.undo()?);
        assert_eq!(
            sink.calls.take(),
            [Change(4, 4, 5), Selection, Change(4, 5, 4), Selection]
        );
        Ok(())
    })?;
    assert_eq!(store.value()?, "Xbab");
    let abort: Result<()> = store.with_appends(|| {
        store.insert("c")?;
        Err(E_ABORT.into())
    });
    assert_eq!(abort.unwrap_err().code(), E_ABORT);
    assert_eq!(sink.calls.take(), [Change(4, 4, 5), Selection]);
    store.set_limit(10);
    unsafe {
        store.with_appends(|| {
            store.insert("d")?;
            assert_eq!(text.RequestLock(TS_LF_READ.0)?, TS_S_ASYNC);
            text.UnadviseSink(&interface)?;
            text.AdviseSink(&ITextStoreACPSink::IID, &interface, TS_AS_SEL_CHANGE)
        })?;
        assert!(sink.calls.borrow().is_empty());
        store.insert("e")?;
        assert_eq!(sink.calls.take(), [Selection]);
        text.UnadviseSink(&interface)?;
    }
    assert_eq!(store.value()?, "Xbabcde");
    unsafe {
        text.AdviseSink(
            &ITextStoreACPSink::IID,
            &interface,
            TS_AS_TEXT_CHANGE | TS_AS_SEL_CHANGE,
        )?;
        store.with_appends(|| {
            store.insert("f")?;
            assert_eq!(text.RequestLock(TS_LF_READWRITE.0)?, TS_S_ASYNC);
            assert_eq!(
                store.select_span(0..1).unwrap_err().code(),
                TS_E_SYNCHRONOUS
            );
            Ok(())
        })?;
        text.UnadviseSink(&interface)?;
    }
    assert_eq!(store.value()?, "Xbabcdef!");
    assert_eq!(store.selection(), 9..9);
    assert_eq!(
        sink.calls.take(),
        [Change(7, 7, 8), Selection, Grant(TS_LF_READWRITE.0, 8)]
    );
    Ok(())
}

#[test]
fn seeded_append_excludes_composition_and_middle_typing() -> Result<()> {
    use Call::*;
    for (multiline, composing, at) in [(true, true, 2), (true, false, 1), (false, false, 2)] {
        let mut doc = field();
        doc.select(at..at).unwrap();
        if composing {
            doc.mark(Some(0..at)).unwrap();
        }
        let store = Store::open(HWND::default(), doc, multiline, None);
        let text = store.to_interface::<ITextStoreACP>();
        let sink = listen(&text)?;
        store.with_appends(|| {
            store.insert("x")?;
            let end = at as i32;
            assert_eq!(sink.calls.take(), [Change(end, end, end + 1), Selection]);
            Ok(())
        })?;
        unsafe { text.UnadviseSink(&sink.to_interface::<ITextStoreACPSink>())? };
    }
    Ok(())
}

#[implement(ITextStoreACPSink)]
struct Sink {
    store: ITextStoreACP,
    phase: Rc<Cell<u32>>,
}

impl ITextStoreACPSink_Impl for Sink_Impl {
    fn OnLockGranted(&self, flags: TEXT_STORE_LOCK_FLAGS) -> Result<()> {
        let s = &self.store;
        unsafe {
            match self.phase.get() {
                0 => {
                    check(flags == TS_LF_READ && s.GetEndACP()? == 2)?;
                    let id = [GUID_PROP_INPUTSCOPE];
                    let mut attr = [TS_ATTRVAL::default()];
                    let mut n = 0;
                    check(s.RequestAttrsAtPosition(3, &id, 0).is_err())?;
                    s.RequestAttrsAtPosition(2, &id, 0)?;
                    s.RequestAttrsTransitioningAtPosition(1, &id, 0)?;
                    s.RetrieveRequestedAttrs(&mut attr, &mut n)?;
                    check(n == 0)?;
                    s.RequestAttrsAtPosition(2, &id, 0)?;
                    s.RetrieveRequestedAttrs(&mut attr, &mut n)?;
                    check(
                        n == 1 && read_scope(IUnknown::try_from(&attr[0].varValue)?)? == IS_DEFAULT,
                    )?;
                    check(s.SetText(0, 0, 1, &[65]).err().map(|e| e.code()) == Some(TS_E_NOLOCK))?;
                    check(s.RequestLock(TS_LF_SYNC | TS_LF_READWRITE.0)? == TS_E_SYNCHRONOUS)?;
                    check(s.RequestLock(TS_LF_READWRITE.0)? == TS_S_ASYNC)?;
                    self.phase.set(1);
                }
                1 => {
                    check(flags == TS_LF_READWRITE)?;
                    let mut out = [0; 4];
                    let mut count = 0;
                    let mut runs = 0;
                    let mut next = 0;
                    // A text service may edit just the base of an accented letter.
                    s.SetText(0, 0, 2, &[101, 0x301])?;
                    let base = s.SetText(0, 0, 1, &[97])?;
                    let mut selection = [TS_SELECTION_ACP::default()];
                    s.GetSelection(TS_DEFAULT_SELECTION, &mut selection, &mut count)?;
                    check(base.acpNewEnd == 1 && count == 1)?;
                    check(selection[0].acpStart == 1 && selection[0].acpEnd == 1)?;
                    let changed = s.SetText(0, 1, 2, &[0xd83e, 0xdd8a])?;
                    check(
                        changed.acpStart == 1 && changed.acpOldEnd == 2 && changed.acpNewEnd == 3,
                    )?;
                    s.GetText(0, -1, &mut out, &mut count, &mut [], &mut runs, &mut next)?;
                    check((count, runs, next) == (3, 0, 3) && out == [97, 0xd83e, 0xdd8a, 0])?;
                    let mut run = [TS_RUNINFO::default()];
                    s.GetText(0, -1, &mut [], &mut count, &mut run, &mut runs, &mut next)?;
                    check((count, runs, next, run[0].uCount) == (0, 1, 3, 3))?;
                    s.GetSelection(TS_DEFAULT_SELECTION, &mut selection, &mut count)?;
                    check(count == 1 && selection[0].acpStart == 3 && selection[0].acpEnd == 3)?;
                    let mut start = 0;
                    let mut end = 0;
                    s.InsertTextAtSelection(
                        TS_IAS_QUERYONLY,
                        &[33],
                        &mut start,
                        &mut end,
                        null_mut(),
                    )?;
                    check((start, end, s.GetEndACP()?) == (3, 4, 3))?;
                    s.QueryInsert(1, 3, 2, &mut start, &mut end)?;
                    check(s.QueryInsert(3, 3, 2, &mut start, &mut end).is_err())?;
                    for flags in [TS_IAS_QUERYONLY, 0] {
                        let mut change = TS_TEXTCHANGE::default();
                        check(
                            s.InsertTextAtSelection(
                                flags,
                                &[0xd83e, 0xdd8a],
                                &mut start,
                                &mut end,
                                &mut change,
                            )
                            .is_err(),
                        )?;
                    }
                    check(s.SetText(0, 3, 3, &[0xd83e, 0xdd8a]).is_err())?;
                    check(s.GetEndACP()? == 3)?;
                    let mut rect = RECT::default();
                    let mut clipped = BOOL::default();
                    check(
                        s.GetTextExt(s.GetActiveView()?, 0, 3, &mut rect, &mut clipped)
                            .err()
                            .map(|e| e.code())
                            == Some(TS_E_NOLAYOUT),
                    )?;
                    self.phase.set(2);
                }
                3 => {
                    check(s.GetEndACP()? == 4)?;
                    self.phase.set(4);
                }
                5 => {
                    check(flags == TS_LF_READWRITE)?;
                    s.SetText(0, 0, 2, &[97, 0x301, 98])?;
                    let change = s.SetText(0, 0, 1, &[101])?;
                    let mut selected = [TS_SELECTION_ACP::default()];
                    let mut count = 0;
                    s.GetSelection(TS_DEFAULT_SELECTION, &mut selected, &mut count)?;
                    check(change.acpNewEnd == 1 && count == 1)?;
                    check(selected[0].acpStart == 1 && selected[0].acpEnd == 1)?;
                    self.phase.set(6);
                }
                _ => return Err(E_UNEXPECTED.into()),
            }
        }
        Ok(())
    }

    fn OnTextChange(
        &self,
        _: TEXT_STORE_TEXT_CHANGE_FLAGS,
        change: *const TS_TEXTCHANGE,
    ) -> Result<()> {
        check(self.phase.get() == 2)?;
        self.phase.set(3);
        unsafe {
            check((*change).acpNewEnd == 4)?;
            self.store.RequestLock(TS_LF_SYNC | TS_LF_READ.0)?.ok()
        }
    }
    fn OnSelectionChange(&self) -> Result<()> {
        Ok(())
    }
    fn OnLayoutChange(&self, _: TsLayoutCode, _: u32) -> Result<()> {
        Ok(())
    }
    fn OnStatusChange(&self, _: u32) -> Result<()> {
        Ok(())
    }
    fn OnAttrsChange(&self, _: i32, _: i32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnStartEditTransaction(&self) -> Result<()> {
        Ok(())
    }
    fn OnEndEditTransaction(&self) -> Result<()> {
        Ok(())
    }
}

#[test]
fn seeded_first_host_edit_after_a_service_changes_an_accented_base() -> Result<()> {
    fn after_service(
        edit: fn(&Store) -> Result<()>,
        expected: std::ops::Range<usize>,
    ) -> Result<()> {
        let store = Store::new(HWND::default(), field());
        let s = store.to_interface::<ITextStoreACP>();
        let phase = Rc::new(Cell::new(5));
        let sink: ITextStoreACPSink = Sink {
            store: s.clone(),
            phase: phase.clone(),
        }
        .into();
        unsafe {
            s.AdviseSink(&ITextStoreACPSink::IID, &sink, TS_AS_SEL_CHANGE)?;
            s.RequestLock(TS_LF_READWRITE.0)?.ok()?;
            s.UnadviseSink(&sink)?;
        }
        assert_eq!(phase.get(), 6);
        assert_eq!(store.selection(), 1..1);
        assert_eq!(store.take_edits().len(), 2);
        store.enable_history();
        edit(&store)?;
        let edits = store.take_edits();
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].replaced, expected);
        assert!(store.undo()?);
        assert_eq!(store.selection(), 1..1);
        store.navigate(Motion::SelectAll, false)?;
        assert_eq!(store.selected_text()?, "e\u{301}b");
        Ok(())
    }
    after_service(|store| store.insert("x"), 2..2)?;
    after_service(|store| store.delete(false), 0..2)?;
    after_service(|store| store.delete(true), 0..2)?;
    after_service(|store| store.delete_word(false), 0..2)?;
    after_service(|store| store.delete_word(true), 0..3)
}

#[test]
fn seeded_reentrant_write_waits_for_read_unlock() -> Result<()> {
    let store = Store::new(HWND::default(), field().with_limit(4));
    let s = store.to_interface::<ITextStoreACP>();
    let phase = Rc::new(Cell::new(0));
    let sink: ITextStoreACPSink = Sink {
        store: s.clone(),
        phase: phase.clone(),
    }
    .into();
    unsafe {
        s.AdviseSink(
            &ITextStoreACPSink::IID,
            &sink,
            TS_AS_TEXT_CHANGE | TS_AS_SEL_CHANGE,
        )?;
        assert_eq!(s.GetEndACP().unwrap_err().code(), TS_E_NOLOCK);
        s.RequestLock(TS_LF_READ.0)?.ok()?;
        assert_eq!(phase.get(), 2);
        store.insert("!")?;
        assert_eq!(phase.get(), 4);
        assert_eq!(store.take_edits().len(), 4);
        s.UnadviseSink(&sink)?;
    }
    Ok(())
}

#[implement(ITfCompositionSink)]
struct Composition;

impl ITfCompositionSink_Impl for Composition_Impl {
    fn OnCompositionTerminated(&self, _: u32, _: windows_core::Ref<ITfComposition>) -> Result<()> {
        Ok(())
    }
}

#[implement(ITfEditSession)]
struct Session {
    context: ITfContext,
    store: windows_core::ComObject<Store>,
    read_back: Rc<Cell<bool>>,
    geometry: bool,
}

impl ITfEditSession_Impl for Session_Impl {
    fn DoEditSession(&self, cookie: u32) -> Result<()> {
        unsafe {
            check(self.store.set_value("x").err().map(|e| e.code()) == Some(TS_E_SYNCHRONOUS))?;
            let range = self.context.GetStart(cookie)?;
            let hint = self.context.GetAppProperty(&GUID_PROP_INPUTSCOPE)?;
            let attr = hint.GetValue(cookie, &range)?;
            check(read_scope(IUnknown::try_from(&attr)?)? == IS_DEFAULT)?;
            if self.geometry {
                let view = self.context.GetActiveView()?;
                let bounds = view.GetScreenExt()?;
                let mut moved = 0;
                range.ShiftEnd(cookie, 1, &mut moved, std::ptr::null())?;
                let mut rect = RECT::default();
                let mut clipped = BOOL::default();
                view.GetTextExt(cookie, &range, &mut rect, &mut clipped)?;
                check(
                    moved == 1
                        && !clipped.as_bool()
                        && rect.right > rect.left
                        && rect.left >= bounds.left
                        && rect.bottom <= bounds.bottom,
                )?;
                let point = POINT {
                    x: rect.left + 1,
                    y: (rect.top + rect.bottom) / 2,
                };
                let hit: ITfRangeACP = view.GetRangeFromPoint(cookie, &point, 0)?.cast()?;
                let (mut start, mut length) = (-1, -1);
                hit.GetExtent(&mut start, &mut length)?;
                return check(start == 0);
            }
            let owner: ITfContextComposition = self.context.cast()?;
            let sink: ITfCompositionSink = Composition.into();
            let composition = owner.StartComposition(cookie, &range, &sink)?;
            range.SetText(cookie, 0, &[0x6771, 0x4eac])?;
            check(self.store.value()?.starts_with("東京"))?;
            let service: ITfInsertAtSelection = self.context.cast()?;
            let query = |units| service.InsertTextAtSelection(cookie, TF_IAS_QUERYONLY, units);
            query(&[0xd83e, 0xdd8a])?;
            check(query(&[13]).is_err())?;
            composition.EndComposition(cookie)?;
            let mut out = [0; 2];
            let mut read = 0;
            range.GetText(cookie, 0, &mut out, &mut read)?;
            self.read_back.set(read == 2 && out == [0x6771, 0x4eac]);
            // The Windows picker sends a final selection after EndComposition.
            range.Collapse(cookie, TF_ANCHOR_END)?;
            let at = TF_SELECTION {
                range: ManuallyDrop::new(Some(range)),
                style: TF_SELECTIONSTYLE {
                    ase: TF_AE_END,
                    ..Default::default()
                },
            };
            let result = self.context.SetSelection(cookie, std::slice::from_ref(&at));
            drop(ManuallyDrop::into_inner(at.range));
            result?;
        }
        Ok(())
    }
}

#[path = "../src/tsf/line/device.rs"]
mod device;

#[test]
fn seeded_failed_field_draw_retries_only_after_a_good_frame() {
    let mut device = device::Device::default();
    let first = device.acquire(|| Some(1));
    let other_field = device.acquire(|| panic!("duplicate target"));
    assert!(first.ptr_eq(&other_field));
    assert!(device.finish(&first, true));
    assert!(!device.finish(&first, false));
    assert!(other_field.upgrade().is_none());
    let replacement = device.acquire(|| Some(2));
    assert_eq!(device.current(), Some(&2));
    assert!(!device.finish(&replacement, false));
    assert!(replacement.upgrade().is_none());
    assert!(device.acquire(|| panic!("retry loop")).upgrade().is_none());

    device.display_changed();
    assert!(device.acquire(|| None).upgrade().is_none());
    assert!(device.acquire(|| panic!("retry loop")).upgrade().is_none());
    device.session_changed(true);
    let retired = device.acquire(|| Some(3));
    let drawing = retired.upgrade().unwrap();
    device.session_changed(false);
    device.display_changed();
    assert!(device
        .acquire(|| panic!("disconnected"))
        .upgrade()
        .is_none());
    device.session_changed(true);
    let live = device.acquire(|| Some(4));
    assert!(!device.finish(&retired, true));
    assert!(!device.finish(&retired, false));
    assert!(device.finish(&live, true));
    drop(drawing);
    assert!(retired.upgrade().is_none());
    device.display_changed();
    assert!(live.upgrade().is_none());
}

#[path = "../src/tsf/line/caret.rs"]
mod caret;

unsafe fn seeded_caret_waits_for_the_copy(hwnd: HWND) -> Result<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let _ = SetFocus(Some(hwnd));
    assert_eq!(GetFocus(), hwnd);
    let first = RECT {
        left: 10,
        top: 8,
        right: 11,
        bottom: 29,
    };
    let next = RECT {
        left: 21,
        right: 22,
        ..first
    };
    caret::paint(hwnd, Some(first), || Ok(()))?;
    assert_eq!(caret::owned(hwnd)?, Some(first));
    let failed = caret::paint(hwnd, Some(next), || {
        assert_eq!(caret::owned(hwnd)?, Some(first), "moved before copying ink");
        Err(E_FAIL.into())
    });
    assert_eq!(failed.unwrap_err().code(), E_FAIL);
    assert_eq!(caret::owned(hwnd)?, None);

    caret::paint(hwnd, Some(next), || {
        assert_eq!(caret::owned(hwnd)?, None);
        Ok(())
    })?;
    assert_eq!(caret::owned(hwnd)?, Some(next));
    caret::paint(hwnd, Some(first), || {
        assert_eq!(caret::owned(hwnd)?, Some(next));
        Ok(())
    })?;
    assert_eq!(caret::owned(hwnd)?, Some(first));
    let tall = RECT {
        bottom: 37,
        ..first
    };
    caret::paint(hwnd, Some(tall), || {
        assert_eq!(caret::owned(hwnd)?, None);
        Ok(())
    })?;
    assert_eq!(caret::owned(hwnd)?, Some(tall));
    caret::paint(hwnd, None, || Ok(()))?;
    assert_eq!(caret::owned(hwnd)?, None);

    caret::paint(hwnd, Some(first), || Ok(()))?;
    caret::paint(hwnd, Some(next), || {
        let _ = SetFocus(None);
        assert_ne!(GetFocus(), hwnd);
        Ok(())
    })?;
    assert_eq!(caret::owned(hwnd)?, None);
    let _ = SetFocus(Some(hwnd));
    assert_eq!(GetFocus(), hwnd);
    Ok(())
}

#[test]
#[ignore = "requires an interactive Windows session with TSF"]
fn windows_text_services_edit_and_read_the_same_store() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("Exact field"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            400,
            100,
            None,
            None,
            None,
            None,
        )?;
        {
            let store = Store::new(hwnd, field());
            let binding = Binding::focus(&store)?;
            let context = binding.context();
            let read_back = Rc::new(Cell::new(false));
            let session: ITfEditSession = Session {
                context: context.clone(),
                store: store.clone(),
                read_back: read_back.clone(),
                geometry: false,
            }
            .into();
            let write = || {
                context
                    .RequestEditSession(binding.client(), &session, TF_ES_SYNC | TF_ES_READWRITE)?
                    .ok()
            };
            assert!(!binding.character(0xd83e)?);
            store.set_limit(2);
            write()?;
            assert!(read_back.replace(false));
            assert_eq!(store.selection(), 0..0);
            let rejected = store.take_edits();
            assert_eq!(rejected.len(), 2);
            assert!(rejected[0].composing);
            assert!(!rejected[1].composing);
            assert_eq!(rejected[1].replaced, 0..2);
            assert!(rejected[1].inserted.is_empty());
            store.set_limit(4);
            assert!(!binding.character(0xdd8a)?);
            write()?;
            assert_eq!(store.selection(), 2..2);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            seeded_caret_waits_for_the_copy(hwnd)?;
            let line = Line::new()?;
            line.paint(
                &store,
                RECT {
                    left: 10,
                    top: 8,
                    right: 350,
                    bottom: 42,
                },
                96,
            )?;
            let geometry: ITfEditSession = Session {
                context: context.clone(),
                store: store.clone(),
                read_back: read_back.clone(),
                geometry: true,
            }
            .into();
            context
                .RequestEditSession(binding.client(), &geometry, TF_ES_SYNC | TF_ES_READ)?
                .ok()?;
            let screen = context.GetActiveView()?.GetScreenExt()?;
            let point = Motion::ScreenPoint(POINT {
                x: screen.left + 1,
                y: screen.top + 6,
            });
            store.navigate(point, false)?;
            store.invalidate_layout();
            assert_eq!(
                store.navigate(point, false).unwrap_err().code(),
                TS_E_NOLAYOUT
            );
            drop(binding);
            assert!(read_back.get());
            let edits = store.take_edits();
            assert_eq!(edits.len(), 1);
            assert_eq!(edits[0].inserted, "東京");
            assert!(edits[0].composing);
            store.set_limit(5);
            store.insert("!")?;
            let plain = store.take_edits();
            assert_eq!(plain.len(), 1);
            assert!(!plain[0].composing);
            assert_eq!(plain[0].replaced, 0..0);
        }
        DestroyWindow(hwnd)?;
        CoUninitialize();
    }
    Ok(())
}

#[test]
fn seeded_text_search_checks_each_start_once_in_bounded_blocks() -> Result<()> {
    let text = "e\u{301}🦊ab\n".repeat(8192);
    let units: Vec<_> = text.encode_utf16().collect();
    let store = Store::multiline(HWND::default(), field().projection(&text).unwrap());
    let at = 4..units.len() - 1;
    assert!(store
        .span_find(at.clone(), 0, false, |_| unreachable!())
        .is_err());
    for width in [1, 7, 4096, 5000, at.len(), at.len() + 1] {
        for backward in [false, true] {
            let mut left = at.start..(at.end + 1 - width);
            let found = store.span_find(at.clone(), width, backward, |block| {
                let count = block.len() + 1 - width;
                assert!((1..=4096.max(width)).contains(&count));
                let start = if backward {
                    left.end -= count;
                    left.end
                } else {
                    left.start += count;
                    left.start - count
                };
                assert_eq!(block, &units[start..start + block.len()]);
                None
            })?;
            assert_eq!(found, None);
            assert_eq!(left.start, left.end);
        }
    }
    for backward in [false, true] {
        let mut calls = 0;
        let found = store.span_find(at.clone(), 3, backward, |block| {
            calls += 1;
            Some(if backward { block.len() - 3 } else { 0 })
        })?;
        let start = if backward { at.end - 3 } else { at.start };
        assert_eq!(found, Some(start..start + 3));
        assert_eq!(calls, 1);
    }
    Ok(())
}

#[test]
fn seeded_live_ranges_follow_edits_at_both_edges() -> Result<()> {
    use exact_windows_editor::tsf::SpanUnit;
    let store = Store::new(HWND::default(), field());
    store.enable_history();
    let full = store.track(None)?;
    let a = store.track(Some(0..1))?;
    let b = store.track(Some(1..2))?;
    let caret = store.track(Some(1..1))?;
    store.select_span(1..1)?;
    store.insert("🦊")?;
    assert_eq!(a.range(), 0..1);
    assert_eq!(b.range(), 3..4);
    assert_eq!(caret.range(), 3..3);
    assert_eq!(full.range(), 0..4);
    assert!(store.span_text(1..4, 1)?.is_empty());
    assert_eq!(store.span_text(1..4, 2)?, [0xd83e, 0xdd8a]);
    assert!(store.track(Some(2..3)).is_err());
    assert!(store.span_text(0..4, -2).is_err());
    assert!(store.undo()?);
    assert_eq!(caret.range(), 1..1);
    assert_eq!(b.range(), 1..2);
    assert_eq!(full.range(), 0..2);
    store.set_value("日")?;
    assert_eq!(caret.range(), 1..1);
    assert_eq!(full.range(), 0..1);
    store.set_value("")?;
    assert!(full.range().is_empty());
    store.insert("x")?;
    assert_eq!(full.range(), 0..1);

    let mut doc = field();
    doc.replace(0..2, "e\u{301}\r\n🦊\n").unwrap();
    let notes = Store::multiline(HWND::default(), doc);
    for (a, b) in [(0, 2), (2, 4), (4, 6), (6, 7)] {
        assert_eq!(notes.span_step(a, SpanUnit::Character, true)?, b);
        assert_eq!(notes.span_step(b, SpanUnit::Character, false)?, a);
    }
    for (a, b) in [(0, 4), (4, 7)] {
        assert_eq!(notes.span_step(a, SpanUnit::Paragraph, true)?, b);
        assert_eq!(notes.span_step(b, SpanUnit::Paragraph, false)?, a);
    }
    Ok(())
}

#[test]
fn seeded_character_walk_stops_on_a_whole_grapheme() -> Result<()> {
    let mut doc = field();
    doc.replace(0..2, "a\u{301}👩🏽‍🚀\r\n🇯🇵🇺🇦किz").unwrap();
    let notes = Store::multiline(HWND::default(), doc);
    let stops = [0, 2, 9, 11, 15, 19, 21, 22];
    for (i, &at) in stops.iter().enumerate() {
        for count in [i32::MIN, -3, -1, 0, 1, 4, i32::MAX] {
            for expand in [false, true] {
                let last = stops.len() - 1 - usize::from(expand);
                if i > last {
                    continue;
                }
                let j = i.saturating_add_signed(count as isize).min(last);
                assert_eq!(
                    notes.span_characters(at, count, expand)?,
                    (stops[j], j as i32 - i as i32)
                );
            }
        }
    }
    assert_eq!(notes.span_characters(1, 2, false)?, (9, 2));
    assert_eq!(notes.span_characters(10, -2, false)?, (2, -2));
    assert!(notes.span_characters(3, 2, false).is_err());

    let mut flags = field();
    flags.replace(0..2, &"🇯🇵".repeat(2048)).unwrap();
    let flags = Store::multiline(HWND::default(), flags);
    assert_eq!(flags.span_characters(8192, -2, false)?, (8184, -2));
    assert_eq!(flags.span_characters(8192, i32::MIN, false)?, (0, -2048));
    Ok(())
}
