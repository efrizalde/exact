fn emit_dialog(entries: DialogEntries, mut create: String) -> (String, String, String) {
    let (mut header, mut swift) = (String::new(), String::new());
    entries.emit(&mut create, &mut header, &mut swift);
    (create, header, swift)
}

#[test]
fn date_picker_in_a_scroll_without_handlers_needs_shown_input() {
    let plan = contract::compile(
        "component App:\n  view:\n    scroll height=120:\n      input type=\"date\" aria-label=\"Due\"\n",
    )
    .unwrap();
    let scroll = crate::selection::native(&plan, "Scroll");
    assert!(scroll && plan.handlers.is_empty());
    let captured = CapturedInputs::for_plan(&plan, false, scroll, false, false).unwrap();
    assert!(captured.shown);
}

#[test]
fn dialog_products_select_their_constructor_and_acknowledgement_together() {
    let compile = |path| contract::compile_path(&crate::root().join(path)).unwrap();
    let ordinary = compile("apple/tool/tests/navigation_forms/dialog_commands.contract");
    let forms = compile("apps/navigation-forms/app.contract");
    let hello = compile("apps/hello/app.contract");
    assert!(DialogEntries::for_plan(&hello, false, false, false).is_none());
    assert!(DialogEntries::for_plan(&forms, true, false, false).is_none());
    assert!(crate::selection::native(&forms, "Image"));
    assert!(!crate::selection::native(&ordinary, "Image"));
    for (plan, companion, prefix) in [
        (&ordinary, false, "exact_clock_shown_"),
        (&forms, true, "exact_images_clock_shown_"),
    ] {
        let dialogs = DialogEntries::for_plan(plan, false, false, companion)
            .expect("each publication selects its own dialog acknowledgement");
        let (create, header, swift) = emit_dialog(dialogs, format!("{prefix}create_styled_inputs"));
        assert_eq!(create, format!("{prefix}create_styled_inputs_dialogs"));
        assert!(header.contains(&format!("{prefix}acknowledge_dialogs")));
        assert!(header.contains(&format!("{prefix}set_presented_dialogs")));
        assert_eq!(
            swift,
            format!(
                "let takeDialogCommands = {prefix}acknowledge_dialogs\n\
                     let publishDialogStack = {prefix}set_presented_dialogs\n"
            )
        );
    }
}

#[test]
fn compile_clock_check_refuses_divergent_flags_and_archives() {
    let flags = crate::strings(&["-D", "CLOCK", "-D", "CAPTURED_CLOCK"]);
    let inputs = Some(CapturedInputs {
        clock: true,
        shown: true,
    });
    assert!(check_clock(true, inputs, "inputs", &flags).is_ok());
    assert!(check_clock(false, None, "images_shown", &[]).is_ok());
    for result in [
        check_clock(true, inputs, "inputs", &flags[..2]),
        check_clock(true, inputs, "shown", &flags),
        check_clock(false, None, "vectors", &[]),
    ] {
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("disagree with the plan clock selection"));
    }
}
