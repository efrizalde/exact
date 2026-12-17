use super::captured_inputs::CapturedInputs;
use exact_core_plan::any_command;
use std::path::PathBuf;

pub(super) fn uses_share(plan: &exact_plan::Plan) -> bool {
    any_command(plan, |name, _| name == "share")
}

pub(super) fn uses_open_url(plan: &exact_plan::Plan) -> bool {
    any_command(plan, |name, n| name == "openURL" && n == 1)
}

/// The admission key and reason when UIKit cannot run the host commands `plan`
/// issues. The build, `exact check ios` and the resident preflight refuse alike.
pub(crate) fn command_refusal(
    plan: &exact_plan::Plan,
    canvas: bool,
    origin: bool,
) -> Option<(&'static str, &'static str)> {
    if any_command(plan, |name, n| name == "openURL" && n == 2) {
        return Some((
            "command.openURL.reply",
            "UIKit cannot report whether openURL(url, id) opened; call openURL(url)",
        ));
    }
    if !canvas && !origin {
        return None;
    }
    let editors = editor_commands(plan, false);
    if editors.select_text {
        Some((
            "command.selectText",
            "selectText requires the captured UIKit session",
        ))
    } else if editors.replace_text {
        Some((
            "command.setRangeText",
            "setRangeText requires the captured UIKit session",
        ))
    } else if editors.selection_range {
        Some((
            "command.setSelectionRange",
            "setSelectionRange requires the captured UIKit session",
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
    pub select_text: bool,
    pub replace_text: bool,
    pub selection_range: bool,
    pub share: bool,
    pub reveal: bool,
    pub scheme: bool,
    pub open_url: bool,
}

pub(super) fn editor_commands(plan: &exact_plan::Plan, reloadable: bool) -> Commands {
    Commands {
        select_text: reloadable || any_command(plan, |name, _| name == "selectText"),
        replace_text: reloadable || any_command(plan, |name, _| name == "setRangeText"),
        selection_range: reloadable
            || any_command(plan, |name, n| name == "setSelectionRange" && n == 3),
        ..Commands::default()
    }
}

pub(super) fn emit(
    inputs: Option<CapturedInputs>,
    commands: Commands,
    sources: &mut Vec<PathBuf>,
    header: &mut String,
    swift: &mut String,
) {
    if commands.field_drain && commands.replace_text {
        sources.push(crate::root().join("apple/selection/TextReplacement.swift"));
        sources.push(crate::root().join("apple/swift/ReplaceText.swift"));
    }
    if commands.field_drain && commands.select_text {
        sources.push(crate::root().join("apple/swift/SelectEditorText.swift"));
    }
    if commands.field_drain && commands.selection_range {
        sources.push(crate::root().join("apple/swift/FieldRangeUIKit.swift"));
    }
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
                ..Default::default()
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

#[cfg(test)]
#[path = "editor_command_tests.rs"]
mod editor_command_tests;
