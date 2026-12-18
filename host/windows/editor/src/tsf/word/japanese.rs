use std::ops::Range;
use windows::Data::Text::{IWordsSegmenterFactory, WordsSegmenter};
use windows::Win32::UI::TextServices::TS_E_SYNCHRONOUS;
use windows_core::{factory, Interface, Result, Type, HSTRING};

// The projected constructor caches the factory across OLE shutdown.
// A later window can run on a new thread after that apartment is gone.
pub(super) fn segmenter(language: &str) -> Result<WordsSegmenter> {
    let factory = factory::<WordsSegmenter, IWordsSegmenterFactory>()?;
    let tag = HSTRING::from(language);
    let mut result = std::ptr::null_mut();
    // CreateWithLanguage borrows the HSTRING handle for the call and
    // transfers one reference to the returned segmenter on success.
    unsafe {
        (factory.vtable().CreateWithLanguage)(
            factory.as_raw(),
            std::mem::transmute_copy(&tag),
            &mut result,
        )
        .ok()?;
        WordsSegmenter::from_abi(result)
    }
}

pub(super) fn kana(u: &u16) -> bool {
    matches!(*u, 0x3041..=0x3096 | 0x30a1..=0x30fa | 0xff66..=0xff9d)
}

// Windows' Japanese dictionary can keep spans together that ICU divides.
// Only merge within a token containing kana, never across punctuation or
// between adjacent words in a different script.
pub(super) fn spans(segmenter: &WordsSegmenter, text: &[u16]) -> Result<Vec<Range<usize>>> {
    if segmenter.ResolvedLanguage()? == "und" {
        return Ok(Vec::new());
    }
    let tokens = segmenter.GetTokens(&HSTRING::from_wide(text))?;
    let mut spans = Vec::new();
    for i in 0..tokens.Size()? {
        let token = tokens.GetAt(i)?.SourceTextSegment()?;
        let start = token.StartPosition as usize;
        let end = start + token.Length as usize;
        if text.get(start..end).is_some_and(|s| s.iter().any(kana)) {
            spans.push(start..end);
        }
    }
    Ok(spans)
}

// Opening, using and releasing a WinRT object can each dispatch a message.
pub(super) fn checked<S: PartialEq, R>(
    state: impl Fn() -> Option<S>,
    call: impl FnOnce() -> R,
) -> Result<R> {
    let before = state().ok_or(TS_E_SYNCHRONOUS)?;
    let result = call();
    if state() != Some(before) {
        return Err(TS_E_SYNCHRONOUS.into());
    }
    Ok(result)
}

pub(super) fn release<T, S: PartialEq>(
    item: Option<T>,
    state: impl Fn() -> Option<S>,
) -> Result<()> {
    if let Some(item) = item {
        checked(state, || drop(item))?;
    }
    Ok(())
}

// A failed lookup may have disconnected the object. Only put it back
// after a successful call, so the next line can retry from scratch.
pub(super) fn lookup<T, R>(
    slot: &mut Option<T>,
    open: impl FnOnce() -> Result<T>,
    read: impl FnOnce(&T) -> Result<R>,
) -> Result<R> {
    let item = match slot.take() {
        Some(item) => item,
        None => open()?,
    };
    let result = read(&item)?;
    *slot = Some(item);
    Ok(result)
}
