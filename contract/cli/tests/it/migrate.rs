//! End-to-end migration of retired dialect spellings.

use super::diagnostics::{diagnostics, App};
use std::process::Command;

fn migrate(file: &std::path::Path) {
    let output = Command::new(env!("CARGO_BIN_EXE_contract"))
        .arg("migrate")
        .arg(file)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn migrate_resolves_nested_record_copies_in_the_named_file() {
    let app = App::new("migrate-records");
    app.write("model.contract", "type Entry = { label: string }\n");
    let before = r#"use Entry from "./model.contract"
component App
  state first = Entry(label="old")
  derive label = Entry(Entry(Entry(first, label="é"), label="b"), label="c").label
  view
    text label
"#;
    let path = app.write("app.contract", before);
    migrate(&path);
    let after = std::fs::read_to_string(&path).unwrap();
    assert_eq!(after.matches(" with {").count(), 3, "{after}");
    assert!(after.contains("Entry(label=\"old\")") && after.contains("é"));
    assert!(diagnostics(&app.run(&["app.contract", "--json"]), 0).is_empty());
    migrate(&path);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), after);

    let invalid = after.replace("Entry(label=\"old\")", "Entry(42, label=\"old\")");
    app.write("app.contract", &invalid);
    migrate(&path);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), invalid);

    let row = before.replace("component App", "component Row");
    let imported = app.write("row.contract", &row);
    let root = "use Row from \"./row.contract\"\ncomponent App:\n  view:\n    Row()\n";
    app.write("app.contract", root);
    let report = contract::check_path(&path);
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.error.id == "type-legacy-record-copy"));
    migrate(&path);
    assert_eq!(std::fs::read_to_string(path).unwrap(), root);
    assert_eq!(std::fs::read_to_string(imported).unwrap(), row);
}

#[test]
fn migrate_checks_exported_functions_with_their_imports_and_localization_tables() {
    let app = App::new("migrate-functions");
    app.write("model.contract", "type Entry = { label: string }\n");
    let functions = app.write(
        "labels.contract",
        "use Entry from \"./model.contract\"\nfn rename(entry: Entry) -> Entry = Entry(entry, label=\"new\")\n",
    );
    migrate(&functions);
    assert!(std::fs::read_to_string(functions)
        .unwrap()
        .contains("entry with { label: \"new\" }"));

    app.write(
        "app.json",
        r#"{"app":{"id":"com.exact.labels","name":"Labels"},"strings":{"base":"fr"}}"#,
    );
    app.write("strings/fr.json", r#"{"label":"Étiquette"}"#);
    let localized = r#"use Entry from "./model.contract"
fn rename(entry: Entry) -> Entry = Entry(entry, label=t("label"))
"#;
    let labels = app.write("labels.contract", localized);
    let policy = contract::WorkspacePolicy::new(&app.0, 1024, 4096).unwrap();
    let preview = contract::CompileSession::with_workspace_policy(policy)
        .migrate_path_source(&labels, localized)
        .unwrap();
    assert!(
        preview.contains("entry with { label: t(\"label\") }"),
        "{preview}"
    );
    assert_eq!(std::fs::read_to_string(&labels).unwrap(), localized);
    migrate(&labels);
    assert_eq!(std::fs::read_to_string(&labels).unwrap(), preview);

    app.write(
        "strings/fr.json",
        &format!(r#"{{"label":"{}"}}"#, "é".repeat(128)),
    );
    let bounded = contract::WorkspacePolicy::new(&app.0, 128, 4096).unwrap();
    let preview = contract::CompileSession::with_workspace_policy(bounded)
        .migrate_path_source(&labels, localized)
        .unwrap();
    assert_eq!(preview, localized);
}

#[test]
fn retired_spellings_are_reported_together_and_migrated_in_one_command() {
    let app = App::new("migrate");
    let before = r#"// list<string>, trim(x), when and each in comments stay.
type Board = {
  values: list<list<string>>,
}
component App
  state value = " each "
  state xs: list<string> = ["a"]
  derive count = length(xs)
  derive title = trim(toUpperCase(value))
  view
    column
      when count > 0
        each x in xs key=x
          text `${trim(x)} when list<string>`
      else when count == 0
        text "trim(x)"
"#;
    let path = app.write("app.contract", before);
    let all = diagnostics(&app.run(&["app.contract", "--json"]), 1);
    assert_eq!(all.len(), 10, "{all:?}");
    for id in [
        "syntax-list-type",
        "syntax-method-form",
        "syntax-view-keyword",
        "syntax-else-keyword",
    ] {
        assert!(all.iter().any(|e| e["id"] == id), "{all:?}");
    }
    let migrated = Command::new(env!("CARGO_BIN_EXE_contract"))
        .arg("migrate")
        .arg(&path)
        .output()
        .unwrap();
    assert!(migrated.status.success(), "{migrated:?}");
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(after.contains("// list<string>, trim(x), when and each in comments stay."));
    assert!(after.contains("values: string[][]"));
    assert!(after.contains(" when list<string>`"));
    let expected = r#"type Board = {
  values: string[][],
}
component App:
  state value = " each "
  state xs: string[] = ["a"]
  derive count = xs.length
  derive title = value.toUpperCase().trim()
  view:
    column:
      if count > 0:
        for x in xs key=x:
          text `${x.trim()} when list<string>`
      elif count == 0:
        text "trim(x)"
"#;
    assert_eq!(
        contract::compile(&after).unwrap().encode(),
        contract::compile(expected).unwrap().encode()
    );
    assert!(diagnostics(&app.run(&["app.contract", "--json"]), 0).is_empty());
    assert_eq!(contract_syntax::migrate::migrate(&after).unwrap(), after);
    // A custom function is a function, including inside a template.
    let custom =
        "fn trim(x: string) -> string = x\ncomponent App:\n  view:\n    text `${trim(\"a\")}`\n";
    assert_eq!(contract_syntax::migrate::migrate(custom).unwrap(), custom);
    // Another malformed construct prevents a write even if earlier edits were safe.
    app.write("app.contract", &(before.to_owned() + "broken\n"));
    let failed = Command::new(env!("CARGO_BIN_EXE_contract"))
        .arg("migrate")
        .arg(&path)
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        before.to_owned() + "broken\n"
    );
}

#[test]
fn a_multiline_match_ends_before_the_next_action() {
    let src = r#"component App
  state n = 0
  derive v = (n == 0 ? 2 : match [1].at(0) {
    case some(x) => x,
    case none => 0 })
  action inc
    if n == 0
      n = 1
    else if n == 1
      n = 2
  view
    button press=inc
      text (v == 2 ? "Go" : "Stop")
"#;
    let nested = src.replace(
        "=> x,",
        r#"=> match ["}"].at(0) {
      case some(_) => x,
      case none => 1 },"#,
    );
    let unwrapped = |s: &str| {
        s.replace("(n == 0 ? 2 : match", "match")
            .replace("0 })", "0 }")
    };
    for input in [src, &nested, &unwrapped(src), &unwrapped(&nested)] {
        let control = contract::migrate_source(&input.replace("0 }", "0\n  }")).unwrap();
        let after = contract::migrate_source(input).unwrap();
        assert_eq!(contract::migrate_source(&after).unwrap(), after);
        assert_eq!(
            contract::compile(&after).unwrap().encode(),
            contract::compile(&control).unwrap().encode()
        );
    }
}

#[test]
fn retired_spellings_are_not_cut_off_at_the_diagnostic_limit() {
    let app = App::new("many-retired");
    let mut src = "component App\n".to_string();
    for i in 0..35 {
        src.push_str(&format!("  derive value{i} = trim(\"a\")\n"));
    }
    src.push_str("  view\n    text value0\n");
    app.write("app.contract", &src);
    let all = diagnostics(&app.run(&["app.contract", "--json"]), 1);
    assert_eq!(all.len(), 35);
    assert!(all.iter().all(|e| e["id"] == "syntax-method-form"));
    contract::compile(&contract_syntax::migrate::migrate(&src).unwrap()).unwrap();
}

#[test]
fn migration_preserves_compound_receivers_multiline_arguments_and_utf8_templates() {
    let before = r#"component App
  state text = "é a"
  derive clipped = slice(
    true ? trim(text) : "x",
    0, 1)
  derive joined = join(map(["a", "b"], x => trim(x)), ",")
  view
    text `é ${length(trim(text))} ${includes(text, "a")}`
"#;
    let expected = r#"component App
  state text = "é a"
  derive clipped = (true ? text.trim() : "x").slice(0, 1)
  derive joined = ["a", "b"].map(x => x.trim()).join(",")
  view
    text `é ${text.trim().length} ${text.includes("a")}`
"#;
    let after = contract_syntax::migrate::migrate(before).unwrap();
    assert_eq!(
        contract::compile(&after).unwrap().encode(),
        contract::compile(expected).unwrap().encode()
    );
}

#[test]
fn migration_preserves_call_and_type_trivia_and_accepts_trailing_commas() {
    let before = r#"fn first(xs: list // type-name trivia
  <list // inner-type-name trivia
    <string>>) -> string = (trim // function-name trivia
      (" é ", // receiver trailing trivia
      ))
component App
  state value = " é "
  derive size = length(value,)
  derive nested = (length // outer-name trivia
    (trim // inner-name trivia
      (value, // inner trailing trivia
      ), // outer trailing trivia
    ))
  derive piece = slice(value, 0, 1, // argument trailing trivia
  )
  view
    text `${size} ${nested} ${piece}`
"#;
    let expected = r#"fn first(xs: string[][]) -> string = " é ".trim()
component App:
  state value = " é "
  derive size = value.length
  derive nested = value.trim().length
  derive piece = value.slice(0, 1)
  view:
    text `${size} ${nested} ${piece}`
"#;
    let after = contract_syntax::migrate::migrate(before).unwrap();
    let comments = |source: &str| {
        source
            .lines()
            .filter_map(|line| line.split_once("//").map(|(_, text)| text.to_owned()))
            .collect::<Vec<_>>()
    };
    assert_eq!(comments(&after), comments(before));
    assert_eq!(
        contract::compile(&after).unwrap().encode(),
        contract::compile(expected).unwrap().encode()
    );
    assert_eq!(contract_syntax::migrate::migrate(&after).unwrap(), after);
}

#[test]
fn list_projection_matches_the_current_plan_after_migration() {
    for (old, style) in [
        (
            r#"appearance="auto" listStyle="inset-grouped""#,
            "inset-grouped",
        ),
        (r#"listStyle="grouped" appearance="auto""#, "grouped"),
        (r#"appearance="auto" listStyle="plain""#, "plain"),
        (r#"appearance="auto""#, "inset-grouped"),
        (r#"appearance="none""#, "none"),
        (r#"appearance=(("auto"))"#, "inset-grouped"),
        (r#"appearance=("none")"#, "none"),
        (r#"appearance=("auto") listStyle=("plain")"#, "plain"),
    ] {
        let body = if style == "none" {
            "text \"Own\""
        } else {
            "section\n        row\n          text \"Mount Fuji\""
        };
        let list = |attrs: &str| {
            format!(
                "component App\n  view\n    list id=\"pages\" {attrs} height=300\n      {body}\n"
            )
        };
        let migrated = contract_syntax::migrate::migrate(&list(old)).unwrap();
        let expected = list(&format!(r#"listStyle="{style}""#));
        assert_eq!(
            contract::compile(&migrated).unwrap().encode(),
            contract::compile(&expected).unwrap().encode(),
            "{old}"
        );
    }
}

#[test]
fn migrate_scoped_properties_reaches_the_compiler_and_preserves_shadowing() {
    let app = App::new("scoped-css");
    let before = r##"component App:
  state on = true
  view:
    column --ink="#112233" --gap="12px":
      text "var(--ink)" color="var(--ink)" padding="var(--gap)"
      if on:
        column --ink="#abcdef":
          text "Nested" color="var(--ink, red)"
      text "Outer" color="var(--ink)"
"##;
    let path = app.write("app.contract", before);
    let migrate = || {
        Command::new(env!("CARGO_BIN_EXE_contract"))
            .args(["migrate"])
            .arg(&path)
            .output()
            .unwrap()
    };
    assert!(migrate().status.success());
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(
        after.contains(r##"text "var(--ink)" color="#112233" padding="12px""##),
        "{after}"
    );
    assert!(
        after.contains(r##"text "Nested" color="#abcdef""##),
        "{after}"
    );
    assert!(
        after.contains(r##"text "Outer" color="#112233""##),
        "{after}"
    );
    contract::compile(&after).unwrap();
    assert!(migrate().status.success());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), after);
}

#[test]
fn property_aliases_bind_at_the_declaration_and_keep_css_token_boundaries() {
    let before = r##"component App:
  state dark = false
  view:
    column --frozen="var(--ink)" --n="5" --gap="12px" --ink="#123456":
      column --ink="#abcdef":
        text "é" color=(dark ? "var(--frozen)" : "VAR(--ink, var(--other))") margin-left="calc(var(--gap) + 2px)"
        text "var(--ink)" aria-label="var(--gap)"
"##;
    let after = contract::migrate_source(before).unwrap();
    let expanded = r##"component App:
  state dark = false
  view:
    column:
      column:
        text "é" color=(dark ? "#123456" : "#abcdef") margin-left="calc(12px + 2px)"
        text "var(--ink)" aria-label="var(--gap)"
"##;
    assert_eq!(after, expanded);
    assert_eq!(
        contract::compile(&after).unwrap().encode(),
        contract::compile(expanded).unwrap().encode()
    );
    let fragments = before.replace("calc(var(--gap) + 2px)", "var(--n)px");
    assert!(contract::migrate_source(&fragments)
        .unwrap()
        .contains(r#"margin-left="5 px""#));
}

#[test]
fn scoped_properties_keep_source_trivia_and_unrelated_design_reads() {
    let before = "component App:\r\n  view:\r\n    column:\r\n      column:\r\n        --ink=\"red\" // keep the comment\r\n        text \"été\" color=\"var(--ink)\"\r\n      text \"outside\" color=\"var(--ink)\"\r\n";
    let after = contract::migrate_source(before).unwrap();
    assert!(after.contains("// keep the comment\r\n"));
    assert!(after.contains("text \"été\" color=\"red\"\r\n"));
    assert!(after.ends_with("text \"outside\" color=\"var(--ink)\"\r\n"));
    assert_eq!(after.matches('\n').count(), after.matches("\r\n").count());
    let multiline = "component App:\n  view:\n    column --ink=(\n      `red`\n    ):\n      text \"x\" color=`var(--ink)`\n";
    assert_eq!(
        contract::migrate_source(multiline).unwrap(),
        "component App:\n  view:\n    column:\n      text \"x\" color=\"red\"\n"
    );
}

#[test]
fn captured_safe_area_suggests_padding_on_the_declaring_box() {
    let source = r#"component App
  view
    column -exact-safe-area="left right bottom" --diary-right="var(--exact-safe-area-inset-right)"
      text "Today" padding-right="var(--diary-right)"
"#;
    let error = contract::migrate_source(source).unwrap_err().remove(0);
    assert_eq!(error.id, "migrate-scoped-property");
    assert_eq!((error.span.line, error.span.col), (3, 49));
    let padding = r#"padding-right="var(--exact-safe-area-inset-right)""#;
    assert!(
        error
            .message
            .contains(&format!("`{padding}` on the declaring box"))
            && error.message.contains("env(safe-area-inset-right)")
            && error.message.contains("`-exact-safe-area`"),
        "{error:?}"
    );
    contract::compile(&format!(
        "component App:\n  view:\n    column {padding}:\n      text \"Today\"\n"
    ))
    .unwrap();
}

#[test]
fn migration_refuses_properties_whose_value_or_read_would_move() {
    let app = App::new("refuse-scoped-css");
    for (decl, reader, why) in [
        ("--ink=value", "text \"hi\"", "computed value"),
        (
            "--ink=\"var(--b)\" --b=\"var(--ink)\"",
            "text \"hi\"",
            "cycle",
        ),
        (
            "--ink=\"var(--good, var(--ink))\" --good=\"red\"",
            "text \"hi\"",
            "cycle",
        ),
        (
            "--ink=\"/*rule*/ inherit\"",
            "text \"hi\"",
            "cascade keyword",
        ),
        (
            "--ink=\"var(--exact-safe-area-inset-top, 0px)\"",
            "text \"hi\"",
            r#"padding-top="var(--exact-safe-area-inset-top)""#,
        ),
        (
            "--ink=\"var(--exact-safe-area-inset-middle)\"",
            "text \"hi\"",
            "resolve --exact-safe-area-inset-middle",
        ),
        ("--ink=\"red\"", "Child()", "component or slot"),
        ("--ink=\"red\"", "outlet", "routed component"),
        (
            "--ink=\"red\"",
            "text \"hi\" color=\"var(--ink\"",
            "close the CSS value",
        ),
        ("--ink=\"red\"", "text \"hi\" color=value", "computed style"),
    ] {
        let source = format!("component App:\n  state value = \"red\"\n  view:\n    column {decl}:\n      {reader}\n");
        let errors = contract::migrate_source(&source).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.id == "migrate-scoped-property" && e.message.contains(why)),
            "{source}: {errors:?}"
        );
    }
    let source = "component App:\n  state v = \"blue\"\n  view:\n    column --first=\"red\":\n      column --second=v\n";
    let legacy = format!("shape Meal\n  title: string\n\n{source}");
    let refusal = contract::migrate_source(&legacy).unwrap_err().remove(0);
    assert_eq!((refusal.span.line, refusal.span.col), (8, 14));
    let path = app.write("app.contract", source);
    let output = Command::new(env!("CARGO_BIN_EXE_contract"))
        .arg("migrate")
        .arg(&path)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("5:14"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}

#[test]
fn press_feedback_keeps_block_children_and_trailing_attributes() {
    let source = r#"component App
  state n = 0
  derive enabled = n >= 0 and n < 9
  action inc
    n = n + 1
  view
    button disabled=(not enabled) press=inc PAINT
      text "Go"
"#;
    let paint = "-exact-press-scale=(enabled ? 0.97 : 1)";
    let expected = source.replace(
        "PAINT",
        "padding=4\n      :active\n        scale=(enabled ? 0.97 : 1)",
    );
    let expected = contract::compile(&contract::migrate_source(&expected).unwrap())
        .unwrap()
        .encode();
    for attrs in [format!("{paint} padding=4"), format!("padding=4 {paint}")] {
        let after = contract::migrate_source(&source.replace("PAINT", &attrs)).unwrap();
        assert_eq!(contract::migrate_source(&after).unwrap(), after);
        assert_eq!(contract::compile(&after).unwrap().encode(), expected);
    }
}
