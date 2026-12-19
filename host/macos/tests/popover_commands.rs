use exact_macos::{
    build::{emit_links, select_for_plan},
    MacosAppConfig,
};

const APP: &str = include_str!("menus/popover_commands.contract");

#[test]
fn appkit_selects_popover_commands_on_both_session_owners() {
    let plan = contract::compile(APP).unwrap();
    assert!(exact_core_plan::dialog_commands_required(&plan));
    let app = tempfile::tempdir().unwrap();
    exact_macos::admit_plan(&plan, app.path(), false).unwrap();
    let mut config = MacosAppConfig::defaults_for("Popover");
    for worker in [false, true] {
        config.worker_engine = worker;
        let selected = select_for_plan(&plan, &config, true);
        assert_eq!(selected.worker_engine, worker);
        assert!(selected.dialog_commands && selected.dialogs && selected.native_hints);
        assert!(selected.toggle_events);
        let (header, _) = emit_links(&selected);
        assert!(header.contains(if worker {
            "exact_worker_take_window_updates"
        } else {
            "acknowledge_dialogs"
        }));
        exact_core_link::emit_appkit(
            &plan,
            selected.archive_plan.images,
            selected.archive_plan.tier2,
            selected.native_hints,
            selected.scene_admission,
        )
        .unwrap();
    }
    assert!(exact_core_link::admit_ios(&plan, false).is_err());
}

#[test]
fn invoker_toggle_and_imperative_delivery_link_independently() {
    let app = tempfile::tempdir().unwrap();
    for (command, event) in [
        ("", " toggle=changed"),
        ("showPopover(\"menu\")", ""),
        ("hidePopover(\"menu\")", ""),
    ] {
        let source = format!(
            r#"component App:
  state count = 0
  action changed:
    count = count + 1
    {command}
  view:
    column:
      button popovertarget="menu" press=changed:
        text "Open"
      column id="menu" popover="auto"{event}:
        text `${{count}}`
"#
        );
        let plan = contract::compile(&source).unwrap();
        exact_macos::admit_plan(&plan, app.path(), false).unwrap();
        let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("Popover"), true);
        assert!(selected.dialogs);
        assert_eq!(selected.dialog_commands, !command.is_empty());
        assert_eq!(selected.toggle_events, !event.is_empty());
    }
}
