use super::*;

#[test]
fn select_chrome_extras_links_readouts_only_for_status_or_reloadable_chrome_plans() {
    use super::super::SwiftHooks;

    let plain_src = r#"
routes nav:
  home "/"
component App:
  view:
    main width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              h1 "Home"
            text "Body"
"#;
    let status_src = plain_src.replace(
        "              h1 \"Home\"",
        "              h1 \"Home\"\n              text \"Live\" role=\"status\"",
    );
    let dynamic_no_literal_src = r#"
routes nav:
  home "/"
component App:
  state kind = "none"
  view:
    main width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              h1 "Home"
              text "Live" role=kind
            text "Body"
"#;
    let plain = contract::compile(plain_src).unwrap();
    let status = contract::compile(&status_src).unwrap();
    let dynamic = contract::compile(dynamic_no_literal_src).unwrap();
    let app_nav =
        contract::compile_path(&crate::root().join("apps/apple-navigation/app.contract")).unwrap();

    let count = |chrome: bool, plan: &exact_plan::Plan, reloadable: bool| -> (bool, usize) {
        let mut hooks = SwiftHooks::default();
        let mut sources = Vec::new();
        hooks.select_chrome_extras(chrome, plan, reloadable, &mut sources);
        let n = sources
            .iter()
            .filter(|p| p.ends_with("ChromeReadout.swift"))
            .count();
        (hooks.chrome_readouts, n)
    };

    assert_eq!(count(true, &plain, false), (false, 0));
    assert_eq!(count(true, &status, false), (true, 1));
    assert_eq!(count(true, &dynamic, false), (true, 1));
    assert_eq!(count(true, &app_nav, false), (true, 1));
    assert_eq!(count(true, &plain, true), (true, 1));
    assert_eq!(count(false, &status, false), (false, 0));
}

#[test]
fn fold_env_hooks_are_absent_by_default_and_emitted_when_selected_1245() {
    use super::super::SwiftHooks;

    let mut plain = String::new();
    SwiftHooks::default().emit(&mut plain);
    assert!(
        !plain.contains("FoldHost"),
        "P9: default Links.swift must not mention FoldHost"
    );
    for hook in [
        "sendViewportSample",
        "prepareFoldHost",
        "closeFoldHost",
        "applyFoldLayout",
        "captureFoldPaint",
        "settleFoldDisplay",
        "foldInstantFrame",
        "foldFrameView",
        "cancelFoldAnimations",
        "cancelFoldViewAnimations",
        "cancelFoldPaintTree",
        "syncFoldGestureDrag",
        "cancelFoldGestureHeight",
        "clearFoldGestureDrag",
        "syncFoldHeightDrag",
    ] {
        assert!(!plain.contains(hook), "non-fold Links.swift leaked {hook}");
    }

    let mut wired = String::new();
    SwiftHooks {
        viewport: true,
        fold_env: true,
        gestures: true,
        ..SwiftHooks::default()
    }
    .emit(&mut wired);
    assert!(
        wired.contains("func prepareFoldHost(_ view: SessionView) { FoldHost.ensure(on: view) }")
    );
    assert!(wired.contains("insets: insets, changed: changed)"));
    assert!(wired.contains("func sendViewportSample(_ view: SessionView"));
    assert!(wired.contains("func engineSplitColumnFrames(_ view: SessionView"));
    assert!(wired.contains("func settleFoldDisplay(_ view: SessionView)"));
    assert!(wired.contains("func applyFoldLayout(_ view: SessionView"));
    assert!(wired.contains("func foldInstantFrame(_ view: SessionView"));
    assert!(wired.contains("func foldFrameView(_ view: SessionView"));
    assert!(wired.contains("func cancelFoldAnimations(_ host: SessionView"));
    assert!(wired.contains("func cancelFoldViewAnimations(_ host: SessionView"));
    assert!(wired.contains("func cancelFoldPaintTree(_ host: SessionView"));
    assert!(wired.contains("func syncFoldGestureDrag(_ session: GestureSessionHost"));
    assert!(wired.contains("func cancelFoldGestureHeight(_ session: GestureSessionHost"));
    assert!(wired.contains("func clearFoldGestureDrag(_ session: GestureSessionHost"));
    assert!(wired.contains("func syncFoldHeightDrag(_ recognizer: ExactHeightDrag"));
    assert!(wired.contains("func captureFoldPaint(_ view: SessionView, enabled: Bool)"));
    assert!(
        wired.contains("func closeFoldHost(_ view: SessionView) { FoldHost.detach(from: view) }")
    );

    assert!(!wired.contains("heightPolicy:"));

    let mut styled = String::new();
    SwiftHooks {
        viewport: true,
        fold_env: true,
        appearance: true,
        transform: true,
        ..SwiftHooks::default()
    }
    .emit(&mut styled);
    assert!(styled.contains("func captureFoldPaint(_ view: SessionView, enabled: Bool)"));
    assert!(styled.contains("view.layers[id]"));
    assert!(styled.contains("heightPolicy:"));
    assert!(styled.contains("($0.transitions & 16) == 0 && ($0.transitions & 8) != 0"));
}

#[test]
fn delivery_checks_synchronous_sessions_in_single_and_shared_windows() {
    use super::super::{DeliveryHooks, SwiftHooks};

    let checks = |hooks: SwiftHooks| {
        let mut links = String::new();
        hooks.emit(&mut links);
        links.contains("func deliverySessionRefusal(")
    };
    let view = || SwiftHooks {
        delivery: DeliveryHooks::View,
        ..SwiftHooks::default()
    };
    assert!(checks(view()));
    assert!(checks(SwiftHooks {
        window_host: true,
        in_app_abi: true,
        ..view()
    }));
    assert!(!checks(SwiftHooks::default()));
    assert!(!checks(SwiftHooks {
        delivery: DeliveryHooks::Origin,
        ..SwiftHooks::default()
    }));
    assert!(!checks(SwiftHooks {
        worker_engine: true,
        ..view()
    }));
    assert!(!checks(SwiftHooks {
        canvas: true,
        ..view()
    }));
    assert!(!checks(SwiftHooks {
        resident: true,
        ..view()
    }));
}

#[cfg(target_os = "macos")]
#[test]
fn routed_haptic_update_selects_one_release_for_every_window() {
    use super::super::{DeliveryHooks, SwiftHooks};
    use std::process::Command;

    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("Launch.swift");
    let header = temp.path().join("App.h");
    let bin = temp.path().join("Launch");
    // Each release is represented by its cue byte. The app handle exposes the selected byte.
    std::fs::write(
        &header,
        r#"#include <stdint.h>
#include <stddef.h>
static inline void *exact_app_create(const uint8_t *bytes, size_t count) {
    return count == 1 ? (void *)(uintptr_t)*bytes : NULL;
}
static inline void exact_app_destroy(void *app) {}
"#,
    )
    .unwrap();
    let fixture = include_str!("../../tests/haptics/Routed.swift");
    for ibex_carrier in [false, true] {
        let mut links = String::new();
        SwiftHooks {
            window_host: true,
            in_app_abi: true,
            delivery: DeliveryHooks::View,
            ibex_carrier,
            ..Default::default()
        }
        .emit(&mut links);
        let mut hooks = String::new();
        emit_app_hooks(&mut hooks, true, ibex_carrier);
        assert!(links.contains(&hooks));
        assert!(!links.contains("DeliveryHost.transfer(from: screen"));
        let prepare = links
            .lines()
            .find(|line| line.contains("func prepareIbexCarrier("))
            .unwrap();
        let screen = format!("extension ScreenController {{\n{prepare}\n}}");
        std::fs::write(&source, format!("{fixture}\n{hooks}\n{screen}")).unwrap();
        let mut build = Command::new("xcrun");
        build.args(["swiftc", "-parse-as-library", "-warnings-as-errors"]);
        build.arg("-import-objc-header").arg(&header);
        if ibex_carrier {
            build.args(["-D", "CARRIER"]);
        }
        let output = build.arg(&source).arg("-o").arg(&bin).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(Command::new(&bin).status().unwrap().success());
    }
}

#[test]
fn declared_route_detents_emit_links_swift_table_and_omit_when_unused() {
    let src = r#"
routes nav
  home "/" Home
    sheet "/sheet" modal Sheet detents="medium,large"
    custom "/custom" modal Custom detents="240 60% fit-content large"
    huge "/huge" modal Huge detents="1e70"
component App
  view
    column
      outlet
component Home
  view
    text "Home"
component Sheet
  view
    text "Sheet"
component Custom
  view
    text "Custom"
component Huge
  view
    text "Huge"
"#;
    let plan = contract::compile(src).unwrap();
    assert!(owner_policy(&plan).enabled);
    let fixed = contract::compile(&src.replace("fit-content ", "")).unwrap();
    assert!(!owner_policy(&fixed).enabled);
    let specs = route_detent_specs(&plan);
    assert_eq!(specs.len(), 3);
    assert_eq!(specs[0], (2, vec!["medium".into(), "large".into()]));
    assert_eq!(specs[1].0, 3);
    assert_eq!(specs[1].1, ["240", "60%", "fit-content", "large"]);
    assert_eq!(specs[2], (4, vec!["1e70".into()]));
    let mut out = String::new();
    emit_session_hooks(&mut out, true, false, false, false, false, &[], &specs);
    assert!(
        out.contains("case 2: return [.medium(), .large()]"),
        "{out}"
    );
    assert!(
        out.contains("exact.route.3.pt.0")
            && out.contains("CGFloat(2.4e2)")
            && out.contains("exact.route.3.pct.1")
            && out.contains("exact.route.3.fit.2")
            && out.contains("$0.visit == visit")
            && out.contains(".large()")
            && out.contains("CGFloat(1e70)"),
        "{out}"
    );
    // Zero-cost inline stub when no route declares valid detents (P9).
    for empty_specs in [&[][..], &[(9, vec!["bogus".into()])][..]] {
        let mut plain = String::new();
        emit_session_hooks(
            &mut plain,
            true,
            false,
            false,
            false,
            false,
            &[],
            empty_specs,
        );
        assert!(
            plain.contains("@inline(__always) func declaredRouteDetents"),
            "{plain}"
        );
    }

    // Provably comparable detent lists sort into ascending UIKit order while preserving the first
    // declared detent via routeInitialDetent; incomparable cross-kind pairs keep relative order
    // while still placing large last (P9/P18).
    let descending = vec![
        (1, vec!["large".into(), "medium".into()]),
        (2, vec!["80%".into(), "40%".into()]),
        (3, vec!["500".into(), "240".into()]),
        (4, vec!["large".into(), "fit-content".into()]),
        (5, vec!["large".into(), "medium".into(), "240".into()]),
        (6, vec!["240".into(), "large".into(), "medium".into()]),
        (7, vec!["medium".into(), "large".into()]),
        (8, vec!["medium".into(), "600".into()]),
        (9, vec!["20%".into(), "500".into()]),
        (10, vec!["240".into(), "fit-content".into()]),
    ];
    let mut sorted_out = String::new();
    emit_session_hooks(
        &mut sorted_out,
        true,
        false,
        false,
        false,
        false,
        &[],
        &descending,
    );
    assert!(
        sorted_out.contains("case 1: return [.medium(), .large()]"),
        "{sorted_out}"
    );
    let pct_line = sorted_out
        .lines()
        .find(|l| l.contains("case 2:"))
        .expect("route 2 detents");
    assert!(
        pct_line.find("exact.route.2.pct.1").unwrap()
            < pct_line.find("exact.route.2.pct.0").unwrap(),
        "{pct_line}"
    );
    let pt_line = sorted_out
        .lines()
        .find(|l| l.contains("case 3:"))
        .expect("route 3 detents");
    assert!(
        pt_line.find("exact.route.3.pt.1").unwrap() < pt_line.find("exact.route.3.pt.0").unwrap(),
        "{pt_line}"
    );
    let fit_line = sorted_out
        .lines()
        .find(|l| l.contains("case 4:"))
        .expect("route 4 detents");
    assert!(
        fit_line.find("exact.route.4.fit.1").unwrap() < fit_line.find(".large()").unwrap(),
        "{fit_line}"
    );
    let tri_line = sorted_out
        .lines()
        .find(|l| l.contains("case 5:"))
        .expect("route 5 detents");
    assert!(
        tri_line.find(".medium()").unwrap() < tri_line.find("exact.route.5.pt.2").unwrap()
            && tri_line.find("exact.route.5.pt.2").unwrap() < tri_line.find(".large()").unwrap(),
        "{tri_line}"
    );
    let med_pt = sorted_out
        .lines()
        .find(|l| l.contains("case 8:"))
        .expect("route 8 detents");
    assert!(
        med_pt.find(".medium()").unwrap() < med_pt.find("exact.route.8.pt.1").unwrap(),
        "incomparable medium,600 must keep authored order: {med_pt}"
    );
    let pct_pt = sorted_out
        .lines()
        .find(|l| l.contains("case 9:"))
        .expect("route 9 detents");
    assert!(
        pct_pt.find("exact.route.9.pct.0").unwrap() < pct_pt.find("exact.route.9.pt.1").unwrap(),
        "incomparable 20%,500 must keep authored order: {pct_pt}"
    );
    let pt_fit = sorted_out
        .lines()
        .find(|l| l.contains("case 10:"))
        .expect("route 10 detents");
    assert!(
        pt_fit.find("exact.route.10.pt.0").unwrap() < pt_fit.find("exact.route.10.fit.1").unwrap(),
        "incomparable 240,fit-content must keep authored order: {pt_fit}"
    );

    let mut init_out = String::new();
    emit_initial_detent_hook(&mut init_out, true, &descending);
    assert!(
        init_out.contains("case 1: return .large")
            && init_out.contains("case 2: return .init(\"exact.route.2.pct.0\")")
            && init_out.contains("case 3: return .init(\"exact.route.3.pt.0\")")
            && init_out.contains("case 4: return .large")
            && init_out.contains("case 5: return .large"),
        "{init_out}"
    );
    // Routes whose first declared detent stayed at index 0 omit initial selection overrides.
    for untouched in ["case 6:", "case 7:", "case 8:", "case 9:", "case 10:"] {
        assert!(!init_out.contains(untouched), "{untouched} in {init_out}");
    }

    // P9: when all routes are already ascending, emit_initial_detent_hook emits nothing.
    let mut ascending_only = String::new();
    emit_initial_detent_hook(
        &mut ascending_only,
        true,
        &[(7, vec!["medium".into(), "large".into()])],
    );
    assert!(ascending_only.is_empty(), "{ascending_only}");

    // End-to-end SwiftHooks::configure_window_hosts + emit wires both sorted detents and
    // routeInitialDetent (including `100%,240` preserving its custom percentage identifier).
    let desc_src = r#"
routes nav
  home "/" Home
    full "/full" modal Full detents="large,medium"
    pct "/pct" modal Pct detents="100%,240"
component App
  view
    column
      outlet
component Home
  view
    text "Home"
component Full
  view
    text "Full"
component Pct
  view
    text "Pct"
"#;
    let desc_plan = contract::compile(desc_src).unwrap();
    let navigation = false;
    let mut no_nav = super::super::SwiftHooks::default();
    no_nav.configure_window_hosts(&desc_plan, navigation, false, false, false, false);
    let mut omitted = String::new();
    no_nav.emit(&mut omitted);
    assert!(
        !omitted.contains("exact.route.3.pt.1") && !omitted.contains("func routeInitialDetent("),
        "builds without navigation must omit detent hooks:\n{omitted}"
    );
    let navigation = true;
    let mut hooks = super::super::SwiftHooks::default();
    hooks.configure_window_hosts(&desc_plan, navigation, false, false, false, false);
    let mut emitted = String::new();
    hooks.emit(&mut emitted);
    assert!(
        emitted.contains("case 2: return [.medium(), .large()]")
            && emitted.contains("case 2: return .large")
            && emitted
                .contains("case 3: return [.custom(identifier: .init(\"exact.route.3.pt.1\"))")
            && emitted.contains("case 3: return .init(\"exact.route.3.pct.0\")"),
        "full SwiftHooks emit must wire both sorted detents and routeInitialDetent:\n{emitted}"
    );
}

#[test]
fn notes_acceptance_links_one_pattern_reader_for_fixture_revisions() {
    let root = crate::root();
    let reader = root.join("apple/border/BorderPatterns.swift");
    for (notes, selected, expected) in [(false, false, 0), (true, false, 1), (true, true, 1)] {
        let mut sources = Vec::new();
        if selected {
            sources.push(reader.clone());
        }
        attach_development_sources(false, false, true, notes, "notes", &root, &mut sources);
        assert_eq!(sources.iter().filter(|p| **p == reader).count(), expected);
    }
}

#[test]
fn development_templates_link_the_native_effects_a_stamped_plan_can_use() {
    let plain = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    let selectable =
        contract::compile("component App:\n  view:\n    text \"Entry\" user-select=\"text\"\n")
            .unwrap();
    let grouped = contract::compile(
        "component App:\n  view:\n    column user-select=\"text\":\n      text \"One\"\n      text \"Two\"\n",
    )
    .unwrap();
    let painted = contract::compile(r#"component App:
  view:
    column border-top-style="dashed" rotate="45deg" background-image="linear-gradient(to top, #000000 0%, #ffffff 100%)" box-shadow="0px 2px 3px #000000":
      text "Entry"
"#).unwrap();
    let files = [
        "SelectableParagraph.swift",
        "TextSelection.swift",
        "TextSelectionLayout.swift",
        "NativeGradient.swift",
        "UIKitGradient.swift",
        "BorderPatterns.swift",
        "BoxShadowHost.swift",
        "TransformHost.swift",
        "TransitionTiming.swift",
        "AccentPaint.swift",
    ];
    let readers = |plan: &exact_plan::Plan, canvas, resident, dynamic_core| {
        let mut sources = Vec::new();
        attach_effect_hosts(
            plan,
            canvas,
            resident,
            dynamic_core,
            crate::selection::uses_box_transforms(plan),
            &mut sources,
        );
        files
            .into_iter()
            .filter(|file| sources.iter().any(|p| p.ends_with(file)))
            .collect::<Vec<_>>()
    };
    for (edge, expected) in [
        (r#"border-style="solid""#, false),
        (r#"border-left-style="inset""#, false),
        (r#"border-top-style="dashed""#, true),
        (r#"border-right-style="dotted""#, true),
        (r#"border-bottom-style=(on ? "dashed" : "none")"#, true),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state on = false\n  view:\n    view {edge}\n"
        ))
        .unwrap();
        assert_eq!(
            readers(&plan, false, false, false).contains(&"BorderPatterns.swift"),
            expected,
            "{edge}"
        );
    }
    assert!(readers(&plain, false, false, false).is_empty());
    assert_eq!(
        readers(&selectable, false, false, false),
        ["SelectableParagraph.swift"]
    );
    assert_eq!(readers(&grouped, false, false, false), files[1..3]);
    assert!(readers(&grouped, true, false, false).is_empty());
    assert_eq!(readers(&painted, false, false, false), files[3..9]);
    // A role drawn in the accent links the reader. The same pair as a literal links nothing.
    for (colour, expected) in [
        (r##"background-color="AccentColor""##, true),
        (r##"border="2px solid AccentColor""##, true),
        (
            r##"background-color=(on ? "AccentColor" : "#ffffff")"##,
            true,
        ),
        (
            r##"background-color="light-dark(#0088ff, #0091ff)""##,
            false,
        ),
        (r##"border="2px solid #0088ff""##, false),
        (r##"background-color="Canvas""##, false),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state on = false\n  view:\n    view {colour}\n"
        ))
        .unwrap();
        assert_eq!(
            readers(&plan, false, false, false).contains(&"AccentPaint.swift"),
            expected,
            "{colour}"
        );
        assert!(!readers(&plan, true, false, false).contains(&"AccentPaint.swift"));
        assert_eq!(crate::selection::native_hints(&plan), expected, "{colour}");
    }
    assert_eq!(readers(&plain, false, true, false), files);
    assert_eq!(readers(&plain, false, false, true), files);
    let inset = contract::compile(
        "component App:\n  view:\n    list listStyle=\"inset-grouped\":\n      section:\n        text \"Entry\"\n",
    )
    .unwrap();
    assert!(!readers(&inset, false, false, false).contains(&"BorderPatterns.swift"));
    let mixed = contract::compile(
        r##"component App:
  view:
    column:
      canvas surface=world() width=100 height=40
      view width=100 height=1 border-top="1px dashed #112233"
"##,
    )
    .unwrap();
    assert!(crate::selection::style_refusals_for_product(&mixed, false, true).is_empty());
    assert_eq!(
        readers(&mixed, true, false, false),
        ["BorderPatterns.swift"]
    );
    assert_eq!(readers(&plain, true, true, false), ["BorderPatterns.swift"]);
    assert_eq!(readers(&plain, true, false, true), ["BorderPatterns.swift"]);
    assert!(readers(&plain, true, false, false).is_empty());
    assert!(readers(&selectable, true, false, false).is_empty());
}

#[test]
fn a_clear_navigation_bar_tracks_the_scroll_even_without_inset_reads() {
    let source = include_str!("../../tests/navigation/window_padding.contract").replace(
        r#"padding-top="max(140px, env(safe-area-inset-top))" padding-bottom="max(90px, env(safe-area-inset-bottom))""#,
        "padding=0",
    );
    let policy = |s: &str| owner_policy(&contract::compile(s).unwrap());
    let clear = policy(&source);
    assert!(!clear.inset_padding);
    assert!(clear.enabled);
    assert!(!policy(&source.replace("transparent", "auto")).enabled);
    assert!(!policy(&source.replace("transparent", "none")).enabled);
}

#[test]
fn signed_margins_and_clear_bars_preserve_clearance_for_scroll_consumers() {
    let source = r#"routes nav:
  home "/"
component App:
  state cards = [1, 2]
  view:
    main navigationBack="back" viewport-fit="cover":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` navigationBar="transparent" navigationScroll="places":
          header:
            h1 "Places"
          list id="places" virtualized=true estimated-item-height=40 height=200 padding=0:
            for card in cards key=card:
              box reorderFor="places" height=40
"#;
    for (mode, property, needed) in [
        ("transparent", "padding=0", true),
        ("auto", "padding=0", false),
        ("auto", r#"-exact-scroll-content-inset="-14px""#, true),
        (
            "auto",
            r#"-exact-scroll-vertical-indicator-insets="-14px""#,
            false,
        ),
    ] {
        let source = source
            .replace("transparent", mode)
            .replace("padding=0", property);
        let plan = contract::compile(&source).unwrap();
        let owner = owner_policy(&plan);
        assert!(!owner.inset_padding);
        for (gestures, snap, reveal) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let mut out = String::new();
            super::super::SwiftHooks {
                owner: OwnerPolicy {
                    element_scroll: reveal,
                    ..owner
                },
                gestures,
                snap,
                scroll: true,
                viewport: true,
                ..Default::default()
            }
            .emit(&mut out);
            assert_eq!(out.contains("scrollInsets.applied["), needed, "{property}");
        }
    }
}

#[test]
fn uikit_list_reveal_selects_the_window_and_acknowledged_scroll_together() {
    let source = r#"component App
  state count = 0
  action load
    count = 200
    scrollIntoView("feed", 199, block="end")
  view
    column
      button "Load" press=load
      list id="feed" listStyle="none" virtualized=true estimated-item-height=36 width=320 height=180
        for i in range(count) key=i
          text `Item ${i}` height=36
"#;
    let plain = source.replace("    scrollIntoView(\"feed\", 199, block=\"end\")\n", "");
    for (src, window, reveal) in [
        (source, true, true),
        (plain.as_str(), true, false),
        (
            include_str!("../../../../apps/hello/app.contract"),
            false,
            false,
        ),
    ] {
        let plan = contract::compile(src).unwrap();
        let product = exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
        let mask: u32 = product
            .split_once("property_mask: ")
            .unwrap()
            .1
            .split(',')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(mask & exact_core_plan::WINDOWS != 0, window);
        assert_eq!(mask & exact_core_plan::HOST_COMMANDS != 0, reveal);
        let mut sources = Vec::new();
        let mut header = String::new();
        let mut registry = String::new();
        let inputs = crate::build::CapturedInputs::for_plan(&plan, false, window, false, false);
        crate::build::sharing::emit(
            inputs,
            crate::build::sharing::Commands {
                reveal: owner_policy(&plan).element_scroll,
                ..Default::default()
            },
            &mut sources,
            &mut header,
            &mut registry,
        );
        for name in ["FieldCommands.swift", "Reveal.swift"] {
            assert_eq!(sources.iter().any(|path| path.ends_with(name)), reveal);
        }
        for entry in ["take_host_commands", "acknowledge_host_commands"] {
            assert_eq!(
                registry.contains(&format!("exact_clock_shown_{entry}")),
                reveal
            );
        }
    }
}

#[test]
fn a_strip_shares_the_padding_reader_selection() {
    use super::super::SwiftHooks;

    let source = include_str!("../../tests/navigation/window_padding.contract");
    let owner = owner_policy(&contract::compile(source).unwrap());
    for (scroll, viewport, padding) in [
        (true, true, true),
        (true, true, false),
        (false, true, true),
        (true, false, true),
    ] {
        let mut out = String::new();
        SwiftHooks {
            owner: OwnerPolicy {
                inset_padding: padding,
                ..owner
            },
            scroll,
            viewport,
            ..Default::default()
        }
        .emit(&mut out);
        for name in ["stripBacking", "stripClipWidth"] {
            assert_eq!(out.contains(name), scroll && viewport && padding, "{name}");
        }
    }
}
