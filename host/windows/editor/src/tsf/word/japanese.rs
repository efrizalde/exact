use std::ops::Range;
use windows::Data::Text::{IWordsSegmenterFactory, WordsSegmenter};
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
