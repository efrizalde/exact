use exact_macos::{
    admit_plan,
    build::{compile_app_plan, emit_links, select_for_plan},
    MacosAppConfig,
};
use std::path::Path;

#[test]
fn seeded_popup_is_linked_only_for_a_plan_with_choices() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/select");
    let (plan, _) = compile_app_plan(&app).unwrap();
    admit_plan(&plan, &app, false).unwrap();
    let plain = contract::compile("component App:\n  view:\n    text \"Hi\"\n").unwrap();
    let config = MacosAppConfig::load(&app).unwrap();
    for release in [false, true] {
        for (plan, expected) in [(&plan, true), (&plain, false)] {
            let selected = select_for_plan(plan, &config, release);
            let (_, links) = emit_links(&selected);
            assert_eq!(links.contains("SceneSelectView("), expected);
        }
    }
}

#[test]
fn pickup_choices_keep_distinct_values_and_follow_the_hours() {
    use exact_core_engine::{CoreEngine, HostInputs};
    use exact_engine_api::{
        Acknowledgement, Engine, Event, Metrics, StyledPlatform, Verdict, Viewport,
    };
    use exact_scene::{flag, Snapshot, Text};

    struct Measure;
    impl StyledPlatform for Measure {
        fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
            let chars: usize = r.runs.iter().map(|run| run.text.chars().count()).sum();
            Metrics::new(chars as f32 * 8., 16., 12.)
        }
    }
    let plan = contract::compile(include_str!("select/app.contract")).unwrap();
    let host = HostInputs {
        viewport: Viewport {
            width: 360.,
            height: 400.,
            font: 16.,
        },
        platform: Box::new(Measure),
        column: exact_core_plan::StyleColumn::Web,
    };
    let mut engine = CoreEngine::new(&plan, 1, host).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let present = |engine: &mut CoreEngine, scene: &mut Snapshot| {
        let revision = engine.take_revision().unwrap().unwrap();
        scene.apply(&revision).unwrap();
        let h = revision.header;
        assert_eq!(
            engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
            Verdict::Accepted
        );
    };
    present(&mut engine, &mut scene);
    let named = |label: &str| {
        scene
            .reading_order()
            .into_iter()
            .find(|&id| scene.name(id).as_deref() == Some(label))
            .unwrap()
    };
    let popup = named("Pickup");
    let hours = named("Hours");
    let park = named("park");
    for option in [named("west"), named("east")] {
        assert_eq!(scene.parent(option), Some(popup));
        assert_eq!(scene.row::<Text>(option).unwrap().1, "Library");
    }
    let disabled = |scene: &Snapshot| scene.item(park).unwrap().node.flags & flag::DISABLED != 0;
    assert!(disabled(&scene));
    assert_eq!(engine.post(Event::Press { node: hours }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    present(&mut engine, &mut scene);
    assert!(!disabled(&scene));
    assert_eq!(scene.row::<Text>(park).unwrap().1, "Park open");
}

#[test]
fn spring_link_destination_and_source_are_independently_opt_in() {
    let controls = include_str!("../swift/Controls.swift");
    let spring = include_str!("../swift/SpringLinks.swift");
    assert!(controls.contains("wasPressed && acceptsPointerPress(at: event.locationInWindow)"));
    assert!(spring.contains("acceptsPointerPress(at: point)"));
    let config = MacosAppConfig::defaults_for("apple-navigation");
    let drag = r#"draggable=true dataTransfer=DataTransfer(text="Landmark")"#;
    for (attr, dwell, lift) in [
        ("".to_string(), false, false),
        ("springload=true".to_string(), true, false),
        (drag.to_string(), false, true),
        (format!("springload=true {drag}"), true, true),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  view:\n    link href=\"/items\" {attr}:\n      text \"Items\"\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &config, true);
        let (_, links) = emit_links(&selected);
        assert_eq!(links.contains("NSSpringLoadingDestination"), dwell);
        assert_eq!(links.contains("NSDraggingSource"), lift);
        assert_eq!(links.contains("struct LinkOffer"), lift);
        assert!(!links.contains("as? LinkSource"));
    }
}

#[test]
fn local_drop_loads_without_a_field() {
    let config = MacosAppConfig::defaults_for("apple-navigation");
    let plan = contract::compile(r#"
component App:
  state value = ""
  action accept(e: DragEvent):
    value = e.items.map((it) => it.data).join(",")
  view:
    column:
      link href="/items" draggable=true dataTransfer=DataTransfer(text="Peak", type="x-exact/item", data="42"):
        text "Peak"
      view dropAccept="x-exact/item" drop=accept:
        text value
"#).unwrap();
    let selected = select_for_plan(&plan, &config, true);
    assert!(!selected.field);
    let (_, links) = emit_links(&selected);
    assert!(links.contains("as? LinkSource"));
    assert!(links.contains("registerForDraggedTypes"));
}

#[test]
fn only_an_inspector_plan_links_the_native_split() {
    let config = MacosAppConfig::defaults_for("Window");
    let source = include_str!("mail/inspector.contract");
    let plain = source.replace(" navigationInspector=true", "");
    let static_panel = source
        .lines()
        .map(|line| {
            if line.trim_start().starts_with("list ") {
                "            column:".to_owned()
            } else {
                line.replace(r#" navigationScroll="info-list""#, "")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    for (source, inspector, scroll) in [
        (source, true, true),
        (plain.as_str(), false, true),
        (static_panel.as_str(), true, false),
    ] {
        let plan = contract::compile(source).unwrap();
        let mut selected = select_for_plan(&plan, &config, false);
        for worker in [false, true] {
            selected.worker_engine = worker;
            let (_, links) = emit_links(&selected);
            assert!(links.contains("final class MacRouteSheet"));
            assert_eq!(links.contains("NSSplitViewController"), inspector);
            assert_eq!(selected.scroll, scroll);
            assert_eq!(links.contains("func saveMacInspectorReader("), inspector);
            assert_eq!(
                links.contains("scroll.inspectorReader.beforeResize("),
                inspector && scroll
            );
            assert_eq!(
                links.contains("exact_worker_attach_inspector"),
                inspector && worker
            );
            assert_eq!(
                links.contains("exact_worker_inspector_column"),
                inspector && worker
            );
            assert_eq!(
                links.contains("exact_worker_update_column"),
                inspector && worker
            );
        }
    }
}

#[test]
fn sheet_drag_registration_requires_a_destination_and_a_sheet() {
    let config = MacosAppConfig::defaults_for("Inbox");
    let plain = include_str!("mail/fullscreen.contract").replace(" fullscreen", " modal");
    let fields = include_str!("mail/navigation.contract");
    let both = include_str!("mail/spring.contract");
    let cards = both
        .lines()
        .filter(|line| {
            !line.trim_start().starts_with("input ") && !line.trim_start().starts_with("textarea ")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let pushes = both.replace(" modal\n", "\n");
    for (source, sheet, destination) in [
        (plain.as_str(), true, false),
        (fields, true, true),
        (&cards, true, true),
        (both, true, true),
        (&pushes, false, true),
    ] {
        let plan = contract::compile(source).unwrap();
        let selected = select_for_plan(&plan, &config, true);
        assert_eq!(selected.field || selected.local_drops, destination);
        let (_, links) = emit_links(&selected);
        assert_eq!(links.contains("final class AppRoutePane"), sheet);
        assert_eq!(
            links.contains("reportSheet"),
            sheet && selected.native_chain
        );
        assert_eq!(
            links.contains("host.registeredDraggedTypes"),
            sheet && destination
        );
    }
}

#[test]
fn transform_and_hover_reads_follow_the_selected_scene() {
    let config = MacosAppConfig::defaults_for("hello");
    let common = [
        include_str!("../swift/Applier.swift"),
        include_str!("../swift/Input.swift"),
    ];
    for (attrs, transform, hover) in [
        ("", false, false),
        ("scale=0.5", true, false),
        ("hover=point", false, true),
        ("scale=0.5 hover=point", true, true),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state over = false\n  action point(inside: bool):\n    over = inside\n  view:\n    view width=40 height=40 {attrs}\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &config, true);
        assert_eq!(selected.native_hints, transform || hover, "{attrs}");
        let (_, links) = emit_links(&selected);
        let reads = |name: &str| links.contains(name) || common.iter().any(|s| s.contains(name));
        assert_eq!(
            (reads("transforms"), reads("SceneNativeEvent")),
            (transform, hover),
            "{attrs}"
        );
    }
}

#[test]
fn mac_scale_pivot_uses_the_native_transform_and_only_links_when_needed() {
    let config = MacosAppConfig::defaults_for("Cover");
    for (style, expected) in [
        (r#"scale=(small ? 0.5 : 1) transform-origin="0 0""#, true),
        ("scale=1", false),
        (r#"rotate="45deg""#, true),
        (r#"rotate="0deg""#, false),
        (r#"rotate="2turn""#, false),
        (r#"rotate="0 0 -1 90deg""#, true),
        (r#"rotate=(small ? "90deg" : "0deg")"#, true),
        (r#"rotate=(small ? "0.5turn" : "none")"#, true),
        (r#"scale=0.5"#, true),
        (r#"translate="10% 5%""#, true),
        (
            r#"background-color=(small ? "red" : "blue") transition="background-color 350ms ease""#,
            true,
        ),
        ("", false),
    ] {
        let source = format!("component App:\n  state small = true\n  view:\n    view width=180 height=120 {style}\n");
        let plan = contract::compile(&source).unwrap();
        let admission = exact_core_link::dynamic_images(exact_core_plan::StyleColumn::Web)
            .admit_appkit(&plan)
            .unwrap();
        assert!(
            admission.missing.is_empty(),
            "{style}: {:?}",
            admission.missing
        );
        for release in [false, true] {
            let selected = select_for_plan(&plan, &config, release);
            let (_, links) = emit_links(&selected);
            assert_eq!(links.contains("ExactSceneTransform"), expected, "{style}");
            if expected {
                assert!(selected.native_hints);
            }
        }
    }
    for rotate in [
        r#""x 45deg""#,
        r#"(small ? "1 0 0 45deg" : "0deg")"#,
        "angle",
    ] {
        let source = format!(
            "component App:\n  state small = true\n  state angle = \"45deg\"\n  view:\n    text \"Tilt\" rotate={rotate}\n"
        );
        let admission = exact_core_link::dynamic_images(exact_core_plan::StyleColumn::Web)
            .admit_appkit(&contract::compile(&source).unwrap())
            .unwrap();
        assert!(
            admission.missing.contains_key("value.style.rotate"),
            "{rotate}: {:?}",
            admission.missing
        );
    }
    // AppKit reads closed planar choices from the scene; the Android canvas keeps literals.
    let chevron = contract::compile(
        "component App:\n  state on = false\n  view:\n    view rotate=(on ? \"90deg\" : \"none\")\n",
    )
    .unwrap();
    let android = exact_core_link::dynamic(exact_core_plan::StyleColumn::Web)
        .admit_on(
            exact_core_plan::AdmissionHost::AndroidCanvas,
            &chevron,
            |_, _| {},
        )
        .unwrap();
    assert!(android.missing.contains_key("value.style.rotate"));
    let product = exact_core_link::emit_appkit(&chevron, false, false, true, true).unwrap();
    assert!(product.contains(".with_rotation::<true, false>()"));
}

#[test]
fn mac_mounts_select_their_own_transition_gate() {
    let config = MacosAppConfig::defaults_for("Cover");
    let source = r#"component App:
  state still = false
  view:
    view width=200 height=120 scale=0.5 transform-origin="0 0" transition=(still ? "none" : "scale 350ms ease")
"#;
    let plan = contract::compile(source).unwrap();
    let code = exact_core_link::emit_appkit(&plan, false, false, true, true).unwrap();
    assert!(code.contains("skip_transition(false)"));
    let layout = source
        .replace(
            "scale=0.5 transform-origin=\"0 0\" transition=",
            "-exact-layout-transition=",
        )
        .replace("scale 350ms ease", "-exact-spring(438.6, 41.9, 1)");
    let spring = contract::compile(&layout).unwrap();
    let code = exact_core_link::emit_appkit(&spring, false, false, true, true).unwrap();
    assert!(code.contains("skip_transition(true)"));
    let selection = select_for_plan(&spring, &config, true);
    assert!(selection.layout_transitions);
    let (_, links) = emit_links(&selection);
    assert!(links.contains("layout_timing"));
    let stepped =
        contract::compile(&layout.replace("-exact-spring(438.6, 41.9, 1)", "1s steps(3)")).unwrap();
    assert!(exact_core_link::emit_appkit(&stepped, false, false, true, true).is_err());
    let base = source.split(" transition=").next().unwrap();
    let immediate = contract::compile(base).unwrap();
    let off = contract::compile(&format!("{base} transition=\"none\"\n")).unwrap();
    let fixed = contract::compile(&format!("{base} -exact-layout-transition=\"none\"\n")).unwrap();
    for (p, enabled) in [
        (&plan, true),
        (&immediate, false),
        (&off, false),
        (&fixed, false),
    ] {
        let selection = select_for_plan(p, &config, true);
        assert!(!selection.layout_transitions);
        let (_, links) = emit_links(&selection);
        assert_eq!(links.contains("scale_timing"), enabled);
    }
    for bad in [
        "height 200ms ease",
        "scale 1s, height 250ms",
        "scale 1s steps(3)",
    ] {
        let plan = contract::compile(&source.replace("scale 350ms ease", bad)).unwrap();
        assert!(
            exact_core_link::emit_appkit(&plan, false, false, true, true).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn mac_layout_transition_selects_among_closed_durations() {
    let config = MacosAppConfig::defaults_for("Panel");
    let source = r#"component App:
  state ms = 0
  state label = "slow"
  view:
    view width=200 height=120 -exact-layout-transition=(ms > 0 ? (ms <= 100 ? "100ms ease-out" : ms <= 200 ? "200ms ease-out" : "400ms ease-out") : "none")
"#;
    let plan = contract::compile(source).unwrap();
    let code = exact_core_link::emit_appkit(&plan, false, false, true, true).unwrap();
    assert!(code.contains("skip_transition(true)"));
    for seconds in [0.1f32, 0.2, 0.4] {
        let op = format!("layout_duration({})", seconds.to_bits());
        assert!(code.contains(&op), "{op}");
    }
    let selection = select_for_plan(&plan, &config, true);
    assert!(selection.layout_transitions);
    let (_, links) = emit_links(&selection);
    assert!(links.contains("layout_timing"));
    // Arms that differ in more than duration, or that the build cannot bound, stay refused.
    for bad in [
        "\"400ms linear\"",
        "\"400ms ease-out 20ms\"",
        "\"400ms steps(3)\"",
        "\"opacity 400ms ease-out\"",
        "label",
    ] {
        let source = source.replace("\"400ms ease-out\"", bad);
        let plan = contract::compile(&source).unwrap();
        assert!(
            exact_core_link::emit_appkit(&plan, false, false, true, true).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn sharing_requires_an_appkit_picker_only_when_used() {
    let app = tempfile::tempdir().unwrap();
    let plan = contract::compile(
        r##"component App:
  action sendPicture:
    share(title="Mountain", text="Look", url="https://example.org/", files=["#hero"])
  view:
    column:
      text "Photo" id="hero"
      button press=sendPicture:
        text "Send"
"##,
    )
    .unwrap();
    admit_plan(&plan, app.path(), false).unwrap();
    let plain = contract::compile("component App:\n  view:\n    text \"Hi\"\n").unwrap();
    exact_core_link::emit_uikit(&plan, true, true, true, true).unwrap();
    assert!(exact_core_link::emit_native(&plan, true, true, true, true)
        .unwrap_err()
        .contains("command.share"));
    let config = MacosAppConfig::defaults_for("Share");
    for release in [false, true] {
        for (plan, expected) in [(&plan, true), (&plain, false)] {
            let (_, swift) = emit_links(&select_for_plan(plan, &config, release));
            assert_eq!(swift.contains("NSSharingServicePicker"), expected);
        }
    }
}

#[test]
fn linear_background_uses_native_paint_and_refuses_unrepresented_stops() {
    let config = MacosAppConfig::defaults_for("Cards");
    for (css, accepted, selected) in [
        ("linear-gradient(to top, rgba(0,0,0,0.8) 0%, transparent 50%)", true,true),
        ("linear-gradient(30deg, light-dark(red, blue), white, black)",true,true),
        ("none",true,false),
        ("linear-gradient(red 5px, green)",false,false),
        ("linear-gradient(red,blue,red,blue,red,blue,red,blue,red,blue,red,blue,red,blue,red,blue,red,blue)",false,false),
        ("radial-gradient(red, green)",false,false),
        ("linear-gradient(red, green), linear-gradient(red, blue)",false,false),
    ] {
        let source = format!("component App:\n  view:\n    view width=120 height=60 background-image=\"{css}\"\n");
        let plan = contract::compile(&source).unwrap();
        let report = exact_core_link::dynamic_images(exact_core_plan::StyleColumn::Web).admit_appkit(&plan).unwrap();
        assert_eq!(report.missing.is_empty(),accepted,"{css}: {:?}",report.missing);
        if !accepted { continue; }
        for release in [false,true] {
            let features = select_for_plan(&plan,&config,release);
            let (_,links) = emit_links(&features);
            assert_eq!(links.contains("CAGradientLayer"),selected,"{css}");
            if selected { assert!(features.native_hints); }
        }
    }
}

#[test]
fn selectable_paragraph_only_links_the_native_reader_when_needed() {
    let config = MacosAppConfig::defaults_for("Reader");
    for (view, on) in [
        ("text \"Read\" user-select=\"none\"", false),
        ("text \"Read\" user-select=\"text\"", true),
        ("text \"Read\" tabindex=0 user-select=\"none\"", false),
        (
            "column user-select=\"none\":\n      button:\n        text \"Go\"",
            false,
        ),
    ] {
        let source = format!("component App:\n  view:\n    {view}\n");
        let plan = contract::compile(&source).unwrap();
        let report = exact_core_link::DYNAMIC.admit_appkit(&plan).unwrap();
        assert!(report.missing.is_empty(), "{view}: {:?}", report.missing);
        for release in [false, true] {
            let features = select_for_plan(&plan, &config, release);
            let (_, links) = emit_links(&features);
            assert_eq!(
                links.contains("class MacParagraph: NSTextView"),
                on,
                "{view}"
            );
            assert_eq!(links.contains("text.enabledTextCheckingTypes = 0"), on);
            assert_eq!(links.contains("content.textStorage = NSTextStorage("), on);
            if on {
                assert!(features.native_hints);
            }
        }
    }
}

#[test]
fn mac_inline_runs_link_for_text_containers_and_markdown_readers() {
    let config = MacosAppConfig::defaults_for("Inline");
    for (view, expected) in [
        ("column:\n      text \"A\"\n      text \"B\"", false),
        ("text:\n      text \"A\"\n      text \"B\"", true),
        (r#"text "A" href="https://example.test/""#, false),
        (
            "text:\n      text \"A\" href=\"https://example.test/\"\n      text \"B\"",
            true,
        ),
        (r#"text "**Updated**" markup="markdown""#, true),
        (r#"text "Today" markup="none""#, false),
    ] {
        let plan = contract::compile(&format!("component App:\n  view:\n    {view}\n")).unwrap();
        for release in [false, true] {
            let features = select_for_plan(&plan, &config, release);
            assert_eq!(features.inline_paragraphs, expected);
            let reader = view.contains("markdown");
            assert_eq!(features.archive_plan.mac_markdown, reader);
            if reader {
                assert!(features.native_hints && features.font_families && !features.no_std);
            }
            let (_, links) = emit_links(&features);
            assert_eq!(
                links.contains(include_str!("../swift/MarkdownRuns.swift")),
                reader
            );
            assert_eq!(
                links.contains(include_str!("../swift/InlineLinks.swift")),
                expected && view.contains("href="),
                "{view}"
            );
            assert_eq!(
                links.contains(include_str!("../swift/InlineRuns.swift")),
                expected
            );
        }
    }
}

#[test]
fn image_results_link_only_the_events_the_image_reads() {
    let config =
        MacosAppConfig::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/select")).unwrap();
    for handlers in [
        "",
        "load=loaded",
        "error=failed",
        "load=loaded error=failed",
    ] {
        let source = format!(
            r#"component App:
  state status = ""
  action loaded:
    status = "loaded"
  action failed(message: string):
    status = message
  view:
    column:
      image "assets/sample.png" {handlers}
      text status
"#
        );
        let plan = contract::compile(source.trim_end()).unwrap();
        for release in [true, false] {
            let selected = select_for_plan(&plan, &config, release);
            let (_, swift) = emit_links(&selected);
            assert_eq!(swift.contains("class ImageLoadHost"), !handlers.is_empty());
            assert_eq!(swift.contains("event: .load)"), handlers.contains("load="));
            assert_eq!(
                swift.contains("event: .imageerror)"),
                handlers.contains("error=")
            );
            if !handlers.is_empty() {
                assert!(selected.native_hints && selected.captured.unwrap().shown);
            }
        }
    }
}

#[test]
fn seeded_bound_vector_shapes_select_bound_path_only_when_used() {
    let vectors = include_str!("../swift/Vectors.swift");
    assert!(vectors.contains("guard key != drawing else { return }"));
    let outline = vectors
        .split_once("func setOutline(")
        .unwrap()
        .1
        .split("func setPath(")
        .next()
        .unwrap();
    assert!(outline.contains("bindings[node, default: BoundShape()].path = path"));
    assert!(outline.contains("(shapeLayers[node] as? CAShapeLayer)?.path = path"));
    let path = vectors.split_once("func setPath(").unwrap().1;
    assert!(path
        .split("func setRadius(")
        .next()
        .unwrap()
        .contains("setOutline(node, CGMutablePath())"));
    let cfg = MacosAppConfig::defaults_for("Icons");
    let dir = tempfile::tempdir().unwrap();

    let owned = contract::compile(include_str!("bound_vectors.contract")).unwrap();
    let mapped = exact_plan::input::PlanInput::decode_mapped::<{ exact_plan::table_id::ALL_MASK }>(
        owned.encode().leak(),
    )
    .unwrap();
    let bound_plan = mapped.plan();
    assert_eq!(
        exact_vector::bake_uikit(bound_plan).unwrap(),
        exact_vector::bake_uikit(&owned).unwrap()
    );
    admit_plan(bound_plan, dir.path(), false).unwrap();
    for release in [false, true] {
        let (selected, args) =
            exact_macos::build::preview_recipe_args(bound_plan, &cfg, release).unwrap();
        assert!(selected.vectors);
        assert!(selected.archive_plan.bound_path);
        assert!(
            args.iter().any(|a| a.contains("exact_bound_path")),
            "bound vector path must enable --cfg exact_bound_path: {args:?}"
        );
        let emit = if release {
            exact_core_link::emit_appkit
        } else {
            exact_core_link::emit_appkit_development
        };
        emit(
            bound_plan,
            selected.archive_plan.images,
            selected.archive_plan.tier2,
            selected.native_hints,
            selected.scene_admission,
        )
        .unwrap();
        let (_, links) = emit_links(&selected);
        assert!(links.contains("SceneTable.vectorpaint.rawValue"));
        assert!(links.contains("val.stroke_width"));
        assert!(links.contains("val.stroke_opacity"));
        assert!(links.contains("val.radius"));
    }
    assert!(exact_vector::bake_android(bound_plan).is_err());
    assert!(exact_vector::bake(bound_plan).is_err());

    let static_plan = contract::compile(
        r#"component App:
  view:
    svg width=24 height=24 viewBox="0 0 24 24":
      path d="M0 0 L24 24" stroke-width=2 stroke="currentColor" fill="none"
"#,
    )
    .unwrap();
    let (sel_static, args_static) =
        exact_macos::build::preview_recipe_args(&static_plan, &cfg, true).unwrap();
    assert!(sel_static.vectors);
    let (_, links) = emit_links(&sel_static);
    assert!(!links.contains("SceneTable.vectorpaint.rawValue"));
    assert!(!links.contains("val.radius"));
    assert!(!sel_static.archive_plan.bound_path);
    assert!(
        !args_static.iter().any(|a| a.contains("exact_bound_path")),
        "static svg must not pass exact_bound_path: {args_static:?}"
    );
    assert_eq!(
        exact_vector::bake_uikit(&static_plan).unwrap(),
        exact_vector::bake(&static_plan).unwrap()
    );

    let metric_plan = contract::compile(
        r#"component App:
  state w = 2
  state rad = 5
  view:
    svg width=24 height=24 viewBox="0 0 24 24":
      circle cx=12 cy=12 r=rad stroke-width=w stroke="currentColor" fill="none"
"#,
    )
    .unwrap();
    let (sel_metric, args_metric) =
        exact_macos::build::preview_recipe_args(&metric_plan, &cfg, true).unwrap();
    assert!(sel_metric.vectors);
    let (_, links) = emit_links(&sel_metric);
    assert!(!links.contains("SceneTable.vectorpaint.rawValue"));
    assert!(links.contains("val.radius"));
    assert!(!sel_metric.archive_plan.bound_path);
    assert!(!args_metric.iter().any(|a| a.contains("exact_bound_path")));
    assert!(exact_vector::bake_uikit(&metric_plan).is_ok());
    exact_core_link::emit_appkit(
        &metric_plan,
        sel_metric.archive_plan.images,
        sel_metric.archive_plan.tier2,
        sel_metric.native_hints,
        sel_metric.scene_admission,
    )
    .unwrap();

    let hello = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    let sel_hello = select_for_plan(&hello, &cfg, true);
    assert!(!sel_hello.vectors && !sel_hello.archive_plan.bound_path);
    let (_, links_hello) = emit_links(&sel_hello);
    assert!(!links_hello.contains("SceneTable.vectorpaint"));
}

#[test]
fn seeded_appkit_sheet_check_and_build_agree_on_every_branch() {
    let app = tempfile::tempdir().unwrap();
    let config = MacosAppConfig::defaults_for("Sheets");
    let plan = contract::compile(include_str!("mail/fullscreen.contract")).unwrap();
    let check = |plan: &exact_plan::Plan, expected: bool| {
        let report = exact_core_link::dynamic_images(exact_core_plan::StyleColumn::Web)
            .admit_appkit(plan)
            .unwrap();
        assert_eq!(report.missing.is_empty(), expected, "{:?}", report.missing);
        let result = admit_plan(plan, app.path(), false);
        assert_eq!(result.is_ok(), expected, "{result:?}");
        for release in [false, true] {
            let selected = select_for_plan(plan, &config, release);
            assert!(selected.dialogs && selected.native_hints);
            let emit = if release {
                exact_core_link::emit_appkit
            } else {
                exact_core_link::emit_appkit_development
            };
            let result = emit(
                plan,
                selected.archive_plan.images,
                selected.archive_plan.tier2,
                selected.native_hints,
                selected.scene_admission,
            );
            assert_eq!(result.is_ok(), expected, "{:?}", result.err());
        }
    };
    check(&plan, true);
    for (valid, invalid) in [("75% large", "101%"), ("visible", "shown")] {
        let mut bad = plan.clone();
        let index = bad.strings.iter().position(|s| s == valid).unwrap();
        bad.strings.set(index, invalid);
        check(&bad, false);
    }
    let hello = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    let selected = select_for_plan(&hello, &config, true);
    assert!(!selected.dialogs);
    let (_, swift) = emit_links(&selected);
    assert!(!swift.contains("dialogAttributes("));
    assert!(!swift.contains("MacSheetHeight"));
}

#[test]
fn wall_clock_follows_the_resource_even_without_a_timer() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/select");
    let config = MacosAppConfig::load(&app).unwrap();
    for source in [
        "component App:\n  resource wall = exactTime()\n  view:\n    text wall.timeZone\n",
        "component App:\n  view:\n    text \"Hello\"\n",
    ] {
        let plan = contract::compile(source).unwrap();
        admit_plan(&plan, &app, false).unwrap();
        for release in [true, false] {
            let mut selected = select_for_plan(&plan, &config, release);
            let enabled = !plan.resources.is_empty();
            let (header, links) = emit_links(&selected);
            assert_eq!(selected.archive_plan.wall_clock, enabled);
            assert_eq!(header.contains("exact_session_refresh_wall_clock"), enabled);
            for event in [
                "didWakeNotification",
                "NSSystemTimeZoneDidChange",
                "NSSystemClockDidChange",
            ] {
                assert_eq!(links.contains(event), enabled);
            }
            assert_eq!(links.contains("observeWallClock(host)"), enabled);
            for path in [None, Some("links.rs")] {
                let recipe = exact_apple_tool::build::core_archive_recipe(
                    "target",
                    &selected.archive_plan,
                    path,
                )
                .unwrap();
                assert_eq!(
                    recipe.iter().any(|a| a.contains("exact_wall_clock")),
                    enabled
                );
            }
            selected.worker_engine = true;
            let (header, _) = emit_links(&selected);
            assert_eq!(header.contains("exact_worker_refresh_wall_clock"), enabled);
            assert!(!header.contains("exact_session_refresh_wall_clock"));
            selected.worker_engine = false;
            selected.origin = true;
            let (header, _) = emit_links(&selected);
            assert_eq!(
                header.contains("exact_origin_view_refresh_wall_clock"),
                enabled
            );
            assert!(!header.contains("exact_session_refresh_wall_clock"));
        }
    }
}
