use super::verify;

#[test]
fn wake_needs_both_sides_of_the_reader_only_when_selected() {
    for held in [false, true] {
        let prop = if held { " wakelock=\"screen\"" } else { "" };
        let plan =
            contract::compile(&format!("component App:\n  view:\n    column{prop}\n")).unwrap();
        for class in [false, true] {
            let classes = class
                .then(|| "exact.android.power.WakeNative".to_owned())
                .into_iter()
                .collect();
            for kind in ["T", "U"] {
                let symbol =
                    format!("00000100 {kind} Java_exact_android_power_WakeNative_takeDelta");
                assert_eq!(
                    verify(&plan, false, &classes, &symbol).is_ok(),
                    held == class && held == (kind == "T")
                );
            }
        }
    }
}

#[test]
fn only_date_apps_ship_the_native_picker() {
    for (control, required) in [
        ("text \"Hello\"", false),
        ("input type=\"text\" aria-label=\"Name\"", false),
        ("input type=\"date\" aria-label=\"Date\"", true),
        ("input type=\"time\" aria-label=\"Time\"", false),
    ] {
        let plan = contract::compile(&format!("component App:\n  view:\n    {control}\n")).unwrap();
        let stub = ["exact.android.ExactPickerHostStubKt".to_owned()].into();
        assert!(verify(&plan, false, &stub, "").is_err());
        for present in [false, true] {
            let classes = present
                .then(|| "exact.android.ExactPickerHost".to_owned())
                .into_iter()
                .collect();
            assert_eq!(
                verify(&plan, false, &classes, "").is_ok(),
                required == present,
                "{control}, present={present}"
            );
        }
    }
}

#[test]
fn every_windowed_list_needs_the_complete_placement_bridge_and_plain_apps_omit_it() {
    let class = "exact.android.PlacementNative";
    let exports = ["scale", "answer", "scroll"];
    let chat = include_str!("../../../hybrid/tests/fixtures/list-placement/app.contract");
    let start = chat.replace(r#"scroll-start="end" scrollFollowEnd=true"#, "");
    for (source, selected) in [
        ("component App:\n  view:\n    text \"Hello\"\n", false),
        (start.as_str(), true),
        (chat, true),
    ] {
        let plan = contract::compile(source).unwrap();
        for mask in 0..16 {
            let classes = (mask & 8 != 0)
                .then(|| class.to_string())
                .into_iter()
                .collect();
            let symbols = exports
                .iter()
                .enumerate()
                .filter(|(index, _)| mask & (1 << index) != 0)
                .map(|(_, method)| {
                    format!("00000100 T Java_exact_android_PlacementNative_{method}\n")
                })
                .collect::<String>();
            assert_eq!(
                verify(&plan, false, &classes, &symbols).is_ok(),
                mask == if selected { 15 } else { 0 }
            );
        }
    }
}

#[test]
fn wall_clock_needs_both_sides_only_when_exact_time_is_read() {
    for reads in [false, true] {
        let source = if reads {
            "component App:\n  resource wall = exactTime()\n  view:\n    text wall.timeZone\n"
        } else {
            "component App:\n  view:\n    text \"Hello\"\n"
        };
        let plan = contract::compile(source).unwrap();
        for class in [false, true] {
            let classes = class
                .then(|| "exact.android.WallClockNative".to_owned())
                .into_iter()
                .collect();
            for (create_kind, refresh_kind) in [("T", "T"), ("T", "U"), ("U", "T"), ("U", "U")] {
                let symbols = format!(
                    "00000100 {create_kind} Java_exact_android_WallClockNative_create\n\
                     00000200 {refresh_kind} Java_exact_android_WallClockNative_refresh\n"
                );
                let both_exported = create_kind == "T" && refresh_kind == "T";
                let none_exported = create_kind == "U" && refresh_kind == "U";
                let expected = if reads {
                    class && both_exported
                } else {
                    !class && none_exported
                };
                assert_eq!(
                    verify(&plan, false, &classes, &symbols).is_ok(),
                    expected,
                    "reads={reads} class={class} create={create_kind} refresh={refresh_kind}"
                );
            }
        }
    }
}

#[test]
fn open_url_requires_both_sides_of_the_bridge_and_hello_links_neither() {
    let open = contract::compile(
        "component App:\n  action go:\n    openURL(\"app-settings:\")\n  view:\n    button press=go:\n      text \"Settings\"\n",
    ).unwrap();
    let hello = contract::compile_path(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract"),
    )
    .unwrap();
    for (plan, required) in [(&open, true), (&hello, false)] {
        for class in [false, true] {
            let classes = class
                .then(|| "exact.android.OpenUrlNative".to_owned())
                .into_iter()
                .collect();
            for exported in [false, true] {
                let symbol = if exported {
                    "00000100 T Java_exact_android_OpenUrlNative_take"
                } else {
                    ""
                };
                assert_eq!(
                    verify(plan, false, &classes, symbol).is_ok(),
                    required == class && required == exported
                );
            }
        }
    }
}

#[test]
fn root_settings_require_both_the_class_and_export_only_for_persisted_slots() {
    for persist in [false, true] {
        let marker = if persist { " persist" } else { "" };
        let plan = contract::compile(&format!(
            "component App\n  state count = 0{marker}\n  view\n    text `${{count}}`\n"
        ))
        .unwrap();
        for class in [false, true] {
            let classes = class
                .then(|| "exact.android.SettingsNative".to_owned())
                .into_iter()
                .collect();
            for kind in ["T", "U"] {
                let symbol = format!("00000100 {kind} Java_exact_android_SettingsNative_createApp");
                assert_eq!(
                    verify(&plan, false, &classes, &symbol).is_ok(),
                    persist == class && persist == (kind == "T")
                );
            }
        }
    }
}
