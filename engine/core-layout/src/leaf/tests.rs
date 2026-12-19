use super::*;
use exact_core::{
    layout_seam::{Constraints, SessionInputs, TextRequest},
    style_ir::{StyleOperand, StylePropId, StyleValue},
};

#[test]
fn plain_text_leaf_attaches_only_measurement_typography() {
    assert_eq!(std::mem::size_of::<FontSize>(), 24);
    assert!(std::mem::size_of::<CoreLeaf>() < std::mem::size_of::<TypographicLeaf>());
    let measure = |declaration| {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let captured = seen.clone();
        let measure = Rc::new(move |r: &TextRequest<'_>| {
            captured.borrow_mut().push(r.typography);
            [10., 20., 15.]
        });
        let mut session = SessionInputs {
            measure: Some(measure),
            ..SessionInputs::from(1)
        }
        .session();
        session.set_layout_driver(Some(
            with_typography(crate::driver_block_without_inline()).unwrap(),
        ));
        session
            .turn(|turn| {
                let id = turn.layout_node(
                    "text",
                    None,
                    LayoutKind::Text,
                    Constraints::new(100 * 64, 100 * 64),
                    Default::default(),
                )?;
                if let Some((property, value)) = declaration {
                    turn.set_style_value(id, property, Some(StyleOperand::Value(value)))?;
                }
                Ok(())
            })
            .unwrap();
        let requests = seen.borrow();
        assert!(!requests.is_empty());
        assert!(requests.iter().all(|r| *r == requests[0]));
        requests[0]
    };
    let plain = measure(None);
    assert_eq!(plain, TypographyRows::default());
    let decorated = measure(Some((StylePropId::TEXT_DECORATION, StyleValue::Keyword(1))));
    assert_eq!(plain, decorated);
    let spaced = measure(Some((
        StylePropId::LETTER_SPACING,
        StyleValue::Factor(2.0f32.to_bits()),
    )));
    assert_eq!(
        spaced,
        TypographyRows {
            spacing: 2.0f32.to_bits(),
            ..plain
        }
    );
}

#[test]
fn multi_run_tier1_leaf_measures_distinct_runs_and_rolls_back() {
    use exact_core::style_ir::TextFace;
    let seen: Rc<RefCell<Vec<Vec<(String, f32, u16, f32)>>>> = Rc::new(RefCell::new(vec![]));
    let cap = seen.clone();
    let measure = Rc::new(move |r: &TextRequest<'_>| {
        if r.runs.is_empty() {
            cap.borrow_mut().push(vec![(
                r.text.to_string(),
                r.size,
                r.weight,
                f32::from_bits(r.typography.spacing),
            )]);
            [r.text.len() as f32 * r.size * 0.5, r.size * 1.2, r.size]
        } else {
            let mut rows = Vec::with_capacity(r.runs.len());
            let mut w = 0.0f32;
            let mut max_s = 0.0f32;
            for run in r.runs {
                rows.push((
                    run.text.to_string(),
                    run.size,
                    run.weight,
                    run.letter_spacing,
                ));
                w += run.text.len() as f32 * (run.size * 0.5 + run.letter_spacing);
                max_s = max_s.max(run.size);
            }
            cap.borrow_mut().push(rows);
            [w, max_s * 1.2, max_s]
        }
    });
    let mut session = SessionInputs {
        measure: Some(measure),
        ..SessionInputs::from(1)
    }
    .session();
    session.set_layout_driver(Some(
        with_typography(crate::driver_block_without_inline()).unwrap(),
    ));
    let mut text_id = SlotId::initial(0);
    session
        .turn(|turn| {
            text_id = turn.layout_node(
                "Hello bold link",
                None,
                LayoutKind::Text,
                Constraints::new(400 * 64, 400 * 64),
                Default::default(),
            )?;
            Ok(())
        })
        .unwrap();
    let plain_out = session.layout_output(text_id).unwrap();
    seen.borrow_mut().clear();

    let runs = vec![
        OwnedTextRun {
            text: "Hello ".into(),
            size: 16.,
            weight: 400,
            face: TextFace::default(),
            leading: None,
            letter_spacing: 0.,
            ..Default::default()
        },
        OwnedTextRun {
            text: "bold ".into(),
            size: 24.,
            weight: 700,
            face: TextFace::default(),
            leading: None,
            letter_spacing: 1.5,
            ..Default::default()
        },
        OwnedTextRun {
            text: "link".into(),
            size: 16.,
            weight: 500,
            face: TextFace::default(),
            leading: None,
            letter_spacing: 0.,
            ..Default::default()
        },
    ];
    session
        .turn(|turn| turn.set_text_runs(text_id, Some(runs.clone().into_boxed_slice())))
        .unwrap();
    let multi_out = session.layout_output(text_id).unwrap();
    assert!(multi_out.rect.height > plain_out.rect.height);
    let calls = seen.borrow().clone();
    assert!(!calls.is_empty());
    assert_eq!(calls.last().unwrap().len(), 3);
    assert_eq!(calls.last().unwrap()[1].1, 24.);
    assert_eq!(calls.last().unwrap()[1].2, 700);
    assert_eq!(calls.last().unwrap()[1].3, 1.5);

    // Seeded refusal: invalid run size fails loudly and rolls back cleanly to prior runs.
    let bad_runs = vec![OwnedTextRun {
        text: "bad".into(),
        size: 0.,
        weight: 400,
        face: TextFace::default(),
        leading: None,
        letter_spacing: 0.,
        ..Default::default()
    }];
    let err = session.turn(|turn| {
        turn.set_text_runs(text_id, None)?;
        turn.set_text_runs(text_id, Some(bad_runs.into_boxed_slice()))
    });
    assert_eq!(
        err,
        Err(exact_core::CoreVerdict::Refused(
            exact_core::RefusalCause::Fault(CoreFault::MalformedStyle)
        ))
    );
    assert_eq!(session.layout_output(text_id).unwrap(), multi_out);

    // Clearing runs returns to exact single-run geometry.
    session
        .turn(|turn| turn.set_text_runs(text_id, None))
        .unwrap();
    assert_eq!(session.layout_output(text_id).unwrap(), plain_out);
}

#[test]
fn fixed_text_skips_measurement_and_invalidates_on_change() {
    let seen = Rc::new(RefCell::new(Vec::<String>::new()));
    let captured = seen.clone();
    let measure = Rc::new(move |r: &TextRequest<'_>| {
        captured.borrow_mut().push(r.text.to_string());
        let lines = r.text.split('\n').count().max(1) as f32;
        let max_chars = r.text.split('\n').map(str::len).max().unwrap_or(0) as f32;
        [max_chars * 10., 16. * lines, 14.]
    });
    let mut session = SessionInputs {
        measure: Some(measure),
        ..SessionInputs::from(1)
    }
    .session();
    session.set_layout_driver(Some(crate::driver_flex_without_inline()));

    let mut parent_id = SlotId::initial(0);
    let mut text_id = SlotId::initial(0);
    session
        .turn(|turn| {
            parent_id = turn.layout_node(
                "parent",
                None,
                LayoutKind::Container,
                Constraints::new(200 * 64, 100 * 64),
                Default::default(),
            )?;
            turn.set_style_value(
                parent_id,
                StylePropId::DISPLAY,
                Some(StyleOperand::Value(StyleValue::Display(
                    exact_core::style_ir::Display::Flex,
                ))),
            )?;
            turn.set_style_value(
                parent_id,
                StylePropId::WIDTH,
                Some(StyleOperand::Value(StyleValue::Points(200.0f32.to_bits()))),
            )?;
            turn.set_style_value(
                parent_id,
                StylePropId::HEIGHT,
                Some(StyleOperand::Value(StyleValue::Points(100.0f32.to_bits()))),
            )?;
            text_id = turn.layout_node(
                "text",
                Some(parent_id),
                LayoutKind::Text,
                Constraints::default(),
                Default::default(),
            )?;
            turn.set_style_value(
                text_id,
                StylePropId::WIDTH,
                Some(StyleOperand::Value(StyleValue::Points(80.0f32.to_bits()))),
            )?;
            turn.set_style_value(
                text_id,
                StylePropId::HEIGHT,
                Some(StyleOperand::Value(StyleValue::Points(20.0f32.to_bits()))),
            )?;
            turn.set_style_value(
                text_id,
                StylePropId::SHRINK,
                Some(StyleOperand::Value(StyleValue::Factor(0.0f32.to_bits()))),
            )?;
            turn.set_text(text_id, "100")?;
            Ok(())
        })
        .unwrap();
    let initial_out = session.layout_output(text_id).unwrap();
    assert_eq!(initial_out.rect.width, 80 * 64);
    assert_eq!(initial_out.rect.height, 20 * 64);
    let calls_after_mount = seen.borrow().len();

    // Single-line non-empty text update on fixed-size text skips measurement.
    session.turn(|turn| turn.set_text(text_id, "200")).unwrap();
    assert_eq!(
        seen.borrow().len(),
        calls_after_mount,
        "fixed-size single-line text update must not re-measure"
    );
    assert_eq!(session.layout_output(text_id).unwrap(), initial_out);

    // Changing style to auto width after a skipped leaf update invalidates and measures
    // the latest text ("200"), not the stale initial text ("100").
    session
        .turn(|turn| turn.set_style_value(text_id, StylePropId::WIDTH, None))
        .unwrap();
    assert!(seen.borrow().len() > calls_after_mount);
    assert_eq!(seen.borrow().last().map(String::as_str), Some("200"));

    // Restoring fixed width and updating to multiline invalidates and measures.
    session
        .turn(|turn| {
            turn.set_style_value(
                text_id,
                StylePropId::WIDTH,
                Some(StyleOperand::Value(StyleValue::Points(80.0f32.to_bits()))),
            )
        })
        .unwrap();
    let before_multiline = seen.borrow().len();
    session
        .turn(|turn| turn.set_text(text_id, "line1\nline2"))
        .unwrap();
    assert!(seen.borrow().len() > before_multiline);
    assert_eq!(
        seen.borrow().last().map(String::as_str),
        Some("line1\nline2")
    );

    // Updating back to single-line, then empty invalidates and measures.
    session.turn(|turn| turn.set_text(text_id, "300")).unwrap();
    let before_empty = seen.borrow().len();
    session.turn(|turn| turn.set_text(text_id, "")).unwrap();
    assert!(seen.borrow().len() > before_empty);
    assert_eq!(seen.borrow().last().map(String::as_str), Some(""));

    // Parent switching to baseline alignment invalidates a stale fixed-text child.
    session.turn(|turn| turn.set_text(text_id, "400")).unwrap();
    let before_fixed = seen.borrow().len();
    session.turn(|turn| turn.set_text(text_id, "500")).unwrap();
    assert_eq!(seen.borrow().len(), before_fixed);
    session
        .turn(|turn| {
            turn.set_style_value(
                parent_id,
                StylePropId::ALIGN,
                Some(StyleOperand::Value(StyleValue::Align(
                    exact_core::style_ir::Align::Baseline,
                ))),
            )
        })
        .unwrap();
    assert!(seen.borrow().len() > before_fixed);
    assert_eq!(seen.borrow().last().map(String::as_str), Some("500"));

    // Non-fixed cases must NOT skip measurement: percent width, shrinkable flex item,
    // and non-auto flex-basis.
    session
        .turn(|turn| {
            turn.set_style_value(parent_id, StylePropId::ALIGN, None)?;
            turn.set_style_value(
                text_id,
                StylePropId::WIDTH,
                Some(StyleOperand::Value(StyleValue::Percent(5000))),
            )
        })
        .unwrap();
    let before_pct = seen.borrow().len();
    session.turn(|turn| turn.set_text(text_id, "600")).unwrap();
    assert!(seen.borrow().len() > before_pct);

    session
        .turn(|turn| {
            turn.set_style_value(
                text_id,
                StylePropId::WIDTH,
                Some(StyleOperand::Value(StyleValue::Points(80.0f32.to_bits()))),
            )?;
            turn.set_style_value(
                text_id,
                StylePropId::SHRINK,
                Some(StyleOperand::Value(StyleValue::Factor(1.0f32.to_bits()))),
            )?;
            turn.set_style_value(
                text_id,
                StylePropId::FLEX_GROW,
                Some(StyleOperand::Value(StyleValue::Factor(1.0f32.to_bits()))),
            )
        })
        .unwrap();
    let before_shrink = seen.borrow().len();
    session.turn(|turn| turn.set_text(text_id, "700")).unwrap();
    assert!(seen.borrow().len() > before_shrink);

    session
        .turn(|turn| {
            turn.set_style_value(
                text_id,
                StylePropId::SHRINK,
                Some(StyleOperand::Value(StyleValue::Factor(0.0f32.to_bits()))),
            )?;
            turn.set_style_value(
                text_id,
                StylePropId::FLEX_BASIS,
                Some(StyleOperand::Value(StyleValue::Points(0.0f32.to_bits()))),
            )
        })
        .unwrap();
    let before_basis = seen.borrow().len();
    session.turn(|turn| turn.set_text(text_id, "800")).unwrap();
    assert!(seen.borrow().len() > before_basis);
}

#[test]
fn native_button_caption_sizing_fits_label_when_policy_enabled_and_preserves_default_off() {
    use exact_core::style_ir::{Display, FlexDirection, StyleIr, StyleRule, StyleSite};

    let row = [
        (StylePropId::DISPLAY, StyleValue::Display(Display::Flex)),
        (
            StylePropId::FLEX_DIRECTION,
            StyleValue::FlexDirection(FlexDirection::Row),
        ),
    ]
    .map(|(property, value)| StyleRule {
        selector: Default::default(),
        specificity: 0,
        order: 0,
        property,
        operand: StyleOperand::Value(value),
    });
    let row_site = StyleSite::new(StyleIr::compile(&row).unwrap());
    let widths = |enabled, depth, point_width: Option<f32>| {
        let mut inputs = SessionInputs::from(1);
        inputs.native_button_sizing = enabled;
        if let Some(width) = point_width {
            inputs.measure = Some(Rc::new(move |_| [width, 20., 16.]));
        }
        let mut s = inputs.session();
        s.set_layout_driver(Some(crate::driver_all_without_inline()));
        let (button, caption, symbol) = s
            .turn(|t| {
                let root = t.layout_node(
                    "",
                    None,
                    LayoutKind::Container,
                    Constraints::new(600 * 64, 200 * 64),
                    row_site.clone(),
                )?;
                let mut child = |parent, kind, text| {
                    t.layout_node(
                        text,
                        Some(parent),
                        kind,
                        Constraints::default(),
                        StyleSite::default(),
                    )
                };
                let button = child(root, LayoutKind::Button, "")?;
                let mut holder = button;
                for _ in 0..depth {
                    holder = child(holder, LayoutKind::Container, "")?;
                }
                let caption = child(holder, LayoutKind::Text, "Save Changes to Workspace")?;
                let symbol = child(holder, LayoutKind::Image, "")?;
                // An unmeasured sibling must not erase the consuming cell's size.
                child(holder, LayoutKind::Image, "")?;
                Ok((button, caption, symbol))
            })
            .unwrap();
        let before = s.layout_output(button).unwrap().rect.width;
        s.turn(|t| t.set_text(caption, "OK")).unwrap();
        let short = s.layout_output(button).unwrap().rect.width;
        s.turn(|t| t.set_intrinsic_size(symbol, Some((122., 46.))))
            .unwrap();
        let face = s.layout_output(button).unwrap().rect;
        if enabled {
            assert_eq!((face.width, face.height), (122 * 64, 46 * 64));
        } else {
            assert_eq!(face.width, short);
        }
        s.turn(|t| t.set_intrinsic_size(symbol, None)).unwrap();
        assert_eq!(s.layout_output(button).unwrap().rect.width, short);
        (before, short)
    };
    assert_eq!(widths(false, 0, None), (64 * 64, 64 * 64));
    let (long, short) = widths(true, 0, None);
    assert!(long > 160 * 64 && short < long, "{long} -> {short}");
    assert_eq!(widths(true, 63, None), (long, short));

    // A 41.4 pt title draws at 41⅔ pt on a 3× screen. Both button edges
    // can round independently, so keep enough room even when centered.
    assert_eq!(widths(true, 0, Some(41.4)).0, 66 * 64);
    assert_eq!(widths(true, 0, Some(42.)).0, 66 * 64);

    // A symbol alone has the same shrink limit as a titled face.
    for (available, expected) in [(200, 122), (88, 88), (40, 64)] {
        let mut inputs = SessionInputs::from(1);
        inputs.native_button_sizing = true;
        let mut s = inputs.session();
        s.set_layout_driver(Some(crate::driver_all_without_inline()));
        let button = s
            .turn(|t| {
                let root = t.layout_node(
                    "",
                    None,
                    LayoutKind::Container,
                    Constraints::new(available * 64, 200 * 64),
                    row_site.clone(),
                )?;
                let button = t.layout_node(
                    "",
                    Some(root),
                    LayoutKind::Button,
                    Constraints::default(),
                    StyleSite::default(),
                )?;
                let symbol = t.layout_node(
                    "",
                    Some(button),
                    LayoutKind::Image,
                    Constraints::default(),
                    StyleSite::default(),
                )?;
                t.set_intrinsic_size(symbol, Some((122., 46.)))?;
                Ok(button)
            })
            .unwrap();
        assert_eq!(
            s.layout_output(button).unwrap().rect.width,
            expected * 64,
            "row {available}"
        );
    }
}

#[test]
fn webview_leaf_accepts_intrinsic_size_and_updates_auto_height() {
    let mut session = SessionInputs::from(1).session();
    session.set_layout_driver(Some(crate::driver_block_without_inline()));
    let mut wv = SlotId::initial(0);
    session
        .turn(|turn| {
            wv = turn.layout_node(
                "",
                None,
                LayoutKind::WebView,
                Constraints::new(600 * 64, 800 * 64),
                Default::default(),
            )?;
            Ok(())
        })
        .unwrap();
    let initial = session.layout_output(wv).unwrap();
    assert_eq!(initial.rect.width, 300 * 64);
    assert_eq!(initial.rect.height, 150 * 64);

    session
        .turn(|turn| turn.set_intrinsic_size(wv, Some((600.0, 420.0))))
        .unwrap();
    let resized = session.layout_output(wv).unwrap();
    assert_eq!(resized.rect.width, 600 * 64);
    assert_eq!(resized.rect.height, 420 * 64);
}

#[test]
fn text_replacements_save_only_the_old_label_until_another_property_changes() {
    let mut registry = SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
    registry.register_measured_leaves();
    let mut driver = crate::CoreLayoutDriver::new(registry, None);
    let id = SlotId::initial(0);
    driver.begin();
    assert!(driver
        .mount(
            id,
            None,
            LayoutKind::Text,
            &ComputedStyle::default(),
            "before",
            Some(Constraints::new(6400, 6400)),
        )
        .unwrap());
    while !driver.commit() {}
    // Start with a fixed label waiting for its next measurement.
    let key = crate::slot_key(id);
    driver.nodes.find_mut(&key).unwrap().leaf_stale = true;
    let before = driver.state_text();
    driver.begin();
    for text in ["first", "", "last"] {
        assert!(driver.set_text(id, text).unwrap());
    }
    assert!(
        driver.meta_saved.is_empty(),
        "a text edit cloned the whole box"
    );
    assert_eq!(driver.undo.len(), 1);
    assert!(!driver.nodes.find(&key).unwrap().leaf_stale);
    driver.set_kind(id, LayoutKind::AbsentText).unwrap();
    assert!(driver.set_text(id, "after kind change").unwrap());
    assert_eq!(driver.undo.len(), 2);
    while driver.rollback().is_none() {}
    assert_eq!(driver.state_text(), before);
    assert!(driver.nodes.find(&key).unwrap().leaf_stale);

    driver.begin();
    driver.set_kind(id, LayoutKind::AbsentText).unwrap();
    assert!(driver.set_text(id, "covered by the box").unwrap());
    assert_eq!(driver.undo.len(), 1);
    while driver.rollback().is_none() {}
    assert_eq!(driver.state_text(), before);
}

#[test]
fn a_text_replacement_matching_the_only_offer_avoids_a_solve() {
    for hide_parent in [false, true] {
        let attempts = Rc::new(Cell::new(0));
        let errors = attempts.clone();
        let measure = Rc::new(move |r: &TextRequest<'_>| {
            if r.text == "hidden" {
                return [0., f32::NAN, 0.];
            }
            if r.text == "refuse once" {
                let n = errors.get();
                errors.set(n + 1);
                if n == 0 {
                    return [0., f32::NAN, 0.];
                }
            }
            let height = match r.text {
                "second" if r.width < 70. => 32.,
                "taller" => 24.,
                _ => 16.,
            };
            let baseline = if r.text == "raised" { 12. } else { 14. };
            [r.text.len() as f32 * 10., height, baseline]
        });
        let mut session = SessionInputs {
            measure: Some(measure),
            ..SessionInputs::from(1)
        }
        .session();
        session.set_layout_driver(Some(crate::driver_block_without_inline()));
        let mut root = SlotId::initial(0);
        let mut text = SlotId::initial(0);
        session
            .turn(|turn| {
                root = turn.layout_node(
                    "root",
                    None,
                    LayoutKind::Container,
                    Constraints::new(200 * 64, 100 * 64),
                    Default::default(),
                )?;
                text = turn.layout_node(
                    "text",
                    Some(root),
                    LayoutKind::Text,
                    Constraints::default(),
                    Default::default(),
                )?;
                turn.set_text(text, "first")
            })
            .unwrap();
        let before = session.layout_output(text).unwrap();
        session.turn(|turn| turn.set_text(text, "second")).unwrap();
        assert_eq!(session.layout_output(text).unwrap(), before);
        assert_eq!(session.layout_counters().host_measurements, 1);
        assert_eq!(
            session.layout_counters().solver_work,
            0,
            "matched text repeated its solve"
        );
        assert!(session
            .turn(|turn| turn.set_text(text, "refuse once"))
            .is_err());
        assert_eq!(attempts.get(), 1);
        assert_eq!(session.layout_output(text).unwrap(), before);

        // The previous replacement must still be installed after rollback.
        for (width, height) in [(60, 32), (200, 16)] {
            session
                .turn(|turn| turn.constrain_root(root, Constraints::new(width * 64, 100 * 64)))
                .unwrap();
            let out = session.layout_output(text).unwrap();
            assert_eq!(out.rect.width, width * 64);
            assert_eq!(out.rect.height, height * 64);
        }
        session.turn(|turn| turn.set_text(text, "raised")).unwrap();
        assert_eq!(session.layout_output(text).unwrap().baseline, 12 * 64);
        // The fresh source has a single offer again. A baseline change alone
        // needs a new fragment, even at the same width and height.
        session.turn(|turn| turn.set_text(text, "normal")).unwrap();
        assert!(session.layout_counters().solver_work > 0);
        assert_eq!(session.layout_output(text).unwrap().baseline, 14 * 64);
        session.turn(|turn| turn.set_text(text, "taller")).unwrap();
        assert_eq!(session.layout_output(text).unwrap().rect.height, 24 * 64);

        session.turn(|turn| turn.set_text(text, "first")).unwrap();
        // The old width would fit the next label on one line. A changed
        // constraint in the same turn gives the label a different offer.
        session
            .turn(|turn| {
                turn.set_text(text, "second")?;
                turn.constrain_root(root, Constraints::new(60 * 64, 100 * 64))
            })
            .unwrap();
        assert_eq!(session.layout_output(text).unwrap().rect.height, 32 * 64);

        // Once a node leaves the accepted layout, its old offer is stale.
        session
            .turn(|turn| {
                turn.set_style_value(
                    if hide_parent { root } else { text },
                    StylePropId::DISPLAY,
                    Some(StyleOperand::Value(StyleValue::Display(
                        exact_core::style_ir::Display::None,
                    ))),
                )
            })
            .unwrap();
        session.turn(|turn| turn.set_text(text, "hidden")).unwrap();
        assert_eq!(session.layout_counters().host_measurements, 0);
    }
}

#[test]
fn a_second_width_or_intrinsic_answer_disqualifies_a_text_offer() {
    let u = |n| LayoutUnit::from_raw(n * 64);
    for second in [Some(u(90)), None] {
        let leaf = CoreLeaf::new(
            LayoutKind::Text,
            DriverText::from_owned("a b c".into()),
            font_size(LayoutKind::Text, &ComputedStyle::default()),
            Default::default(),
            Default::default(),
        );
        assert!(leaf.text_offer(None).unwrap().is_none());
        let width = Some(u(100));
        let natural = leaf.measure([width, None]).unwrap();
        leaf.measure([width, Some(u(1))]).unwrap();
        let offer = leaf.text_offer(None).unwrap().unwrap();
        assert_eq!(offer, [u(100), natural.size[1], natural.baseline.unwrap()]);
        leaf.measure([second, None]).unwrap();
        leaf.measure([width, None]).unwrap();
        assert!(leaf.text_offer(None).unwrap().is_none());
    }
}

#[test]
fn text_offers_cannot_alias_saved_rows_across_flushes() {
    let mut registry = SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
    registry.register_measured_leaves();
    let mut driver = crate::CoreLayoutDriver::new(registry, None);
    let [root, a, b] = [0, 1, 2].map(SlotId::initial);
    let source = TextSource::default();
    driver.begin();
    driver
        .mount(
            root,
            None,
            LayoutKind::Container,
            &ComputedStyle::default(),
            "",
            Some(Constraints::new(6400, 6400)),
        )
        .unwrap();
    let mut label = ComputedStyle::default();
    label.width = StyleValue::Length(100 * 64);
    for (id, text) in [(a, "A"), (b, "B\nB")] {
        driver
            .mount(id, Some(root), LayoutKind::Text, &label, text, None)
            .unwrap();
    }
    driver.flush_sync(&source, &mut |_| Ok(())).unwrap();
    while !driver.commit() {}
    let post = |driver: &mut crate::CoreLayoutDriver, id, text: &str| {
        let (_, key) = driver.solver_box(id).unwrap();
        let leaf = CoreLeaf::new(
            LayoutKind::Text,
            DriverText::from_owned(text.into()),
            font_size(LayoutKind::Text, &label),
            driver.measurer.clone(),
            driver.asked.clone(),
        );
        driver.job.txn_set_leaf(key, Some(Rc::new(leaf)));
    };
    let before = driver.state_text();
    for repeat in [false, true] {
        driver.begin();
        post(&mut driver, a, "first");
        if !repeat {
            post(&mut driver, b, "two\nlines");
            let stats = driver.flush_sync(&source, &mut |_| Ok(())).unwrap();
            assert_eq!(stats.solver_work, 0);
        }
        post(&mut driver, b, "one");
        if repeat {
            post(&mut driver, a, "last");
        }
        let mut deltas = Vec::new();
        let stats = driver
            .flush_sync(&source, &mut |delta| {
                deltas.push(delta);
                Ok(())
            })
            .unwrap();
        assert!(stats.solver_work > 0);
        assert!(deltas.iter().any(|d| d.id == b));
        while driver.rollback().is_none() {}
        assert_eq!(driver.state_text(), before);
    }
}

#[test]
fn a_fitting_flex_label_defers_its_minimum_until_shrink() {
    let requests = Rc::new(RefCell::new(Vec::new()));
    let seen = requests.clone();
    let mut session = SessionInputs {
        measure: Some(Rc::new(move |r: &TextRequest<'_>| {
            seen.borrow_mut().push((r.min_content, r.width));
            if r.text == "invalid" && r.min_content {
                [f32::NAN, 40., 15.]
            } else if r.min_content || r.width < 96. {
                [48., 40., 15.]
            } else {
                [96., 20., 15.]
            }
        })),
        ..SessionInputs::from(1)
    }
    .session();
    session.set_layout_driver(Some(Box::new(crate::inspectable_driver())));
    let mut row = SlotId::initial(0);
    let mut text = row;
    let width = |n: f32| Some(StyleOperand::Value(StyleValue::Points(n.to_bits())));
    session
        .turn(|t| {
            row = t.layout_node(
                "row",
                None,
                LayoutKind::ButtonBox,
                Constraints::new(240 * 64, 80 * 64),
                Default::default(),
            )?;
            t.set_style_value(
                row,
                StylePropId::DISPLAY,
                Some(StyleOperand::Value(StyleValue::Display(
                    exact_core::style_ir::Display::Flex,
                ))),
            )?;
            t.set_style_value(row, StylePropId::WIDTH, width(200.))?;
            text = t.layout_node(
                "text",
                Some(row),
                LayoutKind::Text,
                Constraints::default(),
                Default::default(),
            )?;
            t.set_text(text, "word word")
        })
        .unwrap();
    assert_eq!(session.layout_output(text).unwrap().rect.width, 96 * 64);
    assert_eq!(*requests.borrow(), [(false, f32::INFINITY)]);
    session
        .turn(|t| t.set_style_value(row, StylePropId::WIDTH, width(30.)))
        .unwrap();
    assert_eq!(session.layout_output(text).unwrap().rect.width, 48 * 64);
    assert_eq!(session.layout_output(text).unwrap().rect.height, 40 * 64);
    assert!(requests.borrow().iter().any(|request| request.0));
    assert_eq!(
        requests
            .borrow()
            .iter()
            .filter(|request| request.1.is_infinite())
            .count(),
        1
    );
    session
        .turn(|t| t.set_style_value(row, StylePropId::WIDTH, width(200.)))
        .unwrap();
    assert_eq!(session.layout_output(text).unwrap().rect.width, 96 * 64);
    session
        .turn(|t| t.set_style_value(text, StylePropId::MAX_WIDTH, width(70.)))
        .unwrap();
    assert_eq!(session.layout_output(text).unwrap().rect.width, 70 * 64);
    session
        .turn(|t| t.set_style_value(text, StylePropId::MIN_WIDTH, width(100.)))
        .unwrap();
    let prior = session.layout_output(text).unwrap();
    assert_eq!(prior.rect.width, 100 * 64);
    let result = session.turn(|t| {
        t.set_style_value(text, StylePropId::MIN_WIDTH, None)?;
        t.set_style_value(text, StylePropId::MAX_WIDTH, None)?;
        t.set_style_value(row, StylePropId::WIDTH, width(30.))?;
        t.set_text(text, "invalid")
    });
    assert!(result.is_err());
    assert_eq!(session.layout_output(text).unwrap(), prior);
}
