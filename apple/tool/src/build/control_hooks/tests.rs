use super::*;

fn emit(growing_textarea: bool, markdown: bool) -> String {
    let mut hooks = String::new();
    SwiftHooks {
        field: true,
        textarea: true,
        growing_textarea,
        markdown,
        ..SwiftHooks::default()
    }
    .emit(&mut hooks);
    hooks
}

#[test]
fn only_content_sizing_selects_the_growing_editor() {
    for enabled in [false, true] {
        let hooks = emit(enabled, false);
        assert_eq!(hooks.contains("GrowingTextArea.self"), enabled);
    }
}

#[test]
fn markdown_menu_links_only_for_source_editors() {
    for (props, expected) in [
        ("", false),
        (r#" markup="none""#, false),
        (r#" markup="markdown""#, true),
        (r#" markup=(styled ? "markdown" : "none")"#, true),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  state styled = true\n  view\n    textarea aria-label=\"Body\"{props}\n"
        ))
        .unwrap();
        let textarea = crate::selection::textarea(&plan);
        let selected = markdown_source(&plan, textarea, false);
        assert!(markdown_source(&plan, textarea, true));
        assert!(!markdown_source(&plan, false, true));
        let (mut sources, mut header) = (Vec::new(), String::new());
        link_markdown(selected, &mut sources, &mut header);
        for (growing, base) in [(false, "SceneTextArea"), (true, "GrowingTextArea")] {
            let hooks = emit(growing, selected);
            assert_eq!(hooks.contains("MarkdownTextArea.self"), expected);
            let alias =
                format!("typealias MarkdownTextAreaBase = {base}\n@MainActor func installEditor");
            assert_eq!(hooks.contains(&alias), expected);
        }
        let menu = sources.iter().any(|p| p.ends_with("MarkdownMenu.swift"));
        assert_eq!(menu, expected);
        assert_eq!(header.contains("exact_mac_markdown("), expected);
    }
}
