#[test]
fn android_selects_root_settings_only_for_persisted_slots() {
    let path = std::env::temp_dir().join(format!("exact-settings-{}.plan", std::process::id()));
    for (source, expected) in [
        (include_str!("../../../apps/hello/app.contract"), "0"),
        (
            "component App\n  state count = 0\n  view\n    text `${count}`\n",
            "0",
        ),
        (
            "component App\n  state count = 0 persist\n  view\n    text `${count}`\n",
            "1",
        ),
    ] {
        std::fs::write(&path, contract::compile(source).unwrap().encode()).unwrap();
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_exact-core-link"))
            .arg("--has-root-settings")
            .arg(&path)
            .output()
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), expected);
    }
}
