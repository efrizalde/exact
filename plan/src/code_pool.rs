//! Paged compressed storage for owned plan bytecode pools.
//!
//! Borrowed mappings (`PlanInput::decode_mapped`, `Plan::decode_static`) keep
//! zero-copy slices in `Plan.code`. Large owned bytecode pools decoded for
//! execution are split into fixed-size pages, compressed with a fast LZ4-style
//! block codec when that saves meaningful memory, and served through a small
//! bounded LRU hot-page cache.

use crate::{Code, Plan};
use alloc::{borrow::Cow, vec::Vec};
use core::{fmt, ops::Deref};

/// Whether this archive can decode a paged replacement plan.
pub const PAGING_AVAILABLE: bool = !cfg!(exact_flat_code);

/// Minimum bytecode pool size in bytes before paged compression is attempted.
pub(crate) const PAGED_CODE_THRESHOLD: usize = 64 * 1024;

/// Log2 of the uncompressed page size (16 KiB).
pub(crate) const PAGE_SHIFT: usize = 14;

/// Uncompressed page size in bytes (16 KiB).
pub(crate) const PAGE_SIZE: usize = 1 << PAGE_SHIFT;

/// Maximum number of decompressed pages retained in the hot-page cache (256 KiB cap).
pub(crate) const CACHE_SLOTS: usize = 16;

const HASH4_BITS: u32 = 11;
const HASH4_SIZE: usize = 1 << HASH4_BITS;
const HASH8_BITS: u32 = 12;
const HASH8_SIZE: usize = 1 << HASH8_BITS;
const MIN_MATCH: usize = 4;
const LAST_LITERALS: usize = 5;
const MFLIMIT: usize = 12;

#[cfg(not(exact_flat_code))]
mod pages;
#[cfg(not(exact_flat_code))]
use pages::{PagedCode, SharedPage, SharedPaged};

/// Bytecode storage. A write to a clone leaves the original mapping or pages intact.
#[derive(Debug, Clone)]
pub struct CodePool(Storage);

#[derive(Debug, Clone)]
enum Storage {
    Flat(Cow<'static, [u8]>),
    #[cfg(not(exact_flat_code))]
    Paged(SharedPaged),
}

impl Default for CodePool {
    fn default() -> Self {
        Self(Storage::Flat(Cow::Borrowed(&[])))
    }
}

impl From<Vec<u8>> for CodePool {
    fn from(bytes: Vec<u8>) -> Self {
        Self(Storage::Flat(Cow::Owned(bytes)))
    }
}

impl From<Cow<'static, [u8]>> for CodePool {
    fn from(bytes: Cow<'static, [u8]>) -> Self {
        Self(Storage::Flat(bytes))
    }
}

impl Deref for CodePool {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match &self.0 {
            Storage::Flat(bytes) => bytes,
            #[cfg(not(exact_flat_code))]
            Storage::Paged(pages) => pages.materialize(),
        }
    }
}

impl PartialEq for CodePool {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Storage::Flat(a), Storage::Flat(b)) => a == b,
            #[cfg(not(exact_flat_code))]
            (Storage::Paged(a), Storage::Paged(b)) => {
                SharedPaged::ptr_eq(a, b) || a.eq_paged(b.data())
            }
            #[cfg(not(exact_flat_code))]
            (Storage::Paged(p), Storage::Flat(b)) | (Storage::Flat(b), Storage::Paged(p)) => {
                p.eq_slice(b)
            }
        }
    }
}

impl CodePool {
    pub(crate) fn compact(bytes: &[u8]) -> Self {
        #[cfg(not(exact_flat_code))]
        if let Some(pages) = PagedCode::try_compress(bytes) {
            return Self(Storage::Paged(pages.into_shared()));
        }
        bytes.to_vec().into()
    }

    /// Logical length in bytes, including cold pages.
    #[inline]
    pub fn len(&self) -> usize {
        match &self.0 {
            Storage::Flat(bytes) => bytes.len(),
            #[cfg(not(exact_flat_code))]
            Storage::Paged(pages) => pages.data().len(),
        }
    }

    /// Whether there are no instructions.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Copy the pool without retaining a second copy in the plan.
    pub fn to_vec(&self) -> Vec<u8> {
        self.contiguous().into_owned()
    }

    pub(crate) fn contiguous(&self) -> Cow<'_, [u8]> {
        match &self.0 {
            Storage::Flat(bytes) => Cow::Borrowed(bytes),
            #[cfg(not(exact_flat_code))]
            Storage::Paged(pages) => Cow::Owned(pages.to_vec()),
        }
    }

    /// Detach for editing. The returned vector becomes the only source of bytecode.
    pub fn to_mut(&mut self) -> &mut Vec<u8> {
        #[cfg(not(exact_flat_code))]
        if let Storage::Paged(pages) = &self.0 {
            *self = pages.to_vec().into();
        }
        match &mut self.0 {
            Storage::Flat(bytes) => bytes.to_mut(),
            #[cfg(not(exact_flat_code))]
            Storage::Paged(_) => unreachable!(),
        }
    }

    pub(crate) fn write_all(&self, out: &mut Vec<u8>) {
        match &self.0 {
            Storage::Flat(bytes) => out.extend_from_slice(bytes),
            #[cfg(not(exact_flat_code))]
            Storage::Paged(pages) => pages.write_all(out),
        }
    }

    pub(crate) fn range(&self, c: Code) -> Option<CodeSlice<'_>> {
        let start = c.offset as usize;
        let len = c.len as usize;
        match &self.0 {
            Storage::Flat(bytes) => bytes
                .get(start..start.checked_add(len)?)
                .map(CodeSlice::borrowed),
            #[cfg(not(exact_flat_code))]
            Storage::Paged(pages) => pages.get(start, len),
        }
    }

    pub(crate) fn reader(&self) -> CodeReader<'_> {
        match &self.0 {
            Storage::Flat(bytes) => CodeReader::Flat(bytes),
            #[cfg(not(exact_flat_code))]
            Storage::Paged(pages) => CodeReader::Paged(pages, None),
        }
    }
}

/// Validation reads directly from the input or reuses one private page. Scanning
/// a running plan must leave the dispatch cache and its eviction order intact.
pub(crate) enum CodeReader<'a> {
    Flat(&'a [u8]),
    #[cfg(not(exact_flat_code))]
    Paged(&'a SharedPaged, Option<(usize, SharedPage)>),
}

impl<'a> CodeReader<'a> {
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Flat(bytes) => bytes.len(),
            #[cfg(not(exact_flat_code))]
            Self::Paged(pages, _) => pages.data().len(),
        }
    }

    pub(crate) fn get(&mut self, c: Code) -> Option<CodeSlice<'a>> {
        let start = c.offset as usize;
        let len = c.len as usize;
        match self {
            Self::Flat(bytes) => bytes
                .get(start..start.checked_add(len)?)
                .map(CodeSlice::borrowed),
            #[cfg(not(exact_flat_code))]
            Self::Paged(pages, last) => pages.validate_range(start, len, last),
        }
    }
}

impl Plan {
    /// Whether this plan benefits from the paged owned decoder at build time.
    pub fn needs_code_paging(&self) -> bool {
        self.is_code_paged() || compress(&self.code).is_some()
    }

    /// Read the entire pool without retaining a flat copy or warming the page cache.
    pub fn code_bytes(&self) -> Cow<'_, [u8]> {
        self.code.contiguous()
    }

    /// Detach this plan's bytecode for editing. Shared plans keep their pages.
    pub fn code_mut(&mut self) -> &mut Vec<u8> {
        self.code.to_mut()
    }

    /// Install a rewritten pool without first decompressing the old one.
    pub fn replace_code(&mut self, bytes: Vec<u8>) {
        self.code = bytes.into();
    }

    /// Read one validated range, assembling only bodies that cross pages.
    pub fn code_at(&self, c: Code) -> CodeSlice<'_> {
        self.code.range(c).expect("validated code range")
    }

    /// Logical byte length of the bytecode pool.
    pub fn code_len(&self) -> usize {
        self.code.len()
    }

    /// Payload, offsets, cached bytes and any contiguous copy retained by the pool.
    pub fn code_owned_bytes(&self) -> usize {
        match &self.code.0 {
            Storage::Flat(Cow::Borrowed(_)) => 0,
            Storage::Flat(Cow::Owned(bytes)) => bytes.len(),
            #[cfg(not(exact_flat_code))]
            Storage::Paged(pages) => pages.data().owned_bytes(),
        }
    }

    /// Whether the bytecode uses compressed pages.
    pub fn is_code_paged(&self) -> bool {
        match &self.code.0 {
            Storage::Flat(_) => false,
            #[cfg(not(exact_flat_code))]
            Storage::Paged(_) => true,
        }
    }

    /// Whether contiguous access has expanded a paged pool.
    pub fn is_code_materialized(&self) -> bool {
        match &self.code.0 {
            Storage::Flat(_) => false,
            #[cfg(not(exact_flat_code))]
            Storage::Paged(pages) => pages.data().is_materialized(),
        }
    }

    /// Number of decompressed pages held for reuse.
    pub fn code_cache_pages(&self) -> usize {
        match &self.code.0 {
            Storage::Flat(_) => 0,
            #[cfg(not(exact_flat_code))]
            Storage::Paged(pages) => pages.data().cached_pages(),
        }
    }
}

#[cfg(exact_flat_code)]
const _: () = {
    use core::mem::{needs_drop, size_of};
    assert!(size_of::<CodePool>() == size_of::<Cow<'static, [u8]>>());
    assert!(size_of::<CodeSlice>() == size_of::<&[u8]>());
    assert!(!needs_drop::<CodeSlice>());
};

/// A read-only view of one bytecode body from a [`crate::Plan`].
///
/// For borrowed or small owned pools this holds a zero-cost slice reference.
/// For paged compressed pools a single-page body holds a reference-counted
/// cached page without copying, and a rare multi-page span owns its assembled
/// bytes.
#[derive(Clone)]
pub struct CodeSlice<'a> {
    inner: SliceInner<'a>,
}

#[derive(Clone)]
enum SliceInner<'a> {
    Borrowed(&'a [u8]),
    #[cfg(not(exact_flat_code))]
    Page {
        page: SharedPage,
        start: usize,
        end: usize,
    },
    #[cfg(not(exact_flat_code))]
    Owned(Vec<u8>),
}

impl<'a> CodeSlice<'a> {
    /// Wrap a borrowed bytecode slice.
    #[inline]
    pub fn borrowed(bytes: &'a [u8]) -> Self {
        Self {
            inner: SliceInner::Borrowed(bytes),
        }
    }

    #[inline]
    #[cfg(not(exact_flat_code))]
    fn from_page(page: SharedPage, start: usize, end: usize) -> Self {
        Self {
            inner: SliceInner::Page { page, start, end },
        }
    }

    #[inline]
    #[cfg(not(exact_flat_code))]
    fn owned(bytes: Vec<u8>) -> Self {
        Self {
            inner: SliceInner::Owned(bytes),
        }
    }

    /// Borrow the underlying bytecode bytes.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        match &self.inner {
            SliceInner::Borrowed(bytes) => bytes,
            #[cfg(not(exact_flat_code))]
            SliceInner::Page { page, start, end } => &page[*start..*end],
            #[cfg(not(exact_flat_code))]
            SliceInner::Owned(bytes) => bytes,
        }
    }

    /// Fast 64-bit word-at-a-time digest of the underlying bytecode bytes.
    #[inline]
    fn digest(&self) -> u64 {
        let bytes = self.as_slice();
        let mut h = (bytes.len() as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            let word = u64::from_le_bytes(chunk.try_into().unwrap());
            h = (h.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        for &b in chunks.remainder() {
            h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        h
    }
}

/// Deduplicates identical bytecode bodies across a [`crate::Plan`] by content
/// without holding decompressed pages pinned in memory.
pub struct CodeInterner<'a, V> {
    plan: &'a Plan,
    buckets: alloc::collections::BTreeMap<(u64, u32), Vec<(crate::Code, V)>>,
}

impl<'a, V: Clone> CodeInterner<'a, V> {
    /// Keep all stored bytecode ranges relative to one immutable plan.
    pub fn new(plan: &'a Plan) -> Self {
        Self {
            plan,
            buckets: alloc::collections::BTreeMap::new(),
        }
    }

    /// Return the value for a previously seen identical body, or compute and store one.
    pub fn get_or_try_insert<E>(
        &mut self,
        code: crate::Code,
        build: impl FnOnce(&[u8]) -> Result<V, E>,
    ) -> Result<V, E> {
        let bytes = self.plan.code_at(code);
        let bucket = self.buckets.entry((bytes.digest(), code.len)).or_default();
        if let Some((_, value)) = bucket
            .iter()
            .find(|&&(prev, _)| prev == code || self.plan.code_at(prev) == bytes)
        {
            return Ok(value.clone());
        }
        let value = build(&bytes)?;
        bucket.push((code, value.clone()));
        Ok(value)
    }
}

impl Deref for CodeSlice<'_> {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl core::borrow::Borrow<[u8]> for CodeSlice<'_> {
    fn borrow(&self) -> &[u8] {
        self.as_slice()
    }
}

impl AsRef<[u8]> for CodeSlice<'_> {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl fmt::Debug for CodeSlice<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_slice().fmt(f)
    }
}

impl<T: AsRef<[u8]> + ?Sized> PartialEq<T> for CodeSlice<'_> {
    #[inline]
    fn eq(&self, other: &T) -> bool {
        self.as_slice() == other.as_ref()
    }
}

impl Eq for CodeSlice<'_> {}

impl PartialOrd for CodeSlice<'_> {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for CodeSlice<'_> {
    #[inline]
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.as_slice().cmp(other.as_slice())
    }
}

/// Compress `raw` into fixed-size pages when `raw` meets the size threshold
/// and saves at least one eighth with a full cache and the offset table.
fn compress(raw: &[u8]) -> Option<(Vec<u32>, Vec<u8>, usize)> {
    if raw.len() < PAGED_CODE_THRESHOLD || raw.len() > u32::MAX as usize {
        return None;
    }
    let page_count = raw.len().div_ceil(PAGE_SIZE);
    let mut offsets = Vec::with_capacity(page_count + 1);
    offsets.push(0u32);
    let mut payload = Vec::with_capacity(raw.len() / 4);
    let mut table4 = [[0u16; 2]; HASH4_SIZE];
    let mut table8 = [0u16; HASH8_SIZE];
    let mut scratch = Vec::with_capacity(PAGE_SIZE);
    let limit = raw.len() - raw.len().div_ceil(8);
    let meta_bytes = (page_count + 1) * core::mem::size_of::<u32>();
    // Reserve one hot page before deciding whether the pool is worth paging.
    let budget = limit.checked_sub(meta_bytes)?;
    let max_payload = budget.checked_sub(PAGE_SIZE)?;

    for chunk in raw.chunks(PAGE_SIZE) {
        if lz4_compress_block(chunk, &mut table4, &mut table8, &mut scratch)
            && scratch.len() < chunk.len()
        {
            payload.extend_from_slice(&scratch);
        } else {
            payload.extend_from_slice(chunk);
        }
        if payload.len() > max_payload {
            return None;
        }
        offsets.push(u32::try_from(payload.len()).ok()?);
    }

    let capacity = ((budget - payload.len()) / PAGE_SIZE).min(CACHE_SLOTS);
    Some((offsets, payload, capacity))
}

#[inline]
fn write_len_ext(out: &mut Vec<u8>, mut extra: usize) {
    while extra >= 255 {
        out.push(255);
        extra -= 255;
    }
    out.push(extra as u8);
}

#[inline]
fn hash4(src: &[u8], at: usize) -> usize {
    let v = u32::from_le_bytes(src[at..at + 4].try_into().unwrap());
    (v.wrapping_mul(2_654_435_761) >> (32 - HASH4_BITS)) as usize
}

#[inline]
fn hash8(src: &[u8], at: usize) -> usize {
    let v = u64::from_le_bytes(src[at..at + 8].try_into().unwrap());
    (v.wrapping_mul(11_400_714_819_323_198_485) >> (64 - HASH8_BITS)) as usize
}

#[inline]
fn match_len_at(src: &[u8], cand: usize, ip: usize, match_limit: usize) -> usize {
    if cand >= ip || src[cand..cand + 4] != src[ip..ip + 4] {
        return 0;
    }
    let mut m_src = cand + MIN_MATCH;
    let mut m_ip = ip + MIN_MATCH;
    while m_ip + 8 <= match_limit {
        let a = u64::from_le_bytes(src[m_src..m_src + 8].try_into().unwrap());
        let b = u64::from_le_bytes(src[m_ip..m_ip + 8].try_into().unwrap());
        let diff = a ^ b;
        if diff != 0 {
            return (m_ip - ip) + (diff.trailing_zeros() >> 3) as usize;
        }
        m_src += 8;
        m_ip += 8;
    }
    while m_ip < match_limit && src[m_src] == src[m_ip] {
        m_src += 1;
        m_ip += 1;
    }
    m_ip - ip
}

#[inline]
fn best_match(
    src: &[u8],
    ip: usize,
    match_limit: usize,
    table4: &mut [[u16; 2]; HASH4_SIZE],
    table8: &mut [u16; HASH8_SIZE],
) -> (usize, usize) {
    let h8 = hash8(src, ip);
    let c8 = table8[h8] as usize;
    table8[h8] = ip as u16;
    let mut best_cand = c8;
    let mut best_len = match_len_at(src, c8, ip, match_limit);

    let h4 = hash4(src, ip);
    let [c4a, c4b] = table4[h4];
    table4[h4] = [ip as u16, c4a];

    if best_len < 32 {
        for cand in [c4a as usize, c4b as usize] {
            if cand != best_cand {
                let len = match_len_at(src, cand, ip, match_limit);
                if len > best_len {
                    best_len = len;
                    best_cand = cand;
                }
            }
        }
    }
    (best_cand, best_len)
}

/// Compress one `<= PAGE_SIZE` block in LZ4 block framing using a dual 8-byte + 2-way 4-byte
/// hash with 1-step lazy evaluation. Returns `false` if output would not shrink below `src.len()`.
pub(crate) fn lz4_compress_block(
    src: &[u8],
    table4: &mut [[u16; 2]; HASH4_SIZE],
    table8: &mut [u16; HASH8_SIZE],
    out: &mut Vec<u8>,
) -> bool {
    out.clear();
    if src.len() < MFLIMIT {
        return false;
    }
    debug_assert!(src.len() <= PAGE_SIZE);
    table4.fill([0, 0]);
    table8.fill(0);
    let match_limit = src.len() - LAST_LITERALS;
    let hash_limit = src.len() - MFLIMIT;
    let mut ip = 0usize;
    let mut anchor = 0usize;
    let mut step_acc = 1usize << 7;

    while ip <= hash_limit {
        let (mut cand, mut mlen) = best_match(src, ip, match_limit, table4, table8);
        if mlen >= MIN_MATCH {
            // One-step lazy check: if `ip + 1` yields a strictly longer match, emit 1 literal
            // and take the longer match (avoids locking onto zero-padded operand prefixes).
            if mlen < 24 && ip + 1 <= hash_limit {
                let (next_cand, next_len) = best_match(src, ip + 1, match_limit, table4, table8);
                if next_len > mlen + 1 {
                    ip += 1;
                    cand = next_cand;
                    mlen = next_len;
                }
            }
            let lit_len = ip - anchor;
            let match_extra = mlen - MIN_MATCH;
            out.push(((lit_len.min(15) as u8) << 4) | (match_extra.min(15) as u8));
            if lit_len >= 15 {
                write_len_ext(out, lit_len - 15);
            }
            out.extend_from_slice(&src[anchor..ip]);
            let dist = (ip - cand) as u16;
            out.extend_from_slice(&dist.to_le_bytes());
            if match_extra >= 15 {
                write_len_ext(out, match_extra - 15);
            }
            if out.len() >= src.len() {
                return false;
            }
            let next_ip = ip + mlen;
            // Index a few interior points so long matches stay discoverable for later instructions.
            let mut idx = ip + 2;
            let end_idx = next_ip.min(hash_limit + 1);
            while idx < end_idx {
                let h8 = hash8(src, idx);
                table8[h8] = idx as u16;
                idx += 4;
            }
            ip = next_ip;
            anchor = ip;
            step_acc = 1 << 7;
        } else {
            ip += step_acc >> 7;
            step_acc += 1;
        }
    }

    let lit_len = src.len() - anchor;
    out.push((lit_len.min(15) as u8) << 4);
    if lit_len >= 15 {
        write_len_ext(out, lit_len - 15);
    }
    out.extend_from_slice(&src[anchor..]);
    out.len() < src.len()
}

#[cfg(all(test, not(exact_flat_code)))]
mod tests {
    use super::pages::{lz4_decompress_block, Pages};
    use super::*;
    use alloc::{sync::Arc, vec};

    fn prng(seed: u64, len: usize) -> Vec<u8> {
        let mut s = seed;
        let mut out = Vec::with_capacity(len);
        for _ in 0..len {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            out.push((s >> 24) as u8);
        }
        out
    }

    fn synthetic_bytecode(len: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        let mut id = 0u32;
        while out.len() + 32 <= len {
            out.push(0x01);
            out.extend_from_slice(&(id & 0x07).to_le_bytes());
            out.extend_from_slice(&[
                0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x03, 0x00, 0x00, 0x00,
                0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x04,
            ]);
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&[0x15, 0x00]);
            id = id.wrapping_add(1);
        }
        while out.len() < len {
            out.push(0x00);
        }
        out
    }

    #[test]
    fn lz4_block_round_trips_edge_patterns_and_rejects_corruption() {
        let mut table4 = [[0u16; 2]; HASH4_SIZE];
        let mut table8 = [0u16; HASH8_SIZE];
        let mut comp = Vec::new();
        let cases: Vec<Vec<u8>> = vec![
            vec![0u8; 16],
            vec![0u8; PAGE_SIZE],
            vec![0x5a; PAGE_SIZE - 1],
            (0..PAGE_SIZE).map(|i| (i % 2) as u8).collect(),
            (0..PAGE_SIZE).map(|i| (i % 3) as u8).collect(),
            (0..PAGE_SIZE).map(|i| (i % 5) as u8).collect(),
            synthetic_bytecode(270),
            synthetic_bytecode(1024),
            synthetic_bytecode(PAGE_SIZE),
            {
                let mut v = prng(1, 1200);
                v.extend_from_slice(&vec![0xaa; 4000]);
                v.extend_from_slice(&prng(2, 1200));
                v
            },
        ];
        for raw in cases {
            assert!(
                lz4_compress_block(&raw, &mut table4, &mut table8, &mut comp),
                "len {} should compress",
                raw.len()
            );
            assert!(comp.len() < raw.len());
            let mut decoded = Vec::with_capacity(raw.len());
            assert!(lz4_decompress_block(&comp, raw.len(), &mut decoded));
            assert_eq!(decoded, raw);
            // Truncation and wrong expected length must fail cleanly.
            assert!(!lz4_decompress_block(
                &comp[..comp.len() - 1],
                raw.len(),
                &mut decoded
            ));
            assert!(!lz4_decompress_block(&comp, raw.len() - 1, &mut decoded));
        }
        // Zero offset and trailing garbage fail cleanly without panicking.
        let mut dst = Vec::new();
        assert!(!lz4_decompress_block(&[0x00, 0x00, 0x00], 16, &mut dst));
        assert!(!lz4_decompress_block(&[0xf0, 0xff], 16, &mut dst));
    }

    #[test]
    fn paged_code_threshold_incompressible_fallback_and_mixed_pages() {
        assert!(PagedCode::try_compress(&synthetic_bytecode(PAGED_CODE_THRESHOLD - 1)).is_none());
        assert!(PagedCode::try_compress(&prng(0xdead_beef, PAGED_CODE_THRESHOLD * 2)).is_none());

        // Mix compressible pages with one incompressible random page in the middle.
        let mut mixed = synthetic_bytecode(PAGE_SIZE * 4);
        mixed.extend_from_slice(&prng(0xc0ff_ee, PAGE_SIZE));
        mixed.extend_from_slice(&synthetic_bytecode(PAGE_SIZE * 4 + 37));
        let paged = PagedCode::try_compress(&mixed).expect("mixed pool compresses");
        assert_eq!(paged.len(), mixed.len());
        assert_eq!(paged.cached_pages(), 0);
        assert!(!paged.is_materialized());
        assert!(paged.eq_slice(&mixed));
        assert_eq!(paged.to_vec(), mixed);
        assert_eq!(paged.cached_pages(), 0);

        // Slice directly from the incompressible raw-stored page without touching the cache.
        let raw_slice = paged.get(PAGE_SIZE * 4 + 11, 200).unwrap();
        assert_eq!(&*raw_slice, &mixed[PAGE_SIZE * 4 + 11..PAGE_SIZE * 4 + 211]);
        assert_eq!(paged.cached_pages(), 0);

        // Cross boundaries into and out of the raw-stored page.
        for &(off, len) in &[
            (0, 0),
            (0, 1),
            (PAGE_SIZE - 7, 15),
            (PAGE_SIZE * 4 - 19, 40),
            (PAGE_SIZE * 5 - 19, 40),
            (PAGE_SIZE * 3 + 100, PAGE_SIZE * 3 + 25),
            (mixed.len() - 37, 37),
            (mixed.len(), 0),
        ] {
            let got = paged.get(off, len).unwrap();
            assert_eq!(&*got, &mixed[off..off + len], "range {off}..+{len}");
        }
        assert!(paged.get(mixed.len(), 1).is_none());
        assert!(paged.get(usize::MAX, 1).is_none());
    }

    #[test]
    fn warming_every_page_preserves_the_minimum_saving() {
        let raw = synthetic_bytecode(PAGED_CODE_THRESHOLD);
        let paged = PagedCode::try_compress(&raw).unwrap();
        for offset in (0..raw.len()).step_by(PAGE_SIZE) {
            assert_eq!(paged.get(offset, 1).unwrap()[0], raw[offset]);
        }
        assert!(paged.cached_pages() > 0);
        assert!(
            paged.owned_bytes() <= raw.len() * 7 / 8,
            "retained {} bytes for {} bytes of code",
            paged.owned_bytes(),
            raw.len()
        );
    }

    #[test]
    fn bounded_lru_cache_eviction_and_concurrent_reads() {
        let raw = synthetic_bytecode(PAGE_SIZE * 64 + 123);
        let paged = Arc::new(PagedCode::try_compress(&raw).expect("64+ pages compress"));
        assert!(paged.compressed_bytes() * 3 < raw.len());

        // Touch all 65 pages sequentially: cache stays strictly bounded at CACHE_SLOTS.
        for page in 0..=64 {
            let off = page * PAGE_SIZE;
            let len = (raw.len() - off).min(64);
            let slice = paged.get(off, len).unwrap();
            assert_eq!(&*slice, &raw[off..off + len]);
            assert!(paged.cached_pages() <= CACHE_SLOTS);
        }
        assert_eq!(paged.cached_pages(), CACHE_SLOTS);
        assert!(!paged.is_materialized());

        // Hold a slice across eviction of its page: Arc<[u8]> keeps it valid and exact.
        let held = paged.get(0, 128).unwrap();
        for page in 1..=CACHE_SLOTS + 4 {
            let _ = paged.get(page * PAGE_SIZE, 32).unwrap();
        }
        assert_eq!(&*held, &raw[0..128]);
        assert_eq!(paged.cached_pages(), CACHE_SLOTS);

        // Concurrent readers across 8 threads exercise cache hits, misses, eviction, and spans.
        std::thread::scope(|scope| {
            for tid in 0..8usize {
                let paged = Arc::clone(&paged);
                let raw = &raw;
                scope.spawn(move || {
                    for step in 0..128usize {
                        let page = (tid * 13 + step * 7) % 64;
                        let off = page * PAGE_SIZE + (step * 31) % (PAGE_SIZE - 16);
                        let len = if step % 9 == 0 {
                            (raw.len() - off).min(PAGE_SIZE + 97)
                        } else {
                            (raw.len() - off).min(97)
                        };
                        let got = paged.get(off, len).unwrap();
                        assert_eq!(&*got, &raw[off..off + len]);
                    }
                });
            }
        });
        assert!(paged.cached_pages() <= CACHE_SLOTS);
        assert!(!paged.is_materialized());
    }
}
