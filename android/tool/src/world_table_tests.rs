use crate::hybrid_verify::{resolve_expectations, verify_hybrid_with, HybridVerifyOptions};
use crate::hybrid_verify_tests::{
    build_zip, minimal_dex, minimal_plan_bytes, valid_shader_bundle, MockTools,
};
use crate::{generate_world_table, tests::elf, workspace, Baker};
use std::fs;
use std::path::Path;
use std::process::Command;

fn declare(app: &Path, package: &str) {
    let json = serde_json::json!({"app":{"id":"org.example.cup"},"worlds":{"world":package}});
    fs::write(app.join("app.json"), json.to_string()).unwrap();
}

#[test]
fn seeded_app_world_without_a_baker_names_the_package_and_fix() {
    let root = workspace().unwrap();
    for (declaration, fix) in [
        (r#"renderer = "baked""#, "bake_shaders"),
        (r#"renderer = "none""#, "renderer"),
        (r#"renderer = "unknown""#, "renderer"),
        ("", "renderer"),
        ("renderer = \"baked\"\nassets = 1", "assets"),
        ("renderer = \"baked\"\ncapabilities = 1", "capabilities"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path();
        let out = app.join("world-table");
        declare(app, "exact-game-teacup");
        let options = HybridVerifyOptions {
            app_dir: Some(app.into()),
            ..Default::default()
        };
        if fix != "bake_shaders" {
            fs::create_dir(app.join("examples")).unwrap();
            fs::write(app.join("examples/bake_shaders.rs"), "").unwrap();
        }
        fs::write(
            app.join("Cargo.toml"),
            format!("[package]\nname = \"exact-game-teacup\"\n[package.metadata.exact.world]\n{declaration}\n"),
        )
        .unwrap();
        let error = generate_world_table(&root, app, &out).unwrap_err();
        assert!(
            error.contains("exact-game-teacup") && error.contains(fix),
            "{error}"
        );
        assert_eq!(resolve_expectations(&options).unwrap_err(), error);
        assert!(!out.exists());
    }
}

#[test]
fn app_world_and_renamed_path_dependency_use_their_own_baker_and_verifier() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path();
    let root = workspace().unwrap();
    let out = app.join("world-table");
    let options = HybridVerifyOptions {
        app_dir: Some(app.into()),
        unstripped_surface: Some("surface.so".into()),
        ..Default::default()
    };
    let mut tools = MockTools::world("org.example.cup", false);
    tools
        .surface_symbols
        .push_str("0003 t exact_game_greybox::hosted_world\n");
    for (package, stem, path) in [
        ("exact-game-teacup", "teacup", "."),
        ("drift", "drift", "game = cup"),
    ] {
        declare(app, package);
        let dir = app.join(path);
        if path != "." {
            fs::write(
                app.join("Cargo.toml"),
                format!("[dependencies]\ncup = {{ package = \"{package}\", path = \"{path}\" }}"),
            )
            .unwrap();
        }
        fs::create_dir_all(dir.join("examples")).unwrap();
        fs::write(dir.join("examples/bake_shaders.rs"), "").unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            format!(
                r#"[package]
name = "{package}"
[package.metadata.exact.world]
renderer = "baked"
[dependencies]
source = {{ package = "exact-game-greybox", path = "../greybox" }}
[dev-dependencies]
exact-game-drift = "1"
"#
            ),
        )
        .unwrap();
        let generated = generate_world_table(&root, app, &out).unwrap().unwrap();
        assert_eq!(generated.baker, Baker::Shaders);
        assert_eq!(generated.package_dir, dir.canonicalize().unwrap());
        assert_eq!(generated.spec.stem, stem);
        let row = fs::read_to_string(out.join("src/lib.rs")).unwrap();
        assert_eq!(row.matches("hosted: ").count(), 1);
        assert!(row.contains(&format!(
            "hosted: {}::hosted_world",
            package.replace('-', "_")
        )));

        let expected = resolve_expectations(&options).unwrap();
        let world = expected.world.as_ref().unwrap();
        assert_eq!(world.spec, generated.spec);
        assert_eq!(world.baker, generated.baker);
        let mut cargo = Command::new("cargo");
        let name = format!("assets/{stem}.shaders");
        world.verify_command(&mut cargo, Path::new(&name), None);
        let manifest = generated.package_dir.join("Cargo.toml");
        assert!(cargo.get_args().eq([
            "run",
            "--offline",
            "--locked",
            "--manifest-path",
            manifest.to_str().unwrap(),
            "-p",
            package,
            "--example",
            "bake_shaders",
            "--",
            "--verify",
            "vulkan",
            &name,
        ]));

        let so = elf(16384);
        let dex = minimal_dex("Ldev/exact/shell/ExactWorldSurface;");
        let apk = |bundle: &[u8]| {
            build_zip(
                &[
                    ("AndroidManifest.xml", b"manifest", 0),
                    ("resources.arsc", b"res", 0),
                    ("classes.dex", &dex, 0),
                    ("assets/app.plan", minimal_plan_bytes(), 0),
                    ("assets/world.name", stem.as_bytes(), 0),
                    (&name, bundle, 0),
                    ("lib/arm64-v8a/libexact_android.so", &so, 0),
                    ("lib/arm64-v8a/libexact_surface.so", &so, 0),
                ],
                true,
            )
        };
        let valid = apk(&valid_shader_bundle());
        verify_hybrid_with(&valid, &options, &expected, &tools).unwrap();
        let error = verify_hybrid_with(&apk(b"altered"), &options, &expected, &tools).unwrap_err();
        assert!(
            error.contains(package) && error.contains("rebake"),
            "{error}"
        );
        let mut needs_assets = expected.clone();
        needs_assets.world.as_mut().unwrap().baker = Baker::Assets;
        let error = verify_hybrid_with(&valid, &options, &needs_assets, &tools).unwrap_err();
        assert!(error.contains(&format!("assets/{stem}.assets")), "{error}");
        let mut leaked = MockTools::world("org.example.cup", false);
        leaked
            .surface_symbols
            .push_str("0004 t exact_game_drift::hosted_world\n");
        let error = verify_hybrid_with(&valid, &options, &expected, &leaked).unwrap_err();
        assert!(error.contains("exact_game_drift::"), "{error}");
    }
}
