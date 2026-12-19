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
fn button_and_select_construct_only_their_own_system_controls() {
    for (button, select_control) in [(true, false), (false, true), (true, true), (false, false)] {
        let mut links = String::new();
        SwiftHooks {
            button,
            select_control,
            ..SwiftHooks::default()
        }
        .emit(&mut links);
        for (class, enabled) in [("Button", button), ("Select", select_control)] {
            assert_eq!(
                links.contains(&format!("return Scene{class}.self")),
                enabled
            );
            assert_eq!(
                links.contains(&format!("Scene{class}(type: .system)")),
                enabled
            );
        }
        assert!(!links.contains("isSystemPicker"));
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
    assert!(
        switch.contains("let control = SceneSwitch()") && switch.contains("syncSwitchFace(id)")
    );
    assert!(!switch.contains(".colourscope"));
    let accented = links(SwiftHooks {
        switch_control: true,
        colour_scopes: true,
        ..SwiftHooks::default()
    });
    assert!(accented.contains("snapshot.row(UInt32(at), .colourscope)"));
}

#[test]
fn grouped_switch_leaves_button_metrics_to_authored_buttons() {
    use super::super::button_metrics;
    let source = r#"component App:
  view:
    column:
      list listStyle="inset-grouped":
        section:
          row:
            text "Planned"
            input type="checkbox" switch checked=true disabled=true aria-label="Planned"
"#;
    let plan = contract::compile(source).unwrap();
    let admission = exact_core_link::admit_ios(&plan, false).unwrap();
    assert!(!admission.used.contains_key("style.control_size"));
    exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
    exact_core_link::emit_appkit(&plan, false, false, true, false).unwrap();
    assert!(!button_metrics::sized(&plan));
    assert!(!exact_core_link::plan_uses_material(&plan));

    let mixed = contract::compile(&format!(
        "{source}      button \"Save\" -exact-control-size=\"small\"\n"
    ))
    .unwrap();
    exact_core_link::emit_uikit(&mixed, false, false, true, false).unwrap();
    let admission = exact_core_link::admit_ios(&mixed, false).unwrap();
    assert_eq!(admission.used["style.control_size"], 1);
    assert!(button_metrics::sized(&mixed));
    assert!(exact_core_link::plan_uses_material(&mixed));
    assert_eq!(
        button_metrics::content(&mixed)
            .unwrap()
            .titles
            .into_keys()
            .collect::<Vec<_>>(),
        [(1, 1)]
    );

    let size = plan
        .bindings
        .iter()
        .position(|b| exact_core_plan::implicit_control_size(&b))
        .unwrap();
    let code = plan.code(plan.bindings.get(size).unwrap().expr);
    let id = exact_core_plan::direct(code, exact_plan::Opcode::Str).unwrap() as usize;
    let row = exact_schema::metrics::named(plan.strings.get(id).unwrap()).unwrap();
    assert_eq!(row.ios, exact_schema::MetricValue::Text("unset"));
    assert_eq!(row.web, row.ios);
    assert_eq!(row.macos, exact_schema::MetricValue::Text("mini"));

    let mut authored = plan.clone();
    authored.bindings.to_mut()[size].written = true;
    let mut wrong_word = plan;
    wrong_word.strings.set(id, "small");
    for invalid in [authored, wrong_word] {
        assert!(exact_core_link::admit_ios(&invalid, false)
            .unwrap_err()
            .contains("value.style.control_size"));
    }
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
fn video_controls_are_admitted_on_both_apple_hosts() {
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
            AdmissionHost::Gtk,
            AdmissionHost::AndroidCanvas,
            AdmissionHost::AppKit,
            AdmissionHost::UIKit,
        ] {
            let admission = links.admit_on(host, &plan, |_, _| {}).unwrap();
            let refuses = matches!(host, AdmissionHost::Portable | AdmissionHost::Gtk);
            assert_eq!(
                admission.missing.contains_key("value.prop.controls"),
                controls && refuses,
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
    let mut hosts = SwiftHooks::default();
    let inputs = |hosts: &SwiftHooks| {
        CapturedInputs::for_plan(&plan, false, false, false, hosts.needs_shown_input(false))
    };
    assert!(inputs(&hosts).is_none());
    hosts.native_views = true;
    assert!(inputs(&hosts).is_some_and(|inputs| inputs.shown));
}

#[test]
fn product_names_derive_from_manifest_and_keep_shared_hosts_fixed() {
    use super::publication::ProductNames;

    let mut manifest = contract::Manifest::default();
    let unnamed = ProductNames::for_build(&manifest, false).unwrap();
    assert_eq!(
        (unnamed.product.as_str(), unnamed.module.as_str()),
        ("Hello", "ExactHello")
    );

    manifest.name = "Plant Life".into();
    let app = ProductNames::for_build(&manifest, false).unwrap();
    assert_eq!(
        (app.product.as_str(), app.module.as_str()),
        ("Plant Life", "Plant_Life")
    );
    assert_eq!(app.bundle_dir(), "Plant Life.app");
    assert_eq!(app.display_name, None);

    let shared = ProductNames::for_build(&manifest, true).unwrap();
    assert_eq!(
        (shared.product.as_str(), shared.module.as_str()),
        ("Hello", "ExactHello")
    );
    assert_eq!(shared.display_name, None);

    manifest.name = "24x7: App".into();
    let sanitized = ProductNames::for_build(&manifest, false).unwrap();
    assert_eq!(
        (sanitized.product.as_str(), sanitized.module.as_str()),
        ("24x7 App", "_4x7_App")
    );
    assert_eq!(sanitized.display_name.as_deref(), Some("24x7: App"));

    manifest.json["short_name"] = "24x7".into();
    let short = ProductNames::for_build(&manifest, false).unwrap();
    assert_eq!(short.display_name.as_deref(), Some("24x7"));

    // XML-illegal short_name fails before bundle creation (P13).
    let mut bad_manifest = contract::Manifest::default();
    bad_manifest.name = "Notes".into();
    bad_manifest.json["short_name"] = "N\u{0001}otes".into();
    let bad_dir = tempfile::tempdir().unwrap();
    let bad_out = bad_dir.path().join("never-created");
    let failure = ProductNames::prepare(&bad_out, &bad_manifest, false)
        .err()
        .expect("illegal XML scalar in short_name must fail");
    assert_eq!(failure.class(), exact_diag::Class::Finding);
    let err = failure.to_string();
    assert!(err.contains("short_name") && err.contains("U+0001"));
    let argv: Vec<String> = [
        "exact-apple-tool",
        "build",
        "simulator",
        "core",
        "--app",
        "/tmp/Notes/app.contract",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let outcome = failure.outcome_of(argv.clone());
    assert_eq!(outcome.findings.len(), 1);
    assert_eq!(outcome.findings[0].id, crate::failure::CHECK_FAILED.name);
    assert_eq!(
        outcome.findings[0].fixes[0].action,
        exact_diag::Action::Command { argv }
    );
    assert!(
        !bad_out.exists(),
        "must not create output directory on refusal"
    );

    // Resident plist options keep prebuilt Hello/ExactHello defaults for any app name.
    let mut notes = contract::Manifest::default();
    notes.name = "Notes".into();
    let resident_opts = super::publication::plist_options(
        "org.exact.notes",
        &notes.name,
        false,
        false,
        false,
        Vec::new(),
        &notes,
    )
    .unwrap();
    let resident_xml = exact_apple_stamp::plist::render_info_plist(&resident_opts);
    assert!(resident_xml.contains("<key>CFBundleExecutable</key><string>Hello</string>"));
    assert!(resident_xml.contains("<key>CFBundleName</key><string>Notes</string>"));
    assert!(resident_xml
        .contains("<key>UISceneDelegateClassName</key><string>ExactHello.SceneDelegate</string>"));

    // Shared hosts include dev-device (Own::DynamicCore) and ModuleHost.
    let dev_device = super::core_product::Selected::of(&super::BuildAction::LinkOwn(
        super::core_product::Own::DynamicCore,
    ));
    assert!(dev_device.is_shared_host());
    let module_host =
        super::core_product::Selected::of(&super::BuildAction::ModuleHost(Path::new("/tmp/host")));
    assert!(module_host.is_shared_host());
    let core_app = super::core_product::Selected::of(&super::BuildAction::LinkOwn(
        super::core_product::Own::Core,
    ));
    assert!(!core_app.is_shared_host());

    // Dotted product names append `.dSYM` rather than replacing the suffix after `.`.
    assert_eq!(
        super::dsym_path(Path::new("/out/App 2.0.app/App 2.0")),
        Path::new("/out/App 2.0.app/App 2.0.dSYM")
    );

    // Local provider module collisions resolve once into ProductNames and flow to Info.plist.
    let mut local_manifest = contract::Manifest::default();
    local_manifest.name = "LocalFoo".into();
    local_manifest.json["short_name"] = "Foo Short".into();
    let resolved = ProductNames::for_build(&local_manifest, false)
        .unwrap()
        .with_resolved_module(|m| matches!(m, "LocalFoo" | "LocalFooApp"));
    assert_eq!(resolved.module, "LocalFooAppApp");
    let mut local_opts = super::publication::plist_options(
        "org.exact.localfoo",
        &resolved.product,
        false,
        false,
        false,
        Vec::new(),
        &local_manifest,
    )
    .unwrap();
    resolved.apply(&mut local_opts);
    let local_xml = exact_apple_stamp::plist::render_info_plist(&local_opts);
    assert!(local_xml.contains("<key>CFBundleDisplayName</key><string>Foo Short</string>"));
    assert!(local_xml.contains(
        "<key>UISceneDelegateClassName</key><string>LocalFooAppApp.SceneDelegate</string>"
    ));
}

#[test]
fn symbol_index_ignores_module_prefix_and_catches_real_swift_declarations() {
    use crate::selection::SymbolIndex;

    // App named SceneSliderDemo or EchoEchoSceneSlider with only AppDelegate must not trigger SceneSlider audit.
    let clean_nm = "\
0000000000000060 T _$s15SceneSliderDemo11AppDelegateCACycfC
0000000000000120 D _$s15SceneSliderDemo11AppDelegateCN
0000000000000120 D _$s04EchoA11SceneSlider11AppDelegateCN
00000000000001f0 s __DATA__TtC15SceneSliderDemo11AppDelegate
0000000000000258 S _$s15SceneSliderDemoMXM
0000000000000060 T _$s11ImageLoader11AppDelegateCN
0000000000000060 T _$s12revisionWork11AppDelegateCN
";
    let clean = SymbolIndex::parse(clean_nm).unwrap();
    assert!(!clean.has_root("SceneSlider"));
    assert!(!clean.has_root("ImageLoader"));
    assert!(!clean.has_root("revisionWork"));
    assert!(clean.has_root("AppDelegate"));
    assert!(crate::selection::image_roots(clean_nm).unwrap().is_empty());

    let zero_mod =
        SymbolIndex::parse("0000000000000120 D _$s04EchoA11SceneSlider11AppDelegateCN\n").unwrap();
    assert!(!zero_mod.has_root("SceneSlider"));
    assert!(zero_mod.has_root("AppDelegate"));

    // Swift acronym word rules keep uppercase+lowercase together (`URLDemo` + `Motion` -> `B` = `Motion`,
    // `URLDemo` + `own` -> `B` = `own`), plus `AA` same-as-module nominal and member declarations.
    let acronym_motion =
        SymbolIndex::parse("0000000000000120 D _$s13URLDemoMotion0B4PoseVN\n").unwrap();
    assert!(acronym_motion.has_root("MotionPose"));
    assert!(!acronym_motion.has_root("DemoPose"));
    let acronym_own =
        SymbolIndex::parse("00000000000001f0 D _$s11URLDemo_own13SceneDelegateC0B3URLSSSgvpWvd\n")
            .unwrap();
    assert!(acronym_own.has_root("ownURL"));
    assert!(!acronym_own.has_root("DemoURL"));
    let aa_decl = SymbolIndex::parse("0000000000000120 D _$s10MotionPoseAAVN\n").unwrap();
    assert!(aa_decl.has_root("MotionPose"));

    // Exact module-name members use `AA` after the nominal context (`ownURL.SceneDelegate.ownURL`,
    // `revisionWork.SessionView.revisionWork`) while type metadata does not.
    let own_url_meta =
        SymbolIndex::parse("0000000000000120 D _$s6ownURL13SceneDelegateCN\n").unwrap();
    assert!(!own_url_meta.has_root("ownURL"));
    let own_url_field =
        SymbolIndex::parse("00000000000001f0 D _$s6ownURL13SceneDelegateCAASSSgvpWvd\n").unwrap();
    assert!(own_url_field.has_root("ownURL"));
    let rev_work_meta =
        SymbolIndex::parse("0000000000000120 D _$s12revisionWork11SessionViewCN\n").unwrap();
    assert!(!rev_work_meta.has_root("revisionWork"));
    let rev_work_field = SymbolIndex::parse(
        "00000000000001f0 D _$s12revisionWork11SessionViewCAASDySSSays6UInt32VGGvpWvd\n",
    )
    .unwrap();
    assert!(rev_work_field.has_root("revisionWork"));

    // Conformance descriptors, protocol witness tables, function signatures, and argument labels
    // where `AA` qualifies the module or sits under `LabelList` must not emit the module/label as a root.
    let witness_own_url =
        SymbolIndex::parse("0000000000000120 D _$s6ownURL13SceneTextAreaCAA0D9InputViewAAWP\n")
            .unwrap();
    assert!(!witness_own_url.has_root("ownURL"));
    assert!(witness_own_url.has_root("SceneTextArea"));
    assert!(witness_own_url.has_root("TextInputView"));

    let conformance_slider =
        SymbolIndex::parse("0000000000000120 D _$s11SceneSlider0A8TextAreaCAA0C9InputViewAAMc\n")
            .unwrap();
    assert!(!conformance_slider.has_root("SceneSlider"));
    assert!(conformance_slider.has_root("SceneTextArea"));
    assert!(conformance_slider.has_root("TextInputView"));

    let fn_sig_own_url = SymbolIndex::parse(
        "0000000000000120 T _$s6ownURL13shareCommandsyAA17AppleShareDecoderVAA11SessionViewCF\n",
    )
    .unwrap();
    assert!(!fn_sig_own_url.has_root("ownURL"));
    assert!(fn_sig_own_url.has_root("shareCommands"));
    assert!(fn_sig_own_url.has_root("AppleShareDecoder"));
    assert!(fn_sig_own_url.has_root("SessionView"));

    let label_list =
        SymbolIndex::parse("0000000000000120 T _$s5Notes7perform6ownURLySS_tF\n").unwrap();
    assert!(label_list.has_root("perform"));
    assert!(label_list.has_root("String"));
    assert!(!label_list.has_root("ownURL"));

    // Live SceneSlider inside module SceneSliderDemo uses Swift word substitution (`0aB0`),
    // MotionPose inside Motion uses trailing literal (`0A4Pose`), revisionWork inside Work
    // uses subsequent member substitution (`08revisionA0`), and ownURL inside ownURLDemo
    // uses trailing literal (`0A3URL`).
    let seeded_nm = "\
0000000000000120 D _$s15SceneSliderDemo0aB0CN
0000000000000120 D _$s6Motion0A4PoseVN
0000000000000120 D _$s4Work11SessionViewC08revisionA033_0123456789ABCDEF0123456789ABCDEFLLSDySSSiGvpfi
0000000000000120 D _$s10ownURLDemo13SceneDelegateC0A3URLSSSgvpWvd
0000000000000120 D _$s5Notes11ImageLoaderCN
0000000000000120 T _exact_host_create
                 U _OBJC_CLASS_$_UIRefreshControl
";
    let seeded = SymbolIndex::parse(seeded_nm).unwrap();
    assert!(seeded.has_root("SceneSlider"));
    assert!(seeded.has_root("MotionPose"));
    assert!(seeded.has_root("revisionWork"));
    assert!(seeded.has_root("ownURL"));
    assert!(seeded.has_root("ImageLoader"));
    assert!(seeded.has_c_symbol("exact_host_create"));
    assert!(seeded.has_root("UIRefreshControl"));
    assert_eq!(
        crate::selection::image_roots(seeded_nm).unwrap(),
        ["ImageLoader"]
    );

    // Suffixed image constructor C entry points match while non-underscore lookalikes and
    // Swift modules containing the constructor text do not.
    assert_eq!(
        crate::selection::image_roots("T _exact_images_clock_shown_create_styled_inputs\n")
            .unwrap(),
        vec!["exact_images_clock_shown_create"]
    );
    assert_eq!(
        crate::selection::image_roots("T _exact_images_clock_shown_create_guarded_dialogs\n")
            .unwrap(),
        vec!["exact_images_clock_shown_create"]
    );
    assert!(crate::selection::image_roots(
        "T _exact_images_clock_shown_createExtra\n0000000000000060 T _$s31exact_images_clock_shown_create11AppDelegateCN\n"
    )
    .unwrap()
    .is_empty());

    // Release marker audit accepts a module named ownURLDemo and rejects a live ownURL member.
    let release_own_url_demo =
        SymbolIndex::parse("0000000000000060 T _$s10ownURLDemo13SceneDelegateCN\n").unwrap();
    let release_expect = || super::publication::MarkerExpectations {
        flavor: "release",
        platform: "device",
        development: false,
        reference: false,
        resident: false,
        launch_marks: false,
        notes_checks: false,
        observed: false,
        own_observed: false,
        admits_canvas: false,
        sites_symbol: "exact_session_development_sites",
    };
    super::publication::verify_executable_markers(
        &release_own_url_demo,
        b"10ownURLDemo13SceneDelegateCN",
        release_expect(),
    )
    .unwrap();
    super::publication::verify_executable_markers(&witness_own_url, b"", release_expect()).unwrap();
    super::publication::verify_executable_markers(&fn_sig_own_url, b"", release_expect()).unwrap();
    let leaked_own_url =
        SymbolIndex::parse("00000000000001f0 D _$s10ownURLDemo13SceneDelegateC0A3URLSSSgvpWvd\n")
            .unwrap();
    assert!(
        super::publication::verify_executable_markers(&leaked_own_url, b"", release_expect())
            .unwrap_err()
            .to_string()
            .contains("ownURL")
    );
    assert!(
        super::publication::verify_executable_markers(&own_url_field, b"", release_expect())
            .unwrap_err()
            .to_string()
            .contains("ownURL")
    );

    // Demangler failures surface as typed envelopes (never panicking or returning an empty index).
    let mut missing = std::process::Command::new("/bin/sh");
    missing.args([
        "-c",
        "echo 'xcrun: error: unable to find utility swift-demangle' >&2; exit 72",
    ]);
    let missing_err = crate::selection::symbols::run_demangler(
        &mut missing,
        &["_$s6ownURL13SceneDelegateCN".into()],
    )
    .unwrap_err();
    assert_eq!(missing_err.class(), exact_diag::Class::Environment);
    let env = exact_op::Envelope::new(
        Some("build"),
        missing_err.outcome_of(vec!["exact-apple-tool".into()]),
        exact_op::Receipt {
            tool: "exact-apple-tool".into(),
            version: "0".into(),
            argv: Vec::new(),
            input: serde_json::Value::Null,
            elapsed_ms: 0,
        },
        false,
    );
    assert_eq!(env.exit_code, 3);
    assert_eq!(env.findings[0].id, crate::failure::ENVIRONMENT.name);
    assert!(env.findings[0].message.contains("unable to find utility"));

    // A tool that closes stdin early and exits 0 must still fail rather than silently truncating.
    let mut early_close = std::process::Command::new("/bin/sh");
    early_close.args(["-c", "exec 0<&-; exit 0"]);
    let big_batch: Vec<String> = (0..8000)
        .map(|i| format!("_$s6ownURL13SceneDelegateC{i:06}CN"))
        .collect();
    let pipe_err = crate::selection::symbols::run_demangler(&mut early_close, &big_batch)
        .expect_err("early stdin close must fail instead of returning a partial index");
    assert!(pipe_err.to_string().contains("closed stdin"));
}

#[test]
fn radio_segments_follow_the_plan_and_reloadable_host() {
    let source = r#"component App:
  state current = "A"
  action choose(value: string):
    current = value
  view:
    row role="radiogroup" aria-label="Mode":
      for item in ["A", "B"] key=item:
        button role="radio" aria-checked=(current == item) press=choose(item) flex-grow=1 flex-basis=0:
          text item
"#;
    let selects = |source: &str, reloadable| {
        let plan = contract::compile(source).unwrap();
        let mut sources = Vec::new();
        let mut own = super::core_product::Selected::of(&super::BuildAction::Link);
        let hosts = select_opt_in_hosts(
            &plan,
            &super::root().join("apps/hello"),
            false,
            false,
            reloadable,
            &mut sources,
            &mut own,
        )
        .unwrap();
        let selected = sources.iter().any(|s| s.ends_with("RadioSegments.swift"));
        assert_eq!(selected, hosts.radio_segments);
        let mut links = String::new();
        SwiftHooks {
            radio_segments: selected,
            scroll_touch: true,
            ..Default::default()
        }
        .emit(&mut links);
        assert_eq!(links.contains("struct RadioGroups"), !selected);
        assert_eq!(
            links.contains("extension RadioSegments: SceneTapTarget"),
            selected
        );
        selected
    };
    assert!(selects(source, false));
    let mixed = include_str!("../../tests/accessibility/radio.contract");
    assert!(selects(mixed, false));
    exact_core_link::admit_ios(&contract::compile(mixed).unwrap(), false).unwrap();
    for role in ["radio", "radiogroup"] {
        let custom = source.replace(
            &format!("role=\"{role}\""),
            &format!("role=\"{role}\" appearance=\"none\""),
        );
        assert!(!selects(&custom, false), "{role}");
    }
    let plain = source.replace("radiogroup", "group");
    assert!(!selects(&plain, false));
    assert!(selects(&plain, true));
    assert!(!selects(
        include_str!("../../../../apps/hello/app.contract"),
        false
    ));
}

#[test]
fn only_search_inputs_select_the_search_editor() {
    let hello = contract::compile(include_str!("../../../../apps/hello/app.contract")).unwrap();
    let mut sources = Vec::new();
    let mut hello_hooks = SwiftHooks {
        field: crate::selection::native(&hello, "Field"),
        ..Default::default()
    };
    hello_hooks.configure_window_hosts(&hello, false, false, false, false, false);
    hello_hooks.select_editors(false, false, &mut sources);
    assert!(!hello_hooks.search_field && sources.is_empty());

    for (ty, padded, reloadable, selected) in [
        (r#""text""#, false, false, false),
        (r#"(secure ? "password" : "text")"#, true, false, false),
        (r#""search""#, false, false, true),
        (r#""SEARCH""#, false, false, true),
        (r#"(secure ? "text" : "search")"#, true, false, true),
        (r#""text""#, true, true, true),
    ] {
        let padding = if padded { " padding=8" } else { "" };
        let plan = contract::compile(&format!(
            r#"component App:
  state secure = false
  view:
    input type={ty}{padding} placeholder="Code" aria-label="Code"
"#,
        ))
        .unwrap();
        let mut hooks = SwiftHooks {
            field: crate::selection::native(&plan, "Field"),
            native_hints: crate::selection::native_hints(&plan),
            padded_fields: crate::selection::field_insets(&plan),
            ..Default::default()
        };
        let mut sources = Vec::new();
        hooks.configure_window_hosts(&plan, false, false, false, false, reloadable);
        hooks.select_editors(false, true, &mut sources);
        let mut links = String::new();
        hooks.emit(&mut links);
        let linked = |name: &str| sources.iter().any(|path| path.ends_with(name));
        assert!(links.contains("func applyTextInputHints("));
        assert_eq!(linked("SearchField.swift"), selected, "{ty}");
        assert_eq!(
            linked("InsetSearchTextField.swift"),
            selected && padded,
            "{ty}"
        );
        assert_eq!(
            links.contains("return singleLineFieldType("),
            selected,
            "{ty}"
        );
        assert_eq!(
            links.contains("typealias PlatformSearchField"),
            selected && !padded,
            "{ty}"
        );
    }
}
