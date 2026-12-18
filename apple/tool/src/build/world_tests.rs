use super::*;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "exact-apple-world-table-{name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// The table crate written for an app: its dependencies by name and path,
/// and its source.
fn written(manifest: &Path) -> (BTreeMap<String, PathBuf>, String) {
    let text = fs::read_to_string(manifest).unwrap();
    let value: toml::Value = toml::from_str(&text).unwrap();
    let dependencies = value["dependencies"]
        .as_table()
        .unwrap()
        .iter()
        .map(|(name, entry)| {
            let path = PathBuf::from(entry["path"].as_str().unwrap());
            (name.clone(), path.canonicalize().unwrap())
        })
        .collect();
    let source = fs::read_to_string(manifest.with_file_name("lib.rs")).unwrap();
    (dependencies, source)
}

/// What Plant Life's table must be: `world` mounting the package its
/// manifest names, which is linked from the app's own path, beside the
/// world unit and nothing else.
fn plant_life_table(
    worlds: &BTreeMap<String, String>,
    name: &str,
) -> std::result::Result<(), String> {
    let root = root();
    let app_dir = root.join("apps/plant-life");
    let out = scratch(name);
    let manifest = table_crate(&root, &app_dir, worlds, &out).map_err(|e| e.to_string())?;
    let (dependencies, source) = written(&manifest);
    let want: BTreeMap<String, PathBuf> = [
        ("exact-apple-world", "apple/world"),
        ("exact-game-plant-life", "game/fixtures/plant-life"),
    ]
    .into_iter()
    .map(|(name, path)| (name.to_string(), root.join(path).canonicalize().unwrap()))
    .collect();
    let rows: Vec<&str> = source.lines().filter(|l| l.contains("=>")).collect();
    let _ = fs::remove_dir_all(&out);
    if dependencies != want {
        return Err(format!("the table links {dependencies:?}"));
    }
    if rows != [r#"    "world" => exact_game_plant_life::apple_world,"#] {
        return Err(format!("the table's rows are {rows:?}"));
    }
    Ok(())
}

fn plant_life_worlds() -> BTreeMap<String, String> {
    let app = fs::read_to_string(root().join("apps/plant-life/app.json")).unwrap();
    publication::worlds(&serde_json::from_str(&app).unwrap()).unwrap()
}

#[test]
fn plant_lifes_table_mounts_its_declared_world_and_links_only_its_package() {
    let worlds = plant_life_worlds();
    assert_eq!(worlds.len(), 1, "{worlds:?}");
    plant_life_table(&worlds, "declared").unwrap();
}

#[test]
fn greybox_resolves_as_a_baked_apple_world() {
    let root = root();
    let out = scratch("greybox");
    let worlds = BTreeMap::from([("world".to_string(), "exact-game-greybox".to_string())]);
    let (manifest, dirs) = table_crate_with_dirs(&root, &out, &worlds, &out).unwrap();
    let (_, source) = written(&manifest);
    let _ = fs::remove_dir_all(out);
    assert!(source.contains(r#""world" => exact_game_greybox::apple_world,"#));
    assert_eq!(
        world_audit::resolve_renderer_policy(&dirs["world"], &worlds["world"]).unwrap(),
        WorldRendererPolicy::Baked
    );
}

/// Seed: a table that also names a world the manifest does not declare.
#[test]
fn seeded_table_with_an_undeclared_world_is_refused() {
    let mut worlds = plant_life_worlds();
    worlds.insert("garden".into(), "exact-game-plant-life".into());
    let why = plant_life_table(&worlds, "undeclared").unwrap_err();
    assert!(why.starts_with("the table's rows are"), "{why}");
}

#[test]
fn a_world_package_the_app_does_not_depend_on_is_refused_by_name() {
    let worlds = BTreeMap::from([("world".to_string(), "exact-game-unlisted".to_string())]);
    let out = scratch("unlisted");
    let why = table_crate(&root(), &root().join("apps/plant-life"), &worlds, &out)
        .unwrap_err()
        .to_string();
    let _ = fs::remove_dir_all(&out);
    assert!(
        why.contains("exact-game-unlisted") && why.contains("fix:"),
        "{why}"
    );
}

#[test]
fn the_app_patches_are_kept_with_their_paths_from_the_app() {
    let root = root();
    let out = scratch("patches");
    let fixture_app = out.join("app");
    fs::create_dir_all(&fixture_app).unwrap();
    let plant_life = root.join("game/fixtures/plant-life");
    let patch_target = root.join("game/data");
    fs::write(
        fixture_app.join("Cargo.toml"),
        format!(
            "[package]\nname = \"patch-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nexact-game-plant-life = {{ path = {:?} }}\n\n[patch.crates-io]\nexact-game-data = {{ path = {:?} }}\n",
            plant_life.display().to_string(),
            patch_target.display().to_string(),
        ),
    )
    .unwrap();
    let manifest = table_crate(&root, &fixture_app, &plant_life_worlds(), &out).unwrap();
    let value: toml::Value = toml::from_str(&fs::read_to_string(&manifest).unwrap()).unwrap();
    let rebased = PathBuf::from(
        value["patch"]["crates-io"]["exact-game-data"]["path"]
            .as_str()
            .unwrap(),
    );
    let _ = fs::remove_dir_all(&out);
    assert_eq!(
        rebased.canonicalize().unwrap(),
        patch_target.canonicalize().unwrap()
    );
}

#[test]
fn a_surface_name_is_written_as_a_rust_string() {
    let worlds = BTreeMap::from([("a \"b\"".to_string(), "pkg-x".to_string())]);
    assert!(table_source(&worlds)
        .unwrap()
        .contains(r#"    "a \"b\"" => pkg_x::apple_world,"#));
    let bad = BTreeMap::from([("world".to_string(), "9lives".to_string())]);
    assert!(table_source(&bad).is_err());
}

/// ChronoBounce's world crate lives in `game/fixtures/chronobounce` and
/// resolves cleanly from `game/Cargo.toml` without requiring an app-side
/// `Cargo.toml` (`LLP 1221.000` D2.2).
#[test]
fn chronobounce_resolves_its_split_world_crate_from_game_workspace() {
    let root = root();
    let app_dir = root.join("apps/chronobounce");
    let app_json = fs::read_to_string(app_dir.join("app.json")).unwrap();
    let worlds = publication::worlds(&serde_json::from_str(&app_json).unwrap()).unwrap();
    assert_eq!(
        worlds.get("world").map(String::as_str),
        Some("chronobounce")
    );
    let out = scratch("chronobounce");
    let manifest = table_crate(&root, &app_dir, &worlds, &out).unwrap();
    let (dependencies, source) = written(&manifest);
    let want: BTreeMap<String, PathBuf> = [
        ("exact-apple-world", "apple/world"),
        ("chronobounce", "game/fixtures/chronobounce"),
    ]
    .into_iter()
    .map(|(name, path)| (name.to_string(), root.join(path).canonicalize().unwrap()))
    .collect();
    assert_eq!(dependencies, want);
    assert!(
        source.contains(r#"    "world" => chronobounce::apple_world,"#),
        "{source}"
    );
    // Compile, link, and mount ChronoBounce's generated table to verify real
    // `chronobounce::apple_world` export, `fire`, and `rewind` commands (LLP 1225.001 D3).
    let mut cargo_toml = fs::read_to_string(&manifest).unwrap();
    cargo_toml.push_str(&format!(
        "\n[dev-dependencies]\nexact-apple-world = {{ path = {:?}, features = [\"fixture\"] }}\n",
        root.join("apple/world").display().to_string()
    ));
    fs::write(&manifest, cargo_toml).unwrap();
    let mut lib_rs = fs::read_to_string(manifest.with_file_name("lib.rs")).unwrap();
    lib_rs.push_str(
        r#"
#[cfg(test)]
mod chronobounce_mount_check {
use super::exact_world_mount;
use exact_apple_world::ffi::{
    exact_world_close, exact_world_post_message, exact_world_take_record,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

extern "C" fn on_signal(_: usize) {}
extern "C" fn on_release(ctx: usize) {
    let count = unsafe { &*(ctx as *const AtomicUsize) };
    count.fetch_add(1, Ordering::SeqCst);
}

fn wait_record(handle: *mut exact_apple_world::ffi::ExactWorldHandle, needle: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut buf = vec![0u8; 65_536];
    let mut last = String::new();
    while Instant::now() < deadline {
        let n = unsafe { exact_world_take_record(handle, buf.as_mut_ptr(), buf.len()) };
        if n > 0 {
            let s = String::from_utf8(buf[..n].to_vec()).unwrap();
            if s.contains(needle) {
                return s;
            }
            last = s;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for record containing {needle:?}; last={last:?}");
}

#[test]
fn mounts_chronobounce_and_runs_fire_and_rewind() {
    let released = AtomicUsize::new(0);
    let good = b"world";
    let handle = unsafe {
        exact_world_mount(
            good.as_ptr(),
            good.len(),
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            64,
            64,
            1.0,
            (&released as *const AtomicUsize) as usize,
            Some(on_signal),
            Some(on_release),
        )
    };
    assert!(!handle.is_null(), "ChronoBounce 'world' must mount");
    let init = wait_record(handle, "\"shotsLeft\":5");
    assert!(init.contains("\"chimesRemaining\":5"), "{init}");

    let fire = b"fire";
    assert!(unsafe { exact_world_post_message(handle, fire.as_ptr(), fire.len()) });
    let after_fire = wait_record(handle, "\"shotsLeft\":4");
    assert!(after_fire.contains("\"shotsLeft\":4"), "{after_fire}");

    let rewind = b"rewind";
    assert!(unsafe { exact_world_post_message(handle, rewind.as_ptr(), rewind.len()) });
    let after_rewind = wait_record(handle, "\"shardsCarried\":1");
    assert!(after_rewind.contains("\"score\":50"), "{after_rewind}");

    unsafe { exact_world_close(handle) };
    let deadline = Instant::now() + Duration::from_secs(5);
    while released.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(released.load(Ordering::SeqCst), 1);
}
}
"#,
    );
    fs::write(manifest.with_file_name("lib.rs"), lib_rs).unwrap();
    let target_dir = root.join("target/apple-world-table-check");
    let status = Command::new("cargo")
        .args([
            "test",
            "--offline",
            "--manifest-path",
            &manifest.display().to_string(),
            "--lib",
            "chronobounce_mount_check::mounts_chronobounce_and_runs_fire_and_rewind",
            "--",
            "--exact",
        ])
        .env("CARGO_TARGET_DIR", &target_dir)
        .status()
        .expect("spawn cargo test for ChronoBounce generated world table");
    let _ = fs::remove_dir_all(&out);
    assert!(
        status.success(),
        "generated ChronoBounce world table failed to compile/link/mount"
    );
}

/// An app declaring its own Cargo package in `app.json`'s `worlds` maps
/// `[package].name` to the app directory without a self-dependency cycle.
#[test]
fn self_packaged_world_resolves_without_a_self_cycle() {
    let root = root();
    let out = scratch("self-world");
    let app_dir = out.join("app");
    fs::create_dir_all(&app_dir).unwrap();
    fs::write(
        app_dir.join("Cargo.toml"),
        "[package]\nname = \"custom-world\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    let worlds = BTreeMap::from([("world".to_string(), "custom-world".to_string())]);
    let manifest = table_crate(&root, &app_dir, &worlds, &out).unwrap();
    let (dependencies, source) = written(&manifest);
    let want: BTreeMap<String, PathBuf> = [
        (
            "exact-apple-world".to_string(),
            root.join("apple/world").canonicalize().unwrap(),
        ),
        ("custom-world".to_string(), app_dir.canonicalize().unwrap()),
    ]
    .into_iter()
    .collect();
    let _ = fs::remove_dir_all(&out);
    assert_eq!(dependencies, want);
    assert!(
        source.contains(r#"    "world" => custom_world::apple_world,"#),
        "{source}"
    );
}

#[cfg(unix)]
#[test]
fn a_game_linked_into_the_table_keeps_its_path_to_the_same_apple_world() {
    let root = root();
    let out = scratch("engine-link");
    let app = out.join("app");
    fs::create_dir_all(&app).unwrap();
    let engine = app.join("engine");
    std::os::unix::fs::symlink(&root, &engine).unwrap();
    let worlds = BTreeMap::from([("world".to_string(), "dice".to_string())]);
    let host = |section: &str, selected: &BTreeMap<String, String>| {
        let manifest = format!(
            r#"[package]
name = "dice"
[{section}]
exact-apple-world = {{ path = "engine/apple/world" }}
"#
        );
        fs::write(app.join("Cargo.toml"), manifest).unwrap();
        let table = table_crate(&root, &app, selected, &out).unwrap();
        let doc: toml::Value = toml::from_str(&fs::read_to_string(table).unwrap()).unwrap();
        let entry = &doc["dependencies"]["exact-apple-world"];
        PathBuf::from(entry["path"].as_str().unwrap())
    };
    let apple = r#"target.'cfg(target_vendor = "apple")'.dependencies"#;
    assert_eq!(host("dependencies", &worlds), engine.join("apple/world"));
    assert_eq!(host(apple, &worlds), engine.join("apple/world"));
    assert_eq!(
        host("dependencies", &plant_life_worlds()),
        root.join("apple/world")
    );
    fs::remove_file(&engine).unwrap();
    fs::create_dir_all(engine.join("apple/world")).unwrap();
    assert_eq!(host("dependencies", &worlds), root.join("apple/world"));
    fs::remove_dir_all(out).unwrap();
}

#[test]
fn reserved_world_table_package_name_is_refused() {
    let out = scratch("reserved");
    let worlds = BTreeMap::from([("world".to_string(), TABLE_PACKAGE.to_string())]);
    let why = table_crate(&root(), &root().join("apps/chronobounce"), &worlds, &out)
        .unwrap_err()
        .to_string();
    let _ = fs::remove_dir_all(&out);
    assert!(why.contains("reserved"), "{why}");
}

/// Compiles and links Plant Life's generated world table, mounts `"world"`
/// through its exported `exact_world_mount`, confirms Plant Life produces a
/// live record, and confirms an undeclared surface name is rejected.
#[test]
fn plant_lifes_generated_world_table_compiles_mounts_world_and_rejects_undeclared() {
    let root = root();
    let app_dir = root.join("apps/plant-life");
    let worlds = plant_life_worlds();
    let out = scratch("plant-life-link");
    let manifest = table_crate(&root, &app_dir, &worlds, &out).unwrap();
    // Append a test harness to the generated table crate enabling the
    // headless fixture host only for this test run.
    let mut cargo_toml = fs::read_to_string(&manifest).unwrap();
    cargo_toml.push_str(&format!(
        "\n[dev-dependencies]\nexact-apple-world = {{ path = {:?}, features = [\"fixture\"] }}\n",
        root.join("apple/world").display().to_string()
    ));
    fs::write(&manifest, cargo_toml).unwrap();
    let mut lib_rs = fs::read_to_string(manifest.with_file_name("lib.rs")).unwrap();
    lib_rs.push_str(
        r#"
#[cfg(test)]
mod link_check {
use super::exact_world_mount;
use exact_apple_world::ffi::{exact_world_close, exact_world_ended, exact_world_take_record, exact_world_take_refusal};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

extern "C" fn on_signal(_: usize) {}
extern "C" fn on_release(ctx: usize) {
    let count = unsafe { &*(ctx as *const AtomicUsize) };
    count.fetch_add(1, Ordering::SeqCst);
}

#[test]
fn mounts_declared_world_and_rejects_undeclared() {
    let rejected = AtomicUsize::new(0);
    let bad = b"garden";
    let null_handle = unsafe {
        exact_world_mount(
            bad.as_ptr(),
            bad.len(),
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            64,
            64,
            1.0,
            (&rejected as *const AtomicUsize) as usize,
            Some(on_signal),
            Some(on_release),
        )
    };
    assert!(!null_handle.is_null(), "undeclared surface returns ended diagnostic handle");
    assert!(unsafe { exact_world_ended(null_handle) });
    let mut rbuf = [0u8; 256];
    let rlen = unsafe { exact_world_take_refusal(null_handle, rbuf.as_mut_ptr(), rbuf.len()) };
    let rmsg = String::from_utf8(rbuf[..rlen].to_vec()).unwrap();
    assert!(rmsg.contains("garden"), "expected undeclared surface name in refusal: {rmsg}");
    unsafe { exact_world_close(null_handle) };
    assert_eq!(rejected.load(Ordering::SeqCst), 1);

    let released = AtomicUsize::new(0);
    let good = b"world";
    let handle = unsafe {
        exact_world_mount(
            good.as_ptr(),
            good.len(),
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            64,
            64,
            1.0,
            (&released as *const AtomicUsize) as usize,
            Some(on_signal),
            Some(on_release),
        )
    };
    assert!(!handle.is_null(), "declared surface 'world' must mount");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut record = None;
    let mut buf = vec![0u8; 65_536];
    while Instant::now() < deadline {
        let n = unsafe { exact_world_take_record(handle, buf.as_mut_ptr(), buf.len()) };
        if n > 0 {
            record = Some(String::from_utf8(buf[..n].to_vec()).unwrap());
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let json = record.expect("Plant Life emitted its initial HUD record");
    assert!(json.contains("\"coins\":20"), "{json}");
    unsafe { exact_world_close(handle) };
    let release_deadline = Instant::now() + Duration::from_secs(5);
    while released.load(Ordering::SeqCst) == 0 && Instant::now() < release_deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(released.load(Ordering::SeqCst), 1);
}
}
"#,
    );
    fs::write(manifest.with_file_name("lib.rs"), lib_rs).unwrap();
    let target_dir = root.join("target/apple-world-table-check");
    let status = Command::new("cargo")
        .args([
            "test",
            "--offline",
            "--manifest-path",
            &manifest.display().to_string(),
            "--lib",
            "link_check::mounts_declared_world_and_rejects_undeclared",
            "--",
            "--exact",
        ])
        .env("CARGO_TARGET_DIR", &target_dir)
        .status()
        .expect("spawn cargo test for generated world table");
    let _ = fs::remove_dir_all(&out);
    assert!(
        status.success(),
        "generated Plant Life world table failed to compile/link/mount"
    );
}

#[test]
fn table_manifest_uses_game_release_profile_and_lockfile() {
    let root = root();
    let out = scratch("profile-unwind");
    let manifest = table_crate(
        &root,
        &root.join("apps/plant-life"),
        &plant_life_worlds(),
        &out,
    )
    .unwrap();
    let value: toml::Value = toml::from_str(&fs::read_to_string(&manifest).unwrap()).unwrap();
    let release = &value["profile"]["release"];
    assert_eq!(release["overflow-checks"].as_bool(), Some(true));
    assert_eq!(release["panic"].as_str(), Some("unwind"));
    assert!(
        manifest.with_file_name("Cargo.lock").is_file(),
        "generated world table must copy game/Cargo.lock"
    );
    let _ = fs::remove_dir_all(&out);
}

#[test]
fn ld_r_isolation_command_and_symbol_audit_enforce_world_only_exports() {
    assert_eq!(
        darwin_platform("aarch64-apple-ios"),
        Some(("arm64", "ios", "16.0", "iphoneos"))
    );
    assert_eq!(
        darwin_platform("aarch64-apple-ios-sim"),
        Some(("arm64", "ios-simulator", "16.0", "iphonesimulator"))
    );
    let args = ld_r_args(
        Path::new("/tmp/libw.a"),
        Path::new("/tmp/world.o"),
        "arm64",
        "ios-simulator",
        "16.0",
        "18.0",
    );
    assert!(args
        .windows(2)
        .any(|w| w == ["-exported_symbol", "_exact_world_*"]));
    assert!(args.windows(2).any(|w| w == ["-force_load", "/tmp/libw.a"]));
    let expected = world_audit::expected_world_exports(header()).unwrap();
    let mut globals = expected.clone();
    globals.extend([
        "_rust_eh_personality".to_owned(),
        "___rust_alloc".to_owned(),
    ]);
    let leaked = world_audit::verify_isolated_exports(&globals, &expected)
        .unwrap_err()
        .to_string();
    assert!(
        leaked.contains("_rust_eh_personality") && leaked.contains("___rust_alloc"),
        "{leaked}"
    );
}

/// Wave 0 linked-binary falsification gate (LLP 1221.000 D3.3): builds a real
/// release world staticlib with `overflow-checks = true` + `panic = "unwind"`,
/// prelinks it with `xcrun ld -r -exported_symbol _exact_world_*`, verifies
/// zero leaked global symbols, links it alongside a second C object defining
/// conflicting `_rust_eh_personality` and `___rust_alloc` (simulating `#![no_std]`
/// `apple/src/no_std_rt.rs`), runs the linked Mach-O executable, triggers a
/// release integer overflow inside a tick, and proves the host process stays
/// alive and reads the terminal refusal via `exact_world_take_refusal`.
#[cfg(target_os = "macos")]
#[test]
fn darwin_ld_r_isolates_unwind_world_and_contains_release_overflow() {
    let root = root();
    let out = scratch("darwin-ld-r-overflow");
    let world_pkg = out.join("overflow-world");
    let app_dir = out.join("app");
    fs::create_dir_all(world_pkg.join("src")).unwrap();
    fs::create_dir_all(&app_dir).unwrap();
    let apple_world = root.join("apple/world").canonicalize().unwrap();
    let game_core = root.join("game/core").canonicalize().unwrap();
    let game_host = root.join("game/host").canonicalize().unwrap();
    let game_mount = root.join("game/mount").canonicalize().unwrap();
    fs::write(
        world_pkg.join("Cargo.toml"),
        format!(
            r#"[package]
name = "overflow-world"
version = "0.1.0"
edition = "2021"

[dependencies]
exact-apple-world = {{ path = {:?}, features = ["fixture"] }}
exact-game-core = {{ path = {:?} }}
exact-game-host = {{ path = {:?} }}
exact-game-mount = {{ path = {:?} }}
"#,
            apple_world.display().to_string(),
            game_core.display().to_string(),
            game_host.display().to_string(),
            game_mount.display().to_string(),
        ),
    )
    .unwrap();
    fs::write(
        world_pkg.join("src/lib.rs"),
        r#"use exact_apple_world::{AppleDeviceEvent, HostedWorld, Sides, WorldSurface};
use exact_game_core::{Game, Identity, Input, Registration, Sim, World};
use exact_game_host::{Refusal, WallTime};
use exact_game_host::Made;

struct OverflowGame;
impl Game for OverflowGame {
type Args = u32;
fn registration() -> Registration {
    Registration::new()
}
fn setup(_: &mut World, _: &u32) {}
fn tick(_: &mut World, _: &Input, _: &u32) {
    let base = std::hint::black_box(u32::MAX);
    let _ = base + std::hint::black_box(1u32);
}
}

struct EmptySurface;
impl WorldSurface for EmptySurface {
fn command_topic(&self) -> &str {
    "cmd"
}
fn record(&mut self, _: &Sim) -> Option<String> {
    None
}
}

pub fn apple_world(
_args: &str,
kept: Option<&[u8]>,
at: WallTime,
sides: Sides,
) -> Result<Made<AppleDeviceEvent>, Refusal> {
HostedWorld::make::<OverflowGame>(
    0u32,
    1,
    Identity { logic: 0x0f10_0001, content: 0 },
    EmptySurface,
    sides,
    kept,
    at,
)
}
"#,
    )
    .unwrap();
    fs::write(
        app_dir.join("Cargo.toml"),
        format!(
            r#"[package]
name = "overflow-app"
version = "0.1.0"
edition = "2021"

[dependencies]
overflow-world = {{ path = {:?} }}
"#,
            world_pkg.display().to_string(),
        ),
    )
    .unwrap();

    let target = if cfg!(target_arch = "aarch64") {
        "aarch64-apple-darwin"
    } else {
        "x86_64-apple-darwin"
    };
    let worlds = BTreeMap::from([("world".to_string(), "overflow-world".to_string())]);
    let isolated = build_archive(&root, &app_dir, &worlds, target, &out).unwrap();
    assert_eq!(
        isolated.extension().and_then(|e| e.to_str()),
        Some("o"),
        "Darwin build_archive must return prelinked isolated .o"
    );

    // Link the isolated .o against a C host executable that ALSO defines
    // `rust_eh_personality` and `__rust_alloc` (simulating `#![no_std]` no_std_rt.rs).
    let host_c = out.join("host.c");
    let host_bin = out.join("host_bin");
    fs::write(
        &host_c,
        r#"#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include "exact_world.h"

// Conflicting runtime symbols mimicking `#![no_std]` apple/src/no_std_rt.rs:
int rust_eh_personality(void) { return 0; }
void *__rust_alloc(size_t size, size_t align) { (void)size; (void)align; return NULL; }

static void on_wake(uintptr_t ctx) { (void)ctx; }

int main(void) {
const char *surf = "world";
ExactWorldHandle *h = exact_world_mount(
    (const uint8_t *)surf, strlen(surf),
    NULL, 0, NULL, 64, 64, 1.0f, 0, on_wake, on_wake);
if (!h) { fprintf(stderr, "mount returned null\n"); return 2; }
// Wait up to 5s for the tick overflow to end the world cleanly.
for (int i = 0; i < 500 && !exact_world_ended(h); i++) { usleep(10000); }
if (!exact_world_ended(h)) {
    fprintf(stderr, "world did not end after overflow\n");
    exact_world_close(h);
    return 3;
}
uint8_t buf[512];
size_t n = exact_world_take_refusal(h, buf, sizeof(buf) - 1);
buf[n] = 0;
exact_world_close(h);
if (n == 0 || strstr((const char *)buf, "overflow") == NULL) {
    fprintf(stderr, "unexpected refusal (%zu): %s\n", n, (const char *)buf);
    return 4;
}
printf("CONTAINED: %s\n", (const char *)buf);
return 0;
}
"#,
    )
    .unwrap();
    let include_dir = root.join("apple/world/include");
    let cc = Command::new("xcrun")
        .args(["clang", "-I"])
        .arg(&include_dir)
        .arg(&host_c)
        .arg(&isolated)
        .args([
            "-framework",
            "Foundation",
            "-framework",
            "Metal",
            "-framework",
            "MetalPerformanceShaders",
            "-framework",
            "CoreGraphics",
            "-framework",
            "QuartzCore",
            "-framework",
            "CoreFoundation",
            "-framework",
            "Security",
            "-liconv",
            "-o",
        ])
        .arg(&host_bin)
        .output()
        .expect("spawn xcrun clang");
    assert!(
        cc.status.success(),
        "linking isolated world .o alongside conflicting rust_eh_personality/__rust_alloc failed:
{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let run = Command::new(&host_bin)
        .output()
        .expect("run linked host binary");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    let _ = fs::remove_dir_all(&out);
    assert!(
        run.status.success(),
        "linked host binary failed or aborted on release tick overflow (status {:?}): stdout={stdout:?} stderr={stderr:?}",
        run.status.code()
    );
    assert!(stdout.contains("CONTAINED:"), "stdout={stdout:?}");
}

fn canvas_selector() -> String {
    let plan = contract::compile(
        r#"component App
  view
    column
      canvas surface=world() aria-label="Five dice" width=100 height=100
      canvas surface=arena() aria-label="world" width=100 height=100
      canvas width=100 height=100
"#,
    )
    .unwrap();
    world_surface_selector(&plan, "garden")
}

#[test]
fn world_swift_hooks_bind_hud_for_worlds_and_are_empty_for_hello() {
    let mut sources = Vec::new();
    let mut bridge = String::new();
    attach(
        &root(),
        &BTreeMap::new(),
        false,
        false,
        &mut bridge,
        &mut sources,
    );
    assert!(sources.is_empty() && bridge.is_empty());

    let mut hello = String::new();
    emit_swift_hooks(&mut hello, false, "", &[]);
    assert!(hello.contains("@inline(__always) func worldFace(_ id: UInt32) {}"));
    assert!(hello.contains("@inline(__always) func drainWorldCommands() {}"));
    assert!(!hello.contains("WorldView"));
    assert!(!hello.contains("exact_session_set_surface_record"));
    assert!(!hello.contains("exact_session_take_surface_message"));

    let mut plant = String::new();
    emit_swift_hooks(&mut plant, true, &canvas_selector(), &[]);
    assert!(plant.contains("exact_session_set_surface_record"));
    assert!(plant.contains("exact_session_take_surface_message"));
    assert!(plant.contains("world.postMessage(text)"));
    assert!(plant.contains("world.onRecord"));
    assert!(plant.contains("world.surfaceName = surface"));
    assert!(
        include_str!("../../../world/swift/WorldView.swift").contains("guard !surfaceName.isEmpty")
    );
    assert!(!plant.contains("snapshot?.name(id)"));
    assert!(plant.contains("worldSurface(snapshot?.row(id, .site))"));
    assert!(plant.contains(r#"case 1: return "world""#));
    assert!(plant.contains(r#"case 2: return "arena""#));
    assert!(plant.contains(r#"case 3: return "garden""#));
}

#[test]
fn seeded_world_hooks_without_record_or_command_bridge_are_refused() {
    let mut plant = String::new();
    emit_swift_hooks(&mut plant, true, &canvas_selector(), &[]);
    let dropped_record = plant.replace("exact_session_set_surface_record", "noop");
    assert!(!dropped_record.contains("exact_session_set_surface_record"));
    let dropped_cmd = plant.replace("exact_session_take_surface_message", "noop");
    assert!(!dropped_cmd.contains("exact_session_take_surface_message"));
}

#[test]
fn only_declared_two_finger_worlds_select_the_contact_view_and_bridge() {
    let worlds = BTreeMap::from([
        ("arena".into(), "game".into()),
        ("garden".into(), "game".into()),
    ]);
    for (names, expected) in [
        (serde_json::json!([]), Some(vec![])),
        (serde_json::json!(["arena"]), Some(vec!["arena".into()])),
        (serde_json::json!(["unlisted"]), None),
        (serde_json::json!(["arena", "arena"]), None),
        (serde_json::json!("arena"), None),
        (serde_json::json!([1]), None),
    ] {
        let surfaces = contact_surfaces(
            &serde_json::json!({"apple":{"twoFingerWorlds":names}}),
            &worlds,
        )
        .ok();
        assert_eq!(surfaces, expected);
        if let Some(surfaces) = surfaces {
            let selected = !surfaces.is_empty();
            let mut bridge = String::new();
            let mut sources = Vec::new();
            attach(&root(), &worlds, false, selected, &mut bridge, &mut sources);
            assert!(sources.contains(&root().join("apple/world/swift/WorldGamepads.swift")));
            assert!(bridge.contains("exact_world_gamepad_left"));
            assert_eq!(bridge.contains("exact_world_contact("), selected);
            assert_eq!(
                sources
                    .iter()
                    .any(|p| p.ends_with("TwoContactWorldView.swift")),
                selected
            );
            let mut hooks = String::new();
            emit_swift_hooks(&mut hooks, true, &canvas_selector(), &surfaces);
            assert_eq!(hooks.contains("twoContactInput"), selected);
            assert_eq!(hooks.contains("[97, 114, 101, 110, 97]"), selected);
        }
    }
    assert!(contact_surfaces(&serde_json::json!({}), &worlds)
        .unwrap()
        .is_empty());
}

#[test]
fn world_isolation_renames_every_definition_but_the_world_exports() {
    let nm = "w.a:std-1.o: _rust_eh_personality\n\
              w.a:std-1.o: _exact_world_step\n\
              w.a:alloc-2.o: _foo\n\
              w.a:alloc-2.o: xfoo\n\
              w.a:alloc-2.o: _ends_with_colon:\n\
              w.a:core-3.o: _rust_eh_personality\n";
    // `_foo` and `xfoo` stay apart, the colon is part of a name, and each name is renamed once.
    assert_eq!(
        rename_map(&parse_archive_globals("w.a:", nm).unwrap()),
        "_ends_with_colon: _xworld$_ends_with_colon:\n\
         _foo _xworld$_foo\n\
         _rust_eh_personality _xworld$_rust_eh_personality\n\
         xfoo _xworld$xfoo\n"
    );
    for name in ["_with space", "_with#hash"] {
        let line = format!("w.a:std-1.o: {name}\n");
        assert!(parse_archive_globals("w.a:", &line).is_err(), "{name}");
    }
}

#[test]
fn renamed_world_accepts_only_planned_private_names_and_the_header() {
    let expected = world_audit::expected_world_exports(header()).unwrap();
    let mut before = expected.clone();
    before.insert("_helper".into());
    let mut after = expected.clone();
    after.insert("_xworld$_helper".into());
    let verify =
        |actual| world_audit::verify_isolated_exports(&public_exports(actual, &before)?, &expected);
    verify(after.clone()).unwrap();
    for leaked in ["_xworld$unknown", "_helper", "_exact_world_debug"] {
        let mut extra = after.clone();
        extra.insert(leaked.into());
        assert!(verify(extra).unwrap_err().to_string().contains(leaked));
    }
    assert!(verify(before.clone())
        .unwrap_err()
        .to_string()
        .contains("_helper"));
    after.remove("_exact_world_mount");
    assert!(verify(after)
        .unwrap_err()
        .to_string()
        .contains("_exact_world_mount"));
    assert!(verify(BTreeSet::new()).is_err());
    for bad in ["unexpected", "other.a:lib.o: _x", "w.a:lib.o: "] {
        assert!(parse_archive_globals("w.a:", bad).is_err(), "{bad}");
    }
}

#[test]
fn linked_world_refuses_visible_internals_and_a_missing_mount() {
    let visible = "_main\n_exact_world_mount\n";
    verify_world_link(visible).unwrap();
    for bad in ["", "_main\n", "_exact_world_mount\n_xworld$_helper\n"] {
        assert!(verify_world_link(bad).is_err(), "{bad}");
    }
}

/// Exercise the Linux build path with real arm64 objects and no Apple SDK.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires clang, ld64.lld, llvm-ar and an xcrun wrapper for llvm-nm and llvm-objcopy"]
fn linux_world_archive_checks_the_rewritten_macho() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let archive = dir.join("world.a");
    let clang = |args: &[&str]| {
        let mut command = Command::new("clang");
        command
            .current_dir(dir)
            .args(["-target", "arm64-apple-ios17.0-simulator"])
            .args(args);
        command
    };
    fs::write(dir.join("helper.s"), ".globl _helper\n_helper: ret\n").unwrap();
    fs::write(dir.join("app.s"), ".globl _main, _rust_eh_personality\n_main: b _exact_world_mount\n_rust_eh_personality: ret\n").unwrap();
    assert!(clang(&["-c", "app.s", "helper.s"])
        .status()
        .unwrap()
        .success());
    let write = |assembly: &str| {
        fs::write(dir.join("world.s"), assembly).unwrap();
        assert!(clang(&["-c", "world.s"]).status().unwrap().success());
        assert!(Command::new("llvm-ar")
            .args(["rcs", "world.a", "world.o", "helper.o"])
            .current_dir(dir)
            .status()
            .unwrap()
            .success());
    };
    fs::create_dir(dir.join("src")).unwrap();
    fs::write(
        dir.join("src/lib.rs"),
        r#"const TOPIC: &str = "exact.dev/probe";"#,
    )
    .unwrap();
    let isolate = |verified: &[Vec<u8>]| {
        isolate_symbols(
            &archive,
            "aarch64-apple-ios-sim",
            dir,
            verified,
            &[dir.to_owned()],
            false,
            false,
        )
    };
    let exports: String = world_audit::expected_world_exports(header())
        .unwrap()
        .iter()
        .map(|name| format!(".globl {name}\n{name}: b _helper\n"))
        .collect();
    let clean = format!("{exports}.globl _rust_eh_personality\n_rust_eh_personality: ret\n");
    write(&clean);
    let isolated = isolate(&[]).unwrap();

    // Both links must resolve the other member's helper despite the host collision.
    // Only the second link may pass the final export audit.
    for hide in [false, true] {
        let mut link = clang(&[
            "-fuse-ld=lld",
            "-nostdlib",
            "-Wl,-dead_strip",
            "-o",
            "app",
            "app.o",
        ]);
        if hide {
            link.args(world_link_flags());
        }
        assert!(link.arg(&isolated).status().unwrap().success());
        let globals = xcrun(&["llvm-nm", "-gU", "-j"], &[&dir.join("app")]).unwrap();
        assert!(globals.contains("_exact_world_mount"), "{globals}");
        assert_eq!(verify_world_link(&globals).is_ok(), hide, "{globals}");
    }
    let bundle = b"verified shader metadata @vertex";
    let with_bundle = format!("{clean}.asciz \"verified shader metadata @vertex\"\n");
    write(&with_bundle);
    isolate(&[bundle.to_vec()]).unwrap();
    for (bad, reason) in [
        (
            clean.replace("_exact_world_mount", "_other"),
            "_exact_world_mount",
        ),
        (
            format!("{clean}.globl _exact_world_debug\n_exact_world_debug: ret\n"),
            "_exact_world_debug",
        ),
        (format!("{clean}_dev_driver_attach: ret\n"), "dev_driver"),
        (format!("{clean}\"_dev_driver_tail:\": ret\n"), "dev_driver"),
        (with_bundle, "@vertex"),
        (
            format!("{clean}.asciz \"exact.dev/probe\"\n"),
            "exact.dev/probe",
        ),
    ] {
        write(&bad);
        let refusal = isolate(&[]).unwrap_err().to_string();
        assert!(refusal.contains(reason), "{refusal}");
    }
}
