use super::*;

#[test]
fn seeded_manifest_id_survives_directory_changes_and_rejects_invalid_names() {
    let action = BuildAction::LinkSimulatorApp;
    assert!(Selected::of(&action).is_core());
    let manifest = |id: &str| contract::Manifest {
        id: id.into(),
        json: serde_json::json!({"app":{"id":id}}),
        ..Default::default()
    };
    for id in ["notes", "org.example_bad", "org..notes"] {
        assert!(
            publication::manifest_id(&action, &manifest(id)).is_err(),
            "{id}"
        );
    }
    let app = manifest("org.example.notes");
    for directory in ["checkout", "copy"] {
        let recipe = (directory, "-core", "release");
        let id = publication::manifest_id(&action, &app).unwrap();
        let name = publication::identifier(id, recipe, None, None);
        assert_eq!(name, "org.example.notes");
        let isolated = publication::manifest_id(&BuildAction::LinkOwn(Own::Core), &app).unwrap();
        assert_eq!(
            publication::identifier(isolated, recipe, None, None),
            format!("org.exact.skeleton.{directory}-core.release")
        );
    }
}

#[test]
fn core_products_admit_session_transport_shown_and_inputs_and_refuse_companions() {
    for development in [false, true] {
        for catalogue in [
            "rust",
            "rust-typography",
            "rust-native",
            "rust-admission",
            "rust-vectors",
            "rust-vectors-typography",
            "rust-vectors-native",
            "rust-vectors-admission",
            "rust-vectors-images",
            "rust-vectors-native-images",
        ] {
            for piece in ["session", "transport", "shown", "inputs"] {
                assert!(
                    admit(development, catalogue, piece).is_ok(),
                    "development={development} catalogue={catalogue} piece={piece}"
                );
            }
        }
    }
    for (development, catalogue, piece, lacks) in [
        (false, "rust-vectors", "vectors", "vectors archive"),
        (false, "rust", "images", "images archive"),
        (false, "rust", "images_shown", "images_shown archive"),
        (false, "rust-unknown", "session", "rust-unknown"),
    ] {
        let refusal = admit(development, catalogue, piece).unwrap_err();
        assert!(format!("{refusal:?}").contains(lacks), "{refusal:?}");
    }
    let hello = recipe(
        "out",
        "aarch64-apple-ios",
        false,
        "rust",
        "session",
        false,
        false,
        Some("links.rs"),
    );
    assert!(hello.iter().any(|a| a.contains(NO_STD)), "{hello:?}");
    let own = Selected::of(&BuildAction::LinkOwn(Own::Core));
    let identified = own.ios_plan(false, ("rust", "aarch64-apple-ios", "session"), true);
    let args = core_archive_recipe("out", &identified, Some("links.rs")).unwrap();
    assert!(!args.iter().any(|a| a.contains(NO_STD)), "{args:?}");
    let notes = recipe(
        "out",
        "aarch64-apple-ios",
        false,
        "rust",
        "shown",
        false,
        false,
        Some("links.rs"),
    );
    assert!(notes.iter().any(|a| a.contains(SELECTS)), "{notes:?}");
    assert!(!notes.iter().any(|a| a.contains(NO_STD)), "{notes:?}");
    assert!(notes.iter().any(|a| a == "exact-apple-shown"), "{notes:?}");
    let imaged = recipe(
        "out",
        "aarch64-apple-ios",
        false,
        "rust-native",
        "inputs",
        true,
        false,
        Some("links.rs"),
    );
    assert!(
        imaged
            .iter()
            .any(|a| a.contains("exact_native") && a.contains("exact_canvas_images")),
        "{imaged:?}"
    );
    let tier2 = recipe(
        "out",
        "aarch64-apple-ios",
        false,
        "rust-typography",
        "shown",
        false,
        true,
        Some("links.rs"),
    );
    assert!(
        tier2.iter().any(|a| a == "exact-apple-session/tier2-text"),
        "{tier2:?}"
    );
    assert!(
        !tier2.iter().any(|a| a.contains("tier2-stress-lab")),
        "auto-promoted Tier-2 recipe must not enable tier2-stress-lab: {tier2:?}"
    );
    assert!(tier2.iter().any(|a| a.contains(TIER2_TEXT)), "{tier2:?}");
    assert!(!tier2.iter().any(|a| a.contains(NO_STD)), "{tier2:?}");

    let stress = recipe_with_options(
        "out",
        "aarch64-apple-ios",
        false,
        "rust-typography",
        "session",
        false,
        false,
        true,
        false,
        false,
        true,
        Some("links.rs"),
    );
    assert!(
        stress.iter().any(|a| a == "tier2-stress-lab"),
        "explicit Tier-2 Stress Lab must enable tier2-stress-lab: {stress:?}"
    );
    let stress_shown = recipe_with_options(
        "out",
        "aarch64-apple-ios",
        false,
        "rust-typography",
        "shown",
        false,
        false,
        true,
        false,
        false,
        true,
        Some("links.rs"),
    );
    assert!(
        stress_shown
            .iter()
            .any(|a| a == "exact-apple-session/tier2-stress-lab"),
        "{stress_shown:?}"
    );

    let vec_tier2 = recipe_with_options(
        "out",
        "aarch64-apple-ios",
        false,
        "rust-vectors-native",
        "session",
        false,
        false,
        true,
        false,
        false,
        false,
        Some("links.rs"),
    );
    assert!(
        vec_tier2.iter().any(|a| {
            a.contains("exact_vectors")
                && a.contains("exact_native")
                && a.contains(TIER2_TEXT)
                && !a.contains("exact_vector_images")
        }),
        "{vec_tier2:?}"
    );

    let vec_img_tier2 = recipe_with_options(
        "out",
        "aarch64-apple-ios",
        false,
        "rust-vectors-admission-images",
        "shown",
        true,
        false,
        true,
        false,
        false,
        false,
        Some("links.rs"),
    );
    assert!(
        vec_img_tier2.iter().any(|a| {
            a.contains("exact_vectors")
                && a.contains("exact_vector_images")
                && a.contains("exact_canvas_images")
                && a.contains("exact_scene_admission")
                && a.contains(TIER2_TEXT)
        }),
        "{vec_img_tier2:?}"
    );
}

#[test]
fn auto_promoted_tier2_omits_stress_lab_while_explicit_tier2_includes_it() {
    let mut promoted = Selected::of(&BuildAction::LinkOwn(Own::Core));
    assert!(promoted.promote_tier2());
    let explicit = Selected::of(&BuildAction::LinkOwn(Own::Tier2));
    let plan = contract::compile_path(&root().join("apps/hello/app.contract")).unwrap();
    for (mut product, stress_lab) in [(promoted, false), (explicit, true)] {
        assert!(product.is_tier2());
        assert_eq!(product.has_tier2_stress_lab(), stress_lab);
        let (mut header, mut registry) = (String::new(), String::new());
        product
            .register(
                &plan,
                None,
                false,
                false,
                false,
                false,
                &mut header,
                &mut registry,
            )
            .unwrap();
        assert!(header.contains("exact_session_font_ref"));
        assert_eq!(header.contains("exact_session_stress_prepare"), stress_lab);
    }
}

#[test]
fn core_image_shims_wire_real_image_sizes_entry_for_plain_and_captured_sessions() {
    let plan = contract::compile_path(&root().join("apps/hello/app.contract")).unwrap();
    for own in [Own::Core, Own::Tier2, Own::DynamicCore] {
        let mut selected = Selected::of(&BuildAction::LinkOwn(own));
        let (mut header, mut registry) = (String::new(), String::new());
        selected
            .register(
                &plan,
                None,
                false,
                true,
                false,
                false,
                &mut header,
                &mut registry,
            )
            .unwrap();
        assert!(registry.contains("exact_images_snapshot_source"));
        assert!(
            !registry.contains("func exact_images_sizes("),
            "CORE_IMAGE_SHIMS must not stub exact_images_sizes as a no-op closure"
        );

        let (mut plain_h, mut plain_r) = (header.clone(), registry.clone());
        selected.emit_image_sizes(true, None, false, &mut plain_h, &mut plain_r);
        assert!(plain_h.contains("bool exact_session_image_sizes("));
        assert!(plain_r.contains("let exact_images_sizes = exact_session_image_sizes\n"));

        let (mut cap_h, mut cap_r) = (header.clone(), registry.clone());
        let captured = Some(captured_inputs::CapturedInputs {
            clock: true,
            shown: true,
        });
        selected.emit_image_sizes(true, captured, false, &mut cap_h, &mut cap_r);
        assert!(cap_h.contains("bool exact_clock_shown_image_sizes("));
        assert!(cap_r.contains("let exact_images_sizes = exact_clock_shown_image_sizes\n"));

        let (mut worker_h, mut worker_r) = (header.clone(), registry.clone());
        selected.emit_image_sizes(true, captured, true, &mut worker_h, &mut worker_r);
        assert!(worker_h.contains("bool exact_worker_image_sizes("));
        assert!(worker_r.contains("let exact_images_sizes = exact_worker_image_sizes\n"));

        let (mut no_img_h, mut no_img_r) = (String::new(), String::new());
        selected.emit_image_sizes(false, captured, false, &mut no_img_h, &mut no_img_r);
        assert!(no_img_h.is_empty() && no_img_r.is_empty());
    }
}

#[test]
fn dynamic_recipe_is_isolated_from_per_app_core_products() {
    let hello = recipe(
        "out",
        "aarch64-apple-ios",
        false,
        "rust",
        "session",
        false,
        false,
        Some("links.rs"),
    );
    let notes = recipe(
        "out",
        "aarch64-apple-ios",
        false,
        "rust",
        "shown",
        false,
        false,
        Some("links.rs"),
    );
    assert!(!hello.iter().any(|a| a.contains(DYNAMIC)), "{hello:?}");
    assert!(!notes.iter().any(|a| a.contains(DYNAMIC)), "{notes:?}");
    let dev = dynamic_recipe("out", "aarch64-apple-ios", "rust-typography", "inputs", &[]);
    assert!(dev.iter().any(|a| a.contains(SELECTS)), "{dev:?}");
    assert!(dev.iter().any(|a| a.contains(DYNAMIC)), "{dev:?}");
    assert!(
        dev.iter().any(|a| a.contains("exact_typography")),
        "{dev:?}"
    );
    assert!(!dev.iter().any(|a| a.contains(NO_STD)), "{dev:?}");
    assert!(dev.iter().any(|a| a == "exact-apple-inputs"), "{dev:?}");
    let dev_img = dynamic_recipe(
        "out",
        "aarch64-apple-ios",
        "rust-vectors-admission-images",
        "inputs",
        &[],
    );
    let flags = dev_img
        .iter()
        .find(|arg| arg.starts_with("build.rustflags="))
        .unwrap();
    for cfg in [
        "exact_typography",
        "exact_native",
        "exact_scene_admission",
        "exact_vectors",
        "exact_vector_images",
        "exact_canvas_images",
        "exact_bound_path",
        "exact_file_input",
        "exact_arrangement",
        "exact_date_input",
        "exact_wall_clock",
    ] {
        assert_eq!(flags.matches(&format!("'{cfg}'")).count(), 1, "{flags}");
        assert!(flags.contains(&format!("'--cfg','{cfg}'")), "{flags}");
    }
    let mac = dynamic_recipe(
        "out",
        "aarch64-apple-darwin",
        "rust-vectors-admission-images",
        "inputs",
        &["exact_host_appkit"],
    );
    assert!(
        !mac.iter()
            .any(|arg| arg.contains("exact_file_input") || arg.contains("exact_bound_path")),
        "{mac:?}"
    );
}

/// The reference app links no engine, so neither build of the pair exists for it.
#[test]
fn the_reference_app_has_no_engine_to_choose() {
    for (build, named) in [
        (build_core as fn(Options) -> Result<Product>, "core"),
        (build_core_seed, "core-seed"),
    ] {
        let refusal = build(Options {
            simulator: false,
            development: false,
            reference: true,
        })
        .map(|product| product.identifier)
        .unwrap_err();
        let refusal = format!("{refusal:?}");
        assert!(
            refusal.contains("reference") && refusal.contains(named),
            "{refusal}"
        );
    }
}

#[test]
fn the_archive_is_the_one_cargo_reports_for_the_session() {
    let artifact = |name: &str, file: &str| {
        serde_json::json!({"reason": "compiler-artifact", "target": {"name": name},
            "filenames": [file]})
        .to_string()
    };
    let messages = [
        artifact("exact_kernel", "/t/libexact_kernel.rlib"),
        "not a message".to_owned(),
        artifact("exact_apple_session", "/t/libexact_apple_session.rlib"),
        artifact("exact_apple_session", "/t/libexact_apple_session.a"),
    ]
    .join("\n");
    let archive = artifact_archive(&messages, "exact_apple_session").unwrap();
    assert_eq!(archive, Path::new("/t/libexact_apple_session.a"));
    assert_eq!(
        artifact_archive(
            &artifact("exact_kernel", "/t/libexact_kernel.a"),
            "exact_apple_session"
        ),
        None
    );
}

#[test]
fn only_a_core_product_trades_its_registry_for_generated_links() {
    let source = root().join("apps/hello/app.contract");
    let plan = contract::compile_path_mapped(&source).unwrap().0;
    for own in [None, Some(Own::Seed), Some(Own::Core)] {
        let (mut header, mut registry) = ("header".to_owned(), "registry".to_owned());
        let mut selected = Selected::of(&own.map_or(BuildAction::Link, BuildAction::LinkOwn));
        selected
            .register(
                &plan,
                None,
                false,
                false,
                false,
                false,
                &mut header,
                &mut registry,
            )
            .unwrap();
        let core = own == Some(Own::Core);
        assert_eq!(selected.links.is_some(), core, "{}", selected.suffix());
        assert_eq!(selected.is_some(), own.is_some());
        assert_eq!(header.is_empty(), core);
        assert_eq!(registry.contains("exact_links_"), false);
        assert_eq!(registry.contains(OPENS), core);
    }
}

/// The core product's archive is its product's alone (LLP 1190 C8): neither publisher
/// of prebuilt archives has a recipe with its cfg or its directory, so its flag
/// multiplies nothing they build. The two SDK catalogues declare fifty archives each
/// and the resident host four, as before. The seed is the product's own recipe.
#[test]
fn neither_publisher_of_prebuilt_archives_builds_the_core_product() {
    let names = |recipe: &[String]| {
        recipe
            .iter()
            .any(|arg| arg.contains(SELECTS) || arg.contains(NO_STD) || arg.contains(DIRECTORY))
    };
    let own = "target/skelios/device-hello-core-release/rust-core";
    assert!(names(&recipe(
        own,
        "aarch64-apple-ios",
        false,
        "rust",
        "session",
        false,
        false,
        Some("links.rs")
    )));
    assert!(names(&recipe(
        own,
        "aarch64-apple-ios",
        false,
        "rust",
        "session",
        false,
        false,
        None
    )));
    for simulator in [true, false] {
        let catalogue = archive_recipes(simulator);
        assert_eq!(catalogue.len(), 50);
        assert_eq!(catalogue.iter().find(|recipe| names(recipe)), None);
    }
    let resident = [
        ResidentKind::Core,
        ResidentKind::Calls,
        ResidentKind::Canvas,
        ResidentKind::CanvasCalls,
    ];
    for kind in resident {
        let recipe = prebuilt::Recipe::new(kind);
        for measure in [false, true] {
            let flags = [recipe.rust_flags(measure), recipe.archive().to_owned()];
            assert!(!names(&flags), "{flags:?}");
        }
    }
}

/// A product without an archive of its own links the catalogue's, where it always was.
#[test]
fn every_other_product_links_the_catalogue_archive() {
    let selected = Selected::of(&BuildAction::Link);
    assert_eq!((selected.is_some(), selected.suffix()), (false, ""));
    let options = Options {
        simulator: false,
        development: true,
        reference: false,
    };
    let archive = selected
        .archive(
            Path::new("/out"),
            options,
            Path::new("/catalogue"),
            ("rust-typography", "aarch64-apple-ios", "transport"),
            false,
        )
        .unwrap();
    assert_eq!(
        archive,
        Path::new(
            "/catalogue/rust-typography/aarch64-apple-ios/release/libexact_apple_transport.a"
        )
    );
    let own = Selected::of(&BuildAction::LinkOwn(Own::Seed));
    assert_eq!((own.is_some(), own.suffix()), (true, "-core-seed"));
}

/// The observed link is a product of its own beside the shipping one, and it alone is
/// observed and named on a device.
#[test]
fn only_the_observed_link_reports_a_mark() {
    let list = || plist("id", false);
    let marks = |selected: &Selected| {
        let mut sources = vec![];
        selected.mark(&mut sources);
        !sources.is_empty()
    };
    for (own, name) in [(Own::Core, "core"), (Own::Seed, "core-seed")] {
        let shipping = Selected::of(&BuildAction::LinkOwn(own));
        assert!(!shipping.observed());
        assert_eq!(shipping.suffix(), format!("-{name}"));
        assert_eq!(shipping.named(list()), list());
        assert!(!marks(&shipping));
        let observed = Selected::of(&BuildAction::LinkObserved(own));
        assert!(observed.observed() && observed.is_some());
        assert_eq!(observed.suffix(), format!("-{name}-observed"));
        assert!(marks(&observed));
        let named = observed.named(list());
        let key = format!("<key>ExactObserved</key><string>{name}</string></dict></plist>");
        assert!(named.contains(&key), "{named}");
    }
    let every_other = Selected::of(&BuildAction::Link);
    assert_eq!(every_other.named(list()), list());
    assert!(!marks(&every_other));
}

/// Worlds combined with gestures or Tier-2 keep `--cfg exact_apple_world` (never
/// bypassed to a non-world archive) and require `_exact_snapshot_admits_canvas` at
/// link time while non-canvas products emit zero canvas linker flags (`P9`).
#[test]
fn standalone_tier2_promotion_refuses_origin_and_canvas_instead_of_clobbering_links() {
    let build_rs = include_str!("../build.rs");
    assert!(
        build_rs.contains("if origin.is_some() || has_canvas {"),
        "standalone Tier-2 auto-promotion must gate out origin and canvas products"
    );
    assert!(
        build_rs.contains("products do not link Tier-2 text archives yet"),
        "origin and canvas Tier-2 plans must fail closed with an explicit refusal"
    );
}

#[test]
fn selection_ancestry_covers_compiled_once_component_uses_and_slots() {
    let source = r##"component App:
  state show = true
  action tap:
    show = !show
  view:
    column:
      button appearance="none" press=tap:
        Icon(label="a")
      button appearance="none" press=tap:
        Icon(label="b")
      button appearance="none" press=tap:
        Icon(label="c")
      box aria-hidden="true":
        Icon(label="d")
      box aria-hidden="true":
        Icon(label="e")
      column:
        FieldSlot():
          input value="" aria-label="Prompt"
      column:
        FieldSlot():
          input value="" aria-label="Prompt2"
      if show:
        svg viewBox="0 0 10 10" width="10" height="10":
          path d="M0 0 L10 10" stroke="#000" stroke-width=2

component Icon(label: string):
  derive caption = `${label}!`
  view:
    row:
      text caption
      image "https://example.com/icon.png" alt="icon"

component FieldSlot:
  slot
  view:
    column:
      box role="alertdialog":
        children
      box:
        children
"##;
    let plan = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
    assert!(!plan.component_defs.is_empty() && !plan.component_uses.is_empty());
    assert!(crate::selection::image_control_hit(&plan));
    assert!(crate::selection::accessibility_hidden(&plan));
    assert!(crate::selection::prompt_fields(&plan));
    let sites = crate::selection::vector_sites(&plan);
    assert!(plan.nodes.iter().enumerate().any(|(i, n)| {
        n.node_type == exact_schema::NodeType::SvgPath as u8 && sites.contains(&(i as u32))
    }));

    let slot_src = r#"component App:
  view:
    column:
      W0():
        input value="" aria-label="Prompt"
      W0():
        text "B"

component W0:
  slot
  view:
    column:
      W1():
        children
      W1():
        children

component W1:
  slot
  view:
    row:
      children
      children
"#;
    let slot_plan = contract::compile_at_tier(slot_src, contract::ComponentTier::Frames).unwrap();
    assert!(!slot_plan.component_slots.is_empty());
    let slot_parents: std::collections::BTreeSet<u32> = slot_plan
        .component_slots
        .iter()
        .filter_map(|sl| sl.parent.map(|p| p.0))
        .collect();
    assert!(slot_plan.nodes.iter().enumerate().any(|(i, n)| {
        n.node_type == exact_schema::NodeType::TextInput as u8
            && exact_apple_stamp::classify::ancestor_nodes(
                &slot_plan,
                Some(exact_plan::NodesId(i as u32)),
                None,
            )
            .into_iter()
            .any(|p| slot_parents.contains(&p.0))
    }));
}

#[test]
fn worlds_with_gestures_preserve_world_cfg_and_canvas_link_guard() {
    let world_gestures = recipe_with_options(
        "out",
        "aarch64-apple-ios",
        false,
        "rust-native",
        "inputs",
        false,
        true,
        false,
        true,
        false,
        false,
        Some("links.rs"),
    );
    assert!(
        world_gestures
            .iter()
            .any(|a| a.contains("exact_apple_world")),
        "{world_gestures:?}"
    );
    assert!(
        world_gestures
            .windows(2)
            .any(|w| w[0] == "--features" && w[1] == "exact-apple-session/gestures"),
        "{world_gestures:?}"
    );
    assert!(!world_gestures.iter().any(|a| a.contains(NO_STD)));

    let world_tier2_gestures = recipe_with_options(
        "out",
        "aarch64-apple-ios",
        false,
        "rust-native",
        "session",
        false,
        true,
        true,
        true,
        false,
        false,
        Some("links.rs"),
    );
    assert!(
        world_tier2_gestures
            .iter()
            .any(|a| a.contains("exact_apple_world") && a.contains(TIER2_TEXT)),
        "{world_tier2_gestures:?}"
    );
    assert!(
        world_tier2_gestures
            .windows(2)
            .any(|w| w[0] == "--features" && w[1] == "tier2-text,gestures"),
        "{world_tier2_gestures:?}"
    );

    let mut hello_args = Vec::new();
    Selected::of(&BuildAction::Link).link_frameworks(false, true, &mut hello_args);
    assert!(
        !hello_args.iter().any(|a| a.contains("admits_canvas")),
        "{hello_args:?}"
    );

    let mut world_sel = Selected::of(&BuildAction::Link);
    world_sel.set_worlds(true);
    let mut world_args = Vec::new();
    world_sel.link_frameworks(false, true, &mut world_args);
    assert!(
        world_args
            .windows(2)
            .any(|w| w[0] == "-u" && w[1] == "_exact_snapshot_admits_canvas")
            || world_args
                .windows(4)
                .any(|w| w[1] == "-u" && w[3] == "_exact_snapshot_admits_canvas"),
        "{world_args:?}"
    );

    // Seeded (W1): a Canvas/World executable missing `exact_snapshot_admits_canvas`
    // must fail verification, and a non-canvas executable carrying it must fail too.
    let seeded_missing = publication::verify_executable_markers(
        &crate::selection::SymbolIndex::parse("T _exact_snapshot_create\n").unwrap(),
        b"",
        publication::MarkerExpectations {
            flavor: "release",
            platform: "device",
            development: false,
            reference: false,
            resident: false,
            launch_marks: false,
            notes_checks: false,
            observed: false,
            own_observed: false,
            admits_canvas: true,
            sites_symbol: "exact_session_development_sites",
        },
    );
    assert!(
        seeded_missing
            .unwrap_err()
            .to_string()
            .contains("exact_snapshot_admits_canvas"),
        "seeded non-canvas archive for a world build must be refused"
    );
    let seeded_leaked = publication::verify_executable_markers(
        &crate::selection::SymbolIndex::parse("T _exact_snapshot_admits_canvas\n").unwrap(),
        b"",
        publication::MarkerExpectations {
            flavor: "release",
            platform: "device",
            development: false,
            reference: false,
            resident: false,
            launch_marks: false,
            notes_checks: false,
            observed: false,
            own_observed: false,
            admits_canvas: false,
            sites_symbol: "exact_session_development_sites",
        },
    );
    assert!(
        seeded_leaked
            .unwrap_err()
            .to_string()
            .contains("exact_snapshot_admits_canvas"),
        "non-canvas build must not carry exact_snapshot_admits_canvas"
    );
}

#[test]
fn unchanged_core_links_keep_cargos_input_timestamp() {
    let dir = tempfile::tempdir().unwrap();
    let generate = |source| core_links(dir.path(), source).unwrap();
    let path = generate("first");
    let file = fs::File::options().write(true).open(&path).unwrap();
    let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    file.set_modified(stamp).unwrap();
    generate("first");
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), stamp);
    generate("other");
    assert_eq!(fs::read_to_string(path).unwrap(), "other");
}

fn registered(plan: &exact_plan::Plan, own: Own, hints: bool, header: &mut String) -> Selected {
    let mut product = Selected::of(&BuildAction::LinkOwn(own));
    product
        .register(
            plan,
            None,
            false,
            false,
            hints,
            false,
            header,
            &mut String::new(),
        )
        .unwrap();
    product
}

fn registered_links(plan: &exact_plan::Plan, own: Own) -> String {
    registered(plan, own, false, &mut String::new())
        .links
        .unwrap()
}

#[test]
fn markdown_menu_survives_core_registration() {
    let plan = contract::compile(
        "component App\n  state body = \"\"\n  view\n    textarea bind=body markup=\"markdown\" aria-label=\"Note\"\n",
    ).unwrap();
    for product in [Own::Core, Own::Tier2, Own::DynamicCore] {
        let mut header = String::from("catalogue");
        registered(&plan, product, true, &mut header);
        swift_hooks::link_markdown(
            crate::selection::markdown_editor(&plan),
            &mut Vec::new(),
            &mut header,
        );
        assert!(!header.contains("catalogue"));
        for name in ["exact_mac_markdown(", "exact_mac_markdown_free("] {
            assert_eq!(header.matches(name).count(), 1, "{name} in {header}");
        }
    }
}

#[test]
fn only_nested_text_selects_paragraph_presentation() {
    for (source, nested) in [
        ("    text \"Hello\"", false),
        ("    column:\n      text \"One\"\n      text \"Two\"", false),
        ("    text:\n      text \"One\"\n      text \"Two\"", true),
    ] {
        let plan = contract::compile(&format!("component App:\n  view:\n{source}\n")).unwrap();
        assert_eq!(
            crate::selection::inline_paragraphs(&plan),
            nested,
            "{source}"
        );
    }
}

#[test]
fn ios_products_bake_appearance_pairs_and_preserve_transparent_ink() {
    let source = r#"component App:
  view:
    column:
      text "Continent" color="-exact-secondary-label"
      text "Invisible" color="transparent"
"#;
    let plan = contract::compile(source).unwrap();
    let zero = contract::compile(&source.replace("transparent", "#00000000")).unwrap();
    crate::admit_ios_plan(&plan, &root().join("apps/hello"), false).unwrap();
    let pair = format!("ColorPair({:?})", [0x3c3c4399_u32, 0xebebf599]);
    for own in [Own::Core, Own::Tier2] {
        let links = registered_links(&plan, own);
        assert!(links
            .lines()
            .any(|arm| arm.contains("\"-exact-secondary-label\"") && arm.contains(&pair)));
        assert_eq!(links, registered_links(&zero, own));
    }
}

#[test]
fn ios_hello_links_are_byte_identical_without_semantic_colours() {
    let plan = contract::compile_path(&root().join("apps/hello/app.contract")).unwrap();
    let reference = exact_core_link::emit_native(&plan, false, false, false, false).unwrap();
    assert_eq!(registered_links(&plan, Own::Core), reference);
}

#[test]
fn a_window_listener_selects_a_shown_key_session_without_fields() {
    for (event, expect) in [
        ("", false),
        ("keydown=read", true),
        ("keycapture=read", true),
    ] {
        let source = format!(
            "component App:\n  state last = \"\"\n  action read(k: string):\n    last = k\n  view:\n    column {event}:\n      text \"Page\"\n"
        );
        let app = contract::compile(&source).unwrap();
        let hints = crate::selection::native_hints(&app);
        let shown = crate::build::captured_inputs::CapturedInputs::for_plan(
            &app, false, false, false, false,
        );
        assert_eq!(hints, expect);
        assert_eq!(shown.is_some_and(|inputs| inputs.shown), expect);
        assert_eq!(
            crate::build::session_archive::SessionArchive::for_plan(&app, false)
                .is_some_and(|archive| archive.key_routes),
            expect
        );
        let mut own = Selected::of(&BuildAction::LinkOwn(Own::Core));
        own.register(
            &app,
            None,
            false,
            false,
            hints,
            true,
            &mut String::new(),
            &mut String::new(),
        )
        .unwrap();
        let plan = own.ios_plan(false, ("rust-native", "aarch64-apple-ios", "session"), true);
        let args = core_archive_recipe("out", &plan, Some("links.rs")).unwrap();
        assert_eq!(args.iter().any(|a| a.contains("exact_key_routes")), expect);
    }
}

#[test]
fn a_separator_that_stops_a_key_selects_the_route_at_runtime() {
    let plan = contract::compile(
        r#"component App:
  action move(k: string):
    stopPropagation()
  view:
    view role="separator" tabindex=0 keydown=move
"#,
    )
    .unwrap();
    assert!(crate::selection::separator_keys(&plan));
    let archive = crate::build::session_archive::SessionArchive::for_plan(&plan, false).unwrap();
    assert!(archive.key_routes);
}

#[test]
fn bar_menu_reader_only_enters_selected_products() {
    let mut own = Selected::of(&BuildAction::LinkOwn(Own::Core));
    for enabled in [false, true] {
        own.bar_menus = enabled;
        let plan = own.ios_plan(false, ("rust-native", "aarch64-apple-ios", "session"), true);
        let args = core_archive_recipe("out", &plan, Some("links.rs")).unwrap();
        assert_eq!(
            args.iter().any(|arg| arg.contains("exact_bar_menus")),
            enabled
        );
    }
}

#[test]
fn date_picker_selects_the_scene_reader_only_in_products_that_present_dates() {
    let dir = tempfile::tempdir().unwrap();
    for (element, day, time) in [
        ("input type=\"date\" aria-label=\"Due\"", true, false),
        ("input type=\"time\" aria-label=\"Start\"", false, true),
        (
            "column:\n      input type=\"date\" aria-label=\"Day\"\n      input type=\"time\" aria-label=\"Start\"",
            true,
            true,
        ),
        ("input aria-label=\"Title\"", false, false),
        (
            "select aria-label=\"Sort\":\n      option \"First\"",
            false,
            false,
        ),
    ] {
        let expected = day || time;
        let app = contract::compile(&format!("component App:\n  view:\n    {element}\n")).unwrap();
        let mut sources = Vec::new();
        let mut own = Selected::of(&BuildAction::LinkOwn(Own::Core));
        let hosts = swift_link::select_opt_in_hosts(
            &app,
            dir.path(),
            false,
            false,
            false,
            &mut sources,
            &mut own,
        )
        .unwrap();
        for (file, linked) in [
            ("DatePicker.swift", day),
            ("TimePicker.swift", time),
            ("PickerValue.swift", expected),
        ] {
            assert_eq!(
                sources.iter().any(|p| p.ends_with(file)),
                linked,
                "{element} {file}"
            );
        }
        own.date_picker = hosts.date_picker.any();
        let plan = own.ios_plan(false, ("rust-native", "aarch64-apple-ios", "session"), true);
        let args = core_archive_recipe("out", &plan, Some("links.rs")).unwrap();
        assert_eq!(
            args.iter().any(|arg| arg.contains("exact_date_input")),
            expected
        );
    }
}

#[test]
fn standalone_wall_clock_is_selected_by_exact_time_alone() {
    let hello = contract::compile_path(&root().join("apps/hello/app.contract")).unwrap();
    let viewport = contract::compile(
        r#"type Size = { width: number }
component App:
  resource size = exactViewport() as shape Size
  view:
    text size.width
"#,
    )
    .unwrap();
    let wall = contract::compile(
        r#"component App:
  resource wall = exactTime()
  view:
    text wall.epochAtZero
"#,
    )
    .unwrap();
    let place = contract::compile(
        r#"type Place = { timeZone: string, formatLocale: string }
component App:
  resource place = exactTime() as shape Place
  view:
    text place.timeZone
"#,
    )
    .unwrap();
    for (app, selected) in [
        (&hello, false),
        (&viewport, false),
        (&wall, true),
        (&place, true),
    ] {
        let ordinary = SessionArchive::for_plan(app, false);
        assert_eq!(ordinary.is_some(), selected);
        assert_eq!(ordinary.is_some_and(|archive| archive.wall_clock), selected);
        let own = registered(app, Own::Core, false, &mut String::new());
        let shared = Selected::of(&BuildAction::Link);
        for (product, archive, worker, entry) in [
            (&own, None, false, "exact_session_"),
            (&own, None, true, "exact_worker_"),
            (&shared, ordinary, false, "exact_session_"),
        ] {
            let (mut header, mut registry) = (String::new(), String::new());
            product.emit_wall_clock(archive, worker, &mut header, &mut registry);
            let symbol = format!("{entry}refresh_wall_clock");
            assert_eq!(header.contains(&symbol), selected);
            assert_eq!(registry.contains(&symbol), selected);
            assert_eq!(registry.contains("observeWallClock"), selected);
        }
        for piece in ["session", "inputs"] {
            let plan = own.ios_plan(false, ("rust", "aarch64-apple-ios", piece), false);
            let args = core_archive_recipe("out", &plan, Some("links.rs")).unwrap();
            assert_eq!(
                args.iter().any(|arg| arg.contains("exact_wall_clock")),
                selected
            );
            assert_eq!(plan.uses_no_std(), piece == "session");
        }
    }
}

#[test]
fn only_ios_products_with_a_select_measure_option_labels() {
    let hello = contract::compile_path(&root().join("apps/hello/app.contract")).unwrap();
    let select = contract::compile(
        r#"component App:
  view:
    select aria-label="Mood":
      option "Calm" value="c"
"#,
    )
    .unwrap();
    for (app, enabled) in [(&hello, false), (&select, true)] {
        let mut own = Selected::of(&BuildAction::LinkOwn(Own::Core));
        own.register(
            app,
            None,
            false,
            false,
            true,
            true,
            &mut String::new(),
            &mut String::new(),
        )
        .unwrap();
        let plan = own.ios_plan(false, ("rust-native", "aarch64-apple-ios", "session"), true);
        let args = core_archive_recipe("out", &plan, Some("links.rs")).unwrap();
        assert_eq!(
            args.iter().any(|a| a.contains("exact_select_control")),
            enabled
        );
    }
    let dev = dynamic_recipe("out", "aarch64-apple-ios", "rust-native", "inputs", &[]);
    assert!(dev.iter().any(|a| a.contains("exact_select_control")));
}

/// P9 (LLP 1172.008.001): only an archive whose plan binds `wakelock` compiles the holders.
#[test]
fn only_products_that_bind_wakelock_compile_the_holders() {
    let hello = contract::compile_path(&root().join("apps/hello/app.contract")).unwrap();
    let player = contract::compile(
        "component App\n  view\n    column wakelock=\"screen\"\n      text \"a\"\n",
    )
    .unwrap();
    for (app, enabled) in [(&hello, false), (&player, true)] {
        let mut own = Selected::of(&BuildAction::LinkOwn(Own::Core));
        own.select_app_providers(app, &serde_json::Value::Null, true)
            .unwrap();
        let plan = own.ios_plan(false, ("rust-native", "aarch64-apple-ios", "session"), true);
        let args = core_archive_recipe("out", &plan, Some("links.rs")).unwrap();
        assert_eq!(
            args.iter().any(|arg| arg.contains("exact_wakelock")),
            enabled
        );
    }
}

fn button_plan(attributes: &str) -> exact_plan::Plan {
    contract::compile(&format!(
        "component App:\n  view:\n    button \"Go\" appearance=\"auto\" {attributes}\n"
    ))
    .unwrap()
}

#[test]
fn button_metrics_admit_supported_uikit_faces() {
    use exact_core_plan::{AdmissionHost, StyleColumn};
    let dir = tempfile::tempdir().unwrap();
    let glass = [
        ("glass", 9),
        ("prominent-glass", 10),
        ("clear-glass", 11),
        ("prominent-clear-glass", 12),
    ];
    for (name, _) in glass {
        let style = format!(r#"buttonStyle="{name}""#);
        crate::admit_ios_plan(&button_plan(&style), dir.path(), false).unwrap();
        let sized = button_plan(&format!(r#"{style} -exact-control-size="regular""#));
        let errors = crate::admit_ios_plan(&sized, dir.path(), false).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.key.as_deref() == Some("style.control_size")
                    && e.binding.is_some()
                    && e.message.contains("minimumOS")),
            "{style}: {errors:?}"
        );
    }
    std::fs::write(
        dir.path().join("app.json"),
        r#"{"app":{"id":"org.exact.buttons","name":"Buttons"},"host":{"ios":{"minimumOS":"26.0"}}}"#,
    )
    .unwrap();
    let standard = [("plain", 1), ("bordered", 6), ("bordered-prominent", 8)];
    for (name, style) in standard.into_iter().chain(glass) {
        for (size, code) in [("small", 1), ("regular", 2), ("large", 3)] {
            let plan = button_plan(&format!(
                r#"buttonStyle="{name}" -exact-control-size="{size}""#
            ));
            crate::admit_ios_plan(&plan, dir.path(), false).unwrap();
            exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
            assert_eq!(
                button_metrics::content(&plan)
                    .unwrap()
                    .titles
                    .into_keys()
                    .collect::<std::collections::BTreeSet<_>>(),
                std::collections::BTreeSet::from([(style, code)])
            );
            for host in [
                AdmissionHost::AppKit,
                AdmissionHost::AndroidCanvas,
                AdmissionHost::Portable,
            ] {
                let admission = exact_core_link::dynamic(StyleColumn::Web)
                    .admit_on(host, &plan, |_, _| {})
                    .unwrap();
                assert!(admission.missing.contains_key("style.control_size"));
            }
        }
    }
    let add = contract::compile(
        r##"component App:
  state count = 0
  action add:
    count = count + 1
  view:
    button press=add buttonStyle="prominent-glass" -exact-control-size="large" accent-color="#245c46":
      text "Add a little"
"##,
    )
    .unwrap();
    crate::admit_ios_plan(&add, dir.path(), false).unwrap();
    let mut registry = String::new();
    button_metrics::emit(
        &add,
        false,
        &mut Vec::new(),
        &mut String::new(),
        &mut registry,
    );
    assert!(
        registry.contains(r#"ButtonFace(style: 10, size: 3): ["Add", "a", "little"]"#),
        "{registry}"
    );
    let custom = button_plan(r#"font-size=20 -exact-control-size="large""#);
    let errors = crate::admit_ios_plan(&custom, dir.path(), false).unwrap_err();
    assert!(errors
        .iter()
        .any(|e| e.message.contains("platform title font")));
    let plain = button_plan(r#"-exact-control-size="large""#);
    crate::admit_ios_plan(&plain, dir.path(), false).unwrap();
    assert_eq!(
        button_metrics::content(&plain)
            .unwrap()
            .titles
            .into_keys()
            .collect::<std::collections::BTreeSet<_>>(),
        std::collections::BTreeSet::from([(1, 3)])
    );
    assert!(crate::admit_ios_plan(&plain, dir.path(), true).is_err());
    for own in [Own::Seed, Own::DynamicCore] {
        assert!(Selected::of(&BuildAction::LinkOwn(own))
            .select_app_providers(&plain, &serde_json::Value::Null, true)
            .is_err());
    }
    assert!(Selected::of(&BuildAction::Link)
        .select_app_providers(&plain, &serde_json::Value::Null, false)
        .is_err());
}

#[test]
fn button_metrics_refuse_unqualified_faces_at_check_and_link() {
    let dir = tempfile::tempdir().unwrap();
    for node in [
        r#"button "Go" -exact-control-size=mode"#,
        r#"button "Go" -exact-control-size=(active ? "small" : "mini")"#,
        r#"button "Go" -exact-control-size="mini""#,
        r#"button "Go" -exact-control-size="giant""#,
        r#"button "Go" buttonStyle="filled" -exact-control-size="small""#,
        r#"button "Go" buttonStyle=(active ? "plain" : "tinted") -exact-control-size="small""#,
        r#"button "Go" appearance="none" -exact-control-size="small""#,
        r#"text "Go" -exact-control-size="small""#,
    ] {
        let source = format!("component App:\n  state mode = \"small\"\n  state active = true\n  action update(value: string):\n    mode = value\n  view:\n    {node}\n");
        // Some combinations are already refused by the contract front end.
        if let Ok(plan) = contract::compile(&source) {
            assert!(
                crate::admit_ios_plan(&plan, dir.path(), false).is_err(),
                "{node}"
            );
            assert!(
                exact_core_link::emit_uikit(&plan, false, false, true, false).is_err(),
                "{node}"
            );
        }
    }
}

#[test]
fn button_metrics_prepare_all_closed_captions_and_refuse_runtime_text() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"component App:
  state changed = false
  state title = "Start"
  action toggle:
    changed = !changed
    title = title + "!"
  view:
    column:
      button press=toggle -exact-control-size=(title == "regular" ? "regular" : "large") buttonStyle=(changed ? "plain" : "bordered"):
        text (changed ? "Done" : "العربية")
      button "Other" -exact-control-size="small"
      button:
        text title
"#;
    let plan = contract::compile(source).unwrap();
    crate::admit_ios_plan(&plan, dir.path(), false).unwrap();
    let mut registry = String::new();
    button_metrics::emit(
        &plan,
        true,
        &mut Vec::new(),
        &mut String::new(),
        &mut registry,
    );
    for style in [1, 6] {
        for size in [2, 3] {
            assert!(
                registry.contains(&format!(
                    r#"ButtonFace(style: {style}, size: {size}): ["Done", "العربية"]"#
                )),
                "{registry}"
            );
        }
    }
    assert!(registry.contains(r#"ButtonFace(style: 1, size: 1): ["Other"]"#));
    let open =
        contract::compile(&source.replace("button:", r#"button -exact-control-size="large":"#))
            .unwrap();
    let errors = crate::admit_ios_plan(&open, dir.path(), false).unwrap_err();
    let refusal = errors
        .iter()
        .find(|e| e.message.contains("runtime title"))
        .unwrap();
    assert_eq!(refusal.nodes.len(), 1);
    let binding = refusal.binding.unwrap();
    assert!(open
        .node(refusal.nodes[0])
        .bindings
        .iter()
        .any(|id| id == binding));
    assert_eq!(
        exact_core_plan::button_size(&open, &open.binding(binding)),
        Some(3)
    );
    let manifest = contract::Manifest::read(dir.path()).unwrap();
    let (node, message) = button_metrics::target_error(&open, &manifest).unwrap();
    assert_eq!(node, refusal.nodes[0]);
    assert_eq!(message, refusal.message);
}

#[test]
fn button_metrics_leave_hello_links_sources_and_archive_recipe_unchanged() {
    let hello = contract::compile_path(&root().join("apps/hello/app.contract")).unwrap();
    let button = button_plan(r#"-exact-control-size="regular""#);
    let mut unsized_product = Selected::of(&BuildAction::LinkOwn(Own::Core));
    unsized_product
        .select_app_providers(
            &button_plan(r#"buttonStyle="plain""#),
            &serde_json::Value::Null,
            true,
        )
        .unwrap();
    assert!(!unsized_product.button_metrics);
    let mut promoted = Selected::of(&BuildAction::Link);
    promoted
        .select_app_providers(&button, &serde_json::Value::Null, true)
        .unwrap();
    assert!(promoted.is_core() && promoted.button_metrics);
    let mixed = contract::compile(
        r#"component App:
  view:
    button buttonStyle="bordered" -exact-control-size="small":
      image "symbol:star-fill"
      text "Save"
"#,
    )
    .unwrap();
    let mut registry = String::new();
    button_metrics::emit(
        &mixed,
        false,
        &mut Vec::new(),
        &mut String::new(),
        &mut registry,
    );
    assert!(registry.contains("exact_session_button_metrics"));
    assert!(
        registry.contains(r#"ButtonFace(style: 6, size: 1): ["Save"]"#),
        "{registry}"
    );
    assert!(registry.contains(r#"("star-fill", "star.fill")"#));
    for (app, enabled) in [(&hello, false), (&button, true)] {
        let mut own = Selected::of(&BuildAction::LinkOwn(Own::Core));
        let before = own.ios_plan(false, ("rust", "aarch64-apple-ios", "session"), false);
        own.select_app_providers(app, &serde_json::Value::Null, true)
            .unwrap();
        assert_eq!(own.button_metrics, enabled);
        let mut sources = Vec::new();
        let (mut header, mut registry) = (String::new(), String::new());
        swift_link::select_opt_in_hosts(
            app,
            &root().join("apps/hello"),
            false,
            false,
            false,
            &mut sources,
            &mut own,
        )
        .unwrap();
        own.register(
            app,
            None,
            false,
            false,
            enabled,
            false,
            &mut header,
            &mut registry,
        )
        .unwrap();
        if own.button_metrics {
            button_metrics::emit(app, true, &mut sources, &mut header, &mut registry);
        }
        let catalogue = if enabled { "rust-native" } else { "rust" };
        let product = own.ios_plan(false, (catalogue, "aarch64-apple-ios", "session"), false);
        let args = core_archive_recipe("out", &product, Some("links.rs")).unwrap();
        assert_eq!(
            args.iter().any(|a| a.contains("exact_button_metrics")),
            enabled
        );
        assert_eq!(header.contains("exact_worker_button_metrics"), enabled);
        assert_eq!(registry.contains("ButtonFace(style: 1, size: 2)"), enabled);
        for file in [
            "ButtonMetrics.swift",
            "ButtonEnvironment.swift",
            "ButtonConfiguration.swift",
            "GlassHost.swift",
        ] {
            assert_eq!(sources.iter().any(|p| p.ends_with(file)), enabled, "{file}");
        }
        if !enabled {
            assert_eq!(
                args,
                core_archive_recipe("out", &before, Some("links.rs")).unwrap()
            );
            assert_eq!(own.links.unwrap(), registered_links(&hello, Own::Core));
        }
    }
}

#[test]
fn standalone_uikit_links_root_settings_only_for_persisted_slots() {
    for (marker, expected) in [(" persist", true), ("", false)] {
        let plan = contract::compile(&format!(
            "component App\n  state size = 12{marker}\n  view\n    text `Size ${{size}}`\n"
        ))
        .unwrap();
        let own = registered(&plan, Own::Core, false, &mut String::new());
        let archive = own.ios_plan(false, ("rust", "aarch64-apple-ios", "session"), false);
        let args = core_archive_recipe("out", &archive, Some("links.rs")).unwrap();
        assert_eq!(
            args.iter().any(|a| a.contains("exact_root_settings")),
            expected
        );
        assert_eq!(archive.uses_no_std(), !expected);
    }
}

#[test]
fn inline_control_geometry_is_selected_only_for_interactive_paragraphs() {
    for (body, expected) in [
        (
            "    text:\n      text \"go\" href=\"https://example.com/\"",
            true,
        ),
        (
            "    text:\n      text \"go\" press=go role=\"button\"",
            true,
        ),
        ("    text \"Hello\"", false),
        ("    text:\n      text \"plain\"", false),
        ("    text \"go\" href=\"https://example.com/\"", false),
        (
            "    column:\n      text:\n        text \"plain\"\n      text \"go\" href=\"https://example.com/\"",
            false,
        ),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state count = 0\n  action go:\n    count = count + 1\n  view:\n{body}\n"
        ))
        .unwrap();
        for reloadable in [false, true] {
            let mut sources = Vec::new();
            swift_link::text_sources(&mut sources, true, true, &plan, reloadable);
            for name in ["InlineControls.swift", "TextSelectionLayout.swift"] {
                assert_eq!(
                    sources.iter().filter(|path| path.ends_with(name)).count(),
                    usize::from(expected || reloadable),
                    "{name} for {body}"
                );
            }
        }
    }
}
