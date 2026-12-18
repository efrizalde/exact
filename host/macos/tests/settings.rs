//! A minimal settings display still needs the preferences store before its first frame.
use exact_macos::{build::preview_recipe_args, MacosAppConfig};

#[test]
fn standalone_appkit_links_root_settings_only_for_persisted_slots() {
    let config = MacosAppConfig::defaults_for("units");
    for (marker, expected) in [(" persist", true), ("", false)] {
        let plan = contract::compile(&format!(
            "component App\n  state units = \"cm\"{marker}\n  view\n    text units\n"
        ))
        .unwrap();
        for release in [true, false] {
            let (selection, args) = preview_recipe_args(&plan, &config, release).unwrap();
            assert_eq!(
                args.iter().any(|a| a.contains("exact_root_settings")),
                expected
            );
            assert_eq!(selection.no_std, release && !expected);
            let (_, swift) = exact_macos::links::emit_links(&selection);
            assert_eq!(swift.contains("--exact-settings-dir"), expected);
        }
    }
}
