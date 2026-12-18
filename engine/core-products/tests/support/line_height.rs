use super::*;

struct Leading;
impl exact_scene::text::StyledPlatform for Leading {
    fn measure(&self, request: &exact_scene::text::Measurement<'_>) -> Metrics {
        Metrics::new(24., request.runs[0].style.line_height.unwrap_or(24.), 9.)
    }
}

pub(super) fn host() -> HostInputs {
    HostInputs {
        platform: Box::new(Leading),
        ..measured()
    }
}

macro_rules! product {
    ($plan:ident, $links:expr) => {{
        const PRODUCT: Links = $links;
        CoreEngine::<
            { PRODUCT.data.is_some() },
            { edits(&PRODUCT) },
            { routes(&PRODUCT) },
            { PRODUCT.selection() },
        >::product(&$plan, 7, host(), PRODUCT)
        .unwrap()
    }};
}

fn check<const N: usize>(mut engine: impl Engine, initial: Option<f32>, updates: [(f32, f32); N]) {
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    drain_scene(&mut engine, &mut scene);
    let mut first = None;
    if let Some(height) = initial {
        let letter = find(&mut engine, "letter");
        first = Some(letter);
        assert_eq!(scene.item(letter).unwrap().node.height, height);
    } else {
        assert!(matches!(
            engine
                .sync(Question::Find {
                    test_id: "letter".into()
                })
                .unwrap(),
            Answered::Node(None)
        ));
    }
    for (height, font) in updates {
        let node = find(&mut engine, "go");
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        drain_scene(&mut engine, &mut scene);
        let letter = find(&mut engine, "letter");
        assert_eq!(*first.get_or_insert(letter), letter);
        assert_eq!(scene.item(letter).unwrap().node.height, height);
        assert_eq!(scene.row::<exact_scene::Font>(letter).unwrap().0.size, font);
    }
}

#[test]
fn pixel_line_height_mounts_without_other_style_tables() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/mounted-leading.with.rs"));
    const WITHOUT: Links = include!(concat!(env!("OUT_DIR"), "/mounted-leading.without.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/mounted-leading.plan"
    )))
    .unwrap();
    let sizes = [(40., 20.), (40.5, 20.25)];
    check(CoreEngine::new(&plan, 7, host()).unwrap(), None, sizes);
    check(product!(plan, LINKS), None, sizes);
    assert_ne!(LINKS.selection() & MOUNTED_STYLE, 0);
    assert_eq!(WITHOUT.selection() & MOUNTED_STYLE, 0);
    const MISSING_READER: Links = Links {
        styles: Some(&exact_core_plan::StyleUnit {
            line_height: WITHOUT.styles.unwrap().line_height,
            ..*LINKS.styles.unwrap()
        }),
        ..LINKS
    };
    const MISSING_TABLE: Links = Links {
        styles: Some(&exact_core_plan::StyleUnit {
            baked: None,
            ..*LINKS.styles.unwrap()
        }),
        ..LINKS
    };
    for links in [MISSING_READER, MISSING_TABLE] {
        let missing = links
            .in_column(StyleColumn::Ios)
            .admit_linked::<{ LINKS.data.is_some() }, { LINKS.selection() }>(&plan)
            .unwrap()
            .missing;
        assert!(!missing.contains_key("evaluator.body-unlinked"));
        assert!(
            missing.contains_key("regions.style-binding.computed"),
            "{missing:?}"
        );
    }
    let unmounted = LINKS
        .in_column(StyleColumn::Ios)
        .admit_linked::<{ LINKS.data.is_some() }, { LINKS.selection() & !MOUNTED_STYLE }>(&plan)
        .unwrap()
        .missing;
    assert!(
        unmounted.contains_key("regions.style-binding.computed"),
        "{unmounted:?}"
    );
}

fn refuses_incomplete<const SELECT: u32>(plan: &Plan, links: Links) {
    let missing = links
        .in_column(StyleColumn::Ios)
        .admit_linked::<false, SELECT>(plan)
        .unwrap()
        .missing;
    assert!(
        !missing.contains_key("evaluator.body-unlinked"),
        "{missing:?}"
    );
    assert!(
        missing.contains_key("regions.style-binding.computed"),
        "{missing:?}"
    );
}

#[test]
fn a_baked_factor_cannot_supply_the_live_line_height_reader() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/factor-leading.with.rs"));
    const WIDTH: Links = include!(concat!(env!("OUT_DIR"), "/factor-leading.without.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/factor-leading.plan"
    )))
    .unwrap();
    check(product!(plan, LINKS), None, [(40., 20.)]);
    assert_eq!(LINKS.selection(), WIDTH.selection());
    refuses_incomplete::<{ WIDTH.selection() }>(&plan, WIDTH);
}

#[test]
fn literal_rem_line_height_also_subscribes_under_a_fixed_font() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/literal-leading.with.rs"));
    const PX: Links = include!(concat!(env!("OUT_DIR"), "/literal-leading.without.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/literal-leading.plan"
    )))
    .unwrap();
    fn check(mut engine: impl Engine) {
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        drain_scene(&mut engine, &mut scene);
        let letter = find(&mut engine, "letter");
        assert_eq!(scene.item(letter).unwrap().node.height, 25.5);
        assert_eq!(
            engine.resize(Viewport {
                font: 24.,
                ..VIEWPORT
            }),
            Verdict::Accepted
        );
        drain_scene(&mut engine, &mut scene);
        assert_eq!(scene.item(letter).unwrap().node.height, 36.);
    }
    check(CoreEngine::new(&plan, 7, host()).unwrap());
    check(product!(plan, LINKS));
    assert!(LINKS.styles.unwrap().line_height.is_none());
    assert!(PX.styles.unwrap().named.is_none());
    assert!(!PX
        .in_column(StyleColumn::Ios)
        .admit_linked::<false, { PX.selection() }>(&plan)
        .unwrap()
        .missing
        .is_empty());
}

#[test]
fn pixel_links_cannot_supply_body_dependent_line_heights() {
    const REM: Links = include!(concat!(env!("OUT_DIR"), "/unit-leading.with.rs"));
    const PX: Links = include!(concat!(env!("OUT_DIR"), "/unit-leading.without.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/unit-leading.plan"
    )))
    .unwrap();
    assert!(REM.styles.unwrap().named.is_some());
    assert!(PX.styles.unwrap().named.is_none());
    assert_eq!(REM.selection(), PX.selection());
    refuses_incomplete::<{ PX.selection() }>(&plan, PX);
}

#[test]
fn fixed_line_height_needs_its_own_calculation_and_environment() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/template-leading.with.rs"));
    const OTHER: Links = include!(concat!(env!("OUT_DIR"), "/template-leading.without.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/template-leading.plan"
    )))
    .unwrap();
    const NO_FONT: Links = Links {
        styles: Some(&exact_core_plan::StyleUnit {
            font_math: None,
            ..*LINKS.styles.unwrap()
        }),
        ..LINKS
    };
    const NO_INSETS: Links = Links {
        styles: Some(&exact_core_plan::StyleUnit {
            insets: None,
            ..*LINKS.styles.unwrap()
        }),
        ..LINKS
    };
    for links in [OTHER, NO_FONT, NO_INSETS] {
        refuses_incomplete::<{ LINKS.selection() }>(&plan, links);
    }
    assert!(
        !include_str!(concat!(env!("OUT_DIR"), "/template-leading.with.rs"))
            .contains("LineHeights::PLAIN")
    );
}

#[test]
fn a_calculated_line_height_from_a_fixed_helper_mounts() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/template-leading.with.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/template-leading.plan"
    )))
    .unwrap();
    let sizes = [(38., 20.)];
    check(CoreEngine::new(&plan, 7, host()).unwrap(), None, sizes);
    check(product!(plan, LINKS), None, sizes);
}

#[test]
fn fixed_and_live_line_heights_share_a_mounted_property() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/mixed-leading.with.rs"));
    const FIXED: Links = include!(concat!(env!("OUT_DIR"), "/mixed-leading.without.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/mixed-leading.plan"
    )))
    .unwrap();
    fn check(mut engine: impl Engine) {
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        let ids = ["fixed", "live", "choice"];
        let nodes = ids.map(|id| find(&mut engine, id));
        for (step, expected) in [[38., 40., 25.5], [38., 40.5, 34.], [52., 40.5, 48.]]
            .into_iter()
            .enumerate()
        {
            if step == 1 {
                let node = find(&mut engine, "go");
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
            } else if step == 2 {
                assert_eq!(
                    engine.resize(Viewport {
                        font: 24.,
                        ..VIEWPORT
                    }),
                    Verdict::Accepted
                );
            }
            drain_scene(&mut engine, &mut scene);
            for ((node, id), height) in nodes.into_iter().zip(ids).zip(expected) {
                assert_eq!(find(&mut engine, id), node);
                assert_eq!(
                    scene.item(node).unwrap().node.height,
                    height,
                    "{id} step {step}"
                );
            }
        }
    }
    check(CoreEngine::new(&plan, 7, host()).unwrap());
    check(product!(plan, LINKS));
    refuses_incomplete::<{ LINKS.selection() }>(&plan, FIXED);
    const NO_BODY: Links = Links {
        styles: Some(&exact_core_plan::StyleUnit {
            named: None,
            ..*LINKS.styles.unwrap()
        }),
        ..LINKS
    };
    assert!(NO_BODY.styles.unwrap().font_math.is_some());
    assert!(NO_BODY.styles.unwrap().insets.is_some());
    let gaps = NO_BODY
        .in_column(StyleColumn::Ios)
        .admit_linked::<false, { LINKS.selection() }>(&plan)
        .unwrap()
        .missing;
    assert!(gaps.contains_key("style.body-unlinked"), "{gaps:?}");
}

#[test]
fn cleared_pixel_line_height_inherits_until_the_next_update() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/cleared-leading.with.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/cleared-leading.plan"
    )))
    .unwrap();
    fn check(mut engine: impl Engine) {
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        drain_scene(&mut engine, &mut scene);
        let ids = ["letter", "mounted"];
        let first = ids.map(|id| find(&mut engine, id));
        for (index, height) in [40., 13., 40.5, 24., 13., 18., 13.].into_iter().enumerate() {
            if index > 0 {
                let node = find(&mut engine, "go");
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
                drain_scene(&mut engine, &mut scene);
            }
            for (id, node) in ids.into_iter().zip(first) {
                assert_eq!(find(&mut engine, id), node);
                assert_eq!(
                    scene.item(node).unwrap().node.height,
                    height,
                    "{id} at {index}"
                );
                assert_eq!(scene.row::<exact_scene::Font>(node).unwrap().0.size, 20.);
            }
        }
    }
    check(CoreEngine::new(&plan, 7, host()).unwrap());
    check(product!(plan, LINKS));
}

#[test]
fn keyed_line_height_follows_the_numeric_factor() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/keyed-leading.with.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/keyed-leading.plan"
    )))
    .unwrap();
    let sizes = [(40., 20.), (50., 20.)];
    check(CoreEngine::new(&plan, 7, host()).unwrap(), Some(30.), sizes);
    check(product!(plan, LINKS), Some(30.), sizes);
}

#[test]
fn live_rem_line_height_tracks_the_body_under_a_fixed_font() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/relative-leading.with.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/relative-leading.plan"
    )))
    .unwrap();
    fn check(mut engine: impl Engine) {
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        drain_scene(&mut engine, &mut scene);
        let nodes = ["direct", "mounted"].map(|id| find(&mut engine, id));
        for (font, expected) in [
            (None, 25.5),
            (Some(24.), 36.),
            (Some(16.), 24.),
            (None, 32.),
            (Some(28.), 56.),
        ] {
            if let Some(font) = font {
                assert_eq!(
                    engine.resize(Viewport { font, ..VIEWPORT }),
                    Verdict::Accepted
                );
            } else {
                let node = find(&mut engine, "go");
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
            }
            drain_scene(&mut engine, &mut scene);
            for node in nodes {
                assert_eq!(scene.item(node).unwrap().node.height, expected, "{font:?}");
                assert_eq!(scene.row::<exact_scene::Font>(node).unwrap().0.size, 20.);
            }
        }
    }
    check(CoreEngine::new(&plan, 7, host()).unwrap());
    check(product!(plan, LINKS));
}

#[test]
fn live_line_height_keeps_linked_calculations_and_theme_tokens() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/linked-leading.with.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/linked-leading.plan"
    )))
    .unwrap();
    fn check(mut engine: impl Engine, generated: bool) {
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        drain_scene(&mut engine, &mut scene);
        let nodes = ["direct", "mounted"].map(|id| find(&mut engine, id));
        for (i, height) in [38., 52., 26., 36., 40., 76.].into_iter().enumerate() {
            if i == 1 {
                assert_eq!(
                    engine.resize(Viewport {
                        font: 24.,
                        ..VIEWPORT
                    }),
                    Verdict::Accepted
                );
            } else if i > 1 {
                if generated && i == 5 {
                    for id in ["broken", "go"] {
                        let node = find(&mut engine, id);
                        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                        assert_eq!(engine.run(), Verdict::CommitRefused);
                        drain_scene(&mut engine, &mut scene);
                        for node in nodes {
                            assert_eq!(scene.item(node).unwrap().node.height, 40.);
                        }
                    }
                    return;
                }
                let node = find(&mut engine, "go");
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
            }
            drain_scene(&mut engine, &mut scene);
            for node in nodes {
                assert_eq!(scene.item(node).unwrap().node.height, height, "step {i}");
            }
        }
    }
    check(CoreEngine::new(&plan, 7, host()).unwrap(), false);
    check(product!(plan, LINKS), true);
}

#[test]
fn a_line_height_template_can_name_a_relative_theme_length() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/token-leading.with.rs"));
    const PX: Links = include!(concat!(env!("OUT_DIR"), "/token-leading.without.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/token-leading.plan"
    )))
    .unwrap();
    assert!(LINKS.styles.unwrap().named.is_some());
    assert!(PX.styles.unwrap().named.is_none());
    refuses_incomplete::<{ PX.selection() }>(&plan, PX);
    const PLAIN: Links = include!(concat!(env!("OUT_DIR"), "/unit-leading.with.rs"));
    const WRONG_READER: Links = Links {
        styles: Some(&exact_core_plan::StyleUnit {
            line_height: PLAIN.styles.unwrap().line_height,
            ..*LINKS.styles.unwrap()
        }),
        ..LINKS
    };
    refuses_incomplete::<{ LINKS.selection() }>(&plan, WRONG_READER);
    check_theme_length(CoreEngine::new(&plan, 7, host()).unwrap(), 2.);
    check_theme_length(product!(plan, LINKS), 2.);
}

#[test]
fn a_padded_line_height_token_suffix_retains_the_body_reader() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/prefix-leading.with.rs"));
    const PX: Links = include!(concat!(env!("OUT_DIR"), "/prefix-leading.without.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/prefix-leading.plan"
    )))
    .unwrap();
    assert!(LINKS.styles.unwrap().named.is_some());
    assert!(PX.styles.unwrap().named.is_none());
    refuses_incomplete::<{ PX.selection() }>(&plan, PX);
    check_theme_length(CoreEngine::new(&plan, 7, host()).unwrap(), 1.5);
    check_theme_length(product!(plan, LINKS), 1.5);
}

fn check_theme_length(mut engine: impl Engine, changed: f32) {
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    drain_scene(&mut engine, &mut scene);
    let nodes = ["direct", "mounted"].map(|id| find(&mut engine, id));
    for (font, expected) in [
        (Some(17.), 25.5),
        (None, 17. * changed),
        (Some(20.), 20. * changed),
        (Some(24.), 24. * changed),
    ] {
        if let Some(font) = font {
            if font != VIEWPORT.font {
                assert_eq!(
                    engine.resize(Viewport { font, ..VIEWPORT }),
                    Verdict::Accepted
                );
            }
        } else {
            let node = find(&mut engine, "go");
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        drain_scene(&mut engine, &mut scene);
        for node in nodes {
            assert_eq!(scene.item(node).unwrap().node.height, expected, "{font:?}");
        }
    }
}

#[test]
fn line_height_number_tokens_preserve_their_type_on_live_rows() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/number-leading.with.rs"));
    const PLAIN: Links = include!(concat!(env!("OUT_DIR"), "/number-leading.without.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/number-leading.plan"
    )))
    .unwrap();
    fn check(mut engine: impl Engine) {
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        drain_scene(&mut engine, &mut scene);
        let nodes = ["direct", "mounted"].map(|id| find(&mut engine, id));
        for height in [30., 25., 26.] {
            let node = find(&mut engine, "go");
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            drain_scene(&mut engine, &mut scene);
            for node in nodes {
                assert_eq!(scene.item(node).unwrap().node.height, height);
            }
        }
    }
    check(CoreEngine::new(&plan, 7, host()).unwrap());
    check(product!(plan, LINKS));
    assert_eq!(PLAIN.selection(), LINKS.selection());
    refuses_incomplete::<{ PLAIN.selection() }>(&plan, PLAIN);
}

#[test]
fn a_line_height_calculation_requires_the_theme_it_read() {
    const LINKS: Links = include!(concat!(
        env!("OUT_DIR"),
        "/theme-calculation-leading.with.rs"
    ));
    const OLD: Links = include!(concat!(
        env!("OUT_DIR"),
        "/theme-calculation-leading.without.rs"
    ));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/theme-calculation-leading.plan"
    )))
    .unwrap();
    fn check(mut engine: impl Engine) {
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        drain_scene(&mut engine, &mut scene);
        let [a, b, live] = ["direct", "mounted", "live"].map(|id| find(&mut engine, id));
        let node = find(&mut engine, "go");
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        for (font, expected) in [(17., 25.5), (20., 30.), (24., 36.)] {
            assert_eq!(
                engine.resize(Viewport { font, ..VIEWPORT }),
                Verdict::Accepted
            );
            drain_scene(&mut engine, &mut scene);
            for node in [a, b] {
                assert_eq!(scene.item(node).unwrap().node.height, expected + 4.);
            }
            assert_eq!(scene.item(live).unwrap().node.height, expected);
        }
    }
    check(CoreEngine::new(&plan, 7, host()).unwrap());
    check(product!(plan, LINKS));
    const STALE: Links = Links {
        styles: Some(&exact_core_plan::StyleUnit {
            parse: OLD.styles.unwrap().parse,
            ..*LINKS.styles.unwrap()
        }),
        ..LINKS
    };
    refuses_incomplete::<{ LINKS.selection() }>(&plan, STALE);
}

#[test]
fn mounted_line_height_keeps_the_number_from_a_closed_choice_or_helper() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/number-choices.with.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/number-choices.plan"
    )))
    .unwrap();
    fn verify(mut engine: impl Engine) {
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        for (step, expected) in [30., 20., 30.].into_iter().enumerate() {
            if step > 0 {
                let node = find(&mut engine, "go");
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
            }
            drain_scene(&mut engine, &mut scene);
            for (id, height) in [("choice", expected), ("fixed", 25.)] {
                assert_eq!(
                    scene.item(find(&mut engine, id)).unwrap().node.height,
                    height,
                    "{id}"
                );
            }
        }
    }
    verify(CoreEngine::new(&plan, 7, host()).unwrap());
    verify(product!(plan, LINKS));
    const OLD: Links = include!(concat!(env!("OUT_DIR"), "/number-choices.without.rs"));
    const STALE: Links = Links {
        styles: Some(&exact_core_plan::StyleUnit {
            parse: OLD.styles.unwrap().parse,
            ..*LINKS.styles.unwrap()
        }),
        ..LINKS
    };
    refuses_incomplete::<{ LINKS.selection() }>(&plan, STALE);
}

#[test]
fn linked_line_height_reads_the_current_column_and_theme() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/metric-leading.with.rs"));
    const OLD: Links = include!(concat!(env!("OUT_DIR"), "/metric-leading.without.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/metric-leading.plan"
    )))
    .unwrap();
    fn verify(mut engine: impl Engine) {
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        drain_scene(&mut engine, &mut scene);
        let fixed = find(&mut engine, "fixed");
        let height = scene.item(fixed).unwrap().node.height;
        assert_eq!(height, 48.);
        let spaced = find(&mut engine, "spaced");
        let spacing = scene.item(spaced).unwrap().node.height;
        assert_eq!(spacing, 16.);
        let node = find(&mut engine, "go");
        let direct = find(&mut engine, "direct");
        let mounted = find(&mut engine, "mounted");
        for expected in [height, spacing, 26.] {
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            drain_scene(&mut engine, &mut scene);
            for id in [direct, mounted] {
                assert_eq!(scene.item(id).unwrap().node.height, expected);
            }
        }
    }
    verify(CoreEngine::new(&plan, 7, host()).unwrap());
    verify(product!(plan, LINKS.in_column(StyleColumn::Ios)));
    const STALE: Links = Links {
        styles: Some(&exact_core_plan::StyleUnit {
            metric: OLD.styles.unwrap().metric,
            ..*LINKS.styles.unwrap()
        }),
        ..LINKS
    };
    let missing = STALE
        .in_column(StyleColumn::Ios)
        .admit_linked::<false, { LINKS.selection() }>(&plan)
        .unwrap()
        .missing;
    assert!(!missing.is_empty(), "{missing:?}");
}
