use crate::{build, Build};
use std::{fs, path::Path};

const RESOURCE: &str = "resource answer = countLetters(\"aaaaaabc\") as shape number";

fn fixture() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../apps/web-fixture/data"
    ))
}

fn publish(app: &Path, out: &Path, development: bool) -> exact_op::Envelope {
    build(&Build {
        app: app.into(),
        out: out.into(),
        development,
        fragment: None,
    })
}

fn copy_fixture(app: &Path, declaration: &str) {
    fs::create_dir(app).unwrap();
    for file in ["app.json", "app.ts"] {
        fs::copy(fixture().join(file), app.join(file)).unwrap();
    }
    let contract = fs::read_to_string(fixture().join("app.contract")).unwrap();
    assert_eq!(contract.matches(RESOURCE).count(), 1);
    fs::write(
        app.join("app.contract"),
        contract.replacen(RESOURCE, declaration, 1),
    )
    .unwrap();
}

fn refused(result: &exact_op::Envelope, id: &str, detail: &str, out: &Path) {
    assert_ne!(result.exit_code, 0, "unexpected publication");
    assert!(
        result.findings.iter().any(|finding| finding.id == id
            && finding.message.contains(detail)
            && finding.range.is_some()),
        "{:?}",
        result.findings
    );
    assert!(!out.exists(), "a refused build created its destination");
}

#[test]
#[ignore = "exports the source-free control for the main-thread trial"]
fn app_data_trial_control() {
    let control = std::path::PathBuf::from(std::env::var_os("EXACT_APP_DATA_TRIAL").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("control");
    copy_fixture(&app, "derive answer = 0");
    let result = publish(&app, &control, false);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let expected = ["404.html", "answer/index.html", "index.html"];
    let rows = result.result["files"].as_array().unwrap();
    assert_eq!(
        rows.iter()
            .map(|row| row["file"].as_str().unwrap())
            .collect::<Vec<_>>(),
        expected
    );
    for file in expected {
        let html = fs::read_to_string(control.join(file)).unwrap();
        assert!(!html.contains("<script"), "{file}");
        let row = rows.iter().find(|row| row["file"] == file).unwrap();
        println!("{row}");
    }
}

#[test]
fn seeded_source_free_publication_has_no_app_source_refusal() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("control");
    copy_fixture(&app, "derive answer = 0");
    let out = temp.path().join("accepted");
    let result = publish(&app, &out, false);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    assert!(out.join("answer/index.html").is_file());
}

const SPECIALIZATION: &str = "App source countLetters cannot be specialised";
const CARRIER: &str = "App source countLetters needs a carrier";
const MODULE: &str = include_str!("../../apps/web-fixture/data/app.ts");

fn answer_is(html: &str, expected: u32) -> bool {
    html.contains(&format!("data-testid=\"data-answer\">{expected}</div>"))
}

#[test]
fn app_data_publication_specializes_equal_arguments() {
    let temp = tempfile::tempdir().unwrap();
    for (mode, development) in [("release", false), ("development", true)] {
        let control = temp.path().join(format!("source-free-{mode}"));
        let answer = if development { 6 } else { 0 };
        let constant = format!("derive answer = {answer}");
        // Keep the development reader's source offsets comparable.
        copy_fixture(
            &control,
            &format!("{constant:width$}", width = RESOURCE.len()),
        );
        let static_site = temp.path().join(format!("control-{mode}"));
        let source_free = publish(&control, &static_site, development);
        assert_eq!(source_free.exit_code, 0, "{:?}", source_free.findings);
        let out = temp.path().join(mode);
        let result = publish(fixture(), &out, development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let html = fs::read_to_string(out.join("answer/index.html")).unwrap();
        assert!(answer_is(&html, 6), "{html}");
        let files = result.result["files"].as_array().unwrap();
        let mut expected = vec!["404.html", "answer/index.html", "index.html"];
        if development {
            expected.insert(3, "provenance.json");
        }
        assert_eq!(
            files
                .iter()
                .map(|file| file["file"].as_str().unwrap())
                .collect::<Vec<_>>(),
            expected
        );
        for path in ["index.html", "404.html"] {
            let published = fs::read_to_string(out.join(path)).unwrap();
            let expected = fs::read_to_string(static_site.join(path)).unwrap();
            let difference = published
                .bytes()
                .zip(expected.bytes())
                .position(|(a, b)| a != b);
            assert!(
                difference.is_none() && published.len() == expected.len(),
                "{mode}/{path} differs at {difference:?}, {} vs {} bytes",
                published.len(),
                expected.len()
            );
        }
        if !development {
            assert!(!html.contains("<script"), "{html}");
            let limit: toml::Table =
                toml::from_str(include_str!("../ratchets/app_data.toml")).unwrap();
            let row = &limit["app_data"];
            for key in ["raw", "brotli"] {
                let total: u64 = files.iter().map(|file| file[key].as_u64().unwrap()).sum();
                assert!(
                    total <= row[key].as_integer().unwrap() as u64,
                    "{key}: {total}"
                );
            }
            assert_eq!(row["script"].as_integer(), Some(0));
            println!("APP_DATA_PUBLICATION {files:?}");
        }
    }
}

#[test]
fn app_data_refuses_ineligible_functions_and_carried_calls_by_name() {
    let temp = tempfile::tempdir().unwrap();
    for (index, module) in [
        format!("import './read-clock.ts';\n{MODULE}"),
        format!("const boot = Date.now();\n{MODULE}"),
        MODULE.replace("return total;", "return total + Date.now();"),
        MODULE.replace("return total;", "return total + Math.random();"),
        MODULE.replace("return total;", "return total + localStorage.length;"),
        MODULE.replace("return total;", "fetch('/rows'); return total;"),
        MODULE.replace(
            "return total;",
            "navigator.credentials.get({}); return total;",
        ),
        format!(
            "let last = 0;\n{}",
            MODULE.replace("return total;", "return last += total;")
        ),
        format!("/* {MODULE} */\nexport function countLetters() {{ return Date.now(); }}"),
    ]
    .into_iter()
    .enumerate()
    {
        let app = temp.path().join(format!("ineligible-{index}"));
        copy_fixture(&app, RESOURCE);
        fs::write(app.join("read-clock.ts"), "Date.now();").unwrap();
        fs::write(app.join("app.ts"), module).unwrap();
        for development in [false, true] {
            let out = temp.path().join("refused");
            refused(
                &publish(&app, &out, development),
                "web.static-required",
                SPECIALIZATION,
                &out,
            );
        }
    }
    for (index, declaration) in [
        r#"resource answer = countLetters(searchParam(top(nav), "q")) as shape number"#,
        "state text = \"aaaaaabc\"\n  action write(newText: string)\n    text = newText\n  resource answer = countLetters(text) as shape number",
        "action refreshAnswer\n    refresh answer\n  resource answer = countLetters(\"aaaaaabc\") as shape number",
    ].into_iter().enumerate() {
        let app = temp.path().join(format!("variable-{index}"));
        copy_fixture(&app, declaration);
        for development in [false, true] {
            let out = temp.path().join("refused");
            refused(&publish(&app, &out, development), "web.static-required", CARRIER, &out);
        }
    }
}

#[test]
fn seeded_app_data_bakes_the_module_answer_and_keeps_a_previous_publication() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("changed-module");
    copy_fixture(&app, RESOURCE);
    let initial_out = temp.path().join("initial");
    let original = publish(&app, &initial_out, false);
    assert_eq!(original.exit_code, 0, "{:?}", original.findings);
    let before = fs::read(initial_out.join("answer/index.html")).unwrap();
    assert_eq!(MODULE.matches("=== 97").count(), 1);
    fs::write(app.join("app.ts"), MODULE.replacen("=== 97", "=== 98", 1)).unwrap();
    let changed_out = temp.path().join("changed");
    let changed = publish(&app, &changed_out, false);
    assert_eq!(changed.exit_code, 0, "{:?}", changed.findings);
    let html = fs::read_to_string(changed_out.join("answer/index.html")).unwrap();
    assert!(answer_is(&html, 1));
    assert!(
        !answer_is(&html, 6),
        "wrong-answer seed escaped the publication assertion"
    );
    assert_ne!(
        original.receipt.input["inputs_sha256"],
        changed.receipt.input["inputs_sha256"]
    );
    fs::write(
        app.join("app.ts"),
        "export function countLetters() { return Date.now(); }",
    )
    .unwrap();
    assert_ne!(publish(&app, &initial_out, false).exit_code, 0);
    assert_eq!(
        fs::read(initial_out.join("answer/index.html")).unwrap(),
        before
    );
    fs::write(app.join("app.ts"), MODULE).unwrap();
    let aborted = publish(&app, &initial_out, false);
    assert!(aborted
        .findings
        .iter()
        .any(|d| d.message.contains("Output already exists")));
    assert_eq!(
        fs::read(initial_out.join("answer/index.html")).unwrap(),
        before
    );
}

#[test]
#[ignore = "exports the actual development and release documents for the browser check"]
fn app_data_browser_publications() {
    let root = std::path::PathBuf::from(std::env::var_os("EXACT_APP_DATA_PRODUCT").unwrap());
    for (mode, development) in [("release", false), ("development", true)] {
        let result = publish(fixture(), &root.join(mode), development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    }
}

#[test]
fn app_data_projects_settled_status_and_leaves_authored_text_alone() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("status");
    copy_fixture(&app, RESOURCE);
    let path = app.join("app.contract");
    let contract = fs::read_to_string(&path).unwrap();
    let at = "        link href=path(\"quiet\")";
    assert_eq!(contract.matches(at).count(), 1);
    let status = r#"        text "export function countLetters" testId="authored-module-text"
        text `${current(answer)}:${pending(answer)}:${failed(answer)}` testId="settled-status"
"#;
    fs::write(&path, contract.replacen(at, &format!("{status}{at}"), 1)).unwrap();
    for development in [false, true] {
        let out = temp.path().join(if development {
            "development"
        } else {
            "release"
        });
        let result = publish(&app, &out, development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let html = fs::read_to_string(out.join("answer/index.html")).unwrap();
        assert!(html.contains("true:false:false"));
        assert!(html.contains("export function countLetters"));
    }
}

fn rust_fixture(app: &Path) {
    copy_fixture(app, RESOURCE);
    for path in ["rust", "rust/src"] {
        fs::create_dir(app.join(path)).unwrap();
    }
    let file = "rust/src/lib.rs";
    fs::copy(fixture().join(file), app.join(file)).unwrap();
    let package = fixture().join("rust");
    let manifest = fs::read_to_string(package.join("Cargo.toml")).unwrap();
    let mut manifest: toml::Table = manifest.parse().unwrap();
    for (_, row) in manifest["dependencies"].as_table_mut().unwrap().iter_mut() {
        let path = package
            .join(row["path"].as_str().unwrap())
            .canonicalize()
            .unwrap();
        row.as_table_mut()
            .unwrap()
            .insert("path".into(), path.to_str().unwrap().into());
    }
    fs::write(app.join("rust/Cargo.toml"), manifest.to_string()).unwrap();
    fs::copy(fixture().join("app.rust.json"), app.join("app.json")).unwrap();
    fs::remove_file(app.join("app.ts")).unwrap();
}

#[test]
#[ignore = "requires the optional exact-web-bake executable"]
fn rust_app_data_publishes_the_typescript_content_in_both_modes() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("data");
    rust_fixture(&app);
    // Keep the app identity and source offsets equal for development HTML.
    for development in [false, true] {
        let mode = usize::from(development);
        let ts = temp.path().join(format!("ts-{mode}"));
        let wasm = temp.path().join(format!("wasm-{mode}"));
        let reference = publish(fixture(), &ts, development);
        assert_eq!(reference.exit_code, 0, "{:?}", reference.findings);
        let result = publish(&app, &wasm, development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        for file in ["index.html", "404.html", "answer/index.html"] {
            let expected = fs::read(ts.join(file)).unwrap();
            assert_eq!(fs::read(wasm.join(file)).unwrap(), expected, "{file}");
        }
        let receipt = &result.receipt.input["app_data_wasm_sha256"];
        assert_eq!(receipt.as_str().map(str::len), Some(64), "{receipt}");
        if !development {
            assert!(!fs::read_to_string(wasm.join("answer/index.html"))
                .unwrap()
                .contains("<script"));
        }
    }
}

fn replace_one(text: &str, anchor: &str, replacement: &str) -> String {
    assert_eq!(text.matches(anchor).count(), 1, "anchor {anchor:?}");
    text.replacen(anchor, replacement, 1)
}

#[test]
#[ignore = "requires the optional exact-web-bake executable"]
fn seeded_rust_app_data_refuses_requests_snapshots_history_and_type_mismatch() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("data");
    rust_fixture(&app);
    let source = app.join("rust/src/lib.rs");
    let entry = app.join("app.contract");
    let original_rust = fs::read_to_string(&source).unwrap();
    let original_contract = fs::read_to_string(&entry).unwrap();
    let implementation = "impl DataSource for Letters {";
    let answer = |store: &str, body: &str| {
        format!(
            "{implementation}\nfn answer(&mut self, {store}: &mut exact_data_seam::Store, _source: &str, _args: &[Value]) -> Result<exact_data_seam::request::Answer, DataError> {{ {body} }}"
        )
    };
    let request = replace_one(
        &original_rust,
        implementation,
        &answer(
            "_store",
            "Ok(exact_data_seam::request::Answer::Later(exact_data_seam::request::Request::get(\"https://example.test/rows\")))",
        ),
    );
    let snapshot = replace_one(
        &original_rust,
        implementation,
        &answer(
            "store",
            "Ok(Value::Number(if store.get(\"seen\").is_some() { 1.0 } else { 0.0 }).into())",
        ),
    );
    let counter = replace_one(
        &original_rust,
        "count(args, 97)",
        "{ use std::sync::atomic::{AtomicU32, Ordering}; static PRIVATE: AtomicU32 = AtomicU32::new(0); Ok(Value::Number(f64::from(PRIVATE.fetch_add(1, Ordering::Relaxed)))) }",
    );
    for (name, rust, shape, id, reason) in [
        (
            "makeRequest",
            request.as_str(),
            "number",
            "web.rust-bake-dispatch",
            "return host requests",
        ),
        (
            "readSnapshot",
            snapshot.as_str(),
            "number",
            "web.rust-bake-dispatch",
            "take a store snapshot",
        ),
        (
            "privateCounter",
            counter.as_str(),
            "number",
            "web.rust-bake-history",
            "Fresh and retained instance replies differ",
        ),
        (
            "wrongType",
            original_rust.as_str(),
            "string",
            "web.rust-bake-type",
            "string: a String was declared, and 6 answered",
        ),
    ] {
        fs::write(&source, replace_one(rust, "countLetters", name)).unwrap();
        let declaration = format!("resource answer = {name}(\"aaaaaabc\") as shape {shape}");
        fs::write(
            &entry,
            replace_one(&original_contract, RESOURCE, &declaration),
        )
        .unwrap();
        for development in [false, true] {
            let out = temp.path().join("refused");
            let result = publish(&app, &out, development);
            refused(&result, id, &format!("App source {name}:"), &out);
            assert!(
                result.findings.iter().any(|d| d.message.contains(reason)),
                "{:?}",
                result.findings
            );
            println!("{id}: {}", result.findings[0].message);
        }
    }

    fs::write(&entry, &original_contract).unwrap();
    fs::write(&source, &original_rust).unwrap();
    let out = temp.path().join("kept");
    let original = publish(&app, &out, false);
    assert_eq!(original.exit_code, 0, "{:?}", original.findings);
    let files = ["answer/index.html", "index.html", "404.html"];
    let before = files.map(|name| fs::read(out.join(name)).unwrap());
    fs::write(&source, counter).unwrap();
    let refused = publish(&app, &out, false);
    assert!(refused
        .findings
        .iter()
        .any(|d| d.id == "web.rust-bake-history"));
    assert_eq!(files.map(|name| fs::read(out.join(name)).unwrap()), before);

    fs::write(&source, &original_rust).unwrap();
    let aborted = publish(&app, &out, false);
    assert!(aborted
        .findings
        .iter()
        .any(|d| d.message.contains("Output already exists")));
    assert_eq!(files.map(|name| fs::read(out.join(name)).unwrap()), before);
}

#[test]
#[ignore = "exports actual Rust publications for the browser check"]
fn rust_app_data_exports_browser_publications() {
    let root = std::path::PathBuf::from(std::env::var_os("EXACT_APP_DATA_PRODUCT").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("data");
    rust_fixture(&app);
    for (mode, development) in [("release", false), ("development", true)] {
        let result = publish(&app, &root.join(mode), development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    }
}

#[test]
fn seeded_literal_bake_matches_the_runner_plan_bytes() {
    let plan = contract::compile_path(&fixture().join("app.contract")).unwrap();
    let mut source = super::Count::read("countLetters", MODULE.as_bytes()).unwrap();
    let original = contract::bake(plan.clone(), source.clone()).unwrap();
    let replacement = super::seed_literals(plan, &mut source, vec![super::Value::str("aaaaaabc")])
        .unwrap()
        .finish()
        .unwrap();
    assert_eq!(replacement.encode(), original.encode());
    let wrong = super::Value::str("bbbb");
    let resource = &replacement.resources[0];
    assert_ne!(
        replacement.bytes(resource.initial_args),
        super::Value::list(vec![wrong]).to_bytes()
    );
}

#[test]
#[ignore = "requires the optional exact-web-bake executable"]
fn rust_app_data_second_export_matches_the_same_typescript_form() {
    let temp = tempfile::tempdir().unwrap();
    let ts = temp.path().join("ts");
    let rust = temp.path().join("wasm");
    let declaration = replace_one(RESOURCE, "countLetters", "countOtherLetters");
    copy_fixture(&ts, &declaration);
    let module = replace_one(MODULE, "countLetters", "countOtherLetters");
    fs::write(ts.join("app.ts"), replace_one(&module, "=== 97", "=== 98")).unwrap();
    rust_fixture(&rust);
    let entry = fs::read_to_string(rust.join("app.contract")).unwrap();
    fs::write(
        rust.join("app.contract"),
        replace_one(&entry, RESOURCE, &declaration),
    )
    .unwrap();
    for development in [false, true] {
        let directory = temp.path().join(usize::from(development).to_string());
        let left = directory.join("ts");
        let right = directory.join("rust");
        for (app, out) in [(&ts, &left), (&rust, &right)] {
            let result = publish(app, out, development);
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        }
        let html = fs::read_to_string(left.join("answer/index.html")).unwrap();
        assert!(answer_is(&html, 1));
        assert_eq!(
            fs::read_to_string(right.join("answer/index.html")).unwrap(),
            html
        );
    }
}

#[test]
fn app_sources_bundle_app_ts_without_unused_exports() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    copy_fixture(&app, RESOURCE);
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"org.exact.fixture.data","name":"Letter count"},"modules":["app-sources"],"env":["TEST_COUNT_LETTER"]}"#,
    )
    .unwrap();
    fs::write(app.join(".env"), "TEST_COUNT_LETTER=a\n").unwrap();
    fs::write(
        app.join("app.ts"),
        r#"import { count } from './count'
export const unusedEntry = () => 'UNUSED_ENTRY_MARKER'
export async function countLetters(text: string) {
  const { letter } = await import('./letter')
  return count(text, letter())
}"#,
    )
    .unwrap();
    fs::write(
        app.join("count.ts"),
        r#"export const count = (text: string, letter: string) => text.split(letter).length - 1
export const unused = () => 'UNUSED_EXPORT_MARKER'"#,
    )
    .unwrap();
    fs::write(
        app.join("letter.ts"),
        "export const letter = () => import.meta.env.TEST_COUNT_LETTER ?? 'LAZY_CHUNK_MARKER'",
    )
    .unwrap();
    let out = temp.path().join("out");
    let (result, paths) = crate::DevSession::default().build_observed(&Build {
        app: app.clone(),
        out: out.clone(),
        development: true,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let app = app.canonicalize().unwrap();
    for input in ["app.ts", "count.ts", "letter.ts", ".env", ".env.local"] {
        assert!(
            paths.contains(&app.join(input)),
            "missing watch for {input}"
        );
    }
    let modules = out.join("exact-app-modules");
    let index = fs::read_to_string(modules.join("index.mjs")).unwrap();
    assert!(index.contains("countLetters") && index.contains("import("));
    let mut chunks = 0;
    for file in fs::read_dir(&modules).unwrap() {
        let file = file.unwrap();
        let js = fs::read_to_string(file.path()).unwrap();
        assert!(!js.contains("UNUSED_"), "{js}");
        assert!(!js.contains("LAZY_CHUNK_MARKER"), "{js}");
        if file.file_name() != "index.mjs" {
            assert!(index.contains(file.file_name().to_str().unwrap()));
            chunks += 1;
        }
    }
    assert_eq!(chunks, 1);
}

#[test]
fn seeded_app_sources_reject_unchecked_inputs_before_publication() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    copy_fixture(&app, RESOURCE);
    let out = temp.path().join("out");
    let reject = |source: &str, env: &str, detail: &str| {
        fs::write(app.join("app.json"), format!(
            r#"{{"app":{{"id":"org.exact.fixture.data","name":"Letter count"}},"modules":["app-sources"],"env":{env}}}"#
        )).unwrap();
        fs::write(app.join("app.ts"), source).unwrap();
        let result = publish(&app, &out, false);
        assert_ne!(result.exit_code, 0, "published {source}");
        assert!(
            result.findings.iter().any(|d| d.message.contains(detail)),
            "{:?}",
            result.findings
        );
        assert!(!out.exists());
    };
    reject(
        "export function countLetters() { return 'wrong' }",
        "[]",
        "contract-ts-typecheck",
    );
    reject(
        "export function countLetters() { return 1 }",
        r#"["UNUSED"]"#,
        "UNUSED",
    );
    reject(
        "export function countLetters() { return Number(import.meta.env.UNKNOWN) }",
        "[]",
        "UNKNOWN",
    );
    let other = temp.path().join("other.js");
    fs::write(&other, "export function countLetters() { return 1 }").unwrap();
    reject(
        &format!(
            "// @ts-ignore\nexport {{ countLetters }} from {}",
            serde_json::json!(other)
        ),
        "[]",
        "outside the staged sources",
    );

    // An explicit web entry wins even when app.ts cannot be compiled.
    let dir = app.join("modules/web");
    fs::create_dir_all(&dir).unwrap();
    let entry = "export function implementation() { return { countLetters() { return 1 } } }";
    fs::write(dir.join("index.mjs"), entry).unwrap();
    fs::write(app.join("app.ts"), "invalid TypeScript").unwrap();
    let result = publish(&app, &out, false);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    assert_eq!(
        fs::read_to_string(out.join("exact-app-modules/index.mjs")).unwrap(),
        entry
    );
}
