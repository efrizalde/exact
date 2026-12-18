use super::*;
use exact_linux_api::{decode_desktop, script};
use std::fs;

const SWIPE: &str = r#"gesture="swipe(left, knee=56, commit=110, resistance=0.2)" "#;

fn check(app: &exact_linux_api::App, plan: &exact_plan::Plan, name: &str) {
    let presenter = app.provider(plan);
    assert_eq!(presenter.runner(), format!("exact-linux-{name}-motion"));
    assert!(presenter
        .protocol()
        .ends_with(&format!("/{name}-motion-v3")));
    let package = encode(app, plan).unwrap();
    assert!(decode_desktop::<false, true>(&package).is_err());
    let calls = matches!(name, "script" | "documents");
    let (copy, decoded) = if calls {
        assert!(decode(&package).is_err());
        assert!(script::decode_for(&package, Provider::Documents).is_err());
        assert!(script::decode(&package).is_err());
        script::decode_window::<true>(&package, presenter).unwrap()
    } else {
        assert_eq!(
            decode_desktop::<true, false>(&package).is_ok(),
            name == "commands"
        );
        decode(&package).unwrap()
    };
    assert_eq!(copy.provider(&decoded), presenter);
    assert_eq!(encode(&copy, &decoded).unwrap(), package);
}

#[test]
fn seeded_interactive_motion_keeps_window_and_network_authority() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let window = include_str!("windows.contract").replace(
        "    main:",
        &format!("    main:\n      column {SWIPE}swipeleft=edit:\n        text \"Swipe\""),
    );
    let plan = contract::compile(&window).unwrap();
    check(&describe(dir, &plan, false).unwrap(), &plan, "commands");
    let remote = window.replace(
        "component App:",
        "source fetch() -> number:\n  url \"https://example.org/count\"\ncomponent App:\n  resource count = fetch() as shape number",
    );
    let plan = contract::compile(&remote).unwrap();
    check(&describe(dir, &plan, false).unwrap(), &plan, "reads");
    let invalid = contract::compile(&remote.replace("https:", "http:")).unwrap();
    assert!(describe(dir, &invalid, false).is_err());
    let guarded = remote
        .replace(
            "note \"/note\"",
            "note \"/note\":\n    when signedIn else redirect home",
        )
        .replace("  state edits", "  state signedIn = true\n  state edits");
    let plan = contract::compile(&guarded).unwrap();
    check(&describe(dir, &plan, false).unwrap(), &plan, "reads");
}

#[test]
fn seeded_interactive_motion_preserves_local_and_submission_checks() {
    let (notes, _) = app("notes");
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let text = fs::read_to_string(notes.join("app.contract")).unwrap().replace(
        "      input value=title",
        &format!("      column {SWIPE}swipeleft=save:\n        text \"Save title\"\n      input value=title"),
    );
    let path = dir.join("app.contract");
    fs::copy(notes.join("app.forma"), dir.join("app.forma")).unwrap();
    fs::write(&path, text).unwrap();
    let plan = contract::compile_path(&path).unwrap();
    let mut local = describe(&notes, &plan, false).unwrap();
    check(&local, &plan, "local");
    local.binding.as_mut().unwrap().rows.clear();
    assert!(decode(&encode(&local, &plan).unwrap()).is_err());
    assert!(describe(dir, &plan, false).is_err());

    fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"org.exact.remote","name":"Notes"}}"#,
    )
    .unwrap();
    let plan = contract::compile_path(&path).unwrap();
    let mut remote = describe(dir, &plan, false).unwrap();
    check(&remote, &plan, "sends");
    remote.id = "org.exact.other".into();
    assert!(decode(&encode(&remote, &plan).unwrap()).is_err());
}

#[test]
fn seeded_interactive_motion_rechecks_bytecode_and_document_partition() {
    for (project, file, kind, before, event) in [
        (
            "web-fixture/data",
            "app.ts",
            "script",
            "    main:",
            "    main:\n      column GESTUREswipeleft=reload:\n        text \"Swipe\"",
        ),
        (
            "fieldbook",
            "writing.ts",
            "documents",
            "          column(gap=1):",
            "          column gap=1 GESTUREswipeleft=openNewSheet:",
        ),
    ] {
        let (source, _) = app(project);
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        fs::copy(source.join("app.json"), dir.join("app.json")).unwrap();
        if kind == "documents" {
            fs::copy(source.join("store.rs"), dir.join("store.rs")).unwrap();
        }
        let mut text = fs::read_to_string(source.join("app.contract"))
            .unwrap()
            .replacen(before, &event.replace("GESTURE", SWIPE), 1);
        if kind == "script" {
            text = text.replace("  view:", "  action reload:\n    refresh answer\n  view:");
        }
        let path = dir.join("app.contract");
        fs::write(&path, text).unwrap();
        let plan = contract::compile_path(&path).unwrap();
        let code = exact_js_ibex_compile::compile_module(
            "app.ts",
            &fs::read_to_string(source.join(file)).unwrap(),
        )
        .unwrap()
        .bytes;
        let mut app = script::describe(dir, &plan, false, code).unwrap();
        check(&app, &plan, kind);
        match app.payload.as_mut().unwrap() {
            exact_linux_api::Payload::Documents(binding, _) => binding.digest.clear(),
            exact_linux_api::Payload::Script(module) => module.clear(),
            _ => unreachable!(),
        }
        assert!(
            script::decode_window::<true>(&encode(&app, &plan).unwrap(), app.provider(&plan))
                .is_err()
        );
    }
}
