//! Regression tests for LLP 1245 Wave 2 compiler soundness fixes:
//! 1. `source_graph` includes implicit packages imported only by `app.ts`
//! 2. `native::app_text` scans `.mjs` and `.js` helper files alongside `.ts`/`.contract`/`.rs`
//! 3. Forma single-param dial-only `when` range checks are not bypassed by `forma-dial-inert`

use std::path::PathBuf;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("exact3-llp1245-w2-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn source_graph_includes_packages_imported_only_by_app_ts() {
    let dir = TempDir::new("implicit-sources");
    dir.write(
        "package.json",
        r#"{"name":"app","private":true,"dependencies":{"@fixture/clip":"1.0.0"}}"#,
    );
    dir.write(
        "node_modules/@fixture/clip/package.json",
        r#"{"name":"@fixture/clip","version":"1.0.0","exports":"./exact.json"}"#,
    );
    dir.write(
        "node_modules/@fixture/clip/exact.json",
        r#"{"kind":"interface","name":"@fixture/clip","version":"1.0.0","names":[{"send":"writeText","answers":null}]}"#,
    );
    let root = dir.write(
        "app.contract",
        "component App\n  view\n    text \"Ready\"\n",
    );
    dir.write(
        "app.ts",
        "import { writeText } from \"@fixture/clip\";\nexport const answer = () => writeText();\n",
    );

    // Compilation includes the implicit module from `app.ts`.
    let plan = contract::compile_path(&root).unwrap_or_else(|e| panic!("compile_path: {e}"));
    assert!(
        plan.modules
            .iter()
            .any(|m| plan.str(m.declared) == "writeText"),
        "expected compiled plan to include writeText module row"
    );

    // Source graph must also report the package declaration, package entry, and consulted manifest.
    let graph = contract::source_graph(&root);
    assert!(graph.errors.is_empty(), "{:?}", graph.errors);
    assert!(
        graph.packages.iter().any(|p| p.name == "@fixture/clip"),
        "expected @fixture/clip in SourceGraph.packages, got {:?}",
        graph.packages
    );
    assert!(
        graph
            .sources
            .iter()
            .any(|s| s.path.ends_with("node_modules/@fixture/clip/exact.json")),
        "expected @fixture/clip/exact.json in SourceGraph.sources, got {:?}",
        graph.sources
    );
    assert!(
        !graph.consulted.is_empty(),
        "expected consulted manifests in SourceGraph.consulted"
    );
}

#[test]
fn app_text_scans_mjs_and_js_helpers_while_skipping_build_dirs() {
    let dir = TempDir::new("native-app-text");
    dir.write("app.contract", "component App\n  view\n    text \"hi\"\n");
    dir.write(
        "helpers/device.mjs",
        "export function run() { return writeCalendarEvent(); }\n",
    );
    dir.write(
        "helpers/legacy.js",
        "export function check() { return readLegacySensor(); }\n",
    );
    dir.write("node_modules/pkg/index.mjs", "ignoredNodeModulesCall();\n");
    dir.write("target/site/out.js", "ignoredTargetCall();\n");
    dir.write("dist/bundle.mjs", "ignoredDistCall();\n");
    dir.write(".git/hook.js", "ignoredGitCall();\n");

    let text = contract::native::app_text(&dir.0);
    assert!(
        text.contains("writeCalendarEvent"),
        "expected .mjs helper to be scanned by app_text, got:\n{text}"
    );
    assert!(
        text.contains("readLegacySensor"),
        "expected .js helper to be scanned by app_text, got:\n{text}"
    );
    assert!(!text.contains("ignoredNodeModulesCall"), "{text}");
    assert!(!text.contains("ignoredTargetCall"), "{text}");
    assert!(!text.contains("ignoredDistCall"), "{text}");
    assert!(!text.contains("ignoredGitCall"), "{text}");
}

const PARENT_ACTION_PROP: &str = r#"component App
  view
    A()

component A
  state picked = ""
  action pick(x)
    picked = x
  view
    column
      B(run=pick)
      text picked testId="picked"
"#;

const LEAF_ACTION_PROP: &str = r#"component B
  props
    run: action
  state mode: enum<"idle", "busy"> = "idle"
  view
    button "Go" press=run(mode) testId="go"
"#;

const RELAY_ACTION_PROP: &str = r#"component B
  props
    run: action
  view
    Leaf(go=run("hello"))

"#;

const BODY_LEAF_ACTION_PROP: &str = r#"component Leaf
  props
    go: action
  action fire
    go()
  view
    button "Go" press=fire testId="go"
"#;

fn assert_single_refusal(src: &str, id: &str, message: &str, line: u32, at: &str) {
    let errors =
        contract::compile_path_source_all(std::path::Path::new("app.contract"), src, false)
            .err()
            .expect("expected a refusal");
    let [e] = errors.as_slice() else {
        panic!("expected 1 refusal, got {errors:?}");
    };
    assert_eq!(e.id, id, "{e}");
    assert_eq!(e.message, message, "{e}");
    assert_eq!(e.span.line, line, "{e}");
    let source_line = src.lines().nth(line as usize - 1).unwrap();
    assert_eq!(
        e.span.col as usize,
        source_line.find(at).unwrap() + 1,
        "{e}"
    );
}

#[test]
fn bound_action_prop_is_not_captured_by_child_local_param_or_match_binder() {
    let src = r#"component Repro:
  state count = 0
  action next(n: number):
    count = n
  view:
    column:
      Stepper(value=count, onChange=next)
      text `${count}` testId="out"

component Stepper:
  props:
    value: number
    onChange: action
  state maybe: number? = some(10)
  action bump:
    let next = value + 1
    onChange(next)
  action jump(next: number):
    onChange(next)
  action fromMatch:
    match maybe:
      some(next):
        onChange(next)
      none:
        onChange(0)
  view:
    column:
      button "Step" press=bump testId="step"
      button "Jump" press=jump(7) testId="jump"
      button "Match" press=fromMatch testId="match"
"#;
    contract::compile(src).unwrap_or_else(|e| panic!("unexpected refusal: {e}"));
}

#[test]
fn lifted_same_component_call_checks_in_place_args_on_scalar_kind_conflict() {
    let parent = PARENT_ACTION_PROP.replace(
        "    picked = x",
        "    picked = `${x}`\n  action own\n    pick(123)",
    );
    let leaf = LEAF_ACTION_PROP.replace("run(mode)", "run(\"hello\")");
    assert_single_refusal(
        &format!("{parent}{leaf}"),
        "type-argument",
        "`pick` expects `string`, given `number`",
        10,
        "123",
    );

    let derive = parent.replace(
        "  action own\n    pick(123)",
        "  derive num = 123\n  action own\n    pick(num)",
    );
    contract::compile(&format!("{derive}{leaf}")).unwrap_or_else(|e| panic!("{e}"));

    let wrong_arity = parent.replace("pick(123)", "pick(123, 456)");
    assert_single_refusal(
        &format!("{wrong_arity}{leaf}"),
        "type-call-arity",
        "`pick` takes 1 argument(s), given 2",
        10,
        "pick(",
    );
}

#[test]
fn body_call_checks_curried_argument_where_supplied() {
    let parent = PARENT_ACTION_PROP
        .replace("pick(x)", "pick(x: number)")
        .replace("picked = x", "picked = `${x}`");
    assert_single_refusal(
        &format!("{parent}{RELAY_ACTION_PROP}{BODY_LEAF_ACTION_PROP}"),
        "type-argument",
        "`pick` expects `number`, given `string`",
        17,
        "\"hello\"",
    );

    // Match binding in the binder's scope is visible when checking the curried argument.
    let relay_match = RELAY_ACTION_PROP.replace(
        "    Leaf(go=run(\"hello\"))",
        "    match some(\"no\")\n      case some(count)\n        Leaf(go=run(count))\n      case none\n        text \"no\"",
    );
    assert_single_refusal(
        &format!("{parent}{relay_match}{BODY_LEAF_ACTION_PROP}"),
        "type-argument",
        "`pick` expects `number`, given `string`",
        19,
        "count",
    );

    // A prop read whose span was replaced by a caller's literal is not re-blamed.
    let prop_parent = parent.replace("B(run=pick)", "B(run=pick, msg=\"hello\")");
    let prop_relay = RELAY_ACTION_PROP
        .replace("    run: action", "    run: action\n    msg: string")
        .replace("run(\"hello\")", "run(msg)");
    contract::compile(&format!("{prop_parent}{prop_relay}{BODY_LEAF_ACTION_PROP}"))
        .unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn lifted_action_handler_arity_omits_hidden_captures() {
    let parent = PARENT_ACTION_PROP
        .replace("A()", "A(label=\"x\")")
        .replace("component A\n", "component A\n  props\n    label: string\n")
        .replace("pick(x)", "pick(x: string)")
        .replace("picked = x", "picked = `${label}${x}`");
    let too_many = LEAF_ACTION_PROP.replace("run(mode)", "run(mode, mode)");
    assert_single_refusal(
        &format!("{parent}{too_many}"),
        "type-arity",
        "`pick` takes at most 1 argument(s), given 2",
        20,
        "run(",
    );

    let none = parent
        .replace("pick(x: string)", "bump")
        .replace("picked = `${label}${x}`", "picked = label")
        .replace("run=pick", "run=bump");
    let one = LEAF_ACTION_PROP.replace("run(mode)", "run(\"extra\")");
    assert_single_refusal(
        &format!("{none}{one}"),
        "type-arity",
        "`bump` takes at most 0 argument(s), given 1",
        20,
        "run(",
    );
}

#[test]
fn lifted_call_preserves_enum_narrowing_and_checks_curried_enum_literals() {
    // Enum narrowed through a `string` prop stays valid in a lifted own call.
    let parent = PARENT_ACTION_PROP
        .replace(
            "  view\n    A()",
            "  state mode: enum<\"idle\", \"busy\"> = \"idle\"\n  view\n    A(value=mode)",
        )
        .replace("component A\n", "component A\n  props\n    value: string\n")
        .replace(
            "    picked = x",
            "    picked = \"ok\"\n  action own\n    pick(value)",
        )
        .replace("B(run=pick)", "B(run=pick)\n      button \"Own\" press=own");
    contract::compile(&format!("{parent}{LEAF_ACTION_PROP}")).unwrap_or_else(|e| panic!("{e}"));

    // Different scalar kind (`number` vs `string`) still refuses at `value`.
    let bad_leaf = LEAF_ACTION_PROP.replace("run(mode)", "run(123)");
    assert_single_refusal(
        &format!("{parent}{bad_leaf}"),
        "type-argument",
        "`pick` expects `number`, given `string`",
        13,
        "value",
    );

    // Curried enum literal checked as written.
    let enum_parent = PARENT_ACTION_PROP.replace("pick(x)", "pick(x: enum<\"idle\", \"busy\">)");
    let ok_relay = RELAY_ACTION_PROP.replace("\"hello\"", "\"busy\"");
    contract::compile(&format!("{enum_parent}{ok_relay}{BODY_LEAF_ACTION_PROP}"))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_single_refusal(
        &format!("{enum_parent}{RELAY_ACTION_PROP}{BODY_LEAF_ACTION_PROP}"),
        "type-argument",
        "`pick` expects `enum<\"idle\", \"busy\">`, given `string`; \"hello\" is not a declared member",
        17,
        "\"hello\"",
    );
}

#[test]
fn snapshot_viewport_shape_preserves_runtime_types_for_insets_dpr_and_segments() {
    let widget = contract::Widget {
        requires_secrets: false,
        kind: "next-trains".into(),
        title: None,
        description: None,
        families: vec!["systemSmall".into()],
        watch_families: vec![],
        component: "Card".into(),
        props: "Props".into(),
        refresh: "refreshCard".into(),
        preview: serde_json::json!({"title":"Next train"}),
        configuration: None,
    };
    let compile_vp = |fields: &str, extra_shapes: &str| {
        let src = format!(
            "\
type Props = {{
  title: string,
}}
type Viewport = {{
{fields}
}}
{extra_shapes}
component App:
  view:
    text \"app\"
component Card(title: string):
  inject:
    snapshot_viewport: Viewport
  view:
    text title
"
        );
        contract::snapshot::compile(&src, &widget)
    };

    // Safe-area insets are numeric.
    for field in [
        "safeAreaTop",
        "safeAreaRight",
        "safeAreaBottom",
        "safeAreaLeft",
    ] {
        compile_vp(&format!("  {field}: number"), "")
            .unwrap_or_else(|e| panic!("{field}: number was refused: {e:?}"));
        let errs = compile_vp(&format!("  {field}: string"), "")
            .expect_err(&format!("{field}: string must be refused"));
        assert!(
            errs.iter().any(|e| e.id == "snapshot-viewport"
                && e.message.contains(&format!("declare it `{field}: number`"))),
            "{field}: {errs:?}"
        );
    }

    // devicePixelRatio is option<number>.
    compile_vp("  devicePixelRatio: option<number>", "")
        .unwrap_or_else(|e| panic!("devicePixelRatio: option<number> refused: {e:?}"));
    for bad_ty in ["number", "string", "option<string>", "number[]"] {
        let errs = compile_vp(&format!("  devicePixelRatio: {bad_ty}"), "")
            .expect_err(&format!("devicePixelRatio: {bad_ty} must be refused"));
        assert!(
            errs.iter().any(|e| e.id == "snapshot-viewport"
                && e.message
                    .contains("declare it `devicePixelRatio: option<number>`")),
            "{bad_ty}: {errs:?}"
        );
    }

    // segments is a list of declared rectangle records with numeric x/y/width/height fields.
    for fields in [
        "  x: number,\n  y: number,\n  width: number,\n  height: number,",
        "  height: number,\n  x: number,",
    ] {
        compile_vp(
            "  segments: Segment[]",
            &format!("type Segment = {{\n{fields}\n}}"),
        )
        .unwrap_or_else(|e| panic!("segments: Segment[] with {fields} refused: {e:?}"));
    }
    for (ty, fields, repair) in [
        ("string", "  width: number", "segments: Segment[]"),
        ("Segment", "  width: number", "segments: Segment[]"),
        ("number[]", "  width: number", "segments: Segment[]"),
        (
            "option<Segment[]>",
            "  width: number",
            "segments: Segment[]",
        ),
        ("Segment[][]", "  width: number", "segments: Segment[]"),
        ("Missing[]", "  width: number", "segments: Segment[]"),
        ("Segment[]", "  x: string", "declare it `x: number`"),
        (
            "Segment[]",
            "  width: option<number>",
            "declare it `width: number`",
        ),
        (
            "Segment[]",
            "  left: number",
            "use only `x`, `y`, `width` and `height`",
        ),
    ] {
        let errs = compile_vp(
            &format!("  segments: {ty}"),
            &format!("type Segment = {{\n{fields}\n}}"),
        )
        .expect_err(&format!("segments: {ty} with {fields} must be refused"));
        assert!(
            errs.iter()
                .any(|e| e.id == "snapshot-viewport" && e.message.contains(repair)),
            "{ty} with {fields}: {errs:?}"
        );
    }
}

#[test]
fn undeclared_data_words_do_not_hide_later_type_or_lower_or_manifest_refusals() {
    let dir = TempDir::new("data-words-alongside-errors");
    dir.write("app.json", r#"{"app":{"id":"com.example.d","name":"D"}}"#);
    let path = dir.write(
        "app.contract",
        "\
component App
  view
    column data-state=\"on\"
      text missingName
      text \"bad\" color=\"notacolor\"
",
    );

    // Library API reports `bake-undeclared-data` first alongside typechecking/lowering errors.
    let errs = contract::compile_path_all(&path, false)
        .err()
        .expect("undeclared data word + unknown name must fail");
    let ids: Vec<&str> = errs.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        ids[0], "bake-undeclared-data",
        "expected bake-undeclared-data first, got {errs:?}"
    );
    assert!(
        ids.contains(&"type-unknown-name"),
        "expected type-unknown-name alongside bake-undeclared-data, got {errs:?}"
    );

    // Lowering errors also surface when typechecking succeeds.
    let path2 = dir.write(
        "app_lower.contract",
        "\
component App
  view
    column data-state=\"on\" data-role=\"card\"
      text \"bad\" color=\"notacolor\"
",
    );
    let errs2 = contract::compile_path_all(&path2, false)
        .err()
        .expect("undeclared data words + lowering error must fail");
    let ids2: Vec<&str> = errs2.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        ids2,
        vec![
            "bake-undeclared-data",
            "bake-undeclared-data",
            "lower-attr-value"
        ],
        "got {errs2:?}"
    );

    // Independent `bake-undeclared-hatch` also surfaces alongside `bake-undeclared-data`.
    let path3 = dir.write(
        "app_hatch.contract",
        "\
component App
  view
    column data-state=\"on\" hatch=\"missing\"
",
    );
    let errs3 = contract::compile_path_all(&path3, false)
        .err()
        .expect("undeclared data + undeclared hatch must fail");
    let ids3: Vec<&str> = errs3.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        ids3,
        vec!["bake-undeclared-data", "bake-undeclared-hatch"],
        "got {errs3:?}"
    );

    // `compile_path_advised` / `compile_path_for_build` also preserve both undeclared data words
    // and later errors without dropping undeclared data words.
    let advised = contract::compile_path_advised(&path2, false, contract_lower::Profile::Web);
    let adv_errs = advised.compiled.0.err().expect("advised compile must fail");
    let adv_ids: Vec<&str> = adv_errs.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        adv_ids,
        vec![
            "bake-undeclared-data",
            "bake-undeclared-data",
            "lower-attr-value"
        ],
        "advised got {adv_errs:?}"
    );

    // CLI `contract build` text and `--json` also report `bake-undeclared-data` first
    // alongside other errors without counting `bake-undeclared-data` against MAX_DIAGNOSTICS.
    let bin = env!("CARGO_BIN_EXE_contract");
    let json_out = std::process::Command::new(bin)
        .args(["build", path2.to_str().unwrap(), "--json"])
        .output()
        .expect("run contract build --json");
    assert_eq!(json_out.status.code(), Some(1));
    assert!(
        json_out.stderr.is_empty(),
        "{:?}",
        String::from_utf8_lossy(&json_out.stderr)
    );
    let json_text = String::from_utf8(json_out.stdout).unwrap();
    let parsed: Vec<serde_json::Value> = serde_json::from_str(&json_text).unwrap();
    let json_ids: Vec<&str> = parsed
        .iter()
        .map(|entry| entry["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        json_ids,
        vec![
            "bake-undeclared-data",
            "bake-undeclared-data",
            "lower-attr-value"
        ],
        "json output: {json_text}"
    );

    let text_out = std::process::Command::new(bin)
        .args(["build", path2.to_str().unwrap()])
        .output()
        .expect("run contract build");
    assert_eq!(text_out.status.code(), Some(1));
    assert!(
        text_out.stdout.is_empty(),
        "{:?}",
        String::from_utf8_lossy(&text_out.stdout)
    );
    let stderr_text = String::from_utf8(text_out.stderr).unwrap();
    let data_pos = stderr_text.find("[bake-undeclared-data]").unwrap();
    let lower_pos = stderr_text.find("[lower-attr-value]").unwrap();
    assert!(
        data_pos < lower_pos,
        "expected bake-undeclared-data before lower-attr-value:\n{stderr_text}"
    );
}
