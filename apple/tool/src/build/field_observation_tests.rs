use super::*;

const NATIVE: &str = "exact_canvas_post_native";
const CANVAS_HEADER: &str = include_str!("../../../include/Canvas.h");
const COMMON_HEADER: &str = include_str!("../../../include/Session.h");
const NATIVE_SWIFT: &str = include_str!("../../../swift/NativeInput.swift");
const FIELD_SWIFT: &str = include_str!("../../../swift/Field.swift");

fn check_ordinary(header: &str, swift: &str) -> Result<(), &'static str> {
    // Session.h declares a general native door, not a field observation producer.
    // Canvas uses its own native door with a focus or blur event kind.
    if header.contains(NATIVE) || swift.contains(NATIVE) {
        return Err("an ordinary field selects the Canvas focus entry");
    }
    if [header, swift].iter().any(|text| {
        [
            "_post_composition",
            "_report_composition",
            "_post_focus",
            "_report_focus",
        ]
        .iter()
        .any(|entry| text.contains(entry))
    }) {
        return Err("an ordinary field selects a composition or focus observation entry");
    }
    Ok(())
}

#[test]
fn uikit_field_listeners_use_the_shared_native_input_entry() {
    use exact_plan::EventKind::{Blur, Focus};
    let canvas = include_str!("../../../canvas/swift/ResidentCanvas.swift");
    assert!(CANVAS_HEADER.contains(&format!(
        "bool {NATIVE}(void *, const ExactSceneTarget *, const ExactShownIdentity *"
    )));
    assert!(canvas.contains(&format!("let exact_session_native = {NATIVE}")));
    assert!(NATIVE_SWIFT.contains("exact_session_native("));
    assert!(FIELD_SWIFT.contains("textInputFocus(input, focused: true)"));
    assert!(FIELD_SWIFT.contains("endTextInputFocus(UInt32(clamping: field.tag), field)"));
    assert!(FIELD_SWIFT.contains("endTextInputFocus(id, input)"));
    assert!(FIELD_SWIFT.contains("textInputFocus(input, focused: false)"));
    let plan_source = r#"component App
  state text = ""
  action edit(value: string)
    text = value
  action focused
    text = "focus"
  action blurred
    text = "blur"
  view
    column
"#;
    let mut count = 0;
    for (handlers, focus) in [
        ("input=edit", false),
        ("change=edit", false),
        ("input=edit change=edit", false),
        ("type=\"password\" input=edit", false),
        ("input=edit focus=focused blur=blurred", true),
        (
            "input=edit aria-label=\"Draft\"\n      input change=edit",
            false,
        ),
    ] {
        for image in [false, true] {
            let mut source =
                format!("{plan_source}      input value=text {handlers} aria-label=\"Field\"\n");
            if image {
                source.push_str("      image \"assets/sample.png\" aria-label=\"Picture\"\n");
            }
            let plan = contract::compile(&source).unwrap();
            let field = crate::selection::native(&plan, "Field");
            let companion = crate::selection::native(&plan, "Image");
            assert!(field);
            assert_eq!(companion, image);
            assert_eq!(crate::selection::field_handles(&plan, Focus), focus);
            assert_eq!(crate::selection::field_handles(&plan, Blur), focus);
            let mut sources = Vec::new();
            add_event_sources(&mut sources, &plan, field, false, false);
            for name in ["FieldEvents.swift", "NativeInput.swift"] {
                assert_eq!(
                    sources.iter().any(|path| path.ends_with(name)),
                    focus,
                    "{handlers}"
                );
            }
            assert!(crate::selection::kind_refusals(&plan, false).is_empty());
            assert!(crate::selection::style_refusals(&plan).is_empty());
            crate::recorded_canvas::check_plan(&plan).unwrap();

            for (development, clock) in [(false, false), (true, false), (false, true), (true, true)]
            {
                let ((mut header, mut swift), _) =
                    crate::selection::swift_registry(&plan.encode()).unwrap();
                header.insert_str(0, COMMON_HEADER);
                let selected =
                    CapturedInputs::for_plan(&plan, clock, false, companion, false).unwrap();
                selected.emit(
                    &mut header,
                    &mut swift,
                    LinkSelection {
                        native: crate::selection::native_hints(&plan)
                            || crate::selection::field_policy(&plan),
                        development,
                        companion,
                        ..Default::default()
                    },
                );
                if companion {
                    let (image_header, image_swift) =
                        super::super::images::image_api(false).unwrap();
                    header += &image_header;
                    swift += &image_swift;
                }
                emit_field_entries(
                    &mut Vec::new(),
                    &mut header,
                    &mut swift,
                    FieldEntries {
                        selected: Some(selected),
                        companion,
                        completion: crate::selection::field_completion(&plan),
                        secure: crate::selection::secure_field_text(&plan),
                        shown: selected.shown,
                        ..Default::default()
                    },
                );
                let prefix = if companion {
                    selected.image_prefix()
                } else {
                    selected.prefix()
                };
                if focus {
                    assert!(swift.contains(&format!("let exact_session_native = {prefix}native")));
                }
                assert!(header.contains(&format!("{prefix}text(")));
                assert!(swift.contains(&format!("let exact_session_text = {prefix}text")));
                assert!(swift.contains("func postFieldText"));
                let completion = handlers == "input=edit change=edit" && !companion;
                assert_eq!(
                    header.contains("exact_clock_shown_field_completed"),
                    completion
                );
                assert_eq!(
                    swift.contains("func postFieldCompletion("),
                    completion && !clock
                );
                assert_eq!(
                    header.contains("exact_clock_shown_field_verdict"),
                    completion && clock
                );
                assert_eq!(swift.contains("func readFieldCompletion("), completion);
                check_ordinary(&header, &swift).unwrap_or_else(|reason| {
                    panic!("{handlers}, image={image}, development={development}: {reason}")
                });
                count += 1;
            }
        }
    }
    assert_eq!(count, 48);
    for field in ["input", "textarea"] {
        for handler in ["focus=focused", "blur=blurred"] {
            let plan = contract::compile(&format!(
                "{plan_source}      {field} {handler} aria-label=\"Field\"\n"
            ))
            .unwrap();
            let mut sources = Vec::new();
            add_event_sources(&mut sources, &plan, true, false, true);
            assert!(crate::selection::field_policy(&plan));
            assert_eq!(
                sources
                    .iter()
                    .filter(|s| s.ends_with("NativeInput.swift"))
                    .count(),
                1
            );
            assert!(sources.iter().any(|s| s.ends_with("FieldEvents.swift")));
        }
    }
    let refused = Err("an ordinary field selects the Canvas focus entry");
    assert_eq!(check_ordinary(CANVAS_HEADER, ""), refused);
    assert_eq!(check_ordinary("", canvas), refused);
}
