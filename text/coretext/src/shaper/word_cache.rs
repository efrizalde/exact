//! Session cache for exact isolated runs and certified words
//! (`LLP 1186.003` D3, `P12`).
//!
//! Caches intact space-delimited words shaped by Core Text on faces whose
//! OpenType tables prove `U+0020` (`space_gid`) is untouched by all
//! non-explicit-pair multi-glyph lookups, and only when each word's edge
//! clusters are single-glyph, single-scalar, space-pair-safe, and free of
//! negative left-sidebearing overhang.
use super::*;

/// Maximum total entries retained across all faces in one session.
pub(super) const MAX_WORD_CACHE_ENTRIES: usize = 8192;
/// Maximum total cached glyphs retained across all `word_cache` entries.
pub(super) const MAX_WORD_CACHE_GLYPHS: usize = 24_576;
/// Maximum UTF-8 byte length of a single cached word for multi-word assembly.
pub(super) const MAX_CACHED_WORD_BYTES: usize = 64;
/// Maximum UTF-8 byte length of a cached exact isolated run.
pub(super) const MAX_ISOLATED_RUN_BYTES: usize = 160;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct WordCacheKey {
    pub(super) font: FontId,
    pub(super) lang: Lang,
    pub(super) level: BidiLevel,
    pub(super) features: FeatureSetId,
}

#[derive(Clone)]
pub(super) struct CachedWord {
    /// Glyphs with cluster byte offsets relative to word start (`0..word.len()`).
    pub(super) glyphs: Box<[Glyph]>,
    /// Distinct logical cluster count inside this word.
    pub(super) cluster_count: u16,
    /// Optional safe interior logical cluster indices (`1..cluster_count`, e.g.
    /// after an ASCII hyphen). Empty for almost all words (zero heap allocation).
    pub(super) safe_interior_clusters: Box<[u16]>,
    /// `true` iff this word is OpenType-certified for multi-word LTR assembly
    /// across ASCII `' '` boundaries; `false` restricts hits strictly to exact
    /// isolated `shape()` calls (`target == context`).
    pub(super) concat_safe: bool,
}

#[derive(Default)]
pub(super) struct WordCache {
    buckets: HashMap<WordCacheKey, HashMap<Box<str>, CachedWord>>,
    total_entries: usize,
    total_glyphs: usize,
}

impl WordCache {
    #[inline]
    pub(super) fn has_bucket(&self, key: &WordCacheKey) -> bool {
        self.buckets.contains_key(key)
    }

    #[inline]
    pub(super) fn get(&self, key: &WordCacheKey, word: &str) -> Option<&CachedWord> {
        self.buckets.get(key)?.get(word)
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.total_entries
    }

    pub(super) fn clear(&mut self) {
        self.buckets.clear();
        self.total_entries = 0;
        self.total_glyphs = 0;
    }

    pub(super) fn insert(&mut self, key: WordCacheKey, word: &str, entry: CachedWord) {
        let glyphs = entry.glyphs.len();
        if word.is_empty() || word.len() > MAX_ISOLATED_RUN_BYTES || glyphs > MAX_WORD_CACHE_GLYPHS
        {
            return;
        }
        if let Some(existing) = self.buckets.get_mut(&key).and_then(|b| b.get_mut(word)) {
            let total = self.total_glyphs - existing.glyphs.len() + glyphs;
            if !existing.concat_safe && entry.concat_safe && total <= MAX_WORD_CACHE_GLYPHS {
                self.total_glyphs = total;
                *existing = entry;
            }
            return;
        }
        if self.total_entries >= MAX_WORD_CACHE_ENTRIES
            || self.total_glyphs + glyphs > MAX_WORD_CACHE_GLYPHS
        {
            self.clear();
        }
        let bucket = self.buckets.entry(key).or_default();
        bucket.insert(Box::from(word), entry);
        self.total_entries += 1;
        self.total_glyphs += glyphs;
    }
}

/// Counts distinct logical clusters for a monotone glyph slice (LTR or RTL).
pub(super) fn count_clusters(glyphs: &[Glyph]) -> usize {
    let mut count = 0usize;
    let mut prev = u32::MAX;
    for g in glyphs {
        if g.cluster != prev {
            count += 1;
            prev = g.cluster;
        }
    }
    count
}

/// Builds `CachedWord::safe_interior_clusters` from an LTR `safety_bits` slice.
pub(super) fn extract_safe_interior(safety_bits: Option<&[bool]>) -> Box<[u16]> {
    let Some(bits) = safety_bits else {
        return Box::default();
    };
    let mut out = Vec::new();
    for (i, &blocked) in bits.iter().enumerate().skip(1) {
        if !blocked {
            if let Ok(idx) = u16::try_from(i) {
                out.push(idx);
            }
        }
    }
    if out.is_empty() {
        Box::default()
    } else {
        out.into_boxed_slice()
    }
}

/// Reconstructs `unsafe_to_break` / `unsafe_to_concat` for a single cached word.
pub(super) fn single_word_safety(word: &CachedWord) -> Option<Vec<bool>> {
    if word.safe_interior_clusters.is_empty() || word.cluster_count < 2 {
        return None;
    }
    let mut bits = vec![true; word.cluster_count as usize];
    for &idx in word.safe_interior_clusters.iter() {
        if let Some(slot) = bits.get_mut(idx as usize) {
            *slot = false;
        }
    }
    Some(bits)
}

impl CoreTextShaper {
    /// Returns an exact isolated run (`target == context`, up to
    /// `MAX_ISOLATED_RUN_BYTES`) directly from `word_cache` when cached.
    pub(super) fn try_shape_isolated_run(&self, req: &ShapeRequest<'_>) -> Option<ShapedRun> {
        let slice = &req.paragraph[req.target.clone()];
        if slice.is_empty() || slice.len() > MAX_ISOLATED_RUN_BYTES {
            return None;
        }
        let key = WordCacheKey {
            font: req.font,
            lang: req.lang,
            level: req.level,
            features: req.features,
        };
        let cached = self.word_cache.get(&key, slice)?;
        let target_start = req.target.start as u32;
        let mut glyphs = Vec::with_capacity(cached.glyphs.len());
        for g in cached.glyphs.iter() {
            let mut copy = *g;
            copy.cluster += target_start;
            glyphs.push(copy);
        }
        let safety_bits = single_word_safety(cached);
        Some(ShapedRun {
            glyphs: glyphs.into(),
            font: req.font,
            unsafe_to_break: safety_bits.clone(),
            unsafe_to_concat: safety_bits,
        })
    }

    /// Ensures the isolated ASCII `' '` glyph for `key` is shaped and verified
    /// against `sp_gid`, returning the cached `Glyph` template (`cluster = 0`).
    fn verified_space_glyph(&mut self, key: WordCacheKey, sp_gid: CGGlyph) -> Option<Glyph> {
        let sc_key = (key.font, key.lang, key.level, key.features, ' ');
        if let Some(cached) = self.single_char_cache.get(&sc_key) {
            let [g] = cached.glyphs.as_ref() else {
                return None;
            };
            if cached.font == key.font
                && g.id == u32::from(sp_gid)
                && g.x_offset == 0.0
                && g.y_offset == 0.0
                && g.advance >= 0.0
            {
                return Some(*g);
            }
            return None;
        }
        let sp_req = ShapeRequest {
            paragraph: " ",
            shared: None,
            context: 0..1,
            target: 0..1,
            font: key.font,
            features: key.features,
            level: key.level,
            script: exact_layout::Script(0),
            lang: key.lang,
        };
        let shaped = self.shape(&sp_req);
        let [g] = shaped.glyphs.as_ref() else {
            return None;
        };
        if shaped.font == key.font
            && g.id == u32::from(sp_gid)
            && g.x_offset == 0.0
            && g.y_offset == 0.0
            && g.advance >= 0.0
        {
            Some(*g)
        } else {
            None
        }
    }

    /// Attempts to assemble an isolated multi-word LTR run (`target == context`,
    /// `level == 0`) from certified words in `word_cache`, batch-shaping only the
    /// unseen unique words in one `CTLine` call on partial hits (`>= 25%` cached).
    pub(super) fn try_shape_ltr_words(&mut self, req: &ShapeRequest<'_>) -> Option<ShapedRun> {
        let slice = &req.paragraph[req.target.clone()];
        if slice.len() > MAX_FALLBACK_WINDOW_BYTES || !slice.as_bytes().contains(&b' ') {
            return None;
        }
        let key = WordCacheKey {
            font: req.font,
            lang: req.lang,
            level: req.level,
            features: req.features,
        };
        if !self.word_cache.has_bucket(&key) {
            return None;
        }
        let (sp_gid, sp_zero_overhang, sp_self_safe) = {
            let (cert, ct_font) = self.fonts.face_cert(req.font);
            let sp_gid = cert.opentype_safe_space_gid()?;
            let zero_oh = cert.has_zero_left_overhang(ct_font, sp_gid);
            let self_safe = cert.is_space_pair_safe(sp_gid, sp_gid, true);
            (sp_gid, zero_oh, self_safe)
        };
        if !sp_zero_overhang {
            return None;
        }

        // Pass 1: validate every word's edge scalars and count cache hits vs misses.
        let bytes = slice.as_bytes();
        let mut hits = 0usize;
        let mut misses = 0usize;
        let mut has_double_space = false;
        let mut unseen: Vec<&str> = Vec::new();
        {
            let bucket = self.word_cache.buckets.get(&key)?;
            let mut i = 0usize;
            while i < bytes.len() {
                if bytes[i] == b' ' {
                    if i > 0 && bytes[i - 1] == b' ' {
                        has_double_space = true;
                    }
                    i += 1;
                    continue;
                }
                let ws = i;
                while i < bytes.len() && bytes[i] != b' ' {
                    i += 1;
                }
                let we = i;
                if we - ws > MAX_CACHED_WORD_BYTES {
                    return None;
                }
                let word = &slice[ws..we];
                let first_ch = word.chars().next()?;
                let last_ch = word.chars().next_back()?;
                if !is_safe_space_neighbor(first_ch) || !is_safe_space_neighbor(last_ch) {
                    return None;
                }
                if bucket.get(word).is_some_and(|w| w.concat_safe) {
                    hits += 1;
                } else {
                    misses += 1;
                    if !unseen.contains(&word) {
                        unseen.push(word);
                    }
                }
            }
        }
        if has_double_space && !sp_self_safe {
            return None;
        }
        if hits == 0 {
            return None;
        }
        // Only pay for a partial synthetic batch when cache hits eliminate at
        // least 25% of the paragraph's words.
        if misses > 0 && hits * 4 < (hits + misses) {
            return None;
        }
        // Bail out cleanly if inserting unseen words would trigger a cache clear
        // and evict the words we just hit in Pass 1.
        if self.word_cache.len() + unseen.len() > MAX_WORD_CACHE_ENTRIES {
            return None;
        }

        let sp_glyph = self.verified_space_glyph(key, sp_gid)?;

        // Shape all unseen unique words together in ONE compact Core Text line.
        if !unseen.is_empty() {
            let batch_cap: usize = unseen.iter().map(|w| w.len() + 1).sum();
            let mut batch_str = String::with_capacity(batch_cap);
            for (idx, w) in unseen.iter().enumerate() {
                if idx > 0 {
                    batch_str.push(' ');
                }
                batch_str.push_str(w);
            }
            self.scratch.utf16.fill(&batch_str);
            let cf_str = CfString::new(&self.scratch.utf16.units);
            let range = CFRange {
                location: 0,
                length: self.scratch.utf16.units.len() as CFIndex,
            };
            let string = {
                let attrs = self.fonts.attributes(req.font, req.lang);
                CfAttributedString::new(&cf_str, attrs)
            };
            let line = {
                let opts = self.options_for(Some(0));
                CtTypesetter::with_options(&string, opts).line(range, 0.)?
            };
            let glyph_runs = line.glyph_runs();
            if glyph_runs.len() != 1 {
                return None;
            }
            let run = &glyph_runs[0];
            if run.rtl() {
                return None;
            }
            let ct_font = run.font()?;
            if self.fonts.intern(&ct_font) != req.font {
                return None;
            }
            let width = run.width();
            run.copy_into(
                &mut self.scratch.glyphs,
                &mut self.scratch.positions,
                &mut self.scratch.advances,
                &mut self.scratch.indices,
            );
            let advances_sum: f64 = self.scratch.advances.iter().map(|a| a.width).sum();
            if (width - advances_sum).abs() > 1e-3 {
                return None;
            }
            let first_nz = self
                .scratch
                .advances
                .iter()
                .position(|a| a.width != 0.0)
                .unwrap_or(0);
            let mut pen = self
                .scratch
                .positions
                .get(first_nz)
                .map_or(0.0, |pos| pos.x);
            let n = self.scratch.glyphs.len();
            // A scalar can produce more than one glyph. Count the shaped batch.
            if self.word_cache.total_glyphs + n > MAX_WORD_CACHE_GLYPHS {
                return None;
            }
            let mut batch_glyphs = Vec::with_capacity(n);
            for i in 0..n {
                let advance = self.scratch.advances[i].width;
                batch_glyphs.push(Glyph {
                    id: self.scratch.glyphs[i].into(),
                    advance: advance as f32,
                    x_offset: snap_x_offset(self.scratch.positions[i].x - pen),
                    y_offset: self.scratch.positions[i].y as f32,
                    cluster: self.scratch.utf16.byte(self.scratch.indices[i]) as u32,
                });
                pen += advance;
            }
            monotone(&mut batch_glyphs, false, |g| &mut g.cluster);
            let batch_safety = if batch_glyphs.len() > 1 {
                self.certify_ltr_boundaries(
                    req.font,
                    &batch_str,
                    &(0..batch_str.len()),
                    &batch_glyphs,
                )
            } else {
                None
            };
            let all_ok = self.harvest_ltr_words_from_run(
                key,
                sp_gid,
                &batch_str,
                0,
                &batch_glyphs,
                batch_safety.as_deref(),
            );
            if !all_ok {
                return None;
            }
        }

        // Pass 2: assemble exact glyphs and safety bits from the cache.
        let bucket = self.word_cache.buckets.get(&key)?;
        let mut total_glyphs = 0usize;
        let mut total_clusters = 0usize;
        {
            let mut i = 0usize;
            while i < bytes.len() {
                if bytes[i] == b' ' {
                    total_glyphs += 1;
                    total_clusters += 1;
                    i += 1;
                    continue;
                }
                let ws = i;
                while i < bytes.len() && bytes[i] != b' ' {
                    i += 1;
                }
                let cached = bucket.get(&slice[ws..i]).filter(|w| w.concat_safe)?;
                total_glyphs += cached.glyphs.len();
                total_clusters += cached.cluster_count as usize;
            }
        }
        let target_start = req.target.start as u32;
        let mut glyphs = Vec::with_capacity(total_glyphs);
        let mut unsafe_bits = vec![true; total_clusters];
        let mut any_safe = false;
        let mut c_idx = 0usize;
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b' ' {
                if c_idx > 0 {
                    unsafe_bits[c_idx] = false;
                    any_safe = true;
                }
                let mut sp = sp_glyph;
                sp.cluster = target_start + i as u32;
                glyphs.push(sp);
                c_idx += 1;
                i += 1;
                continue;
            }
            let ws = i;
            while i < bytes.len() && bytes[i] != b' ' {
                i += 1;
            }
            let cached = bucket.get(&slice[ws..i]).filter(|w| w.concat_safe)?;
            if c_idx > 0 {
                unsafe_bits[c_idx] = false;
                any_safe = true;
            }
            let word_base = target_start + ws as u32;
            for g in cached.glyphs.iter() {
                let mut copy = *g;
                copy.cluster += word_base;
                glyphs.push(copy);
            }
            for &rel in cached.safe_interior_clusters.iter() {
                unsafe_bits[c_idx + rel as usize] = false;
                any_safe = true;
            }
            c_idx += cached.cluster_count as usize;
        }
        let safety_bits = (total_clusters > 1 && any_safe).then_some(unsafe_bits);
        Some(ShapedRun {
            glyphs: glyphs.into(),
            font: req.font,
            unsafe_to_break: safety_bits.clone(),
            unsafe_to_concat: safety_bits,
        })
    }

    /// Scans an already-shaped single-clean LTR `CTRun` and inserts every
    /// certified space-delimited word into `word_cache`.
    ///
    /// Returns `true` iff every non-space word in `slice` certified cleanly.
    pub(super) fn harvest_ltr_words_from_run(
        &mut self,
        key: WordCacheKey,
        sp_gid: CGGlyph,
        slice: &str,
        base_offset: usize,
        glyphs: &[Glyph],
        safety_bits: Option<&[bool]>,
    ) -> bool {
        if glyphs.is_empty() || slice.is_empty() || slice.len() > MAX_FALLBACK_WINDOW_BYTES {
            return false;
        }
        let bytes = slice.as_bytes();
        let mut all_certified = true;
        let mut g_idx = 0usize;
        let mut c_idx = 0usize;
        let mut prev_cluster_seen = u32::MAX;
        let mut i = 0usize;

        while i < bytes.len() {
            if bytes[i] == b' ' {
                let sp_byte = (base_offset + i) as u32;
                while g_idx < glyphs.len() && glyphs[g_idx].cluster < sp_byte {
                    if glyphs[g_idx].cluster != prev_cluster_seen {
                        c_idx += 1;
                        prev_cluster_seen = glyphs[g_idx].cluster;
                    }
                    g_idx += 1;
                }
                if g_idx >= glyphs.len()
                    || glyphs[g_idx].cluster != sp_byte
                    || glyphs[g_idx].id != u32::from(sp_gid)
                {
                    return false;
                }
                if glyphs[g_idx].cluster != prev_cluster_seen {
                    c_idx += 1;
                    prev_cluster_seen = glyphs[g_idx].cluster;
                }
                g_idx += 1;
                i += 1;
                continue;
            }
            let ws = i;
            while i < bytes.len() && bytes[i] != b' ' {
                i += 1;
            }
            let we = i;
            let abs_ws = (base_offset + ws) as u32;
            let abs_we = (base_offset + we) as u32;
            while g_idx < glyphs.len() && glyphs[g_idx].cluster < abs_ws {
                if glyphs[g_idx].cluster != prev_cluster_seen {
                    c_idx += 1;
                    prev_cluster_seen = glyphs[g_idx].cluster;
                }
                g_idx += 1;
            }
            let g0 = g_idx;
            let word_c0 = c_idx;
            while g_idx < glyphs.len() && glyphs[g_idx].cluster < abs_we {
                if glyphs[g_idx].cluster != prev_cluster_seen {
                    c_idx += 1;
                    prev_cluster_seen = glyphs[g_idx].cluster;
                }
                g_idx += 1;
            }
            let g1 = g_idx;
            let word_c_count = c_idx - word_c0;
            let word = &slice[ws..we];
            if we - ws > MAX_CACHED_WORD_BYTES || g0 == g1 || word_c_count == 0 {
                all_certified = false;
                continue;
            }
            if self
                .word_cache
                .get(&key, word)
                .is_some_and(|w| w.concat_safe)
            {
                continue;
            }
            // Verify surrounding glyphs are `sp_gid` and edge clusters are
            // single-glyph, single-scalar, space-pair-safe, zero-left-overhang.
            let edges_ok = (|| -> Option<bool> {
                if g0 > 0 && glyphs[g0 - 1].id != u32::from(sp_gid) {
                    return Some(false);
                }
                if g1 < glyphs.len() && glyphs[g1].id != u32::from(sp_gid) {
                    return Some(false);
                }
                let first_g = glyphs[g0];
                let last_g = glyphs[g1 - 1];
                if first_g.cluster != abs_ws || first_g.advance < 0.0 || first_g.x_offset != 0.0 {
                    return Some(false);
                }
                // First cluster must be single-glyph and single-scalar.
                let first_ch = word.chars().next()?;
                if !is_safe_space_neighbor(first_ch) {
                    return Some(false);
                }
                if g0 + 1 < g1 {
                    let next_cl = glyphs[g0 + 1].cluster;
                    if next_cl != abs_ws + first_ch.len_utf8() as u32 {
                        return Some(false);
                    }
                } else if first_ch.len_utf8() != word.len() {
                    return Some(false);
                }
                // Last cluster must be single-glyph and single-scalar.
                let last_ch = word.chars().next_back()?;
                if !is_safe_space_neighbor(last_ch) {
                    return Some(false);
                }
                let expected_last_cl = abs_we - last_ch.len_utf8() as u32;
                if last_g.cluster != expected_last_cl {
                    return Some(false);
                }
                if g1 - g0 >= 2 && glyphs[g1 - 2].cluster == last_g.cluster {
                    return Some(false);
                }
                let first_gid = CGGlyph::try_from(first_g.id).ok()?;
                let last_gid = CGGlyph::try_from(last_g.id).ok()?;
                let (cert, ct_font) = self.fonts.face_cert(key.font);
                let ok = cert.is_space_pair_safe(sp_gid, first_gid, false)
                    && cert.is_space_pair_safe(last_gid, sp_gid, true)
                    && cert.has_zero_left_overhang(ct_font, first_gid);
                Some(ok)
            })()
            .unwrap_or(false);
            if !edges_ok {
                all_certified = false;
                continue;
            }
            let Ok(cluster_count) = u16::try_from(word_c_count) else {
                all_certified = false;
                continue;
            };
            let mut copy = Vec::with_capacity(g1 - g0);
            for g in &glyphs[g0..g1] {
                let mut cg = *g;
                cg.cluster -= abs_ws;
                copy.push(cg);
            }
            let safe_interior = if let Some(bits) = safety_bits {
                let mut safe = Vec::new();
                for rel in 1..word_c_count {
                    if bits.get(word_c0 + rel) == Some(&false) {
                        safe.push(rel as u16);
                    }
                }
                if safe.is_empty() {
                    Box::default()
                } else {
                    safe.into_boxed_slice()
                }
            } else {
                Box::default()
            };
            self.word_cache.insert(
                key,
                word,
                CachedWord {
                    glyphs: copy.into_boxed_slice(),
                    cluster_count,
                    safe_interior_clusters: safe_interior,
                    concat_safe: true,
                },
            );
        }
        all_certified && g_idx == glyphs.len()
    }

    /// Caches an exact isolated `shape()` result (`target == context`) strictly
    /// for exact isolated hits (`concat_safe = false`).
    pub(super) fn insert_isolated_run(&mut self, req: &ShapeRequest<'_>, shaped: &ShapedRun) {
        if shaped.font != req.font || shaped.glyphs.is_empty() {
            return;
        }
        let slice = &req.paragraph[req.target.clone()];
        if slice.is_empty() || slice.len() > MAX_ISOLATED_RUN_BYTES {
            return;
        }
        let key = WordCacheKey {
            font: req.font,
            lang: req.lang,
            level: req.level,
            features: req.features,
        };
        if self.word_cache.get(&key, slice).is_some() {
            return;
        }
        let Ok(cluster_count) = u16::try_from(count_clusters(&shaped.glyphs)) else {
            return;
        };
        let target_start = req.target.start as u32;
        let mut copy = Vec::with_capacity(shaped.glyphs.len());
        for g in shaped.glyphs.iter() {
            let mut cg = *g;
            cg.cluster = cg.cluster.saturating_sub(target_start);
            copy.push(cg);
        }
        let safe_interior = extract_safe_interior(shaped.unsafe_to_break.as_deref());
        self.word_cache.insert(
            key,
            slice,
            CachedWord {
                glyphs: copy.into_boxed_slice(),
                cluster_count,
                safe_interior_clusters: safe_interior,
                concat_safe: false,
            },
        );
    }

    /// Attempts to resolve and shape space-separated single-script prose (e.g.
    /// Korean, Arabic, Hebrew, Devanagari) using learned cascade faces + `cmap`
    /// verification and `word_cache`, shaping only unseen unique words in ONE
    /// Core Text `CTLine` call (or zero Core Text calls on full cache hits).
    pub(super) fn try_coalesced_fallback(
        &mut self,
        text: &str,
        requested: FontId,
        lang: Lang,
        features: FeatureSetId,
    ) -> Option<Vec<(Range<usize>, FontId)>> {
        if text.len() > MAX_FALLBACK_WINDOW_BYTES {
            return None;
        }
        let req_mask = self.fonts.ascii_cmap_mask(requested)?;
        let has_char_map = self.cascade_chars.contains_key(&(requested, lang));

        let mut out: Vec<(Range<usize>, FontId)> = Vec::new();
        let mut fb_font: Option<FontId> = None;
        let mut fb_runs = 0usize;
        let mut inferred_rtl: Option<bool> = None;
        let mut has_non_ascii_requested = false;
        for (byte, ch) in text.char_indices() {
            let end = byte + ch.len_utf8();
            let font = if ch.is_ascii() {
                let b = ch as u8;
                if !(0x20..=0x7E).contains(&b)
                    || (req_mask[(b as usize) >> 6] & (1u64 << ((b as usize) & 63))) == 0
                {
                    return None;
                }
                requested
            } else if is_western_typography_punct(ch) && self.fonts.covers_char(requested, ch) {
                has_non_ascii_requested = true;
                requested
            } else {
                if !is_coalescable_script_char(ch) {
                    return None;
                }
                let f = if let Some(exact) = has_char_map
                    .then(|| {
                        self.cascade_chars
                            .get(&(requested, lang))?
                            .get(&ch)
                            .copied()
                    })
                    .flatten()
                {
                    exact
                } else {
                    let sg = coalesce_script_core(ch)?;
                    let learned_f = (*self.cascade_scripts.get(&(requested, lang, sg))?)?;
                    if self.fonts.covers_char(requested, ch)
                        || !self.fonts.covers_char(learned_f, ch)
                    {
                        return None;
                    }
                    learned_f
                };
                if f == requested || fb_font.is_some_and(|prev| prev != f) {
                    return None;
                }
                let ch_rtl = matches!(ch as u32, 0x0591..=0x05F4 | 0x0600..=0x06FF);
                if inferred_rtl.is_some_and(|prev| prev != ch_rtl) {
                    return None;
                }
                inferred_rtl = Some(ch_rtl);
                fb_font = Some(f);
                f
            };
            match out.last_mut() {
                Some(last) if last.1 == font => last.0.end = end,
                _ => {
                    if font != requested {
                        fb_runs += 1;
                    }
                    out.push((byte..end, font));
                }
            }
        }
        if fb_runs < 2 {
            return None;
        }
        let fb_font = fb_font?;
        let rtl_hint = inferred_rtl?;

        // Prove the fallback face is inspectable OpenType with an untouched space glyph.
        let sp_gid = {
            let (cert, _) = self.fonts.face_cert(fb_font);
            cert.opentype_safe_space_gid()?
        };

        // Check `word_cache` first: if all `fb_font` words are cached, skip Core Text
        // completely (0 CTLine calls); if partially cached, shape only unique misses.
        let cache_key = WordCacheKey {
            font: fb_font,
            lang,
            level: BidiLevel(if rtl_hint { 1 } else { 0 }),
            features,
        };
        let mut missing_words: Vec<&str> = Vec::new();
        for (r, f) in &out {
            if *f == fb_font {
                let w = &text[r.clone()];
                if self.word_cache.get(&cache_key, w).is_none() && !missing_words.contains(&w) {
                    missing_words.push(w);
                }
            }
        }
        if missing_words.is_empty() {
            return Some(out);
        }

        // Build the compact batch buffer (either only unique unseen words on a
        // partial hit, or the full `fb_font` span with ASCII replaced by `' '`).
        let mut batch_storage = String::new();
        let mut word_ranges: Vec<(Range<usize>, Range<usize>)> =
            Vec::with_capacity(missing_words.len());
        let (batch_text, is_partial): (&str, bool) = if missing_words.len() < fb_runs
            && self.word_cache.len() + missing_words.len() < MAX_WORD_CACHE_ENTRIES
        {
            let cap: usize = missing_words.iter().map(|w| w.len() + 1).sum();
            batch_storage.reserve(cap);
            for (idx, w) in missing_words.iter().enumerate() {
                if idx > 0 {
                    batch_storage.push(' ');
                }
                let start = batch_storage.len();
                batch_storage.push_str(w);
                let end = batch_storage.len();
                word_ranges.push((start..end, start..end));
            }
            self.scratch.utf16.fill(&batch_storage);
            (&batch_storage, true)
        } else {
            let span_start = out.iter().find(|r| r.1 == fb_font)?.0.start;
            let span_end = out.iter().rfind(|r| r.1 == fb_font)?.0.end;
            self.scratch.utf16.fill(&text[span_start..span_end]);
            for u in &mut self.scratch.utf16.units {
                if *u < 0x80 || (has_non_ascii_requested && (0x2010..=0x2027).contains(u)) {
                    *u = 0x20;
                }
            }
            for (r, f) in &out {
                if *f == fb_font {
                    word_ranges.push(((r.start - span_start)..(r.end - span_start), r.clone()));
                }
            }
            (&text[span_start..span_end], false)
        };

        let cf_str = CfString::new(&self.scratch.utf16.units);
        let string = {
            let attrs = self.fonts.attributes(fb_font, lang);
            CfAttributedString::new(&cf_str, attrs)
        };
        let line = CtLine::from_attributed(&string);
        let glyph_runs = line.glyph_runs();
        if glyph_runs.len() != 1 {
            return None;
        }
        let run = &glyph_runs[0];
        let ct_font = run.font()?;
        if self.fonts.intern(&ct_font) != fb_font {
            return None;
        }
        let rtl = run.rtl();
        if rtl != rtl_hint {
            return None;
        }
        let width = run.width();
        run.copy_into(
            &mut self.scratch.glyphs,
            &mut self.scratch.positions,
            &mut self.scratch.advances,
            &mut self.scratch.indices,
        );
        let advances_sum: f64 = self.scratch.advances.iter().map(|a| a.width).sum();
        if (width - advances_sum).abs() > 1e-3 {
            return None;
        }
        let first_nz = self
            .scratch
            .advances
            .iter()
            .position(|a| a.width != 0.0)
            .unwrap_or(0);
        let mut pen = self
            .scratch
            .positions
            .get(first_nz)
            .map_or(0.0, |pos| pos.x);
        let n = self.scratch.glyphs.len();
        let mut all_glyphs = Vec::with_capacity(n);
        for i in 0..n {
            let advance = self.scratch.advances[i].width;
            let byte = self.scratch.utf16.byte(self.scratch.indices[i]);
            all_glyphs.push(Glyph {
                id: self.scratch.glyphs[i].into(),
                advance: advance as f32,
                x_offset: snap_x_offset(self.scratch.positions[i].x - pen),
                y_offset: self.scratch.positions[i].y as f32,
                cluster: byte as u32,
            });
            pen += advance;
        }

        // Partition the single CTRun into certified per-word entries, verifying
        // every separator glyph is `sp_gid` with zero pair interaction.
        let mut extracted: Vec<(Range<usize>, Range<usize>, Vec<Glyph>, bool)> =
            Vec::with_capacity(word_ranges.len());
        let mut g_idx = 0usize;
        {
            let (cert, ct_font) = self.fonts.face_cert(fb_font);
            let mut step_range =
                |b_os: usize,
                 b_oe: usize,
                 orig: Range<usize>|
                 -> Option<Option<(Range<usize>, Range<usize>, Vec<Glyph>, bool)>> {
                    while g_idx < all_glyphs.len() {
                        let c = all_glyphs[g_idx].cluster as usize;
                        if c >= b_os && c < b_oe {
                            break;
                        }
                        if all_glyphs[g_idx].id != u32::from(sp_gid) {
                            return None;
                        }
                        g_idx += 1;
                    }
                    let word_g0 = g_idx;
                    while g_idx < all_glyphs.len() {
                        let c = all_glyphs[g_idx].cluster as usize;
                        if c < b_os || c >= b_oe {
                            break;
                        }
                        g_idx += 1;
                    }
                    let word_g1 = g_idx;
                    if word_g0 == word_g1 {
                        return None;
                    }
                    if word_g0 > 0 && all_glyphs[word_g0 - 1].id != u32::from(sp_gid) {
                        return None;
                    }
                    if word_g1 < all_glyphs.len() && all_glyphs[word_g1].id != u32::from(sp_gid) {
                        return None;
                    }
                    let word_str = &batch_text[b_os..b_oe];
                    let rtl_ends_with_mark = rtl
                        && word_str.chars().next_back().is_some_and(|c| {
                            matches!(
                                c as u32,
                                0x0591..=0x05C7 | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06ED
                            )
                        });
                    if rtl_ends_with_mark || all_glyphs[word_g0].advance < 0.0 {
                        return Some(None);
                    }
                    let first_gid = CGGlyph::try_from(all_glyphs[word_g0].id).ok()?;
                    if word_g0 > 0
                        && (!cert.is_space_pair_safe(sp_gid, first_gid, false)
                            || !cert.is_space_pair_safe(first_gid, sp_gid, true))
                    {
                        return Some(None);
                    }
                    if word_g1 < all_glyphs.len() {
                        let last_gid = CGGlyph::try_from(all_glyphs[word_g1 - 1].id).ok()?;
                        if !cert.is_space_pair_safe(last_gid, sp_gid, true)
                            || !cert.is_space_pair_safe(sp_gid, last_gid, false)
                        {
                            return Some(None);
                        }
                    }
                    let cache_eligible = word_str.len() <= MAX_CACHED_WORD_BYTES
                        && all_glyphs[word_g0].x_offset == 0.0
                        && (rtl || cert.has_zero_left_overhang(ct_font, first_gid));
                    let mut gs = Vec::with_capacity(word_g1 - word_g0);
                    for g in &all_glyphs[word_g0..word_g1] {
                        let mut copy = *g;
                        copy.cluster -= b_os as u32;
                        gs.push(copy);
                    }
                    monotone(&mut gs, rtl, |g| &mut g.cluster);
                    Some(Some((b_os..b_oe, orig, gs, cache_eligible)))
                };

            if rtl {
                for (b_r, orig) in word_ranges.iter().rev() {
                    if let Some(item) = step_range(b_r.start, b_r.end, orig.clone())? {
                        extracted.push(item);
                    }
                }
                extracted.reverse();
            } else {
                for (b_r, orig) in &word_ranges {
                    if let Some(item) = step_range(b_r.start, b_r.end, orig.clone())? {
                        extracted.push(item);
                    }
                }
            }
        }
        if g_idx != all_glyphs.len() {
            return None;
        }

        // Insert certified words into `word_cache` (so subsequent paragraphs and
        // immediate `shape()` calls serve them in O(1)); keep non-cacheable
        // coalesced words in `fallback_windows` so nothing is re-shaped.
        if !is_partial && self.word_cache.len() + extracted.len() >= MAX_WORD_CACHE_ENTRIES {
            self.word_cache.clear();
        }
        let mut overflow_runs = Vec::new();
        for (b_r, orig, gs, cache_eligible) in extracted {
            let word_str = &batch_text[b_r.clone()];
            if cache_eligible {
                if let Ok(cluster_count) = u16::try_from(count_clusters(&gs)) {
                    let is_hangul = !rtl
                        && word_str
                            .chars()
                            .next()
                            .is_some_and(|c| (0xAC00..=0xD7A3).contains(&(c as u32)));
                    let safety_bits = if is_hangul && gs.len() > 1 {
                        self.certify_ltr_boundaries(fb_font, word_str, &(0..word_str.len()), &gs)
                    } else {
                        None
                    };
                    let safe_interior = extract_safe_interior(safety_bits.as_deref());
                    self.word_cache.insert(
                        cache_key,
                        word_str,
                        CachedWord {
                            glyphs: gs.into_boxed_slice(),
                            cluster_count,
                            safe_interior_clusters: safe_interior,
                            concat_safe: false,
                        },
                    );
                    continue;
                }
            }
            overflow_runs.push(CachedFallbackRun {
                bytes: if is_partial { b_r } else { orig },
                font: fb_font,
                rtl,
                single_clean: !rtl,
                glyphs: Some(gs),
                sub_cursor: 0,
            });
        }
        if !overflow_runs.is_empty() {
            if self.fallback_windows.len() >= MAX_FALLBACK_WINDOWS {
                self.fallback_windows.pop_front();
            }
            self.fallback_windows.push_back(FallbackWindow {
                text: if is_partial {
                    batch_storage
                } else {
                    text.to_owned()
                },
                lang,
                features,
                runs: overflow_runs,
                cursor: 0,
            });
        }
        Some(out)
    }
}

#[cfg(test)]
#[path = "word_cache_tests.rs"]
mod tests;
