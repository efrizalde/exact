//! Unit tests for Tier-2 inline text layout, line clamping, balance, and EXGL v3 wire encoding.
use super::*;

fn decode_b64(input: &str) -> Vec<u8> {
    let val = |b: u8| -> u8 {
        match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => 0,
        }
    };
    let bytes = input.as_bytes();
    let mut out = Vec::new();
    for c in bytes.chunks_exact(4) {
        let n = (u32::from(val(c[0])) << 18)
            | (u32::from(val(c[1])) << 12)
            | (u32::from(val(c[2])) << 6)
            | u32::from(val(c[3]));
        out.push((n >> 16) as u8);
        if c[2] != b'=' {
            out.push((n >> 8) as u8);
        }
        if c[3] != b'=' {
            out.push(n as u8);
        }
    }
    out
}

#[test]
fn tier2_inline_driver_emits_reflows_and_rolls_back_glyph_lines() {
    let shaper: Rc<RefCell<dyn Shaper>> = Rc::new(RefCell::new(DeterministicShaper::default()));
    let mut driver = driver_all_with_inline(shaper);
    let root = SlotId {
        slot: 1,
        generation: 1,
    };
    let text = SlotId {
        slot: 2,
        generation: 1,
    };
    let mut style = ComputedStyle::default();
    style.font_size = 16 * 64;
    let narrow = Constraints {
        width: 120 * 64,
        height: 600 * 64,
    };
    let wide = Constraints {
        width: 480 * 64,
        height: 600 * 64,
    };

    driver.begin();
    assert!(driver
        .mount(root, None, LayoutKind::Container, &style, "", Some(narrow))
        .unwrap());
    assert!(driver
        .mount(
            text,
            Some(root),
            LayoutKind::Text,
            &style,
            "Hello world from exact Tier 2 inline layout",
            None
        )
        .unwrap());
    let mut deltas = Vec::new();
    driver
        .flush_sync(&TextSource::default(), &mut |d| {
            deltas.push(d);
            Ok(())
        })
        .unwrap();
    while !driver.commit() {}

    let wire_narrow = driver
        .glyph_lines(text)
        .expect("Tier-2 text emits glyph lines");
    let raw_narrow = decode_b64(&wire_narrow);
    assert_eq!(&raw_narrow[0..4], b"EXGL");
    let ver = u16::from_le_bytes(raw_narrow[4..6].try_into().unwrap());
    assert_eq!(ver, 3, "Tier-2 text emits EXGL v3");
    let lines_narrow = u32::from_le_bytes(raw_narrow[8..12].try_into().unwrap());
    let text_len = u32::from_le_bytes(raw_narrow[12..16].try_into().unwrap()) as usize;
    assert_eq!(
        &raw_narrow[16..16 + text_len],
        b"Hello world from exact Tier 2 inline layout"
    );
    assert!(
        lines_narrow >= 2,
        "narrow width must wrap into multiple lines, got {lines_narrow}"
    );

    // Resize wider in a turn, verify fewer lines, then roll back and verify restoration.
    driver.begin();
    driver.constrain_root(root, wide).unwrap();
    driver
        .flush_sync(&TextSource::default(), &mut |_| Ok(()))
        .unwrap();
    let wire_wide = driver
        .glyph_lines(text)
        .expect("wider reflow keeps glyph lines");
    let raw_wide = decode_b64(&wire_wide);
    let lines_wide = u32::from_le_bytes(raw_wide[8..12].try_into().unwrap());
    assert!(
        lines_wide < lines_narrow,
        "wider width must reduce line count ({lines_wide} < {lines_narrow})"
    );
    while driver.rollback().is_none() {}
    assert_eq!(
        driver.glyph_lines(text).as_deref(),
        Some(wire_narrow.as_str())
    );

    // Tier-1 driver stays silent (`None`) for glyph_lines.
    let mut tier1 = driver_all_without_inline();
    tier1.begin();
    assert!(tier1
        .mount(root, None, LayoutKind::Container, &style, "", Some(narrow))
        .unwrap());
    assert!(tier1
        .mount(text, Some(root), LayoutKind::Text, &style, "Hello", None)
        .unwrap());
    tier1
        .flush_sync(&TextSource::default(), &mut |_| Ok(()))
        .unwrap();
    while !tier1.commit() {}
    assert!(tier1.glyph_lines(text).is_none());
    assert!(tier1.tight_text_width(text, 200 * 64, 64).is_none());
}

/// Parses line `used` widths (in points) and run headers from a Base64 EXGL v3 payload.
fn exgl_v2_line_widths(b64: &str) -> (String, Vec<f32>, Vec<(u32, f32, u32, u8, u32)>) {
    let raw = decode_b64(b64);
    assert_eq!(&raw[0..4], b"EXGL");
    let ver = u16::from_le_bytes(raw[4..6].try_into().unwrap());
    assert_eq!(ver, 3);
    let line_count = u32::from_le_bytes(raw[8..12].try_into().unwrap()) as usize;
    let text_len = u32::from_le_bytes(raw[12..16].try_into().unwrap()) as usize;
    let text = String::from_utf8(raw[16..16 + text_len].to_vec()).unwrap();
    let mut at = 16 + text_len;
    let mut widths = Vec::with_capacity(line_count);
    let mut runs_meta = Vec::new();
    for _ in 0..line_count {
        let used = f32::from_le_bytes(raw[at + 12..at + 16].try_into().unwrap());
        let run_count = u32::from_le_bytes(raw[at + 20..at + 24].try_into().unwrap()) as usize;
        at += 24;
        widths.push(used);
        for _ in 0..run_count {
            let face = u32::from_le_bytes(raw[at..at + 4].try_into().unwrap());
            let size = f32::from_le_bytes(raw[at + 4..at + 8].try_into().unwrap());
            let color = u32::from_le_bytes(raw[at + 8..at + 12].try_into().unwrap());
            let deco = raw[at + 12];
            let gcount = u32::from_le_bytes(raw[at + 13..at + 17].try_into().unwrap());
            at += 17 + (gcount as usize) * 22;
            runs_meta.push((face, size, color, deco, gcount));
        }
    }
    assert_eq!(at, raw.len());
    (text, widths, runs_meta)
}

#[test]
fn tier2_text_wrap_balance_and_tight_width() {
    use exact_core::{
        style_ir::{StyleIr, StyleOperand, StylePropId, StyleRule, StyleSite, StyleValue},
        CoreSession,
    };
    let shaper: Rc<RefCell<dyn Shaper>> = Rc::new(RefCell::new(DeterministicShaper::default()));
    let mut session = CoreSession::new(1);
    session.set_layout_driver(Some(driver_all_with_inline(shaper)));
    let phrase = "Balanced headlines avoid an awkward short orphan word";

    let font_rule = StyleRule {
        selector: Default::default(),
        specificity: 0,
        order: 0,
        property: StylePropId::FONT_SIZE,
        operand: StyleOperand::Value(StyleValue::Length(16 * 64)),
    };
    let greedy_site = StyleSite::new(StyleIr::compile(&[font_rule.clone()]).unwrap());
    let bal_site = StyleSite::new(
        StyleIr::compile(&[
            font_rule,
            StyleRule {
                selector: Default::default(),
                specificity: 0,
                order: 1,
                property: StylePropId::TEXT_WRAP_STYLE,
                operand: StyleOperand::Value(StyleValue::Keyword(1)),
            },
        ])
        .unwrap(),
    );

    let box_w = 240 * 64;
    let space = Constraints::new(box_w, 600 * 64);
    let (root, greedy_slot, balanced_slot) = session
        .turn(|turn| {
            let root =
                turn.layout_node("", None, LayoutKind::Container, space, greedy_site.clone())?;
            let g = turn.layout_node(
                phrase,
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                greedy_site.clone(),
            )?;
            let b = turn.layout_node(
                phrase,
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                bal_site.clone(),
            )?;
            Ok((root, g, b))
        })
        .unwrap();
    assert_eq!(
        session
            .computed_style(balanced_slot)
            .unwrap()
            .typography()
            .text_wrap_style,
        1
    );

    let (_, greedy_w, _) = exgl_v2_line_widths(&session.glyph_lines(greedy_slot).unwrap());
    let (_, bal_w, _) = exgl_v2_line_widths(&session.glyph_lines(balanced_slot).unwrap());
    assert_eq!(greedy_w.len(), bal_w.len(), "balance preserves line count");
    assert!(greedy_w.len() >= 2);
    let spread = |ws: &[f32]| {
        let max = ws.iter().copied().fold(0.0f32, f32::max);
        let min = ws.iter().copied().fold(f32::MAX, f32::min);
        max - min
    };
    assert!(
        spread(&bal_w) < spread(&greedy_w),
        "balanced line spread ({bal_w:?}) must be strictly tighter than greedy ({greedy_w:?})"
    );

    // Exact shrink-wrap width (`tight_width_exact`) finds a width <= max_width
    // that preserves line count without overflow.
    let tight = session
        .tight_text_width(greedy_slot, box_w, 64)
        .expect("Tier-2 tight_text_width returns Some");
    assert!(tight > 0 && tight <= box_w);
    session
        .turn(|turn| {
            turn.constrain_root(root, Constraints::new(tight, 600 * 64))?;
            Ok(())
        })
        .unwrap();
    let (_, tight_w, _) = exgl_v2_line_widths(&session.glyph_lines(greedy_slot).unwrap());
    assert_eq!(
        tight_w.len(),
        greedy_w.len(),
        "tight width must preserve line count"
    );
}

#[test]
fn tier2_multi_run_inline_spans_and_env_revision_invalidation() {
    struct CountingShaper {
        inner: DeterministicShaper,
        shapes: usize,
    }
    impl Shaper for CountingShaper {
        fn shape(&mut self, req: &ShapeRequest<'_>) -> ShapedRun {
            self.shapes += 1;
            self.inner.shape(req)
        }
        fn metrics(&mut self, font: FontId) -> FontMetrics {
            self.inner.metrics(font)
        }
        fn fallback(
            &mut self,
            text: &str,
            style: &FontStyle,
            lang: Lang,
        ) -> Vec<(Range<usize>, FontId)> {
            self.inner.fallback(text, style, lang)
        }
        fn word_boundaries(&mut self, text: &str, lang: Lang) -> Option<Segmentation> {
            self.inner.word_boundaries(text, lang)
        }
        fn capabilities(&self) -> ShaperCapabilities {
            self.inner.capabilities()
        }
    }
    let shaper_rc = Rc::new(RefCell::new(CountingShaper {
        inner: DeterministicShaper::default(),
        shapes: 0,
    }));
    let mut driver = driver_all_with_inline(shaper_rc.clone());
    let root = SlotId {
        slot: 1,
        generation: 1,
    };
    let text = SlotId {
        slot: 2,
        generation: 1,
    };
    let mut style = ComputedStyle::default();
    style.font_size = 16 * 64;

    driver.begin();
    assert!(driver
        .mount(
            root,
            None,
            LayoutKind::Container,
            &style,
            "",
            Some(Constraints {
                width: 320 * 64,
                height: 600 * 64
            })
        )
        .unwrap());
    assert!(driver
        .mount(
            text,
            Some(root),
            LayoutKind::Text,
            &style,
            "Plain hello world",
            None
        )
        .unwrap());
    driver
        .flush_sync(&TextSource::default(), &mut |_| Ok(()))
        .unwrap();
    while !driver.commit() {}
    let shapes_after_first = shaper_rc.borrow().shapes;
    assert!(shapes_after_first > 0);

    // Resizing width reuses cached `PreparedCore` with zero new shaping calls.
    driver.begin();
    driver
        .constrain_root(
            root,
            Constraints {
                width: 200 * 64,
                height: 600 * 64,
            },
        )
        .unwrap();
    driver
        .flush_sync(&TextSource::default(), &mut |_| Ok(()))
        .unwrap();
    while !driver.commit() {}
    assert_eq!(
        shaper_rc.borrow().shapes,
        shapes_after_first,
        "same env_revision resize must hit PreparedCore cache"
    );

    // Bumping env_revision invalidates cached PreparedCore and triggers re-shaping.
    driver.begin();
    driver.set_env_revision(1);
    driver
        .flush_sync(&TextSource::default(), &mut |_| Ok(()))
        .unwrap();
    while !driver.commit() {}
    assert!(
        shaper_rc.borrow().shapes > shapes_after_first,
        "bumping env_revision must invalidate PreparedCore cache and re-shape"
    );

    // Multi-run styled spans emit distinct sizes, colors, and decorations in EXGL v3 and roll back cleanly.
    let before_wire = driver.glyph_lines(text).unwrap();
    driver.begin();
    driver
        .set_text_runs(
            text,
            Some(Box::from([
                OwnedTextRun {
                    whitespace: 0,
                    text: String::from("Bold "),
                    size: 22.0,
                    weight: 700,
                    face: exact_core::style_ir::TextFace {
                        family: 3, // ui-serif
                        slant: 1,  // italic
                        numeric: 0,
                    },
                    leading: None,
                    letter_spacing: 0.0,
                    color_rgba: 0x007A_FFFF,
                    decorations: 1, // underline
                },
                OwnedTextRun {
                    whitespace: 0,
                    text: String::from("regular"),
                    size: 14.0,
                    weight: 400,
                    face: exact_core::style_ir::TextFace {
                        family: 5, // ui-monospace
                        slant: 0,
                        numeric: 0,
                    },
                    leading: None,
                    letter_spacing: 0.0,
                    color_rgba: 0xFF3B_30FF,
                    decorations: 2, // line-through
                },
            ])),
        )
        .unwrap();
    driver
        .flush_sync(&TextSource::default(), &mut |_| Ok(()))
        .unwrap();
    let (src, _, runs) = exgl_v2_line_widths(&driver.glyph_lines(text).unwrap());
    assert_eq!(src, "Bold regular");
    assert!(
        runs.iter()
            .any(|r| (r.1 - 22.0).abs() < 1e-3 && r.2 == 0x007A_FFFF && r.3 == 1)
            && runs
                .iter()
                .any(|r| (r.1 - 14.0).abs() < 1e-3 && r.2 == 0xFF3B_30FF && r.3 == 2),
        "EXGL v3 must preserve distinct multi-run sizes, colors, and decorations, got {runs:?}"
    );
    while driver.rollback().is_none() {}
    assert_eq!(
        driver.glyph_lines(text).as_deref(),
        Some(before_wire.as_str())
    );
}

#[test]
fn flex_item_intrinsic_size_keywords_shrink_wrap_to_content() {
    use exact_core::style_ir::{
        literal::{value, Literal},
        Display as CoreDisplay, FlexDirection as CoreFlexDir, StylePropId, StyleValue,
    };
    assert_eq!(
        value(StylePropId::WIDTH, Literal::Str("min-content")),
        Some(StyleValue::Keyword(0))
    );
    assert_eq!(
        value(StylePropId::WIDTH, Literal::Str("max-content")),
        Some(StyleValue::Keyword(1))
    );
    assert_eq!(
        value(StylePropId::WIDTH, Literal::Str("fit-content")),
        Some(StyleValue::Keyword(2))
    );

    let shaper_rc = Rc::new(RefCell::new(DeterministicShaper::default()));
    let mut driver = driver_all_with_inline(shaper_rc);
    let mut flex_col = ComputedStyle::default();
    flex_col.display = CoreDisplay::Flex;
    flex_col.flex_direction = CoreFlexDir::Column;
    let make_child = |kw: StyleValue| {
        let mut st = ComputedStyle::default();
        st.width = kw;
        st
    };
    let min_style = make_child(StyleValue::Keyword(0));
    let max_style = make_child(StyleValue::Keyword(1));
    let fit_style = make_child(StyleValue::Keyword(2));

    driver.begin();
    let root = SlotId::initial(1);
    let min_box = SlotId::initial(2);
    let max_box = SlotId::initial(3);
    let fit_box = SlotId::initial(4);
    assert!(driver
        .mount(
            root,
            None,
            LayoutKind::Container,
            &flex_col,
            "",
            Some(Constraints {
                width: 300 * 64,
                height: 600 * 64,
            }),
        )
        .unwrap());
    for (slot, st) in [
        (min_box, &min_style),
        (max_box, &max_style),
        (fit_box, &fit_style),
    ] {
        assert!(driver
            .mount(
                slot,
                Some(root),
                LayoutKind::Text,
                st,
                "Alpha beta gamma",
                None
            )
            .unwrap());
    }
    let mut frames = BTreeMap::new();
    driver
        .flush_sync(&TextSource::default(), &mut |d| {
            frames.insert(d.id, d.rect.width);
            Ok(())
        })
        .unwrap();
    while !driver.commit() {}
    let w_min = frames[&min_box];
    let w_max = frames[&max_box];
    let w_fit = frames[&fit_box];
    assert!(
        w_min > 0 && w_min < w_max && w_fit == w_max && w_max < 300 * 64,
        "expected 0 < min-content ({w_min}) < max-content ({w_max}) == fit-content ({w_fit}) < 300pt"
    );
}

#[test]
fn mixed_native_hyphens_follow_inheritance_and_style_changes() {
    use exact_core::style_ir::{StyleOperand, StylePropId, StyleSite, StyleValue};
    for native in [false, true] {
        let shaper = Rc::new(RefCell::new(DeterministicShaper::default()));
        let calls = Rc::new(RefCell::new(Vec::new()));
        let seen = calls.clone();
        let mut session = exact_core::layout_seam::SessionInputs {
            measure: Some(Rc::new(move |r| {
                seen.borrow_mut()
                    .push((r.text.to_owned(), r.typography.hyphens));
                [80., 20., 15.]
            })),
            ..1.into()
        }
        .session();
        let driver =
            attach_shaper_with_label_breaks(driver_all_tier2(), shaper, native.then_some(2))
                .unwrap();
        session.set_layout_driver(Some(with_typography(driver).unwrap()));
        let hyphens = |code| Some(StyleOperand::Value(StyleValue::Keyword(code)));
        let (root, row, title, heading) = session
            .turn(|turn| {
                let root = turn.layout_node(
                    "",
                    None,
                    LayoutKind::Container,
                    Constraints::new(120 * 64, 600 * 64),
                    StyleSite::default(),
                )?;
                let row = turn.layout_node(
                    "",
                    Some(root),
                    LayoutKind::Container,
                    Constraints::default(),
                    StyleSite::default(),
                )?;
                turn.set_style_value(row, StylePropId::HYPHENS, hyphens(2))?;
                let title = turn.layout_node(
                    "Internationalization",
                    Some(row),
                    LayoutKind::Text,
                    Constraints::default(),
                    StyleSite::default(),
                )?;
                let heading = turn.layout_node(
                    "No Results",
                    Some(root),
                    LayoutKind::Text,
                    Constraints::default(),
                    StyleSite::default(),
                )?;
                Ok((root, row, title, heading))
            })
            .unwrap();
        assert_eq!(
            session.computed_style(title).unwrap().typography().hyphens,
            3
        );
        assert_eq!(session.glyph_lines(title).is_none(), native);
        assert!(session.glyph_lines(heading).is_some());
        for code in [1, 2, 1, 2] {
            session
                .turn(|turn| {
                    turn.set_style_value(row, StylePropId::HYPHENS, hyphens(code))?;
                    Ok(())
                })
                .unwrap();
            assert_eq!(session.glyph_lines(title).is_none(), native && code == 2);
            assert!(session.glyph_lines(heading).is_some());
        }
        assert!(session.glyph_lines(root).is_none());
        let measured = calls.borrow();
        assert_eq!(!measured.is_empty(), native);
        assert!(measured
            .iter()
            .all(|(text, hyphens)| text == "Internationalization" && *hyphens == 3));
    }
}

#[test]
fn session_glyph_lines_preserves_paint_only_text_decoration() {
    use exact_core::layout_seam::Constraints;
    use exact_core::style_ir::{StyleIr, StyleOperand, StylePropId, StyleSite, StyleValue};
    use exact_core::CoreSession;

    let shaper: Rc<RefCell<dyn Shaper>> = Rc::new(RefCell::new(DeterministicShaper::default()));
    let mut session = CoreSession::new(1);
    session.set_layout_driver(Some(driver_all_with_inline(shaper)));
    let empty = StyleSite::new(StyleIr::compile(&[]).unwrap());
    let (under, strike) = session
        .turn(|turn| {
            let root = turn.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(240 * 64, 200 * 64),
                empty.clone(),
            )?;
            let u = turn.layout_node(
                "Underlined link",
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                empty.clone(),
            )?;
            let s = turn.layout_node(
                "Deprecated text",
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                empty.clone(),
            )?;
            // Paint-only TEXT_DECORATION leaves `layout_equal == true` so
            // `driver.set_style` is skipped; `CoreSession::glyph_lines` must
            // still forward the settled decoration bitmask to EXGL v3.
            turn.set_style_value(
                u,
                StylePropId::TEXT_DECORATION,
                Some(StyleOperand::Value(StyleValue::Keyword(1))),
            )?;
            turn.set_style_value(
                s,
                StylePropId::TEXT_DECORATION,
                Some(StyleOperand::Value(StyleValue::Keyword(2))),
            )?;
            Ok((u, s))
        })
        .unwrap();
    let (_, _, under_runs) = exgl_v2_line_widths(&session.glyph_lines(under).unwrap());
    let (_, _, strike_runs) = exgl_v2_line_widths(&session.glyph_lines(strike).unwrap());
    assert_eq!(under_runs[0].3, 1, "underline bit must reach EXGL v3");
    assert_eq!(strike_runs[0].3, 2, "line-through bit must reach EXGL v3");
}

#[test]
fn nested_text_children_form_multi_run_paragraph_and_roll_back() {
    use exact_core::layout_seam::Constraints;
    use exact_core::style_ir::{StyleIr, StyleOperand, StylePropId, StyleSite, StyleValue};
    use exact_core::{CoreFault, CoreSession};

    let shaper: Rc<RefCell<dyn Shaper>> = Rc::new(RefCell::new(DeterministicShaper::default()));
    let mut session = CoreSession::new(1);
    session.set_layout_driver(Some(driver_all_with_inline(shaper)));
    let empty = StyleSite::new(StyleIr::compile(&[]).unwrap());
    let (para, link) = session
        .turn(|turn| {
            let root = turn.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(260 * 64, 200 * 64),
                empty.clone(),
            )?;
            let p = turn.layout_node(
                "",
                Some(root),
                LayoutKind::AbsentText,
                Constraints::default(),
                empty.clone(),
            )?;
            let _lead = turn.layout_node(
                "Read ",
                Some(p),
                LayoutKind::Text,
                Constraints::default(),
                empty.clone(),
            )?;
            let lnk = turn.layout_node(
                "docs",
                Some(p),
                LayoutKind::Text,
                Constraints::default(),
                empty.clone(),
            )?;
            turn.set_style_value(
                lnk,
                StylePropId::COLOR,
                Some(StyleOperand::Value(StyleValue::Color(0x007a_ffff))),
            )?;
            turn.set_style_value(
                lnk,
                StylePropId::TEXT_DECORATION,
                Some(StyleOperand::Value(StyleValue::Keyword(1))),
            )?;
            Ok((p, lnk))
        })
        .unwrap();
    let before_wire = session.glyph_lines(para).unwrap();
    let (src, _, runs) = exgl_v2_line_widths(&before_wire);
    assert_eq!(src, "Read docs");
    assert!(
        runs.iter()
            .any(|&(_, _, color, deco, _)| color == 0x007a_ffff && deco == 1),
        "expected colored underlined child run in paragraph EXGL v3, got {runs:?}"
    );
    // Refused edit to a child run must roll back the paragraph's EXGL v3 wire cleanly.
    let _ = session.turn(|turn| -> Result<(), CoreFault> {
        turn.set_style_value(
            link,
            StylePropId::TEXT_DECORATION,
            Some(StyleOperand::Value(StyleValue::Keyword(2))),
        )?;
        Err(CoreFault::DivByZero)
    });
    assert_eq!(session.glyph_lines(para).unwrap(), before_wire);
}

#[test]
fn late_shaper_attaches_to_block_only_and_grid_tier2_drivers_and_refuses_tier1() {
    let shaper: Rc<RefCell<dyn Shaper>> = Rc::new(RefCell::new(DeterministicShaper::default()));
    // Tier-1 driver must reject attach_shaper.
    assert!(attach_shaper(driver_block_without_inline(), shaper.clone()).is_err());

    // Block-only Tier-2 driver shapes text cleanly after attach_shaper and guards reservations.
    let mut driver = attach_shaper(driver_block_tier2(), shaper.clone()).unwrap();
    let root = SlotId::initial(1);
    let text = SlotId::initial(2);
    let mut style = ComputedStyle::default();
    style.font_size = 16 * 64;
    driver.begin();
    assert!(driver
        .mount(
            root,
            None,
            LayoutKind::Container,
            &style,
            "",
            Some(Constraints::new(240 * 64, 400 * 64))
        )
        .unwrap());
    assert!(driver
        .mount(
            text,
            Some(root),
            LayoutKind::Text,
            &style,
            "Balanced Tier-2 text with live time reservation",
            None
        )
        .unwrap());
    // Setting a `<time>` reservation on a Tier-2 text node must NOT attach a Tier-1 leaf
    // over the inline paragraph.
    driver
        .set_text_reservation(text, Some("999 days ago\n59 minutes ago"))
        .unwrap();
    driver
        .flush_sync(&TextSource::default(), &mut |_| Ok(()))
        .unwrap();
    while !driver.commit() {}
    let wire = driver
        .glyph_lines(text)
        .expect("reservation must not clobber Tier-2 inline glyph lines");
    let (src, widths, _) = exgl_v2_line_widths(&wire);
    assert_eq!(src, "Balanced Tier-2 text with live time reservation");
    assert!(!widths.is_empty());
}

#[test]
fn tier2_line_clamp_clamps_glyph_lines_with_ellipsis_and_rolls_back() {
    use exact_core::{
        style_ir::{StyleIr, StyleOperand, StylePropId, StyleRule, StyleSite, StyleValue},
        CoreFault, CoreSession,
    };

    let shaper: Rc<RefCell<dyn Shaper>> = Rc::new(RefCell::new(DeterministicShaper::default()));
    let mut session = CoreSession::new(1);
    session.set_layout_driver(Some(driver_all_with_inline(shaper)));
    let long_text =
        "One two three four five six seven eight nine ten eleven twelve thirteen fourteen";

    let font_rule = StyleRule {
        selector: Default::default(),
        specificity: 0,
        order: 0,
        property: StylePropId::FONT_SIZE,
        operand: StyleOperand::Value(StyleValue::Length(16 * 64)),
    };
    let plain_site = StyleSite::new(StyleIr::compile(&[font_rule.clone()]).unwrap());
    let clamped_site = StyleSite::new(
        StyleIr::compile(&[
            font_rule,
            StyleRule {
                selector: Default::default(),
                specificity: 0,
                order: 1,
                property: StylePropId::LINE_CLAMP,
                operand: StyleOperand::Value(StyleValue::Integer(2)),
            },
        ])
        .unwrap(),
    );

    let space = Constraints::new(140 * 64, 600 * 64);
    let (unclamped_slot, clamped_slot) = session
        .turn(|turn| {
            let root =
                turn.layout_node("", None, LayoutKind::Container, space, plain_site.clone())?;
            let full = turn.layout_node(
                long_text,
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                plain_site.clone(),
            )?;
            let clamped = turn.layout_node(
                long_text,
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                clamped_site.clone(),
            )?;
            Ok((full, clamped))
        })
        .unwrap();

    let full_doc = exact_scene::exgl::decode_base64(&session.glyph_lines(unclamped_slot).unwrap())
        .expect("valid EXGL v3 for unclamped");
    assert!(
        full_doc.lines.len() > 2,
        "unclamped text must wrap past 2 lines, got {}",
        full_doc.lines.len()
    );

    let clamped_wire = session.glyph_lines(clamped_slot).unwrap();
    let clamped_doc = exact_scene::exgl::decode_base64(&clamped_wire).unwrap();
    assert_eq!(
        clamped_doc.lines.len(),
        2,
        "line-clamp=2 must emit at most 2 EXGL v3 lines"
    );
    let last_line = clamped_doc.lines.last().unwrap();
    let last_glyph = last_line
        .runs
        .last()
        .and_then(|r| r.glyphs.last())
        .expect("clamped line carries glyphs");
    assert_eq!(
        last_glyph.gid, '…' as u16,
        "truncated line-clamp=2 line must end with a shaped ellipsis glyph"
    );
    let height_of = |sess: &CoreSession, slot: SlotId| -> i32 {
        let reader = sess.reader();
        (0..)
            .map_while(|at| reader.node_at(at))
            .find(|n| n.id == slot)
            .and_then(|n| n.layout)
            .unwrap()
            .rect
            .height
    };
    let full_h = height_of(&session, unclamped_slot);
    let clamped_h = height_of(&session, clamped_slot);
    assert!(
        clamped_h > 0 && clamped_h < full_h,
        "clamped box height ({clamped_h}) must be strictly smaller than unclamped ({full_h})"
    );

    // Mutate line-clamp to 3 inside a turn that rolls back, and verify both height and
    // EXGL v3 glyph_lines restore identically.
    let _ = session.turn(|turn| -> Result<(), CoreFault> {
        turn.set_style_value(
            clamped_slot,
            StylePropId::LINE_CLAMP,
            Some(StyleOperand::Value(StyleValue::Integer(3))),
        )?;
        Err(CoreFault::DivByZero)
    });
    assert_eq!(session.glyph_lines(clamped_slot).unwrap(), clamped_wire);
    assert_eq!(height_of(&session, clamped_slot), clamped_h);

    // Commit a change to line-clamp=3 and verify it expands to 3 lines.
    session
        .turn(|turn| {
            turn.set_style_value(
                clamped_slot,
                StylePropId::LINE_CLAMP,
                Some(StyleOperand::Value(StyleValue::Integer(3))),
            )?;
            Ok(())
        })
        .unwrap();
    let expanded_doc =
        exact_scene::exgl::decode_base64(&session.glyph_lines(clamped_slot).unwrap()).unwrap();
    assert_eq!(expanded_doc.lines.len(), 3);
    assert_eq!(
        expanded_doc
            .lines
            .last()
            .and_then(|l| l.runs.last())
            .and_then(|r| r.glyphs.last())
            .unwrap()
            .gid,
        '…' as u16
    );
}

#[test]
fn tier2_single_line_nowrap_hidden_ellipsis_truncates_only_when_overflowing() {
    use exact_core::{
        style_ir::{StyleIr, StyleOperand, StylePropId, StyleRule, StyleSite, StyleValue},
        CoreSession,
    };

    let shaper: Rc<RefCell<dyn Shaper>> = Rc::new(RefCell::new(DeterministicShaper::default()));
    let mut session = CoreSession::new(1);
    session.set_layout_driver(Some(driver_all_with_inline(shaper)));

    let base_rules = [
        StyleRule {
            selector: Default::default(),
            specificity: 0,
            order: 0,
            property: StylePropId::FONT_SIZE,
            operand: StyleOperand::Value(StyleValue::Length(17 * 64)),
        },
        StyleRule {
            selector: Default::default(),
            specificity: 0,
            order: 1,
            property: StylePropId::WHITE_SPACE,
            operand: StyleOperand::Value(StyleValue::Keyword(2)), // nowrap
        },
        StyleRule {
            selector: Default::default(),
            specificity: 0,
            order: 2,
            property: StylePropId::OVERFLOW_X,
            operand: StyleOperand::Value(StyleValue::Keyword(1)), // hidden
        },
        StyleRule {
            selector: Default::default(),
            specificity: 0,
            order: 3,
            property: StylePropId::TEXT_OVERFLOW,
            operand: StyleOperand::Value(StyleValue::Keyword(1)), // ellipsis
        },
    ];
    let ellipsis_site = StyleSite::new(StyleIr::compile(&base_rules).unwrap());
    let plain_site = StyleSite::new(StyleIr::compile(&base_rules[..1]).unwrap());

    let space = Constraints::new(140 * 64, 200 * 64);
    let (long_slot, short_slot) = session
        .turn(|turn| {
            let root =
                turn.layout_node("", None, LayoutKind::Container, space, plain_site.clone())?;
            let long_title = turn.layout_node(
                "Outerwear & Cold Weather Essentials Collection",
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                ellipsis_site.clone(),
            )?;
            let short_title = turn.layout_node(
                "Coats",
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                ellipsis_site.clone(),
            )?;
            Ok((long_title, short_title))
        })
        .unwrap();

    let long_doc = exact_scene::exgl::decode_base64(&session.glyph_lines(long_slot).unwrap())
        .expect("valid EXGL v3 for long nowrap title");
    assert_eq!(long_doc.lines.len(), 1, "nowrap stays on one line");
    assert!(
        long_doc.lines[0].used <= 140.0 + 1e-2,
        "trimmed line used ({}) must fit within 140pt box",
        long_doc.lines[0].used
    );
    let last_long = long_doc.lines[0]
        .runs
        .last()
        .and_then(|r| r.glyphs.last())
        .expect("overflowing nowrap title emits glyphs");
    assert_eq!(
        last_long.gid, '…' as u16,
        "overflowing nowrap+hidden+ellipsis title must append ellipsis"
    );

    let short_doc = exact_scene::exgl::decode_base64(&session.glyph_lines(short_slot).unwrap())
        .expect("valid EXGL v3 for short nowrap title");
    assert_eq!(short_doc.lines.len(), 1);
    let last_short = short_doc.lines[0]
        .runs
        .last()
        .and_then(|r| r.glyphs.last())
        .expect("short title emits glyphs");
    assert_ne!(
        last_short.gid, '…' as u16,
        "non-overflowing nowrap+hidden+ellipsis title must not append ellipsis"
    );
}

#[test]
fn tier2_multi_run_survives_display_none_clears_on_set_text_and_set_kind_and_syncs_style() {
    use exact_core::style_ir::{StyleIr, StyleOperand, StylePropId, StyleRule, StyleValue};
    let shaper_rc = Rc::new(RefCell::new(DeterministicShaper::default()));
    let mut driver = driver_all_with_inline(shaper_rc);
    let root = SlotId::initial(1);
    let text = SlotId::initial(2);
    let mut base = ComputedStyle::default();
    base.font_size = 16 * 64;
    let space = Constraints::new(120 * 64, 400 * 64);
    let make_runs = || {
        [("Hello ", 400), ("beautiful world", 700)].map(|(text, weight)| OwnedTextRun {
            text: text.into(),
            size: 16.,
            weight,
            ..Default::default()
        })
    };
    let source = TextSource::default();
    let flush = |d: &mut Box<dyn LayoutDriver>| -> Vec<LayoutDelta> {
        let mut out = Vec::new();
        d.flush_sync(&source, &mut |delta| {
            out.push(delta);
            Ok(())
        })
        .unwrap();
        out
    };

    let commit = |d: &mut Box<dyn LayoutDriver>| {
        while !d.commit() {}
    };

    driver.begin();
    assert!(driver
        .mount(root, None, LayoutKind::Container, &base, "", Some(space))
        .unwrap());
    assert!(driver
        .mount(text, Some(root), LayoutKind::Text, &base, "", None)
        .unwrap());
    driver
        .set_text_runs(text, Some(Box::new(make_runs())))
        .unwrap();
    let deltas = flush(&mut driver);
    commit(&mut driver);
    let shown_h = deltas
        .iter()
        .find(|d| d.id == text)
        .expect("initial multi-run delta")
        .rect
        .height;
    assert!(shown_h > 0, "multi-run text must have non-zero height");

    let keys = |driver: &dyn LayoutDriver| {
        let any = driver as &dyn core::any::Any;
        let layout = any.downcast_ref::<CoreLayoutDriver>().unwrap();
        let (job, key) = layout.solver_box(text).unwrap();
        job.tree().children(key).to_vec()
    };
    let original = keys(&*driver);
    assert_eq!(original.len(), 2);
    let wire = driver.glyph_lines(text).unwrap();
    driver.begin();
    let mut edited = make_runs();
    edited[0].text = "World ".into();
    driver.set_text_runs(text, Some(Box::new(edited))).unwrap();
    flush(&mut driver);
    assert_eq!(keys(&*driver), original);
    assert_ne!(driver.glyph_lines(text).unwrap(), wire);
    let [first, last] = make_runs();
    driver.set_text_runs(text, Some(Box::new([first]))).unwrap();
    assert_eq!(keys(&*driver), original[..1]);
    driver
        .set_text_runs(text, Some(Box::new([last.clone(), last])))
        .unwrap();
    flush(&mut driver);
    while driver.rollback().is_none() {}
    assert_eq!(keys(&*driver), original);
    assert_eq!(driver.glyph_lines(text).unwrap(), wire);

    // 1. Toggle display: none -> display: block and confirm multi-run text returns intact.
    let mut hidden = base.clone();
    hidden.display = exact_core::style_ir::Display::None;
    driver.begin();
    driver.set_style(text, &hidden).unwrap();
    let _ = flush(&mut driver);
    commit(&mut driver);
    assert!(driver.glyph_lines(text).is_none());

    driver.begin();
    driver.set_style(text, &base).unwrap();
    let restored = flush(&mut driver);
    commit(&mut driver);
    let restored_h = restored
        .iter()
        .find(|d| d.id == text)
        .expect("restored delta after display: none")
        .rect
        .height;
    assert_eq!(
        restored_h, shown_h,
        "multi-run paragraph must retain its height after display: none -> block"
    );
    assert!(
        driver.glyph_lines(text).is_some(),
        "glyph_lines must return after display: none -> block"
    );

    // 2. Paragraph style update (`white-space: nowrap`) propagates to synthetic run children.
    let wrapped_lines = exgl_v2_line_widths(&driver.glyph_lines(text).unwrap())
        .1
        .len();
    assert!(
        wrapped_lines >= 2,
        "expected wrapped multi-run lines at 120pt"
    );
    let mut style_session = exact_core::CoreSession::new(2);
    style_session.set_layout_driver(Some(driver_all_without_inline()));
    let nowrap_site = exact_core::style_ir::StyleSite::new(
        StyleIr::compile(&[
            StyleRule {
                selector: Default::default(),
                specificity: 0,
                order: 0,
                property: StylePropId::FONT_SIZE,
                operand: StyleOperand::Value(StyleValue::Length(16 * 64)),
            },
            StyleRule {
                selector: Default::default(),
                specificity: 0,
                order: 1,
                property: StylePropId::WHITE_SPACE,
                operand: StyleOperand::Value(StyleValue::Keyword(2)),
            },
        ])
        .unwrap(),
    );
    let nowrap_slot = style_session
        .turn(|t| {
            let r = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                space,
                exact_core::style_ir::StyleSite::default(),
            )?;
            t.layout_node(
                "",
                Some(r),
                LayoutKind::Text,
                Constraints::default(),
                nowrap_site,
            )
        })
        .unwrap();
    let nowrap = style_session.computed_style(nowrap_slot).unwrap().clone();
    driver.begin();
    driver.set_style(text, &nowrap).unwrap();
    let _ = flush(&mut driver);
    commit(&mut driver);
    let nowrap_lines = exgl_v2_line_widths(&driver.glyph_lines(text).unwrap())
        .1
        .len();
    assert_eq!(
        nowrap_lines, 1,
        "paragraph white-space: nowrap must propagate to synthetic inline run children"
    );

    // 3. `set_text` removes old synthetic run children instead of leaving them orphaned.
    driver.begin();
    assert!(driver.set_text(text, "Hi").unwrap());
    let plain = flush(&mut driver);
    commit(&mut driver);
    let plain_doc = exact_scene::exgl::decode_base64(&driver.glyph_lines(text).unwrap()).unwrap();
    assert_eq!(plain_doc.lines.len(), 1);
    let plain_glyphs: usize = plain_doc.lines[0].runs.iter().map(|r| r.glyphs.len()).sum();
    assert_eq!(
        plain_glyphs, 2,
        "set_text must tear down old run_children so only 'Hi' shapes ({plain:?})"
    );

    // 4. `set_kind(Container)` tears down synthetic run children cleanly.
    driver.begin();
    driver
        .set_text_runs(text, Some(Box::new(make_runs())))
        .unwrap();
    let _ = flush(&mut driver);
    commit(&mut driver);
    driver.begin();
    driver.set_kind(text, LayoutKind::Container).unwrap();
    let container_deltas = flush(&mut driver);
    commit(&mut driver);
    assert!(driver.glyph_lines(text).is_none());
    let container_h = container_deltas
        .iter()
        .find(|d| d.id == text)
        .expect("container delta")
        .rect
        .height;
    assert_eq!(
        container_h, 0,
        "changing multi-run text to empty Container must drop synthetic run_children"
    );
}

#[test]
fn core_layout_covered_hygiene_nan_border_modal_rollback_and_percent_lengths() {
    use exact_core::style_ir::{StyleIr, StyleOperand, StylePropId, StyleRule, StyleValue};
    let mut driver = driver_all_without_inline();
    let root = SlotId {
        slot: 1,
        generation: 1,
    };
    let modal = SlotId { slot: 2, ..root };
    let covered_node = SlotId { slot: 3, ..root };
    let space = Constraints::new(300 * 64, 400 * 64);
    let source = TextSource::default();
    let flush = |d: &mut Box<dyn LayoutDriver>| -> Vec<LayoutDelta> {
        let mut out = Vec::new();
        d.flush_sync(&source, &mut |delta| {
            out.push(delta);
            Ok(())
        })
        .unwrap();
        out
    };
    let commit = |d: &mut Box<dyn LayoutDriver>| {
        while !d.commit() {}
    };
    let rollback = |d: &mut Box<dyn LayoutDriver>| {
        while d.rollback().is_none() {}
    };

    // NaN painted border width must fail closed with OutOfBounds, not silently pass as 0.
    let mut nan_style = ComputedStyle::default();
    nan_style.border_style[0] = 2;
    nan_style.border_width[0] = f32::NAN.to_bits();
    driver.begin();
    let err = driver.mount(
        root,
        None,
        LayoutKind::Container,
        &nan_style,
        "",
        Some(space),
    );
    assert_eq!(err, Err(CoreFault::OutOfBounds));
    rollback(&mut driver);

    // Covered node stays hidden across `set_kind` and viewport resize, and cleans up on unmount.
    let mut fixed = ComputedStyle::default();
    fixed.width = StyleValue::Length(100 * 64);
    fixed.height = StyleValue::Length(50 * 64);
    driver.begin();
    assert!(driver
        .mount(
            root,
            None,
            LayoutKind::Container,
            &ComputedStyle::default(),
            "",
            Some(space)
        )
        .unwrap());
    assert!(driver
        .mount(modal, Some(root), LayoutKind::Dialog, &fixed, "", None)
        .unwrap());
    assert!(driver
        .mount(
            covered_node,
            Some(root),
            LayoutKind::Dialog,
            &fixed,
            "",
            None
        )
        .unwrap());
    driver.set_covered(covered_node, true).unwrap();
    let _ = flush(&mut driver);
    commit(&mut driver);

    // set_kind and viewport resize must NOT unhide a covered node.
    driver.begin();
    driver.set_kind(covered_node, LayoutKind::Popover).unwrap();
    driver
        .constrain_root(root, Constraints::new(360 * 64, 500 * 64))
        .unwrap();
    let deltas = flush(&mut driver);
    commit(&mut driver);
    assert!(
        deltas
            .iter()
            .find(|d| d.id == covered_node)
            .is_none_or(|d| !d.participates),
        "covered node must remain hidden across set_kind and resize: {deltas:?}"
    );

    // Leaving top-layer (`reparent_modal`) followed by rollback restores modal to `self.roots`
    // so subsequent viewport resizes continue updating modal layout.
    driver.begin();
    driver.set_kind(modal, LayoutKind::Container).unwrap();
    rollback(&mut driver);

    driver.begin();
    let mut dialog_pct = ComputedStyle::default();
    dialog_pct.width = StyleValue::Length(100 * 64);
    dialog_pct.height = StyleValue::Auto;
    dialog_pct.limits[1][1] = StyleValue::Percent(3333);
    driver.set_style(modal, &dialog_pct).unwrap();
    driver
        .constrain_root(root, Constraints::new(400 * 64, 600 * 64))
        .unwrap();
    let after_rollback = flush(&mut driver);
    commit(&mut driver);
    assert!(
        after_rollback
            .iter()
            .any(|d| d.id == modal && d.participates),
        "modal rolled back from leaving top-layer must still participate in root layout"
    );

    // Unmounting covered node clears its entry from `self.covered` so re-mounting same SlotId is visible.
    driver.begin();
    while !driver.unmount(covered_node).unwrap() {}
    let _ = flush(&mut driver);
    commit(&mut driver);
    driver.begin();
    assert!(driver
        .mount(
            covered_node,
            Some(root),
            LayoutKind::Container,
            &fixed,
            "",
            None
        )
        .unwrap());
    let remounted = flush(&mut driver);
    commit(&mut driver);
    assert!(
        remounted
            .iter()
            .any(|d| d.id == covered_node && d.participates && d.rect.height == 50 * 64),
        "unmounted covered SlotId must be removed from covered set: {remounted:?}"
    );

    // `LengthValue::Percent` (unit fraction 0..1 from `MathOp::Percent`) on dialog & popover.
    let mut dlg_box = BoxStyle::default();
    dlg_box.box_sizing = BoxSizing::ContentBox;
    dlg_box.size[1] = LengthValue::Auto;
    dlg_box.padding[0] = LengthValue::Percent(0.25);
    dlg_box.padding[2] = LengthValue::Percent(0.25);
    dlg_box.max_size[1] = LengthValue::Percent(0.5);
    CoreLayoutDriver::fit_top_layer(&mut dlg_box, LayoutKind::Dialog, space);
    // padding_v = 0.25*300*2 = 150, limit = 400 - 150 = 250, min(0.5*400=200, 250) = 200.
    assert_eq!(dlg_box.max_size[1], LengthValue::Px(200.0));

    let mut pop_box = BoxStyle::default();
    pop_box.size = [LengthValue::Auto, LengthValue::Auto];
    pop_box.max_size = [LengthValue::Percent(0.4), LengthValue::Percent(0.5)];
    CoreLayoutDriver::fit_top_layer(&mut pop_box, LayoutKind::Popover, space);
    assert_eq!(pop_box.max_size[0], LengthValue::Px(120.0));
    assert_eq!(pop_box.max_size[1], LengthValue::Px(200.0));

    // Table padding and caption margin `LengthValue::Percent` (fraction from `MathOp::Percent`):
    // resolve `StyleValue::Math(1)` directly to `LengthValue::Percent(0.33333)`.
    fn fixed_percent(
        _id: u32,
        _env: math::MathEnv<'_>,
        _signed: bool,
        _intern: &mut dyn FnMut(math::CalcValue) -> math::CalcId,
    ) -> Option<LengthValue> {
        Some(LengthValue::Percent(0.33333))
    }
    let mut session = exact_core::CoreSession::new(1);
    session.set_layout_driver(Some(
        with_math(driver_all_without_inline(), fixed_percent).unwrap(),
    ));
    let tbl_site = exact_core::style_ir::StyleSite::new(
        StyleIr::compile(&[
            StyleRule {
                selector: Default::default(),
                specificity: 0,
                order: 0,
                property: StylePropId::WIDTH,
                operand: StyleOperand::Value(StyleValue::Length(300 * 64)),
            },
            StyleRule {
                selector: Default::default(),
                specificity: 0,
                order: 1,
                property: StylePropId::PAD_LEFT,
                operand: StyleOperand::Value(StyleValue::Math(1)),
            },
            StyleRule {
                selector: Default::default(),
                specificity: 0,
                order: 2,
                property: StylePropId::PAD_RIGHT,
                operand: StyleOperand::Value(StyleValue::Math(1)),
            },
            StyleRule {
                selector: Default::default(),
                specificity: 0,
                order: 3,
                property: StylePropId::BOX_SIZING,
                operand: StyleOperand::Value(StyleValue::Keyword(1)),
            },
        ])
        .unwrap(),
    );
    let cap_site = exact_core::style_ir::StyleSite::new(
        StyleIr::compile(&[
            StyleRule {
                selector: Default::default(),
                specificity: 0,
                order: 0,
                property: StylePropId::MARGIN_LEFT,
                operand: StyleOperand::Value(StyleValue::Math(1)),
            },
            StyleRule {
                selector: Default::default(),
                specificity: 0,
                order: 1,
                property: StylePropId::HEIGHT,
                operand: StyleOperand::Value(StyleValue::Length(20 * 64)),
            },
        ])
        .unwrap(),
    );
    let cell_site = exact_core::style_ir::StyleSite::new(
        StyleIr::compile(&[StyleRule {
            selector: Default::default(),
            specificity: 0,
            order: 0,
            property: StylePropId::HEIGHT,
            operand: StyleOperand::Value(StyleValue::Length(20 * 64)),
        }])
        .unwrap(),
    );
    let (cap_slot, row_slot, cell_slot) = session
        .turn(|t| {
            let tbl = t.layout_node("", None, LayoutKind::Table, space, tbl_site)?;
            let cap = t.layout_node(
                "",
                Some(tbl),
                LayoutKind::TableCaption,
                Constraints::default(),
                cap_site,
            )?;
            let row = t.layout_node(
                "",
                Some(tbl),
                LayoutKind::TableRow,
                Constraints::default(),
                exact_core::style_ir::StyleSite::default(),
            )?;
            let cell = t.layout_node(
                "",
                Some(row),
                LayoutKind::TableCell,
                Constraints::default(),
                cell_site,
            )?;
            Ok((cap, row, cell))
        })
        .unwrap();
    let reader = session.reader();
    let cap_x = reader.get(cap_slot).unwrap().layout.unwrap().rect.x as f32 / 64.0;
    let row_x = reader.get(row_slot).unwrap().layout.unwrap().rect.x as f32 / 64.0;
    let cell_x = reader.get(cell_slot).unwrap().layout.unwrap().rect.x as f32 / 64.0;
    let cell_abs_x = row_x + cell_x;
    // Table width=300 border-box, padding left/right = 33.333% of 300 = 100pt each,
    // plus border-spacing=2pt; row/cell offset must reflect ~102pt (not ~2pt from 100x scale bug),
    // and caption margin-left 33.333% must be >> 10pt (not ~0.33pt from 100x scale bug).
    assert!(
        cap_x > 80.0,
        "caption margin-left 33.333% must not be 100x-scaled (~0.3pt), got {cap_x}"
    );
    assert!(
        (cell_abs_x - 102.0).abs() <= 4.0,
        "table padding-left 33.333% + 2pt border-spacing of 300pt must be ~102pt, got row_x={row_x}, cell_x={cell_x}"
    );
}
