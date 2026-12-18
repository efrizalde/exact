//! Interned strings by id.
//!
//! Static and mapped plans borrow pre-validated UTF-8 spans directly from the
//! input bytes with compact checkpoints and zero per-lookup UTF-8 revalidation.
//! Owned plans keep the validated text together so looking up an id never scans
//! an owned string again. Later additions keep their ids.

use crate::{
    bytes::{from_utf8, Reader},
    PlanError,
};
use alloc::{borrow::ToOwned, boxed::Box, string::String, vec::Vec};

const STATIC_PAGE_SHIFT: usize = 13;

#[derive(Clone)]
struct StaticPool {
    /// Wire records `[len: u32 LE][utf8]` borrowed directly from the plan bytes.
    raw: &'static [u8],
    /// Exclusive byte end in `raw` of each record (`[len: u32 LE][utf8]`).
    ends: Box<[u32]>,
    /// Pre-validated zero-copy `&'static str` spans covering every string in `raw`.
    spans: Box<[&'static str]>,
    /// Start byte offset in `raw` of each span in `spans`.
    span_starts: Box<[u32]>,
    /// Last span index with `span_starts[i] <= page_start` for each 8 KiB page of `raw`.
    page_spans: Box<[u32]>,
}

impl StaticPool {
    fn decode(
        n: usize,
        r: &mut Reader<'_>,
        whole: &[u8],
        lent: &'static [u8],
    ) -> Result<Self, PlanError> {
        let start = whole.len() - r.remaining();
        let mut ends = Vec::with_capacity(r.reserve(n, 4));
        let mut spans: Vec<&'static str> = Vec::new();
        let mut span_starts: Vec<u32> = Vec::new();
        let mut span_start = 0usize;
        for _ in 0..n {
            let rec_start = whole.len() - r.remaining() - start;
            let len = match r.count() {
                Ok(len) => len,
                Err(err) => {
                    if rec_start > span_start
                        && from_utf8(&lent[start + span_start..start + rec_start]).is_err()
                    {
                        return Err(PlanError::BadUtf8);
                    }
                    return Err(err);
                }
            };
            if let Err(err) = r.bytes(len) {
                if rec_start > span_start
                    && from_utf8(&lent[start + span_start..start + rec_start]).is_err()
                {
                    return Err(PlanError::BadUtf8);
                }
                return Err(err);
            }
            let rec_end = whole.len() - r.remaining() - start;
            ends.push(u32::try_from(rec_end).map_err(|_| PlanError::BadCount(u32::MAX))?);
            // A 4-byte LE length with no high bit set is four ASCII bytes, so the
            // record stays inside the current valid UTF-8 span without breaking.
            if (len as u32) & 0x8080_8080 != 0 {
                if rec_start > span_start {
                    let s = from_utf8(&lent[start + span_start..start + rec_start])
                        .map_err(|_| PlanError::BadUtf8)?;
                    spans.push(s);
                    span_starts.push(span_start as u32);
                }
                let s = from_utf8(&lent[start + rec_start + 4..start + rec_end])
                    .map_err(|_| PlanError::BadUtf8)?;
                spans.push(s);
                span_starts.push((rec_start + 4) as u32);
                span_start = rec_end;
            }
        }
        let pool_end = whole.len() - r.remaining() - start;
        if pool_end > span_start {
            let s = from_utf8(&lent[start + span_start..start + pool_end])
                .map_err(|_| PlanError::BadUtf8)?;
            spans.push(s);
            span_starts.push(span_start as u32);
        }
        let page_spans = if spans.len() <= 1 {
            Box::new([])
        } else {
            let pages = (pool_end >> STATIC_PAGE_SHIFT) + 1;
            let mut dir = Vec::with_capacity(pages);
            let mut cur = 0usize;
            for p in 0..pages {
                let page_off = (p << STATIC_PAGE_SHIFT) as u32;
                while cur + 1 < span_starts.len() && span_starts[cur + 1] <= page_off {
                    cur += 1;
                }
                dir.push(cur as u32);
            }
            dir.into_boxed_slice()
        };
        Ok(StaticPool {
            raw: &lent[start..start + pool_end],
            ends: ends.into_boxed_slice(),
            spans: spans.into_boxed_slice(),
            span_starts: span_starts.into_boxed_slice(),
            page_spans,
        })
    }

    #[inline]
    fn slice_span(&self, text_start: usize, text_end: usize) -> Option<&'static str> {
        let base0 = self.span_starts[0] as usize;
        let s0 = self.spans[0];
        if text_start >= base0 && text_end <= base0 + s0.len() {
            return s0.get(text_start - base0..text_end - base0);
        }
        let p = text_start >> STATIC_PAGE_SHIFT;
        let lo = *self.page_spans.get(p)? as usize;
        let idx = if lo + 1 == self.spans.len() || text_start < self.span_starts[lo + 1] as usize {
            lo
        } else {
            let hi = self.page_spans.get(p + 1).map_or(self.spans.len(), |&v| {
                (v as usize + 1).min(self.spans.len())
            });
            let rel = self.span_starts[lo..hi].partition_point(|&off| off as usize <= text_start);
            lo + rel.checked_sub(1)?
        };
        let base = self.span_starts[idx] as usize;
        self.spans[idx].get(text_start - base..text_end - base)
    }

    #[inline]
    fn get(&self, id: usize) -> Option<&'static str> {
        let text_end = *self.ends.get(id)? as usize;
        let text_start = if id == 0 {
            4
        } else {
            self.ends[id - 1] as usize + 4
        };
        self.slice_span(text_start, text_end)
    }
}

#[derive(Clone, Default)]
enum Pool {
    #[default]
    Empty,
    /// Validated flat UTF-8 text without wire lengths.
    Text { text: Box<str>, ends: Vec<u32> },
    /// Pre-validated zero-copy spans sliced directly from static or mapped wire bytes.
    Static(Box<StaticPool>),
}

/// A plan's strings by id: the pool its bytes decoded to, then those interned since.
#[derive(Clone, Default)]
pub struct Strings {
    pool: Pool,
    /// Strings interned after the decode; their ids follow the pool's.
    extra: Vec<String>,
}

impl Strings {
    /// Decode the pool at `r`, which reads `whole`; `lent` is `whole` when it
    /// lives as long as the program, so the pool stays in it.
    #[cfg(test)]
    pub(crate) fn decode(
        r: &mut Reader<'_>,
        whole: &[u8],
        lent: Option<&'static [u8]>,
    ) -> Result<Self, PlanError> {
        let n = r.count()?;
        Self::decode_count(n, r, whole, lent)
    }

    /// Decode a non-empty string pool signaled by `pool_mask` bit 0 in Format-7.
    pub(crate) fn decode_nonempty(
        r: &mut Reader<'_>,
        whole: &[u8],
        lent: Option<&'static [u8]>,
    ) -> Result<Self, PlanError> {
        let n = r.count()?;
        if n == 0 {
            return Err(PlanError::BadCount(0));
        }
        Self::decode_count(n, r, whole, lent)
    }

    fn decode_count(
        n: usize,
        r: &mut Reader<'_>,
        whole: &[u8],
        lent: Option<&'static [u8]>,
    ) -> Result<Self, PlanError> {
        if n == 0 {
            return Ok(Strings::default());
        }
        if let Some(bytes) = lent {
            let static_pool = StaticPool::decode(n, r, whole, bytes)?;
            return Ok(Strings {
                pool: Pool::Static(Box::new(static_pool)),
                extra: Vec::new(),
            });
        }
        // Count only complete records. The consuming pass must report an
        // earlier UTF-8 error before any later malformed length.
        let mut total = 0usize;
        {
            let mut scan = r.clone();
            for _ in 0..n {
                let Ok(len) = scan.count() else { break };
                if scan.bytes(len).is_err() {
                    break;
                }
                total += len;
            }
        }
        let mut ends = Vec::with_capacity(r.reserve(n, 4));
        let mut text = String::with_capacity(total);
        for _ in 0..n {
            let word = r.str()?;
            text.push_str(word);
            ends.push(u32::try_from(text.len()).map_err(|_| PlanError::BadCount(u32::MAX))?);
        }
        Ok(Strings {
            pool: Pool::Text {
                text: text.into_boxed_str(),
                ends,
            },
            extra: Vec::new(),
        })
    }

    #[inline]
    fn pooled_len(&self) -> usize {
        match &self.pool {
            Pool::Empty => 0,
            Pool::Text { ends, .. } => ends.len(),
            Pool::Static(pool) => pool.ends.len(),
        }
    }

    /// How many strings have ids.
    #[inline]
    pub fn len(&self) -> usize {
        self.pooled_len() + self.extra.len()
    }

    /// Whether none has.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The string with id `id`, if there is one.
    #[inline]
    pub fn get(&self, id: usize) -> Option<&str> {
        match &self.pool {
            Pool::Empty => self.extra.get(id).map(String::as_str),
            Pool::Text { text, ends } => match ends.get(id) {
                Some(&end) => {
                    let start = if id == 0 { 0 } else { ends[id - 1] as usize };
                    text.get(start..end as usize)
                }
                None => self.extra.get(id - ends.len()).map(String::as_str),
            },
            Pool::Static(pool) => match pool.get(id) {
                Some(s) => Some(s),
                None => self.extra.get(id - pool.ends.len()).map(String::as_str),
            },
        }
    }

    /// Every string, by id.
    pub fn iter(&self) -> StringsIter<'_> {
        StringsIter {
            strings: self,
            front: 0,
            back: self.len(),
        }
    }

    /// Intern `s` with the next id, `len()` before the call.
    pub fn push(&mut self, s: impl Into<String>) {
        self.extra.push(s.into());
    }

    /// Intern each, with the ids from `len()` on.
    pub fn extend<I: IntoIterator<Item = String>>(&mut self, strings: I) {
        self.extra.extend(strings);
    }

    /// Replace the string with id `id`.
    pub fn set(&mut self, id: usize, s: impl Into<String>) {
        let pooled = self.pooled_len();
        if id < pooled {
            // A pooled string moves out of the pool: the ids after it stay.
            let mut all = Vec::with_capacity(self.len());
            for i in 0..pooled {
                all.push(self[i].to_owned());
            }
            all.append(&mut self.extra);
            self.pool = Pool::Empty;
            self.extra = all;
        }
        let offset = self.pooled_len();
        self.extra[id - offset] = s.into();
    }

    /// Which plan's strings these are, for a cache keyed by the plan: the
    /// address of their backing storage or offset table.
    pub fn identity(&self) -> usize {
        match &self.pool {
            Pool::Empty => self.extra.as_ptr() as usize,
            Pool::Static(pool) => pool.raw.as_ptr() as usize,
            // Even a nonempty pool may consist entirely of empty strings.
            Pool::Text { ends, .. } => ends.as_ptr() as usize,
        }
    }

    /// Whether the decoded pool borrows permanent static/mapped bytes.
    #[doc(hidden)]
    pub fn is_lent(&self) -> bool {
        matches!(self.pool, Pool::Static(_))
    }
}

/// Iterator over [`Strings`] by id.
pub struct StringsIter<'a> {
    strings: &'a Strings,
    front: usize,
    back: usize,
}

impl<'a> Iterator for StringsIter<'a> {
    type Item = &'a str;

    #[inline]
    fn next(&mut self) -> Option<&'a str> {
        if self.front >= self.back {
            return None;
        }
        let id = self.front;
        self.front += 1;
        Some(&self.strings[id])
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.back - self.front;
        (len, Some(len))
    }
}

impl<'a> DoubleEndedIterator for StringsIter<'a> {
    #[inline]
    fn next_back(&mut self) -> Option<&'a str> {
        if self.front >= self.back {
            return None;
        }
        self.back -= 1;
        Some(&self.strings[self.back])
    }
}

impl ExactSizeIterator for StringsIter<'_> {}

impl core::ops::Index<usize> for Strings {
    type Output = str;
    fn index(&self, id: usize) -> &str {
        self.get(id)
            .unwrap_or_else(|| panic!("string id {id} of {}", self.len()))
    }
}

impl<'a> IntoIterator for &'a Strings {
    type Item = &'a str;
    type IntoIter = StringsIter<'a>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl core::fmt::Debug for Strings {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl PartialEq for Strings {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytes::Writer;
    use alloc::{format, string::ToString};

    fn encoded(strings: &[&str]) -> Vec<u8> {
        let mut w = Writer::default();
        w.u32(strings.len() as u32);
        for s in strings {
            w.string(s);
        }
        w.u32(7);
        w.into_vec()
    }

    #[test]
    fn decoded_strings_read_in_place_and_extend() {
        let bytes = encoded(&["", "a", "héllo", "b"]);
        let mut r = Reader::new(&bytes);
        let mut strings = Strings::decode(&mut r, &bytes, None).unwrap();
        assert_eq!(r.remaining(), 4, "the pool ends where its last string does");
        assert_eq!(strings.len(), 4);
        assert_eq!(strings.get(2), Some("héllo"));
        assert_eq!(&strings[0], "");
        assert_eq!(strings.get(4), None);
        strings.push("after");
        assert_eq!(strings.get(4), Some("after"));
        assert_eq!(
            strings.iter().collect::<Vec<_>>(),
            ["", "a", "héllo", "b", "after"]
        );
        assert_eq!(strings.iter().position(|s| s == "b"), Some(3));
        assert_eq!(
            format!("{strings:?}"),
            r#"["", "a", "héllo", "b", "after"]"#
        );
        strings.set(1, "A");
        assert_eq!(
            strings.iter().collect::<Vec<_>>(),
            ["", "A", "héllo", "b", "after"]
        );
    }

    #[test]
    fn owned_pool_keeps_only_validated_text_between_strings() {
        let words = ["", "é", "", "東京", "\0", "🦀", ""];
        let bytes = encoded(&words);
        let pool = Strings::decode(&mut Reader::new(&bytes), &bytes, None).unwrap();
        assert!(pool.iter().eq(words));
        for index in 1..words.len() {
            assert_eq!(
                pool[index - 1].as_bytes().as_ptr_range().end,
                pool[index].as_ptr()
            );
        }
        assert_eq!(encoded(&pool.iter().collect::<Vec<_>>()), bytes);
    }

    #[test]
    fn a_static_plan_lends_its_bytes() {
        let words = ["", "yz", "é", "", "🦀"];
        let bytes: &'static [u8] = Box::leak(encoded(&words).into_boxed_slice());
        let mut r = Reader::new(bytes);
        let strings = Strings::decode(&mut r, bytes, Some(bytes)).unwrap();
        assert!(strings.iter().eq(words));
        let range = bytes.as_ptr_range();
        assert!(strings.iter().all(|text| range.contains(&text.as_ptr())));
    }

    #[test]
    fn static_spans_handle_high_bit_lengths_empty_boundaries_and_multi_page_lookup() {
        let s128 = "a".repeat(128);
        let s200 = "é".repeat(100);
        let s256 = "b".repeat(256);
        let s384 = "c".repeat(384);
        let s9000 = "d".repeat(9000);
        let mut words: Vec<String> = vec![
            s200.clone(),
            String::new(),
            s128.clone(),
            String::new(),
            "short".into(),
            s256.clone(),
            s384.clone(),
            s9000.clone(),
            String::new(),
        ];
        for i in 0..600 {
            words.push(format!("label/section/{i}/item"));
        }
        let refs: Vec<&str> = words.iter().map(String::as_str).collect();
        let bytes: &'static [u8] = Box::leak(encoded(&refs).into_boxed_slice());
        let mut r = Reader::new(bytes);
        let strings = Strings::decode(&mut r, bytes, Some(bytes)).unwrap();
        assert!(strings.is_lent());
        assert_eq!(strings.len(), refs.len());
        let range = bytes.as_ptr_range();
        for (i, expected) in refs.iter().enumerate() {
            let got = strings.get(i).unwrap();
            assert_eq!(got, *expected, "mismatch at id {i}");
            assert!(range.contains(&got.as_ptr()), "id {i} not borrowed");
        }
        assert!(strings.iter().eq(refs.iter().copied()));
        assert!(strings.iter().rev().eq(refs.iter().rev().copied()));
        assert_eq!(encoded(&strings.iter().collect::<Vec<_>>()), bytes);
    }

    #[test]
    fn static_pool_reports_bad_utf8_before_later_truncation() {
        let mut w = Writer::default();
        w.u32(3);
        w.u32(2);
        w.bytes(&[0xff, 0xfe]);
        w.u32(10);
        w.bytes(b"short");
        let bytes: &'static [u8] = Box::leak(w.into_vec().into_boxed_slice());
        assert_eq!(
            Strings::decode(&mut Reader::new(bytes), bytes, Some(bytes)).err(),
            Some(PlanError::BadUtf8)
        );
    }

    #[test]
    fn even_pools_of_empty_strings_have_distinct_cache_keys() {
        let bytes = encoded(&["", ""]);
        let pool = Strings::decode(&mut Reader::new(&bytes), &bytes, None).unwrap();
        let copy = pool.clone();
        assert_eq!(copy, pool);
        assert_ne!(copy.identity(), pool.identity());
    }

    #[test]
    fn bad_utf8_is_refused_at_decode() {
        let mut w = Writer::default();
        w.u32(1);
        w.u32(2);
        w.bytes(&[0xff, 0xfe]);
        let bytes = w.into_vec();
        let mut r = Reader::new(&bytes);
        assert!(matches!(
            Strings::decode(&mut r, &bytes, None),
            Err(PlanError::BadUtf8)
        ));
    }

    #[test]
    fn equal_by_content_whatever_holds_them() {
        let bytes = encoded(&["p", "q"]);
        let decoded = Strings::decode(&mut Reader::new(&bytes), &bytes, None).unwrap();
        let mut built = Strings::default();
        built.extend(["p".to_string(), "q".to_string()]);
        assert_eq!(decoded, built);
        built.push("r");
        assert_ne!(decoded, built);
    }
}
