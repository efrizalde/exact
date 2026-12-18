use super::*;
#[test]
fn module_preview_reuses_styles_without_crossing_release_or_abi() {
    let app = contract::compile("component App:\n  view:\n    text \"Hi\"\n").unwrap();
    let mut s =
        super::super::select_for_plan(&app, &crate::MacosAppConfig::defaults_for("hello"), false);
    assert_ne!(recipe(&s, "one").unwrap(), recipe(&s, "two").unwrap());
    s.archive_plan.app_modules = true;
    let first = recipe(&s, "one").unwrap();
    assert_eq!(first, recipe(&s, "two").unwrap());
    let args = core_archive_recipe("out", &s.archive_plan, None)
        .unwrap()
        .join(" ");
    assert!(args.contains("exact_core_dynamic") && args.contains("exact_core_product"));
    s.archive_plan.root_settings = true;
    let settings = recipe(&s, "one").unwrap();
    assert_ne!(first, settings);
    assert_eq!(settings, recipe(&s, "two").unwrap());
    assert!(core_archive_recipe("out", &s.archive_plan, None)
        .unwrap()
        .join(" ")
        .contains("exact_root_settings"));
    s.archive_plan.root_settings = false;
    s.archive_plan.clipboard_writer = true;
    assert_ne!(first, recipe(&s, "one").unwrap());
    s.archive_plan.clipboard_writer = false;
    s.archive_plan.development = false;
    assert_ne!(first, recipe(&s, "one").unwrap());
    assert_ne!(recipe(&s, "one").unwrap(), recipe(&s, "two").unwrap());
}

#[test]
fn seeded_pack_refuses_changed_archive_links_and_store() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("native.a");
    let pack = dir.path().join(DIRECTORY);
    let store = dir.path().join("store.rs");
    fs::write(&file, b"archive").unwrap();
    fs::write(&store, b"store").unwrap();
    let hello = contract::compile("component App:\n  view:\n    text \"Hi\"\n").unwrap();
    let mut selected =
        super::super::select_for_plan(&hello, &crate::MacosAppConfig::defaults_for("hello"), true);
    selected.archive_plan.mac_store = Some(store.clone());
    let builder = dir.path().join("exact");
    fs::write(&builder, b"compiler").unwrap();
    export(&builder, &pack, &selected, "link", &file).unwrap();
    assert!(import(&builder, &pack, &selected, "link", dir.path()).is_ok());
    assert!(import(&builder, &pack, &selected, "other", dir.path()).is_err());
    let catalog = dir.path().join("macos");
    fs::create_dir(&catalog).unwrap();
    let key = record(&builder, &selected, "link", &file).unwrap().recipe;
    let entry = catalog.join(&key);
    fs::write(
        catalog.join("index.json"),
        serde_json::to_vec(&[key]).unwrap(),
    )
    .unwrap();
    export(&builder, &entry, &selected, "link", &file).unwrap();
    assert!(import(&builder, &catalog, &selected, "link", dir.path()).is_ok());
    assert!(import(&builder, &catalog, &selected, "other", dir.path()).is_err());
    fs::write(entry.join("host.a"), b"changed").unwrap();
    assert!(import(&builder, &catalog, &selected, "link", dir.path()).is_err());
    selected
        .archive_plan
        .mac_store_sources
        .push("listNotes".into());
    assert!(import(&builder, &pack, &selected, "link", dir.path()).is_err());
    selected.archive_plan.mac_store_sources.clear();
    fs::write(&builder, b"other compiler").unwrap();
    assert!(import(&builder, &pack, &selected, "link", dir.path()).is_err());
    fs::write(&builder, b"compiler").unwrap();
    fs::write(&store, b"changed").unwrap();
    assert!(import(&builder, &pack, &selected, "link", dir.path()).is_err());
    fs::write(&store, b"store").unwrap();
    fs::write(pack.join("host.a"), b"changed").unwrap();
    assert!(import(&builder, &pack, &selected, "link", dir.path()).is_err());
}
