use super::*;
use exact_scene::text::{Paragraph, TextRun};

#[derive(Default)]
struct Calls(Cell<usize>);

impl AndroidMeasure for Calls {
    fn measure(
        &self,
        text: &str,
        size: f32,
        weight: u16,
        line: f32,
        tabular: bool,
        width: f32,
    ) -> Metrics {
        self.0.set(self.0.get() + 1);
        FixedMeasure.measure(text, size, weight, line, tabular, width)
    }
}

fn ask(cache: &CachedMeasure<Calls>, runs: &[TextRun<'_>], width: f32) -> Metrics {
    cache.measure(&Measurement {
        runs,
        paragraph: Paragraph::initial(ResolvedStyle::initial()),
        width: AxisOffer::Definite(width),
        height: AxisOffer::MaxContent,
        exclusions: &[],
        atoms: Default::default(),
    })
}

#[test]
fn one_natural_line_fits_each_offer_without_changing_normal_wraps() {
    let cache = CachedMeasure::new(Calls::default());
    let style = ResolvedStyle {
        line_height: Some(24.0),
        ..ResolvedStyle::initial()
    };
    let runs = [TextRun::new("Several words", style)];
    let measure = |white_space, line_clamp, width| {
        cache.measure(&Measurement {
            runs: &runs,
            paragraph: Paragraph {
                white_space,
                line_clamp,
                ..Paragraph::initial(style)
            },
            width,
            height: AxisOffer::MaxContent,
            exclusions: &[],
            atoms: Default::default(),
        })
    };
    let narrow = AxisOffer::Definite(48.0);
    let wrapped = measure(WhiteSpace::Normal, 0, narrow);
    assert_eq!(wrapped.height, 72.0);
    let nowrap = measure(WhiteSpace::Nowrap, 0, narrow);
    assert_eq!((nowrap.width, nowrap.height), (48.0, 24.0));
    let clamped = measure(WhiteSpace::Normal, 1, AxisOffer::Definite(34.0));
    assert_eq!((clamped.width, clamped.height), (34.0, 24.0));
    let natural = measure(WhiteSpace::Nowrap, 0, AxisOffer::MinContent);
    assert!(natural.width > 48.0);
    let minimum = measure(WhiteSpace::Normal, 0, AxisOffer::MinContent);
    assert!(minimum.width < natural.width);
    assert_eq!(
        measure(WhiteSpace::Normal, 1, AxisOffer::MinContent),
        minimum
    );
    assert_eq!(measure(WhiteSpace::Normal, 0, narrow), wrapped);
    assert_eq!(cache.inner.0.get(), 3);
    assert_eq!(measure(WhiteSpace::Normal, 2, narrow).height, 48.0);
    assert_eq!(measure(WhiteSpace::Normal, 3, narrow).height, 72.0);
    let measured = cache.inner.0.get();
    assert_eq!(measure(WhiteSpace::Normal, 2, narrow).height, 48.0);
    assert_eq!(measure(WhiteSpace::Normal, 0, narrow), wrapped);
    assert_eq!(cache.inner.0.get(), measured);
}

#[test]
fn keep_a_recurring_label_when_a_long_list_fills_the_cache() {
    let cache = CachedMeasure::new(Calls::default());
    let style = ResolvedStyle::initial();
    let label = [TextRun::new("Draft", style)];
    for n in 0..MEASURE_CACHE_CAP * 2 {
        ask(&cache, &label, 100.0);
        ask(&cache, &[TextRun::new(n.to_string(), style)], 100.0);
    }
    assert_eq!(cache.inner.0.get(), MEASURE_CACHE_CAP * 2 + 1);
    assert!(cache.cache.borrow().len() <= MEASURE_CACHE_CAP);
}

#[test]
fn a_cold_session_allocates_no_table_and_an_entire_list_fits() {
    let cache = CachedMeasure::new(Calls::default());
    assert_eq!(cache.cache.borrow().capacity(), 0);
    for _ in 0..2 {
        for n in 0..MEASURE_CACHE_CAP {
            let row = TextRun::new(n.to_string(), ResolvedStyle::initial());
            ask(&cache, &[row], 120.0);
        }
        assert_eq!(cache.inner.0.get(), MEASURE_CACHE_CAP);
    }
}

#[test]
fn cache_distinguishes_text_style_and_width_while_reusing_equal_requests() {
    let cache = CachedMeasure::new(Calls::default());
    let base = ResolvedStyle::initial();
    let text = "a\0🌱";
    let mut family = base;
    family.font_family += 1;
    let mut bolder = base;
    bolder.font_weight += 1;
    let mut larger = base;
    larger.font_size += 1.0;
    let mut taller = base;
    taller.line_height = Some(19.0);
    let mut numeric = base;
    numeric.font_variant_numeric ^= 1;
    let cases = [
        (text, base, 100.0),
        (text, family, 100.0),
        (text, bolder, 100.0),
        (text, larger, 100.0),
        (text, taller, 100.0),
        (text, numeric, 100.0),
        (text, base, 10.0),
        ("a\0🌳", base, 100.0),
    ];
    for _ in 0..2 {
        for (value, style, width) in cases {
            let actual = ask(&cache, &[TextRun::new(value, style)], width);
            assert_eq!(
                actual,
                FixedMeasure.measure_paragraph(value, style, &[], width)
            );
        }
        assert_eq!(cache.inner.0.get(), cases.len());
    }
}

#[cfg(any(feature = "inline-text", not(exact_native)))]
#[test]
fn later_spans_and_their_boundaries_stay_in_the_key() {
    let cache = CachedMeasure::new(Calls::default());
    let a = ResolvedStyle::initial();
    let b = ResolvedStyle {
        font_weight: a.font_weight + 1,
        ..a
    };
    for _ in 0..2 {
        for (start, end, style) in [("🌱", "ab", a), ("🌱", "ab", b), ("🌱a", "b", b)] {
            let runs = [TextRun::new(start, a), TextRun::new(end, style)];
            ask(&cache, &runs, 120.0);
        }
        assert_eq!(cache.inner.0.get(), 3);
    }
}

#[test]
fn rolling_over_the_request_count_keeps_only_the_recent_rows() {
    let cache = CachedMeasure::new(Calls::default());
    let ask_row = |n: usize| {
        ask(
            &cache,
            &[TextRun::new(n.to_string(), ResolvedStyle::initial())],
            120.0,
        )
    };
    for n in 0..MEASURE_CACHE_CAP {
        ask_row(n);
    }
    cache.clock.set(u32::MAX - 1);
    for _ in 0..2 {
        for n in [0, 1, MEASURE_CACHE_CAP] {
            ask_row(n);
        }
    }
    assert_eq!(cache.inner.0.get(), MEASURE_CACHE_CAP + 1);
    assert_eq!(cache.cache.borrow().len(), 3);
}

#[test]
fn a_stream_without_reuse_releases_all_old_rows_at_capacity() {
    let cache = CachedMeasure::new(Calls::default());
    for n in 0..=MEASURE_CACHE_CAP {
        let row = TextRun::new(n.to_string(), ResolvedStyle::initial());
        ask(&cache, &[row], 100.0);
    }
    assert_eq!(cache.cache.borrow().len(), 1);
    assert_eq!(cache.inner.0.get(), MEASURE_CACHE_CAP + 1);
}

#[test]
fn fixed_measure_keeps_baseline_within_height_for_short_and_edge_line_heights() {
    let cases = [
        ("A", 12.0, 0.0, f32::INFINITY),
        ("A", 12.0, 12.0, f32::INFINITY),
        ("A", 12.0, 9.0, f32::INFINITY),
        ("A", 12.0, 4.0, f32::INFINITY),
        ("A", 12.0, 0.5, f32::INFINITY),
        ("A", 12.0, 24.0, f32::INFINITY),
        ("A", 12.0, -3.0, f32::INFINITY),
        ("A", 12.0, f32::NAN, f32::INFINITY),
        ("A", 12.0, f32::INFINITY, f32::INFINITY),
        ("A", 12.0, 9.0, 0.0),
        ("Wrapped text sample", 12.0, 4.0, 24.0),
        ("Wrapped text sample", 12.0, 1.0, 24.0),
        ("Scaled", 24.0, 18.0, f32::INFINITY),
    ];
    for (text, size, lh, width) in cases {
        let m = FixedMeasure.measure(text, size, 400, lh, false, width);
        assert!(
            m.width.is_finite() && m.width >= 0.0,
            "invalid width for ({text}, {size}, {lh}, {width}): {m:?}"
        );
        assert!(
            m.height.is_finite() && m.height >= 0.0,
            "invalid height for ({text}, {size}, {lh}, {width}): {m:?}"
        );
        assert!(
            m.baseline.is_finite() && m.baseline >= 0.0 && m.baseline <= m.height,
            "baseline out of box for ({text}, {size}, {lh}, {width}): {m:?}"
        );
    }
    let short = FixedMeasure.measure("A", 12.0, 400, 9.0, false, f32::INFINITY);
    assert_eq!(short.height, 9.0);
    assert_eq!(short.baseline, 9.0);
    let tiny = FixedMeasure.measure("A", 12.0, 400, 4.0, false, f32::INFINITY);
    assert_eq!(tiny.height, 4.0);
    assert_eq!(tiny.baseline, 4.0);
}

#[test]
fn short_line_height_button_actions_commit() {
    use crate::Session;
    use exact_engine_api::{SafeAreaInsets, Viewport};

    let src = r##"
component App:
  state mode = 0
  action pickNormal:
    mode = 1
  action pickTight:
    mode = 2
  action pickShort:
    mode = 3
  view:
    column width="100%" height="100%" align-items="start":
      text `Selected ${mode}` testId="status"
      button press=pickNormal testId="btn-normal":
        text "Normal"
      button press=pickTight testId="btn-tight":
        text "Tight"
      button press=pickShort testId="btn-short":
        text "Short"
      if mode > 0:
        text "A" font-size=12 line-height=(mode == 1 ? "normal" : mode == 2 ? 1 : "9px") testId="sample"
        text "Alpha Beta Gamma" width=24 font-size=12 line-height=(mode == 3 ? "4px" : "normal") testId="wrapped"
        text "Scaled" line-height=(mode == 3 ? "18px" : "normal") testId="scaled"
"##;
    let plan = contract::compile(src).unwrap().encode();
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };

    fn status_text(session: &Session) -> String {
        let id = session
            .test_ids
            .iter()
            .find_map(|(&id, name)| (name == "status").then_some(id))
            .expect("status testId");
        session
            .snapshot()
            .row::<exact_scene::Text>(id)
            .map_or("", |(_, s)| s.as_str())
            .to_owned()
    }

    fn press_id(session: &mut Session, test_id: &str, now_ms: u64) -> bool {
        let id = session
            .test_ids
            .iter()
            .find_map(|(&id, name)| (name == test_id).then_some(id))
            .unwrap_or_else(|| panic!("{test_id} testId"));
        let gen = session.snapshot().item(id).unwrap().node.generation;
        let rev = session.snapshot().header.revision;
        let accepted = session.press(rev, id, gen, now_ms);
        if accepted {
            let _ = session.take_and_acknowledge_delta();
        }
        accepted
    }

    let mut fixed =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let _ = fixed.take_and_acknowledge_delta();
    assert_eq!(status_text(&fixed), "Selected 0");
    assert!(press_id(&mut fixed, "btn-normal", 10));
    assert_eq!(status_text(&fixed), "Selected 1");
    assert!(press_id(&mut fixed, "btn-tight", 20));
    assert_eq!(status_text(&fixed), "Selected 2");
    assert!(press_id(&mut fixed, "btn-short", 30));
    assert_eq!(status_text(&fixed), "Selected 3");
    assert!(press_id(&mut fixed, "btn-normal", 40));
    assert_eq!(status_text(&fixed), "Selected 1");
    assert!(press_id(&mut fixed, "btn-short", 50));
    assert_eq!(status_text(&fixed), "Selected 3");
}

#[test]
fn measurement_header_packs_the_line_limit_without_aliasing_text_or_flags() {
    #[derive(Default)]
    struct Bytes(Vec<u8>);
    impl Hasher for Bytes {
        fn write(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
        fn finish(&self) -> u64 {
            self.0.len() as u64
        }
    }
    let mut headers = std::collections::HashSet::new();
    for text in ["", "A\0", "文🌱"] {
        for max_lines in [0, 1, 2, line_limit(WhiteSpace::Normal as u32, u32::MAX)] {
            for (italic, tabular) in [(false, false), (true, false), (false, true), (true, true)] {
                let key = MeasureKey {
                    text: Cow::Borrowed(text),
                    #[cfg(any(feature = "inline-text", not(exact_native)))]
                    runs: Vec::new(),
                    size_bits: 0,
                    weight: 0,
                    family: 0,
                    italic,
                    line_bits: 0,
                    tabular,
                    width_bits: 0,
                    max_lines,
                };
                let mut bytes = Bytes::default();
                key.hash(&mut bytes);
                let (header, suffix) = bytes.0.split_at(24);
                assert!(headers.insert(header.to_vec()));
                assert!(suffix.starts_with(text.as_bytes()));
            }
        }
    }
}
