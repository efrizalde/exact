#[test]
fn seeded_release_pngs_keep_samples_and_never_grow() {
    use png::ColorType::{Grayscale, GrayscaleAlpha, Rgb, Rgba};
    let mut images = exact_linux_api::Images::default();
    for (w, h, color) in [
        (63, 31, Rgb),
        (63, 31, Rgba),
        (127, 47, Grayscale),
        (257, 257, Grayscale),
        (257, 257, GrayscaleAlpha),
        (257, 257, Rgb),
        (257, 257, Rgba),
    ] {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, w, h);
        encoder.set_color(color);
        encoder.set_compression(png::Compression::NoCompression);
        let mut writer = encoder.write_header().unwrap();
        let pixels = (0..(w * h) as usize * color.samples())
            .map(|i| i as u8)
            .collect::<Vec<_>>();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        for suffix in ["a", "b"] {
            images
                .files
                .insert(format!("assets/{w}-{color:?}-{suffix}.png"), bytes.clone());
        }
    }
    let source = images.files.clone();
    let photo = source.values().next().unwrap().clone();
    super::compact_pngs(&mut images);
    for (path, original) in source {
        let packed = &images.files[&path];
        assert!(packed.len() < original.len(), "{path}");
        let before = exact_linux_api::png(&original).unwrap();
        let after = exact_linux_api::png(packed).unwrap();
        assert_eq!((after.width, after.height), (before.width, before.height));
        assert_eq!(after.rgba, before.rgba);
    }
    images.files.insert("assets/sample.jpg".into(), photo);
    let packed = images.files.clone();
    super::compact_pngs(&mut images);
    assert_eq!(images.files, packed);

    // Expanding these one-bit samples to bytes would grow the file.
    let mut tiny = Vec::new();
    let mut encoder = png::Encoder::new(&mut tiny, 256, 8);
    encoder.set_depth(png::BitDepth::One);
    encoder.set_filter(png::Filter::NoFilter);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&(0..=255).collect::<Vec<u8>>())
        .unwrap();
    writer.finish().unwrap();
    images.files.insert("assets/gray.png".into(), tiny.clone());
    super::compact_pngs(&mut images);
    assert_eq!(images.files["assets/gray.png"], tiny);

    let mut tagged = Vec::new();
    let mut encoder = png::Encoder::new(&mut tagged, 63, 31);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_compression(png::Compression::NoCompression);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[117; 63 * 31 * 3]).unwrap();
    writer.finish().unwrap();
    images
        .files
        .insert("assets/tagged.png".into(), tagged.clone());
    super::compact_pngs(&mut images);
    assert_eq!(images.files["assets/tagged.png"], tagged);

    let cut = images.files.values_mut().next().unwrap();
    cut.truncate(cut.len() - 12);
    assert!(super::refilter_png(cut).is_none());
    let damaged = images.files.clone();
    super::compact_pngs(&mut images);
    assert_eq!(images.files, damaged);
}

#[test]
fn seeded_release_pngs_shrink_a_balanced_gradient() {
    for side in [256, 1024] {
        let mut input = Vec::new();
        let mut encoder = png::Encoder::new(&mut input, side, side);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_compression(png::Compression::Balanced);
        encoder.set_filter(png::Filter::Sub);
        let mut writer = encoder.write_header().unwrap();
        let scale = side - 1;
        let pixels: Vec<_> = (0..side)
            .flat_map(|y| {
                (0..side).flat_map(move |x| {
                    [
                        (x * 255 / scale) as u8,
                        (y * 255 / scale) as u8,
                        (x * y * 255 / (scale * scale)) as u8,
                    ]
                })
            })
            .collect();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        let packed = super::refilter_png(&input).expect("the gradient should shrink");
        assert!(packed.len() < input.len());
        assert!(
            packed.len() <= 28 * 1024,
            "{} bytes for {side} square",
            packed.len()
        );
        assert_eq!(
            exact_linux_api::png(&packed).unwrap().rgba,
            exact_linux_api::png(&input).unwrap().rgba
        );
    }
}

#[test]
fn presenter_verification_and_handoff_keep_their_scopes() {
    use exact_linux_api::{MotionWindow as Window, Provider::*, World as Scene};
    let handoff = [
        DrawingActivities,
        World(Scene::ChronoBounce),
        World(Scene::VectorSwarm),
        World(Scene::PlantLife),
        Regions,
        Script,
        MotionWindow(Window::Script),
        Facts,
        TimedFacts,
        Queries,
        Activities,
        ActivityQueries,
        TimedQueries,
    ];
    let verify_only = [
        AccountScript,
        OriginScript,
        Account,
        Providers,
        Documents,
        MotionWindow(Window::Documents),
    ];
    let ordinary = [
        Plain,
        Live,
        Transfer,
        Commands,
        Origin,
        Motion,
        Local,
        Reads,
        Sends,
        LocalCommands,
        ReadsCommands,
        SendsCommands,
        MotionWindow(Window::Commands),
        MotionWindow(Window::Local),
        MotionWindow(Window::Reads),
        MotionWindow(Window::Sends),
    ];
    for provider in handoff.into_iter().chain(verify_only).chain(ordinary) {
        assert_eq!(
            super::can_prelaunch(provider),
            handoff.contains(&provider),
            "{provider:?}"
        );
        let verify = handoff.contains(&provider) || verify_only.contains(&provider);
        assert_eq!(
            super::needs_verification(provider, false),
            verify,
            "{provider:?}"
        );
        assert_eq!(
            super::needs_verification(provider, true),
            verify || provider == Origin,
            "{provider:?} with routes"
        );
    }
}

#[test]
fn seeded_local_notebook_uses_checked_typescript_imports() {
    notebook_script("fixtures/local", "exact-linux-origin-script");
}

#[test]
fn seeded_account_notes_uses_checked_typescript_imports() {
    notebook_script("release", "exact-linux-account-script");
}

fn notebook_script(path: &str, runner: &str) {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let fixture = super::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../apps/notes")
        .join(path);
    fs::copy(fixture.join("app.json"), root.join("app.json")).unwrap();
    let source = fs::read_to_string(fixture.join("app.contract")).unwrap();
    let source = source
        .replace(
            "  resource wall",
            "  resource summary = heading(draft) as shape string else empty()\n  resource wall",
        )
        .replace("    column gap=8:", "    column gap=8:\n      text summary");
    fs::write(root.join("app.contract"), source).unwrap();
    fs::write(
        root.join("app.ts"),
        r#"import type { TypeScriptSources } from "./app.contract";
import { preview } from "./preview";
export const heading: TypeScriptSources["heading"] = preview;"#,
    )
    .unwrap();
    let build = || super::compile(root, false, None);
    let module = root.join("preview.ts");
    fs::write(&module, "export const preview = (s: string) => s.trim();").unwrap();
    if exact_js_ts_build::Tools::resolve().is_err() {
        assert!(build().err().unwrap().contains("EXACT_TS_TOOLS_DIR"));
        return;
    }
    let extra = root.join("app.ibc");
    fs::write(&extra, "extra bytecode").unwrap();
    assert!(build().err().unwrap().contains("bytecode"));
    fs::remove_file(extra).unwrap();
    let (app, plan, _) = build().unwrap();
    let presenter = app.provider(&plan);
    assert_eq!(presenter.runner(), runner);
    assert!(super::needs_verification(presenter, false));
    assert!(!super::can_prelaunch(presenter));
    fs::write(
        module,
        "export const preview = (s: string): string => s.length;",
    )
    .unwrap();
    assert!(build().err().unwrap().contains("app.ts"));
}
