use super::*;

#[test]
fn plain_dialog_header_selects_the_row_solver_only_on_uikit() {
    let src = r#"component App:
  view:
    main:
      dialog id="sheet":
        header:
          text "Title" role="heading"
"#;
    let plan = contract::compile(src).unwrap();
    let links = emit_uikit(&plan, false, false, true, false).unwrap();
    assert!(links.contains(".with_sheet_headers()"));
    assert!(links.contains("driver_rows_without_inline"));
    assert!(links.contains("styles: Some("));
    let mut missing = crate::dynamic(StyleColumn::Ios);
    missing.product = Some(&exact_core_plan::Product {
        flex: false,
        grid: false,
        buttons: false,
        bound_edges: &[],
    });
    assert_eq!(
        missing
            .admit(&plan)
            .unwrap()
            .missing
            .get("layout.solver.flex"),
        Some(&1)
    );
    let appkit = emit_appkit(&plan, false, false, true, false).unwrap();
    assert!(!appkit.contains(".with_sheet_headers()"));
    assert!(appkit.contains("driver_block_without_inline"));
    for custom in [
        src.replace("header:", "header padding=0:"),
        src.replace(" role=", " font-size=20 role="),
        src.replace("heading", "note"),
        src.replace("header:", "text \"First\"\n        header:"),
        format!("{src}          if true:\n            text \"More\"\n"),
    ] {
        let plan = contract::compile(&custom).unwrap();
        let links = emit_uikit(&plan, false, false, true, false).unwrap();
        assert!(!links.contains(".with_sheet_headers()"), "{custom}");
        assert!(links.contains("driver_block_without_inline"), "{custom}");
    }
}

#[test]
fn capped_bodies_check_jump_targets_after_selecting_the_handlers() {
    let mut code = exact_plan::asm::Asm::new();
    let start = code.label();
    code.place(start).jump(start);
    let wire = code.finish();
    let bodies = BTreeSet::from([exact_plan::CodeSlice::borrowed(&wire)]);
    let err = capped_bodies(&mut String::new(), bodies).unwrap_err();
    assert!(err.contains("backward jump"), "{err}");
}

#[test]
fn android_links_refuse_missing_canvas_effects() {
    for (style, reason) in [
        (r#"transition="translate -exact-spring()""#, "translate"),
        (r#"transition="all 1s, translate 0s""#, "opacity"),
        (r#"transition=(on ? "opacity 2s" : "none")"#, "opacity"),
        ("transition=timing", "literal"),
        (r#"border-right-style="dashed""#, "solid"),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state on = false
  state timing = "none"
  action update(value: string):
    timing = value
  view:
    view {style}
"#
        ))
        .unwrap();
        for host in [AdmissionHost::AndroidCanvas, AdmissionHost::AndroidHybrid] {
            let target = NativeTarget {
                host,
                scene_admission: None,
            };
            let message = require_presenters(&plan, Some(target)).expect_err(style);
            assert!(message.contains(reason), "{style} received {message}");
        }
    }
}

#[test]
fn android_placement_keeps_the_screen_and_clipboard_providers() {
    let plan = contract::compile(
        r#"component App:
  action copy:
    copyText("hi")
  view:
    column wakelock="screen"
      button "Copy" press=copy
"#,
    )
    .unwrap();
    assert_eq!(
        provider_mask(AdmissionHost::AndroidCanvas, &plan),
        exact_core_plan::WAKELOCK | exact_core_plan::CLIPBOARD_WRITER
    );
    // A build without screen support must refuse the same plan on both targets.
    let links = |host| {
        let target = NativeTarget {
            host,
            scene_admission: None,
        };
        emit_for(&plan, false, false, false, Some(target), false, false)
    };
    assert_eq!(
        links(AdmissionHost::AndroidCanvas),
        links(AdmissionHost::AndroidHybrid)
    );
}
