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
