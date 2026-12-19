//! Core Text behind the engine's shaping boundary (LLP 1186 §5.4). The
//! request's context is the typesetter's whole string, the embedding level
//! is forced, and the target's glyphs are the line Core Text makes of it.
use crate::{
    certify::{is_safe_cjk_or_kana_slice, is_safe_space_neighbor, is_safe_thai_base, FaceSafety},
    ffi::*,
    Fonts,
};
use exact_layout::{
    BidiLevel, FeatureSetId, FontId, FontMetrics, FontStyle, Glyph, Lang, Segmentation,
    ShapeRequest, ShapedRun, Shaper, ShaperCapabilities,
};
use std::{
    collections::{HashMap, VecDeque},
    ops::Range,
};

mod word_cache;
use word_cache::{WordCache, WordCacheKey};

/// Maximum number of recent `fallback()` windows retained for immediate `shape()` reuse.
const MAX_FALLBACK_WINDOWS: usize = 4;
/// Maximum UTF-8 byte length of a single `fallback()` window retained in cache.
const MAX_FALLBACK_WINDOW_BYTES: usize = 4096;
/// Maximum number of cached isolated single-scalar shaping results per session.
const MAX_SINGLE_CHAR_CACHE: usize = 2048;

#[derive(Default)]
struct ShapeScratch {
    utf16: Utf16,
    glyphs: Vec<CGGlyph>,
    positions: Vec<CGPoint>,
    advances: Vec<CGSize>,
    indices: Vec<CFIndex>,
    overhang_batch: Vec<CGGlyph>,
    clusters: Vec<(usize, usize, usize)>,
    candidates: Vec<(usize, CGGlyph)>,
}

struct CachedFallbackRun {
    /// Byte range inside `FallbackWindow::text`.
    bytes: Range<usize>,
    font: FontId,
    rtl: bool,
    /// `true` when `!rtl` and `(width - sum_advances).abs() <= 1e-3`.
    single_clean: bool,
    /// Glyphs with cluster offsets relative to `bytes.start` (`None` once moved out
    /// by an exact 1-to-1 `try_reuse_fallback` hit).
    glyphs: Option<Vec<Glyph>>,
    /// Cursor inside `0..bytes.len()` for sequential certified sub-slicing.
    sub_cursor: usize,
}

struct FallbackWindow {
    text: String,
    lang: Lang,
    features: FeatureSetId,
    runs: Vec<CachedFallbackRun>,
    cursor: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum CoalesceScript {
    Hebrew,
    Arabic,
    Devanagari,
    Hangul,
}

/// Core script block for `cmap`-verified script-wide cascade learning (excludes
/// Arabic-Extended / Urdu codepoints `0x0671..=0x06FF` which may cascade to a
/// distinct face).
#[inline]
pub(super) fn coalesce_script_core(ch: char) -> Option<CoalesceScript> {
    match ch as u32 {
        0x0591..=0x05F4 => Some(CoalesceScript::Hebrew),
        0x060C | 0x061B | 0x061F | 0x0621..=0x065F | 0x0660..=0x0669 => {
            Some(CoalesceScript::Arabic)
        }
        0x0900..=0x097F => Some(CoalesceScript::Devanagari),
        0xAC00..=0xD7A3 => Some(CoalesceScript::Hangul),
        _ => None,
    }
}

/// Common Western typographic punctuation (dashes, curly quotes, ellipsis)
/// covered directly by standard Latin UI faces without Core Text fallback.
#[inline]
pub(super) fn is_western_typography_punct(ch: char) -> bool {
    matches!(ch as u32, 0x2010..=0x2027)
}

#[derive(Default)]
pub struct CoreTextShaper {
    pub fonts: Fonts,
    /// Bounded session-local cache for isolated single-scalar shaping runs
    /// (`target == context`, 1 Unicode scalar), exact on all faces including
    /// AAT and emoji because no neighbor context exists.
    single_char_cache: HashMap<(FontId, Lang, BidiLevel, FeatureSetId, char), ShapedRun>,
    /// Exact isolated runs and words certified for assembly across spaces.
    word_cache: WordCache,
    /// Cached Core Text typesetter option dictionaries: `[None, Some(0), Some(1)]`.
    typesetter_opts: [Option<CfDictionary>; 3],
    /// Cached options for rare forced embedding levels `>= 2`.
    extra_opts: HashMap<u8, CfDictionary>,
    /// Cached empty `CFString` used to release paragraph text from reused tokenizers.
    empty_cf: Option<CfString>,
    /// Reused per-language `CFStringTokenizer` handles avoiding dictionary reloads.
    tokenizers: HashMap<Lang, Option<CfTokenizer>>,
    /// Reusable extraction buffers avoiding per-call heap allocations.
    scratch: ShapeScratch,
    /// Bounded transient buffer of recent `fallback()` `CTLine` runs reused by
    /// the immediately following isolated `shape()` pass in `Prepared::new`.
    fallback_windows: VecDeque<FallbackWindow>,
    /// Session-local `(requested_font, lang)` -> exact `char -> FontId` cascade map
    /// learned directly from Core Text `fallback()` runs for space-separated scripts.
    cascade_chars: HashMap<(FontId, Lang), HashMap<char, FontId>>,
    /// Session-local `(requested_font, lang, CoalesceScript)` -> unique learned
    /// fallback `FontId` (`None` if conflicting faces were ever observed).
    cascade_scripts: HashMap<(FontId, Lang, CoalesceScript), Option<FontId>>,
}

/// `text` in one font and language, as an attributed string.
pub(crate) fn attributed(
    utf16: &[u16],
    font: &CtFont,
    lang: Option<&CfString>,
) -> CfAttributedString {
    let mut out = CfMutableAttributedString::new(utf16);
    let all = out.all();
    out.set_font(all, font);
    if let Some(lang) = lang {
        out.set_language(all, lang);
    }
    out.freeze()
}

/// Snaps sub-nanopixel floating-point cancellation noise (`|x| < 1e-9`) from
/// `CTRun` baseline subtraction to exact `0.0`.
#[inline]
fn snap_x_offset(x_off: f64) -> f32 {
    if x_off.abs() < 1e-9 {
        0.0
    } else {
        x_off as f32
    }
}

/// Non-ASCII scalars in space-separated scripts where Core Text splits words
/// around ASCII spaces when the authored face covers ASCII.
#[inline]
fn is_coalescable_script_char(ch: char) -> bool {
    matches!(
        ch as u32,
        // Hebrew letters & marks.
        0x0591..=0x05F4
            // Arabic letters & marks (excluding U+061C ALM bidi control).
            | 0x0600..=0x061B
            | 0x061D..=0x06FF
            // Devanagari letters, matras, and dandas.
            | 0x0900..=0x097F
            // Hangul Syllables.
            | 0xAC00..=0xD7A3
    )
}

/// Non-combining standalone base letters and pictographs that cannot alter an
/// adjacent LTR `CTRun` (in a different `CTFont`) whose touching edge is `' '`.
#[inline]
fn is_safe_ltr_space_edge_neighbor(ch: char) -> bool {
    matches!(
        ch as u32,
        // Hebrew & Arabic base letters (no marks/controls).
        0x05D0..=0x05EA
            | 0x0621..=0x064A
            // Devanagari base letters/vowels.
            | 0x0904..=0x0939
            // Standalone pictographs / emoji (no ZWJ/VS/skin-tone modifiers).
            | 0x2600..=0x27BF
            | 0x1F300..=0x1F3FA
            | 0x1F400..=0x1F9FF
            | 0x1FA70..=0x1FAFF
    )
}

/// CJK punctuation standing outside an untouched Han/Kana sub-slice.
#[inline]
fn is_cjk_punct_outside(ch: char) -> bool {
    matches!(ch, '、' | '。' | '・' | '，' | '．')
}
/// Whether `ch` can undergo Core Text line-edge or adjacent-punctuation
/// compression (CJK fullwidth punctuation and quotes) even across `CTFont`
/// boundaries.
#[inline]
fn is_cjk_compressible_edge(ch: char) -> bool {
    matches!(
        ch as u32,
        0x2018..=0x201F | 0x3000..=0x303F | 0xFF00..=0xFF65
    )
}

/// Whether `ch` standing immediately outside a `CTRun` (in a different `CTFont`)
/// during `fallback()` cannot alter the run's shaping (joining, mark attachment,
/// or variation/emoji sequences).
#[inline]
fn is_safe_fallback_neighbor(ch: char, run_rtl: bool) -> bool {
    // Core Text can add spacing next to CJK text on either edge of a
    // Latin or numeric run. That spacing is absent in isolated shaping.
    matches!(ch as u32, 0x0020..=0x007E | 0x200B | 0x2010..=0x2027)
        || !run_rtl && matches!(ch as u32, 0x0964..=0x0965 | 0x104A..=0x104B | 0x17D4..=0x17DA)
}

impl CoreTextShaper {
    /// Clears session-local shaping, word, fallback, and font caches after a
    /// host environment change (Dynamic Type, Bold Text, locale, or registered
    /// font change) so subsequent layouts re-shape with fresh system faces (`P12`).
    pub fn reset_session_caches(&mut self) {
        self.single_char_cache.clear();
        self.word_cache.clear();
        self.fallback_windows.clear();
        self.cascade_chars.clear();
        self.cascade_scripts.clear();
        self.tokenizers.clear();
        self.fonts.clear_environment_caches();
    }

    fn options_for(&mut self, level: Option<u8>) -> &CfDictionary {
        match level {
            None => self.typesetter_opts[0].get_or_insert_with(|| CtTypesetter::options(None)),
            Some(0) => {
                self.typesetter_opts[1].get_or_insert_with(|| CtTypesetter::options(Some(0)))
            }
            Some(1) => {
                self.typesetter_opts[2].get_or_insert_with(|| CtTypesetter::options(Some(1)))
            }
            Some(lvl) => self
                .extra_opts
                .entry(lvl)
                .or_insert_with(|| CtTypesetter::options(Some(lvl))),
        }
    }

    /// Attempts to serve an isolated `shape()` request (`target == context`)
    /// directly from a `CTRun` already shaped during the preceding `fallback()`.
    fn try_reuse_fallback(&mut self, req: &ShapeRequest<'_>, rtl: bool) -> Option<ShapedRun> {
        let slice = &req.paragraph[req.target.clone()];
        let target_start = req.target.start as u32;

        // First search for an exact single-CTRun match (newest window first).
        for w_idx in (0..self.fallback_windows.len()).rev() {
            let win = &mut self.fallback_windows[w_idx];
            if win.lang != req.lang || win.features != req.features || win.runs.is_empty() {
                continue;
            }
            let n = win.runs.len();
            let start_i = win.cursor % n;
            for step in 0..n {
                let r_idx = (start_i + step) % n;
                let run = &mut win.runs[r_idx];
                if run.font == req.font
                    && run.rtl == rtl
                    && run.bytes.len() == slice.len()
                    && run.glyphs.is_some()
                    && &win.text[run.bytes.clone()] == slice
                {
                    let single_clean = run.single_clean;
                    let mut glyphs = run.glyphs.take().unwrap();
                    for g in &mut glyphs {
                        g.cluster += target_start;
                    }
                    win.cursor = (r_idx + 1) % n;
                    let safety_bits = if single_clean && glyphs.len() > 1 {
                        self.certify_ltr_boundaries(req.font, req.paragraph, &req.target, &glyphs)
                    } else {
                        None
                    };
                    return Some(ShapedRun {
                        glyphs: glyphs.into(),
                        font: req.font,
                        unsafe_to_break: safety_bits.clone(),
                        unsafe_to_concat: safety_bits,
                    });
                }
            }
        }

        // Second, for LTR requests, attempt a fail-closed certified sub-slice
        // from an OpenType single-clean LTR CTRun (e.g. Japanese Han/Kana split).
        if rtl {
            return None;
        }
        let mut found: Option<(usize, usize, usize, usize, usize, usize)> = None;
        'outer: for w_idx in (0..self.fallback_windows.len()).rev() {
            let win = &self.fallback_windows[w_idx];
            if win.lang != req.lang || win.features != req.features {
                continue;
            }
            for (r_idx, run) in win.runs.iter().enumerate() {
                let Some(run_glyphs) = run.glyphs.as_deref() else {
                    continue;
                };
                if !run.single_clean || run.font != req.font || slice.len() >= run.bytes.len() {
                    continue;
                }
                let run_text = &win.text[run.bytes.clone()];
                let local_start = if run.sub_cursor + slice.len() <= run_text.len()
                    && run_text[run.sub_cursor..].starts_with(slice)
                {
                    Some(run.sub_cursor)
                } else if run.sub_cursor < run_text.len() {
                    run_text[run.sub_cursor..]
                        .find(slice)
                        .map(|off| run.sub_cursor + off)
                } else {
                    None
                };
                let Some(local_start) = local_start else {
                    continue;
                };
                let local_end = local_start + slice.len();
                let g_start = run_glyphs.partition_point(|g| (g.cluster as usize) < local_start);
                let g_end = run_glyphs.partition_point(|g| (g.cluster as usize) < local_end);
                if g_start < g_end {
                    found = Some((w_idx, r_idx, local_start, local_end, g_start, g_end));
                    break 'outer;
                }
            }
        }

        let (w_idx, r_idx, local_start, local_end, g_start, g_end) = found?;
        let certified = self.certify_fallback_subslice(
            w_idx,
            r_idx,
            req.font,
            local_start,
            local_end,
            g_start,
            g_end,
        );
        self.fallback_windows[w_idx].runs[r_idx].sub_cursor = local_end;
        if !certified {
            return None;
        }
        let run = &self.fallback_windows[w_idx].runs[r_idx];
        let run_glyphs = run.glyphs.as_deref()?;
        let mut glyphs = Vec::with_capacity(g_end - g_start);
        for g in &run_glyphs[g_start..g_end] {
            let mut copy = *g;
            copy.cluster = copy.cluster - local_start as u32 + target_start;
            glyphs.push(copy);
        }
        let safety_bits = if glyphs.len() > 1 {
            self.certify_ltr_boundaries(req.font, req.paragraph, &req.target, &glyphs)
        } else {
            None
        };
        Some(ShapedRun {
            glyphs: glyphs.into(),
            font: req.font,
            unsafe_to_break: safety_bits.clone(),
            unsafe_to_concat: safety_bits,
        })
    }

    /// Fail-closed check proving both interior cut edges of `local_start..local_end`
    /// inside a cached LTR single-clean `CTRun` have zero table interaction and zero
    /// left overhang on the right-hand glyph.
    #[allow(clippy::too_many_arguments)]
    fn certify_fallback_subslice(
        &mut self,
        w_idx: usize,
        r_idx: usize,
        font_id: FontId,
        local_start: usize,
        local_end: usize,
        g_start: usize,
        g_end: usize,
    ) -> bool {
        let win = &self.fallback_windows[w_idx];
        let run = &win.runs[r_idx];
        let run_text = &win.text[run.bytes.clone()];
        let Some(glyphs) = run.glyphs.as_deref() else {
            return false;
        };

        // Collect the up to 2 interior cuts `(is_start_cut, prev_ch, prev_gid, cur_ch, cur_gid)`.
        let mut cuts = [(false, char::default(), 0u16, char::default(), 0u16); 2];
        let mut n_cuts = 0usize;

        let check_cut = |is_start: bool,
                         cut_byte: usize,
                         g_idx: usize|
         -> Option<(bool, char, u16, char, u16)> {
            if g_idx == 0 || g_idx >= glyphs.len() {
                return None;
            }
            let prev_g = glyphs[g_idx - 1];
            let cur_g = glyphs[g_idx];
            if cur_g.cluster as usize != cut_byte {
                return None;
            }
            // Require single-glyph clusters on both sides of the cut.
            if g_idx >= 2 && glyphs[g_idx - 2].cluster == prev_g.cluster {
                return None;
            }
            if g_idx + 1 < glyphs.len() && glyphs[g_idx + 1].cluster == cur_g.cluster {
                return None;
            }
            let prev_ch = run_text[..cut_byte].chars().next_back()?;
            let cur_ch = run_text[cut_byte..].chars().next()?;
            if prev_g.cluster as usize != cut_byte - prev_ch.len_utf8() {
                return None;
            }
            let prev_gid = CGGlyph::try_from(prev_g.id).ok()?;
            let cur_gid = CGGlyph::try_from(cur_g.id).ok()?;
            if is_start && cur_g.x_offset != 0.0 {
                return None;
            }
            if !is_start && prev_g.x_offset != 0.0 {
                return None;
            }
            Some((is_start, prev_ch, prev_gid, cur_ch, cur_gid))
        };

        if local_start > 0 {
            let Some(cut) = check_cut(true, local_start, g_start) else {
                return false;
            };
            cuts[n_cuts] = cut;
            n_cuts += 1;
        }
        if local_end < run_text.len() {
            let Some(cut) = check_cut(false, local_end, g_end) else {
                return false;
            };
            cuts[n_cuts] = cut;
            n_cuts += 1;
        }

        let (cert, ct_font) = self.fonts.face_cert(font_id);
        if matches!(cert.safety, FaceSafety::Unsafe) {
            return false;
        }
        for &(is_start, prev_ch, prev_gid, cur_ch, cur_gid) in &cuts[..n_cuts] {
            let table_safe = if cur_ch == ' ' {
                cert.is_space_pair_safe(prev_gid, cur_gid, true) && is_safe_space_neighbor(prev_ch)
            } else if prev_ch == ' ' {
                cert.is_space_pair_safe(prev_gid, cur_gid, false) && is_safe_space_neighbor(cur_ch)
            } else if is_safe_cjk_or_kana_slice(prev_ch) && is_safe_cjk_or_kana_slice(cur_ch) {
                cert.is_glyph_untouched(prev_gid) && cert.is_glyph_untouched(cur_gid)
            } else if is_start && is_cjk_punct_outside(prev_ch) && is_safe_cjk_or_kana_slice(cur_ch)
            {
                cert.is_glyph_untouched(cur_gid)
            } else if !is_start
                && is_safe_cjk_or_kana_slice(prev_ch)
                && is_cjk_punct_outside(cur_ch)
            {
                cert.is_glyph_untouched(prev_gid)
            } else {
                false
            };
            if !table_safe || (is_start && !cert.has_zero_left_overhang(ct_font, cur_gid)) {
                return false;
            }
            if !is_start
                && !is_cjk_punct_outside(cur_ch)
                && !cert.has_zero_left_overhang(ct_font, cur_gid)
            {
                return false;
            }
        }
        true
    }
}

impl Shaper for CoreTextShaper {
    fn shape(&mut self, req: &ShapeRequest<'_>) -> ShapedRun {
        let empty = |font| ShapedRun {
            glyphs: Box::default(),
            font,
            unsafe_to_break: None,
            unsafe_to_concat: None,
        };
        if req.target.is_empty() || !req.is_valid() {
            return empty(req.font);
        }
        let is_isolated = req.target == req.context;
        let single_char = if is_isolated && req.target.len() <= 4 {
            let s = &req.paragraph[req.target.clone()];
            let mut chars = s.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => Some(ch),
                _ => None,
            }
        } else {
            None
        };
        if let Some(ch) = single_char {
            let key = (req.font, req.lang, req.level, req.features, ch);
            if let Some(cached) = self.single_char_cache.get(&key) {
                let mut out = cached.clone();
                for g in out.glyphs.iter_mut() {
                    g.cluster = req.target.start as u32;
                }
                return out;
            }
        }
        let rtl = req.level.0 & 1 == 1;
        if is_isolated && single_char != Some(' ') {
            if let Some(reused) = self.try_reuse_fallback(req, rtl) {
                return reused;
            }
        }
        if is_isolated && single_char.is_none() {
            if let Some(cached) = self.try_shape_isolated_run(req) {
                return cached;
            }
            if !rtl {
                if let Some(assembled) = self.try_shape_ltr_words(req) {
                    return assembled;
                }
            }
        }

        let context = &req.paragraph[req.context.clone()];
        self.scratch.utf16.fill(context);
        let cf_str = CfString::new(&self.scratch.utf16.units);
        let start = self
            .scratch
            .utf16
            .unit(req.target.start - req.context.start);
        let range = CFRange {
            location: start,
            length: self.scratch.utf16.unit(req.target.end - req.context.start) - start,
        };
        let string = {
            let attrs = self.fonts.attributes(req.font, req.lang);
            CfAttributedString::new(&cf_str, attrs)
        };
        let line = {
            let opts = self.options_for(Some(req.level.0));
            CtTypesetter::with_options(&string, opts)
                .line(range, 0.)
                .expect("a line")
        };

        let glyph_runs = line.glyph_runs();
        let mut glyphs;
        let mut font = None;
        let single_clean_run;

        if glyph_runs.len() == 1 {
            let run = &glyph_runs[0];
            if let Some(ct_font) = run.font() {
                font = Some(self.fonts.intern(&ct_font));
                let width = run.width();
                run.copy_into(
                    &mut self.scratch.glyphs,
                    &mut self.scratch.positions,
                    &mut self.scratch.advances,
                    &mut self.scratch.indices,
                );
                let advances_sum: f64 = self.scratch.advances.iter().map(|a| a.width).sum();
                let diff = width - advances_sum;
                let lead = if diff.abs() > 1e-3 { diff } else { 0.0 };
                single_clean_run = !rtl && diff.abs() <= 1e-3;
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
                    .map_or(0.0, |pos| pos.x - lead);
                let n = self.scratch.glyphs.len();
                glyphs = Vec::with_capacity(n);
                for i in 0..n {
                    let advance = self.scratch.advances[i].width + if i == 0 { lead } else { 0.0 };
                    glyphs.push(Glyph {
                        id: self.scratch.glyphs[i].into(),
                        advance: advance as f32,
                        x_offset: snap_x_offset(self.scratch.positions[i].x - pen),
                        y_offset: self.scratch.positions[i].y as f32,
                        cluster: (req.context.start
                            + self.scratch.utf16.byte(self.scratch.indices[i]))
                            as u32,
                    });
                    pen += advance;
                }
            } else {
                glyphs = vec![];
                single_clean_run = false;
            }
        } else {
            let runs = line.runs();
            single_clean_run = !rtl && runs.len() == 1 && {
                let advances: f64 = runs[0].advances.iter().map(|a| a.width).sum();
                (runs[0].width - advances).abs() <= 1e-3
            };
            glyphs = Vec::new();
            for (run, pens) in runs.iter().zip(pens(&runs)) {
                // The first run's face is the reply's; a second face means the
                // engine's fallback ranges and Core Text's disagree, and the
                // engine asks again in the face reported.
                font.get_or_insert_with(|| self.fonts.intern(&run.font));
                for (i, (pen, advance)) in pens.into_iter().enumerate() {
                    glyphs.push(Glyph {
                        id: run.glyphs[i].into(),
                        advance: advance as f32,
                        x_offset: snap_x_offset(run.positions[i].x - pen),
                        y_offset: run.positions[i].y as f32,
                        cluster: (req.context.start + self.scratch.utf16.byte(run.indices[i]))
                            as u32,
                    });
                }
            }
        }

        monotone(&mut glyphs, rtl, |glyph| &mut glyph.cluster);
        let resolved_font = font.unwrap_or(req.font);
        let safety_bits = if single_clean_run && resolved_font == req.font && glyphs.len() > 1 {
            self.certify_ltr_boundaries(resolved_font, req.paragraph, &req.target, &glyphs)
        } else {
            None
        };
        let shaped = ShapedRun {
            glyphs: glyphs.into(),
            font: resolved_font,
            unsafe_to_break: safety_bits.clone(),
            unsafe_to_concat: safety_bits,
        };
        if let Some(ch) = single_char {
            if self.single_char_cache.len() >= MAX_SINGLE_CHAR_CACHE {
                self.single_char_cache.clear();
            }
            let mut template = shaped.clone();
            for g in template.glyphs.iter_mut() {
                g.cluster = 0;
            }
            self.single_char_cache
                .insert((req.font, req.lang, req.level, req.features, ch), template);
        } else if is_isolated && resolved_font == req.font {
            let slice = &req.paragraph[req.target.clone()];
            let mut harvested = false;
            if !rtl && single_clean_run && slice.as_bytes().contains(&b' ') {
                let sp_gid = self
                    .fonts
                    .face_cert(resolved_font)
                    .0
                    .opentype_safe_space_gid();
                if let Some(sp_gid) = sp_gid {
                    let key = WordCacheKey {
                        font: resolved_font,
                        lang: req.lang,
                        level: req.level,
                        features: req.features,
                    };
                    harvested = self.harvest_ltr_words_from_run(
                        key,
                        sp_gid,
                        slice,
                        req.target.start,
                        &shaped.glyphs,
                        shaped.unsafe_to_break.as_deref(),
                    );
                }
            }
            if !harvested {
                self.insert_isolated_run(req, &shaped);
            }
        }
        shaped
    }
    fn metrics(&mut self, font: FontId) -> FontMetrics {
        self.fonts.metrics(font)
    }
    fn fallback(
        &mut self,
        text: &str,
        style: &FontStyle,
        lang: Lang,
    ) -> Vec<(Range<usize>, FontId)> {
        if text.is_empty() {
            return vec![];
        }
        let requested = self
            .fonts
            .resolve_font(style.font, style.size, style.weight);
        if let Some(mask) = self.fonts.ascii_cmap_mask(requested) {
            // Layout handles tabs and line breaks without a font glyph.
            let covered = |b: u8| {
                matches!(b, b'\n' | b'\r' | b'\t')
                    || ((0x20..=0x7E).contains(&b)
                        && mask[usize::from(b >> 6)] & (1u64 << (b & 63)) != 0)
            };
            let all_covered = if text.is_ascii() {
                text.bytes().all(covered)
            } else {
                text.chars().all(|ch| {
                    if ch.is_ascii() {
                        covered(ch as u8)
                    } else {
                        is_western_typography_punct(ch) && self.fonts.covers_char(requested, ch)
                    }
                })
            };
            if all_covered {
                return vec![(0..text.len(), requested)];
            }
        }
        if let Some(coalesced) = self.try_coalesced_fallback(text, requested, lang, style.features)
        {
            return coalesced;
        }
        self.scratch.utf16.fill(text);
        let cf_str = CfString::new(&self.scratch.utf16.units);
        let string = {
            let attrs = self.fonts.attributes(requested, lang);
            CfAttributedString::new(&cf_str, attrs)
        };
        let line = CtLine::from_attributed(&string);
        let glyph_runs = line.glyph_runs();
        let mut found: Vec<(Range<usize>, FontId, usize)> = Vec::with_capacity(glyph_runs.len());
        for (idx, run) in glyph_runs.iter().enumerate() {
            let range = run.range();
            let Some(ct_font) = run.font() else {
                continue;
            };
            let start = self.scratch.utf16.byte(range.location);
            let end = self.scratch.utf16.byte(range.location + range.length);
            found.push((start..end, self.fonts.intern(&ct_font), idx));
        }
        found.sort_by_key(|f| (f.0.start, f.0.end));
        // A scalar with no glyph (a control, a line separator) stays with the
        // face before it, so the ranges cover the text.
        let mut out: Vec<(Range<usize>, FontId)> = Vec::with_capacity(found.len());
        for (i, (range, font, _)) in found.iter().enumerate() {
            let start = if i == 0 { 0 } else { range.start };
            let end = found.get(i + 1).map_or(text.len(), |next| next.0.start);
            match out.last_mut() {
                Some(last) if last.1 == *font => last.0.end = end,
                _ if start < end => out.push((start..end, *font)),
                _ => (),
            }
        }
        if out.is_empty() {
            out.push((0..text.len(), requested));
            return out;
        }

        // Capture eligible contiguous CTRun groups from this CTLine so the
        // immediately following isolated `shape()` calls skip a redundant Core Text pass.
        if text.len() <= MAX_FALLBACK_WINDOW_BYTES {
            let mut cached_runs = Vec::new();
            let mut f_pos = 0usize;
            for (out_range, out_font) in &out {
                let (os, oe) = (out_range.start, out_range.end);
                while f_pos < found.len() && found[f_pos].0.end <= os {
                    f_pos += 1;
                }
                let g_start = f_pos;
                while f_pos < found.len() && found[f_pos].0.start < oe {
                    f_pos += 1;
                }
                let g_end = f_pos;
                if os >= oe || g_start >= g_end {
                    continue;
                }
                // Skip isolated spaces (already served in O(1) by `space_cache`).
                if oe - os == 1 && text.as_bytes()[os] == b' ' {
                    continue;
                }
                // Require every raw CTRun in this group to stay inside `os..oe`,
                // share `out_font`, and form a contiguous visual slice in `glyph_runs`.
                let mut min_r = usize::MAX;
                let mut max_r = 0usize;
                let mut group_ok = true;
                for item in &found[g_start..g_end] {
                    if item.1 != *out_font || item.0.start < os || item.0.end > oe {
                        group_ok = false;
                        break;
                    }
                    min_r = min_r.min(item.2);
                    max_r = max_r.max(item.2);
                }
                if !group_ok || max_r - min_r + 1 != g_end - g_start {
                    continue;
                }
                // For a single CTRun, require its range to match `os..oe` exactly
                // so unmapped/absorbed controls at the edges fail closed.
                let group_len = g_end - g_start;
                if group_len == 1 && (found[g_start].0.start != os || found[g_start].0.end != oe) {
                    continue;
                }
                let first_rtl = glyph_runs[min_r].rtl();
                if (min_r + 1..=max_r).any(|idx| glyph_runs[idx].rtl() != first_rtl) {
                    continue;
                }
                // Fail closed on RTL runs containing ASCII punctuation/digits
                // where auto bidi (`None`) and forced embedding (`Some(lvl)`) can differ.
                if first_rtl && !text[os..oe].bytes().all(|b| b == b' ' || !b.is_ascii()) {
                    continue;
                }
                // Fail closed if adjacent characters outside this run could affect
                // joining, mark attachment, or line-edge CJK punctuation compression.
                let run_slice = &text[os..oe];
                let first_in = run_slice.chars().next();
                let last_in = run_slice.chars().next_back();
                if os > 0 {
                    let prev_ok = text[..os].chars().next_back().is_some_and(|ch| {
                        is_safe_fallback_neighbor(ch, first_rtl)
                            || (!first_rtl
                                && first_in == Some(' ')
                                && is_safe_ltr_space_edge_neighbor(ch))
                    });
                    if !prev_ok || first_in.is_some_and(is_cjk_compressible_edge) {
                        continue;
                    }
                }
                if oe < text.len() {
                    let next_ok = text[oe..].chars().next().is_some_and(|ch| {
                        is_safe_fallback_neighbor(ch, first_rtl)
                            || (!first_rtl
                                && last_in == Some(' ')
                                && is_safe_ltr_space_edge_neighbor(ch))
                    });
                    if !next_ok || last_in.is_some_and(is_cjk_compressible_edge) {
                        continue;
                    }
                }
                let mut gs = Vec::new();
                let mut group_start_pen: Option<f64> = None;
                let mut single_clean = false;
                for r_idx in min_r..=max_r {
                    let run = &glyph_runs[r_idx];
                    let width = run.width();
                    run.copy_into(
                        &mut self.scratch.glyphs,
                        &mut self.scratch.positions,
                        &mut self.scratch.advances,
                        &mut self.scratch.indices,
                    );
                    let advances_sum: f64 = self.scratch.advances.iter().map(|a| a.width).sum();
                    let diff = width - advances_sum;
                    let lead = if diff.abs() > 1e-3 { diff } else { 0.0 };
                    if group_len == 1 {
                        single_clean = !first_rtl && diff.abs() <= 1e-3;
                    }
                    let start_x = match group_start_pen {
                        Some(s) => s,
                        None => {
                            let first_nz = self
                                .scratch
                                .advances
                                .iter()
                                .position(|a| a.width != 0.0)
                                .unwrap_or(0);
                            self.scratch
                                .positions
                                .get(first_nz)
                                .map_or(0.0, |pos| pos.x - lead)
                        }
                    };
                    let mut pen = start_x;
                    let n = self.scratch.glyphs.len();
                    gs.reserve(n);
                    for g_i in 0..n {
                        let advance =
                            self.scratch.advances[g_i].width + if g_i == 0 { lead } else { 0.0 };
                        let byte = self.scratch.utf16.byte(self.scratch.indices[g_i]);
                        gs.push(Glyph {
                            id: self.scratch.glyphs[g_i].into(),
                            advance: advance as f32,
                            x_offset: snap_x_offset(self.scratch.positions[g_i].x - pen),
                            y_offset: self.scratch.positions[g_i].y as f32,
                            cluster: byte.saturating_sub(os) as u32,
                        });
                        pen += advance;
                    }
                    group_start_pen = Some(start_x + width);
                }
                monotone(&mut gs, first_rtl, |g| &mut g.cluster);
                cached_runs.push(CachedFallbackRun {
                    bytes: os..oe,
                    font: *out_font,
                    rtl: first_rtl,
                    single_clean,
                    glyphs: Some(gs),
                    sub_cursor: 0,
                });
            }
            if !cached_runs.is_empty() {
                if self.fallback_windows.len() >= MAX_FALLBACK_WINDOWS {
                    self.fallback_windows.pop_front();
                }
                self.fallback_windows.push_back(FallbackWindow {
                    text: text.to_owned(),
                    lang,
                    features: style.features,
                    runs: cached_runs,
                    cursor: 0,
                });
            }
        }
        // Learn exact `(requested, lang) -> char -> FontId` and script-wide
        // cascade mappings for clean space-separated scripts (skipping join/VS).
        if out.iter().any(|(_, f)| *f != requested)
            && !text
                .chars()
                .any(|c| matches!(c as u32, 0x200C..=0x200D | 0xFE00..=0xFE0F | 0xE0100..=0xE01EF))
        {
            let map = self.cascade_chars.entry((requested, lang)).or_default();
            for (range, font) in &out {
                if *font == requested {
                    continue;
                }
                for ch in text[range.clone()].chars() {
                    if is_coalescable_script_char(ch) {
                        map.entry(ch).or_insert(*font);
                    }
                    if let Some(sg) = coalesce_script_core(ch) {
                        self.cascade_scripts
                            .entry((requested, lang, sg))
                            .and_modify(|slot| {
                                if *slot != Some(*font) {
                                    *slot = None;
                                }
                            })
                            .or_insert(Some(*font));
                    }
                }
            }
        }
        out
    }
    fn word_boundaries(&mut self, text: &str, lang: Lang) -> Option<Segmentation> {
        self.scratch.utf16.fill(text);
        let cf_str = CfString::new(&self.scratch.utf16.units);
        let empty = self.empty_cf.get_or_insert_with(|| CfString::new(&[]));
        let tokenizer = self.tokenizers.entry(lang).or_insert_with(|| {
            let locale = self.fonts.lang_tag(lang).and_then(CfLocale::new);
            CfTokenizer::new(empty, locale.as_ref())
        });
        let tokenizer = tokenizer.as_mut()?;
        let tokens = tokenizer.words(&cf_str, empty);
        let mut boundaries = Vec::with_capacity(tokens.len() * 2);
        for token in tokens {
            boundaries.push(self.scratch.utf16.byte(token.location));
            boundaries.push(self.scratch.utf16.byte(token.location + token.length));
        }
        boundaries.sort_unstable();
        boundaries.dedup();
        Some(Segmentation {
            boundaries,
            provider: "CFStringTokenizer".into(),
            version: core_foundation_version().to_string(),
        })
    }
    fn capabilities(&self) -> ShaperCapabilities {
        // Core Text shapes a line's range in context and emits fail-closed
        // per-face safe break and concatenation bits certified from the
        // face's OpenType tables and glyph bounding boxes (LLP 1186.003 D3).
        ShaperCapabilities {
            range_in_context: true,
            unsafe_to_break: true,
            unsafe_to_concat: true,
        }
    }
}

impl CoreTextShaper {
    /// Emits fail-closed logical cluster safety flags (`false` = safe to break
    /// and concatenate, `true` = unsafe) for an LTR single-face run.
    fn certify_ltr_boundaries(
        &mut self,
        font_id: FontId,
        paragraph: &str,
        target: &Range<usize>,
        glyphs: &[Glyph],
    ) -> Option<Vec<bool>> {
        let (cert, ct_font) = self.fonts.face_cert(font_id);
        if matches!(cert.safety, FaceSafety::Unsafe) {
            return None;
        }
        // Build distinct logical cluster ranges `(byte, glyph_start, glyph_end)`
        // matching `CachedRun::build` 1-to-1 for LTR monotone clusters.
        self.scratch.clusters.clear();
        for (gi, g) in glyphs.iter().enumerate() {
            let byte = g.cluster as usize;
            if let Some(last) = self.scratch.clusters.last_mut().filter(|c| c.0 == byte) {
                last.2 = gi + 1;
            } else {
                self.scratch.clusters.push((byte, gi, gi + 1));
            }
        }
        let n_clusters = self.scratch.clusters.len();
        if n_clusters < 2 {
            return None;
        }
        // Pass 1: filter table-safe candidate boundaries and batch all uncached
        // glyph IDs for one `CTFontGetBoundingRectsForGlyphs` call.
        self.scratch.candidates.clear();
        self.scratch.overhang_batch.clear();
        for i in 1..n_clusters {
            let (prev_byte, prev_g0, prev_g1) = self.scratch.clusters[i - 1];
            let (cur_byte, cur_g0, cur_g1) = self.scratch.clusters[i];
            let next_byte = self.scratch.clusters.get(i + 1).map_or(target.end, |c| c.0);
            // Require a single-glyph, single-scalar cluster on the right of the cut.
            if cur_g1 - cur_g0 != 1 {
                continue;
            }
            if prev_byte < target.start || cur_byte <= prev_byte || next_byte > target.end {
                continue;
            }
            let Some(prev_slice) = paragraph.get(prev_byte..cur_byte) else {
                continue;
            };
            let Some(cur_slice) = paragraph.get(cur_byte..next_byte) else {
                continue;
            };
            let mut cur_chars = cur_slice.chars();
            let (Some(cur_ch), None) = (cur_chars.next(), cur_chars.next()) else {
                continue;
            };
            let Ok(cur_gid) = CGGlyph::try_from(glyphs[cur_g0].id) else {
                continue;
            };
            let table_safe = if is_safe_thai_base(cur_ch) {
                // Clean OpenType base-barrier proof: no multi-glyph lookup can
                // cross a cut immediately before `cur_gid`, even when `prev`
                // carries Thai combining marks. Exclude leading Thai vowels
                // (`0x0E40..=0x0E44`) and negative-advance glyphs on `prev`.
                let prev_ok = prev_slice.chars().all(|c| {
                    matches!(
                        c as u32,
                        0x0E01..=0x0E3A | 0x0E45..=0x0E4E
                    )
                }) && glyphs[prev_g0..prev_g1].iter().all(|g| g.advance >= 0.0);
                prev_ok && cert.is_clean_base_barrier(cur_gid)
            } else if prev_g1 - prev_g0 == 1 {
                let mut prev_chars = prev_slice.chars();
                match (prev_chars.next(), prev_chars.next()) {
                    (Some(prev_ch), None) => match CGGlyph::try_from(glyphs[prev_g0].id) {
                        Ok(prev_gid) => {
                            if cur_ch == ' ' {
                                cert.is_space_pair_safe(prev_gid, cur_gid, true)
                                    && is_safe_space_neighbor(prev_ch)
                            } else if prev_ch == ' ' {
                                cert.is_space_pair_safe(prev_gid, cur_gid, false)
                                    && is_safe_space_neighbor(cur_ch)
                            } else if prev_ch == '-'
                                && cur_ch != '-'
                                && is_safe_space_neighbor(cur_ch)
                            {
                                cert.is_hyphen_right_safe(prev_gid, cur_gid)
                            } else if is_safe_cjk_or_kana_slice(prev_ch)
                                && is_safe_cjk_or_kana_slice(cur_ch)
                            {
                                cert.is_glyph_untouched(prev_gid)
                                    && cert.is_glyph_untouched(cur_gid)
                            } else {
                                false
                            }
                        }
                        Err(_) => false,
                    },
                    _ => false,
                }
            } else {
                false
            };
            if !table_safe {
                continue;
            }
            self.scratch.candidates.push((i, cur_gid));
            if cert.cached_zero_left_overhang(cur_gid).is_none() {
                self.scratch.overhang_batch.push(cur_gid);
            }
        }
        if self.scratch.candidates.is_empty() {
            return None;
        }
        if !self.scratch.overhang_batch.is_empty() {
            self.scratch.overhang_batch.sort_unstable();
            self.scratch.overhang_batch.dedup();
            cert.ensure_left_overhangs(ct_font, &self.scratch.overhang_batch);
        }
        // Fail closed: every cluster defaults to unsafe (`true`).
        let mut unsafe_bits = vec![true; n_clusters];
        let mut any_safe = false;
        for &(i, cur_gid) in &self.scratch.candidates {
            if cert.cached_zero_left_overhang(cur_gid) == Some(true) {
                unsafe_bits[i] = false;
                any_safe = true;
            }
        }
        any_safe.then_some(unsafe_bits)
    }
}

/// Each glyph's pen and advance, run by run, over a line's runs in visual
/// order. The pen enters the first run where its first glyph that moves the
/// pen stands (Core Text sets the white space that ends a right-to-left line
/// before the line's start), and leaves each run its width on. What a run's
/// width holds beyond its glyphs' advances is what the face displaces its
/// first glyphs by; the first glyph carries it, so that the advances sum to
/// the width.
pub(crate) fn pens(runs: &[Run<'_>]) -> Vec<Vec<(f64, f64)>> {
    let lead = |run: &Run<'_>| {
        let advances: f64 = run.advances.iter().map(|a| a.width).sum();
        Some(run.width - advances)
            .filter(|lead| lead.abs() > 1e-3)
            .unwrap_or(0.)
    };
    let enters = |run: &Run<'_>| {
        let first = run.advances.iter().position(|a| a.width != 0.);
        let at = run.positions.get(first.unwrap_or(0));
        at.map_or(0., |position| position.x - lead(run))
    };
    let mut start = runs.first().map_or(0., enters);
    let mut out = Vec::with_capacity(runs.len());
    for run in runs {
        let mut pen = start;
        let mut glyphs = Vec::with_capacity(run.advances.len());
        for (i, advance) in run.advances.iter().enumerate() {
            let advance = advance.width + if i == 0 { lead(run) } else { 0. };
            glyphs.push((pen, advance));
            pen += advance;
        }
        out.push(glyphs);
        start += run.width;
    }
    out
}

/// Core Text reports a reordered cluster's glyphs with their own string
/// indices. The boundary's clusters run one way, so each glyph takes the
/// least index of the glyphs it cannot be separated from.
pub(crate) fn monotone<T>(glyphs: &mut [T], rtl: bool, cluster: impl Fn(&mut T) -> &mut u32) {
    if rtl {
        for i in 1..glyphs.len() {
            let least = (*cluster(&mut glyphs[i])).min(*cluster(&mut glyphs[i - 1]));
            *cluster(&mut glyphs[i]) = least;
        }
    } else {
        for i in (1..glyphs.len()).rev() {
            let least = (*cluster(&mut glyphs[i - 1])).min(*cluster(&mut glyphs[i]));
            *cluster(&mut glyphs[i - 1]) = least;
        }
    }
}
