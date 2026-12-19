use super::owner_policy;
use crate::selection;

#[test]
fn viewport_edges_use_the_plain_inset_report_on_both_apple_hosts() {
    let compile = |field: &str| {
        let source = r#"
type V = { FIELD: number }
component App:
  resource v = exactViewport() as shape V
  view:
    text v.FIELD.toString()
"#
        .replace("FIELD", field);
        contract::compile(&source).unwrap()
    };
    for edge in [
        "safeAreaTop",
        "safeAreaRight",
        "safeAreaBottom",
        "safeAreaLeft",
    ] {
        let plan = compile(edge);
        assert!(selection::appkit_viewport(&plan), "{edge}");
        assert!(selection::viewport(&plan), "{edge}");
        assert!(!owner_policy(&plan).enabled);
        assert!(!selection::fold_env(&plan));
    }
    let width = compile("width");
    assert!(!selection::viewport(&width));
    assert!(!selection::appkit_viewport(&width));
    assert!(selection::fold_env(&compile("keyboardHeight")));
}

#[test]
fn geometry_resource_selects_controller_and_document_observations() {
    for (field, needs_insets) in [("observations: Observed?", true), ("frame: Rect?", false)] {
        let source = r#"
type Rect = { height: number }
type Insets = { top: number }
type Observed = { safeArea: Insets? }
type Box = { available: bool, FIELD }
component App
  resource box = exactGeometry("card") as shape Box
  view
    column id="card"
      text `${box.available}`
"#
        .replace("FIELD", field);
        let plan = contract::compile(&source).unwrap();
        assert_eq!(selection::viewport(&plan), needs_insets);
        assert_eq!(selection::appkit_viewport(&plan), needs_insets);
        assert_eq!(owner_policy(&plan).enabled, needs_insets);
        assert!(!owner_policy(&plan).inset_padding);
        assert!(!owner_policy(&plan).regions);
        let margins = contract::compile(&source.replace("safeArea:", "layoutMargins:")).unwrap();
        assert_eq!(owner_policy(&margins).regions, needs_insets);
    }
}

#[test]
fn geometry_resource_selects_native_chain_only_for_an_explicit_reader() {
    let plan = contract::compile(
        r#"
type Chain = { available: bool }
component Child
  resource chain = exactNativeChain("target") as shape Chain
  view
    text `${chain.available}` id="target"
component App
  view
    Child()
"#,
    )
    .unwrap();
    assert!(owner_policy(&plan).chain);
    assert!(owner_policy(&plan).enabled);
    assert!(!owner_policy(&plan).regions);
    assert_eq!(selection::appkit_window_insets(&plan), (true, true));
    let plain = contract::compile("component App\n  view\n    text \"Plain\"\n").unwrap();
    assert!(!owner_policy(&plain).chain);
    assert_eq!(selection::appkit_window_insets(&plain), (false, false));
}

#[test]
fn geometry_resource_selects_only_the_requested_owner_measurements() {
    for (field, keyboard) in [
        ("keyboard: Keys?", true),
        ("keyboard: Guide?", true),
        ("keyboard: Near?", true),
        ("keyboard: Away?", true),
        ("keyboard: Occupancy?", true),
        ("observations: Observed?", true),
        ("observations: Floating?", true),
        ("observations: Minimum?", false),
    ] {
        let source = r#"
type Keys = { docked: bool? }
type Guide = { guide: Rect? }
type Near = { near: Flags? }
type Away = { away: Flags? }
type Flags = { bottom: bool }
type Occupancy = { occupancy: Rect? }
type Rect = { x: number }
type Insets = { bottom: number }
type Observed = { keyboard: Insets? }
type Floating = { keyboardUndocked: Insets? }
type Minimum = { systemMinimumLayoutMargins: Insets? }
type Box = { available: bool, FIELD }
component App
  resource box = exactGeometry("probe") as shape Box
  view
    main
      text `${box.available}` id="probe"
"#
        .replace("FIELD", field);
        let plan = contract::compile(&source).unwrap();
        let policy = owner_policy(&plan);
        assert!(policy.enabled, "{field}");
        assert_eq!(policy.owner_keyboard, keyboard, "{field}");
        let tracking = matches!(field, "keyboard: Near?" | "keyboard: Away?");
        let followed = tracking
            || matches!(
                field,
                "observations: Floating?" | "keyboard: Guide?" | "keyboard: Keys?"
            );
        assert_eq!(policy.samples_bands(), followed, "{field}");
        let mut out = String::new();
        crate::build::swift_hooks::SwiftHooks {
            owner: policy,
            viewport: true,
            ..Default::default()
        }
        .emit(&mut out);
        assert_eq!(out.contains("KeyboardHost.keyboardGuide(in:"), followed);
        assert_eq!(out.contains("activeWhenNearEdge:"), tracking, "{field}");
        assert_eq!(out.contains("activeWhenAwayFrom:"), tracking, "{field}");
        assert!(!policy.regions && !policy.chain && !policy.inset_padding);
    }
}

#[test]
fn geometry_resource_selects_scroll_sampling_only_for_adjustment_readers() {
    for (field, selected) in [("scroll: ScrollFact?", true), ("available: bool", false)] {
        let plan = contract::compile(
            &r#"
type Insets = { top: number }
type ScrollFact = { adjustedContentInset: Insets }
type Box = { FIELD }
component App
  resource box = exactGeometry("port") as shape Box
  view
    scroll id="port" height=120
      text "Item"
"#
            .replace("FIELD", field),
        )
        .unwrap();
        let owner = owner_policy(&plan);
        assert_eq!(owner.scroll_geometry, selected);
        assert!(!owner.enabled);
        let hooks = crate::build::swift_hooks::SwiftHooks {
            owner,
            scroll: true,
            viewport: true,
            ..Default::default()
        };
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(out.contains("class GeometryScroll:"), selected);
        assert_eq!(
            out.contains("exact_session_update_scroll_geometry("),
            selected
        );
        assert_eq!(
            out.contains("ReportingScrollBase = GeometryScroll"),
            selected
        );
    }
}

#[test]
fn development_scroll_policy_requires_the_viewport_writer() {
    for (scroll, viewport) in [(false, false), (true, false), (false, true), (true, true)] {
        for native_hints in [false, true] {
            let hooks = crate::build::swift_hooks::SwiftHooks {
                development: true,
                native_hints,
                scroll,
                viewport,
                ..Default::default()
            };
            let mut out = String::new();
            hooks.emit(&mut out);
            for reader in [
                "func scrollPolicyHook(",
                "ViewportScrollInsets.Policy",
                "func appliedScrollMarginWidth(",
            ] {
                assert_eq!(
                    out.contains(reader),
                    scroll && viewport,
                    "{reader} with scroll={scroll}, viewport={viewport}, native_hints={native_hints}"
                );
            }
        }
    }
}

#[test]
fn authored_scroll_policy_selects_the_existing_viewport_writer() {
    for (declaration, selected) in [
        ("", false),
        (r#"-exact-scroll-inset-adjustment="scrollable-axes""#, true),
        (r#"-exact-scroll-content-inset="12px 0""#, true),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    scroll height=120 {declaration}\n      text \"Body\"\n"
        ))
        .unwrap();
        let owner = owner_policy(&plan);
        assert_eq!(owner.scroll_policy, selected);
        assert_eq!(owner.enabled, selected);
        let hooks = crate::build::swift_hooks::SwiftHooks {
            owner,
            scroll: true,
            viewport: true,
            ..Default::default()
        };
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(out.contains("ExactSceneScrollPolicy"), selected);
        assert_eq!(
            out.contains("func appliedScrollMarginWidth("),
            declaration.starts_with("-exact-scroll-content-inset=")
        );
        assert_eq!(out.contains("exact_session_scroll_terms("), selected);
        assert!(!out.contains("class GeometryScroll:"));
    }
}

#[test]
fn chrome_read_selects_only_requested_controller_measurements() {
    for (field, edge, sidebar) in [
        ("verticalBarEdge: string?", true, false),
        ("sidebarAvailable: bool?", false, true),
        (
            "verticalBarEdge: string?, sidebarAvailable: bool?",
            true,
            true,
        ),
        ("overscan: string?", false, false),
    ] {
        let plan = contract::compile(
            &r#"
type Chrome = { FIELD }
type Box = { available: bool, chrome: Chrome? }
component App
  resource box = exactGeometry("probe") as shape Box
  view
    text `${box.available}` id="probe"
"#
            .replace("FIELD", field),
        )
        .unwrap();
        let policy = owner_policy(&plan);
        assert_eq!(policy.enabled, edge || sidebar, "{field}");
        assert_eq!(policy.vertical_bar, edge);
        assert_eq!(policy.sidebar, sidebar);
        assert!(!policy.bar_width);
        assert!(!policy.chain);
        assert!(!policy.owner_keyboard && !policy.regions && !policy.inset_padding);
        assert!(!selection::native_chain(&plan));
        assert_eq!(selection::appkit_window_insets(&plan), (false, false));
    }
}

#[test]
fn view_observations_select_only_requested_native_measurements() {
    for (field, selected) in [
        ("safeArea", false),
        ("systemMinimumLayoutMargins", false),
        ("layoutMargins", true),
        ("layoutMarginsCorners", true),
        ("readableContent", true),
        ("readableContentCorners", true),
        ("readableContentGuide", true),
    ] {
        let plan = contract::compile(
            &r#"
type Insets = { left: number }
type Facts = { FIELD: Insets? }
type Box = { observations: Facts? }
component App
  resource box = exactGeometry("card") as shape Box
  view
    column id="card"
      text "Contents"
"#
            .replace("FIELD", field),
        )
        .unwrap();
        let hooks = crate::build::swift_hooks::SwiftHooks {
            owner: owner_policy(&plan),
            viewport: true,
            ..Default::default()
        };
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(
            out.contains("exact_session_update_view_geometry("),
            selected,
            "{field}"
        );
        assert!(!out.contains("class GeometryScroll:"));
    }
}

#[test]
fn authored_view_margins_select_the_writer_only_on_demand() {
    for (decl, enabled) in [
        ("", false),
        ("padding=8", false),
        (r#"-exact-layout-margins="2px 5 0 9.25""#, true),
        (r#"-exact-directional-layout-margins="0 30 0 5""#, true),
        (r#"-exact-preserves-superview-layout-margins="true""#, true),
        (
            r#"-exact-insets-layout-margins-from-safe-area="false""#,
            true,
        ),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    column {decl}\n      text \"Body\"\n"
        ))
        .unwrap();
        let hooks = crate::build::swift_hooks::SwiftHooks {
            owner: owner_policy(&plan),
            ..Default::default()
        };
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(out.contains("ExactSceneViewMargins"), enabled);
        assert!(!out.contains("exact_session_update_view_geometry("));
    }
    for decl in [
        r#"-exact-layout-margins="nan""#,
        r#"-exact-layout-margins="0 1 2 3 4""#,
        r#"-exact-directional-layout-margins="8%""#,
        r#"-exact-directional-layout-margins="8" -exact-layout-margins="9""#,
        r#"-exact-preserves-superview-layout-margins="auto""#,
        r#"-exact-insets-layout-margins-from-safe-area="1""#,
    ] {
        assert!(
            contract::compile(&format!("component App\n  view\n    column {decl}\n")).is_err(),
            "{decl}"
        );
    }
}

#[test]
fn view_region_styles_request_measurements_without_geometry_resources() {
    for (value, enabled) in [
        ("var(--exact-layout-margins-inset-left, 4px)", true),
        ("var(--exact-layout-margins-corners-inset-left, 4px)", true),
        (
            "max(10px, var(--exact-readable-content-inset-left, 1px))",
            true,
        ),
        (
            "var(--exact-readable-content-corners-inset-left, 1px)",
            true,
        ),
        ("env(-exact-layout-margins-inset-left)", false),
        ("var(--exact-safe-area-corners-inset-left, 1px)", false),
        ("8px", false),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    column padding-left=\"{value}\"\n      text \"Body\"\n"
        ))
        .unwrap();
        let hooks = crate::build::swift_hooks::SwiftHooks {
            owner: owner_policy(&plan),
            ..Default::default()
        };
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(
            out.contains("exact_session_next_view_geometry("),
            enabled,
            "{value}"
        );
        if enabled {
            assert!(selection::appearance(&plan));
        }
        assert!(!out.contains("ExactSceneViewMargins"));
    }
}

#[test]
fn controller_minimum_selects_only_the_controller_writer() {
    for (input, enabled) in [
        ("", false),
        (r#"-exact-layout-margins="2""#, false),
        (
            r#"-exact-respects-system-minimum-layout-margins="false""#,
            true,
        ),
        (
            r#"-exact-respects-system-minimum-layout-margins="true""#,
            true,
        ),
        (
            r#"-exact-respects-system-minimum-layout-margins="unset""#,
            true,
        ),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    column {input}\n      text \"Body\"\n"
        ))
        .unwrap();
        let hooks = crate::build::swift_hooks::SwiftHooks {
            window_host: true,
            owner: owner_policy(&plan),
            ..Default::default()
        };
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(
            out.contains("viewRespectsSystemMinimumLayoutMargins"),
            enabled,
            "{input}"
        );
        if enabled {
            assert!(!out.contains("ExactSceneViewMargins"));
            assert!(!out.contains("exact_session_update_view_geometry("));
        }
    }
    assert!(contract::compile("component App\n  view\n    column -exact-respects-system-minimum-layout-margins=\"auto\"\n").is_err());
}

#[test]
fn a_development_build_links_the_margin_writers_only_with_the_native_scene_tables() {
    let plan =
        contract::compile("component App\n  view\n    column\n      text \"Body\"\n").unwrap();
    for native_hints in [false, true] {
        let hooks = crate::build::swift_hooks::SwiftHooks {
            window_host: true,
            development: true,
            native_hints,
            owner: owner_policy(&plan),
            ..Default::default()
        };
        let mut out = String::new();
        hooks.emit(&mut out);
        for row in ["ExactSceneViewMargins", "ExactSceneControllerMargins"] {
            let (header, _) =
                crate::build::scene_headers(false, false, native_hints, false, false, false);
            assert_eq!(header.contains(row), native_hints, "{row} in Scene.h");
            assert_eq!(out.contains(row), native_hints, "{row} in Links.swift");
        }
    }
}

#[test]
fn mounted_owner_refresh_includes_each_native_pane() {
    let plan = contract::compile(include_str!(
        "../../tests/navigation/arranged_keyboard.contract"
    ))
    .unwrap();
    let owner = owner_policy(&plan);
    assert!(owner.arrangement && owner.owner_keyboard);
    for scroll in [false, true] {
        let mut out = String::new();
        crate::build::swift_hooks::SwiftHooks {
            owner,
            scroll,
            viewport: true,
            window_host: true,
            ..Default::default()
        }
        .emit(&mut out);
        let body = |name: &str| out.split_once(name).unwrap().1.split_once("\n}").unwrap().0;
        let keyboard = body("func refreshOwnerKeyboards(");
        assert!(keyboard.contains("refreshMountedOwners(view)"));
        let refresh = body("func refreshMountedOwners(");
        assert!(refresh.contains("reportSearchOwners(view)"));
        assert_eq!(refresh.contains("Arrangements.installed(view)"), scroll);
        assert_eq!(
            refresh.contains("for pane in state.roots.values { pane.report() }"),
            scroll
        );
    }
}

#[test]
fn inline_editor_uses_only_selected_scroll_credit() {
    for attr in [
        "",
        r#" padding-top="env(safe-area-inset-top)""#,
        r#" -exact-scroll-content-inset="0 0 -12px""#,
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    scroll height=140{attr}\n      input aria-label=\"Notes\"\n"
        ))
        .unwrap();
        for field in [false, true] {
            let mut out = String::new();
            crate::build::swift_hooks::SwiftHooks {
                owner: owner_policy(&plan),
                field,
                scroll: true,
                viewport: true,
                ..Default::default()
            }
            .emit(&mut out);
            assert_eq!(out.contains("func reorderCredit("), field);
            assert_eq!(out.contains("?.reorder.edges"), field && !attr.is_empty());
        }
    }
}

#[test]
fn bar_width_selects_only_the_allocation_and_edge_changes() {
    let plan = contract::compile(
        r#"
type Insets = { left: number, right: number }
type Observed = { bar: Insets? }
type Box = { available: bool, observations: Observed? }
component App
  resource box = exactGeometry("probe") as shape Box
  view
    text `${box.available}` id="probe"
"#,
    )
    .unwrap();
    let policy = owner_policy(&plan);
    assert!(policy.enabled && policy.bar_width && policy.samples_bands());
    assert!(!policy.chain && !policy.sidebar && !policy.keyboard_guide);
    assert!(!policy.regions && !policy.inset_padding);
}

#[test]
fn logical_bar_style_selects_width_without_safe_padding_or_hierarchy() {
    for value in [
        "var(--exact-bar-inset-start, 0px)",
        "max(1px, var(--exact-bar-inset-end))",
    ] {
        let plan = contract::compile(&format!(
            r#"
component App
  view
    column padding-left="{value}"
"#
        ))
        .unwrap();
        let policy = owner_policy(&plan);
        assert!(policy.enabled && policy.bar_width && policy.samples_bands());
        assert!(!policy.chain && !policy.sidebar && !policy.keyboard_guide);
        assert!(!policy.regions && !policy.inset_padding);
    }
}
