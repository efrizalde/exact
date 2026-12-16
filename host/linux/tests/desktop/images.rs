use super::*;

#[test]
fn seeded_image_domains_must_be_complete_and_local() {
    let root = tempfile::tempdir().unwrap();
    let assets = root.path().join("assets");
    std::fs::create_dir(&assets).unwrap();
    let sample = app("apple-images").0.join("assets/sample.png");
    let source = r#"type Photo = { id: number, asset: string }
component App:
  derive rows = [Photo(id=1, asset="assets/a.png"), Photo(id=2, asset="assets/b.png")]
  view:
    column:
      for row in rows key=row.id:
        image row.asset
"#;
    let choices = r#"component App:
  state on = false
  action swap:
    on = !on
  view:
    column:
      button "Swap" press=swap
      image (on ? "assets/a.png" : "assets/b.png")
"#;
    for text in [source, choices] {
        let plan = contract::compile(text).unwrap();
        std::fs::copy(&sample, assets.join("a.png")).unwrap();
        assert!(describe(root.path(), &plan, false).is_err());
        std::fs::copy(&sample, assets.join("b.png")).unwrap();
        let info = describe(root.path(), &plan, false).unwrap();
        assert_eq!(info.images.files.len(), 2);
        assert!(!info.images.remote());
        std::fs::remove_file(assets.join("b.png")).unwrap();
        let (mut loaded, plan) = decode(&encode(&info, &plan).unwrap()).unwrap();
        loaded.images.files.remove("assets/b.png");
        assert!(decode(&encode(&loaded, &plan).unwrap()).is_err());
        for invalid in [
            "assets/../a.png",
            "https://sample.invalid/a.png",
            "file:///a.png",
        ] {
            let plan = contract::compile(&text.replace("assets/b.png", invalid)).unwrap();
            assert!(describe(root.path(), &plan, false).is_err(), "{invalid}");
        }
    }
    std::fs::copy(&sample, assets.join("b.png")).unwrap();
    let dynamic = source.replace("derive rows =", "state rows: Photo[] =");
    assert!(describe(root.path(), &contract::compile(&dynamic).unwrap(), false).is_err());
}

#[test]
fn seeded_viewport_stays_live_without_a_network_provider() {
    let source = r#"type Viewport = { width: number, height: number, devicePosture: string }
component App:
  resource viewport = exactViewport() as shape Viewport
  view:
    main interactive-widget="resizes-content":
      text `${viewport.width}x${viewport.height} ${viewport.devicePosture}` testId="facts"
"#;
    let plan = contract::compile(source).unwrap();
    let root = tempfile::tempdir().unwrap();

    for other in ["resizes-visual", "overlays-content"] {
        let plan = contract::compile(&source.replace("resizes-content", other)).unwrap();
        assert!(describe(root.path(), &plan, false).is_err());
    }
    let info = describe(root.path(), &plan, false).unwrap();
    assert_eq!(info.provider(&plan), Provider::Plain);
    let (_, plan) =
        exact_linux_api::decode_desktop::<false, false>(&encode(&info, &plan).unwrap()).unwrap();
    let mut host: exact_linux::Host =
        exact_linux::Host::boot(plan, "/", (), (), (600, 400)).unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("facts").as_deref(), Some("600x400 continuous"));
    host.resize((710, 502)).unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("facts").as_deref(), Some("710x502 continuous"));
}

#[test]
fn seeded_button_preserves_a_tab_symbol_and_separate_card_labels() {
    let plan = contract::compile(
        r#"component App:
  state n = 0
  action pick:
    n = n + 1
  view:
    row role="tablist" height=44:
      button role="tab" aria-selected=true press=pick testId="tab" flex=1:
        image "symbol:home"
        text "Home"
      button press=pick testId="card" display="flex" flex-direction="column" gap=3 align-items="flex-start" background-color="AccentColor" text-align="start" padding=12 border-radius=12 box-sizing="border-box":
        text "Title" font-size=16 font-weight=600 color="AccentColorText"
        text "Summary" font-size=13 color="AccentColorText"
"#,
    )
    .unwrap();
    let mut host: exact_linux::Host = exact_linux::Host::boot_product(
        plan,
        "/",
        (),
        (),
        (360, 440),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    let card = host.find("card").unwrap();
    assert_eq!(
        exact_scene::Kind::of(host.snapshot().item(card).unwrap().node.kind),
        Some(exact_scene::Kind::Pressable)
    );
    assert!(!exact_linux::paint::single_caption(host.snapshot(), card));
    let tab = host.find("tab").unwrap();
    let children = &host.snapshot().item(tab).unwrap().children;
    assert_eq!(children.len(), 2);
    assert_eq!(
        exact_linux::paint::button_symbol(host.snapshot(), host.companion(), tab),
        Some(children[0])
    );
    assert_eq!(exact_linux::paint::label(host.snapshot(), tab), "Home");
}

#[test]
fn seeded_app_owned_views_require_their_native_packages() {
    use exact_module_schema::{codegen, local, Target};
    for name in ["shop", "badge", "stocktake", "frame"] {
        let (root, plan) = app(name);
        let why = describe(&root, &plan, false).unwrap_err();
        let missing = if exact_core_plan::clipboard_writer_required(&plan) {
            "command.copyText"
        } else {
            "app-owned modules"
        };
        assert!(why.contains(missing), "{name}: {why}");
        let release = local::inspect(&root, &plan, Target::Linux).unwrap();
        for package in release.implementations.keys() {
            let schema = local::load(&root, package, Target::Linux).unwrap();
            codegen::generate_linux(&schema).unwrap();
        }
    }
}

#[test]
fn seeded_clipboard_writes_require_an_active_foreground_press() {
    use exact_module_schema::{codegen, local, Target};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/stocktake");
    let mut schema = local::load(&root, "local/pasteboard", Target::Linux).unwrap();
    assert_eq!(
        local::linux_access(&schema).unwrap(),
        local::LinuxAccess::ClipboardWrite
    );
    codegen::generate_linux(&schema).unwrap();
    schema.operations[0].requires_foreground = false;
    assert!(codegen::generate_linux(&schema).is_err());
    schema.operations[0].requires_foreground = true;
    schema.operations[0].requires_user_activation = false;
    assert!(codegen::generate_linux(&schema).is_err());
}
