//! A signed-in collection needs the same authority when read back from disk.
use super::*;
use exact_linux_api::{account as package, origin, Payload};

fn login(root: &Path) -> package::AuthConfig {
    let auth = contract::Manifest::read(root)
        .unwrap()
        .auth()
        .unwrap()
        .unwrap();
    package::AuthConfig {
        issuer: auth.issuer,
        authorization_endpoint: auth.authorization_endpoint,
        token_endpoint: auth.token_endpoint,
        client_id: auth.client_id,
        scopes: auth.scopes,
        callback_uri: auth.callback,
        access_secret: auth.secret,
    }
}

#[test]
fn seeded_account_packages_bind_the_declared_login() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/release");
    let compiled = contract::compile_path_collection_mapped(&root.join("app.contract")).unwrap();
    let login = login(&root);
    let (app, p) = package::describe(&root, compiled.envelope, login.clone(), false).unwrap();
    let bytes = encode(&app, &p).unwrap();
    assert!(decode(&bytes).is_err());
    assert!(origin::decode(&bytes).is_err());
    let saved = package::decode(&bytes).unwrap();
    assert_eq!(package::get(&saved).unwrap().auth, login);
    assert_eq!(encode(&saved, &p).unwrap(), bytes);

    let scope = |a: &package::Account, system: bool, path: &str| {
        a.namespace(&saved.id, system, Path::new(path)).unwrap()
    };
    let record = package::get(&saved).unwrap();
    let installed = scope(record, true, "/usr/lib/app");
    let portable = scope(record, false, "/a");
    assert_ne!(portable, installed);
    assert_ne!(portable, scope(record, false, "/b"));
    let mut dev = record.clone();
    dev.project = Some("a".repeat(64));
    let first = scope(&dev, false, "/a");
    assert_ne!(first, portable);
    assert_ne!(first, installed);
    assert_eq!(first, scope(&dev, false, "/rebuild"));
    dev.project = Some("b".repeat(64));
    assert_ne!(first, scope(&dev, false, "/a"));
    let mut changed = record.clone();
    changed.auth.client_id.push_str("-new");
    assert_ne!(installed, scope(&changed, true, "/usr/lib/app"));

    let rejected = |edit: fn(&mut package::Account)| {
        let mut changed = saved.clone();
        let Some(Payload::Account(record)) = &mut changed.payload else {
            unreachable!()
        };
        edit(record);
        assert!(package::decode(&encode(&changed, &p).unwrap()).is_err());
    };
    rejected(|a| a.auth.token_endpoint.push_str("/other"));
    rejected(|a| a.auth.access_secret = "wrong.key".into());
    rejected(|a| a.auth.callback_uri = "com.exact.other:/oauth".into());
    rejected(|a| a.project = Some("a".repeat(64)));
    rejected(|a| a.envelope.clear());
    let mut wrong = saved;
    wrong.id = "com.exact.other".into();
    assert!(package::decode(&encode(&wrong, &p).unwrap()).is_err());
}

#[test]
fn seeded_https_account_accepts_only_literal_origins() {
    use package::Transport;
    for value in [
        "https://notes.example",
        "https://notes.example:9443",
        "https://[::1]",
    ] {
        assert_eq!(Transport::for_issuer(value).unwrap(), Transport::Https);
    }
    assert_eq!(
        Transport::for_issuer("http://127.0.0.1:8787").unwrap(),
        Transport::Loopback
    );
    for value in [
        "http://notes.example",
        "http://localhost:8787",
        "http://127.0.0.1",
        "http://127.0.0.1:080",
        "http://127.0.0.1:0",
        "http://127.0.0.1:8787/",
        "https://user@notes.example",
        "https://notes.example/path",
        "https://notes.example/",
        "https://notes.example:443",
        "https://notes.example:0",
        "https://notes.example:65536",
        "https://notes.example?x",
        "https://notes.example#x",
        "https://Notes.example",
        "https://notes.example\\other",
        "https://127.1",
    ] {
        assert!(Transport::for_issuer(value).is_err(), "{value}");
    }
}

#[test]
fn seeded_https_account_binds_one_origin_for_the_login_and_profile() {
    let notes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/release");
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::copy(notes.join("app.json"), root.join("app.json")).unwrap();
    let contract = std::fs::read_to_string(notes.join("app.contract")).unwrap();
    let compile = |issuer: &str| {
        let file = root.join("app.contract");
        std::fs::write(&file, contract.replace("http://127.0.0.1:8787", issuer)).unwrap();
        contract::compile_path_collection_mapped(&file)
            .unwrap()
            .envelope
    };
    let auth = |issuer: &str| {
        let mut config = login(root);
        config.issuer = issuer.into();
        config.authorization_endpoint = format!("{issuer}/oauth/authorize");
        config.token_endpoint = format!("{issuer}/oauth/token");
        config
    };
    let issuer = "https://notes.example:8443";
    let bytes = compile(issuer);
    let describe = |config| package::describe(root, bytes.clone(), config, false);
    let (app, plan) = describe(auth(issuer)).unwrap();
    let packed = encode(&app, &plan).unwrap();
    let installed = package::decode(&packed).unwrap();
    let record = package::get(&installed).unwrap();
    assert_eq!(record.auth, auth(issuer));
    let local = login(root);
    let (fixture, _) = package::describe(root, compile(&local.issuer), local, false).unwrap();
    assert_ne!(
        record.namespace(&app.id, true, root).unwrap(),
        package::get(&fixture)
            .unwrap()
            .namespace(&app.id, true, root)
            .unwrap()
    );
    let reject = |config: package::AuthConfig| {
        assert!(describe(config.clone()).is_err());
        let mut changed = installed.clone();
        let Some(Payload::Account(a)) = &mut changed.payload else {
            unreachable!()
        };
        a.auth = config;
        assert!(package::decode(&encode(&changed, &plan).unwrap()).is_err());
    };
    let other = auth("https://other.example");
    let mut altered = auth(issuer);
    altered.authorization_endpoint = other.authorization_endpoint.clone();
    reject(altered);
    let mut altered = auth(issuer);
    altered.token_endpoint = "http://127.0.0.1:8787/oauth/token".into();
    reject(altered);
    reject(other);
    reject(auth("https://notes.example"));
}

#[test]
fn seeded_collection_field_handlers_require_a_matching_presenter() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/fixtures/local");
    let project = tempfile::tempdir().unwrap();
    let dir = project.path();
    std::fs::copy(root.join("app.json"), dir.join("app.json")).unwrap();
    let source = std::fs::read_to_string(root.join("app.contract")).unwrap();
    let compile = |from: &str, to: &str| {
        let file = dir.join("app.contract");
        let edited = source.replace(from, to);
        assert_ne!(edited, source);
        std::fs::write(&file, edited).unwrap();
        contract::compile_path_collection_mapped(&file)
            .unwrap()
            .envelope
    };
    let old = contract::compile_path_collection_mapped(&root.join("app.contract")).unwrap();
    let (_, plain) = origin::describe(dir, old.envelope, false).unwrap();
    assert!(!origin::field_actions(&plain));
    for handlers in [
        "input=typeDraft change=typeDraft",
        "input=typeDraft submit=add",
    ] {
        let (app, plan) =
            origin::describe(dir, compile("input=typeDraft", handlers), false).unwrap();
        assert!(origin::field_actions(&plan));
        let bytes = encode(&app, &plan).unwrap();
        origin::decode(&bytes).unwrap();
        let unmarked = encode(&app, &plain).unwrap();
        assert!(origin::decode(&unmarked).is_err());
    }
    for event in ["focusin", "focusout"] {
        let listener = format!("column gap=8 {event}=done:");
        let (app, plan) =
            origin::describe(dir, compile("column gap=8:", &listener), false).unwrap();
        assert!(origin::field_actions(&plan));
        origin::decode(&encode(&app, &plan).unwrap()).unwrap();
        assert!(origin::decode(&encode(&app, &plain).unwrap()).is_err());
    }
    let misplaced = compile("column gap=8:", "column gap=8 focus=done:");
    assert!(origin::describe(dir, misplaced, true).is_err());
}

#[test]
fn seeded_collection_commands_require_a_matching_presenter() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/fixtures/local");
    let project = tempfile::tempdir().unwrap();
    let dir = project.path();
    std::fs::copy(root.join("app.json"), dir.join("app.json")).unwrap();
    let source = std::fs::read_to_string(root.join("app.contract")).unwrap();
    let compile = |source: &str| {
        let file = dir.join("app.contract");
        std::fs::write(&file, source).unwrap();
        let compiled = contract::compile_path_collection_mapped(&file).unwrap();
        origin::describe(dir, compiled.envelope, false)
    };
    let (ordinary, plain) = compile(&source).unwrap();
    assert_eq!(ordinary.provider(&plain).runner(), "exact-linux-origin");
    let menu = source.replace(
        "press=save",
        r#"press=save -exact-menu="file" aria-keyshortcuts="Meta+S""#,
    );
    let (app, plan) = compile(&menu).unwrap();
    assert_eq!(app.provider(&plan).runner(), "exact-linux-origin-commands");
    origin::decode(&encode(&app, &plan).unwrap()).unwrap();
    assert!(origin::decode(&encode(&app, &plain).unwrap()).is_err());
    assert!(origin::decode(&encode(&ordinary, &plan).unwrap()).is_err());
    for base in [&source, &menu] {
        let controls = base.replace(
            "button \"Done\"",
            r#"input type="checkbox" aria-label="Pin"
        input type="checkbox" switch aria-label="Alerts"
        input type="date" aria-label="Due"
        input type="time" aria-label="Start"
        input type="range" aria-label="Priority"
        select value=title change=typeTitle aria-label="Name":
          option "Oak"
        button "Done""#,
        );
        let (app, plan) = compile(&controls).unwrap();
        assert!(app
            .provider(&plan)
            .protocol()
            .ends_with("/origin-commands-v6"));
        origin::decode(&encode(&app, &plan).unwrap()).unwrap();
    }
    for source in [&source, &menu] {
        let files = source.replace(
            "button \"Done\"",
            r#"input type="file" aria-label="Import"
        button "Done""#,
        );
        let (app, plan) = compile(&files).unwrap();
        assert!(app
            .provider(&plan)
            .protocol()
            .ends_with("/origin-commands-v6"));
        origin::decode(&encode(&app, &plan).unwrap()).unwrap();
    }
    for dialog in [
        r#"dialog id="question" cancel=done"#,
        r#"dialog id="question" close=done"#,
        r#"button "Confirm" commandfor="question" command="show-modal"
        dialog id="question""#,
    ] {
        let (app, plan) =
            compile(&source.replace(r#"button "Done" press=done testId="done""#, dialog)).unwrap();
        assert!(app
            .provider(&plan)
            .protocol()
            .ends_with("/origin-commands-v6"));
        origin::decode(&encode(&app, &plan).unwrap()).unwrap();
        assert!(origin::decode(&encode(&ordinary, &plan).unwrap()).is_err());
    }
    let inert = menu.replace(
        "button \"Done\"",
        r#"button "Other" -exact-menu="file"
        button "Done""#,
    );
    assert!(compile(&inert).is_err());
}

#[test]
fn seeded_device_routes_keep_the_origin_boundary() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/fixtures/local");
    let project = tempfile::tempdir().unwrap();
    let dir = project.path();
    std::fs::copy(root.join("app.json"), dir.join("app.json")).unwrap();
    let compile = |detail: &str| {
        let body = include_str!("../../../../apps/notes/fixtures/local/app.contract").replace(
            "    column gap=8:",
            &format!("    column gap=8:\n      if top(nav).name == \"note\":\n        {detail}"),
        );
        let path = dir.join("app.contract");
        std::fs::write(
            &path,
            format!("routes nav:\n  home \"/\":\n    note \"/notes/:id\"\n{body}"),
        )
        .unwrap();
        contract::compile_path_collection_mapped(&path)
            .unwrap()
            .envelope
    };
    let (mut app, plan) = origin::describe(dir, compile("text top(nav).params.id"), false).unwrap();
    let bytes = encode(&app, &plan).unwrap();
    let (_, selected) = origin::decode(&bytes).unwrap();
    assert!(selected.plan().router.is_some());
    assert!(decode(&bytes).is_err());

    // Direct entry exposes links absent from the first frame.
    for href in ["//elsewhere", "file:///tmp/a", "https://x@y.test"] {
        let link = compile(&format!("link href=\"{href}\":\n          text \"Home\""));
        assert!(origin::describe(dir, link.clone(), true).is_err(), "{href}");
        app.payload = Some(Payload::Device(link));
        assert!(origin::decode(&encode(&app, &plan).unwrap()).is_err());
    }
    let link = compile("link href=path(\"home\"):\n          text \"Home\"");
    let (linked, routes) = origin::describe(dir, link.clone(), true).unwrap();
    assert!(linked
        .provider(&routes)
        .protocol()
        .ends_with("/origin-commands-v6"));
    origin::decode(&encode(&linked, &routes).unwrap()).unwrap();
    app.payload = Some(Payload::Device(link));
    assert!(origin::decode(&encode(&app, &plan).unwrap()).is_err());
}

#[test]
fn seeded_collection_markdown_picks_an_editor_before_the_first_visit() {
    for (sample, provider, flavor) in [
        (
            "fixtures/local",
            Provider::OriginCommands,
            "/origin-commands-v6",
        ),
        ("release", Provider::AccountCommands, "/account-commands-v6"),
    ] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../apps/notes")
            .join(sample);
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        std::fs::copy(root.join("app.json"), dir.join("app.json")).unwrap();
        let source = std::fs::read_to_string(root.join("app.contract")).unwrap();
        let account = provider == Provider::AccountCommands;
        let compile = |field: &str| {
            let file = dir.join("app.contract");
            let edited = source.replace("input value=title", &format!("{field} value=title"));
            assert_ne!(source, edited);
            std::fs::write(&file, edited).unwrap();
            let bytes = contract::compile_path_collection_mapped(&file)
                .unwrap()
                .envelope;
            if account {
                package::describe(dir, bytes, login(dir), false)
            } else {
                origin::describe(dir, bytes, false)
            }
        };
        let read = |bytes: &[u8]| {
            if account {
                package::decode(bytes)
            } else {
                origin::decode(bytes).map(|(app, _)| app)
            }
        };
        let (ordinary, plain) = compile("textarea").unwrap();
        assert_eq!(ordinary.provider(&plain), provider.base());
        for field in [
            r#"textarea markup="markdown""#,
            r#"textarea markup="none""#,
            r#"textarea markup=(draft == "" ? "none" : "markdown")"#,
        ] {
            let (app, plan) = compile(field).unwrap();
            assert_eq!(app.provider(&plan), provider);
            assert!(provider.protocol().ends_with(flavor));
            let bytes = encode(&app, &plan).unwrap();
            read(&bytes).unwrap();
            assert!(read(&encode(&app, &plain).unwrap()).is_err());
            assert!(read(&encode(&ordinary, &plan).unwrap()).is_err());
        }

        // The compiler rejects markup on an input. Check a package that changes the tag.
        let (mut app, plan) = compile(r#"textarea markup="markdown""#).unwrap();
        let envelope = match app.payload.as_mut().unwrap() {
            Payload::Device(bytes) => bytes,
            Payload::Account(account) => &mut account.envelope,
            _ => unreachable!(),
        };
        let at = envelope.windows(8).position(|w| w == b"textarea").unwrap();
        envelope[at..at + 8].copy_from_slice(b"password");
        let error = read(&encode(&app, &plan).unwrap()).err().unwrap();
        assert!(error.contains("multiline"), "{error}");
    }
}

#[test]
fn seeded_device_script_checks_the_envelope_and_exports_on_each_load() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/fixtures/local");
    let project = tempfile::tempdir().unwrap();
    let dir = project.path();
    std::fs::copy(fixture.join("app.json"), dir.join("app.json")).unwrap();
    let file = dir.join("app.contract");
    let source = std::fs::read_to_string(fixture.join("app.contract")).unwrap();
    let compile = |source: &str| {
        std::fs::write(&file, source).unwrap();
        contract::compile_path_collection_mapped(&file)
            .unwrap()
            .envelope
    };
    let bytes = compile(
        &source
            .replace(
                "  resource wall",
                "  resource summary = heading(draft) as shape string else empty()\n  resource wall",
            )
            .replace("    column gap=8:", "    column gap=8:\n      text summary"),
    );
    let module = |name| {
        exact_js_ibex_compile::compile_module(
            "app.ts",
            &format!("export function {name}(s: string): string {{ return s; }}"),
        )
        .unwrap()
        .bytes
    };
    assert!(origin::describe(dir, bytes.clone(), false).is_err());
    let describe = |bytes, name| origin::describe_script(dir, bytes, false, module(name));
    assert!(describe(compile(&source), "heading").is_err());
    assert!(describe(bytes.clone(), "other").is_err());
    let (mut app, plan) = describe(bytes.clone(), "heading").unwrap();
    let package = encode(&app, &plan).unwrap();
    let (loaded, envelope) = origin::decode_script(&package).unwrap();
    assert_eq!(encode(&loaded, envelope.plan()).unwrap(), package);
    assert!(origin::decode(&package).is_err());
    assert!(package::decode(&package).is_err());
    assert!(exact_linux_api::script::decode(&package).is_err());

    // A fresh digest cannot make the wrong export or collection usable.
    for payload in [
        Payload::DeviceScript(bytes.clone(), module("other")),
        Payload::DeviceScript(bytes.clone(), Vec::new()),
        Payload::DeviceScript(compile(&source), module("heading")),
        Payload::Device(bytes),
    ] {
        app.payload = Some(payload);
        assert!(origin::decode_script(&encode(&app, &plan).unwrap()).is_err());
    }
}

#[test]
fn seeded_account_script_binds_its_worker_without_changing_the_login_namespace() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/release");
    let project = tempfile::tempdir().unwrap();
    let dir = project.path();
    std::fs::copy(root.join("app.json"), dir.join("app.json")).unwrap();
    let file = dir.join("app.contract");
    let source = std::fs::read_to_string(root.join("app.contract")).unwrap();
    let compile = |source: &str| {
        std::fs::write(&file, source).unwrap();
        contract::compile_path_collection_mapped(&file)
            .unwrap()
            .envelope
    };
    let plain = compile(&source);
    let bytes = compile(&source.replace(
        "  action typeDraft",
        "  resource preview = heading(draft) as shape string else empty()\n  action typeDraft",
    ).replace("          input value=draft", "          text preview\n          input value=draft"));
    let code = |name| {
        exact_js_ibex_compile::compile_module(
            "app.ts",
            &format!("export function {name}(s: string): string {{ return s; }}"),
        )
        .unwrap()
        .bytes
    };
    let prepare = |bytes, module| package::prepare(dir, bytes, login(dir), false, module);
    assert!(prepare(bytes.clone(), None).is_err());
    assert!(prepare(plain.clone(), Some(code("heading"))).is_err());
    assert!(prepare(bytes.clone(), Some(code("whoAmI"))).is_err());
    let (old, _) = prepare(plain.clone(), None).unwrap();
    let (app, plan) = prepare(bytes, Some(code("heading"))).unwrap();
    let bundle = encode(&app, &plan).unwrap();
    let (installed, loaded) = package::decode_with_plan(&bundle).unwrap();
    assert_eq!(installed.provider(&loaded), Provider::AccountScript);
    assert_eq!(bundle, encode(&installed, &loaded).unwrap());
    assert!(origin::decode_script(&bundle).is_err());
    assert!(exact_linux_api::script::decode(&bundle).is_err());
    for system in [true, false] {
        let namespace = |app: &exact_linux_api::App| {
            package::get(app)
                .unwrap()
                .namespace(&app.id, system, dir)
                .unwrap()
        };
        assert_eq!(namespace(&old), namespace(&installed));
    }
    let rejected = |edit: &dyn Fn(&mut package::Account)| {
        let mut changed = installed.clone();
        let Some(Payload::Account(account)) = &mut changed.payload else {
            unreachable!()
        };
        edit(account);
        assert!(package::decode(&encode(&changed, &loaded).unwrap()).is_err());
    };
    rejected(&|a| a.module = None);
    rejected(&|a| a.module = Some(code("other")));
    rejected(&|a| a.envelope = plain.clone());
    rejected(&|a| a.auth.access_secret = "auth.other".into());
}
