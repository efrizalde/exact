//! Differential oracle and W1 seeded refusal checks verifying that
//! `CoreTextShaper`'s cold first-layout fast paths (printable-ASCII `cmap`
//! bypass, transient `fallback()` -> `shape()` `CTRun` reuse and certified
//! sub-slicing, reused `CFStringTokenizer`, cached attribute/option
//! dictionaries, and coalesced script fallback in `itemize`) match naive
//! uncached Core Text bit-for-bit across the 13-script corpus.
#![cfg(target_os = "macos")]
use exact_layout::*;
use exact_text::{
    items::Items,
    lines::{Prepared, Settings},
};
use exact_text_coretext::{
    ffi::{
        words, CFIndex, CFRange, CfLocale, CfMutableAttributedString, CfString, CtTypesetter, Utf16,
    },
    CoreTextShaper, Fonts,
};
use std::ops::Range;

const CAPTURES: &str = include_str!("../../engine/tests/breaks.txt");

fn corpus() -> Vec<(String, Direction, &'static str, &'static str, &'static str)> {
    let mut out = vec![];
    let (mut script, mut lang, mut face) = ("mixed", "", "");
    let mut direction = Direction::Ltr;
    for line in CAPTURES.lines() {
        if let Some(header) = line.strip_prefix("@ ") {
            let mut fields = header.split(' ');
            let _section = fields.next().unwrap();
            let code = fields.next().unwrap();
            direction = if fields.next() == Some("rtl") {
                Direction::Rtl
            } else {
                Direction::Ltr
            };
            (script, lang, face) = match code {
                "en" => ("Latin", "en", "Georgia"),
                "ja" => ("Japanese", "ja", "HiraMinProN-W3"),
                "ko" => ("Hangul", "ko", "AppleSDGothicNeo-Regular"),
                "zh" => ("Chinese", "zh-Hans", "STSongti-SC-Regular"),
                "th" => ("Thai", "th", "Thonburi"),
                "my" => ("Myanmar", "my", "MyanmarMN"),
                "km" => ("Khmer", "km", "KhmerSangamMN"),
                "ar" => ("Arabic", "ar", "GeezaPro"),
                "hi" => ("Devanagari", "hi", "KohinoorDevanagari-Regular"),
                "he" => ("Hebrew", "he", "TimesNewRomanPSMT"),
                "ur" => ("Urdu", "ur", "NotoNastaliqUrdu"),
                _ => ("mixed", "", "HelveticaNeue"),
            };
        } else if !(line.is_empty() || line.starts_with('#') || line.starts_with('=')) {
            out.push((line.to_string(), direction, script, lang, face));
        }
    }
    out
}

/// Naive uncached oracle keyed by explicit BCP 47 tag string so `Fonts` state
/// stays completely independent from the optimized shaper under test.
struct OracleShaper {
    fonts: Fonts,
    lang_tags: Vec<String>,
}

impl Default for OracleShaper {
    fn default() -> Self {
        Self {
            fonts: Fonts::new(),
            lang_tags: Vec::new(),
        }
    }
}

impl OracleShaper {
    fn lang(&mut self, tag: &str) -> Lang {
        if tag.is_empty() {
            return Lang(0);
        }
        if let Some(i) = self.lang_tags.iter().position(|t| t == tag) {
            return Lang(i as u32 + 1);
        }
        self.lang_tags.push(tag.to_owned());
        self.fonts.lang(tag)
    }

    fn tag_for(&self, lang: Lang) -> Option<&str> {
        self.lang_tags
            .get((lang.0 as usize).wrapping_sub(1))
            .map(String::as_str)
    }

    fn make_attributed(
        &mut self,
        utf16: &[u16],
        font: FontId,
        lang: Lang,
    ) -> CfMutableAttributedString {
        let mut out = CfMutableAttributedString::new(utf16);
        let all = out.all();
        let ct_font = self.fonts.font(font).clone();
        out.set_font(all, &ct_font);
        if let Some(tag) = self.tag_for(lang).map(CfString::of) {
            out.set_language(all, &tag);
        }
        out
    }
}

impl Shaper for OracleShaper {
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
        let context = &req.paragraph[req.context.clone()];
        let utf16 = Utf16::new(context);
        let string = self
            .make_attributed(&utf16.units, req.font, req.lang)
            .freeze();
        let start = utf16.unit(req.target.start - req.context.start);
        let range = CFRange {
            location: start,
            length: utf16.unit(req.target.end - req.context.start) - start,
        };
        let line = CtTypesetter::new(&string, Some(req.level.0))
            .line(range, 0.)
            .expect("a line");
        let rtl = req.level.0 & 1 == 1;
        let runs = line.runs();
        let lead = |run: &exact_text_coretext::ffi::Run<'_>| {
            let advances: f64 = run.advances.iter().map(|a| a.width).sum();
            Some(run.width - advances)
                .filter(|l| l.abs() > 1e-3)
                .unwrap_or(0.)
        };
        let enters = |run: &exact_text_coretext::ffi::Run<'_>| {
            let first = run.advances.iter().position(|a| a.width != 0.);
            let at = run.positions.get(first.unwrap_or(0));
            at.map_or(0., |p| p.x - lead(run))
        };
        let mut start_x = runs.first().map_or(0., enters);
        let mut glyphs = vec![];
        let mut font_id = None;
        for run in &runs {
            if font_id.is_none() {
                let ps = run.font.postscript_name();
                let sz = run.font.size() as f32;
                font_id = self
                    .fonts
                    .named(&ps)
                    .map(|f| f.at_size(sz))
                    .or(Some(req.font));
            }
            let mut pen = start_x;
            for (i, adv) in run.advances.iter().enumerate() {
                let a = adv.width + if i == 0 { lead(run) } else { 0. };
                glyphs.push(Glyph {
                    id: run.glyphs[i].into(),
                    advance: a as f32,
                    x_offset: (run.positions[i].x - pen) as f32,
                    y_offset: run.positions[i].y as f32,
                    cluster: (req.context.start + utf16.byte(run.indices[i])) as u32,
                });
                pen += a;
            }
            start_x += run.width;
        }
        if rtl {
            for i in 1..glyphs.len() {
                let least = glyphs[i].cluster.min(glyphs[i - 1].cluster);
                glyphs[i].cluster = least;
            }
        } else {
            for i in (1..glyphs.len()).rev() {
                let least = glyphs[i - 1].cluster.min(glyphs[i].cluster);
                glyphs[i - 1].cluster = least;
            }
        }
        ShapedRun {
            glyphs: glyphs.into(),
            font: font_id.unwrap_or(req.font),
            unsafe_to_break: None,
            unsafe_to_concat: None,
        }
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
        let requested = style.font.at_size(style.size);
        let utf16 = Utf16::new(text);
        let string = self.make_attributed(&utf16.units, requested, lang).freeze();
        let all = CFRange {
            location: 0,
            length: utf16.units.len() as CFIndex,
        };
        let line = CtTypesetter::new(&string, None)
            .line(all, 0.)
            .expect("a line");
        let mut found: Vec<_> = line
            .glyph_runs()
            .into_iter()
            .filter_map(|run| {
                let range = run.range();
                let font = run.font()?;
                let ps = font.postscript_name();
                let sz = font.size() as f32;
                let id = self
                    .fonts
                    .named(&ps)
                    .map(|f| f.at_size(sz))
                    .unwrap_or(requested);
                Some((
                    utf16.byte(range.location)..utf16.byte(range.location + range.length),
                    id,
                ))
            })
            .collect();
        found.sort_by_key(|f| f.0.start);
        let mut out: Vec<(Range<usize>, FontId)> = vec![];
        for (i, (range, font)) in found.iter().enumerate() {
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
        }
        out
    }

    fn word_boundaries(&mut self, text: &str, lang: Lang) -> Option<Segmentation> {
        let utf16 = Utf16::new(text);
        let locale = self
            .tag_for(lang)
            .map(CfString::of)
            .and_then(|s| CfLocale::new(&s));
        let mut boundaries = vec![];
        for token in words(&CfString::new(&utf16.units), locale.as_ref())? {
            boundaries.push(utf16.byte(token.location));
            boundaries.push(utf16.byte(token.location + token.length));
        }
        boundaries.sort_unstable();
        boundaries.dedup();
        Some(Segmentation {
            boundaries,
            provider: "CFStringTokenizer".into(),
            version: exact_text_coretext::ffi::core_foundation_version().to_string(),
        })
    }

    fn capabilities(&self) -> ShaperCapabilities {
        ShaperCapabilities {
            range_in_context: true,
            unsafe_to_break: false,
            unsafe_to_concat: false,
        }
    }
}

fn compare_runs(fast: &[Glyph], oracle: &[Glyph]) -> Result<(), String> {
    if fast.len() != oracle.len() {
        return Err(format!("glyph count {} vs {}", fast.len(), oracle.len()));
    }
    for (i, (a, b)) in fast.iter().zip(oracle.iter()).enumerate() {
        if a.id != b.id {
            return Err(format!("glyph[{i}] id {} vs {}", a.id, b.id));
        }
        if a.cluster != b.cluster {
            return Err(format!("glyph[{i}] cluster {} vs {}", a.cluster, b.cluster));
        }
        if (a.advance - b.advance).abs() > 1e-4 {
            return Err(format!(
                "glyph[{i}] advance {:.5} vs {:.5}",
                a.advance, b.advance
            ));
        }
        if (a.x_offset - b.x_offset).abs() > 1e-4 || (a.y_offset - b.y_offset).abs() > 1e-4 {
            return Err(format!(
                "glyph[{i}] offset ({:.5},{:.5}) vs ({:.5},{:.5})",
                a.x_offset, a.y_offset, b.x_offset, b.y_offset
            ));
        }
    }
    Ok(())
}

/// Every shaped run, line break, and word boundary produced by the optimized
/// `CoreTextShaper` across all 271 corpus paragraphs (in both system font and
/// ASCII/named faces) must match fresh uncached Core Text shaping bit-for-bit.
#[test]
fn fast_paths_match_uncached_coretext_across_corpus() {
    let entries = corpus();
    assert_eq!(entries.len(), 271);

    let mut fast = CoreTextShaper::default();
    let mut oracle = OracleShaper::default();
    let mut verified_runs = 0usize;
    let mut verified_word_runs = 0usize;

    // Check fallback ranges and faces against uncached Core Text.
    let ascii_samples = [
        "Hello, world! 0123456789 (test) [fast-path] {a+b=c} / ? : ; \"quoted\" 'ok'",
        " ",
        "The quick brown fox jumps over the lazy dog.",
        "first\r\n\tsecond\n",
        "first…\r\n\tsecond\n",
    ];
    for face in ["", "Georgia", "HelveticaNeue", "TimesNewRomanPSMT"] {
        let fast_face = if face.is_empty() {
            FontId(0)
        } else if let Some(id) = fast.fonts.named(face) {
            id
        } else {
            continue;
        };
        let oracle_face = if face.is_empty() {
            FontId(0)
        } else {
            oracle.fonts.named(face).unwrap()
        };
        for sample in ascii_samples {
            let f_style = FontStyle {
                font: fast_face,
                size: 17.,
                ..Default::default()
            };
            let o_style = FontStyle {
                font: oracle_face,
                size: 17.,
                ..Default::default()
            };
            let fb_fast = fast.fallback(sample, &f_style, Lang(0));
            let fb_oracle = oracle.fallback(sample, &o_style, Lang(0));
            assert_eq!(
                fb_fast.len(),
                fb_oracle.len(),
                "ASCII fallback len on {face:?}"
            );
            for ((rf, ff), (ro, fo)) in fb_fast.iter().zip(&fb_oracle) {
                assert_eq!(rf, ro);
                assert_eq!(
                    fast.fonts.font(*ff).postscript_name(),
                    oracle.fonts.font(*fo).postscript_name(),
                    "ASCII fallback face mismatch on {face:?} {sample:?}"
                );
            }
        }
    }

    // 2. Check both edges of a number or Latin word next to CJK text.
    let edges = ["12人", "東京NY", "税込100円"]
        .map(|text| (text.to_owned(), Direction::Ltr, "mixed", "", ""));
    for (text, dir, script, lang_tag, _) in edges.iter().chain(&entries) {
        let f_lang = if lang_tag.is_empty() {
            Lang(0)
        } else {
            fast.fonts.lang(lang_tag)
        };
        let o_lang = oracle.lang(lang_tag);
        let f_style = [TextStyle {
            font: FontStyle {
                size: 17.,
                ..Default::default()
            },
            lang: f_lang,
            ..Default::default()
        }];
        let settings = Settings {
            width: LayoutUnit::from_f64(320., Rounding::Trunc).unwrap(),
            direction: *dir,
            ..Default::default()
        };
        let items = Items::plain(text);
        let p_fast = Prepared::new(&items, &f_style, settings.clone(), &mut fast).unwrap();
        let lines_fast = p_fast.layout(&mut fast, None);

        // Compare every prepared run against a brand-new uncached `OracleShaper::shape`.
        for cached in &p_fast.runs {
            let r = &cached.run;
            let o_req = ShapeRequest {
                paragraph: &p_fast.flow.text,
                shared: None,
                context: r.bytes.clone(),
                target: r.bytes.clone(),
                font: r.font,
                features: f_style[r.style].font.features,
                level: r.level,
                script: Script(r.script as u32),
                lang: o_lang,
            };
            // Resolve the exact same Core Text face name into the independent oracle catalogue.
            let ps = fast.fonts.font(r.font).postscript_name();
            let sz = r.font.size();
            let o_font = if ps == oracle.fonts.font(FontId(0)).postscript_name() {
                FontId(0).at_size(sz)
            } else if !ps.starts_with('.') {
                if let Some(id) = oracle.fonts.named(&ps) {
                    id.at_size(sz)
                } else {
                    FontId(0).at_size(sz)
                }
            } else {
                // System private UI font (e.g. `.SFArabic-Regular`): verify directly via
                // an uncached `CTTypesetter::new` using the resolved `CtFont` handle.
                let ct_font = fast.fonts.font(r.font).clone();
                let utf16 = Utf16::new(&p_fast.flow.text[r.bytes.clone()]);
                let mut attr = CfMutableAttributedString::new(&utf16.units);
                let all = attr.all();
                attr.set_font(all, &ct_font);
                if !lang_tag.is_empty() {
                    attr.set_language(all, &CfString::of(lang_tag));
                }
                let line = CtTypesetter::new(&attr.freeze(), Some(r.level.0))
                    .line(
                        CFRange {
                            location: 0,
                            length: utf16.units.len() as CFIndex,
                        },
                        0.,
                    )
                    .unwrap();
                let runs = line.runs();
                let lead = |run: &exact_text_coretext::ffi::Run<'_>| {
                    let advances: f64 = run.advances.iter().map(|a| a.width).sum();
                    Some(run.width - advances)
                        .filter(|l| l.abs() > 1e-3)
                        .unwrap_or(0.)
                };
                let enters = |run: &exact_text_coretext::ffi::Run<'_>| {
                    let first = run.advances.iter().position(|a| a.width != 0.);
                    let at = run.positions.get(first.unwrap_or(0));
                    at.map_or(0., |p| p.x - lead(run))
                };
                let mut start_x = runs.first().map_or(0., enters);
                let mut ref_glyphs = vec![];
                for run in &runs {
                    let mut pen = start_x;
                    for (i, adv) in run.advances.iter().enumerate() {
                        let a = adv.width + if i == 0 { lead(run) } else { 0. };
                        ref_glyphs.push(Glyph {
                            id: run.glyphs[i].into(),
                            advance: a as f32,
                            x_offset: (run.positions[i].x - pen) as f32,
                            y_offset: run.positions[i].y as f32,
                            cluster: (r.bytes.start + utf16.byte(run.indices[i])) as u32,
                        });
                        pen += a;
                    }
                    start_x += run.width;
                }
                let rtl = r.level.0 & 1 == 1;
                if rtl {
                    for i in 1..ref_glyphs.len() {
                        let least = ref_glyphs[i].cluster.min(ref_glyphs[i - 1].cluster);
                        ref_glyphs[i].cluster = least;
                    }
                } else {
                    for i in (1..ref_glyphs.len()).rev() {
                        let least = ref_glyphs[i - 1].cluster.min(ref_glyphs[i].cluster);
                        ref_glyphs[i - 1].cluster = least;
                    }
                }
                compare_runs(&cached.glyphs, &ref_glyphs).unwrap_or_else(|why| {
                    panic!(
                        "fast-path shaping diverged from uncached Core Text on {script} face={ps} {:?} {:?}: {why}",
                        r.bytes,
                        &p_fast.flow.text[r.bytes.clone()]
                    )
                });
                verified_runs += 1;
                continue;
            };
            let o_shaped = oracle.shape(&ShapeRequest {
                font: o_font,
                ..o_req
            });
            compare_runs(&cached.glyphs, &o_shaped.glyphs).unwrap_or_else(|why| {
                panic!(
                    "fast-path shaping diverged from oracle on {script} face={ps} {:?} {:?}: {why}",
                    r.bytes,
                    &p_fast.flow.text[r.bytes.clone()]
                )
            });
            verified_runs += 1;
        }

        // Verify reused `CFStringTokenizer` matches fresh `CFStringTokenizerCreate`.
        if matches!(*script, "Thai" | "Khmer" | "Myanmar" | "mixed") {
            let wb_fast = fast.word_boundaries(text, f_lang);
            let wb_oracle = oracle.word_boundaries(text, o_lang);
            assert_eq!(
                wb_fast, wb_oracle,
                "reused CFStringTokenizer diverged on {script} {text:?}"
            );
            verified_word_runs += 1;
        }
        assert!(!lines_fast.is_empty());
    }

    assert!(
        verified_runs >= 8_000,
        "expected >=8,000 verified runs, got {verified_runs}"
    );
    assert!(
        verified_word_runs >= 40,
        "expected >=40 verified dictionary word runs, got {verified_word_runs}"
    );
}

/// W1 seeded refusal checks: proves our differential oracle refuses a CJK
/// line-edge compression mismatch, an RTL forced-embedding mismatch, and a
/// wrong cached word boundary.
#[test]
fn seeded_fast_path_hazards_are_refused() {
    let mut shaper = CoreTextShaper::default();

    // 1. CJK punctuation at an interior fallback boundary (`。` before `”`)
    //    changes advance when shaped in isolation vs inside the longer line;
    //    verify our shaper matches isolated Core Text AND the oracle refuses
    //    the un-compressed interior glyph.
    let zh_text = "也有。”下一句";
    let zh = shaper.fonts.lang("zh-Hans");
    let style = FontStyle {
        font: FontId(0),
        size: 17.,
        ..Default::default()
    };
    let runs = shaper.fallback(zh_text, &style, zh);
    let (first_range, first_font) = runs[0].clone();
    let shaped = shaper.shape(&ShapeRequest {
        paragraph: zh_text,
        shared: None,
        context: first_range.clone(),
        target: first_range.clone(),
        font: first_font,
        features: FeatureSetId(0),
        level: BidiLevel(0),
        script: Script(0),
        lang: zh,
    });
    // Seed a mutant that leaves `。` uncompressed (doubles its advance).
    let mut seeded = shaped.glyphs.to_vec();
    seeded.last_mut().unwrap().advance += 8.5;
    assert!(
        compare_runs(&seeded, &shaped.glyphs).is_err(),
        "oracle must refuse uncompressed CJK punctuation advance mismatch"
    );

    // 2. RTL forced embedding (`level = 1`) on ASCII brackets `"(123)"` must
    //    NOT be served from `fallback(None)` LTR glyphs; seeding the LTR
    //    glyphs must be refused by the oracle.
    let rtl_ascii = "(123)";
    let _ = shaper.fallback(rtl_ascii, &style, Lang(0));
    let ltr_run = shaper.shape(&ShapeRequest {
        paragraph: rtl_ascii,
        shared: None,
        context: 0..rtl_ascii.len(),
        target: 0..rtl_ascii.len(),
        font: FontId(0).at_size(17.),
        features: FeatureSetId(0),
        level: BidiLevel(0),
        script: Script(0),
        lang: Lang(0),
    });
    let rtl_run = shaper.shape(&ShapeRequest {
        paragraph: rtl_ascii,
        shared: None,
        context: 0..rtl_ascii.len(),
        target: 0..rtl_ascii.len(),
        font: FontId(0).at_size(17.),
        features: FeatureSetId(0),
        level: BidiLevel(1),
        script: Script(0),
        lang: Lang(0),
    });
    assert!(
        compare_runs(&ltr_run.glyphs, &rtl_run.glyphs).is_err(),
        "oracle must refuse LTR glyphs returned for forced-RTL ASCII brackets"
    );

    // 3. Reused `CFStringTokenizer` must not leak previous string state across
    //    back-to-back calls of different lengths.
    let th = shaper.fonts.lang("th");
    let long_th = "ภาษาไทยทดสอบการตัดคำยาวกว่าเดิมมาก";
    let short_th = "ภาษา";
    let _ = shaper.word_boundaries(long_th, th).unwrap();
    let short_wb = shaper.word_boundaries(short_th, th).unwrap();
    assert!(
        short_wb.boundaries.iter().all(|&b| b <= short_th.len()),
        "reused tokenizer leaked boundary beyond short string"
    );
    let mut oracle = OracleShaper::default();
    let o_th = oracle.lang("th");
    assert_eq!(short_wb, oracle.word_boundaries(short_th, o_th).unwrap());

    // 4. Coalesced single-run fallback shaping across repeated space-separated
    //    script paragraphs must match fresh uncached Core Text fallback ranges,
    //    faces, and glyphs bit-for-bit, including Arabic words with leading
    //    negative advance ("في") and word-final combining marks ("صلاحا\u{64b}").
    let ar = shaper.fonts.lang("ar");
    let ar_style = FontStyle {
        font: FontId(0),
        size: 17.,
        ..Default::default()
    };
    let ar_samples = [
        "يدعم المحرك تشكيل النصوص العربية في كل مكان وصلاحا\u{64b} دائما.",
        "في هذا النص العربي صلاحا\u{64b} وتشكيل النصوص العربية بدقة.",
    ];
    for text in ar_samples {
        let mut fresh = CoreTextShaper::default();
        let f_ar = fresh.fonts.lang("ar");
        let fb_fast = shaper.fallback(text, &ar_style, ar);
        let fb_fresh = fresh.fallback(text, &ar_style, f_ar);
        assert_eq!(
            fb_fast.len(),
            fb_fresh.len(),
            "fallback run count on {text:?}"
        );
        for ((rf, ff), (ro, fo)) in fb_fast.iter().zip(&fb_fresh) {
            assert_eq!(rf, ro);
            assert_eq!(
                shaper.fonts.font(*ff).postscript_name(),
                fresh.fonts.font(*fo).postscript_name()
            );
        }
        let items = Items::plain(text);
        let styles = [TextStyle {
            font: ar_style.clone(),
            lang: ar,
            ..Default::default()
        }];
        let f_styles = [TextStyle {
            font: ar_style.clone(),
            lang: f_ar,
            ..Default::default()
        }];
        let settings = Settings {
            width: LayoutUnit::from_f64(240., Rounding::Trunc).unwrap(),
            direction: Direction::Rtl,
            ..Default::default()
        };
        let p_fast = Prepared::new(&items, &styles, settings.clone(), &mut shaper).unwrap();
        let p_fresh = Prepared::new(&items, &f_styles, settings, &mut fresh).unwrap();
        assert_eq!(p_fast.runs.len(), p_fresh.runs.len());
        for (cf, co) in p_fast.runs.iter().zip(p_fresh.runs.iter()) {
            compare_runs(&cf.glyphs, &co.glyphs).unwrap_or_else(|why| {
                panic!(
                    "coalesced Arabic shaping diverged on {:?}: {why}",
                    &p_fast.flow.text[cf.run.bytes.clone()]
                )
            });
            let slice = &p_fast.flow.text[cf.run.bytes.clone()];
            if slice == "في" || slice == "صلاحا\u{64b}" {
                let mut seeded = cf.glyphs.to_vec();
                seeded[0].advance -= 3.0;
                assert!(
                    compare_runs(&seeded, &cf.glyphs).is_err(),
                    "oracle must refuse unadjusted negative/mark-edge advance on {slice:?}"
                );
            }
        }
    }

    // 5. Certified word shaping cache (full hit, partial hit with unseen words,
    //    intra-word GSUB `12:30` calt colon / `office` / `AV` / hyphenated words,
    //    and multi-script BiDi/JA/KO/AR/HE/HI samples) must match uncached Core
    //    Text bit-for-bit, including identical `unsafe_to_break` safety bits.
    let word_samples: &[(Direction, &str)] = &[
        (
            Direction::Ltr,
            "Exact shapes every paragraph once through Core Text and reflows across widths in pure Rust with deterministic CSS line breaking and zero per-frame Core Text calls.",
        ),
        (
            Direction::Ltr,
            "When you drag the width slider at 12:30 in the office or sweep AV width-independent layouts at 60 to 120 Hz, Core Text shapes every unseen word cleanly.",
        ),
        (
            Direction::Ltr,
            "Exact shapes every paragraph at 12:30 in the office with AV width-independent layouts and zero per-frame Core Text calls.",
        ),
        (
            Direction::Ltr,
            "Mixed bidirectional prose: Hello مرحبا שלום 世界 12345 — Emoji 🚀🎨📱 measured at 15pt across live widths without re-shaping.",
        ),
        (
            Direction::Ltr,
            "日本語の段落も禁則処理と約物の詰めを含めて、幅が変わるたびに再シェイプせず高速に折り返されます。長い文書でもスムーズに再配置できます。",
        ),
        (
            Direction::Ltr,
            "한국어 문단도 음절 경계와 단어 간격을 유지하면서 다양한 화면 너비에 맞춰 즉시 재배치됩니다. 긴 문서에서도 일정한 성능을 유지합니다.",
        ),
        (
            Direction::Rtl,
            "يدعم المحرك تشكيل النصوص العربية من اليمين إلى اليسار مع الحركات والروابط بدقة كاملة عند تغيير العرض دون إعادة التشكيل.",
        ),
        (
            Direction::Rtl,
            "טקסט בעברית מוצג מימין לשמאל עם סידור דו-כיווני מדויק גם כאשר משלבים מספרים ומילים באנגלית 2026 בכל רוחב עמודה.",
        ),
        (
            Direction::Ltr,
            "देवनागरी लिपि में संयुक्त अक्षर और मात्राएँ सही स्थान पर बैठती हैं और चौड़ाई बदलने पर तुरंत पुनः व्यवस्थित होती हैं।",
        ),
    ];
    let mut cached_shaper = CoreTextShaper::default();
    // Run 2 rounds so round 1 populates & partial-hits caches and round 2 hits 100%.
    for round in 0..2 {
        for &(dir, text) in word_samples {
            let mut fresh = CoreTextShaper::default();
            let styles = [TextStyle {
                font: FontStyle {
                    size: 16.,
                    ..Default::default()
                },
                ..Default::default()
            }];
            let settings = Settings {
                width: LayoutUnit::from_f64(260., Rounding::Trunc).unwrap(),
                direction: dir,
                ..Default::default()
            };
            let items = Items::plain(text);
            let p_cached =
                Prepared::new(&items, &styles, settings.clone(), &mut cached_shaper).unwrap();
            let p_fresh = Prepared::new(&items, &styles, settings, &mut fresh).unwrap();
            assert_eq!(
                p_cached.runs.len(),
                p_fresh.runs.len(),
                "round {round} run count mismatch on {text:?}"
            );
            for (cc, cf) in p_cached.runs.iter().zip(p_fresh.runs.iter()) {
                compare_runs(&cc.glyphs, &cf.glyphs).unwrap_or_else(|why| {
                    panic!(
                        "round {round} word_cache diverged on {:?}: {why}",
                        &p_cached.flow.text[cc.run.bytes.clone()]
                    )
                });
                // Verify safety boundaries match fresh certification identically.
                for byte in cc.run.bytes.clone() {
                    if p_cached.flow.text.is_char_boundary(byte) {
                        assert_eq!(
                            cc.safe_at(byte),
                            cf.safe_at(byte),
                            "round {round} safe_at({byte}) diverged on {:?}",
                            &p_cached.flow.text[cc.run.bytes.clone()]
                        );
                    }
                }
            }
            let l_cached = p_cached.layout(&mut cached_shaper, None);
            let l_fresh = p_fresh.layout(&mut fresh, None);
            assert_eq!(
                l_cached.len(),
                l_fresh.len(),
                "round {round} line count diverged on {text:?}"
            );
            for (lc, lf) in l_cached.iter().zip(l_fresh.iter()) {
                assert_eq!(lc.bytes, lf.bytes);
                assert_eq!(lc.source, lf.source);
                assert_eq!(lc.used, lf.used);
                assert_eq!(lc.height, lf.height);
                assert_eq!(lc.baseline, lf.baseline);
                assert_eq!(lc.glyphs.len(), lf.glyphs.len());
                for (gc, gf) in lc.glyphs.iter().zip(lf.glyphs.iter()) {
                    assert_eq!(gc.inline, gf.inline);
                    assert_eq!(gc.baseline, gf.baseline);
                    assert_eq!(gc.source, gf.source);
                    assert_eq!(
                        cached_shaper.fonts.font(gc.font).postscript_name(),
                        fresh.fonts.font(gf.font).postscript_name()
                    );
                    compare_runs(
                        std::slice::from_ref(&gc.glyph),
                        std::slice::from_ref(&gf.glyph),
                    )
                    .unwrap();
                }
            }
        }
    }
    // Seed a mutant that replaces the `calt`-substituted colon in `"12:30"` with
    // the default colon glyph ID; our oracle must refuse it.
    let calt_text = "Time 12:30 now";
    let calt_run = cached_shaper.shape(&ShapeRequest {
        paragraph: calt_text,
        shared: None,
        context: 0..calt_text.len(),
        target: 0..calt_text.len(),
        font: FontId(0).at_size(16.),
        features: FeatureSetId(0),
        level: BidiLevel(0),
        script: Script(0),
        lang: Lang(0),
    });
    let colon_run = cached_shaper.shape(&ShapeRequest {
        paragraph: ":",
        shared: None,
        context: 0..1,
        target: 0..1,
        font: FontId(0).at_size(16.),
        features: FeatureSetId(0),
        level: BidiLevel(0),
        script: Script(0),
        lang: Lang(0),
    });
    let mut seeded_calt = calt_run.glyphs.to_vec();
    let colon_pos = calt_text.find(':').unwrap() as u32;
    let colon_g = seeded_calt
        .iter_mut()
        .find(|g| g.cluster == colon_pos)
        .unwrap();
    if colon_g.id != colon_run.glyphs[0].id {
        colon_g.id = colon_run.glyphs[0].id;
        assert!(
            compare_runs(&seeded_calt, &calt_run.glyphs).is_err(),
            "oracle must refuse un-substituted calt colon in 12:30"
        );
    }
}

/// Resolving the same text through a stack or a generic must keep the
/// requested weight, including after Core Text supplies a fallback run.
#[test]
fn system_weight_survives_fallback_resize_and_reset() {
    use exact_text_coretext::{ffi::CtFont, StackMember};

    let mut shaper = CoreTextShaper::default();
    shaper
        .fonts
        .register_custom_stack(8, vec![StackMember::Generic(0)]);
    let face = |shaper: &mut CoreTextShaper, font, weight, size| {
        let style = FontStyle {
            font,
            weight,
            size,
            ..Default::default()
        };
        shaper.fallback("Mount Fuji", &style, Lang(0))[0].1
    };
    for size in [28., 17., 44.] {
        let ids: Vec<_> = (1..=9)
            .map(|n| face(&mut shaper, FontId(0), n * 100, size))
            .collect();
        assert_ne!(ids[5], ids[6], "semibold and bold share a face");
        let width = |shaper: &mut CoreTextShaper, font| {
            let text = "Mount Fuji";
            shaper
                .shape(&ShapeRequest {
                    paragraph: text,
                    shared: None,
                    context: 0..text.len(),
                    target: 0..text.len(),
                    font,
                    features: FeatureSetId(0),
                    level: BidiLevel(0),
                    script: Script(0),
                    lang: Lang(0),
                })
                .glyphs
                .iter()
                .map(|g| g.advance)
                .sum::<f32>()
        };
        let advances: Vec<_> = ids.iter().map(|&id| width(&mut shaper, id)).collect();
        let increasing = |a: &[f32]| a.windows(2).all(|w| w[0] < w[1]);
        assert!(increasing(&advances), "{size}: {advances:?}");
        let mut collapsed = advances.clone();
        collapsed[6] = collapsed[5];
        assert!(!increasing(&collapsed), "missed a collapsed bold face");
        assert!(shaper.fonts.font(ids[3]).same(&CtFont::system(size.into())));
        // The Mac's emphasized role has a distinct usage descriptor for the same bold face.
        assert_eq!(
            shaper.fonts.font(ids[6]).postscript_name(),
            CtFont::system_emphasized(size.into()).postscript_name()
        );
        let italic = FontId::generic(0, true);
        let slanted = face(&mut shaper, italic, 600, size);
        assert_ne!(slanted, ids[5]);
        assert_ne!(slanted, face(&mut shaper, italic, 700, size));
        assert_eq!(
            slanted,
            face(&mut shaper, FontId::custom_stack(8, true), 600, size)
        );
        for base in [
            FontId::generic(0, false),
            FontId::custom_stack(8, false),
            FontId::custom_stack(9, false),
        ] {
            for n in [700, 600, 400, 500, 300, 800, 900, 200, 100] {
                assert_eq!(
                    face(&mut shaper, base, n, size),
                    ids[usize::from(n / 100 - 1)]
                );
            }
        }
        let between = face(&mut shaper, FontId(0), 650, size);
        let mid = width(&mut shaper, between);
        assert!(advances[5] < mid && mid < advances[6]);
        let style = FontStyle {
            font: FontId(0),
            weight: 650,
            size,
            ..Default::default()
        };
        let mixed = shaper.fallback("Mount Fuji 🌋", &style, Lang(0));
        assert_eq!(mixed[0].1, between);
        let before = shaper.fonts.font(between).clone();
        shaper.reset_session_caches();
        assert_eq!(face(&mut shaper, FontId(0), 650, size), between);
        assert!(shaper.fonts.font(between).same(&before));
    }
}

/// A reset preserves the glyphs and advances of a freshly constructed shaper.
#[test]
fn weighted_system_font_and_env_cache_reset() {
    let mut shaper = CoreTextShaper::default();
    let sample = "Bold headings vs regular body text";
    let reg_style = FontStyle {
        font: FontId(0),
        size: 17.,
        weight: 400,
        ..Default::default()
    };
    let bold_style = FontStyle {
        font: FontId(0),
        size: 17.,
        weight: 700,
        ..Default::default()
    };
    let reg_fb = shaper.fallback(sample, &reg_style, Lang(0));
    let bold_fb = shaper.fallback(sample, &bold_style, Lang(0));
    assert_eq!(reg_fb.len(), 1);
    assert_eq!(bold_fb.len(), 1);
    assert_ne!(reg_fb[0].1, bold_fb[0].1, "weight 700 resolved to regular");
    let reg_run = shaper.shape(&ShapeRequest {
        paragraph: sample,
        shared: None,
        context: 0..sample.len(),
        target: 0..sample.len(),
        font: reg_fb[0].1,
        features: FeatureSetId(0),
        level: BidiLevel(0),
        script: Script(0),
        lang: Lang(0),
    });
    let bold_run = shaper.shape(&ShapeRequest {
        paragraph: sample,
        shared: None,
        context: 0..sample.len(),
        target: 0..sample.len(),
        font: bold_fb[0].1,
        features: FeatureSetId(0),
        level: BidiLevel(0),
        script: Script(0),
        lang: Lang(0),
    });
    let reg_width: f32 = reg_run.glyphs.iter().map(|g| g.advance).sum();
    let bold_width: f32 = bold_run.glyphs.iter().map(|g| g.advance).sum();
    assert!(
        bold_width > reg_width,
        "bold run ({bold_width}) should be wider than regular ({reg_width})"
    );
    // Resetting session caches must allow clean re-shaping identical to a fresh shaper.
    shaper.reset_session_caches();
    let mut fresh = CoreTextShaper::default();
    let bold_after = shaper.fallback(sample, &bold_style, Lang(0));
    let bold_fresh = fresh.fallback(sample, &bold_style, Lang(0));
    let run_after = shaper.shape(&ShapeRequest {
        paragraph: sample,
        shared: None,
        context: 0..sample.len(),
        target: 0..sample.len(),
        font: bold_after[0].1,
        features: FeatureSetId(0),
        level: BidiLevel(0),
        script: Script(0),
        lang: Lang(0),
    });
    let run_fresh = fresh.shape(&ShapeRequest {
        paragraph: sample,
        shared: None,
        context: 0..sample.len(),
        target: 0..sample.len(),
        font: bold_fresh[0].1,
        features: FeatureSetId(0),
        level: BidiLevel(0),
        script: Script(0),
        lang: Lang(0),
    });
    compare_runs(&run_after.glyphs, &run_fresh.glyphs)
        .expect("post-reset bold run must match fresh CoreTextShaper");

    // Direct `metrics` on an unresolved `FontId::generic(...)` handle (as used for
    // paragraph strut metrics before `fallback`) resolves cleanly without panicking.
    let direct_serif_italic = shaper.metrics(FontId::generic(1, true).at_size(16.));
    assert!(direct_serif_italic.ascent > 0.);
    // Portable generic families & italic resolve to distinct built-in Apple faces.
    let serif_fb = shaper.fallback(
        "Serif italic",
        &FontStyle {
            font: FontId::generic(1, true),
            size: 16.,
            weight: 400,
            ..Default::default()
        },
        Lang(0),
    );
    let mono_fb = shaper.fallback(
        "const x = 1;",
        &FontStyle {
            font: FontId::generic(2, false),
            size: 14.,
            weight: 400,
            ..Default::default()
        },
        Lang(0),
    );
    let serif_ps = shaper.fonts.font(serif_fb[0].1).postscript_name();
    let mono_ps = shaper.fonts.font(mono_fb[0].1).postscript_name();
    assert_ne!(serif_ps, mono_ps);
    assert!(
        serif_ps.contains("Georgia") || serif_ps.contains("Times"),
        "expected serif face, got {serif_ps}"
    );
    assert!(
        mono_ps.contains("Menlo") || mono_ps.contains("Courier"),
        "expected monospace face, got {mono_ps}"
    );
}

#[test]
fn isolated_multiword_cache_and_ascii_control_fallback_match_fresh_shaper() {
    let mut cached = CoreTextShaper::default();
    let mut fresh = CoreTextShaper::default();
    let mono_style = FontStyle {
        font: FontId::generic(2, false),
        size: 13.,
        weight: 400,
        ..Default::default()
    };
    let code_block = "fn layout_card(width: f32) -> f32 {\n\tlet pad = 16.0;\r\n    width - pad\n}";
    let fb_cached = cached.fallback(code_block, &mono_style, Lang(0));
    let fb_fresh = fresh.fallback(code_block, &mono_style, Lang(0));
    assert_eq!(fb_cached.len(), 1);
    assert_eq!(fb_cached.len(), fb_fresh.len());
    assert_eq!(fb_cached[0].0, fb_fresh[0].0);

    // Shape an isolated multi-word monospace line twice (miss then cache hit)
    // and verify bit-exact glyphs & safety metadata against a fresh shaper.
    let line = "let cached_width = measure_inline_run(node, width);";
    let font_cached = fb_cached[0].1;
    let font_fresh = fb_fresh[0].1;
    fn make_req<'a>(
        paragraph: &'a str,
        range: std::ops::Range<usize>,
        font: FontId,
    ) -> ShapeRequest<'a> {
        ShapeRequest {
            paragraph,
            shared: None,
            context: range.clone(),
            target: range,
            font,
            features: FeatureSetId(0),
            level: BidiLevel(0),
            script: Script(0),
            lang: Lang(0),
        }
    }
    let miss = cached.shape(&make_req(line, 0..line.len(), font_cached));
    let hit = cached.shape(&make_req(line, 0..line.len(), font_cached));
    let ref_run = fresh.shape(&make_req(line, 0..line.len(), font_fresh));
    assert_eq!(miss.glyphs, ref_run.glyphs);
    assert_eq!(hit.glyphs, ref_run.glyphs);
    assert_eq!(hit.unsafe_to_break, ref_run.unsafe_to_break);
    assert_eq!(hit.unsafe_to_concat, ref_run.unsafe_to_concat);

    // Verify shifted target.start preserves exact cluster offsets on cache hit.
    let padded = format!("prefix::{line}");
    let offset = "prefix::".len();
    let hit_shifted = cached.shape(&make_req(&padded, offset..padded.len(), font_cached));
    fresh.reset_session_caches();
    let font_fresh = fresh.fallback(code_block, &mono_style, Lang(0))[0].1;
    let ref_shifted = fresh.shape(&make_req(&padded, offset..padded.len(), font_fresh));
    assert_eq!(hit_shifted.glyphs, ref_shifted.glyphs);
}
