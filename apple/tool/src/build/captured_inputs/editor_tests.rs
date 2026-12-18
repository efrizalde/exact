use super::*;

fn links(entries: FieldEntries) -> (Vec<PathBuf>, String, String) {
    let (mut sources, mut header, mut swift) = (Vec::new(), String::new(), String::new());
    emit_field_entries(&mut sources, &mut header, &mut swift, entries);
    (sources, header, swift)
}

#[test]
fn uikit_focus_commands_bind_only_the_core_turn_and_revision_drains() {
    for (action, attribute, expected) in [
        ("focus(\"search\")", "", true),
        ("selectText(\"search\")", "", true),
        ("blur()", "", true),
        ("setScheme(\"dark\")", "", false),
        ("saved = \"done\"", "", false),
        ("saved = \"done\"", "autofocus=true", false),
        ("blur()", "autofocus=true", true),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  state saved = \"\"\n  action edit\n    {action}\n  view\n    column\n      input id=\"search\" value=saved aria-label=\"Editor\" {attribute}\n      button press=edit\n        text \"Go\"\n"
        )).unwrap();
        let (sources, header, swift) = links(FieldEntries {
            selected: CapturedInputs::for_plan(&plan, false, false, false, false),
            companion: true,
            commands: exact_core_link::plan_uses_field_commands(&plan),
            autofocus: crate::selection::autofocus(&plan),
            shown: true,
            ..Default::default()
        });
        assert_eq!(
            sources.iter().any(|p| p.ends_with("FieldAutofocus.swift")),
            !attribute.is_empty()
        );
        assert_eq!(
            sources.iter().any(|p| p.ends_with("FieldFocus.swift")),
            expected || !attribute.is_empty()
        );
        for symbol in [
            "exact_clock_shown_take_host_commands",
            "exact_images_clock_shown_acknowledge_host_commands",
        ] {
            assert_eq!(header.contains(symbol), expected, "{action}: {header}");
            assert_eq!(swift.contains(symbol), expected, "{action}: {swift}");
        }
        assert_eq!(
            sources.iter().any(|p| p.ends_with("FieldCommands.swift")),
            expected
        );
    }
}

#[test]
fn secure_field_text_links_follow_the_compiled_type() {
    for (kind, secure) in [
        ("\"text\"", false),
        ("\"password\"", true),
        ("(revealed ? \"text\" : \"password\")", true),
    ] {
        for (content, symbol) in [
            ("", "exact_clock_shown_text_with_capture"),
            (
                "      image \"symbol:star\"\n",
                "exact_images_clock_shown_text_with_capture",
            ),
        ] {
            let plan = contract::compile(&format!(
                "component App\n  state revealed = false\n  state saved = \"\"\n  action save(value: string)\n    saved = value\n  view\n    column\n      input type={kind} value=saved change=save aria-label=\"Editor\"\n{content}"
            ))
            .unwrap();
            let (_, header, swift) = links(FieldEntries {
                selected: CapturedInputs::for_plan(&plan, false, false, false, false),
                companion: crate::selection::native(&plan, "Image"),
                secure: crate::selection::secure_field_text(&plan),
                shown: true,
                ..Default::default()
            });
            assert_eq!(header.contains(symbol), secure, "{kind}: {header}");
            assert_eq!(swift.contains(symbol), secure, "{kind}: {swift}");
        }
    }
    let plan = contract::compile(
        "component App\n  view\n    text \"exact_clock_shown_text_with_capture\"\n",
    )
    .unwrap();
    assert!(!crate::selection::secure_field_text(&plan));
}

#[test]
fn canvas_capture_requires_the_secure_field_and_shown_text() {
    for (secure, shown) in [(false, false), (true, false), (false, true), (true, true)] {
        let (_, header, swift) = links(FieldEntries {
            canvas: true,
            secure,
            shown,
            ..Default::default()
        });
        let symbol = "exact_canvas_post_text_with_capture";
        assert_eq!(header.contains(symbol), secure && shown);
        assert_eq!(swift.contains(symbol), secure && shown);
        assert_eq!(swift.contains("func postFieldText"), shown);
        assert_eq!(swift.contains("var isSecure = false"), secure && shown);
        assert_eq!(
            swift.contains("var capture = FieldCapture()"),
            secure && shown
        );
    }
}
