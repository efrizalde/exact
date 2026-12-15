use super::captured_inputs::CapturedInputs;
use std::path::PathBuf;

pub(super) fn uses_share(plan: &exact_plan::Plan) -> bool {
    exact_core_plan::any_command(plan, |name, _| name == "share")
}

pub(super) fn link_replacement(
    plan: &exact_plan::Plan,
    reloadable: bool,
    sources: &mut Vec<PathBuf>,
) {
    if reloadable || exact_core_plan::any_command(plan, |name, _| name == "setRangeText") {
        sources.push(crate::root().join("apple/swift/TextReplacement.swift"));
        sources.push(crate::root().join("apple/swift/ReplaceText.swift"));
    }
}

pub(super) fn uses_open_url(plan: &exact_plan::Plan) -> bool {
    exact_core_plan::any_command(plan, |name, n| name == "openURL" && n == 1)
}

/// The admission key and reason when UIKit cannot run the sharing or URL commands `plan`
/// issues. The build, `exact check ios` and the resident preflight refuse alike.
pub(crate) fn command_refusal(
    plan: &exact_plan::Plan,
    canvas: bool,
    origin: bool,
) -> Option<(&'static str, &'static str)> {
    if exact_core_plan::any_command(plan, |name, n| name == "openURL" && n == 2) {
        return Some((
            "command.openURL.reply",
            "UIKit cannot report whether openURL(url, id) opened; call openURL(url)",
        ));
    }
    if !canvas && !origin {
        None
    } else if exact_core_plan::any_command(plan, |name, _| name == "setRangeText") {
        Some((
            "command.setRangeText",
            "setRangeText requires the captured UIKit session",
        ))
    } else if uses_share(plan) {
        Some((
            "command.share",
            "Sharing requires the captured UIKit session",
        ))
    } else {
        uses_open_url(plan).then_some((
            "command.openURL",
            "openURL requires the captured UIKit session",
        ))
    }
}

pub(super) fn emit_drain(
    inputs: Option<CapturedInputs>,
    sources: &mut Vec<PathBuf>,
    header: &mut String,
    swift: &mut String,
) {
    // The image companion shares its first member with the captured session.
    let root = crate::root();
    let base = inputs.map_or("exact_session_", CapturedInputs::prefix);
    sources.push(root.join("apple/swift/FieldCommands.swift"));
    *header += &format!(
                "uint32_t {base}take_host_commands(void *, void *, void (*)(void *, uint32_t, uint32_t));\n\
                 uint32_t {base}acknowledge_host_commands(void *, const ExactSceneAcknowledgement *, void *, void (*)(void *, uint32_t, uint32_t));\n"
            );
    *swift += &format!(
        "let takeFieldCommands = {base}take_host_commands\n\
                 let acknowledgeFieldCommands = {base}acknowledge_host_commands\n"
    );
}

#[derive(Default)]
pub(super) struct Commands {
    pub field_drain: bool,
    pub share: bool,
    pub reveal: bool,
    pub scheme: bool,
    pub open_url: bool,
}

pub(super) fn emit(
    inputs: Option<CapturedInputs>,
    commands: Commands,
    sources: &mut Vec<PathBuf>,
    header: &mut String,
    swift: &mut String,
) {
    if !commands.field_drain
        && (commands.share || commands.reveal || commands.scheme || commands.open_url)
    {
        emit_drain(inputs, sources, header, swift);
    }
    if commands.scheme {
        swift.push_str(
            r#"extension SessionView {
  func applyWindowScheme(_ argument: UInt32) {
    if let style = UIUserInterfaceStyle(rawValue: Int(argument)),
      let window, window.overrideUserInterfaceStyle != style
    {
      window.overrideUserInterfaceStyle = style
    }
  }
}
"#,
        );
    }
    if commands.open_url {
        sources.push(crate::root().join("apple/swift/OpenURL.swift"));
    }
    if commands.share {
        sources.push(crate::root().join("apple/swift/ShareRequest.swift"));
        sources.push(crate::root().join("apple/swift/Share.swift"));
    }
    if commands.reveal {
        sources.push(crate::root().join("apple/swift/Reveal.swift"));
    }
}

#[test]
fn a_share_without_a_field_selects_one_acknowledged_command_drain() {
    let plan = contract::compile(
        r#"component App:
  action send:
    share(text="Hello")
  task ready mount:
    after(100, send)
  view:
    text "Share"
"#,
    )
    .unwrap();
    assert!(uses_share(&plan));
    let inputs = CapturedInputs::for_plan(&plan, true, false, false, false).unwrap();
    assert!(inputs.shown);
    for field_drain in [true, false] {
        let (mut header, mut registry, mut sources) = (String::new(), String::new(), Vec::new());
        if field_drain {
            emit_drain(Some(inputs), &mut sources, &mut header, &mut registry);
        }
        emit(
            Some(inputs),
            Commands {
                field_drain,
                share: true,
                reveal: true,
                scheme: true,
                open_url: true,
            },
            &mut sources,
            &mut header,
            &mut registry,
        );
        for name in [
            "FieldCommands.swift",
            "ShareRequest.swift",
            "Share.swift",
            "Reveal.swift",
            "OpenURL.swift",
        ] {
            assert_eq!(
                sources.iter().filter(|path| path.ends_with(name)).count(),
                1
            );
        }
        for name in ["take_host_commands", "acknowledge_host_commands"] {
            assert_eq!(header.matches(name).count(), 1);
            assert_eq!(registry.matches(name).count(), 1);
        }
        assert_eq!(registry.matches("func applyWindowScheme(").count(), 1);
        assert!(!sources.iter().any(|path| path.ends_with("Field.swift")));
    }
}

#[test]
fn a_reveal_without_fields_or_sharing_selects_the_session_drain() {
    let (mut header, mut registry, mut sources) = (String::new(), String::new(), Vec::new());
    emit(
        None,
        Commands {
            reveal: true,
            ..Default::default()
        },
        &mut sources,
        &mut header,
        &mut registry,
    );
    assert!(!registry.contains("applyWindowScheme"));
    assert_eq!(sources.len(), 2);
    assert!(sources.iter().any(|p| p.ends_with("Reveal.swift")));
    assert!(sources.iter().any(|p| p.ends_with("FieldCommands.swift")));
    assert!(header.contains("exact_session_take_host_commands"));
    assert!(registry.contains("exact_session_acknowledge_host_commands"));
}

#[cfg(test)]
#[path = "open_url_tests.rs"]
mod open_url_tests;

#[test]
fn range_text_selects_the_apple_editor_and_ordered_drain_only_on_apple() {
    use exact_core_plan::AdmissionHost;
    for arguments in [
        r#""note", "a""#,
        r#""note", "b", 1, 3"#,
        r#""note", "", 0, 2, "end""#,
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state draft = "text"
  action edit(value: string):
    draft = value
  action replace:
    setRangeText({arguments})
  view:
    column:
      textarea id="note" aria-label="Note" value=draft input=edit
      button "Replace" press=replace
"#
        ))
        .unwrap();
        for host in [
            AdmissionHost::AppKit,
            AdmissionHost::UIKit,
            AdmissionHost::Portable,
            AdmissionHost::AndroidCanvas,
        ] {
            let result = exact_core_link::DYNAMIC
                .admit_on(host, &plan, |_, _| {})
                .unwrap();
            assert_eq!(
                result.missing.contains_key("command.setRangeText"),
                !matches!(host, AdmissionHost::AppKit | AdmissionHost::UIKit),
                "{:?}",
                result.missing
            );
        }
        for (canvas, origin) in [(true, false), (false, true)] {
            assert_eq!(
                command_refusal(&plan, canvas, origin).unwrap().0,
                "command.setRangeText"
            );
        }
        let mut sources = Vec::new();
        link_replacement(&plan, false, &mut sources);
        assert!(sources.iter().any(|p| p.ends_with("ReplaceText.swift")));
        assert!(exact_core_link::plan_uses_field_commands(&plan));
        assert!(exact_core_link::plan_uses_host_commands(&plan));
    }
}
