use super::captured_inputs::CapturedInputs;
use exact_core_plan::any_command;
use std::path::PathBuf;

pub(super) fn uses_share(plan: &exact_plan::Plan) -> bool {
    any_command(plan, |name, _| name == "share")
}

pub(super) fn uses_open_url(plan: &exact_plan::Plan) -> bool {
    any_command(plan, |name, n| name == "openURL" && n == 1)
}

/// The build, iOS check and resident preflight share the limits of each session.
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
    if crate::selection::scroll_drag_start(plan) {
        return Some((
            "handlers.event.scrolldragstart",
            "scrolldragstart requires the captured UIKit session",
        ));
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

#[cfg(test)]
#[path = "open_url_tests.rs"]
mod open_url_tests;

#[cfg(test)]
#[path = "command_tests.rs"]
mod command_tests;
