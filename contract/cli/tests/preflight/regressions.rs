use super::*;

#[test]
fn ios_refuses_launch_modules_before_selecting_a_host() {
    let app = App::new();
    app.write(
        "app.contract",
        "component App:\n  view:\n    text \"Hello\"\n",
    );
    let mut manifest = json!({
        "app": {"id": "example.launch", "name": "Launch"},
        "launch": ["catalog", "observe"],
        "moduleConfig": {"observe": {
            "projectId": "11111111-1111-4111-8111-111111111111",
            "endpoint": "http://127.0.0.1:58963", "dispatchInDebug": true,
            "sampleRate": 1, "redact": true
        }}
    });
    app.manifest(&manifest);
    let errors = contract::preflight(&app.0, Some("ios")).unwrap_err();
    assert_eq!(errors.len(), 2, "{errors:?}");
    for (index, name) in ["catalog", "observe"].into_iter().enumerate() {
        let error = &errors[index];
        assert_eq!(error.code, "contract-module-target-unsupported");
        assert_eq!(error.file, app.0.join("app.json"));
        assert_eq!(error.pointer, format!("/launch/{index}"));
        assert_eq!(error.name.as_deref(), Some(name));
        assert!(error
            .remedy
            .contains(&format!("Remove `{name}` from `launch`")));
        assert!(!error.remedy.contains("127.0.0.1"));
    }
    contract::preflight(&app.0, Some("macos")).unwrap();

    let path = app.0.join("app.contract");
    manifest["launch"] = json!(["observe"]);
    app.manifest(&manifest);
    let errors = contract::compile_path_ported_for_target(&path, "ios")
        .err()
        .unwrap();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].message.contains("/launch/0") && errors[0].message.contains("observe"));

    manifest["launch"] = json!([]);
    app.manifest(&manifest);
    contract::compile_path_ported_for_target(&path, "ios").unwrap();
}

#[test]
fn manifest_patterns_accept_activity_labels_and_filter_protocol_urls() {
    let root = contract::root::sdk_root();
    let caltrain = contract::Manifest::read_diagnostics(&root.join("apps/caltrain")).unwrap();
    assert!(caltrain
        .live_activities()
        .unwrap()
        .iter()
        .any(|entry| { entry.title.is_some() && entry.description.is_some() }));

    let app = App::new();
    let mut manifest = json!({"app": {"id": "example.protocol", "name": "Protocol"},
        "protocol_handlers": [{"protocol": "web+example", "url": "/open?u=%s"}]});
    app.manifest(&manifest);
    contract::Manifest::read_diagnostics(&app.0).unwrap();
    for field in ["title", "description"] {
        let mut invalid = caltrain.json.clone();
        invalid["live_activities"][0][field] = json!("invalid\u{0085}");
        app.manifest(&invalid);
        let errors = contract::Manifest::read_diagnostics(&app.0).err().unwrap();
        assert!(
            errors.iter().any(|error| error.code == "manifest-value"
                && error.pointer == format!("/live_activities/0/{field}")),
            "{errors:?}"
        );
    }
    for forbidden in ['#', '\u{2028}', '\u{2029}'] {
        manifest["protocol_handlers"][0]["url"] = json!(format!("/open?u=%s{forbidden}"));
        app.manifest(&manifest);
        let errors = contract::Manifest::read_diagnostics(&app.0).err().unwrap();
        assert!(
            errors.iter().any(|error| error.code == "manifest-value"
                && error.pointer == "/protocol_handlers/0/url"),
            "{errors:?}"
        );
    }
}

#[test]
fn alternate_build_entry_admits_its_sibling_data_module() {
    let app = App::new();
    app.write(
        "preview.contract",
        "component Preview\n  view\n    text \"Preview\"\n",
    );
    app.write("app.ts", "import { readText } from '@exact/clipboard';\n");
    let mut manifest = json!({"app": {"id": "example.preview", "name": "Preview"},
        "packages": ["@exact/clipboard"]});
    app.manifest(&manifest);
    let args = ["build", "preview.contract", "--json"];
    let errors = app.run(&args, 1);
    assert!(
        errors
            .iter()
            .any(|error| error["code"] == "manifest-grant-missing"
                && error["name"] == "clipboard.read"),
        "{errors:?}"
    );
    manifest["grants"] = json!(["clipboard.read"]);
    app.manifest(&manifest);
    let admitted = contract::compile_path_for_build(
        &app.0.join("preview.contract"),
        Default::default(),
        Some("web"),
    )
    .unwrap();
    let plan = admitted.compiled.0.unwrap().0;
    assert!(plan
        .modules
        .iter()
        .any(|row| plan.str(row.declared) == "readText"));
}

#[test]
fn typescript_import_types_do_not_require_a_runtime_package() {
    let app = App::new();
    app.write(
        "app.contract",
        "component App\n  view\n    text \"Hello\"\n",
    );
    app.manifest(&json!({"app": {"id": "example.types", "name": "Types"}}));
    app.write(
        "app.ts",
        r#"
type Clipboard = typeof import("@exact/clipboard")
interface Reader { found: Promise<import("@exact/clipboard").ReadResult> }
declare function accept(read: import("@exact/clipboard").ReadResult): void
const value = null as import("@exact/clipboard").ReadResult
"#,
    );
    assert!(app.run(PREFLIGHT, 0).is_empty());
    app.write(
        "app.ts",
        r#"const value = typeof import("@exact/clipboard")"#,
    );
    let errors = app.run(PREFLIGHT, 1);
    assert!(
        errors
            .iter()
            .any(|error| error["code"] == "manifest-package-unlisted"),
        "{errors:?}"
    );
}

#[cfg(unix)]
#[test]
fn saved_calls_recover_interface_and_legacy_grants_from_the_plan() {
    for (name, policy) in [
        (
            "takePhoto",
            json!({"operations": [{"name": "takePhoto", "grants": [
                {"kind": "capability", "name": "device.camera"}
            ]}]}),
        ),
        ("readCamera", json!({})),
    ] {
        let app = App::new();
        let mut declaration = json!({
            "kind": "interface", "name": "@exact/camera",
            "names": [{"send": name, "answers": null}]
        });
        if name == "readCamera" {
            declaration["names"][0]["grants"] = json!({"*": "device.camera"});
        }
        declaration
            .as_object_mut()
            .unwrap()
            .extend(policy.as_object().unwrap().clone());
        workspace_package(&app, "@exact/camera", &declaration);
        app.write(
            "app.contract",
            &RECORD
                .replace("startAudioRecording", name)
                .replace("@exact/media", "@exact/camera"),
        );
        let mut manifest = json!({"app": {"id": "example.saved", "name": "Saved"},
            "packages": ["@exact/camera"], "grants": ["device.camera"]});
        app.manifest(&manifest);
        app.run(BUILD, 0);
        let path = app.0.join("app.plan");
        let bytes = std::fs::read(&path).unwrap();
        let plan = exact_plan::Plan::decode(&bytes).unwrap();
        assert!(plan
            .modules
            .iter()
            .any(|row| plan.str(row.declared) == name));
        let sidecar = contract::package_admission_path(&path);
        let mut record: Value = serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
        assert_eq!(record["packages"][0]["operations"], json!([name]));
        record["packages"][0]["operations"] = json!([]);
        std::fs::write(&sidecar, record.to_string()).unwrap();
        let replay = || contract::admit_saved_web_plan(&plan, &bytes, &path, &app.0, None, &[]);
        replay().unwrap();
        manifest["grants"] = json!([]);
        app.manifest(&manifest);
        let error = replay().err().unwrap();
        assert!(
            error
                .iter()
                .any(|e| e.id == "manifest-grant-missing" && e.message.contains("device.camera")),
            "{name}: {error:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn carried_watch_keeps_the_grant_of_its_implementation_owner() {
    let app = App::new();
    for (name, declaration) in [
        (
            "instrument",
            json!({"kind":"interface", "name":"instrument", "names": []}),
        ),
        (
            "instrument-web",
            json!({"kind":"implementation", "implements":"instrument@1.x",
            "targets":["web"], "names":[{"send":"calibrate","answers":null}],
            "operations":[{"name":"calibrate","grants":[{"kind":"capability","name":"device.camera"}]}]}),
        ),
    ] {
        std::fs::create_dir_all(app.0.join("node_modules").join(name)).unwrap();
        app.write(
            &format!("node_modules/{name}/package.json"),
            &json!({
                "name": name, "version": "1.0.0", "exports": "./exact.json"
            })
            .to_string(),
        );
        app.write(
            &format!("node_modules/{name}/exact.json"),
            &declaration.to_string(),
        );
    }
    app.write(
        "package.json",
        r#"{"dependencies":{"instrument":"1.0.0","instrument-web":"1.0.0"}}"#,
    );
    app.write(
        "app.contract",
        "component App\n  view\n    text \"Ready\"\n",
    );
    app.write(
        "watch.contract",
        &RECORD
            .replace("startAudioRecording", "calibrate")
            .replace("@exact/media", "instrument-web"),
    );
    let mut manifest = json!({"app":{"id":"example.watch","name":"Watch"}, "grants":["device.camera"],
        "packages":["instrument","instrument-web"],
        "implementations":{"instrument":{"web":"instrument-web"}},
        "watch":{"source":"watch.contract","component":"App"}});
    app.manifest(&manifest);
    app.run(BUILD, 0);
    app.run(
        &[
            "build",
            "app.contract",
            "--entry",
            "watch",
            "-o",
            "watch.plan",
            "--json",
        ],
        0,
    );
    let primary = app.0.join("app.plan");
    let bytes = std::fs::read(&primary).unwrap();
    let plan = exact_plan::Plan::decode(&bytes).unwrap();
    let watch = app.0.join("watch.plan");
    let sidecar = contract::package_admission_path(&watch);
    let mut record: Value = serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
    let row = record["packages"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["name"] == "instrument-web")
        .unwrap();
    assert_eq!(row["operations"], json!(["calibrate"]));
    row["operations"] = json!([]);
    std::fs::write(sidecar, record.to_string()).unwrap();
    let carried = [("watch".into(), watch)];
    let replay = || contract::admit_saved_web_plan(&plan, &bytes, &primary, &app.0, None, &carried);
    replay().unwrap();
    manifest["grants"] = json!([]);
    app.manifest(&manifest);
    let error = replay().err().unwrap();
    assert!(
        error
            .iter()
            .any(|e| e.id == "manifest-grant-missing" && e.message.contains("device.camera")),
        "{error:?}"
    );
}

#[test]
fn carried_event_and_route_sources_keep_their_grants() {
    for (name, source, grant) in [
        (
            "shutter",
            "use shutter from \"instrument-web\"\ncomponent Wrist\n  state fired = false\n  action opened\n    fired = true\n  view\n    column shutter=opened\n      text \"Ready\"\n",
            "device.camera",
        ),
        (
            "listPages",
            "use listPages from \"instrument-web\"\nroutes nav\n  home \"/\"\n  detail \"/detail/:id\" render=build pages=listPages()\ncomponent Wrist\n  view\n    text \"Ready\"\n",
            "camera.pages",
        ),
    ] {
        let app = App::new();
        for (package, declaration) in [
            ("instrument", json!({"kind":"interface","name":"instrument","names":[]})),
            ("instrument-web", json!({"kind":"implementation","implements":"instrument@1.x",
                "targets":["web"], "names":[
                    {"event":"shutter","on":"root","raised":"emit","hold":1},
                    {"source":"listPages","answers":"string[]"}
                ], "operations":[
                    {"name":"shutter","grants":[{"kind":"capability","name":"device.camera"}]},
                    {"name":"listPages","grants":[{"kind":"capability","name":"camera.pages"}]}
                ]})),
        ] {
            std::fs::create_dir_all(app.0.join("node_modules").join(package)).unwrap();
            app.write(&format!("node_modules/{package}/package.json"), &json!({
                "name":package,"version":"1.0.0","exports":"./exact.json"
            }).to_string());
            app.write(&format!("node_modules/{package}/exact.json"), &declaration.to_string());
        }
        app.write("package.json", r#"{"dependencies":{"instrument":"1.0.0","instrument-web":"1.0.0"}}"#);
        app.write("app.contract", "component App\n  view\n    text \"App\"\n");
        app.write("watch.contract", source);
        let mut manifest = json!({"app":{"id":"example.carried","name":"Carried"},
            "packages":["instrument","instrument-web"],"grants":[grant],
            "implementations":{"instrument":{"web":"instrument-web"}},
            "watch":{"source":"watch.contract","component":"Wrist"}});
        app.manifest(&manifest);
        app.run(BUILD, 0);
        app.run(&["build", "app.contract", "--entry", "watch", "-o", "watch.plan", "--json"], 0);
        let primary = app.0.join("app.plan");
        let bytes = std::fs::read(&primary).unwrap();
        let plan = exact_plan::Plan::decode(&bytes).unwrap();
        let watch = app.0.join("watch.plan");
        let sidecar = contract::package_admission_path(&watch);
        let mut record: Value = serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
        let row = record["packages"].as_array_mut().unwrap().iter_mut()
            .find(|row| row["name"] == "instrument-web").unwrap();
        assert_eq!(row["operations"], json!([name]));
        row["operations"] = json!([]);
        std::fs::write(&sidecar, record.to_string()).unwrap();
        let carried = [("watch".into(), watch)];
        let replay = || contract::admit_saved_web_plan(&plan, &bytes, &primary, &app.0, None, &carried);
        replay().unwrap();
        if name == "shutter" {
            let mut missing_provider = record.clone();
            let provider = missing_provider["packages"].as_array_mut().unwrap().iter_mut()
                .find(|row| row["name"] == "instrument-web").unwrap();
            assert_eq!(provider["events"], json!([["instrument", "shutter"]]));
            provider["events"] = json!([]);
            std::fs::write(&sidecar, missing_provider.to_string()).unwrap();
            assert!(replay().unwrap_err().iter().any(|e| e.message.contains("compiled provider")));
            std::fs::write(&sidecar, record.to_string()).unwrap();
        }
        manifest["grants"] = json!([]);
        app.manifest(&manifest);
        let errors = replay().unwrap_err();
        assert!(errors.iter().any(|e| e.id == "manifest-grant-missing" && e.message.contains(grant)), "{errors:?}");
    }
}

#[test]
fn a_host_command_does_not_reach_a_same_named_module_operation() {
    let app = App::new();
    std::fs::create_dir_all(app.0.join("node_modules/instrument")).unwrap();
    app.write(
        "node_modules/instrument/package.json",
        r#"{"name":"instrument","exports":"./exact.json"}"#,
    );
    app.write(
        "node_modules/instrument/exact.json",
        &json!({
            "kind":"interface","name":"instrument","names":[
                {"send":"prepare","answers":null},
                {"source":"share","answers":"string","grants":["camera.share"]}
            ]
        })
        .to_string(),
    );
    app.write("app.contract", "use prepare from \"instrument\"\ncomponent App\n  action go\n    prepare()\n    share(text=\"Greeting\")\n  view\n    button \"Share\" press=go\n");
    app.manifest(&json!({"app":{"id":"example.share","name":"Share"},"packages":["instrument"]}));
    app.run(BUILD, 0);
    let primary = app.0.join("app.plan");
    let bytes = std::fs::read(&primary).unwrap();
    let mut plan = exact_plan::Plan::decode(&bytes).unwrap();
    contract::admit_saved_web_plan(&plan, &bytes, &primary, &app.0, None, &[]).unwrap();
    let host_share = plan
        .actions
        .iter()
        .find_map(|action| {
            exact_plan::bytecode::instructions(plan.code(action.body))
                .flatten()
                .find_map(|instruction| {
                    if instruction.op != exact_plan::Opcode::Command {
                        return None;
                    }
                    let name = exact_plan::StrId(instruction.args[0] as u32);
                    (plan.str(name) == "share").then_some(name)
                })
        })
        .unwrap();
    let share = plan
        .modules
        .iter()
        .find(|row| plan.str(row.declared) == "share")
        .unwrap();
    // Keep the host instruction and the unread module signature, with the
    // same string ID for both names in the replay fixture.
    plan.sources[share.source.0 as usize].name = host_share;
    let bytes = plan.encode();
    let plan = exact_plan::Plan::decode(&bytes).unwrap();
    let sidecar = contract::package_admission_path(&primary);
    let mut record: Value = serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
    record["digest"] = contract::plan_digest(&bytes).into();
    std::fs::write(&sidecar, record.to_string()).unwrap();
    std::fs::write(&primary, &bytes).unwrap();
    contract::admit_saved_web_plan(&plan, &bytes, &primary, &app.0, None, &[]).unwrap();
}

#[cfg(unix)]
#[test]
fn preflight_accepts_a_hoisted_declared_dependency_inside_its_workspace() {
    let repo = App::new();
    let nested = repo.0.join("apps/demo");
    let package = repo.0.join("node_modules/camera");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::create_dir_all(&package).unwrap();
    repo.write(
        "package.json",
        r#"{"workspaces":["apps/*"],"dependencies":{"camera":"1.0.0"}}"#,
    );
    repo.write(
        "apps/demo/package.json",
        r#"{"name":"demo","dependencies":{"camera":"1.0.0"}}"#,
    );
    repo.write(
        "node_modules/camera/package.json",
        r#"{"name":"camera","exports":"./exact.json"}"#,
    );
    repo.write(
        "node_modules/camera/exact.json",
        r#"{"kind":"interface","name":"camera","names":[{"send":"readCamera","answers":null}]}"#,
    );
    repo.write(
        "apps/demo/app.contract",
        &RECORD
            .replace("startAudioRecording", "readCamera")
            .replace("@exact/media", "camera"),
    );
    repo.write(
        "apps/demo/app.json",
        r#"{"app":{"id":"example.demo","name":"Demo"},"packages":["camera"]}"#,
    );
    let preflight = || repo.run(&["preflight", "apps/demo", "--target", "web", "--json"], 0);
    assert!(preflight().is_empty());
    let path = nested.join("app.contract");
    let compiled =
        contract::compile_path_for_build(&path, Default::default(), Some("web")).unwrap();
    let plan = compiled.compiled.0.unwrap().0;
    assert!(plan
        .modules
        .iter()
        .any(|row| plan.str(row.declared) == "readCamera"));
    repo.write("apps/demo/package.json", r#"{"name":"demo"}"#);
    let errors = repo.run(&["preflight", "apps/demo", "--target", "web", "--json"], 1);
    assert!(
        errors.iter().any(|e| e["code"] == "contract-use-package"),
        "{errors:?}"
    );
    repo.write(
        "apps/demo/package.json",
        r#"{"name":"demo","dependencies":{"camera":"1.0.0"}}"#,
    );
    let outside = App::new();
    outside.write(
        "package.json",
        r#"{"name":"camera","exports":"./exact.json"}"#,
    );
    std::fs::rename(&package, repo.0.join("camera")).unwrap();
    std::os::unix::fs::symlink(&outside.0, package).unwrap();
    let errors = repo.run(&["preflight", "apps/demo", "--target", "web", "--json"], 1);
    assert!(
        errors
            .iter()
            .any(|e| e["code"] == "contract-use-package-outside"),
        "{errors:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_linked_entry_admits_the_publishers_data_module() {
    let app = App::new();
    std::fs::create_dir(app.0.join("ui")).unwrap();
    std::fs::rename(app.0.join("app.contract"), app.0.join("ui/main.contract")).unwrap();
    app.write(
        "ui/main.contract",
        "component App\n  view\n    text \"Ready\"\n",
    );
    std::os::unix::fs::symlink("ui/main.contract", app.0.join("app.contract")).unwrap();
    app.write("app.ts", "import { readText } from '@exact/clipboard';\n");
    let mut manifest =
        json!({"app":{"id":"example.link","name":"Link"}, "packages":["@exact/clipboard"]});
    app.manifest(&manifest);
    for args in [PREFLIGHT, BUILD] {
        let errors = app.run(args, 1);
        assert!(
            errors
                .iter()
                .any(|e| e["code"] == "manifest-grant-missing" && e["name"] == "clipboard.read"),
            "{errors:?}"
        );
    }
    manifest["grants"] = json!(["clipboard.read"]);
    app.manifest(&manifest);
    let compiled = contract::compile_path_for_build(
        &app.0.join("app.contract"),
        Default::default(),
        Some("web"),
    )
    .unwrap();
    let plan = compiled.compiled.0.unwrap().0;
    assert!(plan
        .modules
        .iter()
        .any(|row| plan.str(row.declared) == "readText"));
}

#[cfg(unix)]
#[test]
fn web_preflight_requires_an_env_mapping_without_resolving_its_value() {
    let app = App::new();
    workspace_package(
        &app,
        "camera",
        &json!({
            "kind":"interface", "name":"camera", "names":[{"send":"readCamera","answers":null}],
            "config":{"web":{"endpoint":{"type":"env","required":true}}}
        }),
    );
    app.write(
        "app.contract",
        &RECORD
            .replace("startAudioRecording", "readCamera")
            .replace("@exact/media", "camera"),
    );
    let mut manifest = json!({"app":{"id":"example.config","name":"Config"},
        "packages":{"camera":{"web":{}}}});
    app.manifest(&manifest);
    let target = ["preflight", ".", "--json", "--target", "web"];
    let error = app.run(&target, 1);
    assert!(
        error.iter().any(|e| e["code"] == "manifest-config-missing"
            && e["pointer"] == "/packages/camera/web/endpoint"),
        "{error:?}"
    );
    manifest["packages"]["camera"]["web"]["endpoint"] = json!({"env":"EXACT_FIXTURE_ENDPOINT"});
    app.manifest(&manifest);
    assert!(app.run(&target, 0).is_empty());
}

#[test]
fn plan_output_refusal_preserves_the_admission_sidecar() {
    let app = App::new();
    app.run(BUILD, 0);
    let plan = app.0.join("app.plan");
    let sidecar = contract::package_admission_path(&plan);
    let source = app.0.join("app.contract");
    let original = std::fs::read_to_string(source).unwrap();
    let changed = original.replace("button \"Hide\"", "button \"Tap\"");
    assert_ne!(original, changed);
    app.write("app.contract", &changed);
    let admission = std::fs::read(&sidecar).unwrap();
    std::fs::remove_file(&plan).unwrap();
    std::fs::create_dir(&plan).unwrap();
    let errors = app.run(BUILD, 1);
    assert_eq!(errors[0]["id"], "contract-output-write");
    assert_eq!(std::fs::read(&sidecar).unwrap(), admission);
    assert!(plan.is_dir());
}

#[test]
fn every_plan_writer_takes_the_destination_lock_and_replaces_the_package_record() {
    let app = App::new();
    app.run(BUILD, 0);
    let plan = app.0.join("app.plan");
    let sidecar = contract::package_admission_path(&plan);
    let original = (
        std::fs::read(&plan).unwrap(),
        std::fs::read(&sidecar).unwrap(),
    );
    app.write("app.contract", "type Props = {\n  label: string,\n}\ncomponent App:\n  view:\n    text \"Hello\"\ncomponent Card:\n  props:\n    label: string\n  view:\n    text label\n");
    app.manifest(&json!({"app": {"id": "example.writer", "name": "Writer"},
        "widgets": [{"kind": "card", "title": "Card", "description": "A card",
            "component": "Card", "props": "Props", "families": ["systemSmall"],
            "refresh": "refreshCard", "preview": {"label": "Card"}}]}));
    let entry = [&BUILD[..2], &["--entry", "card"], &BUILD[2..]].concat();
    let lock = std::fs::File::options()
        .read(true)
        .write(true)
        .open(app.0.join(".app.plan.exact-publication.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    for args in [BUILD, &entry] {
        assert_eq!(app.run(args, 1)[0]["id"], "contract-output-write");
        assert_eq!(std::fs::read(&plan).unwrap(), original.0);
        assert_eq!(std::fs::read(&sidecar).unwrap(), original.1);
    }
    // A writer that has claimed the destination may not have installed its
    // first sidecar yet. A competing writer still has to take that lock.
    std::fs::remove_file(&sidecar).unwrap();
    for args in [BUILD, &entry] {
        assert_eq!(app.run(args, 1)[0]["id"], "contract-output-write");
        assert_eq!(std::fs::read(&plan).unwrap(), original.0);
        assert!(!sidecar.exists());
    }
    drop(lock);
    app.run(BUILD, 0);
    let bytes = std::fs::read(&plan).unwrap();
    let record: Value = serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
    assert_eq!(record["digest"], contract::plan_digest(&bytes));
    assert_eq!(record["packages"], json!([]));
    app.run(&entry, 0);
    let bytes = std::fs::read(&plan).unwrap();
    exact_plan::Plan::decode_snapshot(&bytes, "card").unwrap();
    let record: Value = serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
    assert_eq!(record["digest"], contract::plan_digest(&bytes));
    assert_eq!(record["packages"], json!([]));
}

#[cfg(unix)]
#[test]
fn publication_and_preflight_refuse_the_same_outside_root_link() {
    let app = App::new();
    let outside = App::new();
    let path = app.0.join("app.contract");
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(outside.0.join("app.contract"), &path).unwrap();
    app.manifest(&json!({"app": {"id": "example.link", "name": "Link"}}));
    for args in [PREFLIGHT, BUILD] {
        let errors = app.run(args, 1);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0]["id"], "contract-use-path");
    }
    let (built, _) = contract::compile_path_all_with_warnings_inline(&path, true);
    let errors = built.err().expect("publication must refuse");
    assert_eq!(errors[0].id, "contract-use-path");
}

/// A publication journal as this writer writes it: its header, then entries.
fn journal(entries: impl std::fmt::Display) -> String {
    format!("exact-publication-journal 1\n{entries}")
}

#[test]
fn interrupted_publication_recovers_before_retrying() {
    let app = App::new();
    app.manifest(&json!({"app":{"id":"example.retry","name":"Retry"}}));
    app.write(
        "app.contract",
        "component App\n  view\n    text \"Original\"\n",
    );
    app.run(BUILD, 0);
    let plan = app.0.join("app.plan");
    let sidecar = contract::package_admission_path(&plan);
    let stale = app.0.join(".app.plan.exact-publication");
    std::fs::create_dir(&stale).unwrap();
    // Another writer's backup has no journal of this writer: nothing is unlinked.
    std::fs::write(stale.join("old"), b"only copy").unwrap();
    std::fs::write(stale.join("notes"), b"kept").unwrap();
    app.write(
        "app.contract",
        "component App\n  view\n    text \"Retried\"\n",
    );
    let errors = app.run(BUILD, 1);
    assert!(
        errors[0]["message"]
            .as_str()
            .unwrap()
            .contains("holds `notes`"),
        "{errors:?}"
    );
    assert_eq!(std::fs::read(stale.join("old")).unwrap(), b"only copy");
    assert_eq!(std::fs::read(stale.join("notes")).unwrap(), b"kept");
    std::fs::remove_dir_all(&stale).unwrap();
    // A journal under either name without this writer's header is another
    // writer's, whatever its name: it is refused and kept, the plan as it was.
    for name in ["journal.pending", "journal"] {
        std::fs::create_dir(&stale).unwrap();
        std::fs::write(stale.join(name), b"[]").unwrap();
        let errors = app.run(BUILD, 1);
        assert!(
            errors[0]["message"]
                .as_str()
                .unwrap()
                .contains(&format!("holds `{name}`")),
            "{errors:?}"
        );
        assert_eq!(std::fs::read(stale.join(name)).unwrap(), b"[]");
        assert!(exact_plan::Plan::decode(&std::fs::read(&plan).unwrap())
            .unwrap()
            .strings
            .iter()
            .any(|s| s == "Original"));
        std::fs::remove_dir_all(&stale).unwrap();
    }
    unmarked_pending_journal_is_refused_unopened(&app, &stale, &plan);
    foreign_marker_is_refused_and_kept(&app, &stale, &plan);
    // This writer's journal interrupted while it was written, at any length:
    // the marker it creates first makes even an empty one its own.
    for pending in [String::new(), journal("[{")] {
        std::fs::create_dir(&stale).unwrap();
        std::fs::write(stale.join("exact-publication.owner"), b"").unwrap();
        std::fs::write(stale.join("journal.pending"), pending).unwrap();
        app.run(BUILD, 0);
        let bytes = std::fs::read(&plan).unwrap();
        let record: Value = serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
        assert_eq!(record["digest"], contract::plan_digest(&bytes));
        assert!(exact_plan::Plan::decode(&bytes)
            .unwrap()
            .strings
            .iter()
            .any(|s| s == "Retried"));
        assert!(!stale.exists());
    }
}

/// A pending journal without the writer's marker is another writer's, even
/// one that begins with the header: it is refused by name and never opened.
fn unmarked_pending_journal_is_refused_unopened(
    app: &App,
    stage: &std::path::Path,
    plan: &std::path::Path,
) {
    std::fs::create_dir(stage).unwrap();
    let pending = stage.join("journal.pending");
    std::fs::write(&pending, journal("[{")).unwrap();
    #[cfg(target_os = "linux")]
    let watch = OpenWatch::new(&pending);
    let before = std::fs::read(plan).unwrap();
    let errors = app.run(BUILD, 1);
    #[cfg(target_os = "linux")]
    assert!(
        !watch.opened(),
        "recovery opened another writer's pending journal"
    );
    assert!(
        errors[0]["message"]
            .as_str()
            .unwrap()
            .contains("holds `journal.pending`"),
        "{errors:?}"
    );
    assert_eq!(std::fs::read(&pending).unwrap(), journal("[{").as_bytes());
    assert_eq!(std::fs::read(plan).unwrap(), before);
    std::fs::remove_dir_all(stage).unwrap();
}

/// A marker that is not an empty regular file is no proof of ownership: a
/// stage holding one is refused, and neither it nor the journal is unlinked.
fn foreign_marker_is_refused_and_kept(app: &App, stage: &std::path::Path, plan: &std::path::Path) {
    let marker = stage.join("exact-publication.owner");
    let pending = stage.join("journal.pending");
    let before = std::fs::read(plan).unwrap();
    std::fs::create_dir(stage).unwrap();
    std::fs::write(&marker, b"another writer").unwrap();
    std::fs::write(&pending, journal("[{")).unwrap();
    let errors = app.run(BUILD, 1);
    assert!(
        errors[0]["message"]
            .as_str()
            .unwrap()
            .contains("holds `exact-publication.owner`"),
        "{errors:?}"
    );
    assert_eq!(std::fs::read(&marker).unwrap(), b"another writer");
    assert_eq!(std::fs::read(&pending).unwrap(), journal("[{").as_bytes());
    assert_eq!(std::fs::read(plan).unwrap(), before);
    std::fs::remove_dir_all(stage).unwrap();
    // A directory in the marker's place is refused alike.
    std::fs::create_dir_all(&marker).unwrap();
    std::fs::write(&pending, b"").unwrap();
    app.run(BUILD, 1);
    assert!(marker.is_dir() && pending.is_file());
    std::fs::remove_dir_all(stage).unwrap();
}

/// Records every open of one file, by any process, through inotify.
#[cfg(target_os = "linux")]
struct OpenWatch(std::fs::File);

#[cfg(target_os = "linux")]
impl OpenWatch {
    fn new(path: &std::path::Path) -> Self {
        use std::os::fd::FromRawFd;
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        assert!(fd >= 0, "{}", std::io::Error::last_os_error());
        let watch = Self(unsafe { std::fs::File::from_raw_fd(fd) });
        let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        let added = unsafe { libc::inotify_add_watch(fd, name.as_ptr(), libc::IN_OPEN) };
        assert!(added >= 0, "{}", std::io::Error::last_os_error());
        watch
    }

    fn opened(&self) -> bool {
        use std::io::Read;
        let mut events = [0u8; 4096];
        match (&self.0).read(&mut events) {
            Ok(read) => read > 0,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => false,
            Err(error) => panic!("{error}"),
        }
    }
}

#[cfg(unix)]
#[test]
fn recovery_refuses_a_linked_slot_without_touching_its_target() {
    let app = App::new();
    let plan = app.0.canonicalize().unwrap().join("app.plan");
    let stage = app.0.join(".app.plan.exact-publication");
    let outside = app.0.join("unrelated");
    std::fs::create_dir(&stage).unwrap();
    std::fs::create_dir(&outside).unwrap();
    for name in ["old", "new"] {
        std::fs::write(outside.join(name), name).unwrap();
    }
    std::fs::write(
        stage.join("journal"),
        journal(json!([{"path":plan,"had_file":false,"replace":true}])),
    )
    .unwrap();
    std::os::unix::fs::symlink(&outside, stage.join("0")).unwrap();
    let result = contract::publish_plan(&plan, b"new plan", []);
    for name in ["old", "new"] {
        assert_eq!(std::fs::read(outside.join(name)).unwrap(), name.as_bytes());
    }
    assert!(result.unwrap_err().message.contains("symlink"));
    assert!(stage.join("journal").is_file());
    assert!(!plan.exists());
}

#[test]
fn distinct_plans_contend_for_each_shared_bundle_file() {
    let app = App::new();
    let root = app.0.canonicalize().unwrap();
    let plan = root.join("different.plan");
    let bundle = root.join("app.bundle.mjs");
    let receipt = root.join("app.bundle.json");
    std::fs::write(&bundle, "old bundle").unwrap();
    std::fs::write(&receipt, "old receipt").unwrap();
    let publish = || {
        contract::publish_plan(
            &plan,
            b"new plan",
            [
                (bundle.as_path(), Some(&b"new bundle"[..])),
                (receipt.as_path(), Some(&b"new receipt"[..])),
            ],
        )
    };
    for path in [&bundle, &receipt] {
        let lock = std::fs::File::create(app.0.join(format!(
            ".{}.exact-publication.lock",
            path.file_name().unwrap().to_str().unwrap()
        )))
        .unwrap();
        // The first call locks the receipt before it reaches the bundle.
        // A child forked by another test can keep that lock until exec.
        lock.lock().unwrap();
        let error = publish().unwrap_err();
        assert_eq!(error.id, "contract-output-write");
        assert!(error.message.contains("another writer holds"), "{error:?}");
        assert_eq!(error.file.as_deref(), Some(path.as_path()));
        assert_eq!(std::fs::read(&bundle).unwrap(), b"old bundle");
        assert_eq!(std::fs::read(&receipt).unwrap(), b"old receipt");
        assert!(!plan.exists());
        lock.unlock().unwrap();
    }
    publish().unwrap();
    assert_eq!(std::fs::read(&bundle).unwrap(), b"new bundle");
    assert_eq!(std::fs::read(&receipt).unwrap(), b"new receipt");
    assert_eq!(std::fs::read(&plan).unwrap(), b"new plan");
}

#[test]
fn retry_rolls_back_an_interrupted_install_even_if_the_new_writer_is_refused() {
    let app = App::new();
    app.run(BUILD, 0);
    let plan = app.0.canonicalize().unwrap().join("app.plan");
    let sidecar = contract::package_admission_path(&plan);
    let original = std::fs::read(&sidecar).unwrap();
    let stage = app.0.join(".app.plan.exact-publication");
    for (index, path) in [(0, &sidecar), (1, &plan)] {
        let slot = stage.join(index.to_string());
        std::fs::create_dir_all(&slot).unwrap();
        std::fs::hard_link(path, slot.join("old")).unwrap();
        std::fs::write(slot.join("new"), b"uncommitted").unwrap();
    }
    std::fs::write(
        stage.join("journal"),
        journal(json!([
            {"path":sidecar,"had_file":true,"replace":true},
            {"path":plan,"had_file":true,"replace":true},
        ])),
    )
    .unwrap();
    std::fs::write(stage.join("ready"), []).unwrap();
    std::fs::hard_link(stage.join("0/new"), stage.join("0/install")).unwrap();
    std::fs::rename(stage.join("0/install"), &sidecar).unwrap();
    let blocked = app.0.join("blocked");
    std::fs::create_dir(&blocked).unwrap();
    let lock = std::fs::File::options()
        .write(true)
        .open(
            app.0
                .join(".app.plan.admission.json.exact-publication.lock"),
        )
        .unwrap();
    lock.try_lock().unwrap();
    let result = contract::publish_plan(&plan, b"wrong", []);
    assert_eq!(result.unwrap_err().file.as_deref(), Some(sidecar.as_path()));
    assert_eq!(std::fs::read(&sidecar).unwrap(), b"uncommitted");
    assert!(stage.join("ready").is_file());
    lock.unlock().unwrap();
    let result =
        contract::publish_plan(&plan, b"wrong", [(blocked.as_path(), Some(&b"wrong"[..]))]);
    assert_eq!(result.unwrap_err().id, "contract-output-write");
    assert_eq!(std::fs::read(&sidecar).unwrap(), original);
    assert_eq!(
        contract::plan_digest(&std::fs::read(&plan).unwrap()),
        serde_json::from_slice::<Value>(&original).unwrap()["digest"]
    );
    assert!(!stage.exists());
}

#[test]
fn an_interrupted_slot_leaves_foreign_files_and_never_blocks_a_retry() {
    let app = App::new();
    let root = app.0.canonicalize().unwrap();
    let plan = root.join("app.plan");
    let stage = root.join(".app.plan.exact-publication");
    let identity = contract::plan_digest(stage.as_os_str().as_encoded_bytes());
    let slot = format!(".exact-publication-{identity}-0");
    let publish = |bundle: &std::path::Path| {
        // A child another test forks can hold a lock until it executes.
        let mut published =
            contract::publish_plan(&plan, b"new plan", [(bundle, Some(&b"new"[..]))]);
        for _ in 0..100 {
            match &published {
                Err(error) if error.message.contains("another writer holds") => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    published =
                        contract::publish_plan(&plan, b"new plan", [(bundle, Some(&b"new"[..]))]);
                }
                _ => break,
            }
        }
        published.unwrap();
    };
    // Interrupted after creating the slot, before recording it as owned:
    // the empty slot goes, a slot holding files stays, and neither blocks.
    for foreign in [false, true] {
        let outputs = root.join(format!("outputs-{foreign}"));
        std::fs::create_dir(&outputs).unwrap();
        let bundle = outputs.join("app.bundle.mjs");
        std::fs::write(&bundle, "old bundle").unwrap();
        std::fs::create_dir(&stage).unwrap();
        let entries = json!([{"path":bundle,"had_file":true,"replace":true,"slot":slot}]);
        std::fs::write(stage.join("journal"), journal(entries)).unwrap();
        std::fs::create_dir(outputs.join(&slot)).unwrap();
        if foreign {
            for name in ["old", "new", "install", "undo"] {
                std::fs::write(outputs.join(&slot).join(name), name).unwrap();
            }
        }
        publish(&bundle);
        assert_eq!(std::fs::read(&bundle).unwrap(), b"new");
        assert!(!stage.exists());
        let mut left: Vec<_> = std::fs::read_dir(&outputs)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| !name.ends_with(".lock"))
            .collect();
        left.sort();
        if foreign {
            for name in ["old", "new", "install", "undo"] {
                assert_eq!(
                    std::fs::read(outputs.join(&slot).join(name)).unwrap(),
                    name.as_bytes()
                );
            }
            assert_eq!(left, [slot.as_str(), "app.bundle.mjs"]);
        } else {
            assert_eq!(left, ["app.bundle.mjs"]);
        }
    }
}

#[test]
fn ios_spoken_names_report_the_invalid_entry_or_the_array_limit() {
    let app = App::new();
    let name = json!({ "name": "Notebook" });
    let mut manifest = json!({ "name": "Notes", "app": { "id": "org.example.notes", "name": "Notes" },
        "host": { "ios": { "alternativeNames": [name, {"name": "Field Notes"}, {"name": "Notes"}] } } });
    app.manifest(&manifest);
    contract::Manifest::read_diagnostics(&app.0).unwrap();
    for (rows, suffix) in [
        (json!([name, name, name, name]), ""),
        (json!([{ "name": " " }]), "/0/name"),
        (
            json!([{ "name": "Notes", "pronunciationHint": "a\u{0}b" }]),
            "/0/pronunciationHint",
        ),
        (json!([{ "pronunciationHint": "notes" }]), "/0/name"),
    ] {
        manifest["host"]["ios"]["alternativeNames"] = rows;
        app.manifest(&manifest);
        let errors = contract::Manifest::read_diagnostics(&app.0).err().unwrap();
        assert!(
            errors
                .iter()
                .any(|e| e.pointer == format!("/host/ios/alternativeNames{suffix}")),
            "{errors:?}"
        );
    }
}

#[test]
fn declared_clipboard_writer_is_reached_by_the_host_command() {
    let app = App::new();
    app.write(
        "app.contract",
        r#"app App uses [clipboard]
component App:
  action copy:
    copyText("hello")
  view:
    button "Copy" press=copy
"#,
    );
    let mut manifest =
        json!({"app":{"id":"example.copy","name":"Copy"},"packages":["@exact/clipboard"]});
    app.manifest(&manifest);
    let errors = app.run(PREFLIGHT, 1);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0]["code"], "manifest-grant-missing");
    manifest["grants"] = json!(["clipboard.write"]);
    app.manifest(&manifest);
    assert!(app.run(PREFLIGHT, 0).is_empty());
    let compiled = contract::compile_path_for_build(
        &app.0.join("app.contract"),
        contract_lower::Profile::Web,
        Some("web"),
    )
    .unwrap();
    let (plan, map) = compiled.compiled.0.unwrap();
    let (ordinary, _) = contract::compile_path_mapped(&app.0.join("app.contract")).unwrap();
    assert_eq!(ordinary.encode(), plan.encode());
    assert!(plan.modules.is_empty());
    let rows: Value = serde_json::from_str(&contract::saved_package_admission(
        &plan.encode(),
        &map.unwrap(),
        None,
    ))
    .unwrap();
    assert_eq!(rows["packages"][0]["name"], "@exact/clipboard");
    assert_eq!(rows["packages"][0]["operations"], json!(["writeText"]));
    let path = app.0.join("app.plan");
    let bytes = plan.encode();
    std::fs::write(&path, &bytes).unwrap();
    let mut saved = rows;
    saved["packages"][0]["operations"] = json!([]);
    std::fs::write(contract::package_admission_path(&path), saved.to_string()).unwrap();
    contract::admit_saved_web_plan(&plan, &bytes, &path, &app.0, None, &[]).unwrap();
    manifest["grants"] = json!([]);
    app.manifest(&manifest);
    let errors = contract::admit_saved_web_plan(&plan, &bytes, &path, &app.0, None, &[])
        .err()
        .unwrap();
    assert!(
        errors.iter().any(|e| e.id == "manifest-grant-missing"),
        "{errors:?}"
    );
}

#[test]
fn an_import_alias_called_copy_text_keeps_its_declared_package() {
    let app = App::new();
    app.write(
        "app.contract",
        r#"use dismiss as copyText from "@exact/keyboard"
component App:
  action close:
    copyText()
  view:
    button "Close" press=close
"#,
    );
    app.manifest(&json!({"app":{"id":"example.copy","name":"Copy"},
        "packages":{"@exact/keyboard":{},"@exact/clipboard":{}}}));
    let issues = app.run(PREFLIGHT, 1);
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0]["code"], "manifest-package-unused");
    assert_eq!(issues[0]["name"], "@exact/clipboard");
}

#[test]
fn local_view_ignores_unrelated_dependencies_in_parent_and_app_package_json() {
    let parent = App::new();
    let probe = parent.0.join("probe");
    std::fs::create_dir_all(probe.join("modules/meter/web")).unwrap();
    parent.write(
        "package.json",
        r#"{"name":"parent","dependencies":{"tiny":"1.0.0"}}"#,
    );
    parent.write(
        "probe/app.json",
        r#"{"name":"Probe","app":{"id":"org.exact.probe","name":"Probe"},"packages":["local/meter"]}"#,
    );
    parent.write(
        "probe/app.contract",
        "use meter-view from \"local/meter\"\ncomponent App:\n  view:\n    meter-view label=\"One\" width=100 height=80\n",
    );
    parent.write(
        "probe/modules/meter/module.contract",
        "module:\n  view meter-view:\n    prop label: string\n",
    );
    parent.write(
        "probe/modules/meter/web/index.mjs",
        "export const roster={\"meter-view\":{view:class{constructor({element,props}){element.textContent=props.label}}}};\n",
    );
    let entry = probe.join("app.contract");

    // Standalone child app with no package.json must not consult parent's dependencies.
    let compiled =
        contract::compile_path_for_build(&entry, contract_lower::Profile::Web, Some("web"))
            .unwrap();
    let (plan, map) = compiled.compiled.0.unwrap();
    assert_eq!(plan.views.len(), 1);
    assert_eq!(plan.str(plan.views[0].tag), "local-s5-meter-meter-view");
    let pub_graph = map.unwrap().publication_graph();
    assert!(
        !pub_graph
            .consulted
            .iter()
            .any(|p| p.to_string_lossy().contains("tiny")),
        "unrelated parent dependency leaked into publication_graph.consulted: {:?}",
        pub_graph.consulted
    );
    let graph = contract::source_graph(&entry);
    assert!(graph.errors.is_empty(), "{:?}", graph.errors);
    assert!(
        !graph
            .consulted
            .iter()
            .any(|p| p.to_string_lossy().contains("tiny")),
        "unrelated parent dependency leaked into source_graph.consulted: {:?}",
        graph.consulted
    );

    // An uninstalled dependency in the app's own package.json keeps its watch sentinel inside the app.
    parent.write(
        "probe/package.json",
        r#"{"name":"probe","dependencies":{"tiny":"1.0.0"}}"#,
    );
    let compiled =
        contract::compile_path_for_build(&entry, contract_lower::Profile::Web, Some("web"))
            .unwrap();
    let (_, map) = compiled.compiled.0.unwrap();
    let pub_graph = map.unwrap().publication_graph();
    assert!(
        pub_graph
            .consulted
            .contains(&probe.join("node_modules/tiny/package.json")),
        "missing watch sentinel for app's own uninstalled dependency: {:?}",
        pub_graph.consulted
    );

    // An unadmitted non-Exact dependency hoisted in a parent workspace does not leak outside-app paths.
    std::fs::create_dir_all(parent.0.join("node_modules/tiny")).unwrap();
    parent.write(
        "package.json",
        r#"{"name":"parent","workspaces":["probe"],"dependencies":{"tiny":"1.0.0"}}"#,
    );
    parent.write(
        "node_modules/tiny/package.json",
        r#"{"name":"tiny","version":"1.0.0","main":"index.js"}"#,
    );
    let compiled =
        contract::compile_path_for_build(&entry, contract_lower::Profile::Web, Some("web"))
            .unwrap();
    let (_, map) = compiled.compiled.0.unwrap();
    let pub_graph = map.unwrap().publication_graph();
    assert!(
        pub_graph
            .consulted
            .contains(&probe.join("node_modules/tiny/package.json")),
        "missing in-app watch sentinel for hoisted JS dependency: {:?}",
        pub_graph.consulted
    );
    assert!(
        !pub_graph
            .consulted
            .contains(&parent.0.join("node_modules/tiny/package.json")),
        "unadmitted hoisted JS manifest leaked into consulted: {:?}",
        pub_graph.consulted
    );

    // A hoisted workspace view package is discovered only when declared in the app's own manifest.
    std::fs::create_dir_all(parent.0.join("node_modules/camera/web")).unwrap();
    parent.write(
        "package.json",
        r#"{"name":"parent","workspaces":["probe"],"dependencies":{"camera":"1.0.0","tiny":"1.0.0"}}"#,
    );
    parent.write(
        "node_modules/camera/package.json",
        r#"{"name":"camera","version":"1.0.0","exports":{".":"./exact.json","./web":"./web/exact.json"}}"#,
    );
    parent.write(
        "node_modules/camera/exact.json",
        r#"{"kind":"interface","name":"camera","version":"1.0.0","views":{"camera-preview":{}},"names":[]}"#,
    );
    parent.write(
        "node_modules/camera/web/exact.json",
        r#"{"kind":"implementation","implements":"camera@^1.0","platform":"web","targets":["web"],"sources":{"javascript":["index.js"]}}"#,
    );
    parent.write(
        "node_modules/camera/web/index.js",
        "export const roster={\"camera-preview\":{view:class{constructor({element}){element.textContent=\"cam\"}}}};\n",
    );
    parent.write(
        "probe/app.json",
        r#"{"name":"Probe","app":{"id":"org.exact.probe","name":"Probe"},"packages":["camera"]}"#,
    );
    parent.write(
        "probe/app.contract",
        "component App:\n  view:\n    camera-preview width=100 height=80\n",
    );
    let denied =
        match contract::compile_path_for_build(&entry, contract_lower::Profile::Web, Some("web")) {
            Err(_) => true,
            Ok(advised) => advised.compiled.0.is_err(),
        };
    assert!(
        denied,
        "child app must not discover a view package declared only in its parent manifest"
    );

    parent.write(
        "probe/package.json",
        r#"{"name":"probe","dependencies":{"camera":"1.0.0"}}"#,
    );
    let compiled =
        contract::compile_path_for_build(&entry, contract_lower::Profile::Web, Some("web"))
            .unwrap();
    let (plan, map) = compiled.compiled.0.unwrap();
    assert_eq!(plan.views.len(), 1);
    assert_eq!(plan.str(plan.views[0].tag), "camera-preview");
    let pub_graph = map.unwrap().publication_graph();
    assert!(
        pub_graph
            .consulted
            .contains(&parent.0.join("node_modules/camera/package.json")),
        "{:?}",
        pub_graph.consulted
    );
    assert!(
        pub_graph.consulted.contains(&probe.join("package.json")),
        "{:?}",
        pub_graph.consulted
    );
}

#[test]
fn android_points_to_bundled_svg_images_before_packaging() {
    let app = App::new();
    app.manifest(&json!({"app":{"id":"example.images","name":"Images"}}));
    let source = r#"use Logo from "./logo.contract"
component App:
  view:
    Logo()
"#;
    app.write("app.contract", source);
    let logo = r#"component Logo:
  state active = false
  view:
    column:
      image "assets/logo.svg" width=48 height=48
      image (active ? "./assets/one.SVG" : "assets/two.svg") width=48 height=48
"#;
    app.write("logo.contract", logo);
    let android = ["--target", "android"];
    for command in [PREFLIGHT, BUILD] {
        let errors = app.run(&[command, &android].concat(), 1);
        assert_eq!(errors.len(), 3, "{errors:?}");
        for path in ["assets/logo.svg", "./assets/one.SVG", "assets/two.svg"] {
            assert!(
                errors.iter().any(|error| {
                    error["file"]
                        .as_str()
                        .is_some_and(|f| f.ends_with("logo.contract"))
                        && error["id"] == "android-svg-image"
                        && error["message"].as_str().is_some_and(|m| m.contains(path))
                }),
                "{errors:?}"
            );
        }
    }
    assert!(!app.0.join("app.plan").exists());
    app.run(&[BUILD, &["--target", "web"]].concat(), 0);
    app.run(BUILD, 0);
    let allowed = r##"component Logo:
  state name = "assets/brand.svg"
  view:
    column:
      image (name == "assets/logo.svg" ? "assets/logo.png" : "https://example.org/logo.svg") width=48 height=48
      svg width=16 height=16 viewBox="0 0 16 16":
        path d="M0 0 L8 8" stroke="#112233"
component Unused:
  view:
    image "assets/spare.svg"
"##;
    app.write("logo.contract", allowed);
    app.run(&[BUILD, &android].concat(), 0);
}

#[test]
fn ios_refuses_svg_data_urls_at_the_image_source() {
    let app = App::new();
    app.manifest(&json!({"app":{"id":"example.images","name":"Images"}}));
    app.write(
        "art.contract",
        r#"fn draw(item: string) -> string = `data:image/svg+xml,${encodeURIComponent(item)}`
fn choose(item: string) -> string = item == "" ? "assets/empty.png" : draw(item)
"#,
    );
    let source = |images: &str| {
        format!(
            r##"use choose as icon from "./art.contract"
component App:
  state item = "box"
  action change():
    item = "circle"
  view:
    column:
      button "Change" press=change()
{images}
      image (icon(item) == "" ? "assets/empty.png" : `https://example.org/${{item}}`)
      image "data:image/png;base64,AA=="
      svg width=80 height=80 viewBox="0 0 24 24":
        path d=(item == "box" ? "M2 2H22V22H2Z" : "") fill="#016645"
"##
        )
    };
    let images = r#"      image icon(item) width=80 height=80
      image "DATA:IMAGE/SVG+XML;charset=utf-8;base64,PHN2Zy8+" width=80 height=80
      image ("data:image/svg+xml," + item) width=80 height=80"#;
    app.write("app.contract", &source(images));
    let path = app.0.join("app.contract");
    contract::compile_path_ported(&path).unwrap();
    let errors = contract::compile_path_ported_for_target(&path, "ios")
        .err()
        .expect("iOS admitted SVG data URLs");
    assert_eq!(errors.len(), 3, "{errors:?}");
    for (line, error) in [9, 10, 11].into_iter().zip(errors) {
        assert_eq!(error.id, "ios-image-data-url");
        assert_eq!(error.file.as_deref(), Some(path.as_path()));
        assert_eq!(error.span.line, line);
        assert!(error.message.contains("inline `svg`"));
        assert!(!error.message.contains("PHN2Zy8+"));
    }
    app.write("app.contract", &source(""));
    contract::compile_path_ported_for_target(&path, "ios").unwrap();
}
