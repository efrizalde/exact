use super::diagnostics::{diagnostics, App};
use serde_json::{json, Value};
use std::fs;

#[test]
fn detailed_map_keeps_each_slot_fill_in_its_callers_branch() {
    let app = App::new("map-detail");
    app.write(
        "app.contract",
        r#"component App:
  state active = true
  state size = 16
  view:
    column:
      if active:
        Card():
          Label()
          h2 "Title" font-size=24
      else:
        Card():
          Label()
          text "Other" font-size=size
      text "Plain"

component Card:
  slot
  view:
    row:
      text "Caption"
      children

component Label:
  view:
    text "Label"
"#,
    );
    let build = |flag| {
        let result = app.run(&["app.contract", "--json", flag, "-o", "app.plan"]);
        assert!(diagnostics(&result, 0).is_empty());
        let read = |file| fs::read(app.0.join(file)).unwrap();
        let map: Value = serde_json::from_slice(&read("app.plan.map.json")).unwrap();
        (map, [read("app.plan"), read("app.plan.admission.json")])
    };
    let (plain, outputs) = build("--map");
    let (map, detailed) = build("--map-detail");
    assert_eq!(outputs, detailed);
    assert!(plain["nodes"][0].get("tag").is_none());
    assert_eq!(plain["walk_steps"], map["walk_steps"]);
    let nodes = &map["nodes"];
    assert_eq!(nodes[0]["tag"], "column");
    assert_eq!(nodes[0].get("parent"), Some(&Value::Null));
    assert_eq!(nodes[1]["tag"], "h2");
    assert_eq!(nodes[1]["props"]["accessibilityRole"], "heading");
    assert_eq!(nodes[1]["props"]["accessibilityHeadingLevel"], 2.0);
    assert_eq!(nodes[1]["styles"]["font_size"], 24.0);
    assert_eq!(nodes[2]["styles"]["font_size"], json!({"computed": true}));
    assert!(nodes[3]["styles"].get("font_size").is_none());
    assert_eq!(nodes[5]["parent"], 4);
    let slot = &map["component_slots"][0];
    assert_eq!(slot["parent"], 4);
    let calls = map["component_uses"].as_array().unwrap();
    let at = |line: u32| calls.iter().find(|c| c["line"] == line).unwrap();
    for (branch, line) in [7, 11].into_iter().enumerate() {
        let call = at(line);
        assert_eq!(call["body"], nodes[4]["arm"]);
        let label = at(line + 1);
        assert_eq!(label["arm"], call["slot_arm"]);
        assert_eq!(label["body"], nodes[6]["arm"]);
        assert_eq!(call["body"], slot["body"]);
        assert_eq!(call["slot_arm"], nodes[branch + 1]["arm"]);
        let arm = &map["arms"][call["arm"].as_u64().unwrap() as usize];
        assert_eq!(arm["parent"], 0);
        assert_eq!(arm["index"], branch);
    }
}

#[test]
fn map_cli_writes_a_matching_pair_and_preserves_it_on_compile_failure() {
    let app = App::new("map-cli");
    app.write("app.contract", "component App\n  view\n    text \"hi\"\n");
    let result = app.run(&["--map", "app.contract", "--json", "-o", "out.plan"]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"[]\n");
    assert!(result.stderr.is_empty());
    let plan = fs::read(app.0.join("out.plan")).unwrap();
    let map = fs::read(app.0.join("out.plan.map.json")).unwrap();
    let json: Value = serde_json::from_slice(&map).unwrap();
    assert_eq!(json["digest"], contract::plan_digest(&plan));
    app.write("app.contract", "component App\n  view\n    text missing\n");
    assert_eq!(
        app.run(&["app.contract", "--map", "-o", "out.plan"])
            .status
            .code(),
        Some(1)
    );
    assert_eq!(fs::read(app.0.join("out.plan")).unwrap(), plan);
    assert_eq!(fs::read(app.0.join("out.plan.map.json")).unwrap(), map);
    for args in [
        vec!["app.contract", "--map"],
        vec!["app.contract", "--map-detail"],
        vec!["app.contract", "--map-detail", "--map", "-o", "out.plan"],
        vec!["app.contract", "--map", "--map", "-o", "out.plan"],
    ] {
        assert_eq!(app.run(&args).status.code(), Some(2));
    }
    assert_no_temporary_files(&app);
}

#[test]
fn map_write_failure_is_named_and_does_not_replace_the_previous_plan() {
    let app = App::new("map-output-error");
    app.write("app.contract", "component App\n  view\n    text \"new\"\n");
    app.write("out.plan", "previous bytes");
    fs::create_dir(app.0.join("out.plan.map.json")).unwrap();
    let output = app.run(&["app.contract", "--json", "--map", "-o", "out.plan"]);
    let errors = diagnostics(&output, 1);
    assert_eq!(errors[0]["id"], "contract-output-write");
    assert_eq!(errors[0]["file"], "out.plan.map.json");
    assert_eq!(fs::read(app.0.join("out.plan")).unwrap(), b"previous bytes");
    assert_no_temporary_files(&app);
}

fn assert_no_temporary_files(app: &App) {
    for entry in fs::read_dir(&app.0).unwrap() {
        assert!(!entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".tmp"));
    }
}
