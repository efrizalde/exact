use super::*;
use crate::failure_tests::{Host, Op};

fn window(command: &str) -> Host {
    window_with_role(command, "")
}

fn window_with_role(command: &str, role: &str) -> Host {
    let plan = contract::compile(&format!(
        r#"component App:
  state changed = false
  action run:
    {command}
  view:
    column:
      button id="trigger" press=run testId="trigger":
        text "Open"
      row id="anchor" width=80 height=38 testId="anchor"
      row id="inert" inert=true width=80 height=38 testId="inert"
      column id="choices" popover="auto" testId="choices":
        text "Item"
      button id="shared" testId="first":
        text "First"
      button id="shared" testId="second":
        text "Second"
      dialog id="sheet" {role} testId="sheet":
        text "Sheet"
      text (changed ? "changed" : "unchanged")
"#
    ))
    .unwrap();
    let mut host = Host::new(&plan);
    assert!(host.engine.select_dialog_commands().unwrap());
    host.apply(&Op::Open("/"));
    let result = host.apply(&Op::Present);
    assert!(result.starts_with("taken"), "{result}");
    host
}

#[test]
fn popover_order_and_identity_survive_an_effect_only_revision() {
    let mut host = window(
        r#"showPopover("choices", source="trigger")
    hidePopover("choices")
    hidePopover("choices")
    showPopover("choices")"#,
    );
    let target = host.node("choices");
    let source = host.node("trigger");
    let result = host.apply(&Op::Press("trigger"));
    let revision = host.engine.take_revision().unwrap().expect(&result);
    let h = revision.header;
    assert_eq!((h.whole, h.tables), (0, 0));
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    let commands = host.engine.acknowledge_dialogs(ack).unwrap();
    assert_eq!(
        commands.iter().map(|c| c.action).collect::<Vec<_>>(),
        [DialogAction::Show, DialogAction::Hide, DialogAction::Show]
    );
    for (i, command) in commands.iter().enumerate() {
        assert_eq!(command.target, target);
        let mount = command.popover.unwrap();
        assert_eq!(
            mount.generation,
            host.scene.item(target).unwrap().node.generation
        );
        assert_eq!(
            mount.source,
            (i == 0).then_some((source, host.scene.item(source).unwrap().node.generation))
        );
    }
    assert!(host.engine.acknowledge_dialogs(ack).unwrap().is_empty());
    assert!(host.engine.take_revision().unwrap().is_none());
}

#[test]
fn popover_bad_targets_refuse_the_whole_turn() {
    for command in [
        r#"showPopover("sheet")"#,
        r#"hidePopover("trigger")"#,
        r#"showPopover("missing")"#,
        r#"showPopover("choices", source="missing")"#,
        r#"showPopover("choices", source="choices")"#,
        r#"showModal("choices")"#,
    ] {
        let mut host = window(&format!("changed = true\n    {command}"));
        let result = host.apply(&Op::Press("trigger"));
        assert!(result.contains("CommitRefused"), "{command}: {result}");
        assert!(host.engine.take_revision().unwrap().is_none());
    }
}

#[test]
fn matching_visibility_needs_no_revision() {
    for (command, open) in [
        (r#"hidePopover("choices")"#, false),
        (r#"showPopover("choices")"#, true),
    ] {
        let mut host = window(command);
        if open {
            let node = host.node("choices");
            host.engine.set_presented_dialogs(&[node]);
        }
        host.apply(&Op::Press("trigger"));
        assert!(host.engine.take_revision().unwrap().is_none());
    }
}

#[test]
fn an_explicit_source_uses_the_first_mounted_carrier() {
    let mut host = window(r#"showPopover("choices", source="shared")"#);
    let first = host.node("first");
    host.apply(&Op::Press("trigger"));
    let h = host.engine.take_revision().unwrap().unwrap().header;
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    let commands = host.engine.acknowledge_dialogs(ack).unwrap();
    assert_eq!(commands[0].popover.unwrap().source.unwrap().0, first);
}

#[test]
fn closing_a_sheet_allows_its_popover_to_reopen_in_the_same_action() {
    for (sheet_first, expected) in [
        (true, vec![DialogAction::Close, DialogAction::Show]),
        (false, vec![DialogAction::Close]),
    ] {
        let mut host = window(
            r#"close("sheet")
    showPopover("choices")
    showPopover("choices")"#,
        );
        let sheet = host.node("sheet");
        let popover = host.node("choices");
        let stack = if sheet_first {
            [sheet, popover]
        } else {
            [popover, sheet]
        };
        host.engine.set_presented_dialogs(&stack);
        host.apply(&Op::Press("trigger"));
        let h = host.engine.take_revision().unwrap().unwrap().header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        let commands = host.engine.acknowledge_dialogs(ack).unwrap();
        assert_eq!(
            commands.iter().map(|c| c.action).collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn a_named_layout_box_supplies_the_source_mount_without_a_view() {
    let mut host = window(r#"showPopover("choices", source="anchor")"#);
    let anchor = host.node("anchor");
    let node = host.scene.item(anchor).unwrap().node;
    assert!(node.width > 0. && node.height > 0.);
    assert_eq!(
        host.scene.tier(anchor, exact_scene::Host::Appkit),
        Some(exact_scene::Tier::Nothing)
    );
    host.apply(&Op::Press("trigger"));
    let h = host.engine.take_revision().unwrap().unwrap().header;
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    let commands = host.engine.acknowledge_dialogs(ack).unwrap();
    assert_eq!(
        commands[0].popover.unwrap().source,
        Some((anchor, node.generation))
    );
}

fn check_role_change(role: &str, before: u32, after: u32, last: &str, expected: DialogAction) {
    use DialogAction::{Close, Show, ShowModal};
    let mut host = window_with_role(
        &format!(
            r#"changed = true
    showModal("sheet")
    showPopover("choices")
    close("sheet")
    {last}("choices")"#
        ),
        role,
    );
    let sheet = host.node("sheet");
    let popover = host.node("choices");
    let kind =
        |scene: &exact_scene::Snapshot| scene.row::<exact_scene::Dialog>(sheet).unwrap().0.kind;
    assert_eq!(kind(&host.scene), before);
    let result = host.apply(&Op::Press("trigger"));
    let revision = host.engine.take_revision().unwrap().expect(&result);
    host.scene.apply(&revision).unwrap();
    assert_eq!(kind(&host.scene), after);
    let h = revision.header;
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    let commands = host.engine.acknowledge_dialogs(ack).unwrap();
    assert_eq!(
        commands
            .iter()
            .map(|c| (c.target, c.action))
            .collect::<Vec<_>>(),
        [
            (sheet, ShowModal),
            (popover, Show),
            (sheet, Close),
            (popover, expected)
        ]
    );
}

#[test]
fn changing_a_sheet_to_an_alert_preserves_the_popover_hide() {
    check_role_change(
        r#"role=(changed ? "alertdialog" : "dialog")"#,
        1,
        0,
        "hidePopover",
        DialogAction::Hide,
    );
}

#[test]
fn changing_an_alert_to_a_sheet_allows_the_popover_to_reopen() {
    check_role_change(
        r#"role=(changed ? "dialog" : "alertdialog")"#,
        0,
        1,
        "showPopover",
        DialogAction::Show,
    );
}

#[test]
fn a_new_editor_anchors_a_popover_and_receives_its_edit_in_one_revision() {
    let plan = contract::compile(
        r#"component App:
  state visible = false
  state draft = "Note"
  action show:
    visible = true
    setRangeText("editor", "!")
    showPopover("choices", source="editor")
  view:
    column:
      button "Show" press=show testId="show"
      if visible:
        textarea id="editor" testId="editor" bind=draft aria-label="Note"
        column id="choices" popover="auto" testId="choices":
          text "Item"
"#,
    )
    .unwrap();
    let mut host = Host::new(&plan);
    assert!(host.engine.select_dialog_commands().unwrap());
    host.apply(&Op::Open("/"));
    host.apply(&Op::Present);
    host.apply(&Op::Press("show"));
    assert!(host.apply(&Op::Take).starts_with("taken"));
    let ack = host.last.unwrap();
    let target = host.node("choices");
    let editor = host.node("editor");
    let generation = |node| host.scene.item(node).unwrap().node.generation;
    assert_eq!(
        host.engine.acknowledge_dialogs(ack).unwrap(),
        [DialogCommand {
            target,
            action: DialogAction::Show,
            popover: Some(PopoverTarget {
                generation: generation(target),
                source: Some((editor, generation(editor))),
            }),
        }]
    );
    assert!(matches!(
        host.engine.take_acknowledged_host_commands(ack).as_slice(),
        [HostCommand::ReplaceText(node, edit)] if *node == editor && edit.text == "!"
    ));
}

#[test]
fn a_window_show_survives_an_anchor_the_host_may_refuse() {
    for (name, inert) in [("inert", true), ("anchor", false)] {
        let mut host = window(&format!(
            r#"showPopover("choices", source="{name}")
    showPopover("choices")"#
        ));
        let source = host.node(name);
        assert_eq!(host.scene.inert(source), inert);
        host.apply(&Op::Press("trigger"));
        let h = host.engine.take_revision().unwrap().unwrap().header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        let commands = host.engine.acknowledge_dialogs(ack).unwrap();
        let anchor = (source, host.scene.item(source).unwrap().node.generation);
        assert_eq!(
            commands
                .iter()
                .map(|c| c.popover.unwrap().source)
                .collect::<Vec<_>>(),
            [Some(anchor), None]
        );
    }
}
