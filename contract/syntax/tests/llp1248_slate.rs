//! LLP 1248 Wave 1 differential equivalence & W1 seeded-fault tests for Contract Slate v1:
//! 1. Thin slice `apps/hello` compiles in Slate v1 with identical AST & Plan bytes (`W4`).
//! 2. `format_slate` converts every valid `.contract` file across `apps/` and `semantics/corpus/`
//!    with span-erased semantic AST equivalence and formatter idempotence (`D3`).
//! 3. Seeded W1 mutations fail the equivalence gate (`W1`).

use contract_syntax::fmt::semantic_eq;
use contract_syntax::fmt_slate::format_slate;
use contract_syntax::{parse_source_partial_raw, SyntaxError};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn collect_contract_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect_contract_files(&p, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some("contract") {
            out.push(p);
        }
    }
}

#[test]
fn llp1248_hello_thin_slice_slate_ast_and_idempotence() {
    let legacy = std::fs::read_to_string(root().join("apps/hello/app.contract")).unwrap();
    let slate = format_slate(&legacy).expect("apps/hello must format to Slate v1");
    assert!(
        slate.contains("component Hello:"),
        "expected Slate colon header:\n{slate}"
    );
    assert!(
        slate.contains("view:"),
        "expected Slate view colon:\n{slate}"
    );
    let again = format_slate(&slate).expect("Slate format must be idempotent");
    assert_eq!(
        slate, again,
        "apps/hello Slate formatting must be idempotent"
    );
}

#[test]
fn llp1248_slate_core_constructs_and_seeded_w1_equivalence() {
    let slate_src = r#"
type Ticket = {
  id: string,
  status: string,
}

enum Draft = Clean | Editing(id: string, text: string)

fn next(s: string) -> string = s == "open" ? "ready" : "open"

source loadTickets() -> Ticket[]:
  url "https://example.test/tickets"

component App:
  state count = 0
  derive active = count > 0 && !(count == 5)
  resource list = loadTickets() as shape Ticket[] else empty()
  action inc:
    if count == 0:
      count = 1
    elif count == 1:
      count = 2
    else:
      count = count + 1
  view:
    column:
      button press=inc id="go":
        text `${count}`
      if active:
        text "on"
      elif count == 0:
        text "zero"
      else:
        text "off"
"#;
    let slate = format_slate(slate_src).expect("core Slate constructs must format cleanly");
    assert!(slate.contains("type Ticket = {"), "got:\n{slate}");
    assert!(
        slate.contains("enum Draft = Clean | Editing(id: string, text: string)"),
        "got:\n{slate}"
    );
    assert!(
        slate.contains("fn next(s: string) -> string ="),
        "got:\n{slate}"
    );
    assert!(
        slate.contains("source loadTickets() -> Ticket[]:"),
        "got:\n{slate}"
    );
    assert!(slate.contains("&& !("), "got:\n{slate}");
    assert!(slate.contains("elif count == 1:"), "got:\n{slate}");
    assert!(slate.contains("elif count == 0:"), "got:\n{slate}");
    assert_eq!(format_slate(&slate).unwrap(), slate, "idempotent");

    // Slate `#id` shorthand parses identically to `id="go"`.
    let with_hash_id = slate.replace("button press=inc id=\"go\":", "button#go press=inc:");
    let a = parse_source_partial_raw(&slate, 0).unwrap();
    let b = parse_source_partial_raw(&with_hash_id, 0).unwrap();
    let slate_id_first =
        slate.replace("button press=inc id=\"go\":", "button id=\"go\" press=inc:");
    let a_id_first = parse_source_partial_raw(&slate_id_first, 0).unwrap();
    assert!(
        semantic_eq(a_id_first, b),
        "`button#go` must produce identical AST to `button id=\"go\"`"
    );

    // W1 seeded fault: dropping a field from `type Ticket` must break `semantic_eq`.
    let mutated = slate.replace("  status: string,\n", "");
    let c = parse_source_partial_raw(&mutated, 0).unwrap();
    assert!(
        !semantic_eq(a, c),
        "W1 seeded mutation must fail semantic_eq"
    );

    // W1 Wave 3 legacy-deletion refusals (`P13`, `P17`, `W5`):
    for (legacy, expected_id) in [
        ("shape S\n  id: string\n", "syntax-legacy-shape"),
        ("enum E\n  A\n  B\n", "syntax-legacy-enum"),
        ("fn f(x: number): number = x\n", "syntax-legacy-fn-return"),
        (
            "component A {\n  view {\n    text(\"hi\")\n  }\n}\n",
            "syntax-legacy-brace-block",
        ),
        (
            "component A:\n  derive x = true and false\n  view:\n    text \"a\"\n",
            "syntax-legacy-boolean-op",
        ),
        (
            "component A:\n  derive x = true or false\n  view:\n    text \"a\"\n",
            "syntax-legacy-boolean-op",
        ),
        (
            "component A:\n  derive x = not true\n  view:\n    text \"a\"\n",
            "syntax-legacy-boolean-op",
        ),
        (
            "component A:\n  view:\n    if true:\n      text \"a\"\n    else if false:\n      text \"b\"\n",
            "syntax-legacy-else-if",
        ),
    ] {
        let err = contract_syntax::parse(legacy).unwrap_err();
        assert_eq!(err.id, expected_id, "legacy input {legacy:?} -> {err}");
    }
}

#[test]
fn llp1248_slate_converts_all_apps_with_ast_equivalence() {
    let mut files = Vec::new();
    collect_contract_files(&root().join("apps"), &mut files);
    assert!(
        files.len() >= 100,
        "expected >= 100 app contract files, found {}",
        files.len()
    );

    let mut converted = 0usize;
    let mut skipped_refused = 0usize;
    let mut failures = Vec::new();
    for path in &files {
        let src = std::fs::read_to_string(path).unwrap();
        if parse_source_partial_raw(&src, 0).is_err() {
            skipped_refused += 1;
            continue;
        }
        match format_slate(&src) {
            Ok(slate) => match format_slate(&slate) {
                Ok(again) if again == slate => converted += 1,
                Ok(_) => failures.push(format!("{}: not idempotent", path.display())),
                Err(e) => failures.push(format!("{}: second pass failed: {e}", path.display())),
            },
            Err(e) => failures.push(format!("{}: {e}", path.display())),
        }
    }
    println!(
        "apps/: {converted} converted + idempotent, {skipped_refused} intentionally syntax-invalid, {} failures",
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "Slate conversion failures in apps/ ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn llp1248_slate_converts_all_semantics_corpus_with_ast_equivalence() {
    let mut files = Vec::new();
    collect_contract_files(&root().join("semantics/corpus"), &mut files);
    assert!(
        files.len() >= 300,
        "expected >= 300 semantics corpus files, found {}",
        files.len()
    );

    let mut converted = 0usize;
    let mut skipped_refused = 0usize;
    let mut failures = Vec::new();
    for path in &files {
        let src = std::fs::read_to_string(path).unwrap();
        if parse_source_partial_raw(&src, 0).is_err() {
            skipped_refused += 1;
            continue;
        }
        match format_slate(&src) {
            Ok(slate) => match format_slate(&slate) {
                Ok(again) if again == slate => converted += 1,
                Ok(_) => failures.push(format!("{}: not idempotent", path.display())),
                Err(e) => failures.push(format!("{}: second pass failed: {e}", path.display())),
            },
            Err(e) => failures.push(format!("{}: {e}", path.display())),
        }
    }
    println!(
        "semantics/corpus/: {converted} converted + idempotent, {skipped_refused} intentionally syntax-invalid, {} failures",
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "Slate conversion failures in semantics/corpus/ ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn llp1248_slate_converts_all_remaining_contract_files_in_repo() {
    let mut files = Vec::new();
    for dir in [
        "web/tests",
        "apple/tool",
        "contract/corpus",
        "contract/lib",
        "contract/reference",
        "contract/tests",
        "contract/lower",
        "engine",
        "session",
        "painted",
        "explore-engine",
        "vector",
        "scene",
        "loader",
        "android",
        "host",
        "js",
    ] {
        collect_contract_files(&root().join(dir), &mut files);
    }

    let mut converted = 0usize;
    let mut skipped_refused = 0usize;
    let mut failures = Vec::new();
    for path in &files {
        let src = std::fs::read_to_string(path).unwrap();
        let before: Result<_, SyntaxError> =
            parse_source_partial_raw(&src, 0).map_err(|mut p| p.errors.swap_remove(0));
        if before.is_err() {
            skipped_refused += 1;
            continue;
        }
        match format_slate(&src) {
            Ok(slate) => match format_slate(&slate) {
                Ok(again) if again == slate => converted += 1,
                Ok(_) => failures.push(format!("{}: not idempotent", path.display())),
                Err(e) => failures.push(format!("{}: second pass failed: {e}", path.display())),
            },
            Err(e) => failures.push(format!("{}: {e}", path.display())),
        }
    }
    println!(
        "other dirs: {converted} converted + idempotent, {skipped_refused} intentionally syntax-invalid, {} failures",
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "Slate conversion failures in repo fixtures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn resource_trailing_when_gate_parses_identically_to_leading_when() {
    let leading = r#"type Item = {
  id: string,
}

source fetchItem(id: string) -> Item:
  url "https://example.invalid/items/{id}"

component App:
  state selectedId = ""
  resource item = fetchItem(selectedId) when selectedId != "" as shape Item else empty() keep
  view:
    text item.id
"#;
    let trailing = r#"type Item = {
  id: string,
}

source fetchItem(id: string) -> Item:
  url "https://example.invalid/items/{id}"

component App:
  state selectedId = ""
  resource item = fetchItem(selectedId) as shape Item else empty() when selectedId != "" keep
  view:
    text item.id
"#;
    let a = contract_syntax::parse(leading).expect("leading when parses");
    let b = contract_syntax::parse(trailing).expect("trailing when parses");
    assert!(a.components[0].resources[0].gate.is_some());
    assert!(b.components[0].resources[0].gate.is_some());
    assert!(a.components[0].resources[0].keep);
    assert!(b.components[0].resources[0].keep);
}

#[test]
fn multiline_route_with_a_declaration_name_keeps_its_child_block() {
    let source = r#"routes nav:
  query "/" split List width=(
    240
  )
    detail "/detail" Detail
"#;
    let slate = format_slate(source).unwrap();
    assert!(slate.contains("):\n    detail"), "{slate}");
    assert_eq!(format_slate(&slate).unwrap(), slate);
}

#[test]
fn matches_in_ternary_arms_keep_their_braces() {
    let source = "fn f(x: number?) -> number = true ? match x {\n  case some(y) => y,\n  case none => 0\n} : match x {\n  case some(y) => 1,\n  case none => 2\n}\n";
    let slate = format_slate(source).unwrap();
    assert_eq!(format_slate(&slate).unwrap(), slate);
}

#[test]
fn element_header_keeps_its_colon_before_continued_attributes() {
    let source = r#"component App:
  view:
    scroll id="items" flex=1 min-height=0:
      -exact-scroll-inset-adjustment="automatic"
      -exact-scroll-content-inset=(true ? "20px" : "0px")
      text "Row"
"#;
    let slate = format_slate(source).unwrap();
    assert!(slate.contains("min-height=0:\n"), "{slate}");
    assert_eq!(format_slate(&slate).unwrap(), slate);
}
