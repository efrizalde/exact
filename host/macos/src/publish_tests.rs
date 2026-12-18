use super::*;

#[test]
fn seeded_directory_in_place_of_image_preserves_previous_app() {
    let dir = tempfile::tempdir().unwrap();
    let stage = tempfile::tempdir_in(dir.path()).unwrap();
    let app = stage.path().join("Sample.app");
    let image = stage.path().join("Sample.dmg");
    fs::create_dir(&app).unwrap();
    fs::write(app.join("version"), b"new").unwrap();
    fs::write(&image, b"image").unwrap();
    let old = dir.path().join("Sample.app");
    fs::create_dir(&old).unwrap();
    fs::write(old.join("version"), b"previous").unwrap();
    fs::create_dir(dir.path().join("Sample.dmg")).unwrap();
    assert!(publish(stage, &[(&app, dir.path()), (&image, dir.path())]).is_err());
    assert_eq!(fs::read(old.join("version")).unwrap(), b"previous");
}

#[test]
fn seeded_unrelated_files_in_pack_directory_are_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let stage = tempfile::tempdir_in(dir.path()).unwrap();
    let old = dir.path().join(super::super::prebuilt::DIRECTORY);
    let new = stage.path().join(super::super::prebuilt::DIRECTORY);
    fs::create_dir(&old).unwrap();
    fs::create_dir(&new).unwrap();
    fs::write(old.join("notes"), b"original").unwrap();
    assert!(publish(stage, &[(&new, dir.path())]).is_err());
    assert_eq!(fs::read(old.join("notes")).unwrap(), b"original");
}

#[cfg(target_os = "macos")]
#[test]
fn exchange_replaces_nonempty_previous_app() {
    let dir = tempfile::tempdir().unwrap();
    let stage = tempfile::tempdir_in(dir.path()).unwrap();
    let old = dir.path().join("Sample.app");
    let new = stage.path().join("Sample.app");
    for (path, version) in [(&old, "previous"), (&new, "new")] {
        fs::create_dir(path).unwrap();
        fs::write(path.join("version"), version).unwrap();
    }
    publish(stage, &[(&new, dir.path())]).unwrap();
    assert_eq!(fs::read(old.join("version")).unwrap(), b"new");
    assert!(!new.exists());
}

#[cfg(unix)]
#[test]
fn native_layers_share_compilers_but_never_previous_imports() {
    let root = tempfile::tempdir().unwrap();
    let ws = root.path();
    fs::create_dir_all(ws.join("loop/tables")).unwrap();
    fs::write(ws.join("loop/tables/units.toml"), "").unwrap();
    let output = ws.join("first/.exact/dev-macos");
    assert!(native_workspace(ws, &ws.join("custom"), "links").is_none());
    let (core, swift, lock) = native_workspace(ws, &output, "links").unwrap();
    fs::write(core.join("core-links.rs"), "links").unwrap();
    fs::write(swift.join("swift-cache/job"), "object").unwrap();
    let data = ws.join("first/rust-mac-data");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("library.rlib"), "first").unwrap();
    std::os::unix::fs::symlink(&data, swift.join("data")).unwrap();
    fs::write(swift.join("Removed.swiftmodule"), "stale").unwrap();
    let (other, imports, _other_guard) =
        native_workspace(ws, &ws.join("parallel/.exact/dev-macos"), "different").unwrap();
    assert_ne!(core, other);
    assert_ne!(swift, imports);
    assert!(swift.join("Removed.swiftmodule").exists());
    drop(lock);
    let (other, next, _guard) =
        native_workspace(ws, &ws.join("second/.exact/dev-macos"), "links").unwrap();
    assert_eq!((core, swift), (other.clone(), next.clone()));
    assert_eq!(fs::read(other.join("core-links.rs")).unwrap(), b"links");
    assert_eq!(fs::read(next.join("swift-cache/job")).unwrap(), b"object");
    assert!(!next.join("Removed.swiftmodule").exists());
    assert!(!next.join("data").is_symlink());
    assert_eq!(fs::read(data.join("library.rlib")).unwrap(), b"first");
}

#[cfg(unix)]
#[test]
fn native_cache_evicts_the_least_recently_used_recipe() {
    use super::super::reuse::core_slot;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let visit = |key: &str, slots| {
        let (path, _, guard) = core_slot(root, key, slots).unwrap();
        // A concurrent process launch can keep the lock alive after drop.
        guard.unlock().unwrap();
        path
    };
    let first = visit("first", 2);
    let second = visit("second", 2);
    fs::write(first.join("archive"), "kept").unwrap();
    fs::File::open(&second)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    assert_eq!(visit("first", 2), first);
    let third = visit("third", 2);
    assert!(third.is_dir());
    assert!(!second.exists());

    let (_, _, guard) = core_slot(root, "first", 2).unwrap();
    let _inherited = guard.try_clone().unwrap();
    visit("third", 1);
    assert_eq!(fs::read(first.join("archive")).unwrap(), b"kept");
    guard.unlock().unwrap();
    visit("third", 1);
    assert!(!first.exists());
}

#[test]
#[cfg(unix)]
fn different_registries_present_one_swift_cache_path() {
    let root = tempfile::tempdir().unwrap();
    let ws = root.path();
    let output = ws.join("target/dev-macos/apps/shop/host");
    let (_, left, _a) = native_workspace(ws, &output, "left").unwrap();
    let (_, right, _b) = native_workspace(ws, &output, "right").unwrap();
    assert_eq!(
        exact_apple_tool::swift_module_cache(&left),
        exact_apple_tool::swift_module_cache(&right)
    );
}
