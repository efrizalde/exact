use contract::{compile_path_collection_mapped, compile_path_ported, Manifest, PortCompiled};
use exact_plan::collection::{
    AccountPartition, Admission, CollectionPlan, Error, Refusal, ACCOUNT_ORIGIN_DIGEST, DIGEST,
};
use std::path::{Path, PathBuf};

const SOURCE: &str = include_str!("fixtures/account/app.contract");
const MANIFEST: &str = include_str!("fixtures/account/app.json");

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct App(PathBuf);

impl App {
    fn new(name: &str, source: &str, manifest: Option<&str>) -> Self {
        let path =
            std::env::temp_dir().join(format!("contract-account-{}-{name}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("app.contract"), source).unwrap();
        if let Some(manifest) = manifest {
            std::fs::write(path.join("app.json"), manifest).unwrap();
        }
        Self(path)
    }

    fn source(&self) -> PathBuf {
        self.0.join("app.contract")
    }
}

impl Drop for App {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn mutate(source: &str, from: &str, to: &str) -> String {
    assert_eq!(source.matches(from).count(), 1, "{from}");
    source.replacen(from, to, 1)
}

#[test]
fn signed_in_notebook_compiles_and_round_trips_account_envelope() {
    let path = repository().join("contract/tests/fixtures/account/app.contract");
    let compiled = compile_path_collection_mapped(&path).unwrap();
    let (plan, partition) = admit_account(&compiled.envelope).unwrap();
    assert_eq!(partition, AccountPartition::keep_sealed());
    assert_eq!(plan, compiled.plan);
    assert_eq!(plan.plan().app_id, "com.exact.notebook");
    assert_eq!(plan.declaration().name, "notes");
    let inner = plan.plan();
    let profile = inner
        .resources
        .iter()
        .find(|row| inner.str(row.name) == "profile")
        .unwrap();
    assert_eq!(inner.str(profile.source), "whoAmI");
    assert_eq!(profile.gate.len, 1);
    assert!(profile.placeholder.is_none());
    use exact_plan::Value;
    let fallback = Value::from_bytes(inner.bytes(profile.placeholder_value)).unwrap();
    assert_eq!(fallback, Value::record(vec![Value::str("")]));
    for name in ["exactAccount", "exactSignIn", "exactSignOut"] {
        assert!(inner
            .sources
            .iter()
            .any(|source| inner.str(source.name) == name));
    }

    for (admission, reason) in [
        (Admission::NoPort, Refusal::NoPort),
        (Admission::InPlace, Refusal::ReplaceWhole),
    ] {
        assert_eq!(
            CollectionPlan::decode_account(&compiled.envelope, admission, CollectionPlan::decode),
            Err(Error::Collection {
                name: "notes".into(),
                reason
            })
        );
    }
    let manifest = Manifest::read(path.parent().unwrap())
        .unwrap()
        .auth()
        .unwrap()
        .unwrap();
    assert_eq!(manifest.secret_grant(), "secret.keep auth.access_token");
}

fn admit_account(bytes: &[u8]) -> Result<(CollectionPlan, AccountPartition), Error> {
    for decode in [
        CollectionPlan::decode,
        CollectionPlan::decode_flat,
        CollectionPlan::decode_extended,
    ] {
        assert!(decode(bytes, Admission::Open).is_err());
    }
    CollectionPlan::decode_account(bytes, Admission::Open, CollectionPlan::decode)
}

#[test]
fn seeded_account_envelope_reuses_anonymous_digest() {
    let path = repository().join("contract/tests/fixtures/account/app.contract");
    let mut envelope = compile_path_collection_mapped(&path).unwrap().envelope;
    assert_eq!(envelope[4..12], ACCOUNT_ORIGIN_DIGEST.to_le_bytes());
    envelope[4..12].copy_from_slice(&DIGEST.to_le_bytes());
    assert_eq!(
        admit_account(&envelope),
        Err(Error::Format(exact_plan::PlanError::FormatDigestMismatch {
            expected: ACCOUNT_ORIGIN_DIGEST,
            actual: DIGEST,
        }))
    );
}

#[test]
fn hello_and_anonymous_notebook_plan_bytes_are_unchanged() {
    for (name, rel, snapshot) in [
        (
            "hello",
            "apps/hello/app.contract",
            include_str!("fixtures/account/unchanged/hello.txt"),
        ),
        (
            "notes",
            "apps/notes/app.contract",
            include_str!("fixtures/account/unchanged/notes.txt"),
        ),
        (
            "notebook",
            "apple/tool/tests/origin/default-order/app.contract",
            include_str!("fixtures/account/unchanged/notebook.txt"),
        ),
    ] {
        let path = repository().join(rel);
        let bytes = match compile_path_ported(&path).unwrap() {
            PortCompiled::Ordinary(plan, _) => plan.encode(),
            PortCompiled::Collection(compiled) => {
                assert_eq!(compiled.envelope[4..12], DIGEST.to_le_bytes());
                compiled.envelope
            }
        };
        println!("{name} {} {}", bytes.len(), contract::plan_digest(&bytes));
        let expected: Vec<_> = snapshot
            .lines()
            .flat_map(|line| {
                assert_eq!(line.len() % 2, 0);
                (0..line.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&line[i..i + 2], 16).unwrap())
            })
            .collect();
        assert_eq!(bytes, expected, "{name}");
        assert!(!bytes.windows(12).any(|window| window == b"exactAccount"));
        assert!(!bytes
            .windows(8)
            .any(|window| window == ACCOUNT_ORIGIN_DIGEST.to_le_bytes()));
    }
}

#[test]
fn seeded_account_shape_admits_access_token() {
    let source = mutate(
        SOURCE,
        "  state: string,\n",
        "  state: string,\n  accessToken: string,\n",
    );
    let app = App::new("token", &source, Some(MANIFEST));
    let refused = compile_path_collection_mapped(&app.source()).err().unwrap();
    assert!(
        refused.message.contains("accessToken") && refused.message.contains("LLP 1172.009 E5"),
        "{refused:?}"
    );
    assert_eq!(refused.file.as_deref(), Some(app.source().as_path()));
    assert!(refused.span.line > 0);
}

#[test]
fn seeded_manifest_accepts_plain_http_issuer() {
    let manifest = mutate(
        MANIFEST,
        "\"issuer\": \"http://127.0.0.1:8787\"",
        "\"issuer\": \"http://example.com\"",
    );
    let app = App::new("http", SOURCE, Some(&manifest));
    let refused = Manifest::read(&app.0).unwrap_err();
    assert!(
        refused.contains("auth.issuer") && refused.contains("HTTPS"),
        "{refused}"
    );
}

#[test]
fn account_declarations_refuse_unavailable_forms_before_output() {
    let partition = "  partition account keep-sealed\n";
    for (case, old, new, diagnostic) in [
        (
            "drop",
            partition,
            "  partition account drop\n",
            "policy `drop`",
        ),
        (
            "refuse",
            partition,
            "  partition account refuse\n",
            "policy `refuse`",
        ),
        (
            "scope",
            partition,
            "  partition device keep-sealed\n",
            "scope `device`",
        ),
        (
            "duplicate",
            partition,
            "  partition account keep-sealed\n  partition account keep-sealed\n",
            "partition",
        ),
        (
            "served",
            "key id origin",
            "key id from whoAmI()",
            "only an `origin`",
        ),
        (
            "missing-resource",
            "  resource account = exactAccount() as shape Account\n",
            "",
            "resource account = exactAccount()",
        ),
        (
            "resource-keep",
            "exactAccount() as shape Account",
            "exactAccount() as shape Account keep",
            "remove `keep`",
        ),
        (
            "shape-placeholder",
            "else empty(subject=\"\")",
            "else Profile(subject=\"\")",
            "write `else empty(field=…)`",
        ),
        (
            "secret-keep-unauthenticated-arg",
            "source whoAmI() -> Profile:\n  url \"http://127.0.0.1:8787/api/me\"",
            "source whoAmI(sub: string) -> Profile:\n  url \"http://127.0.0.1:8787/api/me/{sub}\"",
            "whoAmI",
        ),
        (
            "bare-call",
            "text profile.subject",
            "text exactAccount().state",
            "resource account = exactAccount()",
        ),
        (
            "resource-args",
            "exactAccount() as shape Account",
            "exactAccount(1) as shape Account",
            "resource account = exactAccount()",
        ),
        (
            "send-args",
            "exactSignIn()",
            "exactSignIn(1)",
            "send attempt = exactSignIn()",
        ),
        (
            "send-read",
            "exactSignOut()",
            "exactAccount()",
            "resource account = exactAccount()",
        ),
        (
            "resource-send",
            "exactAccount() as shape Account",
            "exactSignIn() as shape Account",
            "resource account = exactAccount()",
        ),
        (
            "mutation-token",
            "  retryable: bool,",
            "  retryable: bool,\n  refreshToken: string,",
            "LLP 1172.009 E5",
        ),
        (
            "secret-grant",
            "secret:auth.access_token",
            "secret:missing.token",
            "secret.keep missing.token",
        ),
    ] {
        let source = mutate(SOURCE, old, new);
        let app = App::new(case, &source, Some(MANIFEST));
        let refusal = compile_path_collection_mapped(&app.source()).err().unwrap();
        assert!(refusal.message.contains(diagnostic), "{case}: {refusal:?}");
        assert!(refusal.span.line > 0, "{case}");
    }
    let app = App::new("auth-required", SOURCE, None);
    let refused = compile_path_collection_mapped(&app.source()).err().unwrap();
    assert!(
        refused.message.contains("`auth` block to app.json")
            && refused.message.contains("partition account"),
        "{refused:?}"
    );
    assert!(refused.span.line > 0);

    // Account-partitioned apps (`partition account keep-sealed`) admit `keep` on secret-bearing
    // declared resources gated on `exactAccount()` (LLP 1172.009 step 3).
    let kept_secret = mutate(
        SOURCE,
        "else empty(subject=\"\")",
        "else empty(subject=\"\") keep",
    );
    let app = App::new("account-secret-keep", &kept_secret, Some(MANIFEST));
    let compiled = compile_path_collection_mapped(&app.source())
        .expect("account-partitioned app admits keep on secret-bearing resource");
    assert!(compiled
        .plan
        .plan()
        .resources
        .iter()
        .any(|r| compiled.plan.plan().str(r.name) == "profile" && r.keep));
}

#[test]
fn auth_manifest_refuses_insecure_or_unknown_fields() {
    for (key, value) in [
        ("issuer", serde_json::json!("http://example.com")),
        ("issuer", serde_json::json!("http://localhost.example.com")),
        ("issuer", serde_json::json!("https://name@example.com")),
        (
            "tokenEndpoint",
            serde_json::json!("https://example.com/token#secret"),
        ),
        ("authorizationEndpoint", serde_json::json!("https://")),
        ("callback", serde_json::json!("HtTpS:/oauth")),
        ("callback", serde_json::json!("ftp:/oauth")),
        ("callback", serde_json::json!("wss:/oauth")),
        ("callback", serde_json::json!("mailto:/oauth")),
        (
            "callback",
            serde_json::json!("com.exact.notebook://user@example.com"),
        ),
        ("scopes", serde_json::json!(["open id"])),
        ("scopes", serde_json::json!([])),
        ("secret", serde_json::json!("..")),
        ("secret", serde_json::json!("a\nsecret.keep b")),
        ("invalid", serde_json::json!(true)),
    ] {
        let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
        manifest["auth"][key] = value;
        let app = App::new(key, SOURCE, Some(&manifest.to_string()));
        let refused = Manifest::read(&app.0).unwrap_err();
        assert!(refused.contains(key), "{refused}");
    }
}

#[test]
fn pkce_manifest_matches_the_browser_corpus() {
    let cases: Vec<(&str, bool, serde_json::Value)> =
        serde_json::from_str(include_str!("fixtures/account/pkce-cases.json")).unwrap();
    for (field, valid, value) in cases {
        let keys: &[_] = match field {
            "endpoint" => &["issuer", "authorizationEndpoint", "tokenEndpoint"],
            "callback-query" => &["callback"],
            _ => &[field],
        };
        for &key in keys {
            let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
            manifest["auth"][key] = value.clone();
            let app = App::new("pkce-corpus", SOURCE, Some(&manifest.to_string()));
            let result = Manifest::read(&app.0);
            if valid {
                assert!(result.unwrap().auth().unwrap().is_some(), "{key}: {value}");
            } else {
                let refusal = result.unwrap_err();
                assert!(refusal.contains(key), "{key}: {value}: {refusal}");
            }
        }
    }
}

/// `auth.web` admits only paths on the page's own origin (LLP 1172.009 E5): another origin, a
/// scheme, a protocol-relative or relative URL, a dot segment, an escape or a fragment is
/// refused when the manifest is read, for every endpoint.
#[test]
fn web_cookie_session_admits_only_same_origin_paths() {
    let cases: Vec<(bool, String)> =
        serde_json::from_str(include_str!("fixtures/account/web-cases.json")).unwrap();
    let web = serde_json::json!({
        "kind": "cookie-session",
        "session": "/auth/session",
        "signIn": "/auth/sign-in",
        "signOut": "/auth/sign-out"
    });
    for (valid, url) in cases {
        for key in ["session", "signIn", "signOut"] {
            let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
            manifest["auth"]["web"] = web.clone();
            manifest["auth"]["web"][key] = url.clone().into();
            let app = App::new("web-cookie", SOURCE, Some(&manifest.to_string()));
            let read = Manifest::read(&app.0).and_then(|m| m.auth().map(|_| m));
            let refusal = Manifest::web_account_refusal(&manifest);
            if valid {
                read.unwrap();
                assert_eq!(refusal, None, "{key}: {url}");
                let web = contract::web_auth(&manifest).unwrap().unwrap();
                assert!([web.session, web.sign_in, web.sign_out].contains(&url));
            } else {
                let why = read.unwrap_err();
                assert!(why.contains(key), "{key}: {url}: {why}");
                assert!(
                    refusal.is_some_and(|(why, _)| why.contains(key)),
                    "{key}: {url}"
                );
            }
        }
    }
}

/// Native PKCE without `auth.web` stays refused on the web, and `auth.web` needs its kind,
/// its three paths and nothing else, beside a valid `auth.issuer`.
#[test]
fn web_cookie_session_needs_its_kind_and_paths() {
    let manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    let (message, fix) = Manifest::web_account_refusal(&manifest).unwrap();
    assert!(message.contains("account sign-in is not yet supported on the web target"));
    assert!(
        fix.contains("auth.web") && fix.contains("native host"),
        "{fix}"
    );
    let web = serde_json::json!({
        "kind": "cookie-session",
        "session": "/auth/session",
        "signIn": "/auth/sign-in",
        "signOut": "/auth/sign-out"
    });
    for (edit, refused) in [
        ("kind", Some(serde_json::json!("oauth2-pkce"))),
        ("signOut", None),
        ("extra", Some(serde_json::json!("/x"))),
    ] {
        let mut manifest = manifest.clone();
        manifest["auth"]["web"] = web.clone();
        match refused {
            Some(value) => manifest["auth"]["web"][edit] = value,
            None => {
                manifest["auth"]["web"]
                    .as_object_mut()
                    .unwrap()
                    .remove(edit);
            }
        }
        let why = contract::web_auth(&manifest).unwrap_err();
        assert!(why.contains(edit), "{edit}: {why}");
        assert!(Manifest::web_account_refusal(&manifest).is_some(), "{edit}");
    }
    // The configured issuer keys each account's partition and is the one other origin a
    // sign-in may continue to, so `auth.web` needs a valid one.
    let mut with_web = manifest.clone();
    with_web["auth"]["web"] = web;
    assert_eq!(
        contract::web_auth(&with_web).unwrap().unwrap().issuer,
        "http://127.0.0.1:8787"
    );
    for issuer in [
        serde_json::json!(null),
        serde_json::json!("http://issuer.example"),
    ] {
        let mut manifest = with_web.clone();
        manifest["auth"]["issuer"] = issuer;
        let why = contract::web_auth(&manifest).unwrap_err();
        assert!(why.contains("auth.issuer"), "{why}");
    }
}

#[test]
fn both_loopback_issue_hosts_admit_a_port() {
    let fixture = repository().join("contract/tests/fixtures/account/app.contract");
    let root = fixture.parent().unwrap();
    assert_eq!(
        Manifest::read(root)
            .unwrap()
            .auth()
            .unwrap()
            .unwrap()
            .issuer,
        "http://127.0.0.1:8787"
    );
    compile_path_collection_mapped(&fixture).unwrap();
    let local = MANIFEST.replace("127.0.0.1", "localhost");
    let app = App::new("localhost", SOURCE, Some(&local));
    assert_eq!(
        Manifest::read(&app.0)
            .unwrap()
            .auth()
            .unwrap()
            .unwrap()
            .issuer,
        "http://localhost:8787"
    );
    compile_path_collection_mapped(&app.source()).unwrap();
}

#[test]
fn a_bake_does_not_distribute_the_build_hosts_account() {
    const SUBJECT: &str = "build-host-only-account-subject";
    use exact_plan::{ResourcesId, Value};
    struct SignedIn<'a>(&'a std::cell::RefCell<Vec<String>>);
    impl exact_data_seam::DataSource for SignedIn<'_> {
        fn query(
            &mut self,
            source: &str,
            args: &[Value],
        ) -> Result<Value, exact_data_seam::DataError> {
            self.0.borrow_mut().push(source.into());
            Ok(Value::record(match source {
                "exactAccount" => vec![Value::str("signed-in"), Value::str(SUBJECT)],
                "notesFor" | "sharedNotes" => {
                    assert_eq!(args, [Value::str(SUBJECT)]);
                    vec![Value::str(SUBJECT)]
                }
                "signedInNotes" => vec![Value::str(SUBJECT)],
                "pickedNotes" => {
                    assert_eq!(args, [Value::str("")]);
                    vec![Value::str(SUBJECT)]
                }
                "publicNotes" => vec![Value::str("public")],
                _ => panic!("unexpected source {source}"),
            }))
        }
    }
    let plan = contract::compile(include_str!("fixtures/account/dependent.contract")).unwrap();
    let subject_count = |plan: &exact_plan::Plan| {
        plan.encode()
            .windows(SUBJECT.len())
            .filter(|w| *w == SUBJECT.as_bytes())
            .count()
    };
    let mut previous = exact_plan::builder::PlanBuilder::from_plan(plan.clone());
    for (i, fields, args) in [
        (
            0,
            vec![Value::str("signed-in"), Value::str(SUBJECT)],
            vec![],
        ),
        (1, vec![Value::str(SUBJECT)], vec![Value::str(SUBJECT)]),
        (2, vec![Value::str(SUBJECT)], vec![]),
        (3, vec![Value::str(SUBJECT)], vec![Value::str(SUBJECT)]),
        (4, vec![Value::str(SUBJECT)], vec![Value::str("")]),
    ] {
        previous.set_resource_initial(ResourcesId(i), &Value::record(fields));
        previous.set_resource_initial_args(ResourcesId(i), &args);
    }
    let previous = previous.finish().unwrap();
    assert_eq!(subject_count(&previous), 7);
    for (rebake, input) in [(false, plan), (true, previous)] {
        let asked = std::cell::RefCell::new(Vec::new());
        let baked = contract::bake(input, SignedIn(&asked)).unwrap();
        assert_eq!(subject_count(&baked), 0);
        for row in &baked.resources[..5] {
            assert_eq!((row.initial.len, row.initial_args.len), (0, 0));
        }
        assert_ne!(baked.resources[5].initial.len, 0);
        if !rebake {
            let mut asked = asked.into_inner();
            asked.sort_unstable();
            assert_eq!(
                asked,
                [
                    "exactAccount",
                    "notesFor",
                    "pickedNotes",
                    "publicNotes",
                    "sharedNotes",
                    "signedInNotes"
                ]
            );
        }
    }
}

#[test]
fn missing_auth_in_an_import_names_the_imported_resource() {
    let app = App::new(
        "imported-account",
        "use Profile from \"./profile.contract\"\ncomponent App\n  view\n    Profile()\n",
        None,
    );
    let imported = app.0.join("profile.contract");
    std::fs::write(
        &imported,
        "type Account = {\n  state: string,\n}\ncomponent Profile:\n  resource account = exactAccount() as shape Account\n  view:\n    text account.state\n",
    )
    .unwrap();
    let imported_path = imported.canonicalize().unwrap();
    let refusal = compile_path_ported(&app.source())
        .err()
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(refusal.id, "app-auth-required");
    assert_eq!(refusal.file.as_deref(), Some(imported_path.as_path()));
    assert_eq!(refusal.span.line, 5);

    std::fs::write(app.0.join("app.json"), MANIFEST).unwrap();
    let refusal = compile_path_ported(&app.source())
        .err()
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(refusal.id, "type-child-resource");
    std::fs::remove_file(app.0.join("app.json")).unwrap();

    std::fs::write(
        app.source(),
        "component App\n  members \"./profile.contract\"\n  view\n    text account.state\n",
    )
    .unwrap();
    std::fs::write(
        &imported,
        "type Account = {\n  state: string,\n}\nmembers App:\n  resource account = exactAccount() as shape Account\n",
    )
    .unwrap();
    let refusal = compile_path_ported(&app.source())
        .err()
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(refusal.id, "app-auth-required", "{refusal}");
    assert_eq!(refusal.file.as_deref(), Some(imported_path.as_path()));
    assert_eq!(refusal.span.line, 5);
}

#[test]
fn sign_in_guide_grants_an_extra_header_secret() {
    let guide = include_str!("../../docs/site/pages/sign-in.md");
    let example = |info: &str| {
        let (_, rest) = guide
            .split_once(&format!("```{info}\n"))
            .unwrap_or_else(|| panic!("missing {info} in the sign-in guide"));
        rest.split_once("\n```").unwrap().0
    };
    let source = mutate(
        SOURCE,
        "  header ",
        "  header \"X-Device-Key\" \"{secret:device.key}\"\n  header ",
    );
    let manifest = example("json app.json");
    let mut misplaced: serde_json::Value = serde_json::from_str(manifest).unwrap();
    misplaced["grants"] = serde_json::json!(["secret.keep device.key"]);
    let app = App::new("guide-grants", &source, Some(&misplaced.to_string()));
    let compile = || compile_path_collection_mapped(&app.source());
    assert_eq!(compile().err().unwrap().id, "app-auth-source-secret");

    std::fs::write(app.0.join("app.json"), manifest).unwrap();
    let ts = app.0.join("app.ts");
    std::fs::write(&ts, example("ts app.ts")).unwrap();
    compile().unwrap();

    std::fs::remove_file(ts).unwrap();
    let data = app.0.join("data");
    std::fs::create_dir_all(data.join("src")).unwrap();
    std::fs::write(data.join("Cargo.toml"), "[package]\nname = \"data\"\n").unwrap();
    let rust = example("rust data/src/lib.rs");
    std::fs::write(data.join("src/lib.rs"), rust).unwrap();
    compile().unwrap();
}

#[test]
fn explicit_secret_grant_must_come_from_data_grants() {
    let source = mutate(SOURCE, "secret:auth.access_token", "secret:other.token");
    let app = App::new("other-grant", &source, Some(MANIFEST));
    let typescript = app.0.join("app.ts");
    std::fs::write(
        &typescript,
        "namespace Nested {\n  export const grants = 'secret.keep other.token';\n}\n",
    )
    .unwrap();
    assert_eq!(
        compile_path_collection_mapped(&app.source())
            .err()
            .unwrap()
            .id,
        "app-auth-source-secret"
    );
    std::fs::write(
        &typescript,
        "export const grants: string = 'secret.keep other.token';\n",
    )
    .unwrap();
    compile_path_collection_mapped(&app.source()).unwrap();
    std::fs::write(&typescript, "const label = 'secret.keep other.token';\n").unwrap();
    let refused = compile_path_collection_mapped(&app.source()).err().unwrap();
    assert_eq!(refused.id, "app-auth-source-secret");
    let declaration = "export const grants =\n  'secret.keep other.token';\n";
    std::fs::write(app.0.join("example.ts"), declaration).unwrap();
    let refused = compile_path_collection_mapped(&app.source()).err().unwrap();
    assert_eq!(refused.id, "app-auth-source-secret");

    for spec in [
        "'# secret.keep other.token'",
        "'\\u0023 secret.keep other.token'",
        "'secret.keep other.token\\ninvalid.grant'",
        "'secret.keep other.token'.replace('other.token', 'auth.access_token')",
    ] {
        std::fs::write(&typescript, format!("export const grants = {spec};\n")).unwrap();
        let refused = compile_path_collection_mapped(&app.source()).err().unwrap();
        assert_eq!(refused.id, "app-auth-source-secret", "{spec}");
    }

    std::fs::write(
        &typescript,
        "export const grants = '# comment\\nsecret.keep other.token';\n",
    )
    .unwrap();
    compile_path_collection_mapped(&app.source()).unwrap();

    std::fs::write(&typescript, declaration).unwrap();
    compile_path_collection_mapped(&app.source()).unwrap();

    std::fs::remove_file(typescript).unwrap();
    std::fs::create_dir_all(app.0.join("data/src")).unwrap();
    std::fs::write(
        app.0.join("data/Cargo.toml"),
        "[package]\nname = \"data\"\n",
    )
    .unwrap();
    let grants = "pub fn grants() -> &'static str {\n  \"secret.keep other.token\"\n}\n";
    // A provider only a test build links approves nothing.
    for inactive in [
        format!("#[cfg(test)]\n{grants}"),
        format!("#[cfg(test)]\nmod tests {{\n{grants}}}\n"),
        format!("mod tests {{\n#![cfg(test)]\n{grants}}}\n"),
        format!("#![cfg(test)]\n{grants}"),
        format!("#![cfg /* note */ (test)]\n{grants}"),
        format!("#![cfg // note\n(test)]\n{grants}"),
        format!("#! /* note */ [cfg(test)]\n{grants}"),
        format!("# /* note */ [cfg(test)]\n{grants}"),
        format!("mod tests {{\n# /* note */ ! // note\n[cfg(test)]\n{grants}}}\n"),
        format!("# /* note */\u{200E}[cfg(test)]\n{grants}"),
        format!("#\u{200F}!\u{200E}/* note */\u{200F}[\u{200E}cfg\u{200F}(test)]\n{grants}"),
        format!("#[cfg(not(not(test)))]\n{grants}"),
        format!("#[cfg(not(not(\u{200E}test)))]\n{grants}"),
    ] {
        std::fs::write(app.0.join("data/src/lib.rs"), &inactive).unwrap();
        let refused = compile_path_collection_mapped(&app.source()).err().unwrap();
        assert_eq!(refused.id, "app-auth-source-secret", "{inactive}");
    }
    std::fs::write(app.0.join("data/src/lib.rs"), grants).unwrap();
    compile_path_collection_mapped(&app.source()).unwrap();
}

#[test]
fn account_statement_call_resolves_an_action_prop_before_a_source() {
    let source = r#"component App
  state signedIn = false
  action mark
    signedIn = true
  view
    Child(exactSignIn=mark)
component Child
  props
    exactSignIn: action
  action press
    exactSignIn()
  view
    button "Sign in" press=press
"#;
    let app = App::new("action-prop", source, None);
    compile_path_ported(&app.source()).unwrap();

    let source = mutate(source, "Child(exactSignIn=mark)", "Child(onSignIn=mark)");
    let source = mutate(&source, "exactSignIn: action", "onSignIn: action");
    let app = App::new("unbound-statement", &source, None);
    let refused = compile_path_ported(&app.source())
        .err()
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(refused.id, "type-account-send");
    assert!(refused.message.contains("send attempt = exactSignIn()"));
}

#[test]
fn account_sources_alone_still_require_the_auth_manifest() {
    for name in ["exactAccount", "exactSignIn", "exactSignOut"] {
        let declaration = if name == "exactAccount" {
            format!("  resource account = {name}() as shape Account\n")
        } else {
            format!(
                "  mutation attempt as shape Outcome\n  action try\n    send attempt = {name}()\n"
            )
        };
        let source = format!("type Account = {{\n  state: string, }}\ntype Outcome = {{\n  ok: bool, }}\ncomponent App:\n{declaration}  view:\n    text \"Hello\"\n");
        let app = App::new(name, &source, None);
        let refused = compile_path_ported(&app.source())
            .err()
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        assert_eq!(refused.id, "app-auth-required");
        assert!(refused.message.contains(name), "{refused:?}");
        assert_eq!(
            refused.span.line as usize,
            source.lines().position(|line| line.contains(name)).unwrap() + 1
        );
    }
}

#[test]
fn account_envelope_carries_projected_origin_order_and_checks_policy() {
    let source = mutate(SOURCE, "order (id)", "order (title desc)");
    let app = App::new("projected-account", &source, Some(MANIFEST));
    let compiled = compile_path_collection_mapped(&app.source()).unwrap();
    let (plan, partition) = admit_account(&compiled.envelope).unwrap();
    assert_eq!(plan, compiled.plan);
    assert!(matches!(
        plan.declaration().projected_order(),
        Some((_, true))
    ));
    assert_eq!(partition, AccountPartition::keep_sealed());

    let mut invalid_policy = compiled.envelope;
    let settings = &mut invalid_policy[16..17];
    assert_eq!(
        settings[0],
        exact_plan::collection::ACCOUNT_POLICY_KEEP_SEALED
    );
    settings[0] ^= 0x80;
    assert_eq!(
        CollectionPlan::decode_account(&invalid_policy, Admission::Open, CollectionPlan::decode),
        Err(Error::Collection {
            name: "notes".into(),
            reason: Refusal::AccountPolicy
        })
    );
}

#[test]
fn account_names_cannot_declare_http_sources() {
    for name in ["exactAccount", "exactSignIn", "exactSignOut"] {
        let source = format!(
            "{SOURCE}\nsource {name}() as shape Account\n  url \"https://example.com/account\"\n"
        );
        let app = App::new(&format!("reserved-{name}"), &source, Some(MANIFEST));
        let error = compile_path_collection_mapped(&app.source()).err().unwrap();
        assert_eq!(error.id, "source-declared-taken");
        assert!(error.message.contains(name), "{error:?}");
    }
}

#[test]
fn legacy_scope_is_accepted_without_selecting_pkce() {
    let source = "component App\n  view\n    text \"Hello\"\n";
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["auth"] = serde_json::json!({"scope": "atproto"});
    let app = App::new("legacy-scope", source, Some(&manifest.to_string()));
    assert!(Manifest::read(&app.0).unwrap().auth().unwrap().is_none());
    compile_path_ported(&app.source()).unwrap();

    std::fs::write(app.source(), SOURCE).unwrap();
    let error = compile_path_collection_mapped(&app.source()).err().unwrap();
    assert_eq!(error.id, "app-auth-required");
}

#[test]
fn local_function_resolves_before_account_source_diagnostic() {
    let source =
        "fn exactAccount() -> string = \"local\"\ncomponent App:\n  view:\n    text exactAccount()\n";
    let app = App::new("local-function", source, None);
    let PortCompiled::Ordinary(plan, _) = compile_path_ported(&app.source()).unwrap() else {
        panic!("a local function cannot select a collection");
    };
    assert!(plan.sources.is_empty());
    assert!(plan
        .encode()
        .windows(b"local".len())
        .any(|bytes| bytes == b"local"));
}

#[test]
fn account_readers_keep_their_own_projections() {
    let source = "type State = {\n  state: string,\n}\ntype Subject = {\n  subject: string,\n}\ncomponent App:\n  resource state = exactAccount() as shape State\n  resource subject = exactAccount() as shape Subject\n  view:\n    text state.state + subject.subject\n";
    let app = App::new("per-reader", source, Some(MANIFEST));
    let PortCompiled::Ordinary(plan, _) = compile_path_ported(&app.source()).unwrap() else {
        panic!("these readers do not declare a collection");
    };
    assert_eq!(plan.resources.len(), 2);
    assert_eq!(plan.sources.len(), 1);
    let fields: Vec<_> = plan
        .resources
        .iter()
        .map(|r| {
            let [field] = plan
                .type_(r.ty)
                .fields
                .iter()
                .collect::<Vec<_>>()
                .try_into()
                .unwrap();
            plan.str(plan.field(field).name)
        })
        .collect();
    assert_eq!(fields, ["state", "subject"]);
}

#[test]
fn typescript_declarations_only_require_app_exports() {
    let source = "type Account = {\n  state: string,\n}\ntype Outcome = {\n  ok: bool,\n}\ncomponent App:\n  resource account = exactAccount() as shape Account\n  resource own = appSource() as shape Account\n  mutation outcome as shape Outcome\n  action signIn:\n    send outcome = exactSignIn()\n  view:\n    text account.state + own.state\n";
    let app = App::new("typescript-exports", source, Some(MANIFEST));
    std::fs::write(
        app.0.join("app.ts"),
        "export const appSource = () => ({state: 'local'});\n",
    )
    .unwrap();
    let plan = contract::compile_path(&app.source()).unwrap();
    let declarations = contract::typescript(&plan).unwrap();
    assert!(declarations.contains("export appSource:"));
    assert!(declarations.contains("export type MutationSource = never;"));
    for name in ["exactAccount", "exactSignIn", "exactSignOut"] {
        assert!(
            !declarations.contains(name),
            "{name} in app.ts declarations"
        );
    }
}

#[test]
fn account_envelope_rejects_an_http_row_for_each_host_account_name() {
    let path = repository().join("contract/tests/fixtures/account/app.contract");
    let compiled = compile_path_collection_mapped(&path).unwrap();
    let declaration = compiled.plan.declaration();
    let first_len = u32::from_le_bytes(compiled.envelope[12..16].try_into().unwrap()) as usize;
    let inner_start = 16 + first_len;
    assert_eq!(
        compiled.envelope.len() - inner_start - 4,
        u32::from_le_bytes(
            compiled.envelope[inner_start..inner_start + 4]
                .try_into()
                .unwrap()
        ) as usize
    );
    for name in ["exactAccount", "exactSignIn", "exactSignOut"] {
        let mut inner = compiled.plan.plan().clone();
        let account_id = inner
            .sources
            .iter()
            .position(|row| inner.str(row.name) == name)
            .unwrap();
        assert_eq!(inner.fetches.len(), 1);
        inner.fetches[0].source = exact_plan::SourcesId(account_id as u32);
        let plain = CollectionPlan::encode(&inner, std::slice::from_ref(declaration)).unwrap();
        CollectionPlan::decode(&plain, Admission::Open).unwrap();
        let mut envelope = compiled.envelope[..inner_start].to_vec();
        envelope.extend((plain.len() as u32).to_le_bytes());
        envelope.extend(plain);
        let refusal = Error::Collection {
            name: "notes".into(),
            reason: Refusal::AccountFetch(name.into()),
        };
        assert_eq!(
            CollectionPlan::decode_account(&envelope, Admission::Open, CollectionPlan::decode),
            Err(refusal)
        );
    }
}

#[test]
fn precompiled_account_resources_refuse_private_fields_and_wrong_types() {
    use exact_plan::{StrId, TypeKind};
    let path = repository().join("contract/tests/fixtures/account/app.contract");
    let compiled = compile_path_collection_mapped(&path).unwrap();
    let first_len = u32::from_le_bytes(compiled.envelope[12..16].try_into().unwrap()) as usize;
    let mut envelope = compiled.envelope[..16 + first_len].to_vec();
    for (name, kind) in [("accessToken", TypeKind::String), ("error", TypeKind::Bool)] {
        let mut inner = compiled.plan.plan().clone();
        let row = inner
            .resources
            .iter()
            .find(|row| inner.str(row.source) == "exactAccount")
            .unwrap();
        let field = inner
            .type_(row.ty)
            .fields
            .iter()
            .find(|&id| inner.str(inner.field(id).name) == "error")
            .unwrap();
        let ty = inner.types.iter().position(|row| row.kind == kind).unwrap();
        let name_id = StrId(inner.strings.len() as u32);
        inner.strings.push(name);
        inner.fields[field.0 as usize].name = name_id;
        inner.fields[field.0 as usize].ty = exact_plan::TypesId(ty as u32);
        let body =
            CollectionPlan::encode(&inner, std::slice::from_ref(compiled.plan.declaration()))
                .unwrap();
        assert!(CollectionPlan::decode_flat(&body, Admission::Open).is_ok());
        envelope.truncate(16 + first_len);
        envelope.extend((body.len() as u32).to_le_bytes());
        envelope.extend(body);
        assert_eq!(
            CollectionPlan::decode_account(&envelope, Admission::Open, CollectionPlan::decode_flat),
            Err(Error::Collection {
                name: "notes".into(),
                reason: Refusal::AccountProjection
            }),
            "{name}: {kind:?}"
        );
    }
}

#[test]
fn account_only_app_keeps_only_the_design_tokens_it_uses() {
    let source = r#"type Account = {
  state: string,
}
component App:
  resource account = exactAccount() as shape Account
  view:
    text account.state color="used"
"#;
    let app = App::new("design-tokens", source, Some(MANIFEST));
    std::fs::write(
        app.0.join("app.forma"),
        "forma shelf\n\ntheme\n  used = #c8102e\n  unused = #123456\n",
    )
    .unwrap();
    let plan = contract::compile_path(&app.source()).unwrap();
    assert_eq!(
        plan.theme
            .iter()
            .map(|t| plan.str(t.name))
            .collect::<Vec<_>>(),
        ["used"]
    );

    std::fs::write(app.0.join("app.ts"), "export const grants = '';\n").unwrap();
    let plan = contract::compile_path(&app.source()).unwrap();
    let mut names: Vec<_> = plan.theme.iter().map(|t| plan.str(t.name)).collect();
    names.sort_unstable();
    assert_eq!(names, ["unused", "used"]);
}
