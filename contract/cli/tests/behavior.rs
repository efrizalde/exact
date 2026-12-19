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
