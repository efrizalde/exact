use super::*;

#[test]
fn compress_standalone_icons_for_both_device_families() {
    let args = icon_args("iphoneos", "17.0", &[1, 2]);
    assert!(args.iter().any(|arg| arg == "--compress-pngs"));
    for device in ["iphone", "ipad"] {
        assert!(args
            .windows(2)
            .any(|pair| pair == ["--target-device", device]));
    }
}

#[test]
fn the_installed_kit_binds_sdk_target_revision_and_each_input() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("apple/modules");
    fs::create_dir_all(&dir).unwrap();
    let host = HostPackManifest::default_for(SdkTarget::Device);
    for file in FILES {
        fs::write(dir.join(file), file).unwrap();
    }
    let verify = |manifest| checked_dir(temp.path(), manifest);
    assert!(verify(&host).is_err());
    let index = Index::read(&dir, &host).unwrap();
    fs::write(dir.join("index.json"), serde_json::to_vec(&index).unwrap()).unwrap();
    assert_eq!(verify(&host).unwrap(), dir);
    let mut other = host.clone();
    other.commit = "other".into();
    assert!(verify(&other).is_err());
    let simulator = HostPackManifest::default_for(SdkTarget::Simulator);
    assert!(verify(&simulator).is_err());
    for name in FILES {
        fs::write(dir.join(name), "changed").unwrap();
        assert!(verify(&host).is_err());
        fs::write(dir.join(name), name).unwrap();
    }
    fs::write(dir.join("LocalPrevious.swiftmodule"), "stale").unwrap();
    assert!(verify(&host).is_err());
}
