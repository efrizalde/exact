use super::*;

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
    let specs = route_detent_specs(&plan);
    assert_eq!(specs.len(), 3);
    assert_eq!(specs[0], (2, vec!["medium".into(), "large".into()]));
    assert_eq!(
        specs[1],
        (
            3,
            vec![
                "240".into(),
                "60%".into(),
                "fit-content".into(),
                "large".into(),
            ]
        )
    );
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
fn a_clear_navigation_bar_preserves_clearance_for_scroll_consumers() {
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
    for mode in ["transparent", "auto"] {
        let plan = contract::compile(&source.replace("transparent", mode)).unwrap();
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
            assert_eq!(out.contains("scrollInsets.applied["), mode == "transparent");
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
