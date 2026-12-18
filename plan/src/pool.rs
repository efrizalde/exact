//! Interned strings by id. A static plan lends its encoded pool. For
//! other input, keep the validated text together so looking up an id
//! never scans an owned string again. Later additions keep their ids.

use crate::{bytes::Reader, PlanError};
use alloc::{borrow::ToOwned, boxed::Box, string::String, vec::Vec};

#[derive(Clone)]
enum Pool {
    /// The wire records, each with a four-byte length before its text.
    Static(&'static [u8]),
    /// The same strings without the lengths.
    Text(Box<str>),
}

impl Default for Pool {
    fn default() -> Self {
        Self::Static(&[])
    }
}

/// A plan's strings by id: the pool its bytes decoded to, then those interned since.
#[derive(Clone, Default)]
pub struct Strings {
    pool: Pool,
    /// Exclusive end of each record in the pool.
    ends: Vec<u32>,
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
        let start = whole.len() - r.remaining();
        let mut ends = Vec::with_capacity(r.reserve(n, 4));
        // Count only complete records. The consuming pass must report an
        // earlier UTF-8 error before any later malformed length.
        let mut total = 0;
        if lent.is_none() {
            let mut scan = r.clone();
            for _ in 0..n {
                let Ok(len) = scan.count() else { break };
                scan.bytes(len)?;
                total += len;
            }
        }
        let mut text = String::with_capacity(total);
        for _ in 0..n {
            let word = r.str()?;
            let end = if lent.is_some() {
                whole.len() - r.remaining() - start
            } else {
                text.push_str(word);
                text.len()
            };
            ends.push(u32::try_from(end).map_err(|_| PlanError::BadCount(u32::MAX))?);
        }
        let pool = match lent {
            Some(bytes) => Pool::Static(&bytes[start..whole.len() - r.remaining()]),
            None => Pool::Text(text.into_boxed_str()),
        };
        Ok(Strings {
            pool,
            ends,
            extra: Vec::new(),
        })
    }

    /// How many strings have ids.
    pub fn len(&self) -> usize {
        self.ends.len() + self.extra.len()
    }

    /// Whether none has.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The string with id `id`, if there is one.
    pub fn get(&self, id: usize) -> Option<&str> {
        let Some(&end) = self.ends.get(id) else {
            return self.extra.get(id - self.ends.len()).map(String::as_str);
        };
        let start = if id == 0 {
            0
        } else {
            self.ends[id - 1] as usize
        };
        match &self.pool {
            Pool::Text(text) => text.get(start..end as usize),
            Pool::Static(bytes) => core::str::from_utf8(bytes.get(start + 4..end as usize)?).ok(),
        }
    }

    /// Every string, by id.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &str> + DoubleEndedIterator + '_ {
        (0..self.len()).map(|id| &self[id])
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
        if id < self.ends.len() {
            // A pooled string moves out of the pool: the ids after it stay.
            let pooled: Vec<String> = self.iter().map(str::to_owned).collect();
            self.pool = Pool::default();
            self.ends = Vec::new();
            self.extra = pooled;
        }
        self.extra[id - self.ends.len()] = s.into();
    }

    /// Which plan's strings these are, for a cache keyed by the plan: the
    /// address of their backing storage or offset table.
    pub fn identity(&self) -> usize {
        if self.ends.is_empty() {
            self.extra.as_ptr() as usize
        } else {
            match &self.pool {
                Pool::Static(bytes) => bytes.as_ptr() as usize,
                // Even a nonempty pool may consist entirely of empty strings.
                Pool::Text(_) => self.ends.as_ptr() as usize,
            }
        }
    }
}

impl core::ops::Index<usize> for Strings {
    type Output = str;
    fn index(&self, id: usize) -> &str {
        self.get(id)
            .unwrap_or_else(|| panic!("string id {id} of {}", self.len()))
    }
}

impl<'a> IntoIterator for &'a Strings {
    type Item = &'a str;
    type IntoIter = Box<dyn Iterator<Item = &'a str> + 'a>;
    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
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
