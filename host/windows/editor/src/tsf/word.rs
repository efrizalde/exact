//! Use the combined Windows ICU library. A break iterator borrows one hard
//! line and is closed before its UTF-16 buffer can move or be dropped.
use super::{position, Document, Store};
use std::{ffi::c_void, ops::Range, rc::Rc};
use windows::{
    Data::Text::WordsSegmenter,
    Win32::{Foundation::E_FAIL, UI::TextServices::TS_E_SYNCHRONOUS},
};
use windows_core::{link, Result, HSTRING};

const UBRK_WORD: i32 = 1;
link!("icu.dll" "C" fn ubrk_open(kind: i32, locale: *const u8, text: *const u16, len: i32, status: *mut i32) -> *mut c_void);
link!("icu.dll" "C" fn ubrk_next(iter: *mut c_void) -> i32);
link!("icu.dll" "C" fn ubrk_close(iter: *mut c_void));

struct Iter(*mut c_void);

impl Drop for Iter {
    fn drop(&mut self) {
        unsafe { ubrk_close(self.0) }
    }
}

impl Document {
    fn icu(&self, caret: usize) -> Result<(Vec<usize>, Vec<u16>)> {
        let ch = self.chars(&(caret..caret)).map_err(position)?.start;
        let line = self.text.char_to_line(ch);
        let first = self.text.line_to_char(line);
        let base = self.text.char_to_utf16_cu(first);
        let mut text = Vec::new();
        for c in self.text.line(line).chars() {
            if c == '\n' {
                if text.last() == Some(&13) {
                    text.pop();
                }
                break;
            }
            // Rich Edit treats identifier and decimal separators as punctuation
            // even where ICU joins letters or digits on either side.
            let c = match c {
                '.' | ',' | '_' => '!',
                other => other,
            };
            text.extend_from_slice(c.encode_utf16(&mut [0; 2]));
        }
        let mut stops = vec![base];
        if text.is_empty() {
            return Ok((stops, text));
        }
        let mut status = 0;
        let raw = unsafe {
            ubrk_open(
                UBRK_WORD,
                c"".as_ptr().cast(),
                text.as_ptr(),
                text.len() as i32,
                &mut status,
            )
        };
        if raw.is_null() {
            return Err(E_FAIL.into());
        }
        let iter = Iter(raw);
        if status > 0 {
            return Err(E_FAIL.into());
        }
        let mut clusters = self.breaks(first).peekable();
        let mut previous = None;
        let mut i = 0;
        while i < text.len() {
            let at = base + i;
            while clusters.peek().is_some_and(|&p| p < at) {
                clusters.next();
            }
            if clusters.peek() == Some(&at) {
                let c = char::decode_utf16(text[i..].iter().copied())
                    .next()
                    .unwrap()
                    .map_err(|_| E_FAIL)?;
                let run = if c.is_alphanumeric() {
                    None
                } else {
                    Some(c.is_ascii_punctuation())
                };
                if i != 0 && !c.is_whitespace() && (run.is_none() || previous != run) {
                    stops.push(at);
                }
                previous = if c.is_whitespace() { None } else { run };
            }
            let end = unsafe { ubrk_next(iter.0) };
            if end <= i as i32 || end > text.len() as i32 {
                return Err(E_FAIL.into());
            }
            i = end as usize;
        }
        stops.push(base + text.len());
        drop(iter);
        Ok((stops, text))
    }
}

fn kana(u: &u16) -> bool {
    matches!(*u, 0x3041..=0x3096 | 0x30a1..=0x30fa | 0xff66..=0xff9d)
}

// Windows' Japanese dictionary can keep spans together that ICU divides.
// Only merge within a token containing kana, never across punctuation or
// between adjacent words in a different script.
fn japanese(text: &[u16]) -> Result<Vec<Range<usize>>> {
    let segmenter = WordsSegmenter::CreateWithLanguage(&HSTRING::from("ja-JP"))?;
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

pub(super) struct Words {
    revision: u64,
    stops: Rc<[usize]>,
}

impl Store {
    fn stops(&self, point: usize) -> Result<Rc<[usize]>> {
        let doc = self.document.borrow();
        let revision = doc.revision();
        if let Some(words) = self.words.borrow().as_ref() {
            let stops = &words.stops;
            if words.revision == revision && (stops[0]..=stops[stops.len() - 1]).contains(&point) {
                return Ok(stops.clone());
            }
        }
        self.words.take();
        let (mut stops, text) = doc.icu(point)?;
        if text.iter().any(kana) {
            let before = (revision, doc.selection(), self.style.get());
            drop(doc);
            let result = japanese(&text);
            let doc = self.document.borrow();
            if before != (doc.revision(), doc.selection(), self.style.get()) || self.lock.get() != 0
            {
                return Err(TS_E_SYNCHRONOUS.into());
            }
            let Ok(spans) = result else {
                return Ok(stops.into());
            };
            let base = stops[0];
            let mut spans = spans.into_iter().peekable();
            stops.retain(|&at| {
                let i = at - base;
                while spans.peek().is_some_and(|span| span.end <= i) {
                    spans.next();
                }
                spans.peek().is_none_or(|span| span.start >= i)
            });
        }
        let stops: Rc<[usize]> = stops.into();
        if stops.len() <= 65_536 {
            self.words.replace(Some(Words {
                revision,
                stops: stops.clone(),
            }));
        }
        Ok(stops)
    }

    pub(super) fn word(&self, point: usize, forward: bool) -> Result<usize> {
        self.word_steps(point, forward, 1)
    }

    pub(super) fn word_steps(
        &self,
        mut point: usize,
        forward: bool,
        mut remaining: usize,
    ) -> Result<usize> {
        while remaining > 0 {
            let stops = self.stops(point)?;
            let (start, available) = if forward {
                let first = stops.partition_point(|&x| x <= point);
                (first, stops.len() - first)
            } else {
                let end = stops.partition_point(|&x| x < point);
                (end, end)
            };
            if available == 0 {
                let next = self
                    .document
                    .borrow()
                    .adjacent(point, forward)
                    .map_err(position)?;
                if next == point {
                    break;
                }
                point = next;
                remaining -= 1;
            } else {
                let steps = remaining.min(available);
                point = stops[if forward {
                    start + steps - 1
                } else {
                    start - steps
                }];
                remaining -= steps;
            }
        }
        Ok(point)
    }

    pub(super) fn word_at(&self, point: usize) -> Result<Range<usize>> {
        let stops = self.stops(point)?;
        let end = stops
            .partition_point(|&at| at <= point)
            .min(stops.len() - 1);
        Ok(stops[end.saturating_sub(1)]..stops[end])
    }

    pub fn delete_word(&self, forward: bool) -> Result<()> {
        self.delete_words(forward, 1)
    }

    pub fn delete_words(&self, forward: bool, count: u16) -> Result<()> {
        self.finish_appends()?;
        if self.lock.get() != 0 {
            return Err(TS_E_SYNCHRONOUS.into());
        }
        let (mut at, steps) = self.document.borrow().deletion_start(forward, count);
        if forward {
            at.end = self.word_steps(at.end, true, steps)?;
        } else {
            at.start = self.word_steps(at.start, false, steps)?;
        }
        self.host_edit(at, "", super::Kind::Atomic)
    }
}
