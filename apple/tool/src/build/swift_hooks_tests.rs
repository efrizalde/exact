use super::{DeliveryHooks, SwiftHooks, DELIVERY_HOOKS, ORIGIN_DELIVERY_HOOKS};

fn keeps(hooks: SwiftHooks) -> bool {
    let mut out = String::new();
    hooks.emit_host_hooks(&mut out);
    out.contains("exact_session_keep_turns(session)")
}

#[test]
fn a_resident_session_is_not_asked_to_keep_turn_records() {
    let created = |resident| super::create_app_session("create", "measure", resident);
    assert!(created(false).contains("keepTurnRecords(made)"));
    assert!(!created(true).contains("keepTurnRecords"));
}

#[test]
fn a_label_defers_only_to_the_controls_a_product_selects() {
    let hook = |hooks: SwiftHooks| {
        let mut out = String::new();
        hooks.emit_host_hooks(&mut out);
        out.lines()
            .find(|line| line.contains("func drawsItsOwnText"))
            .map(str::to_owned)
    };
    let typography = || SwiftHooks {
        typography: true,
        ..SwiftHooks::default()
    };
    assert_eq!(hook(typography()), None);
    assert_eq!(
        hook(SwiftHooks {
            button: true,
            ..SwiftHooks::default()
        }),
        None
    );
    let button = hook(SwiftHooks {
        button: true,
        ..typography()
    })
    .unwrap();
    assert!(button.contains("view is UIButton") && !button.contains("UITextField"));
    let both = hook(SwiftHooks {
        button: true,
        field: true,
        ..typography()
    })
    .unwrap();
    assert!(both.contains("view is UIButton || view is UITextField"));
    let select_only = hook(SwiftHooks {
        select_control: true,
        ..typography()
    })
    .unwrap();
    assert!(select_only.contains("view is UIButton") && !select_only.contains("UITextField"));

    let mut shown_select = String::new();
    SwiftHooks {
        select_control: true,
        captured_shown: true,
        ..SwiftHooks::default()
    }
    .emit_host_hooks(&mut shown_select);
    assert!(
        shown_select.contains("guard let shown = snapshot.shown(target) else"),
        "deliverSelectValue unwraps snapshot first and must not optional-chain snapshot?.shown"
    );
    assert!(!shown_select.contains("snapshot?.shown(target)"));
}

#[test]
fn only_a_product_with_a_drive_caller_keeps_turn_records() {
    let default = SwiftHooks::default;
    assert!(!keeps(default()));
    assert!(keeps(SwiftHooks {
        development: true,
        ..default()
    }));
    assert!(keeps(SwiftHooks {
        list_acceptance: true,
        ..default()
    }));
}

#[test]
fn row_recycle_hooks_are_void_without_lists_and_stub_only_unselected_features() {
    let mut plain = String::new();
    SwiftHooks::default().emit(&mut plain);
    assert!(plain.contains("typealias RowRecyclePlan = Void"));
    assert!(plain.contains("func prepareRowRecycle("));
    assert!(!plain.contains("func rowRecycleShapeFlags("));

    let mut list = String::new();
    SwiftHooks {
        row_recycle: true,
        images: true,
        hover: true,
        ..SwiftHooks::default()
    }
    .emit(&mut list);
    assert!(!list.contains("typealias RowRecyclePlan = Void"));
    assert!(list.contains("SceneFlag.nativeHover"));
    assert!(!list.contains("func resetRecycledImage("));
    assert!(!list.contains("func resetRecycledHover("));
    assert!(!list.contains("func resetRecycledLabel("));
    assert!(!list.contains("func clearAttributedForTypography("));
    let input_stub = "func resetRecycledInput(_ id: UInt32, _ view: UIView) {}";
    assert!(list.contains(input_stub));
    assert!(!list.contains("clearImageLoadFailure"));

    let mut list_with_fields_and_typography = String::new();
    SwiftHooks {
        row_recycle: true,
        typography: true,
        field: true,
        ..SwiftHooks::default()
    }
    .emit(&mut list_with_fields_and_typography);
    assert!(!list_with_fields_and_typography.contains("func resetRecycledInput("));
    assert!(list_with_fields_and_typography.contains(
        "func clearAttributedForTypography(_ view: SessionView, _ label: UILabel) { view.clearAttributedWithoutKernScan(label) }"
    ));
    assert!(list_with_fields_and_typography.contains(
        "func resetRecycledLabel(_ view: SessionView, _ child: UIView) { view.resetRecycledTypography(child) }"
    ));
}

#[test]
fn ibex_carrier_hooks_are_empty_stubs_until_opted_in() {
    let mut plain = String::new();
    SwiftHooks::default().emit(&mut plain);
    assert!(plain.contains("@inline(__always) func prepareIbexCarrier() -> AnyObject? { nil }"));
    assert!(!plain.contains("IbexCarrierHost"));
    assert!(!plain.contains("installIbexCarrier"));
    assert!(!plain.contains("pumpIbexCarrier"));

    let mut wired = String::new();
    SwiftHooks {
        ibex_carrier: true,
        ..SwiftHooks::default()
    }
    .emit(&mut wired);
    assert!(wired.contains("IbexCarrierHost.loadBundled(plan: $0)"));
    assert!(!wired.contains("DeliveryHost"));
    assert!(wired.contains("(carrier as? IbexCarrierHost)?.close()"));
    assert!(wired.contains("func installIbexCarrier("));
    assert!(wired.contains("func pumpIbexCarrier("));
    assert!(wired.contains("func closeIbexCarrierHost("));

    // Both snapshot installation and live sampling use the same viewport query.
    assert!(super::GESTURE_BRIDGE_C_HEADER.contains(
        "bool exact_gesture_reorder_refresh(void *, double, uint64_t, void *, ExactReorderListQuery);"
    ));
    assert!(super::GESTURE_BRIDGE_C_HEADER
        .contains("typedef void (*ExactReorderVisit)(const void *, void *, ExactReorderRowEmit);"));
    assert!(super::GESTURE_BRIDGE_C_HEADER.contains(
        "bool exact_gesture_reorder_sync_snapshot(void *, const void *, ExactReorderVisit, double, void *, ExactReorderListQuery, ExactReorderHandleEmit);"
    ));
    let (image_header, image_swift) = crate::build::images::image_api().unwrap();
    assert!(image_header.contains(
        "void exact_images_snapshot_visit_reorders(const void *, void *, ExactReorderRowEmit);"
    ));
    assert!(image_swift
        .contains("let exact_snapshot_visit_reorders = exact_images_snapshot_visit_reorders"));

    let mut delivered = String::new();
    SwiftHooks {
        ibex_carrier: true,
        delivery: DeliveryHooks::View,
        ..SwiftHooks::default()
    }
    .emit(&mut delivered);
    assert!(delivered.contains(
        "DeliveryHost.loadPlanAndAsset(attachedTo: view, planName: \"hello.plan\", assetName: \"app.ibc\")"
    ));
    assert!(delivered.contains("host.onDemoted"));
    assert!(delivered.contains("carrier.reload(plan: p, ibc: b)"));

    let mut origin_delivered = String::new();
    SwiftHooks {
        ibex_carrier: true,
        delivery: DeliveryHooks::Origin,
        ..SwiftHooks::default()
    }
    .emit(&mut origin_delivered);
    assert!(origin_delivered.contains("planName: \"origin.plan\", assetName: \"app.ibc\""));
}

#[test]
fn delivery_hooks_are_emitted_only_when_opted_in() {
    let mut plain = String::new();
    SwiftHooks::default().emit(&mut plain);
    assert!(
        !plain.contains("Delivery"),
        "an app without delivery.json names no hook"
    );

    let mut wired = String::new();
    SwiftHooks {
        delivery: DeliveryHooks::View,
        ..SwiftHooks::default()
    }
    .emit(&mut wired);
    assert_eq!(wired.matches(DELIVERY_HOOKS).count(), 1);
    assert!(
        !DELIVERY_HOOKS.contains("try"),
        "a refused launch must fall back, not throw"
    );
    assert!(!wired.contains("OriginStartup"));

    let mut origin = String::new();
    SwiftHooks {
        delivery: DeliveryHooks::Origin,
        ..SwiftHooks::default()
    }
    .emit(&mut origin);
    assert_eq!(origin.matches(ORIGIN_DELIVERY_HOOKS).count(), 1);
    assert!(origin.contains("DeliveryHost.originPlanPath(attachedTo: startup)"));
    assert!(origin.contains("DeliveryHost.transfer(from: startup, to: view)"));
}

/// The origin start reads the delivered envelope, so the plan is resolved before
/// `exact_origin_begin`, and the host reaches the mounted view before it opens.
#[test]
fn origin_startup_resolves_delivery_before_its_start_and_hands_the_host_to_its_view() {
    let source = include_str!("../../../swift/OriginStartup.swift");
    let at = |needle: &str| {
        source
            .find(needle)
            .unwrap_or_else(|| panic!("OriginStartup.swift names {needle}"))
    };
    assert!(at("originDeliveryPlan(self)") < at("start = exact_origin_begin("));
    assert!(at("transferOriginDelivery(self, to: host)") < at("host.open(\"exact3:///\""));
    assert!(at("closeOriginDelivery(self)") > at("func sceneDidDisconnect"));
}

#[path = "gesture_hooks_tests.rs"]
mod gesture;

#[test]
fn gesture_bridge_hooks_are_empty_stubs_until_opted_in() {
    let mut plain = String::new();
    SwiftHooks {
        appearance: true,
        ..SwiftHooks::default()
    }
    .emit(&mut plain);
    assert!(
        plain.contains("@inline(__always) func hasGestureBridge(_ view: UIView) -> Bool { false }")
    );
    assert!(!plain.contains("func attachGestureBridge("));
    assert!(plain.contains("@inline(__always) func gestureFace(_ id: UInt32) {}"));
    assert!(plain.contains("@inline(__always) func resetRecycledGesture(_ view: UIView) {}"));
    assert!(!plain.contains("func syncGestureBridge("));
    assert!(plain.contains("@inline(__always) func detachAllGestureBridges() {}"));
    assert!(!plain.contains("ExactGestureBridge"));
    assert!(!plain.contains("ScrollPolicyPan"));
    let mut pans = String::new();
    SwiftHooks {
        appearance: true,
        transform: true,
        ..Default::default()
    }
    .emit(&mut pans);
    assert!(pans.contains("$0 is ScrollPolicyPan"));
    assert!(!pans.contains("ExactGestureBridge"));

    let mut wired = String::new();
    SwiftHooks {
        appearance: true,
        gestures: true,
        ..SwiftHooks::default()
    }
    .emit(&mut wired);
    assert!(!wired.contains("func attachGestureBridge("));
    assert!(wired.contains("func hasGestureBridge(_ view: UIView) -> Bool { view.gestureRecognizers?.contains(where: { $0 is ExactGestureBridge || $0 is ExactReorderRecognizer || $0 is ExactHeightDrag }) == true }"));
    assert!(wired.contains("SceneTable.gesture.rawValue"));
    assert!(wired.contains("ExactGestureBridge.sync(view, in: self, row: row, dsl: dsl)"));
    assert!(wired.contains("ExactGestureBridge.detach(view, returningTo: self)"));
    assert!(wired.contains("GestureSessionHost.closeHost(self)"));
    assert!(wired.contains("ExactGestureBridge.detach(view)"));
    assert!(!wired.contains("func syncGestureBridge("));
    assert!(!wired.contains("func detachGestureBridge(_ bridge:"));
    assert!(super::GESTURE_BRIDGE_C_HEADER.contains("exact_gesture_sample_transform"));
    assert!(super::GESTURE_BRIDGE_C_HEADER.contains("exact_gesture_handoff_bounds"));
    assert_eq!(
        super::scene_catalogue(false, false, true, true, false),
        "rust-native"
    );
    assert_eq!(
        super::scene_catalogue(true, false, true, true, true),
        "rust-vectors-native-images"
    );
}

#[test]
fn tier2_hooks_keep_standalone_glyph_text_interactive_and_control_labels_non_interactive() {
    let mut plain = String::new();
    SwiftHooks::default().emit(&mut plain);
    assert!(
        plain.contains(
            "@inline(__always) func isNonInteractiveTextView(_ view: UIView) -> Bool { view is UILabel }"
        ),
        "{plain}"
    );

    let mut tier2 = String::new();
    SwiftHooks {
        tier2_text: true,
        ..SwiftHooks::default()
    }
    .emit(&mut tier2);
    assert!(tier2.contains("guard view is GlyphTextView else { return false }"));
    assert!(tier2.contains("if ancestor is UIControl { return true }"));
    assert!(tier2.contains("if ancestor === self { return false }"));
    assert!(!tier2.contains("view is UILabel || view is GlyphTextView"));
}

#[test]
fn sdui_hooks_are_void_without_surfaces_and_bind_session_bridge_when_selected() {
    let mut plain = String::new();
    SwiftHooks::default().emit(&mut plain);
    assert!(plain.contains("typealias ExactSduiHostRef = Void"));
    assert!(plain.contains("func hasSduiBridge() -> Bool { false }"));
    assert!(plain.contains("func attachSduiBridgeIfSelected("));
    assert!(!plain.contains("ExactSduiSessionBridge"));

    let mut enabled = String::new();
    SwiftHooks {
        sdui: true,
        ..SwiftHooks::default()
    }
    .emit(&mut enabled);
    assert!(enabled.contains("typealias ExactSduiHostRef = ExactSduiSessionBridge"));
    assert!(enabled.contains("ExactSduiSessionBridge(sessionId: sessionId"));
    assert!(enabled.contains("viewportHeight: bounds.height"));
    assert!(enabled.contains("func hasSduiBridge() -> Bool { true }"));
}

#[test]
fn fold_source_matches_the_selected_sdk() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("SDKSettings.json");
    let select = || crate::build::fold_sdk_source(dir.path().to_str().unwrap());
    assert!(select().is_err());
    for (version, file) in [
        ("26.5", "FoldContinuous.swift"),
        ("27.0.2", "FoldContinuous.swift"),
        ("27.1", "FoldHinge.swift"),
        ("27.10.1", "FoldHinge.swift"),
        ("28", "FoldHinge.swift"),
    ] {
        std::fs::write(&path, format!(r#"{{"Version":"{version}"}}"#)).unwrap();
        assert!(select().unwrap().ends_with(file), "{version}");
    }
    for bad in ["{", "{}", r#"{"Version":"27.x"}"#] {
        std::fs::write(&path, bad).unwrap();
        assert!(select().is_err(), "{bad}");
    }
}

#[test]
fn fold_env_hooks_are_absent_by_default_and_emitted_when_selected_1245() {
    let mut plain = String::new();
    SwiftHooks::default().emit(&mut plain);
    assert!(
        !plain.contains("FoldHost"),
        "P9: default Links.swift must not mention FoldHost"
    );
    assert!(!plain.contains("sendViewportSample"));
    assert!(!plain.contains("prepareFoldHost"));
    assert!(!plain.contains("closeFoldHost"));

    let mut wired = String::new();
    SwiftHooks {
        viewport: true,
        fold_env: true,
        ..SwiftHooks::default()
    }
    .emit(&mut wired);
    assert!(
        wired.contains("func prepareFoldHost(_ view: SessionView) { FoldHost.ensure(on: view) }")
    );
    assert!(wired.contains("func foldSampleNeedsReport(_ view: SessionView) -> Bool"));
    assert!(wired.contains("func sendViewportSample(_ view: SessionView"));
    assert!(wired.contains("func engineSplitColumnFrames(_ view: SessionView"));
    assert!(
        wired.contains("func closeFoldHost(_ view: SessionView) { FoldHost.detach(from: view) }")
    );
}

#[test]
fn fold_env_selection_omits_hello_and_selects_fold_regions_and_splits_1245() {
    let hello = contract::compile_path(&crate::root().join("apps/hello/app.contract")).unwrap();
    assert!(
        !crate::selection::fold_env(&hello),
        "P9: apps/hello must never select FoldHost.swift"
    );

    let notes = contract::compile_path(&crate::root().join("apps/notes/app.contract")).unwrap();
    assert!(
        !crate::selection::fold_env(&notes),
        "P9: apps/notes must not select FoldHost.swift"
    );

    let keyboard = contract::compile("component App:\n  action ping():\n    let x = 1\n  view:\n    main keyboardgeometrychange=ping\n").unwrap();
    assert!(crate::selection::fold_env(&keyboard));
    assert!(crate::selection::keyboard_geometry(&keyboard));
    assert!(!crate::selection::keyboard_geometry(&hello));
    let mut links = String::new();
    SwiftHooks {
        fold_env: true,
        keyboard_geometry: true,
        ..SwiftHooks::default()
    }
    .emit(&mut links);
    assert!(links.contains("exact_session_keyboard_settled"));
    let segments = contract::compile(include_str!(
        "../../../../contract/corpus/segments.contract"
    ))
    .unwrap();
    assert!(crate::selection::fold_env(&segments));

    let regions_only = contract::compile(
        "component App\n  view\n    view padding-top=\"env(-exact-layout-margins-inset-top)\"\n      text \"Hi\"\n",
    )
    .unwrap();
    assert!(crate::selection::fold_env(&regions_only));

    let segment_style_only = contract::compile(
        "component App\n  view\n    view width=\"env(viewport-segment-width 0 0)\"\n      text \"Hi\"\n",
    )
    .unwrap();
    assert!(crate::selection::fold_env(&segment_style_only));

    let split_plan = contract::compile(
        "routes nav\n  inbox \"/\" split Inbox width=240 minWidth=600 empty=Empty\n    item \"/item/:id: uint\" Item\n  notfound NotFound\ncomponent App\n  view\n    main\n      outlet\ncomponent Inbox\n  view\n    text \"Inbox\"\ncomponent Empty\n  view\n    text \"Empty\"\ncomponent Item\n  props\n    id: number\n  view\n    text `${id}`\ncomponent NotFound\n  props\n    url: string\n  view\n    text url\n",
    )
    .unwrap();
    assert!(crate::selection::fold_env(&split_plan));

    let plain_viewport_pointer = contract::compile(
        "type Viewport = {\n  pointer: string,\n}\ncomponent App:\n  resource vp = exactViewport() as shape Viewport\n  view:\n    text vp.pointer\n",
    )
    .unwrap();
    assert!(!crate::selection::fold_env(&plain_viewport_pointer));
    assert!(!crate::selection::viewport_preferences(
        &plain_viewport_pointer
    ));
    for (name, ty) in [
        ("prefersReducedMotion", "bool"),
        ("prefersReducedTransparency", "bool"),
        ("prefersContrast", "string"),
        ("prefersColorScheme", "string"),
    ] {
        let source = format!(
            "type V = {{ {name}: {ty} }}\ncomponent App:\n  resource v = exactViewport() as shape V\n  view:\n    text `${{v.{name}}}`\n"
        );
        let plan = contract::compile(&source).unwrap();
        assert!(crate::selection::viewport_preferences(&plan), "{name}");
        assert!(crate::selection::fold_env(&plan), "{name}");
    }
}

#[test]
fn textarea_hooks_are_absent_by_default_and_selected_only_for_textarea_plans_1245_s2() {
    let mut plain = String::new();
    SwiftHooks {
        field: true,
        typography: true,
        ..SwiftHooks::default()
    }
    .emit(&mut plain);
    assert!(
        !plain.contains("SceneTextArea"),
        "P9: field-only Links.swift must not mention SceneTextArea"
    );
    assert!(!plain.contains("textAreaViewType"));
    assert!(!plain.contains("UITextView"));

    let mut wired = String::new();
    SwiftHooks {
        field: true,
        textarea: true,
        typography: true,
        native_hints: true,
        text_styles: true,
        ..SwiftHooks::default()
    }
    .emit(&mut wired);
    assert!(wired.contains(
        "func textAreaViewType(_ view: SessionView) -> UIView.Type? { SceneTextArea.self }"
    ));
    assert!(wired.contains("func installTextAreaView(_ view: SessionView"));
    assert!(wired.contains("func retireTextArea(_ view: SessionView"));
    assert!(wired.contains("func disposeTextArea(_ view: SessionView"));
    assert!(wired.contains("func applyTextAreaGate(_ view: SessionView"));
    assert!(wired.contains("func applyTextInputHints(_ id: UInt32"));
    assert!(wired.contains("func textInputAlignmentFor(_ id: UInt32"));
    assert!(wired.contains("func applyTextInputDirection(_ id: UInt32"));
    assert!(wired.contains("view is UITextView"));

    // P9: apps/hello, apps/shop, apps/caltrain, and apps/notes (input-only) must NOT select TextArea.swift.
    for app in ["hello", "shop", "caltrain", "notes"] {
        let plan = contract::compile_path(&crate::root().join(format!("apps/{app}/app.contract")))
            .unwrap();
        assert!(
            !crate::selection::textarea(&plan),
            "P9: apps/{app} must not select TextArea.swift (0 B)"
        );
    }

    // A plan declaring `textarea` MUST select TextArea.swift.
    let multiline = contract::compile(
        "component App\n  state body = \"\"\n  action edit(v: string)\n    body = v\n  view\n    textarea value=body input=edit aria-label=\"Body\"\n",
    )
    .unwrap();
    assert!(crate::selection::textarea(&multiline));
    assert!(crate::selection::native(&multiline, "Field"));

    // Single-line `input` must NOT select TextArea.swift.
    let single = contract::compile(
        "component App\n  state title = \"\"\n  action edit(v: string)\n    title = v\n  view\n    input value=title input=edit aria-label=\"Title\"\n",
    )
    .unwrap();
    assert!(!crate::selection::textarea(&single));
    assert!(crate::selection::native(&single, "Field"));
}

#[test]
fn modal_sheet_layout_hook_is_emitted_only_for_sheet_products() {
    let push_only = contract::compile(
        "routes nav\n  home \"/\" Home\n    detail \"/detail\" Detail\n  notfound NotFound\ncomponent App\n  view\n    column\n      outlet\ncomponent Home\n  view\n    text \"Home\"\ncomponent Detail\n  view\n    text \"Detail\"\ncomponent NotFound\n  view\n    text \"404\"\n",
    )
    .unwrap();
    let mut push_hooks = SwiftHooks::default();
    push_hooks.configure_window_hosts(&push_only, true, false, false, false, false);
    assert!(!push_hooks.modal_sheets);
    let mut push_out = String::new();
    push_hooks.emit(&mut push_out);
    assert!(!push_out.contains("func sceneContentDidLayoutHook("));
    assert!(!push_out.contains("func scheduleModalBoundsSyncHook("));

    let with_sheet = contract::compile(
        "routes nav\n  home \"/\" Home\n    edit \"/edit\" modal Edit\n  notfound NotFound\ncomponent App\n  view\n    column\n      outlet\ncomponent Home\n  view\n    text \"Home\"\ncomponent Edit\n  view\n    text \"Edit\"\ncomponent NotFound\n  view\n    text \"404\"\n",
    )
    .unwrap();
    let mut sheet_hooks = SwiftHooks::default();
    sheet_hooks.configure_window_hosts(&with_sheet, true, false, false, false, false);
    assert!(sheet_hooks.modal_sheets);
    let mut sheet_out = String::new();
    sheet_hooks.emit(&mut sheet_out);
    assert!(sheet_out
        .contains("func sceneContentDidLayoutHook(_ view: SessionView, _ content: UIView)"));
    assert!(sheet_out.contains("func scheduleModalBoundsSyncHook(_ view: SessionView)"));
}

#[test]
fn scroll_image_rebalance_hook_emits_for_images_and_appearance_only() {
    let mut plain = String::new();
    SwiftHooks::default().emit(&mut plain);
    assert!(!plain.contains("func notifyScrollRebalanceImages("));

    let mut images_only = String::new();
    SwiftHooks {
        images: true,
        appearance: true,
        ..SwiftHooks::default()
    }
    .emit(&mut images_only);
    assert!(images_only.contains(
        "@MainActor @inline(__always) func notifyScrollRebalanceImages(_ view: SessionView) { view.scheduleImagePriorityRebalance() }"
    ));
}

#[test]
fn content_owner_links_follow_keyboard_policy_and_local_reads() {
    let routed = contract::compile(
        r#"
routes nav
  home "/"
component App
  action goBack
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="goBack" interactive-widget="resizes-visual"
      text "Title"
"#,
    )
    .unwrap();
    let policy = super::owner_policy(&routed);
    assert!(policy.routed && policy.enabled && policy.keep_height);
    let label = contract::compile(
        r#"
component App
  view
    text "var(--exact-safe-area-inset-top)"
"#,
    )
    .unwrap();
    assert!(!super::owner_policy(&label).enabled);
    assert!(!super::owner_policy(&label).inset_padding);
    for (attribute, enabled, keeps) in [
        ("", false, false),
        (
            "padding-bottom=\"max(12px, var(--exact-keyboard-inset-bottom, 0px))\"",
            true,
            false,
        ),
        (
            "padding-top=\"var(--exact-safe-area-corners-inset-top, 0px)\"",
            true,
            false,
        ),
        (
            "padding-left=\"max(16px, var(--exact-layout-margins-inset-left))\"",
            true,
            false,
        ),
        ("interactive-widget=\"resizes-content\"", true, false),
        ("interactive-widget=\"resizes-visual\"", true, true),
        ("interactive-widget=\"overlays-content\"", true, true),
        (
            "padding-top=\"var(--exact-safe-area-inset-top)\"",
            true,
            false,
        ),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    main {attribute}\n      text \"Test\"\n"
        ))
        .unwrap();
        let mut out = String::new();
        SwiftHooks {
            owner: super::owner_policy(&plan),
            viewport: true,
            window_host: true,
            scroll: true,
            ..Default::default()
        }
        .emit(&mut out);
        assert_eq!(
            out.contains("func usesOwnerRegions("),
            attribute.contains("corners-") || attribute.contains("layout-margins-"),
            "{attribute}"
        );
        assert_eq!(
            out.contains("exact_session_scroll_clearance"),
            attribute.contains("var("),
            "{attribute}"
        );
        assert!(!out.contains("refreshUnpublishedPadding"), "{attribute}");
        assert_eq!(out.contains("scheduleOwnerReport"), enabled, "{attribute}");
        assert_eq!(
            out.contains("view.applyReportedInsets(within: owner)"),
            enabled,
            "{attribute}"
        );
        assert_eq!(
            out.contains("exact_session_scroll_terms"),
            enabled,
            "{attribute}"
        );
        assert_eq!(out.contains("keepsViewportHeight"), keeps, "{attribute}");
    }
}

#[test]
fn window_padding_refreshes_for_viewport_samples_without_a_controller_report() {
    let source = include_str!("../../tests/navigation/window_padding.contract");
    // Naming the route's scroll adds local side insets beside the window padding.
    let named = super::owner_policy(&contract::compile(source).unwrap());
    assert!(named.enabled && named.inset_padding && !named.dynamic_inset_padding);
    let unnamed = source.replace(r#" navigationScroll="places""#, "");
    let policy = super::owner_policy(&contract::compile(&unnamed).unwrap());
    assert!(policy.inset_padding && !policy.enabled && !policy.dynamic_inset_padding);
    for (scroll, viewport) in [(true, true), (false, true), (true, false)] {
        let mut out = String::new();
        SwiftHooks {
            owner: policy,
            viewport,
            scroll,
            ..Default::default()
        }
        .emit(&mut out);
        assert_eq!(out.contains("func refreshScrollTerms("), scroll && viewport);
        assert!(!out.contains("refreshUnpublishedPadding"));
        assert!(!out.contains("exact_session_scroll_terms"));
        assert!(!out.contains("scheduleOwnerReport"));
    }
}

#[test]
fn only_dynamic_padding_selects_clearance_without_a_new_scene() {
    for (attribute, selected) in [
        (
            r#"padding-top=(paid ? "env(safe-area-inset-top)" : "50px")"#,
            true,
        ),
        (
            r#"padding-bottom=(paid ? "max(40px, var(--exact-keyboard-inset-bottom, 0px))" : "40px")"#,
            true,
        ),
        (
            r#"padding-right=(paid ? "max(10px, var(--exact-safe-area-inset-right, 0px))" : "10px")"#,
            true,
        ),
        (r#"padding-top="env(safe-area-inset-top)""#, false),
        (
            r#"padding-left=(paid ? "16px" : "17px") padding-top="env(safe-area-inset-top)""#,
            false,
        ),
        (
            r#"margin-left=(paid ? "env(safe-area-inset-left)" : "1px")"#,
            false,
        ),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  state paid = false\n  action toggle\n    paid = !paid\n  view\n    scroll height=120 {attribute}\n      button press=toggle\n        text \"Test\"\n"
        )).unwrap();
        let mut out = String::new();
        SwiftHooks {
            owner: super::owner_policy(&plan),
            viewport: true,
            scroll: true,
            ..Default::default()
        }
        .emit(&mut out);
        assert_eq!(
            out.contains("refreshUnpublishedPadding"),
            selected,
            "{attribute}"
        );
    }
}

#[test]
fn keyboard_host_hooks_are_absent_by_default_and_emitted_only_by_use() {
    let mut plain = String::new();
    SwiftHooks::default().emit(&mut plain);
    assert!(
        !plain.contains("KeyboardHost"),
        "P9: default Links.swift must not mention KeyboardHost"
    );
    assert!(!plain.contains("func prepareKeyboardHost("));
    assert!(!plain.contains("func recordKeyboardLayout("));
    assert!(!plain.contains("func observedKeyboardOverlap("));

    for hooks in [
        SwiftHooks {
            field: true,
            ..SwiftHooks::default()
        },
        SwiftHooks {
            fold_env: true,
            ..SwiftHooks::default()
        },
        SwiftHooks {
            native_views: true,
            ..SwiftHooks::default()
        },
    ] {
        let mut wired = String::new();
        hooks.emit(&mut wired);
        assert!(wired.contains("func prepareKeyboardHost(_ screen: ScreenController)"));
        assert!(wired.contains(
            "func recordKeyboardLayout(_ screen: ScreenController, _ base: CGRect, _ minY: CGFloat?)"
        ));
        assert!(wired.contains("func observedKeyboardOverlap(_ host: UIView) -> CGRect?"));
    }
}

#[test]
fn image_load_hooks_ignore_iframes_and_unbound_images() {
    // An iframe load handler must not pull in image callbacks.
    let plain_image = contract::compile(
        "component App\n  view\n    column\n      image \"symbol:star\" aria-label=\"Star\"\n",
    )
    .unwrap();
    assert!(!crate::build::plan_uses_image_load(&plain_image));

    let iframe_load = contract::compile(
        "component App\n  state ok = false\n  action loaded\n    ok = true\n  view\n    column\n      iframe src=\"/deck\" load=loaded\n      image \"symbol:star\" aria-label=\"Star\"\n",
    )
    .unwrap();
    assert!(!crate::build::plan_uses_image_load(&iframe_load));

    for app in ["hello", "caltrain"] {
        let plan = contract::compile_path(&crate::root().join(format!("apps/{app}/app.contract")))
            .unwrap();
        assert!(
            !crate::build::plan_uses_image_load(&plan),
            "P9: apps/{app} must not select ImageLoad.swift"
        );
    }

    let image_with_load = contract::compile(
        "component App\n  state shown = false\n  action onLoaded\n    shown = true\n  view\n    column\n      image \"symbol:star\" load=onLoaded aria-label=\"Star\"\n      text (shown ? \"loaded\" : \"pending\")\n",
    )
    .unwrap();
    assert!(crate::build::plan_uses_image_load(&image_with_load));

    let mut plain_links = String::new();
    SwiftHooks {
        images: true,
        ..SwiftHooks::default()
    }
    .emit(&mut plain_links);
    assert!(!plain_links.contains("ImageLoadHost"));
    assert!(!plain_links.contains("notifyImageLoadedHook"));
    assert!(!plain_links.contains("syncImageLoadSourceHook"));
    assert!(!plain_links.contains("resetImageLoadHook"));
    assert!(!plain_links.contains("resumeImageLoadHost"));
    assert!(!plain_links.contains("closeImageLoadHost"));

    let mut wired_links = String::new();
    SwiftHooks {
        images: true,
        image_events: crate::build::images::ImageEvents::select(&image_with_load, true, false),
        ..SwiftHooks::default()
    }
    .emit(&mut wired_links);
    assert!(wired_links.contains("func syncImageLoadSourceHook("));
    assert!(wired_links.contains("func notifyImageLoadedHook("));
    assert!(wired_links.contains("func resetImageLoadHook("));
    assert!(wired_links.contains("func resumeImageLoadHost("));
    assert!(wired_links.contains("func closeImageLoadHost("));
    assert!(wired_links.contains("ImageLoadHost.notify("));
}

#[test]
fn fit_sheet_keeps_owner_and_refreshes_its_measurement_only_on_selected_routes() {
    let mut hooks = SwiftHooks {
        window_host: true,
        modal_sheets: true,
        route_detents: vec![(2, vec!["large".into()])],
        ..Default::default()
    };
    hooks.owner.enabled = true;
    let mut output = String::new();
    hooks.emit(&mut output);
    assert!(!output.contains("refreshFitDetents"));
    hooks
        .route_detents
        .push((3, vec!["fit-content".into(), "large".into()]));
    output.clear();
    hooks.emit(&mut output);
    assert!(output.contains("refreshFitDetents") && output.contains("invalidateDetents()"));
    assert!(output.contains("[3] as [UInt32]") && output.contains("Bool { route != 0 }"));
    assert!(!output.contains("paintFitSheet"));
    hooks.appearance = true;
    output.clear();
    hooks.emit(&mut output);
    assert!(output.contains("paintFitSheet") && output.contains("applyFitSheetGround"));
    assert!(output.contains("entry.presentation != ScenePresentation.fullscreen.rawValue"));
    hooks.route_detents.pop();
    output.clear();
    hooks.emit(&mut output);
    assert!(!output.contains("paintFitSheet"));
}

#[test]
fn images_select_native_extension_and_symbol_colors_independently() {
    for attr in [
        "",
        " decoding=\"sync\"",
        " -exact-symbol-rendering=\"multicolor\"",
        " -exact-safe-area-extend=\"top start end\"",
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    image \"symbol:star\"{attr}\n"
        ))
        .unwrap();
        let mut links = String::new();
        SwiftHooks {
            images: true,
            image_edges: crate::build::images::uses_edges(&plan),
            symbol_paint: crate::build::images::uses_symbol_paint(&plan),
            ..SwiftHooks::default()
        }
        .emit(&mut links);
        assert_eq!(
            links.contains("nativeSymbolInk"),
            attr.contains("symbol-rendering")
        );
        assert_eq!(
            links.contains("UIBackgroundExtensionView()"),
            attr.contains("extend")
        );
    }
}

#[test]
fn route_clearance_selects_keyboard_reports_even_without_an_explicit_widget() {
    let plan = contract::compile(
        r#"
routes nav
  home "/"
component App
  action goBack
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="goBack"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` -exact-safe-area-ignore="keyboard"
          text "Title"
"#,
    )
    .unwrap();
    let mut out = String::new();
    SwiftHooks {
        owner: super::owner_policy(&plan),
        viewport: true,
        window_host: true,
        ..Default::default()
    }
    .emit(&mut out);
    for hook in [
        "usesOwnerViewport",
        "usesOwnerKeyboard",
        "keepsViewportHeight",
        "refreshOwnerKeyboards",
    ] {
        assert!(out.contains(hook), "{hook}");
    }
}

#[test]
fn bar_faces_need_both_native_chrome_and_box_paint() {
    for (chrome, appearance, selected) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (true, true, true),
    ] {
        let mut hooks = SwiftHooks {
            appearance,
            ..Default::default()
        };
        let mut sources = vec![];
        hooks.select_chrome_badges(chrome, &mut sources);
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(
            sources.iter().any(|p| p.ends_with("ChromeBadge.swift")),
            selected
        );
        for name in ["func projectChromeBadge(", "func refreshChromeBadges("] {
            assert_eq!(out.contains(name), !selected);
        }
    }
}

#[test]
fn only_header_candidates_link_pinning() {
    for (style, selected) in [
        ("", false),
        (r#"position="relative" top=0"#, false),
        (r#"position="sticky" top=0"#, true),
        (r#"position=(pin ? "sticky" : "static") top=0"#, true),
    ] {
        let plan = contract::compile(&format!(
            r#"
component App:
  state pin = true
  view:
    list listStyle="inset-grouped":
      section:
        header {style}:
          text "Title"
        row:
          text "First"
"#
        ))
        .unwrap();
        let hooks = SwiftHooks {
            appearance: true,
            pinned_headers: crate::selection::pinned_headers(&plan),
            ..Default::default()
        };
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(
            out.contains("SceneScrollBase = SectionScroll"),
            selected,
            "{style}"
        );
        assert_eq!(
            out.contains("func applySectionHeaders"),
            !selected,
            "{style}"
        );
    }
}

#[test]
fn header_search_selects_the_uikit_editor_only_for_routed_search_fields() {
    let body = contract::compile(
        r#"
routes nav:
  home "/"
component App:
  view:
    main navigationBack="back":
      input type="search" aria-label="Filter"
"#,
    )
    .unwrap();
    assert!(!crate::selection::header_search(&body));
    assert!(!super::owner_policy(&body).owner_keyboard);
    for (routes, kind, selected) in [
        ("", "search", false),
        ("routes nav:\n  home \"/\"\n", "text", false),
        ("routes nav:\n  home \"/\"\n", "search", true),
    ] {
        let plan = contract::compile(&format!(
            "{routes}component App:\n  view:\n    main:\n      header:\n        input type=\"{kind}\" aria-label=\"Find\"\n"
        )).unwrap();
        let mut sources = vec![];
        let mut links = String::new();
        let mut hooks = SwiftHooks {
            field: true,
            window_host: true,
            ..Default::default()
        };
        hooks.select_header_search(crate::selection::header_search(&plan), &mut sources);
        hooks.emit(&mut links);
        assert_eq!(
            sources.iter().any(|p| p.ends_with("HeaderSearch.swift")),
            selected
        );
        assert_eq!(links.contains("func prepareHeaderSearch("), !selected);
        assert_eq!(
            sources.iter().any(|p| p.ends_with("SearchFont.swift")),
            selected
        );
        assert_eq!(links.contains("func preserveSearchFont("), !selected);
        let stack = contract::compile(&format!(
            "routes nav:\n  home \"/\"\ncomponent App:\n  view:\n    main navigationBack=\"back\":\n      header:\n        input type=\"{kind}\" aria-label=\"Find\"\n"
        )).unwrap();
        let policy = super::owner_policy(&stack);
        assert_eq!(
            policy.owner_keyboard && policy.keep_height,
            kind == "search"
        );
    }
}

#[test]
fn detail_search_links_the_result_controller_only_when_requested() {
    for (request, selected) in [("", false), ("searchResultsPlacement=\"detail\"", true)] {
        let plan = contract::compile(&format!(
            r#"
routes nav:
  home "/"
component App:
  view:
    main navigationBack="back":
      header:
        input type="search" aria-label="Find" aria-controls="matches" {request}
      column id="matches":
        text "Results"
"#
        ))
        .unwrap();
        let mut hooks = SwiftHooks {
            owner: super::owner_policy(&plan),
            field: true,
            window_host: true,
            ..Default::default()
        };
        let mut sources = Vec::new();
        hooks.select_header_search(crate::selection::header_search(&plan), &mut sources);
        let mut links = String::new();
        hooks.emit(&mut links);
        assert_eq!(
            sources.iter().any(|p| p.ends_with("SearchResults.swift")),
            selected
        );
        assert_eq!(links.contains("func resultParent("), !selected);
        assert!(links.contains("func usesOwnerKeyboard("));
    }
}

#[test]
fn inspector_adds_a_split_container_and_owner_sampling_only_when_requested() {
    for (attr, selected) in [("", false), ("navigationInspector=true", true)] {
        let source = format!(
            r#"
routes nav:
  home "/":
    detail "/detail"
    info "/info" detents="large"
component App:
  view:
    main navigationBack="back" navigationKey=`${{top(nav).id}}`:
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${{e.id}}` navigationSplit="split":
            text "Home"
        if e.name == "info":
          column navigationKey=`${{e.id}}` navigationPresentation="modal" {attr}:
            text "Info"
"#
        );
        let plan = contract::compile(&source).unwrap();
        assert_eq!(
            super::window_hooks::route_detent_specs(&plan),
            [(3, vec!["large".to_string()])]
        );
        assert_eq!(plan.route_inspectors.len(), usize::from(selected));
        if selected {
            assert_eq!(plan.route_inspectors[0].route.0, 2);
        }
        let invalid = source.replace(r#"detents="large""#, r#"detents="bogus""#);
        assert_eq!(contract::compile(&invalid).unwrap_err().id, "route-detents");
        let implicit = source.replace(r#" detents="large""#, "");
        let default_plan = contract::compile(&implicit).unwrap();
        assert!(super::window_hooks::route_detent_specs(&default_plan).is_empty());
        let mut hooks = SwiftHooks {
            owner: super::owner_policy(&plan),
            window_host: true,
            ..Default::default()
        };
        let mut sources = Vec::new();
        hooks.select_header_search(false, &mut sources);
        assert_eq!(
            sources.iter().any(|p| p.ends_with("Inspector.swift")),
            selected
        );
        assert_eq!(hooks.owner.enabled && hooks.owner.owner_keyboard, selected);
        for (chrome, appearance) in [(true, true), (true, false), (false, true)] {
            let mut sources = Vec::new();
            hooks.appearance = appearance;
            hooks.select_chrome_badges(chrome, &mut sources);
            assert_eq!(
                sources.iter().any(|p| p.ends_with("InspectorPaint.swift")),
                selected && chrome && appearance
            );
        }
    }
}

#[test]
fn scroll_indicator_settings_select_the_native_writer() {
    for attr in [
        "",
        r#" scrollbar-width="none""#,
        r#" scrollbar-width="thin""#,
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    scroll height=140{attr}\n      text \"Title\"\n"
        ))
        .unwrap();
        assert!(crate::selection::style_refusals(&plan).is_empty());
        let mut out = String::new();
        SwiftHooks {
            scroll: true,
            owner: super::owner_policy(&plan),
            ..Default::default()
        }
        .emit(&mut out);
        assert_eq!(
            out.contains("scroll.showsVerticalScrollIndicator"),
            !attr.is_empty()
        );
    }
}

#[test]
fn plain_scroll_selects_reports_only_with_a_listener() {
    for attr in ["", " scroll=moved", " scrollend=settled"] {
        let plan = contract::compile(&format!(
            r#"component App
  state seen = 0
  action moved(x: number, y: number)
    seen = y
  action settled
    seen = 0
  view
    scroll height=100{attr}
      text "Body"
"#
        ))
        .unwrap();
        assert_eq!(crate::selection::reports(&plan), !attr.is_empty(), "{attr}");
        let mut out = String::new();
        SwiftHooks {
            row_recycle: crate::selection::reports(&plan),
            owner: super::owner_policy(&plan),
            ..Default::default()
        }
        .emit(&mut out);
        assert_eq!(
            out.contains("typealias PlatformScroll = CompletionScroll"),
            attr.contains("scrollend")
        );
    }
}

#[test]
fn draggable_link_is_opt_in() {
    for (attr, expected) in [
        ("", false),
        (
            r#"draggable=true dataTransfer=DataTransfer(text="Lake")"#,
            true,
        ),
        (
            r#"draggable=true dataTransfer=DataTransfer(files=["assets/z.jpg"], names=["Peak"])"#,
            true,
        ),
        (
            r#"draggable=true dataTransfer=DataTransfer(text="Peak", html=`<p>Peak</p><img src="assets/z.jpg">`, pictures=["assets/z.jpg"])"#,
            true,
        ),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  view:\n    link href=\"/items\" {attr}:\n      text \"Items\"\n"
        ))
        .unwrap();
        let hooks = SwiftHooks {
            hrefs: crate::selection::hrefs(&plan),
            drag_links: crate::selection::drag_links(&plan),
            ..Default::default()
        };
        let mut links = String::new();
        hooks.emit(&mut links);
        assert_eq!(links.contains("UIDragInteractionDelegate"), expected);
        assert_eq!(
            crate::selection::drag_assets(&plan),
            attr.contains("assets/")
        );
        assert!(!links.contains("UIDropInteractionDelegate"));
    }
}

#[test]
fn local_drop_requires_a_destination_and_a_source() {
    let source = include_str!("../../tests/gestures/spring-links/app.contract");
    let plan = contract::compile(source).unwrap();
    let hooks = SwiftHooks {
        hrefs: crate::selection::hrefs(&plan),
        drag_links: crate::selection::drag_links(&plan),
        local_drops: crate::selection::local_drops(&plan),
        appearance: true,
        ..Default::default()
    };
    let mut links = String::new();
    hooks.emit(&mut links);
    assert!(links.contains("UIDropInteractionDelegate"));
    assert!(links.contains("func localDropHit("));
    let without_offer = contract::compile(
        r#"component App:
  state count = 0
  action add(e: DragEvent):
    count = count + 1
  view:
    view dropAccept="x-exact/landmark" drop=add:
      link href="/detail":
        text `Count ${count}`
"#,
    )
    .unwrap();
    assert!(!crate::selection::local_drops(&without_offer));
    for (extra, expected) in [
        ("", false),
        (r#", type="x-exact/landmark", data="42""#, true),
    ] {
        let observer = contract::compile(&format!(
            r#"component App:
  state count = 0
  action observe(e: DragEvent):
    count = count + 1
  view:
    view dragover=observe:
      link href="/detail" draggable=true dataTransfer=DataTransfer(text="Lake"{extra}):
        text "Lift"
"#
        ))
        .unwrap();
        assert_eq!(crate::selection::local_drops(&observer), expected);
    }
}

#[test]
fn spring_link_behavior_is_opt_in() {
    for (attr, expected) in [("", false), ("springload=true", true)] {
        let plan = contract::compile(&format!(
            "component App:\n  view:\n    link href=\"/items\" {attr}:\n      text \"Items\"\n"
        ))
        .unwrap();
        let hooks = SwiftHooks {
            hrefs: crate::selection::hrefs(&plan),
            spring_links: crate::selection::spring_links(&plan),
            ..Default::default()
        };
        let mut links = String::new();
        hooks.emit(&mut links);
        assert_eq!(
            links.contains("UISpringLoadedInteractionBehavior"),
            expected
        );
    }
}

#[test]
fn reorder_reads_applied_credit_only_with_scroll_padding() {
    let src = r#"component App
  state padded = true
  state cards = ["a", "b"]
  view
    main viewport-fit="cover"
      box height="env(safe-area-inset-top)"
      list id="cards" virtualized=true estimated-item-height=40 height=200 padding-top="env(safe-area-inset-top)"
        for card in cards key=card
          column height=40
            box reorderFor="cards" width=24 height=24
            text card
"#;
    let fixed = src.replace(
        r#"padding-top="env(safe-area-inset-top)""#,
        r#"padding-top="64px""#,
    );
    let dynamic = src.replace(
        r#"padding-top="env(safe-area-inset-top)""#,
        r#"padding-top=(padded ? "env(safe-area-inset-top)" : "64px")"#,
    );
    for (gestures, scroll, viewport, padding, handle, fixture) in [
        (true, true, true, true, true, src),
        (true, true, true, true, false, src),
        (false, true, true, true, false, src),
        (true, false, true, true, true, src),
        (true, true, false, true, true, src),
        (true, true, true, false, true, fixed.as_str()),
        (true, true, true, true, true, dynamic.as_str()),
    ] {
        let mut source = fixture.to_owned();
        if !handle {
            source = source.replace(r#"reorderFor="cards""#, "");
        }
        let plan = contract::compile(&source).unwrap();
        for snap in [false, true] {
            let mut out = String::new();
            SwiftHooks {
                owner: super::owner_policy(&plan),
                gestures,
                snap,
                scroll,
                viewport,
                ..Default::default()
            }
            .emit(&mut out);
            let active = scroll && viewport && padding && (snap || (gestures && handle));
            assert_eq!(out.contains("struct SnapAreas {"), snap);
            assert_eq!(out.contains("func reorderCredit("), gestures || snap);
            assert_eq!(out.contains("scrollInsets.applied["), active);
            assert_eq!(out.contains("let edges: UIEdgeInsets"), active);
            assert_eq!(out.contains("struct ReorderClearance:"), scroll && viewport);
        }
    }
}

#[path = "pan_tests.rs"]
mod pan;

#[test]
fn container_automation_hooks_prune_all_uiview_containers_and_support_scroll_only_seed() {
    let mut plain = String::new();
    SwiftHooks::default().emit(&mut plain);
    assert!(!plain.contains("containerAutomationList"));
    assert!(!plain.contains("viewlessAutomationList"));
    assert!(!plain.contains("rootAutomationList"));
    assert!(!plain.contains("automationList"));

    let mut prod = String::new();
    SwiftHooks {
        test_identifiers: true,
        scene_content: true,
        scroll: true,
        ..Default::default()
    }
    .emit(&mut prod);
    assert!(prod.contains("extension UIView {\n  func rootAutomationList("));
    assert!(prod.contains(
        "@MainActor\n@inline(__always)\nfunc containerAutomationList(_ view: UIView, _ elements: [Any]) -> [Any]"
    ));
    assert!(prod.contains("func viewlessAutomationList("));
    assert!(prod.contains("view is SceneContent"));
    assert!(
        !prod.contains("func automationList("),
        "production builds must not emit unused AutomationScroll.swift"
    );

    let mut seed_scroll = String::new();
    SwiftHooks {
        test_identifiers: true,
        scene_content: true,
        scroll: true,
        scroll_only_automation_seed: true,
        ..Default::default()
    }
    .emit(&mut seed_scroll);
    assert!(seed_scroll.contains("extension UIView {\n  func rootAutomationList("));
    assert!(seed_scroll.contains("view is SceneContent"));
    assert!(seed_scroll.contains(
        "@available(iOS 17.0, *) @MainActor @inline(__always) func containerAutomationList(_ view: UIView, _ elements: [Any]) -> [Any] { isSceneContentPublisher(view) ? view.automationList(elements) : elements }"
    ));
    assert!(!seed_scroll.contains("viewlessAutomationList"));
    assert!(seed_scroll.contains("func automationList(_ elements: [Any]) -> [Any] {\n"));

    let mut seed_no_scroll = String::new();
    SwiftHooks {
        test_identifiers: true,
        scroll: false,
        scroll_only_automation_seed: true,
        ..Default::default()
    }
    .emit(&mut seed_no_scroll);
    assert!(
        seed_no_scroll.contains("func isSceneContentPublisher(_ view: UIView) -> Bool { false }")
    );
    assert!(seed_no_scroll.contains(
        "@available(iOS 17.0, *) @MainActor @inline(__always) func containerAutomationList(_ view: UIView, _ elements: [Any]) -> [Any] { isSceneContentPublisher(view) ? view.automationList(elements) : elements }"
    ));
    assert!(!seed_no_scroll.contains("viewlessAutomationList"));
    assert!(seed_no_scroll.contains(
        "@inline(__always) func automationList(_ elements: [Any]) -> [Any] { elements }"
    ));
}

#[path = "scroll_hooks_tests.rs"]
mod scroll;

#[test]
fn motion_hooks_are_emitted_only_when_selected() {
    let mut plain = String::new();
    SwiftHooks::default().emit(&mut plain);
    assert!(!plain.contains("syncMotionApplyHook"));
    assert!(!plain.contains("restoreExitOrderHook"));
    assert!(!plain.contains("MotionHost"));
    assert!(!plain.contains("CATransform3DIsIdentity"));

    let mut wired = String::new();
    SwiftHooks {
        motion: true,
        ..SwiftHooks::default()
    }
    .emit(&mut wired);
    assert!(wired.contains("func syncMotionApplyHook("));
    assert!(wired.contains("func restoreExitOrderHook("));
    assert!(wired.contains("func reapplyMotionTransformsHook("));
    assert!(wired.contains("func prepareExitMotionHook("));
    assert!(wired.contains("func retireMotionHook("));
    assert!(wired.contains("func resetRecycledMotion("));
    assert!(wired.contains("func resetPooledLayerMotion("));
    assert!(wired.contains("func refreshMotionAppearanceHook("));
    assert!(wired.contains("func closeMotionHost("));
    assert!(wired.contains("CATransform3DIsIdentity(v.layer.transform)"));
}

#[test]
fn the_launch_hooks_open_a_session_only_through_the_part_the_reference_app_omits() {
    let hooks = super::launch_hooks(false, false, false, false, false);
    assert!(hooks.contains("exact_session_open(session"));
    let reference = hooks.replace(super::OPEN_APP_SESSION, "");
    assert!(reference.contains("func prepareAppTransport"));
    assert!(!reference.contains("exact_session_"), "{reference}");
}

#[test]
fn viewport_scroll_keeps_the_selected_gesture_base() {
    for (scroll, viewport, touch) in [
        (false, true, false),
        (true, false, true),
        (true, true, true),
        (true, true, false),
    ] {
        let mut links = String::new();
        SwiftHooks {
            scroll,
            viewport,
            scroll_touch: touch,
            ..Default::default()
        }
        .emit(&mut links);
        let base = if touch {
            "SceneTapScroll"
        } else {
            "UIScrollView"
        };
        let active = scroll && viewport;
        assert_eq!(links.contains("typealias ViewportScrollBase"), active);
        if active {
            assert!(links.contains(&format!("typealias ViewportScrollBase = {base}")));
        }
        let expected = if active { "ViewportScroll" } else { base };
        assert!(links.contains(&format!("typealias PlatformScroll = {expected}")));
    }
}
