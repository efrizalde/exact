use super::*;
use exact_op::Verdict;

pub(super) fn fixture(source: &str) -> (tempfile::TempDir, Build) {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Test","app":{"id":"dev.exact.test","name":"Test"}}"#,
    )
    .unwrap();
    std::fs::write(app.join("app.contract"), source).unwrap();
    let request = Build {
        app,
        out: temp.path().join("site"),
        development: true,
        fragment: None,
    };
    (temp, request)
}

fn refused(request: &Build, feature: &str) -> Diagnostic {
    let result = build(request);
    assert_eq!(result.verdict, Verdict::Findings, "{:?}", result.findings);
    let d = result.findings.into_iter().next().unwrap();
    assert_eq!(d.id, "web.static-required", "{d:?}");
    assert!(d.message.contains(feature), "{d:?}");
    assert!(!request.out.exists());
    d
}

#[test]
fn mutable_background_resolves_forma_tokens_in_the_snapshot_and_script() {
    use crate::component_factories::component_dom;

    let html = crate::expr_tests::build(
        r##"theme:
  ocean="#123456"
  sky="#abcdef"
  unused="#fedcba"

component App:
  state fill = "ocean"
  action change:
    fill = "sky"
  view:
    column:
      button "Change" press=change
      view background-color=fill
"##,
    )
    .unwrap();
    let (snapshot, _) = html.rsplit_once("<script>").unwrap();
    assert!(snapshot.contains("background-color:#123456"));
    assert!(!html.contains("#fedcba"));
    component_dom::run(
        &component_dom::extract_scripts(&html),
        r#"
const swatch = root.firstElementChild.children[1];
function expectColor(hex) {
  const style = swatch.getAttribute('style');
  if (!style.includes('background-color:' + hex)) throw Error(style);
}
expectColor('#123456');
buttons(root)[0].onclick(ev());
expectColor('#abcdef');
"#,
    );
}

#[test]
fn conditional_badge_tints_publish_the_payload_of_each_present_arm() {
    let source = include_str!("../tests/fixtures/viewport/tints.contract");
    let html = crate::expr_tests::build(source).unwrap();
    assert!(html.contains(">Token<") && html.contains(">Hex<"));
}

#[test]
fn badge_selects_only_custom_contrast() {
    let badge = r#"use Badge from "exact:content"
component App:
  view:
    Badge(label="Full", tint=some("-exact-system-orange"))
"#;
    let html = crate::expr_tests::build(badge).unwrap();
    assert!(html.contains(">Full<"));
    assert!(html.contains("(prefers-contrast: custom)"));
    assert!(!html.contains("(prefers-contrast: more)"));
    assert!(!html.contains("(prefers-contrast: less)"));

    let source = include_str!("../tests/fixtures/viewport/contrast.contract");
    let wrong = source.replace("prefersContrast: string", "prefersContrast: number");
    let (_temp, request) = fixture(&wrong);
    refused(&request, "declare viewport.prefersContrast as string");

    let motion = include_str!("../tests/fixtures/viewport/motion.contract");
    let html = crate::expr_tests::build(motion).unwrap();
    assert!(html.contains("prefers-reduced-motion"));
    assert!(!html.contains("prefers-contrast"));
}

#[test]
fn resource_used_by_later_node_names_its_declaration() {
    let source = "component App\n  resource answer = load() as shape string\n  view\n    column\n      text \"First\"\n      text answer\n";
    let (_temp, request) = fixture(source);
    let d = refused(&request, "resource");
    let range = d.range.unwrap();
    assert_eq!(&source[range.start..range.end], "resource");
    assert!(!d.message.contains("Node 0"));
}

#[test]
fn refused_commands_point_to_each_authored_call_in_shared_and_inlined_bodies() {
    let source = r#"component App:
  action copyPair:
    copyText("x")
    copyText("x")
  action run:
    copyPair()
  action first:
    copyText("x")
  action second:
    copyText("x")
  view:
    column:
      button "Pair" press=run
      button "First" press=first
      button "Second" press=second
"#;
    let (_temp, request) = fixture(source);
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Findings, "{:?}", result.findings);
    let mut ranges = result
        .findings
        .iter()
        .map(|finding| {
            assert!(finding.message.contains("copyText"), "{finding:?}");
            let range = finding.range.as_ref().unwrap();
            (range.start, &source[range.start..range.end])
        })
        .collect::<Vec<_>>();
    ranges.sort_unstable();
    assert_eq!(ranges, source.match_indices("copyText").collect::<Vec<_>>());
}

#[test]
fn copy_text_uses_the_granted_clipboard_writer_only_when_reachable() {
    use exact_pkg_clipboard::PACKAGE_ID;

    let source = r#"app App uses [clipboard]
component App:
  state title = "Tea"
  action copy:
    copyText(title)
  view:
    button "Copy" press=copy
"#;
    let (_temp, request) = fixture(source);
    let manifest = request.app.join("app.json");
    let grant = |name| {
        serde_json::json!({
            "app":{"id":"dev.exact.copy","name":"Copy"}, "grants":[name]
        })
        .to_string()
    };
    std::fs::write(&manifest, grant("clipboard.read")).unwrap();
    let denial = refused(&request, "copyText");
    assert!(denial.message.contains("clipboard.write"));
    assert!(denial.range.is_some());

    std::fs::write(&manifest, grant("clipboard.write")).unwrap();
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    assert!(request
        .out
        .join("exact-pkg/clipboard/clipboard.mjs")
        .is_file());
    assert!(request.out.join("exact-modules.mjs").is_file());

    let shared_source = format!(
        "use writeText from \"{PACKAGE_ID}\"\n{}",
        source
            .replace("[clipboard]", "[clipboard, writeText]")
            .replace(
                "copyText(title)",
                "copyText(title)\n    writeText(text=title)"
            )
    );
    let (_shared, shared) = fixture(&shared_source);
    let mut declared: serde_json::Value = serde_json::from_str(&grant("clipboard.write")).unwrap();
    declared["packages"] = serde_json::json!([PACKAGE_ID]);
    std::fs::write(shared.app.join("app.json"), declared.to_string()).unwrap();
    let result = build(&shared);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(shared.out.join("index.html")).unwrap();
    assert_eq!(
        html.matches("import(\"./exact-pkg/clipboard/clipboard.mjs\")")
            .count(),
        1
    );
    assert_eq!(
        html.matches("[moduleCommand,[\"clipboard\",\"writeText\",")
            .count(),
        2
    );

    let (_quiet, quiet) = fixture(&source.replace("button \"Copy\" press=copy", "text title"));
    std::fs::write(quiet.app.join("app.json"), grant("clipboard.write")).unwrap();
    let result = build(&quiet);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    assert!(!quiet.out.join("exact-pkg").exists());
    assert!(!quiet.out.join("exact-modules.mjs").exists());
}

#[test]
fn sign_in_publishes_only_the_selected_client_id() {
    let package = format!("{}/sign-in", "@exact");
    let apple = "dev.example.notes";
    let google = "notes.apps.googleusercontent.com";
    for (provider, selected, unused) in [("Apple", apple, google), ("Google", google, apple)] {
        let (_temp, request) = fixture(&format!(
            r#"use signInWith{provider}, SignInCredential from "{package}"
component App:
  mutation result as shape SignInCredential
  action signIn:
    send result = signInWith{provider}(nonce="sign-in-test-12345678")
  view:
    button "Sign in" press=signIn
"#
        ));
        let manifest = serde_json::json!({
            "app": {"id": "dev.exact.test", "name": "Test"},
            "packages": [package],
            "grants": [format!("signin.{}", provider.to_lowercase())],
            "config": { (package.clone()): {
                "apple.clientId": apple, "google.serverClientId": google
            }},
        });
        std::fs::write(request.app.join("app.json"), manifest.to_string()).unwrap();
        let result = build(&request);
        assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
        let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
        assert!(html.contains(selected), "missing {provider} client ID");
        assert!(
            !html.contains(unused),
            "published unused client ID {unused}"
        );
    }
}

#[test]
fn sending_to_an_http_source_named_copy_text_keeps_the_declared_destination() {
    let (_temp, req) = fixture(
        r#"source copyText(value: string) -> bool:
  url "https://publication.example/saved/{value}"
  method "POST"
component App:
  mutation saved as shape bool
  action copy:
    copyText("clip")
  action save:
    send saved = copyText("outbox")
  view:
    column:
      button "Copy" press=copy
      button "Save" press=save
"#,
    );
    std::fs::write(
        req.app.join("app.json"),
        r#"{"app":{"id":"dev.exact.copy","name":"Copy"},"grants":["clipboard.write"]}"#,
    )
    .unwrap();
    let result = build(&req);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(req.out.join("index.html")).unwrap();
    assert!(html.contains(r#"send(0,0,["outbox"])"#));
    assert!(html.contains(r#""writeText",[{text:"clip"}]"#));
}

#[test]
fn refused_web_styles_point_to_each_attribute_across_components() {
    let entry = r#"use Other from "./other.contract"
component App:
  view:
    column:
      text "Café" testId="first" -exact-press-opacity=0.5 -exact-layout-transition="500ms ease-in-out"
      Other()
"#;
    let other = r#"component Other:
  view:
    text "Imported" -exact-press-opacity=0.5
"#;
    let (_temp, mut request) = fixture(entry);
    std::fs::write(request.app.join("other.contract"), other).unwrap();
    for development in [false, true] {
        request.development = development;
        let result = build(&request);
        assert_eq!(result.verdict, Verdict::Findings, "{:?}", result.findings);
        let mut actual = Vec::new();
        for finding in &result.findings {
            assert_eq!(finding.id, "web.static-required", "{finding:?}");
            let range = finding.range.as_ref().unwrap();
            let file = range.file.strip_prefix("app/").unwrap();
            let source = match file {
                "app.contract" => entry,
                "other.contract" => other,
                _ => panic!("unexpected refusal source {file}"),
            };
            let name = &source[range.start..range.end];
            assert!(
                finding.actual.as_ref().unwrap().contains(name),
                "{finding:?}"
            );
            actual.push((file, name));
        }
        actual.sort_unstable();
        assert_eq!(
            actual,
            [
                ("app.contract", "-exact-layout-transition"),
                ("app.contract", "-exact-press-opacity"),
                ("other.contract", "-exact-press-opacity"),
            ]
        );
        assert!(!request.out.exists());
    }
}

#[test]
fn timer_without_handlers_does_not_borrow_a_text_range() {
    let source = "component App\n  action tick\n    let done = true\n  task clock mount\n    after(1000, tick, wait=frame)\n  view\n    text \"Static\"\n";
    let (_temp, request) = fixture(source);
    let d = refused(&request, "timer");
    assert!(!d.message.contains("Node 0"), "{d:?}");
    assert!(d.range.is_none(), "{d:?}");
}

#[test]
#[ignore = "hourly: query and fragment bindings publish with a url script"]
fn query_and_fragment_bindings_publish_with_a_url_script() {
    for (expr, feature) in [
        ("searchParam(top(nav), \"q\")", "query"),
        ("fragment(top(nav))", "fragment"),
    ] {
        let source = format!("routes nav\n  tab home \"/\" render=build\n  notfound render=build\ncomponent App\n  view\n    column\n      text \"First\"\n      text {expr}\n");
        let (_temp, request) = fixture(&source);
        let _ = feature;
        url_script(&request);
    }
}

#[test]
#[ignore = "hourly: query read through a derive publishes with a url script"]
fn query_read_through_a_derive_publishes_with_a_url_script() {
    let source = "routes nav\n  tab home \"/\" render=build\n  notfound render=build\ncomponent App\n  derive query = searchParam(top(nav), \"q\")\n  view\n    text query\n";
    let (_temp, request) = fixture(source);
    url_script(&request);
}

#[test]
#[ignore = "hourly: fragment binding publishes with a url script"]
fn fragment_binding_publishes_with_a_url_script() {
    let source = "routes nav\n  tab home \"/\" render=build\n  notfound render=build\ncomponent App\n  view\n    text fragment(top(nav))\n";
    let (_temp, request) = fixture(source);
    url_script(&request);
}

#[test]
fn inline_runs_are_spans_of_their_paragraph() {
    let source = "component App\n  view\n    text\n      text \"One\"\n      text \"Two\"\n";
    let (_temp, request) = fixture(source);
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert!(
        html.contains(">One</span><span data-k=\"n2\">Two</span>"),
        "{html}"
    );
    assert!(html.contains("{tag:'span',key:'n2'+k"), "{html}");
}

#[test]
#[ignore = "hourly: percentage height root has a definite document basis"]
fn percentage_height_root_has_a_definite_document_basis() {
    let source = "component App\n  view\n    column height=\"100%\"\n      text \"Full height\"\n";
    let (_temp, request) = fixture(source);
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert!(html.contains(super::projection::styles::ROOT_CHAIN));
}

const NOTFOUND: &str = "routes nav\n  tab home \"/\" render=build\n  notfound render=build\ncomponent App\n  view\n    column\n      if top(nav).name == \"notfound\"\n        text \"Authored missing page\"\n      else\n        text \"Home\"\n";

#[test]
#[ignore = "hourly: authored notfound renders its own state and provenance"]
fn authored_notfound_renders_its_own_state_and_provenance() {
    let (_temp, request) = fixture(NOTFOUND);
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("404.html")).unwrap();
    assert!(html.contains("Authored missing page"), "{html}");
    assert!(!html.contains(">Home<"), "{html}");
    let table: serde_json::Value =
        serde_json::from_slice(&std::fs::read(request.out.join("provenance.json")).unwrap())
            .unwrap();
    assert!(table["elements"]
        .as_object()
        .unwrap()
        .values()
        .any(|range| range["line"] == 8));
}

#[test]
fn authored_notfound_with_unsupported_view_is_refused() {
    // PressScale is Behaviour: it needs the host's held-press state.
    let source = NOTFOUND.replace(
        "text \"Authored missing page\"",
        "text \"Authored missing page\"\n          :active\n            scale=0.9",
    );
    let (_temp, mut request) = fixture(&source);
    request.development = false;
    let d = refused(&request, "press_scale");
    assert!(d.message.contains("notfound"), "{d:?}");
    let range = d.range.unwrap();
    assert_eq!(&source[range.start..range.end], "scale");
}

#[test]
fn existing_output_fix_names_only_the_output_problem() {
    let (_temp, request) = fixture("component App\n  view\n    text \"Hello\"\n");
    std::fs::create_dir(&request.out).unwrap();
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Environment);
    let fix = &result.findings[0].fixes[0].title;
    assert!(fix.contains("new output"), "{fix}");
    assert!(!fix.contains("Bun"), "{fix}");
}

#[test]
#[ignore = "hourly: location fields do not capture query or fragment at build"]
fn location_fields_do_not_capture_query_or_fragment_at_build() {
    for expr in ["top(nav).fragment", "top(nav).url"] {
        let source = format!("routes nav\n  tab home \"/\" render=build\n  notfound render=build\ncomponent App\n  view\n    text {expr}\n");
        let (_temp, request) = fixture(&source);
        url_script(&request);
    }
}

#[test]
fn repeated_active_site_is_refused_with_its_range_and_fix() {
    let temp = tempfile::tempdir().unwrap();
    let app = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/repeated-active");
    let source = std::fs::read_to_string(app.join("app.contract")).unwrap();
    let request = Build {
        app,
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    };
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Findings, "{:?}", result.findings);
    let d = &result.findings[0];
    assert_eq!(d.id, "web.repeated-active-site");
    assert!(d.message.contains("Node"), "{d:?}");
    let range = d.range.as_ref().unwrap();
    assert_eq!(range.line, 10);
    assert_eq!(
        &source[range.start..range.end],
        "button press=increment testId=\"repeated-press\":\n              text `${count}`"
    );
    assert!(d.fixes[0].title.contains("instance"), "{d:?}");
    assert!(!request.out.exists());
}

#[test]
fn repeated_binding_without_a_repeated_handler_is_refused() {
    let source = "component App\n  state count = 0\n  action increment\n    count = count + 1\n  view\n    column\n      button press=increment\n        text \"Add\"\n      for item in [1, 2] key=item\n        text `${count}`\n";
    let (_temp, request) = fixture(source);
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Findings);
    assert_eq!(result.findings[0].id, "web.repeated-active-site");
    assert_eq!(result.findings[0].range.as_ref().unwrap().line, 10);
}

#[test]
fn resource_gates_do_not_make_region_reads_local() {
    let source = r#"source load() -> string:
  url "https://feed.example/data"
component App:
  state enabled = false
  resource reply = load() when enabled as shape string else empty()
  derive visible = failed(reply)
  action toggle:
    enabled = !enabled
  view:
    column:
      button "Toggle" press=toggle
      if visible:
        text "Failed"
"#;
    for (condition, local) in [("failed(reply)", false), ("enabled && failed(reply)", true)] {
        let compiled = contract::compile(&source.replace("failed(reply)", condition)).unwrap();
        let plan = crate::plan::Plan::new(&compiled);
        assert_eq!(active::changing_regions(&plan), local, "{condition}");
    }
}

#[test]
fn regions_reading_local_state_choose_their_publication() {
    let source = r#"component App:
  state rows = [1, 2]
  derive entries = rows
  view:
    column:
      for item in entries key=item:
        text "Entry"
"#;
    let (_temp, mut request) = fixture(source);
    request.development = false;
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert_eq!(html.matches(">Entry</div>").count(), 2);
    assert!(!html.contains("<script"));

    let source = source
        .replace("  view:", "  action clear:\n    rows = []\n  view:")
        .replace(
            "    column:",
            "    column:\n      button \"Clear\" press=clear",
        );
    let (_temp, request) = fixture(&source);
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
}

pub(crate) const DECIMAL_COUNTER: &str = r#"component App:
  state count = 999
  action increment:
    count = count + 1
  view:
    column:
      text formatNumber(count, "decimal") testId="value"
      button "Add" press=increment testId="run"
"#;

#[test]
fn live_decimal_counter_selects_one_formatter_only_when_needed() {
    for route in ["", crate::expr_tests::days::BUILD_ROUTE] {
        let source = format!("{route}{DECIMAL_COUNTER}");
        let (_temp, request) = fixture(&source);
        let findings = check_source(&request.app.join("app.contract"), &source);
        assert!(findings.is_empty(), "{findings:?}");
        let html = crate::expr_tests::build(&source).unwrap();
        assert!(html.contains(">999<"));
        assert_eq!(html.matches("Intl.NumberFormat").count(), 1);

        let fixed = source.replace("  state count", "  state fixed = 1234.5\n  state count");
        for number in ["1234.5", "fixed"] {
            let source = fixed.replace("formatNumber(count,", &format!("formatNumber({number},"));
            let html = crate::expr_tests::build(&source).unwrap();
            assert!(html.contains(">1,234.5<"));
            assert!(!html.contains("Intl.NumberFormat"), "{source}");
        }
    }
}

fn add_format_locales(request: &Build) {
    let strings = request.app.join("strings");
    std::fs::create_dir(&strings).unwrap();
    for locale in ["en", "de"] {
        std::fs::write(strings.join(format!("{locale}.json")), "{}").unwrap();
    }
}

#[test]
fn seeded_live_decimal_variants_are_refused_by_check_and_build() {
    for route in ["", crate::expr_tests::days::BUILD_ROUTE] {
        for style in [
            r#""compact""#,
            r#""percent""#,
            r#""currency", "USD""#,
            r#""decimal", 0"#,
            r#""decimal""#,
        ] {
            let source = format!("{route}{}", DECIMAL_COUNTER.replace(r#""decimal""#, style));
            let (_temp, mut request) = fixture(&source);
            request.development = false;
            if style == r#""decimal""# {
                add_format_locales(&request);
            }
            let form = r#"formatNumber(n, "decimal")"#;
            let findings = check_source(&request.app.join("app.contract"), &source);
            assert!(
                findings.iter().any(|d| d.message.contains(form)),
                "{findings:?}"
            );
            refused(&request, form);
        }
    }
}

pub(crate) const DAY_BUTTON: &str = r#"component App:
  state day = 86400000
  action next:
    day = day + 86400000
  view:
    button press=next testId="run":
      text formatDay(day, 0, 0, "section") testId="label"
"#;

#[test]
fn an_interactive_day_label_publishes_in_the_scalar_page() {
    let (_temp, mut request) = fixture(DAY_BUTTON);
    request.development = false;
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert!(html.contains("Tomorrow") && html.contains("function $day("));

    add_format_locales(&request);
    request.out = request.out.with_file_name("localized");
    refused(&request, "format locale's table");
}

#[test]
fn repeated_static_sites_still_ship_no_script() {
    let (_temp, request) = fixture("component App\n  view\n    column\n      for item in [1, 2] key=item\n        text \"Static\"\n");
    let mut request = request;
    request.development = false;
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert_eq!(html.matches(">Static</div>").count(), 2);
    assert!(!html.contains("<script"));
}

fn url_script(request: &Build) {
    let result = build(request);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    assert!(std::fs::read_to_string(request.out.join("index.html"))
        .unwrap()
        .contains("<script>"));
    assert!(std::fs::read_to_string(request.out.join("404.html"))
        .unwrap()
        .contains("<script>"));
}

#[test]
fn a_url_shell_refuses_local_slots_without_handlers() {
    let (_temp,request)=fixture("routes nav\n  home \"/\" render=build\ncomponent App\n  state count = 0\n  view\n    column\n      text top(nav).url\n      text `${count}`\n");
    refused(
        &request,
        "Routed state needs visit-owned history and retirement lowering",
    );
}

/// Depth and inner value are generated: an option inside an option is refused whatever the inner value.
/// A disagreement is read from the route list's `lowering` rows; one listed that agrees fails.
#[test]
fn nested_option_lowering_refuses_each_generated_depth() {
    use exact_plan::{asm::Asm, builder::PlanBuilder, Opcode};
    let rows: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../tests/routes-disagreements.json")).unwrap();
    let listed: Vec<_> = rows
        .iter()
        .filter(|w| w["subject"] == "lowering")
        .map(|w| w["check"].as_str().unwrap().to_owned())
        .collect();
    let mut observed = vec![];
    for depth in 1..=3 {
        for inner in ["none", "1"] {
            let mut builder = PlanBuilder::new(0, 1);
            let mut asm = Asm::new();
            if inner == "none" {
                asm.op(Opcode::None, &[]);
            } else {
                asm.number(1.);
            }
            for _ in 0..depth {
                asm.op(Opcode::Some, &[]);
            }
            asm.op(Opcode::Return, &[]);
            let code = builder.code(asm);
            let plan = builder.finish().unwrap();
            let plan = crate::plan::Plan::new(&plan);
            let nested = depth + usize::from(inner == "none") >= 2;
            let refused = resource::expr(&plan, code).is_err_and(|e| e.contains("nested option"));
            if nested != refused {
                observed.push(format!("some depth {depth} of {inner}"));
            }
        }
    }
    assert_eq!(
        observed, listed,
        "a lowering disagreement is unlisted, or a listed one agrees"
    );
}

#[test]
#[ignore = "hourly: repeating no op action still publishes its deadline"]
fn repeating_no_op_action_still_publishes_its_deadline() {
    let (_temp,request)=fixture("component App\n  action tick\n    let done = true\n  task clock mount\n    every(1000, tick)\n  view\n    text \"Static\"\n");
    let built = build(&request);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert!(html.contains("repeat:true"));
}

// Whether lowering the fixture root's tree with `lower` fills the plan-wide
// facts of the plan it was given, once, and reads them back from there.
fn reads_given_facts(lower: impl Fn(&crate::plan::Plan, &mut census::Census)) -> bool {
    let entry =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/app.contract");
    let (compiled, _) = contract::compile_path_mapped(&entry).unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    let proof = plan.selection().unselected();
    let mut census = census::Census::default();
    lower(&plan, &mut census);
    let (slots, writable) = (plan.facts.slots.get(), plan.facts.writable.get());
    slots.is_some_and(|s| std::ptr::eq(crate::resource::slots(&plan), s.as_slice()))
        && writable.is_some_and(|w| std::ptr::eq(crate::active::writable(&plan), w))
        && plan.facts.transactional.get().is_some()
        && plan.facts.joined.get().is_some()
        && plan.facts.indexed.get().is_some()
        && proof.facts.indexed.get() == plan.facts.indexed.get()
        && proof.facts.slots.get().is_none()
}
#[test]
#[ignore = "hourly: lowering reads plan facts computed once"]
fn lowering_reads_plan_facts_computed_once() {
    assert!(reads_given_facts(|plan, census| {
        crate::resource::children(plan, None, None, census).unwrap();
    }));
}
// The seed lowers through a fresh plan, as each expression once recomputed its facts.
#[test]
fn seeded_lowering_with_fresh_facts_is_refused() {
    assert!(!reads_given_facts(|plan, census| {
        crate::resource::children(&crate::plan::Plan::new(plan), None, None, census).unwrap();
    }));
}

#[test]
fn keyboard_dismiss_mode_is_inert_on_static_and_live_web() {
    use exact_kernel_style::{PropId, PropValue};

    assert!(matches!(
        projection::props::disposition(PropId::KeyboardDismissMode),
        projection::props::Disposition::Inert(_)
    ));
    assert_eq!(
        projection::props::attribute(
            PropId::KeyboardDismissMode,
            &PropValue::Str("interactive".into()),
            "div",
            projection::nodes::HTML,
            &[],
        )
        .unwrap(),
        ""
    );

    let (_base_dir, mut base_req) = fixture(
        "component App:\n  state mode = \"interactive\"\n  view:\n    column height=300:\n      scroll flex=1:\n        text \"Body\"\n      list listStyle=\"none\" height=120:\n        text \"Row\"\n",
    );
    base_req.development = false;
    let base_res = build(&base_req);
    assert_eq!(base_res.verdict, Verdict::Pass, "{:?}", base_res.findings);
    let base_html = std::fs::read_to_string(base_req.out.join("index.html")).unwrap();
    assert!(!base_html.contains("<script"), "{base_html}");

    for mode in [
        "\"none\"",
        "\"on-drag\"",
        "\"interactive\"",
        "\"on-drag-with-accessory\"",
        "\"interactive-with-accessory\"",
        "mode",
    ] {
        let source = format!(
            "component App:\n  state mode = \"interactive\"\n  view:\n    column height=300:\n      scroll flex=1 keyboardDismissMode={mode}:\n        text \"Body\"\n      list listStyle=\"none\" height=120 keyboardDismissMode={mode}:\n        text \"Row\"\n"
        );
        let findings = check_source(&base_req.app.join("app.contract"), &source);
        assert!(findings.is_empty(), "{mode}: {findings:?}");

        let (_dir, mut req) = fixture(&source);
        req.development = false;
        let res = build(&req);
        assert_eq!(res.verdict, Verdict::Pass, "{mode}: {:?}", res.findings);
        let html = std::fs::read_to_string(req.out.join("index.html")).unwrap();
        assert_eq!(html, base_html, "{mode} must emit no web bytes");
        assert!(!html.contains("keyboardDismissMode"), "{mode}: {html}");
        assert!(!html.contains("keyboard-dismiss-mode"), "{mode}: {html}");
    }

    let invalid = check_source(
        &base_req.app.join("app.contract"),
        "component App:\n  view:\n    scroll flex=1 keyboardDismissMode=1:\n      text \"Body\"\n",
    );
    assert!(
        !invalid.is_empty(),
        "non-string keyboardDismissMode must be refused"
    );

    let active_base_src = r#"component App:
  state compact = false
  action toggle:
    compact = !compact
  view:
    column height=300:
      button "Toggle" press=toggle
      text (compact ? "Compact" : "Full")
      for item in [1, 2] key=item:
        scroll height=60:
          text "Row"
"#;
    let active_mode_src = active_base_src.replace(
        "scroll height=60:",
        r#"scroll height=60 keyboardDismissMode=(compact ? "on-drag" : "interactive"):"#,
    );
    let (_ab_dir, mut ab_req) = fixture(active_base_src);
    ab_req.development = false;
    let ab_res = build(&ab_req);
    assert_eq!(ab_res.verdict, Verdict::Pass, "{:?}", ab_res.findings);
    let ab_html = std::fs::read_to_string(ab_req.out.join("index.html")).unwrap();

    let (_am_dir, mut am_req) = fixture(&active_mode_src);
    am_req.development = false;
    let am_res = build(&am_req);
    assert_eq!(am_res.verdict, Verdict::Pass, "{:?}", am_res.findings);
    let am_html = std::fs::read_to_string(am_req.out.join("index.html")).unwrap();
    assert_eq!(
        am_html, ab_html,
        "dynamic keyboardDismissMode on active app must emit no web bytes"
    );

    let live_base_src = r#"component App:
  state rows = [1, 2]
  state compact = false
  action toggle:
    compact = !compact
    rows = []
  view:
    column height=300:
      button "Toggle" press=toggle
      text (compact ? "Compact" : "Full")
      scroll flex=1:
        for item in rows key=item:
          text "Entry"
      list listStyle="none" height=120:
        for item in rows key=item:
          text "Item"
"#;
    let live_mode_src = live_base_src
        .replace(
            "scroll flex=1:",
            r#"scroll flex=1 keyboardDismissMode=(compact ? "on-drag" : "interactive"):"#,
        )
        .replace(
            r#"list listStyle="none" height=120:"#,
            r#"list listStyle="none" height=120 keyboardDismissMode="interactive":"#,
        );
    let (_lb_dir, mut lb_req) = fixture(live_base_src);
    lb_req.development = false;
    let lb_res = build(&lb_req);
    assert_eq!(lb_res.verdict, Verdict::Pass, "{:?}", lb_res.findings);
    let lb_html = std::fs::read_to_string(lb_req.out.join("index.html")).unwrap();
    assert!(lb_html.contains("<script>"), "{lb_html}");

    let (_lm_dir, mut lm_req) = fixture(&live_mode_src);
    lm_req.development = false;
    let lm_res = build(&lm_req);
    assert_eq!(lm_res.verdict, Verdict::Pass, "{:?}", lm_res.findings);
    let lm_html = std::fs::read_to_string(lm_req.out.join("index.html")).unwrap();
    assert_eq!(
        lm_html, lb_html,
        "live VDOM with keyboardDismissMode must emit identical bytes"
    );
    assert!(!lm_html.contains("keyboardDismissMode"), "{lm_html}");
    assert!(!lm_html.contains("...{}"), "{lm_html}");
}

#[test]
fn native_scroll_adjustments_emit_no_web_attributes_or_effects() {
    let page = |attrs: &str| {
        let (_dir, mut req) = fixture(&format!(
            "component App\n  state mode = \"automatic\"\n  view\n    scroll height=120 {attrs}\n      text \"Body\"\n"
        ));
        req.development = false;
        let result = build(&req);
        assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
        std::fs::read_to_string(req.out.join("index.html")).unwrap()
    };
    let plain = page("");
    let declared = page(
        r#"-exact-respects-system-minimum-layout-margins="false" -exact-layout-margins="1 2 3 4" -exact-preserves-superview-layout-margins="true" -exact-scroll-inset-adjustment=mode -exact-scroll-content-inset="12px 0" -exact-scroll-indicator-adjustment="none" -exact-scroll-horizontal-indicator-insets="1px" -exact-scroll-vertical-indicator-insets="2px" -exact-scroll-edge-effect-style="top bottom soft" -exact-scroll-edge-effect-hidden="top""#,
    );
    assert_eq!(plain, declared);
}

#[test]
fn native_geometry_stays_absent_in_a_document() {
    let source = r#"type Edges = { top: number }
type Reading = { adjustedContentInset: Edges }
type PortReading = { generation: number, available: bool, scroll: Reading? }
type Controller = { insets: Edges? }
type Chain = { entries: Controller[]? }
component App:
  resource port = exactGeometry("list") as shape PortReading
  resource owner = exactNativeChain("list") as shape Chain
  view:
    scroll id="list" height=120:
      text (match port.scroll { case some(x) => "Measured", case none => "No measurement" })
      text (match owner.entries { case some(x) => "Mounted", case none => "No controller" })
"#;
    let (_dir, mut req) = fixture(source);
    req.development = false;
    let result = build(&req);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let published = std::fs::read_to_string(req.out.join("index.html")).unwrap();
    assert!(published.contains("No measurement") && published.contains("No controller"));
    let (_dir, bad) = fixture(&source.replace("top: number", "top: string"));
    assert_ne!(build(&bad).verdict, Verdict::Pass);
}
