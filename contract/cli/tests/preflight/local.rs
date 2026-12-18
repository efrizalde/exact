use super::*;

const TWO: &str = r#"use read as left, meter-view as left-meter from "local/one"
use read as right, meter-view as right-meter from "local/two"

component App:
  action sample:
    left(label="L")
    right(label="R")
  action accepted(value: string):
    sample()
  view:
    column:
      left-meter label="L" changed=accepted height=60
      right-meter label="R" changed=accepted height=60
      button "Sample" press=sample
"#;

fn meters() -> App {
    let app = App::new();
    app.manifest(&json!({"app":{"id":"example.meters","name":"Meters"},
        "packages":["local/one","local/two"]}));
    for slug in ["one", "two"] {
        let dir = format!("modules/{slug}");
        std::fs::create_dir_all(app.0.join(&dir).join("web")).unwrap();
        app.write(&format!("{dir}/web/index.mjs"), "export function read() {}");
        app.write(
            &format!("{dir}/module.contract"),
            "module:\n  async read(label: string) -> unit\n  view meter-view:\n    prop label: string\n    event changed(value: string)\n",
        );
    }
    app.write("app.contract", TWO);
    app
}

#[test]
fn local_contract_calls_and_views_bind_to_their_own_packages() {
    let app = meters();
    app.run(PREFLIGHT, 0);
    app.run(BUILD, 0);
    let plan = exact_plan::Plan::decode(&std::fs::read(app.0.join("app.plan")).unwrap()).unwrap();
    assert_eq!(plan.modules.len(), 2);
    assert_eq!(plan.views.len(), 2);
    let [effect] = plan.mutations.as_slice() else {
        panic!("expected one private effect receiver")
    };
    assert_eq!(effect.mode, exact_plan::MutationMode::Parallel);
    assert_eq!(
        plan.actions
            .iter()
            .filter(|a| plan.str(a.name) == "sample")
            .flat_map(|a| exact_plan::bytecode::instructions(plan.code(a.body)))
            .flatten()
            .filter(|i| i.op == exact_plan::Opcode::Send)
            .count(),
        2
    );
    for slug in ["one", "two"] {
        let id = format!("local/{slug}");
        let row = plan
            .modules
            .iter()
            .find(|m| plan.str(m.package) == id)
            .unwrap();
        assert_eq!(plan.str(row.extension), id);
        assert_eq!(plan.str(row.declared), "read");
        let view = plan
            .views
            .iter()
            .find(|v| plan.str(v.package) == id)
            .unwrap();
        assert_eq!(plan.str(view.extension), id);
        assert_eq!(plan.str(view.tag), format!("local-s3-{slug}-meter-view"));
    }
    for wrong in [
        TWO.replace("label=\"L\"", "label=3"),
        TWO.replace("height=60", "extra=true"),
        TWO.replace("value: string", "value: number"),
        TWO.replace("left-meter label=", "meter-view label="),
        TWO.replace("right-meter", "left-meter"),
        TWO.replace("local/one", "local/../one"),
        TWO.replace("local/one", "local/one/subpath"),
    ] {
        app.write("app.contract", &wrong);
        app.run(BUILD, 1);
    }
}

#[test]
fn local_typescript_imports_select_both_calls_and_refuse_unknown_names() {
    let app = meters();
    app.write(
        "app.contract",
        "component App:\n  view:\n    text \"Two\"\n",
    );
    let imports =
        "import {read as left} from 'local/one'; import {read as right} from 'local/two';";
    app.write("app.ts", imports);
    app.run(PREFLIGHT, 0);
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), true).unwrap();
    assert_eq!(plan.modules.len(), 2);
    assert!(plan.views.is_empty());
    assert_eq!(
        plan.package_extensions().into_keys().collect::<Vec<_>>(),
        ["local/one", "local/two"]
    );
    for wrong in [
        imports.replace("read as left", "absent as left"),
        imports.replace("local/one", "local/../one"),
    ] {
        app.write("app.ts", &wrong);
        app.run(PREFLIGHT, 1);
    }
}

#[test]
fn local_sources_and_view_events_share_a_type_without_linking_its_provider() {
    let app = meters();
    app.write(
        "modules/one/module.contract",
        "type Code = {\n  value: string,\n}\nmodule:\n  async read() -> Code\n",
    );
    std::fs::remove_file(app.0.join("modules/one/web/index.mjs")).unwrap();
    app.write(
        "modules/two/module.contract",
        r#"use Code from "local/one"

module:
  stream scans: Code lossless(10)
  value ready: boolean
  view barcode-scanner:
    prop paused: boolean = false
    event scanned(code: Code)
"#,
    );
    app.write(
        "app.contract",
        r#"use Code from "local/one"
use scans as readings, ready, barcode-scanner from "local/two"
component App:
  resource last = readings() as shape Code
  resource active = ready() as shape bool
  state seen = ""
  action accept(code: Code):
    seen = code.value
  view:
    column:
      barcode-scanner scanned=accept height=240
      text seen
"#,
    );
    app.run(&["preflight", ".", "--json", "--target", "web"], 0);
    app.run(BUILD, 0);
    let plan = exact_plan::Plan::decode(&std::fs::read(app.0.join("app.plan")).unwrap()).unwrap();
    assert_eq!(plan.modules.len(), 2);
    assert_eq!(plan.views.len(), 1);
    assert_eq!(
        plan.package_extensions().into_keys().collect::<Vec<_>>(),
        ["local/two"]
    );
    for module in &plan.modules {
        assert!(!module.send);
        assert_eq!(module.live, plan.str(module.declared) == "scans");
        let sub: Value = serde_json::from_str(plan.str(module.substitute)).unwrap();
        if module.live {
            assert_eq!(sub["stream"], json!({"kind":"lossless", "capacity":10}));
        } else {
            assert_eq!(sub["publishedValue"], true);
        }
    }
    let errors = app.run(&["preflight", ".", "--json", "--target", "ios"], 1);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0]["name"], "local/two");
}

#[test]
fn local_view_events_take_their_payload_from_the_resolved_view() {
    let app = meters();
    let module = r#"type Sample = { value: number }
module:
  view meter-view:
    event ended(sample: Sample)
    event change(sample: Sample)
"#;
    app.write("modules/one/module.contract", module);
    let source = r#"use { meter-view as level-meter, Sample } from "local/one"
component App:
  state level = 0
  action accept(s: Sample):
    level = s.value
  action clear:
    level = 0
  action scale(factor: number):
    level = level * factor
  view:
    column:
      level-meter ended=accept change=accept height=60
      Meter(onEnd=accept)
      audio "https://example.com/a.mp3" ended=clear
      video "https://example.com/v.mp4" ended=clear
component Meter(onEnd: action(Sample)):
  view:
    level-meter ended=onEnd height=60
"#;
    let path = app.0.join("app.contract");
    let compile = |src: &str| contract::compile_path_source(&path, src);
    let plan = compile(source).unwrap();
    let mut events: Vec<_> = plan
        .handlers
        .iter()
        .filter_map(|h| plan.view_event_name(h))
        .collect();
    events.sort_unstable();
    assert_eq!(events, ["change", "ended", "ended"]);

    let hole = compile(&source.replace("ended=accept", "ended=?"))
        .err()
        .unwrap();
    let info = contract_types::HoleInfo::from_message(&hole.message).unwrap();
    assert_eq!(info.expected, "action(Sample)");
    assert_eq!(info.candidates, ["accept"]);
    let missing = source.replace("ended=accept", "ended=clear");
    assert_eq!(compile(&missing).err().unwrap().id, "lower-handler-arity");

    let media = source.replace("ended=clear", "ended=accept");
    let errors = contract::compile_path_source_all(&path, &media, false)
        .err()
        .unwrap();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors.iter().all(|e| e.id == "analyze-handler-arity"));

    for (wrong, id) in [
        (
            module.replace("ended(sample: Sample)", "ended()"),
            "lower-handler-arity",
        ),
        (
            module.replace("ended(sample: Sample)", "ended(sample: string)"),
            "lower-handler-type",
        ),
        (
            module.replace("event change(sample: Sample)", ""),
            "type-handler-payload",
        ),
    ] {
        app.write("modules/one/module.contract", &wrong);
        assert_eq!(compile(source).err().unwrap().id, id);
    }
}

#[test]
fn local_imports_require_roster_and_real_interface_despite_installed_namesake() {
    let app = meters();
    let shadow = app.0.join("node_modules/local");
    std::fs::create_dir_all(&shadow).unwrap();
    app.write(
        "node_modules/local/package.json",
        r#"{"name":"local","exports":{"./one":"./one.contract"}}"#,
    );
    app.write(
        "node_modules/local/one.contract",
        "type Code = {\n  value: string,\n}\n",
    );
    app.manifest(&json!({"app":{"id":"example.meters","name":"Meters"}}));
    app.write(
        "app.contract",
        "use Code from \"local/one\"\ncomponent App:\n  view:\n    text \"Sample\"\n",
    );
    let errors = app.run(PREFLIGHT, 1);
    assert_eq!(errors[0]["id"], "contract-use-local", "{errors:?}");
    app.manifest(&json!({"app":{"id":"example.meters","name":"Meters"},"packages":["local/one"]}));
    std::fs::remove_file(app.0.join("modules/one/module.contract")).unwrap();
    let errors = app.run(PREFLIGHT, 1);
    assert_eq!(errors[0]["id"], "contract-use-local", "{errors:?}");
}

#[test]
fn local_call_and_view_each_require_their_slice_grants_even_on_saved_plans() {
    let app = meters();
    app.write("modules/one/module.contract", "module:\n  requires media.camera\n  async read() -> string\n  view meter-view:\n    prop paused: boolean = false\n");
    for source in [
        "use read from \"local/one\"\ncomponent App:\n  mutation result as shape string\n  action sample:\n    send result = read()\n  view:\n    button \"Read\" press=sample\n",
        "use meter-view as camera-view from \"local/one\"\ncomponent App:\n  view:\n    camera-view height=90\n",
    ] {
        app.write("app.contract", source);
        let mut manifest = json!({"app":{"id":"example.meter","name":"Meter"},"packages":["local/one"]});
        app.manifest(&manifest);
        let errors = app.run(PREFLIGHT, 1);
        assert!(errors.iter().any(|e| e["id"] == "manifest-grant-missing" && e["name"] == "media.camera"), "{errors:?}");
        manifest["grants"] = json!(["media.camera"]);
        app.manifest(&manifest);
        app.run(BUILD, 0);
        let path = app.0.join("app.plan");
        let bytes = std::fs::read(&path).unwrap();
        let plan = exact_plan::Plan::decode(&bytes).unwrap();
        assert_eq!(contract::reached_module_slices(&plan), [("local/one".into(), "core".into())]);
        let replay = || contract::admit_saved_web_plan(&plan, &bytes, &path, &app.0, None, &[]);
        replay().unwrap();
        manifest["grants"] = json!([]);
        app.manifest(&manifest);
        let errors = replay().err().unwrap();
        assert!(errors.iter().any(|e| e.id == "manifest-grant-missing"), "{errors:?}");
    }
}

#[test]
fn local_type_only_ts_imports_do_not_select_a_provider() {
    let app = meters();
    app.write(
        "app.contract",
        "component App:\n  view:\n    text \"Type\"\n",
    );
    app.write(
        "modules/one/module.contract",
        "type Code = {\n  value: string,\n}\nmodule:\n  async read() -> Code\n",
    );
    std::fs::remove_file(app.0.join("modules/one/web/index.mjs")).unwrap();
    for ts in [
        "import type {Code} from 'local/one';",
        "export {type Code as Reading} from 'local/one';",
    ] {
        let source = format!("{ts}\nimport {{read}} from 'local/two';\n");
        app.write("app.ts", &source);
        app.run(&["preflight", ".", "--json", "--target", "web"], 0);
        let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), true).unwrap();
        assert_eq!(
            plan.package_extensions().into_keys().collect::<Vec<_>>(),
            ["local/two"]
        );
        app.write("app.ts", &source.replace("Code", "Missing"));
        let errors = app.run(PREFLIGHT, 1);
        assert!(
            errors.iter().any(|e| e["message"]
                .as_str()
                .is_some_and(|text| text.contains("Missing"))),
            "{errors:?}"
        );
    }
}

#[test]
fn local_view_scope_excludes_generated_names_and_requires_explicit_legacy_disambiguation() {
    let app = meters();
    app.manifest(&json!({"app":{"id":"example.meter","name":"Meter"},"packages":["local/one"],"modules":["meter-view"]}));
    let source = "use meter-view as local-meter from \"local/one\"\ncomponent App:\n  view:\n    column:\n      meter-view height=60\n      local-meter label=\"A\" height=60\n";
    app.write("app.contract", source);
    app.run(BUILD, 0);
    app.write(
        "app.contract",
        &source.replace("local-meter label=", "local-s3-one-meter-view label="),
    );
    app.run(BUILD, 1);
    app.write(
        "app.contract",
        &source
            .replace("local-meter", "meter-view")
            .replace(" as meter-view", ""),
    );
    app.run(BUILD, 1);
}

#[test]
fn local_view_command_needs_one_matching_mount_and_a_typed_payload() {
    let app = meters();
    app.write(
        "modules/one/module.contract",
        "module:\n  view camera-view:\n    command focus(scale: number) once\n",
    );
    app.manifest(&json!({"app":{"id":"example.camera","name":"Camera"},"packages":["local/one"]}));
    let source = r#"use camera-view as scanner-view from "local/one"
component App:
  action aim:
    scanner-view.focus(target="camera", scale=2)
  view:
    column:
      scanner-view id="camera" height=90
      button "Aim" press=aim
"#;
    app.write("app.contract", source);
    app.run(BUILD, 0);
    let plan = exact_plan::Plan::decode(&std::fs::read(app.0.join("app.plan")).unwrap()).unwrap();
    let [module] = plan.modules.as_slice() else {
        panic!("expected one command")
    };
    assert_eq!(plan.str(module.declared), "camera-view.focus");
    assert_eq!(plan.str(module.package), "local/one");
    assert!(plan.strings.iter().any(|s| s == "@exact:id"));
    let sub: Value = serde_json::from_str(plan.str(module.substitute)).unwrap();
    assert_eq!(
        sub["viewCommand"],
        json!({"tag":"local-s3-one-camera-view","command":"focus","replay":"once"})
    );
    assert_eq!(sub["compiledEffect"], true);
    for wrong in [
        source.replace("scale=2", "scale=\"two\""),
        source.replace("target=\"camera\"", "target=\"absent\""),
        source.replace("scanner-view.focus", "scanner-view.missing"),
        source.replace(
            "height=90",
            "height=90\n      scanner-view id=\"camera\" height=90",
        ),
    ] {
        app.write("app.contract", &wrong);
        app.run(BUILD, 1);
    }
}

#[test]
fn local_unreached_packages_do_not_need_providers_and_names_still_validate() {
    let app = meters();
    app.write(
        "app.contract",
        "component App:\n  view:\n    text \"Hello\"\n",
    );
    app.manifest(&json!({"app":{"id":"example.meter","name":"Meter"},"packages":["local/unused"]}));
    app.run(&["preflight", ".", "--json", "--target", "web"], 0);
    app.manifest(
        &json!({"app":{"id":"example.meter","name":"Meter"},"packages":["local/../unused"]}),
    );
    app.run(PREFLIGHT, 1);
}

#[test]
fn local_link_ahead_selects_all_members_without_calls_or_javascript() {
    let app = meters();
    app.write(
        "app.contract",
        "component App:\n  view:\n    text \"Hello\"\n",
    );
    app.write(
        "modules/one/module.contract",
        r#"module:
  requires media.camera
  async read(value: string) -> string
  stream samples: number lossless(5)
  value ready: boolean
  view meter-view:
    command focus(scale: number) once
"#,
    );
    app.write(
        "modules/two/module.contract",
        "module:\n  view meter-view:\n    prop paused: boolean = true\n",
    );
    let mut manifest = json!({"app":{"id":"example.meter","name":"Meter"},"packages":["local/one","local/two","local/unused"],"link":["markdown","local/one","local/two"],"grants":["media.camera"]});
    app.manifest(&manifest);
    let path = app.0.join("app.plan");
    let build = || {
        app.run(BUILD, 0);
        exact_plan::Plan::decode(&std::fs::read(&path).unwrap()).unwrap()
    };
    app.run(&["preflight", ".", "--json", "--target", "web"], 0);
    let plan = build();
    assert_eq!(
        plan.package_extensions().into_keys().collect::<Vec<_>>(),
        ["local/one", "local/two"]
    );
    assert_eq!(plan.views.len(), 2);
    assert_ne!(plan.views[0].tag, plan.views[1].tag);
    let mut exports = plan
        .modules
        .iter()
        .map(|m| plan.str(m.declared))
        .collect::<Vec<_>>();
    exports.sort();
    assert_eq!(exports, ["meter-view.focus", "read", "ready", "samples"]);
    assert!(plan
        .sources
        .iter()
        .all(|s| plan.module_named(plan.str(s.name)).is_some()));
    assert!(plan.resources.is_empty() && plan.mutations.is_empty());
    let replay = |p: &exact_plan::Plan| {
        contract::admit_saved_web_plan(p, &p.encode(), &path, &app.0, None, &[])
    };
    replay(&plan).unwrap();
    let errors = app.run(&["preflight", ".", "--json", "--target", "ios"], 1);
    assert_eq!(
        errors
            .iter()
            .filter(|e| e["id"] == "contract-module-target-unsupported")
            .count(),
        2,
        "{errors:?}"
    );
    manifest["grants"] = json!([]);
    app.manifest(&manifest);
    let errors = app.run(PREFLIGHT, 1);
    assert!(
        errors
            .iter()
            .any(|e| e["id"] == "manifest-grant-missing" && e["name"] == "media.camera"),
        "{errors:?}"
    );
    assert!(replay(&plan).is_err());
    manifest["link"] = json!(["markdown"]);
    manifest["grants"] = json!(["media.camera"]);
    app.manifest(&manifest);
    assert!(replay(&plan).is_err(), "obsolete link roots");
    let empty = build();
    assert!(empty.package_extensions().is_empty());
    manifest["link"] = json!(["local/two"]);
    app.manifest(&manifest);
    assert!(replay(&empty).is_err());
    for bad in ["local/unlisted", "local/../one", "local/unused", "unknown"] {
        manifest["link"] = json!([bad]);
        app.manifest(&manifest);
        app.run(PREFLIGHT, 1);
    }
}

#[test]
fn android_permission_approval_names_are_unique_and_literal() {
    let app = meters();
    let mut manifest = json!({"app":{"id":"example.meter","name":"Meter"},"packages":["local/one","local/two"],"android":{"permissions":["android.permission.CAMERA"]}});
    app.manifest(&manifest);
    app.run(PREFLIGHT, 0);
    for invalid in [
        json!(["android.permission.*"]),
        json!(["a.b", "a.b"]),
        json!("android.permission.CAMERA"),
    ] {
        manifest["android"]["permissions"] = invalid;
        app.manifest(&manifest);
        let errors = app.run(PREFLIGHT, 1);
        assert!(
            errors.iter().any(|e| e["pointer"]
                .as_str()
                .is_some_and(|p| p.starts_with("/android/permissions"))),
            "{errors:?}"
        );
    }
}
