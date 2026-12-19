use super::*;

#[test]
fn store_imports_reject_artifacts_outside_the_locked_target() {
    let root = Path::new("/app/data");
    let imports = Path::new("/slot/imports/data");
    assert_eq!(
        import_path(root, imports, Path::new("/app/data/deps")).unwrap(),
        imports.join("deps")
    );
    assert!(import_path(root, imports, Path::new("/other/data/deps")).is_err());
}

#[test]
fn seeded_store_rejects_another_packages_library_and_tracks_its_inputs() {
    let root = tempfile::tempdir().unwrap();
    let library = root.path().join("libjournal.rlib");
    let module = Package {
        local_work: None,
        manifest: root.path().join("Cargo.toml"),
        package: "journal".into(),
        id: "local".into(),
        library: "journal".into(),
    };
    let dependency = root.path().join("build-a/libmodel.rlib");
    let derive = root.path().join("build-b/libderive.dylib");
    for path in [&library, &dependency, &derive] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "first").unwrap();
    }
    let event = |package: &str, name: &str, path: &Path| {
        serde_json::json!({
            "reason": "compiler-artifact", "package_id": package,
            "target":{"name":name}, "filenames": [path]
        })
        .to_string()
    };
    let read = |id| {
        let messages = [
            event(id, "journal", &library),
            event("model", "model", &dependency),
            event("derive", "derive", &derive),
        ]
        .join("\n");
        let mut directories = BTreeSet::new();
        let (path, hash) = module.artifacts(&messages, &mut directories)?;
        assert_eq!(path, library);
        assert_eq!(directories.len(), 3);
        Ok::<_, crate::Failure>(hash)
    };
    assert!(read("other").is_err());
    let old = read("local").unwrap();
    assert_eq!(read("local").unwrap(), old);
    fs::write(&dependency, "other").unwrap();
    let changed = read("local").unwrap();
    assert_ne!(changed, old);
    fs::write(&derive, "other").unwrap();
    assert_ne!(read("local").unwrap(), changed);
}

#[test]
fn macos_release_store_package_uses_size_profile_and_disjoint_metadata() {
    let dir = Path::new("/work/rust-mac-data");
    let base = Package {
        local_work: None,
        manifest: PathBuf::from("/app/Cargo.toml"),
        package: "store-data".into(),
        id: "local".into(),
        library: "store_data".into(),
    };
    let mut shared = base.clone();
    shared.local_target(Path::new("/work"));

    let rel = base
        .build_args(dir, "aarch64-apple-darwin", true, true)
        .unwrap();
    for expected in [
        "profile.release.lto=\"fat\"",
        "profile.release.opt-level=\"z\"",
        "profile.release.codegen-units=1",
        "profile.release.strip=false",
        "profile.release.debug=\"line-tables-only\"",
        "build.rustflags=['-Cmetadata=exact-mac-store']",
    ] {
        assert!(rel.iter().any(|arg| arg == expected), "{expected}: {rel:?}");
    }

    let rel_no_dbg = base
        .build_args(dir, "aarch64-apple-darwin", true, false)
        .unwrap();
    assert!(rel_no_dbg
        .iter()
        .any(|arg| arg == "profile.release.opt-level=\"z\""));
    assert!(!rel_no_dbg
        .iter()
        .any(|arg| arg.contains("profile.release.debug")));

    for (pkg, target, release) in [
        (&base, "aarch64-apple-darwin", false),
        (&shared, "aarch64-apple-darwin", true),
        (&base, "aarch64-apple-ios", true),
    ] {
        let args = pkg.build_args(dir, target, release, true).unwrap();
        for omitted in [
            "profile.release.opt-level",
            "profile.release.codegen-units",
            "profile.release.debug",
            "exact-mac-store",
        ] {
            assert!(
                !args.iter().any(|arg| arg.contains(omitted)),
                "{target} release={release}: {args:?}"
            );
        }
    }
}
