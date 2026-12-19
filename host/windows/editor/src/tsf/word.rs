//! Use the combined Windows ICU library. Close each break iterator
//! before its UTF-16 buffer can move or be dropped.
use super::{position, Document, Store};
use std::{ffi::c_void, ops::Range, rc::Rc};
use windows::Win32::{Foundation::E_FAIL, UI::TextServices::TS_E_SYNCHRONOUS};
use windows_core::{link, Result};

mod japanese;
use japanese::Rules;

const UBRK_WORD: i32 = 1;
const RADIUS: usize = 2048;
const LOCAL_STEPS: usize = 256;
const LF: u16 = b'\n' as u16;
link!("icu.dll" "C" fn ubrk_open(kind: i32, locale: *const u8, text: *const u16, len: i32, status: *mut i32) -> *mut c_void);
link!("icu.dll" "C" fn ubrk_preceding(iter: *mut c_void, offset: i32) -> i32);
link!("icu.dll" "C" fn ubrk_next(iter: *mut c_void) -> i32);
link!("icu.dll" "C" fn ubrk_close(iter: *mut c_void));
link!("icu.dll" "C" fn u_ispunct(c: i32) -> i8);

struct Iter(*mut c_void);

impl Drop for Iter {
    fn drop(&mut self) {
        unsafe { ubrk_close(self.0) }
    }
}

impl Document {
    fn word_line(&self, caret: usize) -> Result<(usize, Vec<u16>)> {
        let ch = self.chars(&(caret..caret)).map_err(position)?.start;
        let line = self.text.char_to_line(ch);
        let first = self.text.line_to_char(line);
        let base = self.text.char_to_utf16_cu(first);
        let line = super::viewport::content(self.text.line(line));
        Ok((base, Self::word_text(line)))
    }

    fn word_text(line: ropey::RopeSlice<'_>) -> Vec<u16> {
        let mut text = Vec::with_capacity(line.len_utf16_cu());
        // Replace individual UTF-16 units so ICU returns document offsets.
        // Break inside numbers and identifiers, preserving punctuation width.
        // Give thin spaces and related gaps the same stops as zero-width space.
        let normalize = |unit| match unit {
            0x002c | 0x002e | 0x005f | 0x00b7 | 0x060c | 0x066b | 0x066c => u16::from(b'!'),
            0xff0c | 0xff0e | 0xff1b | 0xff3f => 0xff01,
            0x1680 | 0x2000..=0x200a | 0x202f | 0x205f => 0x200b,
            _ => unit,
        };
        for chunk in line.chunks() {
            if chunk.is_ascii() {
                text.extend(chunk.bytes().map(u16::from).map(normalize));
            } else {
                text.extend(chunk.encode_utf16().map(normalize));
            }
        }
        text
    }

    // From a line start, take only whole lines on the requested side.
    fn word_block(
        &self,
        point: usize,
        forward: bool,
        rules: Option<&Rules>,
        count: usize,
    ) -> Option<(usize, Vec<u16>)> {
        let ch = self.text.utf16_cu_to_char(point);
        if ch > 0 && self.text.char(ch - 1) != '\n' {
            return None;
        }
        let chars = self.text.chars_at(ch);
        let outward = if forward { chars } else { chars.reversed() };
        let n = japanese::prefix(outward, rules, count);
        let range = if forward {
            ch..self.text.line_to_char(self.text.char_to_line(ch + n))
        } else if n == ch {
            0..ch
        } else {
            self.text
                .line_to_char(self.text.char_to_line(ch - n - 1) + 1)..ch
        };
        (!range.is_empty()).then(|| {
            let base = self.text.char_to_utf16_cu(range.start);
            (base, Self::word_text(self.text.slice(range)))
        })
    }

    fn icu(&self, base: usize, text: &[u16], caret: usize, local: bool) -> Result<Vec<usize>> {
        if text.is_empty() {
            return Ok(vec![base]);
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
        // Keep the entire line available to ICU. Start one boundary early
        // so grouping punctuation never depends on a guessed predecessor.
        let from = (caret - base).saturating_sub(RADIUS);
        let mut i = if local && from > 0 {
            usize::try_from(unsafe { ubrk_preceding(iter.0, from as i32) }).map_err(|_| E_FAIL)?
        } else {
            0
        };
        let first = self.text.utf16_cu_to_char(base);
        let ch = self.text.utf16_cu_to_char(base + i);
        let mut clusters = self.local_breaks(ch, first).peekable();
        let mut stops = Vec::new();
        // The first local boundary can lie inside a punctuation run.
        let mut previous = None;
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
                // Rich Edit groups copyright and registered signs with punctuation.
                // The Japanese middle dot stands alone.
                let blank = c.is_whitespace();
                let run = (!blank && !c.is_alphanumeric() && c != '・').then(|| {
                    let punct = c.is_ascii_punctuation()
                        || matches!(c, '©' | '®')
                        || unsafe { u_ispunct(c as i32) != 0 };
                    (punct, c == '\u{200b}')
                });
                // Wide punctuation starts a new run after narrow punctuation.
                // A line break (including CRLF) and the next line start are both stops.
                let wide = |unit| matches!(unit, 0x3001..=0x303f | 0xff01..=0xff65);
                let edge = i == 0
                    || (wide(text[i]) && !wide(text[i - 1]))
                    || text[i - 1] == LF
                    || matches!(c, '\n' | '\t')
                    || (c == '\r' && text.get(i + 1) == Some(&LF));
                if edge || (!blank && (run.is_none() || previous.is_some_and(|p| p != run))) {
                    stops.push(at);
                    if local && at >= caret + RADIUS {
                        return Ok(stops);
                    }
                }
                previous = Some(run);
            }
            let end = unsafe { ubrk_next(iter.0) };
            if end <= i as i32 || end > text.len() as i32 {
                return Err(E_FAIL.into());
            }
            i = end as usize;
        }
        stops.push(base + text.len());
        Ok(stops)
    }
}

pub(super) struct Words {
    revision: u64,
    valid: Range<usize>,
    stops: Rc<[usize]>,
}

impl Store {
    fn word_state(&self) -> Option<impl PartialEq> {
        let doc = self.document.try_borrow().ok()?;
        (self.lock.get() == 0).then(|| {
            (
                doc.revision(),
                doc.selection(),
                doc.composition(),
                self.style.get(),
                self.trailing.get(),
            )
        })
    }

    fn stops(
        &self,
        point: usize,
        count: usize,
        forward: bool,
        dictionary: &mut Option<Rules>,
    ) -> Result<Rc<[usize]>> {
        let doc = self.document.borrow();
        let revision = doc.revision();
        let cached = self.words.borrow().as_ref().and_then(|words| {
            (words.revision == revision && words.valid.contains(&point))
                .then(|| words.stops.clone())
        });
        // At the start of a cached line all its stops lie to the right.
        let neutral = matches!(dictionary, Some(Rules::Neutral));
        if (count > LOCAL_STEPS || neutral)
            && doc.text.len_lines() > 1
            && cached.as_ref().is_none_or(|s| !forward && s[0] == point)
        {
            if let Some((base, text)) = doc.word_block(point, forward, dictionary.as_ref(), count) {
                return Ok(doc.icu(base, &text, point, false)?.into());
            }
        }
        if let Some(stops) = cached {
            return Ok(stops);
        }
        self.words.take();
        let (base, text) = doc.word_line(point)?;
        // Test the whole buffer with bitwise OR so the compiler can
        // check several units at once on lines without kana.
        let kana = text.iter().fold(false, |seen, u| seen | japanese::kana(u));
        let local = !kana && count <= LOCAL_STEPS && text.len() > 2 * RADIUS;
        let mut stops = doc.icu(base, &text, point, local)?;
        // A long word or punctuation run can cover the whole lookbehind.
        if local && stops[0] != base && stops[0] >= point {
            stops = doc.icu(base, &text, point, false)?;
        }
        if kana && !neutral {
            drop(doc);
            let read = |rules: &Rules| japanese::spans(rules, &text);
            let lookup = || japanese::lookup(dictionary, || japanese::segmenter("ja-JP"), read);
            let Ok(spans) = japanese::checked(|| self.word_state(), lookup)? else {
                return Ok(stops.into());
            };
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
            // At an interior limit the next key may need the other side.
            let mut start = stops[0];
            let mut end = stops[stops.len() - 1];
            start += usize::from(start != base);
            end += usize::from(end == base + text.len());
            self.words.replace(Some(Words {
                revision,
                valid: start..end,
                stops: stops.clone(),
            }));
        }
        Ok(stops)
    }

    pub(super) fn word_steps(&self, point: usize, forward: bool, steps: usize) -> Result<usize> {
        let count = i32::try_from(steps).map_err(|_| E_FAIL)?;
        self.span_words(point, if forward { count } else { -count }, false)
            .map(|(at, _)| at)
    }

    /// An expanded range needs a word at the destination. An endpoint
    /// can also land just past the last word.
    pub fn span_words(&self, mut point: usize, count: i32, expand: bool) -> Result<(usize, i32)> {
        let doc = self.document.try_borrow().map_err(|_| TS_E_SYNCHRONOUS)?;
        doc.chars(&(point..point)).map_err(position)?;
        let limit = doc.units();
        drop(doc);
        let forward = count > 0;
        let total = count.unsigned_abs() as usize;
        let mut remaining = total;
        let mut dictionary = None;
        let edge = if forward { limit } else { 0 };
        while remaining > 0 && point != edge {
            let stops = self.stops(point, remaining, forward, &mut dictionary)?;
            let mut targets = if forward {
                &stops[stops.partition_point(|&x| x <= point)..]
            } else {
                &stops[..stops.partition_point(|&x| x < point)]
            };
            if forward && expand && targets.last() == Some(&limit) {
                targets = &targets[..targets.len() - 1];
                if targets.is_empty() {
                    break;
                }
            }
            if targets.is_empty() {
                let doc = self.document.borrow();
                let next = doc.adjacent(point, forward).map_err(position)?;
                if next == point || (expand && forward && next == limit) {
                    break;
                }
                point = next;
                remaining -= 1;
            } else {
                let steps = remaining.min(targets.len());
                point = if forward {
                    targets[steps - 1]
                } else {
                    targets[targets.len() - steps]
                };
                remaining -= steps;
            }
        }
        japanese::release(dictionary, || self.word_state())?;
        Ok((point, (total - remaining) as i32 * count.signum()))
    }

    pub(super) fn word_at(&self, point: usize) -> Result<Range<usize>> {
        let mut dictionary = None;
        let stops = self.stops(point, 1, true, &mut dictionary)?;
        japanese::release(dictionary, || self.word_state())?;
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
