use super::SwiftHooks;
use std::fmt::Write;

impl SwiftHooks {
    pub(super) fn emit_textarea_type(&self, out: &mut String) {
        let class = if self.growing_textarea {
            "GrowingTextArea"
        } else {
            "SceneTextArea"
        };
        let class = if self.markdown {
            let _ = writeln!(out, "typealias MarkdownTextAreaBase = {class}");
            "MarkdownTextArea"
        } else {
            class
        };
        let _ = writeln!(out, "@MainActor @inline(__always) func textAreaViewType(_ view: SessionView) -> UIView.Type? {{ {class}.self }}");
    }

    pub(super) fn emit_control_hooks(&self, out: &mut String) {
        if self.select_control {
            let deliver = if self.captured_shown || self.canvas_field_events {
                "guard let shown = snapshot.shown(target) else { return }; var t = shown.target; var queued = false; let ok = Array(value.utf8).withUnsafeBufferPointer { exact_session_text(session, &t, shown.authority.raw, $0.baseAddress, $0.count, &queued) }; if !ok { refuse(sessionError()) }; if queued { runPosted(shown: true) }"
            } else {
                "var t = target; let ok = Array(value.utf8).withUnsafeBufferPointer { exact_session_text(session, &t, $0.baseAddress, $0.count) }; if !ok { refuse(sessionError()) }; runPosted()"
            };
            let _ = writeln!(
                out,
                "@MainActor @inline(__always) func selectViewType(_ view: SessionView) -> UIView.Type? {{ SceneSelect.self }}\n                 @MainActor @inline(__always) func makeSelectViewHook(_ view: SessionView, _ type: UIView.Type) -> UIView? {{ guard type == SceneSelect.self else {{ return nil }}; let s = SceneSelect(type: .system); s.host = view; return s }}\n                 @MainActor @inline(__always) func selectFaceHook(_ view: SessionView, _ id: UInt32) {{ view.syncSelectFace(id) }}\n                 @MainActor @inline(__always) func resetRecycledSelectHook(_ view: SessionView, _ child: UIView) {{ view.resetRecycledSelect(child) }}\n                 extension SessionView {{ func deliverSelectValue(_ id: UInt32, _ value: String) {{ guard let session, let snapshot, let n = snapshot.node(id), !snapshot.inert(n.node), n.flags & SceneFlag.disabled == 0 else {{ return }}; let target = ExactSceneTarget(revision: snapshot.header.revision, node: n.node, generation: n.generation); {deliver} }} }}"
            );
        }
        if self.file_picker {
            out.push_str(
                "@MainActor @inline(__always) func filePickerType(_ view: SessionView) -> UIView.Type? { SceneFilePicker.self }\n\
                 @MainActor @inline(__always) func filePickerFace(_ view: SessionView, _ id: UInt32) { (view.views[id] as? SceneFilePicker)?.apply(view, id) }\n",
            );
        }
        if self.date_picker {
            out.push_str(
                "@MainActor @inline(__always) func datePickerType(_ view: SessionView) -> UIView.Type? { SceneDatePicker.self }\n\
                 @MainActor @inline(__always) func datePickerFace(_ view: SessionView, _ id: UInt32) { view.syncDatePicker(id) }\n",
            );
        }
        let picker = match (self.date_picker, self.file_picker) {
            (true, true) => "child is SceneDatePicker || child is SceneFilePicker",
            (true, false) => "child is SceneDatePicker",
            (false, true) => "child is SceneFilePicker",
            _ => return,
        };
        let _ = writeln!(out, "@MainActor @inline(__always) func isSystemPicker(_ view: SessionView, _ child: UIView) -> Bool {{ {picker} }}");
    }
}

#[test]
fn only_content_sizing_selects_the_growing_editor() {
    for enabled in [false, true] {
        let mut hooks = String::new();
        SwiftHooks {
            field: true,
            textarea: true,
            growing_textarea: enabled,
            ..SwiftHooks::default()
        }
        .emit(&mut hooks);
        assert_eq!(hooks.contains("GrowingTextArea.self"), enabled);
    }
}

pub(crate) fn textarea_modes(
    plan: &exact_plan::Plan,
    field: bool,
    reloadable: bool,
) -> (bool, bool, bool) {
    let area = field && (reloadable || crate::selection::textarea(plan));
    let growing = area && (reloadable || crate::selection::growing_textarea(plan));
    let markdown = area && (reloadable || crate::selection::markdown_editor(plan));
    (area, growing, markdown)
}

pub(crate) fn link_textareas(
    growing: bool,
    markdown: bool,
    sources: &mut Vec<std::path::PathBuf>,
    header: &mut String,
) {
    if growing {
        sources.push(crate::root().join("apple/swift/GrowingTextArea.swift"));
    }
    if markdown {
        sources.push(crate::root().join("apple/swift/MarkdownMenu.swift"));
        header.push_str(include_str!("../../../include/Markdown.h"));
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
        let (area, growing, selected) = textarea_modes(&plan, true, false);
        assert_eq!((area, growing, selected), (true, false, expected));
        assert_eq!(textarea_modes(&plan, true, true), (true, true, true));
        let (mut sources, mut header) = (Vec::new(), String::new());
        link_textareas(true, selected, &mut sources, &mut header);
        let linked = |name: &str| sources.iter().any(|p| p.ends_with(name));
        let mut hooks = String::new();
        SwiftHooks {
            field: true,
            textarea: true,
            growing_textarea: true,
            markdown: selected,
            ..SwiftHooks::default()
        }
        .emit(&mut hooks);
        assert_eq!(hooks.contains("MarkdownTextArea.self"), expected);
        assert_eq!(
            hooks.contains("typealias MarkdownTextAreaBase = GrowingTextArea"),
            expected
        );
        assert!(linked("GrowingTextArea.swift"));
        assert_eq!(linked("MarkdownMenu.swift"), expected);
        assert_eq!(header.contains("exact_mac_markdown("), expected);
    }
}
