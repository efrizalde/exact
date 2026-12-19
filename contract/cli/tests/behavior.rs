//! The captured corpus observations and typed refusals (LLP 1177 §3).
//! Kept separate from CLI integration tests so the gate can run them alone.

#[path = "support/core_runner.rs"]
pub(crate) mod exact_runner;

#[path = "it/corpus.rs"]
mod corpus;

#[path = "it/rejects.rs"]
mod rejects;

#[path = "read_after_write.rs"]
mod read_after_write;

#[path = "control_names.rs"]
mod control_names;

#[path = "behavior/conditional_attribute_selection.rs"]
mod conditional_attribute_selection;

#[path = "../../tests/account.rs"]
mod account;

#[path = "behavior/action_bodies.rs"]
mod action_bodies;

#[path = "behavior/duo_lab.rs"]
mod duo_lab;

#[test]
fn watch_buttons_can_disable_reset_at_zero() {
    let source = include_str!("../../../host/trials/watchos/Counter.contract");
    let counter = contract_syntax::parse(source).unwrap();
    contract::watch::check(&counter).unwrap();
}

#[test]
fn conditional_description_uses_the_runner_region_links() {
    use exact_engine_api::{Engine, Viewport};
    let plan = contract::compile(
        r#"component App:
  state shown = true
  view:
    view font-size=16:
      view height=8
      if shown:
        dl:
          dt:
            text "Day"
          dd:
            text "24 h"
      view height=8
"#,
    )
    .unwrap();
    let viewport = Viewport {
        width: 200.,
        height: 100.,
        font: 16.,
    };
    let mut engine = exact_runner::from_plan_viewport(plan, 1, viewport).unwrap();
    engine.open("/").unwrap();
    let scene = engine.take_revision().unwrap().unwrap();
    let list = scene.nodes.iter().find(|n| n.children_count == 2).unwrap();
    let detail = scene.children[list.children_offset as usize + 1];
    let row = scene.nodes.iter().find(|n| n.node == detail).unwrap();
    assert_eq!((list.y, row.x, row.width), (24., 40., 160.));
}

#[path = "it/app_json.rs"]
mod app_json;

#[test]
fn notification_targets_admit_only_bound_operations() {
    let path = std::path::Path::new("tests/fixtures/standard_modules/reminders.contract");
    let mut admitted = Vec::new();
    for (imports, action) in [
        (
            "scheduleLocal",
            r#"  action notify:
    scheduleLocal(id="note", title="Review note")"#,
        ),
        (
            "PushSubscription, subscribePush",
            "  mutation registered as shape PushSubscription
  action notify:
    send registered = subscribePush()",
        ),
        (
            "unsubscribePush",
            "  action notify:
    unsubscribePush()",
        ),
    ] {
        let source = format!(
            r#"use {imports} from "@exact/notifications"
component App:
{action}
  view:
    button "Notify" press=notify
"#
        );
        let (plan, map) = contract::compile_path_source_mapped(path, &source).unwrap();
        for target in ["web", "windows", "macos", "linux"] {
            match contract::check_plan_target(&plan, target, Some(&map), path) {
                Ok(()) => admitted.push((target, imports)),
                Err(errors) => {
                    assert_eq!(errors.len(), 1, "{errors:?}");
                    let error = &errors[0];
                    assert_eq!(error.id, "contract-module-target-unsupported");
                    assert!(error.message.contains(target), "{error}");
                    if target == "web" {
                        assert!(error.message.contains("Remote push"), "{error}");
                        assert!(error.message.contains("scheduleLocal"), "{error}");
                    }
                }
            }
        }
    }
    assert_eq!(admitted, [("web", "scheduleLocal")]);
}

#[test]
fn the_scene_runner_needs_a_presenter_for_computed_outlines() {
    let plan = contract::compile(
        r#"component App:
  state quiet = true
  action toggle:
    quiet = !quiet
  view:
    column:
      input aria-label="Title" testId="title" outline-style=(quiet ? "none" : none)
      button "Toggle" press=toggle testId="toggle"
"#,
    )
    .unwrap();
    let viewport = exact_engine_api::Viewport {
        width: 200.,
        height: 100.,
        font: 16.,
    };
    let error = exact_runner::from_plan_viewport(plan, 1, viewport)
        .err()
        .unwrap();
    assert!(error.contains("value.style.outline_style"), "{error}");
}
