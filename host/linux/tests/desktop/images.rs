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

#[test]
fn seeded_bundled_files_are_binary_ordered_and_bounded() {
    use serde_json::json;
    use sha2::{Digest, Sha256};

    let root = app("apple-images").0;
    let plan = contract::compile(
        "component App:\n  view:\n    row:\n      image \"symbol:bag-fill\"\n      image \"assets/sample.png\"\n",
    ).unwrap();
    let info = describe(&root, &plan, false).unwrap();
    let files = &info.images.files;
    let package = encode(&info, &plan).unwrap();
    let (copy, _) = decode(&package).unwrap();
    assert_eq!(&copy.images.files, files);
    let mut parts = package[32..].splitn(2, |&b| b == b'\n');
    let header: serde_json::Value = serde_json::from_slice(parts.next().unwrap()).unwrap();
    let body = parts.next().unwrap();
    let png = &files["assets/sample.png"];
    let glyph = &files["symbol:bag-fill"];
    let expected = json!([
        ["assets/sample.png", png.len()],
        ["symbol:bag-fill", glyph.len()]
    ]);
    assert_eq!(header["files"], expected);
    assert!(header["app"]["images"].get("files").is_none());
    assert_eq!(
        body,
        [png.as_slice(), glyph.as_slice(), &plan.encode()].concat()
    );

    let mut damaged = package.clone();
    damaged[package.len() - body.len()] ^= 1;
    assert_eq!(decode(&damaged).err().unwrap(), "damaged Linux application");

    let reject = |h: serde_json::Value, data: &[u8]| {
        let mut body = serde_json::to_vec(&h).unwrap();
        body.push(b'\n');
        body.extend_from_slice(data);
        let mut stamped = Sha256::digest(&body).to_vec();
        stamped.extend(body);
        decode(&stamped).err().unwrap()
    };
    let mut inline = header.clone();
    inline["app"]["images"]["files"] = json!({"assets/sample.png": [1]});
    reject(inline, body);
    assert!(reject(header.clone(), &body[..png.len() - 1]).contains("truncated"));
    let mut reversed = header.clone();
    reversed["files"].as_array_mut().unwrap().reverse();
    let swapped = [glyph.as_slice(), png.as_slice(), &plan.encode()].concat();
    reject(reversed, &swapped);
    let mut duplicate = header.clone();
    duplicate["files"]
        .as_array_mut()
        .unwrap()
        .insert(0, expected[0].clone());
    reject(duplicate, &[png.as_slice(), body].concat());
    let mut oversized = header.clone();
    oversized["files"][0][1] = json!(8 * 1024 * 1024 + 1);
    assert!(reject(oversized, body).contains("8 MiB"));
    let mut excessive = header;
    let limit = 8 * 1024 * 1024;
    excessive["files"] = json!([["a", limit], ["b", limit], ["c", 1]]);
    assert!(reject(excessive, body).contains("16 MiB"));
}

#[test]
fn seeded_image_admission_reads_every_row_and_the_end_of_the_file() {
    fn gray(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let encoder = png::Encoder::new(&mut bytes, width, height);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&vec![0; (width * height) as usize])
            .unwrap();
        writer.finish().unwrap();
        bytes
    }

    let root = app("apple-images").0;
    let plan =
        contract::compile("component App:\n  view:\n    image \"assets/sample.png\"\n").unwrap();
    let mut info = describe(&root, &plan, false).unwrap();
    let mut accepts = |bytes| {
        info.images.files.insert("assets/sample.png".into(), bytes);
        decode(&encode(&info, &plan).unwrap()).is_ok()
    };
    let complete = gray(2, 2);
    assert!(accepts(complete.clone()));
    // Keep the signature, IHDR and its checksum valid but supply only one row.
    let mut short = gray(2, 1);
    short[..33].copy_from_slice(&complete[..33]);
    assert!(!accepts(short));
    assert!(!accepts(complete[..complete.len() - 12].to_vec()));
}

fn gallery(names: &[&str]) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let assets = root.path().join("assets");
    std::fs::create_dir(&assets).unwrap();
    for (i, name) in names.iter().enumerate() {
        let mut data = Vec::new();
        let mut writer = png::Encoder::new(&mut data, 512, 512)
            .write_header()
            .unwrap();
        writer.write_image_data(&vec![i as u8; 512 * 512]).unwrap();
        writer.finish().unwrap();
        std::fs::write(assets.join(name), data).unwrap();
    }
    root
}

#[test]
fn seeded_image_admission_finishes_both_large_readers_and_the_last_unpaired_file() {
    let names = ["a.png", "b.png", "c.png"];
    let root = gallery(&names);
    let plan = contract::compile(
        r#"component App:
  view:
    column:
      image "assets/a.png"
      image "assets/b.png"
      image "assets/c.png"
"#,
    )
    .unwrap();
    let mut app = describe(root.path(), &plan, false).unwrap();
    let load = |app: &exact_linux_api::App| {
        exact_linux_api::open_window::<false, false>(&encode(app, &plan).unwrap())
    };
    let (mut window, _) = load(&app).unwrap();
    for (index, name) in names.iter().enumerate() {
        let path = format!("assets/{name}");
        let ready = window
            .images
            .take_initial(&path)
            .expect("first-frame pixels");
        assert_eq!((ready.width, ready.height), (512, 512));
        let v = index as u8;
        assert_eq!(ready.rgba, [v, v, v, 255].repeat(512 * 512));
        assert!(window.images.take_initial(&path).is_none());
    }
    let (mut ordinary, _) = decode(&encode(&app, &plan).unwrap()).unwrap();
    assert!(ordinary.images.take_initial("assets/a.png").is_none());
    let (mut changed, _) = load(&app).unwrap();
    changed.images.files.get_mut("assets/a.png").unwrap()[34] ^= 1;
    assert!(changed.images.take_initial("assets/a.png").is_none());
    changed.images.finish_initial();
    assert!(changed.images.take_initial("assets/b.png").is_none());
    for name in names {
        let path = format!("assets/{name}");
        let bytes = app.images.files.get_mut(&path).unwrap();
        let end = bytes.pop().unwrap();
        let error = decode(&encode(&app, &plan).unwrap()).unwrap_err();
        assert!(error.contains(&path), "{error}");
        let error = load(&app).err().expect("truncated IEND");
        assert!(error.contains(&path), "{error}");
        app.images.files.get_mut(&path).unwrap().push(end);
    }
}

#[test]
fn seeded_image_admission_keeps_conditional_and_changing_sources_lazy() {
    let root = gallery(&["a.png", "b.png", "c.png", "d.png"]);
    std::fs::copy(
        root.path().join("assets/a.png"),
        root.path().join("assets/e.png"),
    )
    .unwrap();
    let plan = contract::compile(
        r#"component App:
  state on = false
  view:
    column:
      image "assets/a.png"
      if on:
        image "assets/b.png"
      image (on ? "assets/c.png" : "assets/d.png")
      image "assets/e.png"
"#,
    )
    .unwrap();
    let app = describe(root.path(), &plan, false).unwrap();
    let bytes = encode(&app, &plan).unwrap();
    let (mut window, _) = exact_linux_api::open_window::<false, false>(&bytes).unwrap();
    assert!(window.images.take_initial("assets/a.png").is_some());
    // The two identical files share the first file's pixels.
    for path in [
        "assets/b.png",
        "assets/c.png",
        "assets/d.png",
        "assets/e.png",
    ] {
        assert!(window.images.take_initial(path).is_none(), "{path}");
    }
}

#[test]
fn seeded_image_budget_counts_pixels_even_for_an_unselected_source() {
    let dir = tempfile::tempdir().unwrap();
    let assets = dir.path().join("assets");
    std::fs::create_dir(&assets).unwrap();
    let plan = contract::compile(
        r#"component App:
  state on = false
  view:
    column:
      image "assets/a.png"
      image (on ? "assets/b.png" : "assets/c.png")
"#,
    )
    .unwrap();
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 2048, 2048);
    encoder.set_depth(png::BitDepth::One);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&vec![0; 2048 * 256]).unwrap();
    writer.finish().unwrap();
    for name in ["a.png", "b.png", "c.png"] {
        std::fs::write(assets.join(name), &bytes).unwrap();
    }
    let error = describe(dir.path(), &plan, false).unwrap_err();
    assert!(error.contains("8 megapixels"), "{error}");

    // The unselected file has the same length as the first, but a corrupt signature.
    bytes[0] ^= 1;
    std::fs::write(assets.join("b.png"), bytes).unwrap();
    let error = describe(dir.path(), &plan, false).unwrap_err();
    assert!(error.contains("assets/b.png"), "{error}");
}

#[test]
fn seeded_png_expansion_preserves_each_sample_and_alpha() {
    use png::ColorType::*;
    let colors = [1, 2, 3, 255, 4, 5, 6, 255];
    for (format, input, expected) in [
        (Rgb, &[1, 2, 3, 4, 5, 6][..], colors),
        (Rgba, &[1, 2, 3, 0, 4, 5, 6, 7], [1, 2, 3, 0, 4, 5, 6, 7]),
        (Grayscale, &[1, 5], [1, 1, 1, 255, 5, 5, 5, 255]),
        (GrayscaleAlpha, &[1, 7, 5, 0], [1, 1, 1, 7, 5, 5, 5, 0]),
    ] {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
        encoder.set_color(format);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(input).unwrap();
        writer.finish().unwrap();
        let image = exact_linux_api::png(&bytes).unwrap();
        assert_eq!(image.rgba, expected, "{format:?}");
    }
}

#[test]
fn seeded_png_expansion_keeps_row_and_pass_order() {
    // Three by two grayscale pixels. The interlace passes deliver 1, 3, 2, 4, 5, 6.
    let interlaced = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 3, 0, 0, 0, 2, 8, 0,
        0, 0, 1, 207, 24, 9, 80, 0, 0, 0, 18, 73, 68, 65, 84, 120, 218, 99, 96, 100, 96, 102, 96,
        98, 96, 97, 101, 3, 0, 0, 78, 0, 22, 203, 83, 2, 208, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66,
        96, 130,
    ];
    let mut plain = Vec::new();
    let mut writer = png::Encoder::new(&mut plain, 3, 2).write_header().unwrap();
    writer.write_image_data(&[1, 2, 3, 4, 5, 6]).unwrap();
    writer.finish().unwrap();
    for file in [&plain[..], &interlaced[..]] {
        let image = exact_linux_api::png(file).unwrap();
        assert_eq!((image.width, image.height), (3, 2));
        let expected: Vec<_> = (1..=6).flat_map(|v| [v, v, v, 255]).collect();
        assert_eq!(image.rgba, expected);
        assert!(exact_linux_api::png(&file[..file.len() - 12]).is_err());
    }
}
