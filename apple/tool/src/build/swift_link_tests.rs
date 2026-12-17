use super::super::swift_hooks::SwiftHooks;
use super::{
    entitle_simulator_app_modules, needs_simulator_keychain_entitlements, select_opt_in_hosts,
};
use std::fs;
use std::path::Path;

fn packages_with(views: bool, calls: bool) -> super::native_views::local::Packages {
    let mut packages = super::native_views::local::Packages::default();
    packages.views = views;
    packages.calls = calls;
    packages
}

#[test]
fn the_module_worker_wake_forwards_imports_before_requesting_a_take() {
    use super::native_views::calls::{HEADER, WORKER};

    assert!(WORKER.contains("bool exact_mac_calls_transfer(void *, void *);"));
    assert!(!HEADER.contains("exact_mac_calls_transfer"));
    let carrier = include_str!("../../../native-views/ModuleCarrier.swift");
    let wake = carrier.split_once("func schedule(").unwrap().1;
    let (guard, transfer) = wake.split_once("exact_mac_calls_transfer(").unwrap();
    assert!(guard.contains("carrier.wake === self"));
    assert!(guard.contains("owner.acknowledgement != nil"));
    let (forward, _) = transfer.split_once("owner.take()").unwrap();
    assert!(forward.contains("owner.pumpAppModules()"));
    assert!(!forward.contains("exact_mac_calls_pump("));
}

#[test]
fn simulator_app_modules_embed_and_clean_keychain_entitlements_for_views_and_calls() {
    for (views, calls) in [(true, false), (false, true), (true, true)] {
        let packages = packages_with(views, calls);
        assert!(
            needs_simulator_keychain_entitlements(true, &packages, false),
            "expected simulator keychain entitlements for views={views} calls={calls}"
        );
        if !Path::new("/usr/bin/derq").exists() {
            eprintln!("skipped: /usr/bin/derq not present on this host");
            continue;
        }
        let out = tempfile::tempdir().unwrap();
        let bundle = out.path().join("Hello.app");
        let mut args = Vec::new();
        let entitlements = entitle_simulator_app_modules(
            &mut args,
            &bundle,
            "org.exact.native",
            true,
            &packages,
            false,
        )
        .unwrap();
        assert!(args.iter().any(|a| a == "__entitlements"), "{args:?}");
        assert!(args.iter().any(|a| a == "__ents_der"), "{args:?}");
        let xml = out.path().join("Keychain.entitlements");
        let der = out.path().join("Keychain.entitlements.der");
        assert!(xml.is_file());
        assert!(der.is_file());
        entitlements.remove().unwrap();
        assert!(!xml.exists());
        assert!(!der.exists());
    }
}

#[test]
fn call_only_swift_module_embeds_and_cleans_simulator_keychain_entitlements() {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let module_dir = root.join("modules/vault");
    fs::create_dir_all(module_dir.join("ios")).unwrap();
    fs::write(module_dir.join("ios/Vault.swift"), "").unwrap();
    fs::write(
        module_dir.join("module.contract"),
        "module:\n  async probe() -> string\n",
    )
    .unwrap();
    fs::write(
        root.join("app.json"),
        r#"{"name":"Vault","app":{"name":"Vault","id":"dev.exact.vault"},"packages":["local/vault"]}"#,
    )
    .unwrap();
    let entry = root.join("app.contract");
    fs::write(
        &entry,
        r#"use probe from "local/vault"

component App:
  mutation answer as shape string
  action check:
    send answer = probe()
  view:
    button "Check" press=check
"#,
    )
    .unwrap();

    let plan = contract::compile_path(&entry).unwrap();
    let mut sources = Vec::new();
    let mut own = super::core_product::Selected::of(&super::BuildAction::Link);
    let hosts =
        select_opt_in_hosts(&plan, root, false, false, false, &mut sources, &mut own).unwrap();
    assert!(!hosts.native_views);
    assert!(!own.packages.views);
    assert!(own.packages.calls);
    assert!(needs_simulator_keychain_entitlements(
        true,
        &own.packages,
        false
    ));

    let packed = super::native_views::local::ios(&plan, root).unwrap();
    assert!(!packed.views);
    assert!(packed.calls);
    assert!(needs_simulator_keychain_entitlements(true, &packed, false));

    if !Path::new("/usr/bin/derq").exists() {
        eprintln!("skipped: /usr/bin/derq not present on this host");
        return;
    }

    // Both standalone (`own.packages`) and installed module-pack (`packed`) paths embed
    // Keychain XML + DER entitlements and remove temp files after linking.
    for packages in [&own.packages, &packed] {
        let out = tempfile::tempdir().unwrap();
        let bundle = out.path().join("Vault.app");
        let xml = out.path().join("Keychain.entitlements");
        let der = out.path().join("Keychain.entitlements.der");
        let mut args = Vec::new();
        let entitlements = entitle_simulator_app_modules(
            &mut args,
            &bundle,
            "dev.exact.vault",
            true,
            packages,
            false,
        )
        .unwrap();
        assert!(args.iter().any(|a| a == "__entitlements"), "{args:?}");
        assert!(args.iter().any(|a| a == "__ents_der"), "{args:?}");
        assert!(xml.is_file());
        assert!(der.is_file());
        entitlements.remove().unwrap();
        assert!(!xml.exists());
        assert!(!der.exists());
    }

    // Dropping the guard on a failed link also removes temp entitlement files.
    let out = tempfile::tempdir().unwrap();
    let bundle = out.path().join("Vault.app");
    let xml = out.path().join("Keychain.entitlements");
    let der = out.path().join("Keychain.entitlements.der");
    {
        let mut args = Vec::new();
        let _guard = entitle_simulator_app_modules(
            &mut args,
            &bundle,
            "dev.exact.vault",
            true,
            &packed,
            false,
        )
        .unwrap();
        assert!(xml.is_file());
        assert!(der.is_file());
    }
    assert!(!xml.exists());
    assert!(!der.exists());
}

#[test]
fn app_module_entitlements_skip_plain_hello_device_and_account_origin_builds() {
    let hello_dir = super::root().join("apps/hello");
    let hello_plan = contract::compile_path(&hello_dir.join("app.contract")).unwrap();
    let mut sources = Vec::new();
    let mut own = super::core_product::Selected::of(&super::BuildAction::Link);
    let hosts = select_opt_in_hosts(
        &hello_plan,
        &hello_dir,
        false,
        false,
        false,
        &mut sources,
        &mut own,
    )
    .unwrap();
    assert!(!hosts.native_views);
    assert!(!own.packages.views);
    assert!(!own.packages.calls);
    let hello_packed = super::native_views::local::ios(&hello_plan, &hello_dir).unwrap();
    assert!(!hello_packed.views);
    assert!(!hello_packed.calls);

    let out = tempfile::tempdir().unwrap();
    let bundle = out.path().join("Hello.app");
    for packages in [&own.packages, &hello_packed] {
        assert!(!needs_simulator_keychain_entitlements(
            true, packages, false
        ));
        let mut args = Vec::new();
        let entitlements = entitle_simulator_app_modules(
            &mut args,
            &bundle,
            "com.exact.hello",
            true,
            packages,
            false,
        )
        .unwrap();
        assert!(
            args.is_empty(),
            "apps/hello must add 0 entitlement args: {args:?}"
        );
        entitlements.remove().unwrap();
    }

    for (simulator, views, calls, has_account_origin) in [
        (true, false, false, false),
        (false, true, false, false),
        (false, false, true, false),
        (false, true, true, false),
        (true, true, false, true),
        (true, false, true, true),
        (true, true, true, true),
    ] {
        let packages = packages_with(views, calls);
        assert!(!needs_simulator_keychain_entitlements(
            simulator,
            &packages,
            has_account_origin
        ));
        let mut args = Vec::new();
        let entitlements = entitle_simulator_app_modules(
            &mut args,
            &bundle,
            "org.exact.native",
            simulator,
            &packages,
            has_account_origin,
        )
        .unwrap();
        assert!(
            args.is_empty(),
            "expected no entitlement args for sim={simulator} views={views} calls={calls} acct={has_account_origin}: {args:?}"
        );
        entitlements.remove().unwrap();
    }
    assert!(!out.path().join("Keychain.entitlements").exists());
    assert!(!out.path().join("Keychain.entitlements.der").exists());
}

#[test]
fn ios_deployment_target_agrees_with_the_bundle_minimum() {
    use super::deployment_target;
    let dir = tempfile::tempdir().unwrap();
    let mut app = contract::Manifest::read(dir.path()).unwrap();
    let host = (super::prebuilt::TRIPLE.to_string(), "16.0".to_string());
    assert_eq!(deployment_target(true, None).unwrap(), host);
    assert_eq!(deployment_target(true, Some(&app)).unwrap(), host);
    app.json["host"] = serde_json::json!({"ios": {"minimumOS": "17.1.2"}});
    for (simulator, suffix) in [(true, "-simulator"), (false, "")] {
        let (triple, minimum) = deployment_target(simulator, Some(&app)).unwrap();
        assert_eq!(minimum, "17.1.2");
        assert_eq!(triple, format!("arm64-apple-ios17.1.2{suffix}"));
    }
    for invalid in ["15.9", "17.0-simulator", "", "17.0.0.1"] {
        app.json["host"]["ios"]["minimumOS"] = invalid.into();
        assert!(deployment_target(true, Some(&app)).is_err(), "{invalid}");
    }
}

#[test]
fn status_bar_declarations_select_only_the_optional_controller_source() {
    for (attr, reloadable, selected) in [
        ("", false, false),
        (r#"status-bar-animation="fade""#, false, false),
        (r#"status-bar-style="auto""#, false, true),
        ("system-bars-hidden=false", false, true),
        ("", true, true),
    ] {
        let plan =
            contract::compile(&format!("component App:\n  view:\n    column {attr}\n")).unwrap();
        let mut sources = Vec::new();
        super::select_system_bars(&mut sources, &plan, reloadable);
        assert_eq!(sources.len(), usize::from(selected), "{attr}");
        if let Some(path) = sources.first() {
            assert!(path.ends_with("system-bars/SystemBars.swift") && path.is_file());
        }
    }
}

#[test]
fn blur_links_only_the_renderers_the_product_can_use() {
    for (filter, tier2, label, glyph) in [
        ("none", false, false, false),
        ("blur(0px)", true, false, false),
        ("blur(2px)", false, true, false),
        ("blur(2px)", true, true, true),
    ] {
        let source = format!("component App:\n  view:\n    text \"Meal\" filter=\"{filter}\"\n");
        let plan = contract::compile(&source).unwrap();
        let mut sources = Vec::new();
        let hooks = super::swift_hooks::SwiftHooks {
            tier2_text: tier2,
            ..Default::default()
        };
        let mut links = String::new();
        hooks.select_foreground_blur(&plan, false, &mut links, &mut sources);
        assert!(!links.contains("ImageBlurSurface"));
        let images = super::swift_hooks::SwiftHooks {
            images: true,
            ..hooks
        };
        images.select_foreground_blur(&plan, false, &mut links, &mut Vec::new());
        assert_eq!(links.contains("ImageBlurSurface"), label);
        let selected = |name: &str| sources.iter().any(|path| path.ends_with(name));
        assert_eq!(
            selected("ForegroundBlur.swift"),
            label,
            "{filter}, tier2={tier2}"
        );
        assert_eq!(
            selected("BlurredGlyphTextView.swift"),
            glyph,
            "{filter}, tier2={tier2}"
        );
    }
}

#[test]
fn video_retirement_forwards_the_departure_only_when_video_is_linked() {
    let applier = include_str!("../../../swift/ApplierApply.swift");
    assert!(applier.contains("retireVideo(self, view, keepingDisplay: departing)"));
    for video in [false, true] {
        let mut out = String::new();
        SwiftHooks {
            video,
            ..SwiftHooks::default()
        }
        .emit(&mut out);
        let hook = out.lines().find(|line| line.contains("func retireVideo("));
        assert_eq!(hook.is_some(), video);
        if let Some(hook) = hook {
            assert!(hook.contains("view.retireVideoView(child, keepingDisplay: keepingDisplay)"));
        }
    }
}

#[test]
fn list_and_symbol_hooks_follow_grouped_rows_and_images() {
    use super::super::swift_hooks::SwiftHooks;
    for images in [false, true] {
        for grouped_rows in [false, true] {
            let mut out = String::new();
            SwiftHooks {
                images,
                appearance: true,
                grouped_rows,
                ..SwiftHooks::default()
            }
            .emit(&mut out);
            assert_eq!(
                out.contains("func listSymbolConfiguration"),
                images && !grouped_rows
            );
            assert_eq!(out.contains("func groupedSymbol"), grouped_rows);
            assert!(!out.contains("UIListContentConfiguration"));
        }
    }
}

#[test]
fn colour_scopes_use_loaded_controllers_only_for_routed_apps() {
    use super::super::swift_hooks::SwiftHooks;
    for colour_scopes in [false, true] {
        for window_host in [false, true] {
            let mut out = String::new();
            SwiftHooks {
                colour_scopes,
                window_host,
                ..SwiftHooks::default()
            }
            .emit(&mut out);
            let root = out
                .lines()
                .find(|line| line.contains("func routeScopeRoot"));
            assert_eq!(root.is_some(), colour_scopes);
            if let Some(root) = root {
                assert_eq!(
                    root.contains("host.controllers[visit]?.viewIfLoaded"),
                    window_host
                );
                assert_eq!(root.contains("{ nil }"), !window_host);
            }
        }
    }
}

#[test]
fn only_a_product_with_a_switch_reaches_scene_switch() {
    use super::super::swift_hooks::SwiftHooks;
    let links = |hooks: SwiftHooks| {
        let mut out = String::new();
        hooks.emit(&mut out);
        out
    };
    assert!(!links(SwiftHooks::default()).contains("SceneSwitch"));
    let switch = links(SwiftHooks {
        switch_control: true,
        ..SwiftHooks::default()
    });
    assert!(switch.contains("func makeSwitchViewHook") && switch.contains("syncSwitchFace(id)"));
    assert!(!switch.contains(".colourscope"));
    let accented = links(SwiftHooks {
        switch_control: true,
        colour_scopes: true,
        ..SwiftHooks::default()
    });
    assert!(accented.contains("snapshot.row(UInt32(at), .colourscope)"));
}

#[test]
fn a_switch_without_handlers_posts_through_the_shown_native_entry() {
    use super::super::captured_inputs::CapturedInputs;
    let plan = contract::compile(
        "component App:\n  view:\n    input type=\"checkbox\" switch checked=true disabled=true aria-label=\"Locked\"\n",
    )
    .unwrap();
    let scrolled = CapturedInputs::for_plan(&plan, false, true, false, false).unwrap();
    assert!(
        scrolled.shown,
        "Switch.swift posts native input with the shown authority"
    );
}

#[test]
fn video_controls_are_admitted_only_on_uikit() {
    use exact_core_plan::{AdmissionHost, StyleColumn};
    let links = exact_core_link::dynamic(StyleColumn::Web);
    for (props, controls) in [
        ("", false),
        ("controls=false", false),
        ("controls=true", true),
        ("controls=shown", true),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  state shown = false\n  view\n    video \"demo.mp4\" {props} width=160 height=90\n"
        )).unwrap();
        for host in [
            AdmissionHost::Portable,
            AdmissionHost::AppKit,
            AdmissionHost::UIKit,
        ] {
            let admission = links.admit_on(host, &plan, |_, _| {}).unwrap();
            assert_eq!(
                admission.missing.contains_key("value.prop.controls"),
                controls && host != AdmissionHost::UIKit,
                "{props}: {:?}",
                admission.missing
            );
        }
        exact_core_link::admit_ios(&plan, false).unwrap();
    }
    let audio =
        contract::compile("component App\n  view\n    audio \"demo.mp3\" controls=true\n").unwrap();
    assert!(links
        .admit_on(AdmissionHost::UIKit, &audio, |_, _| {})
        .unwrap()
        .missing
        .contains_key("node.Audio"));
}

#[test]
fn video_controls_link_only_when_reachable() {
    let dir = tempfile::tempdir().unwrap();
    for (props, resident, expected) in [
        ("", false, false),
        ("controls=false", false, false),
        ("controls=true", false, true),
        ("controls=shown", false, true),
        ("", true, true),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  state shown = false\n  view\n    video \"demo.mp4\" {props} width=160 height=90\n"
        )).unwrap();
        let mut sources = vec![];
        let mut own = super::core_product::Selected::of(&super::BuildAction::Link);
        let selection = super::select_opt_in_hosts(
            &plan,
            dir.path(),
            false,
            resident,
            false,
            &mut sources,
            &mut own,
        )
        .unwrap();
        assert!(selection.video);
        assert_eq!(
            sources
                .iter()
                .any(|s| s.ends_with("video/PlaybackControls.swift")),
            expected,
            "{props}, resident={resident}"
        );
    }
}

#[test]
fn package_views_select_shown_input_before_a_view_mounts() {
    use super::super::captured_inputs::CapturedInputs;
    let plan = contract::compile("component App:\n  view:\n    text \"Ready\"\n").unwrap();
    let mut hosts = super::OptInHosts::default();
    let inputs = |hosts: &super::OptInHosts| {
        CapturedInputs::for_plan(&plan, false, false, false, hosts.needs_shown_input(false))
    };
    assert!(inputs(&hosts).is_none());
    hosts.native_views = true;
    assert!(inputs(&hosts).is_some_and(|inputs| inputs.shown));
}
