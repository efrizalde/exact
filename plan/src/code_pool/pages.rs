//! Compressed storage and dispatch cache for products with owned code paging.
use super::{CodeSlice, CACHE_SLOTS, MIN_MATCH, PAGE_SHIFT, PAGE_SIZE};
use alloc::{boxed::Box, vec::Vec};
use core::fmt;
#[cfg(not(exact_core_no_std))]
use core::panic::RefUnwindSafe;

#[cfg(not(exact_core_no_std))]
pub(super) type SharedPage = alloc::sync::Arc<Box<[u8]>>;
#[cfg(exact_core_no_std)]
pub(super) type SharedPage = alloc::rc::Rc<Box<[u8]>>;

#[cfg(not(exact_core_no_std))]
pub(super) type SharedPaged = alloc::sync::Arc<dyn Pages + Send + Sync + RefUnwindSafe>;
#[cfg(exact_core_no_std)]
pub(super) type SharedPaged = alloc::rc::Rc<dyn Pages>;

#[cfg(not(exact_core_no_std))]
type CacheLock = std::sync::Mutex<PageCache>;
#[cfg(exact_core_no_std)]
type CacheLock = core::cell::RefCell<PageCache>;

#[cfg(not(exact_core_no_std))]
type OnceBox = std::sync::OnceLock<Box<[u8]>>;
#[cfg(exact_core_no_std)]
type OnceBox = core::cell::OnceCell<Box<[u8]>>;

struct PageCache {
    pages: [u32; CACHE_SLOTS],
    ticks: [u64; CACHE_SLOTS],
    slots: [Option<SharedPage>; CACHE_SLOTS],
    clock: u64,
    live_bytes: usize,
    occupied: usize,
    capacity: usize,
}

impl PageCache {
    fn new(capacity: usize) -> Self {
        Self {
            pages: [u32::MAX; CACHE_SLOTS],
            ticks: [0; CACHE_SLOTS],
            slots: core::array::from_fn(|_| None),
            clock: 0,
            live_bytes: 0,
            occupied: 0,
            capacity,
        }
    }

    #[inline]
    fn get(&mut self, page: u32) -> Option<SharedPage> {
        let idx = self.pages[..self.occupied]
            .iter()
            .position(|&id| id == page)?;
        self.clock = self.clock.wrapping_add(1);
        self.ticks[idx] = self.clock;
        self.slots[idx].clone()
    }

    fn insert(&mut self, page: u32, bytes: SharedPage) -> SharedPage {
        if let Some(existing) = self.get(page) {
            return existing;
        }
        let slot = if self.occupied < self.capacity {
            let empty = self.occupied;
            self.occupied += 1;
            empty
        } else {
            let mut victim = 0;
            let mut oldest = self.ticks[0];
            for (i, &tick) in self.ticks[..self.occupied].iter().enumerate().skip(1) {
                if tick < oldest {
                    oldest = tick;
                    victim = i;
                }
            }
            if let Some(prev) = self.slots[victim].take() {
                self.live_bytes -= prev.len();
            }
            victim
        };
        self.clock = self.clock.wrapping_add(1);
        self.pages[slot] = page;
        self.ticks[slot] = self.clock;
        self.live_bytes += bytes.len();
        self.slots[slot] = Some(bytes.clone());
        bytes
    }
}

// Only the optional compressor constructs this trait object. A flat product
// has no references to the page readers or the cache destructor.
pub(crate) trait Pages: fmt::Debug {
    fn data(&self) -> &PagedCode;
    fn write_all(&self, out: &mut Vec<u8>);
    fn to_vec(&self) -> Vec<u8>;
    fn eq_slice(&self, other: &[u8]) -> bool;
    fn eq_paged(&self, other: &PagedCode) -> bool;
    fn get(&self, offset: usize, len: usize) -> Option<CodeSlice<'_>>;
    fn validate_range(
        &self,
        start: usize,
        len: usize,
        last: &mut Option<(usize, SharedPage)>,
    ) -> Option<CodeSlice<'_>>;
    fn materialize(&self) -> &[u8];
}

pub(crate) struct PagedCode {
    len: usize,
    offsets: Box<[u32]>,
    payload: Box<[u8]>,
    cache: CacheLock,
    materialized: OnceBox,
}

impl Pages for PagedCode {
    fn data(&self) -> &PagedCode {
        self
    }

    /// Borrow or reconstruct `offset..offset + len` without materializing the pool.
    fn get(&self, offset: usize, len: usize) -> Option<CodeSlice<'_>> {
        self.get_with(offset, len, |i| self.load_page(i))
    }

    fn validate_range(
        &self,
        start: usize,
        len: usize,
        last: &mut Option<(usize, SharedPage)>,
    ) -> Option<CodeSlice<'_>> {
        self.get_with(start, len, |i| {
            if let Some((index, page)) = last {
                if *index == i {
                    return page.clone();
                }
            }
            let page = self.decompress(i);
            *last = Some((i, page.clone()));
            page
        })
    }

    /// Stream every uncompressed byte into `out` without polluting the hot-page cache.
    fn write_all(&self, out: &mut Vec<u8>) {
        out.reserve(self.len);
        let mut scratch = Vec::with_capacity(PAGE_SIZE);
        for page_idx in 0..self.page_count() {
            let slice = self.read_page_uncached(page_idx, &mut scratch);
            out.extend_from_slice(slice);
        }
    }

    /// Reconstruct a fresh uncompressed copy without populating the legacy cache.
    fn to_vec(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.len);
        self.write_all(&mut out);
        out
    }

    /// Compare uncompressed bytes against a flat slice without filling the hot cache.
    fn eq_slice(&self, other: &[u8]) -> bool {
        if self.len != other.len() {
            return false;
        }
        let mut scratch = Vec::with_capacity(PAGE_SIZE);
        let mut pos = 0;
        for page_idx in 0..self.page_count() {
            let slice = self.read_page_uncached(page_idx, &mut scratch);
            if &other[pos..pos + slice.len()] != slice {
                return false;
            }
            pos += slice.len();
        }
        true
    }

    /// Compare two paged pools byte-for-byte without filling the hot cache.
    fn eq_paged(&self, other: &Self) -> bool {
        if self.len != other.len {
            return false;
        }
        if self.offsets == other.offsets && self.payload == other.payload {
            return true;
        }
        let mut a = Vec::with_capacity(PAGE_SIZE);
        let mut b = Vec::with_capacity(PAGE_SIZE);
        for page_idx in 0..self.page_count() {
            if self.read_page_uncached(page_idx, &mut a)
                != other.read_page_uncached(page_idx, &mut b)
            {
                return false;
            }
        }
        true
    }

    /// Legacy fallback for callers using `Plan::code(&self, c) -> &[u8]`.
    fn materialize(&self) -> &[u8] {
        self.materialized
            .get_or_init(|| self.to_vec().into_boxed_slice())
    }
}

impl fmt::Debug for PagedCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PagedCode")
            .field("len", &self.len)
            .field("pages", &self.page_count())
            .field("compressed_bytes", &self.compressed_bytes())
            .finish()
    }
}

impl PagedCode {
    pub(super) fn try_compress(raw: &[u8]) -> Option<Self> {
        let (offsets, payload, capacity) = super::compress(raw)?;
        Some(Self {
            len: raw.len(),
            offsets: offsets.into_boxed_slice(),
            payload: payload.into_boxed_slice(),
            cache: CacheLock::new(PageCache::new(capacity)),
            materialized: OnceBox::new(),
        })
    }

    pub(super) fn into_shared(self) -> SharedPaged {
        #[cfg(not(exact_core_no_std))]
        {
            alloc::sync::Arc::new(self)
        }
        #[cfg(exact_core_no_std)]
        {
            alloc::rc::Rc::new(self)
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(crate) fn page_count(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    #[inline]
    pub(crate) fn compressed_bytes(&self) -> usize {
        self.payload.len() + self.offsets.len() * core::mem::size_of::<u32>()
    }

    /// Total heap bytes currently held by compressed pages, offset table,
    /// cached pages, and any legacy materialized buffer.
    pub(crate) fn owned_bytes(&self) -> usize {
        let cached = self.with_cache(|c| c.live_bytes);
        let flat = self.materialized.get().map_or(0, |b| b.len());
        self.compressed_bytes() + cached + flat
    }

    /// Number of decompressed pages currently resident in the bounded hot-page cache.
    pub(crate) fn cached_pages(&self) -> usize {
        self.with_cache(|c| c.occupied)
    }

    /// Whether the legacy contiguous buffer was ever materialized.
    pub(crate) fn is_materialized(&self) -> bool {
        self.materialized.get().is_some()
    }

    fn get_with(
        &self,
        offset: usize,
        len: usize,
        mut load: impl FnMut(usize) -> SharedPage,
    ) -> Option<CodeSlice<'_>> {
        let end = offset.checked_add(len)?;
        if end > self.len {
            return None;
        }
        if len == 0 {
            return Some(CodeSlice::borrowed(&[]));
        }
        let first_page = offset >> PAGE_SHIFT;
        let last_page = (end - 1) >> PAGE_SHIFT;
        if first_page == last_page {
            let page_off = offset & (PAGE_SIZE - 1);
            let stored = self.stored_page(first_page);
            if stored.len() == self.raw_page_len(first_page) {
                return Some(CodeSlice::borrowed(&stored[page_off..page_off + len]));
            }
            let page = load(first_page);
            return Some(CodeSlice::from_page(page, page_off, page_off + len));
        }
        let mut out = Vec::with_capacity(len);
        let mut pos = offset;
        for page_idx in first_page..=last_page {
            let page_start = page_idx << PAGE_SHIFT;
            let local_start = pos - page_start;
            let take = (end - pos).min(self.raw_page_len(page_idx) - local_start);
            let stored = self.stored_page(page_idx);
            if stored.len() == self.raw_page_len(page_idx) {
                out.extend_from_slice(&stored[local_start..local_start + take]);
            } else {
                let page = load(page_idx);
                out.extend_from_slice(&page[local_start..local_start + take]);
            }
            pos += take;
        }
        Some(CodeSlice::owned(out))
    }

    #[inline]
    fn raw_page_len(&self, page_idx: usize) -> usize {
        let start = page_idx << PAGE_SHIFT;
        (self.len - start).min(PAGE_SIZE)
    }

    #[inline]
    fn stored_page(&self, page_idx: usize) -> &[u8] {
        let start = self.offsets[page_idx] as usize;
        let end = self.offsets[page_idx + 1] as usize;
        &self.payload[start..end]
    }

    fn read_page_uncached<'a>(&'a self, page_idx: usize, scratch: &'a mut Vec<u8>) -> &'a [u8] {
        let raw_len = self.raw_page_len(page_idx);
        let stored = self.stored_page(page_idx);
        if stored.len() == raw_len {
            return stored;
        }
        scratch.clear();
        let ok = lz4_decompress_block(stored, raw_len, scratch);
        assert!(ok, "internally compressed bytecode page must decode");
        scratch.as_slice()
    }

    fn load_page(&self, page_idx: usize) -> SharedPage {
        let key = page_idx as u32;
        if let Some(hit) = self.with_cache(|c| c.get(key)) {
            return hit;
        }
        let page = self.decompress(page_idx);
        self.with_cache(|c| c.insert(key, page))
    }

    fn decompress(&self, page_idx: usize) -> SharedPage {
        let raw_len = self.raw_page_len(page_idx);
        let stored = self.stored_page(page_idx);
        let mut buf = Vec::with_capacity(raw_len);
        let ok = lz4_decompress_block(stored, raw_len, &mut buf);
        assert!(ok, "internally compressed bytecode page must decode");
        SharedPage::new(buf.into_boxed_slice())
    }

    #[cfg(not(exact_core_no_std))]
    #[inline]
    fn with_cache<R>(&self, f: impl FnOnce(&mut PageCache) -> R) -> R {
        let mut guard = self
            .cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&mut guard)
    }

    #[cfg(exact_core_no_std)]
    #[inline]
    fn with_cache<R>(&self, f: impl FnOnce(&mut PageCache) -> R) -> R {
        f(&mut self.cache.borrow_mut())
    }
}

/// Decompress one LZ4-framed block into `dst`, checking exact output length `expected_len`.
pub(crate) fn lz4_decompress_block(src: &[u8], expected_len: usize, dst: &mut Vec<u8>) -> bool {
    dst.clear();
    let mut ip = 0usize;
    while ip < src.len() {
        let token = src[ip];
        ip += 1;
        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                if ip >= src.len() {
                    return false;
                }
                let extra = src[ip] as usize;
                ip += 1;
                let Some(next) = lit_len.checked_add(extra) else {
                    return false;
                };
                lit_len = next;
                if extra != 255 {
                    break;
                }
            }
        }
        let Some(src_end) = ip.checked_add(lit_len) else {
            return false;
        };
        if src_end > src.len() || dst.len().saturating_add(lit_len) > expected_len {
            return false;
        }
        dst.extend_from_slice(&src[ip..src_end]);
        ip = src_end;
        if ip == src.len() {
            break;
        }
        if ip + 2 > src.len() {
            return false;
        }
        let offset = u16::from_le_bytes([src[ip], src[ip + 1]]) as usize;
        ip += 2;
        if offset == 0 || offset > dst.len() {
            return false;
        }
        let mut match_len = ((token & 0x0f) as usize) + MIN_MATCH;
        if (token & 0x0f) == 15 {
            loop {
                if ip >= src.len() {
                    return false;
                }
                let extra = src[ip] as usize;
                ip += 1;
                let Some(next) = match_len.checked_add(extra) else {
                    return false;
                };
                match_len = next;
                if extra != 255 {
                    break;
                }
            }
        }
        if dst.len().saturating_add(match_len) > expected_len {
            return false;
        }
        let start = dst.len() - offset;
        if offset >= match_len {
            dst.extend_from_within(start..start + match_len);
        } else if offset == 1 {
            let fill = dst[start];
            dst.resize(dst.len() + match_len, fill);
        } else {
            let mut rem = match_len;
            while rem > 0 {
                let chunk = rem.min(dst.len() - start);
                dst.extend_from_within(start..start + chunk);
                rem -= chunk;
            }
        }
    }
    dst.len() == expected_len && ip == src.len()
}
