use super::SwiftHooks;
use std::fmt::Write;

pub(super) const TEXT_INPUT_HINTS: &str = r#"  func applyTextInputHints(_ id: UInt32, _ input: TextInputView) -> Bool {
    guard let snapshot, let r: ExactSceneFieldHints = snapshot.row(id, .fieldhints) else { return false }
    let value = stringBytes { count in exact_snapshot_side_text(snapshot.raw, SceneTable.fieldhints.rawValue, UInt64(id), count) }
    let colour = r.coloured != 0 ? packedControlColour(r.light, r.dark) : nil
    input.textInputSetPlaceholder(value, colour: colour)
    var keyboard = field_keyboard(r.keyboard)
    var correction: UITextAutocorrectionType = r.correction_off != 0 ? .no : .default
    if let field = input as? UITextField { searchKeyboardDefaults(field, &keyboard, &correction) }
    return input.textInputApplyTraits(
      field_capitalization(r.capitalization),
      r.keyboard == 1 ? UIView(frame: .zero) : nil, keyboard,
      field_returnkey(r.returnkey), fieldContent(r.content),
      correction, r.spelling_off != 0 ? .no : .default,
      r.secure != 0)
  }
"#;

pub fn standalone_search_hooks(padded_fields: bool) -> String {
    let hooks = SwiftHooks {
        field: true,
        search_field: true,
        padded_fields,
        alerts: true,
        ..SwiftHooks::default()
    };
    let mut out = format!("import UIKit\nextension SessionView {{\n{TEXT_INPUT_HINTS}}}\n");
    hooks.emit_control_hooks(&mut out);
    out
}

impl SwiftHooks {
    pub(super) fn emit_control_hooks(&self, out: &mut String) {
        if !self.radio_segments {
            out.push_str(
                r#"struct RadioGroups {
  @inline(__always) func dispose() {}
}
"#,
            );
        } else if self.scroll_touch {
            out.push_str("extension RadioSegments: SceneTapTarget {}\n");
        }
        if self.select_control {
            let deliver = if self.captured_shown || self.canvas_field_events {
                "guard let shown = snapshot.shown(target) else { return }; var t = shown.target; var queued = false; let ok = Array(value.utf8).withUnsafeBufferPointer { exact_session_text(session, &t, shown.authority.raw, $0.baseAddress, $0.count, &queued) }; if !ok { refuse(sessionError()) }; if queued { runPosted(shown: true) }"
            } else {
                "var t = target; let ok = Array(value.utf8).withUnsafeBufferPointer { exact_session_text(session, &t, $0.baseAddress, $0.count) }; if !ok { refuse(sessionError()) }; runPosted()"
            };
            let _ = writeln!(
                out,
                "@MainActor @inline(__always) func resetRecycledSelectHook(_ view: SessionView, _ child: UIView) {{ view.resetRecycledSelect(child) }}\n                 extension SessionView {{ func deliverSelectValue(_ id: UInt32, _ value: String) {{ guard let session, let snapshot, let n = snapshot.node(id), !snapshot.inert(n.node), n.flags & SceneFlag.disabled == 0 else {{ return }}; let target = ExactSceneTarget(revision: snapshot.header.revision, node: n.node, generation: n.generation); {deliver} }} }}"
            );
        }
        enum Face {
            View,
            Control,
            Picker,
        }
        use Face::*;
        let system = Some("type: .system");
        let controls = [
            (self.images, "image", "ImageView", None, View),
            (self.vectors, "svg", "VectorView", None, View),
            (self.button, "button", "Button", system, View),
            (self.slider, "range", "Slider", None, Control),
            (self.select_control, "select", "Select", system, Control),
            (self.switch_control, "switch", "Switch", Some(""), Control),
            (self.file_picker, "file", "FilePicker", None, Picker),
            (self.date_picker.day, "date", "DatePicker", None, Picker),
            (self.date_picker.time, "time", "TimePicker", None, Picker),
        ];
        let mut types = String::new();
        let mut factories = String::new();
        let mut faces = String::new();
        let mut pickers = Vec::new();
        for (enabled, kind, class, args, face) in controls {
            if !enabled {
                continue;
            }
            let case = format!("  case SceneKind.{kind}.rawValue:");
            let _ = writeln!(types, "{case} return Scene{class}.self");
            if let Some(args) = args {
                let _ = writeln!(
                    factories,
                    "  if type == Scene{class}.self {{
    let control = Scene{class}({args})
    control.host = view
    return control
  }}"
                );
            }
            match face {
                Picker => {
                    let _ = writeln!(
                        faces,
                        "{case} (view.views[id] as? Scene{class})?.apply(view, id)"
                    );
                    pickers.push(format!("child is Scene{class}"));
                }
                Control => {
                    let _ = writeln!(faces, "{case} view.sync{class}Face(id)");
                }
                View => {}
            }
        }
        if self.field {
            types.push_str("  case SceneKind.field.rawValue:\n");
            out.push_str("@MainActor func installEditor(_ view: SessionView, _ child: UIView) {\n  if let field = child as? UITextField { view.installField(field) }\n");
            if self.textarea {
                let area = if self.growing_textarea {
                    "GrowingTextArea"
                } else {
                    "SceneTextArea"
                };
                let _ = writeln!(
                    types,
                    "    if node.flags & SceneFlag.fieldMultiline != 0 {{ return {area}.self }}"
                );
                out.push_str(
                    "  if let area = child as? SceneTextArea { view.installTextArea(area) }\n",
                );
            }
            out.push_str("}\n");
            if self.search_field {
                if self.alerts {
                    types.push_str("    if view.adoptedPromptFields.contains(node.node), let prompt = view.views[node.node] { return type(of: prompt) }\n");
                }
                if !self.padded_fields {
                    out.push_str("extension SessionView { typealias PlatformSearchField = UISearchTextField }\n");
                }
                types.push_str("    return singleLineFieldType(view, node)\n");
            } else {
                types.push_str("    return (view.views[node.node] as? UITextField).map { Swift.type(of: $0) } ?? SessionView.PlatformTextField.self\n");
            }
        }
        if !types.is_empty() {
            let _ = writeln!(out, "@MainActor func selectedViewType(_ view: SessionView, _ node: ExactSceneNode) -> UIView.Type? {{
  switch node.kind {{
{types}  default: return nil
  }}
}}");
        }
        if !factories.is_empty() {
            let _ = writeln!(out, "@MainActor func makeControlView(_ view: SessionView, _ type: UIView.Type) -> UIView? {{
{factories}  return nil
}}");
        }
        if !faces.is_empty() {
            let _ = writeln!(out, "@MainActor func applyControlFace(_ view: SessionView, _ id: UInt32, _ kind: UInt32) {{
  switch kind {{
{faces}  default: break
  }}
}}");
        }
        if pickers.is_empty() {
            return;
        }
        let picker = pickers.join(" || ");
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
