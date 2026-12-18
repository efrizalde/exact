use super::*;

#[test]
fn selectable_paragraph_requires_a_native_apple_presenter() {
    let source = r#"component App:
  view:
    text "One mountain" user-select="text"
"#;
    let plan = compile(source);
    assert!(admit(&plan)
        .unwrap()
        .missing
        .contains_key("value.style.user_select"));
    for emit in [exact_core_link::emit_uikit, exact_core_link::emit_appkit] {
        emit(&plan, false, false, true, false).unwrap();
        assert!(emit(&plan, false, false, false, false).is_err());
        for other in [
            source.replace("user-select", "overflow-wrap=\"anywhere\" user-select"),
            source.replace(
                "    text",
                "    column overflow-wrap=\"anywhere\":\n      text",
            ),
            source.replace("    text", "    button:\n      text"),
            source.replace("user-select", "tabindex=0 user-select"),
            source.replace("user-select", "href=\"/open\" user-select"),
            source.replace("text \"One mountain\"", "view"),
            source.replace("=\"text\"", "=\"all\""),
            source
                .replace("=\"text\"", "=(on ? \"none\" : \"text\")")
                .replace("  view:", "  state on = true\n  view:"),
        ] {
            assert!(
                emit(&compile(&other), false, false, true, false).is_err(),
                "{other}"
            );
        }
    }
}

#[test]
fn selectable_paragraph_checks_every_component_mount_and_slot() {
    for (use_site, definition) in [
        ("      Reader()\n      column:\n        view:\n          Reader()", r#"component Reader:
  view:
    text "Read" user-select="text""#),
        ("      Wrapper():\n        view height=16\n      Wrapper():\n        text \"Read\" user-select=\"text\"", r#"component Wrapper:
  slot
  view:
    column:
      children"#),
    ] {
        let source = format!("component App:\n  view:\n    view:\n{use_site}\n{definition}\n");
        let plan = contract::compile_at_tier(&source,contract::ComponentTier::Frames).unwrap();
        assert!(!plan.component_uses.is_empty(),"{source}");
        // The compiler may inline a component under a button. Mutate the
        // existing mount so the shared definition and slot stay intact.
        let mut nested = plan.clone();
        let button = compile("component App:\n  view:\n    button:\n      text \"Open\"\n");
        let parent = if definition.contains("slot") {
            plan.component_slots.iter().next().unwrap().parent.unwrap()
        } else {
            let wrapper = plan.component_uses.iter().last().unwrap().parent.unwrap();
            plan.node(wrapper).parent.unwrap()
        };
        nested.nodes.to_mut()[parent.0 as usize].node_type=button.nodes.iter().next().unwrap().node_type;
        for emit in [exact_core_link::emit_uikit,exact_core_link::emit_appkit] {
            emit(&plan,false,false,true,false).unwrap();
            let refusal=emit(&nested,false,false,true,false).err();
            assert!(refusal.as_ref().is_some_and(|s|s.contains("user_select")), "{source}: {refusal:?}");
        }
    }
}

#[test]
fn uikit_selection_groups_share_only_inherited_paragraphs() {
    for source in [
        "    column user-select=\"text\":\n      text \"One\"\n      text \"Two\"",
        "    column user-select=\"text\":\n      text \"Skip\" user-select=\"none\"\n      text \"Keep\"",
    ] {
        let plan = compile(&format!("component App:\n  view:\n{source}\n"));
        exact_core_link::admit_ios(&plan, false).unwrap();
        exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
        assert!(exact_core_link::emit_uikit(&plan, false, false, false, false).is_err());
        assert!(exact_core_plan::uses_selection_group(&plan));
        let declared: Vec<_> = exact_core_plan::presentation::resolve(&plan)
            .iter()
            .filter_map(|(_, row)| row.selection)
            .collect();
        assert_eq!(declared, if source.contains("Skip") { vec![true, false] } else { vec![true] });
        for result in [admit(&plan).unwrap(), exact_core_link::DYNAMIC.admit_appkit(&plan).unwrap()] {
            assert!(result.missing.contains_key("value.style.user_select"));
        }
    }
    for value in ["none", "text"] {
        let plain = compile(&format!(
            "component App:\n  view:\n    text \"Hello\" user-select=\"{value}\"\n"
        ));
        assert!(!exact_core_plan::uses_selection_group(&plain));
        assert!(exact_core_plan::presentation::resolve(&plain).is_empty());
    }
    for body in [
        r#"    column user-select="all":
      text "Hello""#,
        r#"    column user-select=(on ? "none" : "text"):
      text "Hello""#,
        r#"    input aria-label="Field" user-select="text""#,
        r#"    column tabindex=0 user-select="text":
      text "Hello""#,
        "    button press=toggle user-select=\"text\":\n      text \"Press\"",
    ] {
        let plan = compile(&format!("component App:\n  state on = true\n  action toggle():\n    on = !on\n  view:\n{body}\n"));
        assert!(exact_core_link::admit_ios(&plan, false).is_err(), "{body}");
    }
}

#[test]
fn appkit_admits_literal_user_select_none_on_unselectable_nodes() {
    for body in [
        "    column user-select=\"none\":\n      text \"Chrome\"",
        "    button press=toggle user-select=\"none\":\n      text \"Press\"",
        "    button press=toggle:\n      text \"Press\" user-select=\"none\"",
        "    text \"Open\" href=\"/open\" user-select=\"none\"",
        "    text \"Read\" tabindex=0 user-select=\"none\"",
    ] {
        let plan = compile(&format!("component App:\n  state on = true\n  action toggle():\n    on = !on\n  view:\n{body}\n"));
        let report = exact_core_link::DYNAMIC.admit_appkit(&plan).unwrap();
        assert!(
            !report.missing.contains_key("value.style.user_select"),
            "{body}: {:?}",
            report.missing
        );
        exact_core_link::emit_appkit(&plan, false, false, true, false).unwrap();
        assert!(!exact_core_plan::uses_text_selection(&plan), "{body}");
    }
    for body in [
        "    input aria-label=\"Field\" user-select=\"none\"",
        "    column user-select=(on ? \"none\" : \"text\"):\n      text \"Hello\"",
        "    column user-select=\"text\":\n      text \"Hello\"",
        "    button press=toggle:\n      text \"Press\" user-select=\"text\"",
    ] {
        let plan = compile(&format!("component App:\n  state on = true\n  action toggle():\n    on = !on\n  view:\n{body}\n"));
        assert!(
            exact_core_link::emit_appkit(&plan, false, false, true, false).is_err(),
            "{body}"
        );
    }
}
