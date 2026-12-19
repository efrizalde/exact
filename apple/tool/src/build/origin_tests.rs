use super::*;
use exact_plan::collection::{Admission, CollectionPlan};

const OPTIONS: Options = Options {
    simulator: true,
    development: false,
    reference: false,
};

const STORE_LINK: &str =
    "Ordinary Apple builds do not yet carry origin collections. Notebook is the only product supported by the Apple qualification build.";

const ORIGIN: &str = r#"type Note = {
  id: string,
  title: string,
}
collection notes: Note key id origin:
  order (id)
component App:
  view:
    column:
      list virtualized=true height=384 estimated-item-height=48:
        for n in notes:
          row height=48:
            text n.title
"#;

const SERVED: &str = r#"type Product = {
  id: number,
  title: string,
}
source products() -> Product[]:
  url "https://products.example/items"
collection items: Product key id from products():
  order (id)
component App:
  view:
    list virtualized=true height=384 estimated-item-height=48:
      for item in items:
        row height=48:
          text item.title
"#;

struct App(PathBuf);

impl App {
    fn new(name: &str, text: &str) -> Self {
        let target = std::env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| "target".into());
        Self::in_directory(&root().join(target), name, text)
    }

    fn in_directory(parent: &Path, name: &str, text: &str) -> Self {
        fs::create_dir_all(parent).unwrap();
        let dir = parent.join(format!("origin-test-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        fs::write(dir.join("app.contract"), text).unwrap();
        Self(dir)
    }

    fn source(&self) -> PathBuf {
        self.0.join("app.contract")
    }
}

impl Drop for App {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn refuse(error: Failure, path: &Path, (line, column): (usize, usize), expected: &str) {
    assert_eq!(
        error.to_string(),
        format!("{}:{line}:{column}: {expected}", path.display())
    );
    let Failure::Findings(findings) = error else {
        panic!("{error}");
    };
    let [finding] = findings.as_slice() else {
        panic!("{findings:?}");
    };
    assert_eq!(finding.message, expected);
    let range = finding.range.as_ref().unwrap();
    assert_eq!(Path::new(&range.file), path);
    assert_eq!((range.line, range.column), (line, column));
    let text = fs::read_to_string(path).unwrap();
    assert_eq!(&text[range.start..range.end], "collection");
}

fn no_catalogue(_: bool) -> Result<PathBuf> {
    panic!("a refused publication must not prepare a catalogue");
}

fn refuse_publication(source: &Path, declaration: &Path, at: (usize, usize), expected: &str) {
    for development in [false, true] {
        let options = Options {
            development,
            ..OPTIONS
        };
        let error = build_preparing(options, source, no_catalogue).unwrap_err();
        refuse(error, declaration, at, expected);
    }
}

#[test]
fn notebook_admits_its_origin_envelope_for_apple_selection() {
    let app = root().join("apps/notes/fixtures/local");
    let source = app.join("app.contract");
    refuse_publication(&source, &source, (11, 1), STORE_LINK);
    let error = build_app_from(OPTIONS, "notebook", &source).unwrap_err();
    assert_eq!(error.class(), exact_diag::Class::Finding);
    refuse(error, &source, (11, 1), STORE_LINK);
    let contract::PortCompiled::Collection(compiled) =
        contract::compile_path_ported(&source).unwrap()
    else {
        panic!("Notebook must select a collection envelope");
    };
    let (_, selected) = origin::Origin::select(
        &source,
        origin::Target::Standalone(&app, false),
        compiled,
        origin::collection_declaration_range,
    )
    .unwrap();
    let decoded = CollectionPlan::decode(&selected.envelope, Admission::Open).unwrap();
    assert!(selected.check_view(false, true).is_err());
    selected.check_view(true, true).unwrap();
    assert_eq!(decoded.declaration().name, "notes");
    assert_eq!(
        decoded.plan().app_id,
        contract::Manifest::read(&app).unwrap().id
    );
}

#[test]
fn another_origin_declaration_names_the_one_qualified_product() {
    let app = App::new("other-origin", &ORIGIN.replace("notes", "journal"));
    let source = app.source();
    refuse_publication(&source, &source, (5, 1), STORE_LINK);
}

#[test]
fn the_origin_registry_selects_geometry_used_only_by_a_write_argument() -> Result<()> {
    let app = App::new(
        "write-geometry",
        include_str!("../../tests/origin/write-geometry.contract"),
    );
    let source = app.source();
    let ((plan, _), selected) = origin::compile_for_build(
        &source,
        origin::Target::Standalone(&app.0, false),
        true,
        |errors| contract::format_compile_errors(&errors).into(),
    )?;
    let selected = selected.ok_or("the fixture must admit the origin collection")?;
    let inner = plan.encode();
    assert!(
        crate::selection::required_links(&inner)?.geometry.is_none(),
        "the ordinary plan must not need geometry"
    );
    let ((header, swift), _) = crate::selection::swift_origin_registry(&selected.envelope)?;
    assert!(
        header.contains("void exact_links_geometry(void *);"),
        "{header}"
    );
    assert!(swift.contains("exact_links_geometry(links)"), "{swift}");
    Ok(())
}

#[test]
fn the_origin_registry_selects_a_clock_used_only_by_a_write_argument() -> Result<()> {
    let original = include_str!("../../tests/origin/default-order/app.contract");
    let add = "notes.add(Note(title=draft))";
    assert_eq!(original.matches(add).count(), 1);
    let changed = original.replace(add, "notes.add(Note(title=performanceNow().toString()))");
    for (name, source, uses_clock) in [
        ("flat-clock-free", original, false),
        ("flat-clock", &changed, true),
    ] {
        let app = App::new(name, source);
        let (_, selected) = origin::compile_for_build(
            &app.source(),
            origin::Target::Standalone(&app.0, false),
            true,
            |errors| contract::format_compile_errors(&errors).into(),
        )?;
        let selected = selected.ok_or("the fixture must admit the origin collection")?;
        let ((header, _), _) = crate::selection::swift_origin_registry(&selected.envelope)?;
        assert_eq!(
            header.contains("exact_origin_view_open_monotonic"),
            uses_clock
        );
        assert!(!header.contains("exact_origin_view_open_clocked"));
    }
    Ok(())
}

#[test]
fn an_origin_fixture_creates_its_missing_build_directory() {
    let parent = App::new("fixture-parent", "");
    let build = parent.0.join("fresh/build");
    assert!(!build.exists());
    let app = App::in_directory(&build, "fixture", ORIGIN);
    assert_eq!(fs::read_to_string(app.source()).unwrap(), ORIGIN);
}

#[test]
fn an_origin_refusal_keeps_its_sentence_when_the_location_compile_fails() {
    let app = App::new("missing-location", ORIGIN);
    let source = app.source();
    let contract::PortCompiled::Collection(compiled) =
        contract::compile_path_ported(&source).unwrap()
    else {
        panic!("the fixture must select a collection envelope");
    };
    let (_, selected) = origin::Origin::select(
        &source,
        origin::Target::Standalone(&app.0, false),
        compiled,
        |_| None,
    )
    .unwrap();
    let error = selected.window_refusal(&source);
    assert_eq!(
        error.to_string(),
        format!("{}: {STORE_LINK}", source.display())
    );
    let Failure::Findings(findings) = error else {
        panic!("{error}");
    };
    assert_eq!(findings.len(), 1);
    assert!(findings[0].range.is_none());
}

#[test]
fn an_origin_refusal_prints_the_compilers_byte_column_after_a_bom() {
    let (shape, declaration) = ORIGIN.split_at(ORIGIN.find("collection").unwrap());
    let (collection, component) = declaration.split_at(declaration.find("component").unwrap());
    let app = App::new(
        "byte-column",
        &format!("\u{feff}{collection}{shape}{component}"),
    );
    let source = app.source();
    let Err(diagnostic) = contract::compile_path_mapped(&source) else {
        panic!("the unported compiler must locate the collection");
    };
    assert_eq!(diagnostic.id, "lower-collection-port");
    assert_eq!((diagnostic.span.line, diagnostic.span.col), (1, 4));
    assert!(diagnostic
        .to_string()
        .starts_with(&format!("{}:1:4", source.display())));
    refuse_publication(&source, &source, (1, 4), STORE_LINK);
}

#[test]
fn a_collection_declaration_in_a_string_leaves_the_plan_ordinary() {
    let app = App::new(
        "literal",
        "component App\n  view\n    text \"collection notes: Note key id origin\"\n",
    );
    let source = app.source();
    let (ordinary, ordinary_map) = contract::compile_path_mapped(&source).unwrap();
    let (selected, selected_map) = origin::compile(
        &source,
        origin::Target::Standalone(&app.0, false),
        |errors| contract::format_compile_errors(&errors).into(),
    )
    .unwrap();
    let bytes = ordinary.encode();
    assert_eq!(selected.encode(), bytes);
    assert_eq!(selected_map.json(&bytes), ordinary_map.json(&bytes));
}

#[test]
fn a_served_collection_names_the_missing_apple_carrier() {
    let app = App::new("served", SERVED);
    let source = app.source();
    refuse_publication(
        &source,
        &source,
        (7, 1),
        "Apple builds do not yet carry the served collection `items`.",
    );
}

#[test]
fn a_collection_refusal_points_to_its_imported_declaration() {
    let app = App::new(
        "imported",
        "use App from \"./rows.contract\"\ncomponent Root\n  view\n    App()\n",
    );
    let declaration = app.0.join("rows.contract");
    fs::write(&declaration, ORIGIN).unwrap();
    refuse_publication(&app.source(), &declaration, (5, 1), STORE_LINK);
}

#[test]
fn a_resident_app_source_refuses_its_collection_before_publication() {
    let app = App::new("resident", ORIGIN);
    let source = app.source();
    let out = app.0.join("out");
    let expected = "Apple's resident host does not yet carry the collection `notes`.";
    refuse(
        resident::Resident::preflight("origin", &app.0).unwrap_err(),
        &source,
        (5, 1),
        expected,
    );
    let error = build_resident_from("origin", &out, &source).err().unwrap();
    refuse(error, &source, (5, 1), expected);
    assert!(!out.exists());
}

fn canvas_source() -> String {
    ORIGIN.replace(
        "    column:\n",
        "    column:\n      canvas surface=rectangle(36, \"#d02020\") width=160 height=32\n",
    )
}

#[test]
fn a_canvas_control_without_a_data_crate_admits_its_origin_collection() {
    let app = App::new("canvas-control", &canvas_source());
    let source = app.source();
    refuse_publication(&source, &source, (5, 1), STORE_LINK);
}

#[test]
fn a_canvas_product_refuses_its_collection_before_drawing() {
    let app = App::new("canvas", &canvas_source());
    let data = app.0.join("data");
    fs::create_dir(&data).unwrap();
    // Drawer discovery would refuse this manifest before it could build.
    fs::write(data.join("Cargo.toml"), "not a Cargo package").unwrap();
    let source = app.source();
    refuse_publication(
        &source,
        &source,
        (5, 1),
        "Apple Canvas products do not yet carry the collection `notes`.",
    );
}

#[test]
fn the_incremental_core_product_refuses_its_collection_before_linking() {
    let app = App::new("core", ORIGIN);
    let source = app.source();
    for development in [false, true] {
        let options = Options {
            development,
            ..OPTIONS
        };
        let error = app_product_at(
            options,
            ("origin", &source),
            true,
            false,
            None,
            BuildAction::LinkOwn(core_product::Own::Core),
            None,
        )
        .unwrap_err();
        refuse(
            error,
            &source,
            (5, 1),
            "The Apple incremental-core product does not yet carry the collection `notes`.",
        );
    }
}

#[test]
fn the_compiler_refuses_a_second_collection_before_apple_selection() {
    let app = App::new(
        "multiple",
        &ORIGIN.replace(
            "component App:",
            "collection archived: Note key id origin:\n  order (id)\ncomponent App:",
        ),
    );
    let source = app.source();
    let Err(errors) = contract::compile_path_ported(&source) else {
        panic!("the compiler must refuse a second collection");
    };
    let error = &errors[0];
    assert_eq!(error.id, "type-collection-count");
    assert_eq!(error.file.as_deref(), Some(source.as_path()));
    assert_eq!((error.span.line, error.span.col), (7, 1));
    assert!(error.message.contains("`notes`") && error.message.contains("`archived`"));
    let actual = build_preparing(OPTIONS, &source, no_catalogue)
        .unwrap_err()
        .to_string();
    assert!(
        actual.contains("type-collection-count") && actual.contains("`archived`"),
        "{actual}"
    );
}

#[test]
fn an_ios_build_refuses_the_reached_package_at_its_manifest_entry() {
    let app = App::new(
        "module-target",
        include_str!(
            "../../../../contract/cli/tests/fixtures/standard_modules/desktop-shell.contract"
        ),
    );
    let declaration =
        include_str!("../../../../contract/cli/tests/fixtures/standard_modules/desktop-shell.json");
    let declared: serde_json::Value = serde_json::from_str(declaration).unwrap();
    let name = declared["name"].as_str().unwrap();
    let pkg_dir = app.0.join("library");
    fs::create_dir_all(&pkg_dir).unwrap();
    fs::write(
        app.0.join("package.json"),
        serde_json::json!({"workspaces": ["library"], "dependencies": {name: "workspace:*"}})
            .to_string(),
    )
    .unwrap();
    fs::write(
        pkg_dir.join("package.json"),
        serde_json::json!({"name": name, "version": "1.0.0", "exports": "./exact.json"})
            .to_string(),
    )
    .unwrap();
    fs::write(pkg_dir.join("exact.json"), declaration).unwrap();
    let link = app.0.join("node_modules").join(name);
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    crate::tests::link_directory(&pkg_dir, &link).unwrap();
    let source = app.source();
    let plan = contract::compile_path(&source).unwrap();
    let packages: Vec<_> = plan.package_extensions().into_values().collect();
    fs::write(
        app.0.join("app.json"),
        serde_json::json!({
            "app": {"id": "example.desktop", "name": "Desktop"},
            "host": {"linux": {}},
            "packages": packages,
            "grants": ["desktop.shell"],
        })
        .to_string(),
    )
    .unwrap();
    assert!(matches!(
        contract::compile_path_ported(&source),
        Ok(contract::PortCompiled::Ordinary(..))
    ));
    for development in [false, true] {
        let error = build_preparing(
            Options {
                development,
                ..OPTIONS
            },
            &source,
            no_catalogue,
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("app.json:0:0")
                && error.contains("/packages/0")
                && error.contains("contract-module-target-unsupported")
                && error.contains("/desktop-shell`"),
            "{error}"
        );
    }
}

fn ordered(name: &str, order: &str) -> (App, contract::CompiledCollection) {
    assert_eq!(ORIGIN.matches("  order (id)\n").count(), 1);
    let app = App::new(name, &ORIGIN.replacen("  order (id)\n", order, 1));
    let compiled = contract::compile_path_collection_mapped(&app.source()).unwrap();
    (app, compiled)
}

#[test]
fn the_apple_origin_selection_is_the_one_the_native_hosts_emit() -> Result<()> {
    use crate::selection::OriginCollection;
    let orders = [
        ("key", "  order (id)\n", false),
        ("key-asc", "  order (id asc)\n", false),
        ("key-desc", "  order (id desc)\n", true),
        ("title", "  order (title)\n", true),
        ("title-desc", "  order (title desc)\n", true),
    ];
    let mut compared = 0;
    for (name, order, declared) in orders {
        let (_app, compiled) = ordered(name, order);
        let selected = crate::selection::OriginArchive::for_envelope(&compiled.envelope)?;
        let apple = selected.collection;
        assert!(!selected.paged_code);
        assert!(selected.with_updates(true).paged_code);
        let mut large = compiled.plan.plan().clone();
        large
            .code_mut()
            .resize(64 * 1024, exact_plan::Opcode::Return as u8);
        let envelope =
            CollectionPlan::encode(&large, std::slice::from_ref(compiled.plan.declaration()))
                .unwrap();
        let large = crate::selection::OriginArchive::for_envelope(&envelope)?;
        assert_eq!(large.collection, apple);
        assert!(large.with_updates(false).paged_code);
        let emitted = exact_core_link::emit_collection(&compiled.plan);
        let expected = match apple {
            OriginCollection::Flat => "exact_engine_origin::CollectionLinks::FLAT",
            OriginCollection::Projected => {
                "exact_engine_origin::CollectionLinks::FLAT.with_projected_order()"
            }
            OriginCollection::Notebook => panic!("this fixture has no timestamp writes"),
        };
        assert_eq!(emitted, expected, "{order:?}");
        assert_eq!(apple == OriginCollection::Projected, declared, "{order:?}");
        compared += 1;
    }
    assert_eq!(compared, orders.len());
    let notebook = root().join("apps/notes/fixtures/local/app.contract");
    let compiled = contract::compile_path_collection_mapped(&notebook).unwrap();
    assert_eq!(
        crate::selection::OriginArchive::for_envelope(&compiled.envelope)?.collection,
        OriginCollection::Notebook,
    );
    assert_eq!(
        exact_core_link::emit_collection(&compiled.plan),
        "exact_engine_origin::CollectionLinks::NOTEBOOK",
    );
    let ((header, swift), _) = crate::selection::swift_origin_registry(&compiled.envelope)?;
    // Notebook binds the wall and elapsed openers and no wake. Its only resource is the
    // runner's clock, which the runner answers itself, so it selects no request part.
    assert!(header.contains("void *exact_origin_links_create_notebook(uint8_t);"));
    assert!(swift.contains("let links = exact_origin_links_create_notebook(3)!"));
    assert!(swift.contains("let exact_session_open = exact_origin_view_open_clocked"));
    assert!(!header.contains("requests") && !swift.contains("requests"));
    Ok(())
}

#[test]
fn a_selection_that_disagrees_with_the_plan_is_refused_by_name_before_linking() {
    use crate::selection::OriginCollection;
    let opened = |compiled: &contract::CompiledCollection| {
        CollectionPlan::decode(&compiled.envelope, Admission::Open).unwrap()
    };
    let (_key, ascending) = ordered("seed-key", "  order (id)\n");
    let (_desc, descending) = ordered("seed-desc", "  order (id desc)\n");
    let notebook = contract::compile_path_collection_mapped(
        &root().join("apps/notes/fixtures/local/app.contract"),
    )
    .unwrap();
    let expected = "collection \"notes\": regenerate its product links from the admitted plan; \
                    an Apple origin product carries the flat or the projected entries";
    // Seeds: a registry that always selects flat, and one that always selects projected.
    for (seeded, plan) in [
        (OriginCollection::Flat, &descending),
        (OriginCollection::Projected, &ascending),
        (OriginCollection::Projected, &notebook),
        (OriginCollection::Notebook, &descending),
    ] {
        let refused = seeded.check(opened(plan)).unwrap_err().to_string();
        eprintln!("Seed {seeded:?} refused: {refused}");
        assert_eq!(refused, expected);
    }
    for (selected, plan) in [
        (OriginCollection::Flat, &ascending),
        (OriginCollection::Projected, &descending),
    ] {
        assert_eq!(selected.check(opened(plan)).unwrap(), selected);
        assert_eq!(
            crate::selection::OriginArchive::for_envelope(&plan.envelope)
                .unwrap()
                .collection,
            selected
        );
    }
    assert_eq!(OriginCollection::Flat.features(), [] as [&str; 0]);
    assert_eq!(
        OriginCollection::Projected.features(),
        ["--features", "projected-order"]
    );
}

#[test]
fn a_timer_without_an_elapsed_read_selects_the_clocked_opener() -> Result<()> {
    use exact_engine_origin::{reads_elapsed_clock, ClockEntries};
    let notebook = root().join("apps/notes/fixtures/local/app.contract");
    let source = fs::read_to_string(&notebook).unwrap();
    let (read, view) = (" + performanceNow()", "  view:\n");
    assert_eq!(source.matches(read).count(), 2);
    assert_eq!(source.matches(view).count(), 1);
    let timer = "  task closeSoon when opened != \"\" key=opened:\n    after(250, done)\n  view:\n";
    let app = App::new("timer-only", &source.replace(read, "").replace(view, timer));
    fs::copy(notebook.with_file_name("app.json"), app.0.join("app.json")).unwrap();
    let compiled = contract::compile_path_collection_mapped(&app.source()).unwrap();
    assert!(!reads_elapsed_clock(&compiled.plan));
    let opener = crate::selection::origin_open(&compiled.plan);
    assert_eq!(opener, "exact_origin_view_open_clocked");
    let ((_, swift), _) = crate::selection::swift_origin_registry(&compiled.envelope)?;
    assert!(swift.contains("let links = exact_origin_links_create_notebook(7)!"));
    // Seed: the rule without its scheduled-work condition picks the wall opener, which would
    // boot the timer on the seek clock.
    let seeded = ClockEntries {
        elapsed: reads_elapsed_clock(&compiled.plan),
        ..ClockEntries::for_plan(&compiled.plan)
    };
    assert_eq!(
        crate::selection::opener(seeded),
        "exact_origin_view_open_wall"
    );
    Ok(())
}

#[test]
fn an_ios_build_requires_microphone_usage_even_with_a_web_only_manifest() {
    let app = App::new(
        "web-microphone",
        include_str!("../../../../contract/cli/tests/fixtures/preflight/recorder.contract"),
    );
    let source = app.source();
    let plan = contract::compile_path(&source).unwrap();
    let packages: Vec<_> = plan.package_extensions().into_values().collect();
    let manifest = serde_json::json!({
        "app": {"id": "example.audio", "name": "Audio"},
        "host": {"web": {}},
        "packages": packages,
        "grants": ["media.microphone"],
    });
    fs::write(app.0.join("app.json"), manifest.to_string()).unwrap();
    let error = build_preparing(OPTIONS, &source, no_catalogue)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("manifest-usage-description-missing")
            && error.contains("/apple/permissions/NSMicrophoneUsageDescription"),
        "{error}"
    );
}

#[test]
fn origin_registry_selects_only_the_envelope_and_order_the_product_uses() -> Result<()> {
    let fixture = include_str!("../../../../contract/tests/fixtures/account/app.contract");
    let manifest = include_str!("../../../../contract/tests/fixtures/account/app.json");
    assert_eq!(fixture.matches("order (id)").count(), 1);
    for (source, account, projected) in [
        (ORIGIN.into(), false, false),
        (fixture.into(), true, false),
        (
            fixture.replace("order (id)", "order (title desc)"),
            true,
            true,
        ),
    ] {
        let app = App::new("origin-links", &source);
        if account {
            fs::write(app.0.join("app.json"), manifest).unwrap();
        }
        let compiled = contract::compile_path_collection_mapped(&app.source()).unwrap();
        let ((header, swift), _) = crate::selection::swift_origin_registry(&compiled.envelope)?;
        for (needed, link) in [
            (projected, "projected"),
            (account && !projected, "account"),
            (account && projected, "account_projected"),
        ] {
            assert_eq!(
                header.contains(&format!("void exact_origin_links_{link}(void *);")),
                needed,
                "{header}"
            );
            assert_eq!(
                swift.contains(&format!("exact_origin_links_{link}(links)")),
                needed,
                "{swift}"
            );
        }
    }
    Ok(())
}

#[test]
fn duo_lab_keeps_live_viewports_after_loading_fixed_answers() {
    let dir = root().join("apps/duo-lab");
    let source = dir.join("app.contract");
    let (plan, map) = origin::compile(&source, origin::Target::Standalone(&dir, false), |errors| {
        contract::format_compile_errors(&errors).into()
    })
    .unwrap();
    let names = exact_core_plan::app_sources(&plan);
    assert!(names.is_empty(), "still needs app sources: {names:?}");
    assert!(plan
        .resources
        .iter()
        .any(|r| plan.str(r.source) == "exactViewport"));
    for source in ["exactGeometry", "exactNativeChain"] {
        let reading = plan
            .resources
            .iter()
            .find(|r| plan.str(r.source) == source)
            .unwrap();
        assert_eq!(reading.initial.len, 0, "{source}");
        assert_eq!(reading.initial_args.len, 0, "{source}");
    }
    for name in ["items", "rows", "doc", "feed", "keyboardRows"] {
        assert!(
            plan.derives.iter().any(|row| plan.str(row.name) == name),
            "{name}"
        );
    }
    assert!(
        app_bytecode::resolve(&dir, &plan, &map, false, false, false)
            .unwrap()
            .is_none()
    );
}

#[test]
fn ios_rejects_stale_or_competing_duo_lab_answers() {
    let dir = root().join("apps/duo-lab");
    let contract::PortCompiled::Ordinary(plan, _) =
        contract::compile_path_ported_for_target(&dir.join("app.contract"), "ios").unwrap()
    else {
        panic!("expected ordinary Duo Lab plan");
    };
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path();
    fs::create_dir_all(app.join("rust/src")).unwrap();
    for file in ["app.json", "rust/Cargo.toml", "rust/src/lib.rs"] {
        fs::copy(dir.join(file), app.join(file)).unwrap();
    }
    let refusal = |why: &str| {
        let error = origin::fixed_answers(app, plan.clone()).err().unwrap();
        assert!(error.contains(why), "{error}");
    };
    refusal("rust/answers.json");
    let answers = "rust/answers.json";
    fs::copy(dir.join(answers), app.join(answers)).unwrap();
    assert!(origin::fixed_answers(app, plan.clone()).is_ok());
    for (name, message) in [("app.ibc", "app.ibc"), ("app.ts", "script")] {
        fs::write(app.join(name), "").unwrap();
        refusal(message);
        fs::remove_file(app.join(name)).unwrap();
    }
    fs::create_dir(app.join("logic")).unwrap();
    refusal("live logic");
    fs::remove_dir(app.join("logic")).unwrap();
    fs::write(app.join("rust/src/lib.rs"), "").unwrap();
    refusal("Rust inputs changed");
}

#[test]
fn duo_lab_validates_arrangement_menus_when_the_guard_can_select_them() {
    let dir = root().join("apps/duo-lab");
    let contract::PortCompiled::Ordinary(live, _) =
        contract::compile_path_ported_for_target(&dir.join("app.contract"), "ios").unwrap()
    else {
        panic!("expected ordinary Duo Lab plan");
    };
    crate::admit::admit_ios_plan(&live, &dir, false).unwrap();
    let fixed = origin::fixed_answers(&dir, live).unwrap();
    crate::admit::admit_ios_plan(&fixed, &dir, false).unwrap();
    // A fixed data snapshot cannot disable a live capability guard.
    let mut broken = fixed.clone();
    let groups = fixed
        .nodes
        .iter()
        .filter(|n| {
            n.bindings.iter().any(|i| {
                let b = fixed.binding(i);
                b.kind == exact_plan::BindingKind::Style
                    && b.id == exact_schema::StyleId::PositionArea as u16
            })
        })
        .map(|n| {
            n.bindings
                .iter()
                .find(|&i| {
                    let b = fixed.binding(i);
                    b.kind == exact_plan::BindingKind::Prop
                        && b.id == exact_schema::PropId::Id as u16
                })
                .unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(groups.len(), 4);
    broken.bindings.to_mut()[groups[0].0 as usize].expr = fixed.binding(groups[1]).expr;
    let errors = crate::admit::admit_ios_plan(&broken, &dir, false).unwrap_err();
    for expected in ["position_area", "menuitemradio", "popover"] {
        assert!(
            errors.iter().any(|e| e.message.contains(expected)),
            "{expected}"
        );
    }
    // The same malformed target in a provably inactive arm is harmless.
    let group = fixed
        .nodes
        .iter()
        .find(|n| n.bindings.iter().any(|i| i == groups[0]))
        .unwrap();
    let region = fixed.region(fixed.arm(group.arm.unwrap()).region);
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(broken);
    let ty = builder.primitive(exact_plan::TypeKind::Bool);
    let body = builder.constant(&exact_plan::Value::Bool(false));
    let guard = builder.derive("#app-data-guard-false", ty, body);
    let mut asm = exact_plan::asm::Asm::new();
    asm.load_derive(guard);
    let code = builder.code(asm);
    let mut inactive = builder.finish().unwrap();
    for row in &mut inactive.regions {
        if fixed.code(row.subject) == fixed.code(region.subject) {
            row.subject = code;
        }
    }
    inactive.validate().unwrap();
    crate::admit::admit_ios_plan(&inactive, &dir, false).unwrap();
}

#[test]
fn arrangement_controllers_only_link_for_the_routed_panes_hatch() {
    use crate::build::swift_hooks::{owner_policy, SwiftHooks};
    for name in ["hello", "shop", "notes", "caltrain", "duo-lab"] {
        let dir = root().join("apps").join(name);
        let (plan, _) = origin::compile(
            &dir.join("app.contract"),
            origin::Target::Standalone(&dir, false),
            |errors| contract::format_compile_errors(&errors).into(),
        )
        .unwrap();
        let mut links = String::new();
        SwiftHooks {
            owner: owner_policy(&plan),
            viewport: true,
            fold_env: true,
            window_host: true,
            scroll: true,
            ..Default::default()
        }
        .emit(&mut links);
        assert_eq!(
            links.contains("UIArrangementViewController"),
            name == "duo-lab",
            "{name}"
        );
        assert_eq!(
            links.contains("func arrangementCapability("),
            name == "duo-lab",
            "{name}"
        );
    }
}
