use exact_static_web::{build, Build};
use std::path::{Path, PathBuf};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/form")
}

fn options(app: &Path, out: &Path, development: bool) -> Build {
    Build {
        app: app.into(),
        out: out.into(),
        development,
        fragment: None,
    }
}

/// Prints publication sizes for a manual reading. The hourly units run assertions.
#[test]
#[ignore = "reports the same fixture with and without the routed session"]
fn form_publication_reading() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let source = std::fs::read_to_string(fixture().join("app.contract")).unwrap();
    let routed = root.join("routed");
    std::fs::create_dir(&routed).unwrap();
    std::fs::copy(fixture().join("app.json"), routed.join("app.json")).unwrap();
    let mut routed_source =
        String::from("routes nav:\n  home \"/\" render=build\n  other \"/other\" render=build\n\n");
    routed_source.push_str(
        &source
            .replace(
                "  view:\n",
                "  action follow(url: string):\n    nav = go(nav, url)\n\n  view:\n",
            )
            .replace(
                "    main:\n",
                "    main navigationKey=`${top(nav).id}` navigate=follow:\n",
            ),
    );
    std::fs::write(routed.join("app.contract"), routed_source).unwrap();
    let press_only = root.join("press-only");
    std::fs::create_dir(&press_only).unwrap();
    std::fs::copy(fixture().join("app.json"), press_only.join("app.json")).unwrap();
    std::fs::write(
        press_only.join("app.contract"),
        source.replace(" submit=submit", ""),
    )
    .unwrap();
    for (name, app) in [
        ("standalone", fixture()),
        ("static items", fixture().join("items")),
        ("press-only", press_only),
        ("routed", routed),
    ] {
        let out = root.join("published").join(name);
        let result = build(&options(&app, &out, false));
        println!("{name}: exit {}", result.exit_code);
        for finding in result.findings {
            println!(
                "  {} ({:?}): {}",
                finding.id, finding.range, finding.message
            );
        }
        if result.exit_code == 0 {
            let html = std::fs::read_to_string(out.join("index.html")).unwrap();
            let js = inline_script(&html);
            let mut compressed = Vec::new();
            brotli::BrotliCompress(
                &mut js.as_bytes(),
                &mut compressed,
                &brotli::enc::BrotliEncoderParams {
                    quality: 11,
                    size_hint: js.len(),
                    ..Default::default()
                },
            )
            .unwrap();
            println!("  script raw={} brotli={}", js.len(), compressed.len());
        }
    }
}

fn inline_script(html: &str) -> String {
    html.split("<script>")
        .skip(1)
        .map(|piece| piece.split_once("</script>").unwrap().0)
        .collect()
}

#[test]
#[ignore = "Chrome compares contact form turns with the runner in the hourly events unit."]
fn form_uses_the_runner_answers_in_chromium() {
    let output = std::process::Command::new("bun")
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(".."))
        .args(["test", "web/tests/form-browser.test.mjs"])
        .env("EXACT_FORM_TEST_BINARY", std::env::current_exe().unwrap())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    print!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

#[path = "support/core_engine.rs"]
mod core_engine;
use core_engine::{TestEvent as Event, TestRunner as Runner};
use exact_core_engine::SsrViewId as ViewId;
use exact_kernel_style::PropId;
use serde_json::{json, Value};

fn node(runner: &Runner<()>, id: &str) -> ViewId {
    let key = runner.kernel().find_first_by_test_id(id).unwrap();
    runner.kernel().node_by_key(key).unwrap().id
}

fn read(runner: &Runner<()>, test_id: &str, prop: PropId) -> String {
    let node = runner.kernel().node(node(runner, test_id)).unwrap();
    if let Some(value) = node.props.str(prop) {
        value.into()
    } else if let Some(value) = node.props.bool(prop) {
        value.to_string()
    } else {
        panic!("missing {prop:?} on {test_id}")
    }
}

const FIELDS: [&str; 3] = ["name", "address", "message"];

fn form_state(runner: &Runner<()>) -> Value {
    json!({
        "values": FIELDS.map(|id| read(runner, id, PropId::Value)),
        "invalid": FIELDS.map(|id| read(runner, id, PropId::AccessibilityInvalid)),
        "errors": FIELDS.map(|id| read(runner, &format!("{id}-error"), PropId::Text)),
        "describedBy": FIELDS.map(|id| read(runner, id, PropId::AccessibilityDescribedBy)),
        "status": read(runner, "status", PropId::Text)
    })
}

fn boot(app: &Path) -> Runner<()> {
    Runner::boot(
        contract::compile_path(&app.join("app.contract")).unwrap(),
        (),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn published(app: &Path, out: &Path, development: bool) -> String {
    let result = build(&options(app, out, development));
    assert_eq!(result.exit_code, 0, "{:#?}", result.findings);
    std::fs::read_to_string(out.join("index.html")).unwrap()
}

fn derived_fixture(root: &Path, name: &str, source: &str) -> PathBuf {
    let app = root.join(name);
    std::fs::create_dir(&app).unwrap();
    std::fs::copy(fixture().join("app.json"), app.join("app.json")).unwrap();
    std::fs::write(app.join("app.contract"), source).unwrap();
    app
}

const FORM_SOURCE: &str = include_str!("../../apps/web-fixture/form/app.contract");

fn without_slice(source: &str) -> String {
    let (before, after) = source
        .split_once("address.slice(at + 1, address.length).includes")
        .unwrap();
    format!("{before}address.includes{after}")
}

fn cold_source(state: &Value) -> String {
    let mut values = std::collections::BTreeMap::new();
    for (index, field) in FIELDS.into_iter().enumerate() {
        values.insert(field.to_owned(), state["values"][index].to_string());
        values.insert(
            format!("{field}Invalid"),
            state["invalid"][index].as_str().unwrap().to_owned(),
        );
    }
    values.insert("status".into(), state["status"].to_string());
    FORM_SOURCE
        .lines()
        .map(|line| {
            let field = line
                .strip_prefix("  state ")
                .and_then(|s| s.split_once(" = "));
            match field.and_then(|(name, _)| values.get(name).map(|v| (name, v))) {
                Some((name, value)) => format!("  state {name} = {value}\n"),
                None => format!("{line}\n"),
            }
        })
        .collect()
}

fn retained_source(size: usize) -> String {
    let (component, rest) = FORM_SOURCE.split_once('\n').unwrap();
    let mut source = format!(
        r#"{component}
  state retained = "Kept"
  action updateRetained:
    retained = "Changed"
{rest}      button "Update retained values" press=updateRetained
"#
    );
    for id in 0..size {
        source.push_str(&format!("      text retained testId=\"retained-{id}\"\n"));
    }
    source
}

#[test]
#[ignore = "Chrome reads both publications and compares their settled pages to the runner"]
fn form_cases_for_chrome() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let boundary = root.join("boundary");
    std::fs::create_dir(&boundary).unwrap();
    std::fs::copy(fixture().join("app.json"), boundary.join("app.json")).unwrap();
    std::fs::write(
        boundary.join("app.contract"),
        include_str!("form-boundaries.contract"),
    )
    .unwrap();

    let mut publications = serde_json::Map::new();
    for (mode, development) in [("release", false), ("development", true)] {
        let html = published(&fixture(), &root.join(mode), development);
        if !development {
            let script = inline_script(&html);
            assert!(
                script.len() <= 8909,
                "standalone form ships {} bytes, above 8,909",
                script.len()
            );
        }
        publications.insert(mode.into(), json!({
            "form": html,
            "boundary": published(&boundary, &root.join(format!("{mode}-boundary")), development)
        }));
    }
    let mut runner = boot(&fixture());
    let initial = form_state(&runner);
    let mut cases = vec![];
    for (name, values, enter) in [
        ("blank", ["", "", ""], false),
        ("malformed", ["Name", "name.example@test", "Message"], false),
        ("valid", ["Name", "name@test.example", "Message"], false),
        ("enter", ["Name", "name@test.example", "Message"], true),
        ("whitespace", ["  ", "name@test.example", "Message"], false),
    ] {
        for (id, value) in FIELDS.into_iter().zip(values) {
            runner
                .dispatch(node(&runner, id), Event::Input(value.into()))
                .unwrap();
        }
        let event = if enter { Event::Submit } else { Event::Press };
        let target = if enter { "address" } else { "submit" };
        runner.dispatch(node(&runner, target), event).unwrap();
        cases.push(json!({
            "name": name, "values": values, "enter": enter, "state": form_state(&runner)
        }));
    }
    let mut runner = boot(&boundary);
    let ids = [
        "empty-eq",
        "empty-ne",
        "text-lt",
        "text-ge",
        "signed-zero-eq",
        "nan-eq",
        "nan-ne",
        "number-lt",
        "number-le",
        "number-gt",
        "number-ge",
        "boolean",
        "boolean-eq",
        "option-eq",
        "option-ne",
        "option-zero",
        "option-nan",
        "trim",
        "slice",
        "index",
        "includes-empty",
        "length",
        "authored-markers",
    ];
    let boundary_state = |runner: &Runner<()>| ids.map(|id| read(runner, id, PropId::Text));
    let boundary_initial = boundary_state(&runner);
    let boundary_cases = ["", "\u{e000}", "  𐀀@. "].map(|word| {
        runner
            .dispatch(node(&runner, "word"), Event::Input(word.into()))
            .unwrap();
        json!({"word": word, "state": boundary_state(&runner)})
    });
    let before_refusal = boundary_state(&runner);
    let value_before_refusal = read(&runner, "word", PropId::Value);
    let refused = runner.dispatch(node(&runner, "refuse"), Event::Press);
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(boundary_state(&runner), before_refusal);
    assert_eq!(read(&runner, "word", PropId::Value), value_before_refusal);
    let mut cold = vec![];
    for step in &cases {
        let name = step["name"].as_str().unwrap();
        let app = derived_fixture(root, name, &cold_source(&step["state"]));
        cold.push(json!({
            "release": published(&app, &root.join(format!("cold-{name}-release")), false),
            "development": published(&app, &root.join(format!("cold-{name}-development")), true)
        }));
    }
    let mut work = vec![];
    for (helper, use_slice) in [("slice", true), ("no slice", false)] {
        for size in [8, 64] {
            let source = retained_source(size);
            let source = if use_slice {
                source
            } else {
                without_slice(&source)
            };
            let app = derived_fixture(root, &format!("retained-{use_slice}-{size}"), &source);
            work.push(json!({
                "size": size,
                "helper": helper,
                "html": published(&app, &root.join(format!("work-{use_slice}-{size}")), false)
            }));
        }
    }
    let output =
        std::env::var_os("EXACT_FORM_CASES").expect("the Chrome test supplies the destination");
    std::fs::write(
        output,
        serde_json::to_vec(&json!({
            "publications": publications,
            "initial": initial,
            "cases": cases,
            "cold": cold,
            "work": work,
            "boundary": {"ids": ids, "initial": boundary_initial, "cases": boundary_cases}
        }))
        .unwrap(),
    )
    .unwrap();
}

#[test]
fn standalone_form_and_static_items_keep_their_script_bounds() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let html = published(&fixture(), &root.join("form"), false);
    let script = inline_script(&html);
    // The form's fields are bound and read, so its script links the single
    // control writer (LLP 1172.011.000 §7); the static items page links none.
    assert!(
        script.len() <= 8909,
        "standalone form ships {} bytes, above 8,909",
        script.len()
    );
    assert_eq!(script.matches("const $slice=").count(), 1);

    let items = published(&fixture().join("items"), &root.join("items"), false);
    assert!(inline_script(&items).is_empty());
    assert!(items.contains(">Orders<") && items.contains(">Returns<"));

    let control = without_slice(FORM_SOURCE).replace(
        "\"Message accepted.\"",
        "\"Message accepted. const $slice=\".slice(0, 100)",
    );
    let app = derived_fixture(root, "without-slice", &control);
    let html = published(&app, &root.join("without-slice-site"), false);
    let script = inline_script(&html);
    assert!(script.contains(".includes("));
    assert!(script.contains("const $slice="));
    assert!(!script.contains("const $slice=(v,a,b)=>"));
}

#[test]
#[ignore = "publishes the automatically selected form for the browser check"]
fn route_loading_publication() {
    let (app, out, development, _): (PathBuf, PathBuf, bool, bool) =
        serde_json::from_str(&std::env::var("EXACT_ROUTE_LOADING_BUILD").unwrap()).unwrap();
    let result = build(&options(&app, &out, development));
    assert_eq!(result.exit_code, 0, "{:#?}", result.findings);
    println!("ROUTE_LOADING_JSON={}", result.result);
}

#[test]
fn a_literal_form_entry_defers_other_route_views() {
    use exact_static_web::{build_with_cold_entries, ColdEntries};

    const DESCRIPTION: &str = "Description 000";
    const SOURCE: &str = r#"routes nav
  home "/" render=build
    form "/form" render=build
  notfound render=build
component App
  state draft = ""
  state feedback = ""
  action follow(url: string)
    nav = go(nav, url)
  action edit(value: string)
    draft = value
  action submitDraft
    feedback = draft.trim().length > 0 ? "Saved" : "Enter a value"
  view
    main navigationKey=`${top(nav).id}` navigate=follow
      link href="/"
        text "Home"
      link href="/form"
        text "Form"
      if top(nav).name == "home"
        h1 "Page 000"
        text "Description 000"
        text "Reference 000"
      if top(nav).name == "form"
        input value=draft input=edit submit=submitDraft aria-label="Draft"
        button press=submitDraft
          text "Save"
        text feedback
      if top(nav).name == "notfound"
        text "Missing"
"#;

    let scratch = tempfile::tempdir().unwrap();
    let app = scratch.path();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Page scaling","app":{"id":"com.example.pages","name":"Page scaling"}}"#,
    )
    .unwrap();
    std::fs::write(app.join("app.contract"), SOURCE).unwrap();
    let out = app.join("deferred");
    let release = build(&options(app, &out, false));
    assert_eq!(release.exit_code, 0, "{:#?}", release.findings);

    let html = std::fs::read_to_string(out.join("form/index.html")).unwrap();
    let script = inline_script(&html);
    assert!(
        !script.contains(DESCRIPTION),
        "the form entry carries the home view"
    );
    // The form records the values shown at a gesture before its route view arrives.
    assert!(
        // The routed editor samples gesture arguments and settles its opening once (+496 bytes). Enter shares the keyboard observation with submit (+124 bytes).
        // The list of field nodes a gesture reads replaces the query at each event (+254 bytes).
        script.len() <= 21_423,
        "the form script with cold address validation, document recovery and the control writer is {} B",
        script.len()
    );
    let template = release.result["regions"]["templates"]["home"]
        .as_str()
        .unwrap();
    let template = std::fs::read_to_string(out.join(template.trim_start_matches('/'))).unwrap();
    assert!(template.contains(DESCRIPTION));
    let home = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(inline_script(&home).is_empty());

    let full_out = app.join("full");
    let full = build_with_cold_entries(&options(app, &full_out, false), ColdEntries::Full);
    assert_eq!(full.exit_code, 0, "{:#?}", full.findings);
    let html = std::fs::read_to_string(full_out.join("form/index.html")).unwrap();
    assert!(inline_script(&html).contains(DESCRIPTION));

    let fragment_out = app.join("fragment");
    let mut fragment_options = options(app, &fragment_out, false);
    fragment_options.fragment = Some("form-example".into());
    let fragment = build(&fragment_options);
    assert_eq!(fragment.exit_code, 0, "{:#?}", fragment.findings);
    assert!(fragment.result["regions"].is_null());
    let fragment = std::fs::read_to_string(fragment_out.join("form/index.html")).unwrap();
    let fragment_script = inline_script(&fragment);
    assert!(fragment_script.contains(DESCRIPTION));
    assert!(!fragment_script.contains("scope:routeScope,...old,...fields"));

    let cases = [
        (
            "parameterized build route",
            SOURCE
                .replace("\"/form\"", "\"/form/:id\"")
                .replace("href=\"/form/:id\"", "href=\"/form/sample\""),
            false,
        ),
        (
            "element scroller",
            SOURCE.replace(
                "        text feedback",
                "        text feedback\n        scroll height=100 overflow=\"auto\"\n          text \"Tall\" height=200",
            ),
            false,
        ),
        ("development", SOURCE.to_string(), true),
    ];
    for (index, (name, source, development)) in cases.into_iter().enumerate() {
        let out = app.join(format!("variant-{index}"));
        let full_out = app.join(format!("full-variant-{index}"));
        std::fs::write(app.join("app.contract"), source).unwrap();
        let automatic = build(&options(app, &out, development));
        let full =
            build_with_cold_entries(&options(app, &full_out, development), ColdEntries::Full);
        assert_eq!(automatic.exit_code, full.exit_code, "{name}");
        if name == "parameterized build route" {
            assert_eq!(automatic.exit_code, 1);
            assert_eq!(automatic.findings[0].message, full.findings[0].message);
            assert!(automatic.findings[0].message.contains("has parameters"));
            continue;
        }
        assert_eq!(automatic.exit_code, 0, "{name}: {:#?}", automatic.findings);
        assert!(automatic.result["regions"].is_null(), "{name}");
        for file in full.result["files"].as_array().unwrap() {
            let path = file["file"].as_str().unwrap();
            assert_eq!(
                std::fs::read(out.join(path)).unwrap(),
                std::fs::read(full_out.join(path)).unwrap(),
                "{name}: {path}"
            );
        }
    }
}

#[test]
fn the_small_emitter_names_every_refused_operation_on_the_same_node() {
    let scratch = tempfile::tempdir().unwrap();
    let app = scratch.path();
    std::fs::copy(fixture().join("app.json"), app.join("app.json")).unwrap();
    std::fs::write(
        app.join("app.contract"),
        r#"component App
  state n = 1
  action change
    n = cos(n)
  view
    button press=change aria-label=(sin(n).toString())
      text "Change"
"#,
    )
    .unwrap();
    let out = app.join("web");
    let result = build(&options(app, &out, false));
    assert_eq!(result.exit_code, 1, "{:#?}", result.findings);
    let reasons: Vec<_> = result.findings.iter().map(|d| d.message.as_str()).collect();
    assert!(
        reasons
            .iter()
            .any(|reason| reason.contains("Call lowering (Sin)")),
        "{reasons:?}"
    );
    assert!(
        reasons
            .iter()
            .any(|reason| reason.contains("Call lowering (Cos)")),
        "{reasons:?}"
    );
    assert!(!out.exists());
}

#[test]
fn transfer_html_escapes_live_scalar_state_and_skips_unrelated_pages() {
    let root = tempfile::tempdir().unwrap();
    let source = r#"component App:
  state name = "North & South"
  action change:
    name = escapeHtml(name)
  view:
    button press=change:
      text escapeHtml(name)
"#;
    for (id, call) in [("escaped", "escapeHtml(name)"), ("plain", "name.trim()")] {
        let app = derived_fixture(root.path(), id, &source.replace("escapeHtml(name)", call));
        let html = published(&app, &app.join("web"), false);
        let script = inline_script(&html);
        if id == "escaped" {
            assert!(html.contains("North &amp;amp; South"), "{html}");
            assert_eq!(script.matches("const $escapeHtml=").count(), 1);
            assert!(script.matches("$escapeHtml(").count() >= 2, "{script}");
        } else {
            assert!(!script.contains("$escapeHtml"));
        }
    }
}
