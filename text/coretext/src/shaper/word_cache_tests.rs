use super::*;

#[test]
fn isolated_runs_use_the_cache_without_certifying_word_boundaries() {
    let mut shaper = CoreTextShaper::default();
    let style = FontStyle::default();
    let code = "let x = 0;\r\n\treturn x;\n";
    let font = shaper.fallback(code, &style, Lang(0))[0].1;
    assert!(shaper.scratch.utf16.units.is_empty());
    // The first word exceeds the assembly limit, even on a certified face.
    let long = "a".repeat(MAX_CACHED_WORD_BYTES + 1);
    let text = format!("{long} {long}");
    let req = ShapeRequest {
        paragraph: &text,
        shared: None,
        context: 0..text.len(),
        target: 0..text.len(),
        font,
        features: style.features,
        level: BidiLevel(0),
        script: exact_layout::Script(0),
        lang: Lang(0),
    };
    let first = shaper.shape(&req);
    let key = WordCacheKey {
        font,
        lang: req.lang,
        level: req.level,
        features: req.features,
    };
    assert!(!shaper.word_cache.get(&key, &text).unwrap().concat_safe);
    assert_eq!(shaper.try_shape_isolated_run(&req), Some(first.clone()));
    shaper.scratch.utf16.units.clear();
    assert_eq!(shaper.shape(&req), first);
    assert!(shaper.scratch.utf16.units.is_empty());
    assert_eq!(shaper.word_cache.total_glyphs, first.glyphs.len());
    shaper.reset_session_caches();
    assert_eq!(shaper.word_cache.total_glyphs, 0);
}

#[test]
fn glyph_limit_applies_to_upgrades_and_oversized_runs() {
    let key = WordCacheKey {
        font: FontId(0),
        lang: Lang(0),
        level: BidiLevel(0),
        features: FeatureSetId(0),
    };
    let glyph = Glyph {
        id: 1,
        advance: 1.,
        x_offset: 0.,
        y_offset: 0.,
        cluster: 0,
    };
    let entry = |len, concat_safe| CachedWord {
        glyphs: vec![glyph; len].into_boxed_slice(),
        cluster_count: 1,
        safe_interior_clusters: Box::default(),
        concat_safe,
    };
    let mut cache = WordCache::default();
    cache.insert(key, "a", entry(MAX_WORD_CACHE_GLYPHS - 1, false));
    cache.insert(key, "b", entry(1, false));
    cache.insert(key, "b", entry(2, true));
    assert!(cache.total_glyphs <= MAX_WORD_CACHE_GLYPHS);
    cache.insert(key, "c", entry(MAX_WORD_CACHE_GLYPHS + 1, false));
    assert!(cache.get(&key, "c").is_none());
    cache.insert(key, "d", entry(1, false));
    assert_eq!(cache.total_glyphs, 1);
    assert_eq!(cache.len(), 1);
}
