//! The generated TypeScript seam follows the plan types.
//! @ref LLP 1027 D5 — a wrong-shaped answer is a build refusal.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const CONTRACT: &str = r#"
type Item = {
  id: string,
  enabled: bool,
  scores: number[],
  child: string?,
}

component App:
  state query = ""
  resource items = search(query) as shape Item[]
  resource found = find(query) as shape Item?
  mutation outcome as shape Item refreshes items
  action save:
    send outcome = save(query, true)
  view:
    text `${items.length}`
"#;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "exact-types-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.0.join(file), text).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

/// The app interface of `storage.fs.compressImage` (LLP 1069.002 A1) as
/// docs/reference.md gives it: the declaration apps type-check against says
/// options in and the record out. Kept beside the tsc check (the async lane),
/// which the default checks skip: an Ibex refresh once replaced the
/// declaration with the engine's positional binding and nothing failed.
#[test]
fn generated_request_init_names_cache_modes_and_preloads() {
    let declarations = contract::typescript(&contract::compile(CONTRACT).unwrap()).unwrap();
    assert!(declarations.contains("exactUploadProgress?: false;"));
    assert!(declarations.contains(r#"Omit<RequestInit, "exactUploadProgress"> & { exactUploadProgress?: boolean; exactStream:"#));
    assert!(declarations.contains("exactPreload?: string;"));
    assert!(declarations.contains("exactPrefetch?: boolean;"));
    assert!(declarations.contains(
        "Checked on every host; the request is made as written. No host holds its reply yet."
    ));
    assert!(declarations.contains("cache?: \"default\" | \"no-store\" | \"reload\" | \"no-cache\" | \"force-cache\" | \"only-if-cached\";"));
}

#[test]
fn compress_image_is_declared_as_the_docs_give_it() {
    let declared = include_str!("../../../../data/storage.d.ts");
    for line in [
        "compressImage(from: string, to: string, options: CompressImageOptions): Promise<CompressedImage>;",
        "readonly maxDimension: number;",
        "readonly maxBytes: number;",
        "readonly type?: \"image/jpeg\" | \"image/png\";",
        "readonly type: \"image/jpeg\" | \"image/png\";",
        "readonly width: number;",
        "readonly height: number;",
        "readonly size: number;",
        "readonly path: string;",
        "transformImage(from: string, to: string, options?: TransformImageOptions): Promise<TransformedImage>;",
        "readonly resizeQuality?: \"pixelated\" | \"low\" | \"medium\" | \"high\";",
        "readonly colorSpace: \"srgb\" | \"display-p3\" | \"other\";",
        "readonly metadata: \"keep\" | \"no-location\" | \"none\";",
    ] {
        assert!(declared.contains(line), "storage.d.ts lost `{line}`");
    }
    // The engine's positional binding is the prelude's to adapt, never the app's.
    assert!(!declared.contains("compressImage(from: string, to: string, maxDimension"));
    let reference = include_str!("../../../reference/docs/reference.md");
    assert!(
        reference.contains("`storage.fs.compressImage(from, to, {maxDimension, maxBytes, type})`")
    );
    assert!(reference.contains("`storage.fs.transformImage(from, to, options)`"));
}

#[test]
fn the_cli_emits_types_and_refuses_bad_inputs_without_touching_last_good_output() {
    let fixture = Fixture::new();
    fixture.write("app.contract", CONTRACT);
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_contract"))
            .args(args)
            .current_dir(&fixture.0)
            .output()
            .unwrap()
    };
    let stdout = invoke(&["types", "app.contract"]);
    assert!(stdout.status.success());
    let written = invoke(&["types", "app.contract", "-o", "app.d.ts"]);
    assert!(written.status.success());
    assert!(written.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&written.stderr),
        "types: wrote app.d.ts\n"
    );
    assert_eq!(
        stdout.stdout,
        std::fs::read(fixture.0.join("app.d.ts")).unwrap()
    );
    for args in [
        vec!["types"],
        vec!["types", "app.contract", "-o"],
        vec!["types", "app.contract", "--unknown"],
    ] {
        assert_eq!(invoke(&args).status.code(), Some(2));
    }
    fixture.write("app.contract", "not a contract");
    assert_eq!(
        invoke(&["types", "app.contract", "-o", "app.d.ts"])
            .status
            .code(),
        Some(1)
    );
    assert_eq!(
        stdout.stdout,
        std::fs::read(fixture.0.join("app.d.ts")).unwrap()
    );
}

#[test]
fn malformed_plan_tables_are_refused_before_generating_types() {
    let mut plan = contract::compile(CONTRACT).unwrap();
    plan.sources[0].params.len = u32::MAX;
    assert!(contract::typescript(&plan).is_err());
}

#[test]
fn router_shapes_are_already_named_by_the_plan_type_generator() {
    let plan = contract::compile(include_str!("../../../corpus/routes.contract")).unwrap();
    let declaration = contract::typescript(&plan).unwrap();
    for name in ["Router", "Tab", "Entry", "Params"] {
        let (id, row) = plan
            .types
            .iter()
            .enumerate()
            .find(|(_, r)| plan.str(r.name) == name)
            .unwrap();
        let prefix = format!("type T{id} = {{ ");
        let line = declaration
            .lines()
            .find(|l| l.starts_with(&prefix))
            .unwrap();
        for field in
            &plan.fields[row.fields.start as usize..(row.fields.start + row.fields.len) as usize]
        {
            assert!(line.contains(&format!("\"{}\": T{};", plan.str(field.name), field.ty.0)));
        }
    }
}

// LLP 1116.006 D7: a builder reads the top of app.contract.d.ts, not its declarations.
#[test]
fn the_file_opens_with_what_app_ts_writes_one_line_each() {
    let declaration = contract::typescript(&contract::compile(CONTRACT).unwrap()).unwrap();
    let top: Vec<&str> = declaration.lines().take(30).collect();
    for line in [
        "//   export find: (string) => Item | null",
        "//   export save: (string, boolean) => Item",
        "//   export search: (string) => Item[]",
        "// Named record shapes are exported directly below (and via `type Item = Result<'save'>`).",
        "//   Item = { id: string; enabled: boolean; scores: number[]; child: string | null }",
    ] {
        assert!(
            top.contains(&line),
            "{line} is not in the top:\n{}",
            top.join("\n")
        );
    }
    // Comments only, ahead of the declarations, which are as they were.
    let summary = declaration.split("\n\n").next().unwrap();
    assert!(summary.lines().all(|l| l.starts_with("//")), "{summary}");
    assert!(declaration.contains("\nexport interface SourceMap {\n  \"find\": { args: [T"));

    // The router's shapes are the runner's, so they are left out; a shape names the shapes inside it.
    let routes = contract::typescript(
        &contract::compile(include_str!("../../../corpus/routes.contract")).unwrap(),
    )
    .unwrap();
    let summary = routes.split("\n\n").next().unwrap();
    for name in ["Router", "Tab", "Entry", "Params"] {
        assert!(!summary.contains(&format!("//   {name} = ")), "{summary}");
    }
    assert!(
        summary
            .lines()
            .any(|l| l == "//   export loadPeople: (string[]) => Person[]"),
        "{summary}"
    );
    assert!(
        summary
            .lines()
            .any(|l| l == "//   Person = { id: string; name: string; post: string }"),
        "{summary}"
    );
    assert!(
        summary.contains("`type Person = Result<'loadPeople'>[number]`"),
        "{summary}"
    );
}

#[test]
fn the_summary_preserves_enum_members_and_array_precedence() {
    for (field_type, summary_type) in [
        (r#"enum<"open", "done">"#, r#""open" | "done""#),
        (r#"enum<"open", "done">[]"#, r#"("open" | "done")[]"#),
        (
            r#"option<enum<"open", "done">>"#,
            r#""open" | "done" | null"#,
        ),
        (
            r#"option<enum<"open", "done">[]>"#,
            r#"("open" | "done")[] | null"#,
        ),
        (
            r#"option<enum<"open", "done">>[]"#,
            r#"("open" | "done" | null)[]"#,
        ),
        (r#"enum<"open", "done">[][]"#, r#"("open" | "done")[][]"#),
        (r#"enum<"open">[]"#, r#""open"[]"#),
        (
            r#"enum<"say \"hi\"", "back\\slash">"#,
            r#""say \"hi\"" | "back\\slash""#,
        ),
        ("enum<\"a\u{2028}b\">", r#""a\u2028b""#),
        ("enum<\"a\u{2029}b\">", r#""a\u2029b""#),
    ] {
        let source = format!(
            "type Item = {{\n  id: string,\n  kind: {field_type},\n}}\n\n\
             component App\n  resource item = load() as shape Item\n  view\n    text \"hi\"\n"
        );
        let declaration = contract::typescript(&contract::compile(&source).unwrap()).unwrap();
        let summary = declaration.split("\n\n").next().unwrap();
        let expected = format!("//   Item = {{ id: string; kind: {summary_type} }}");
        assert!(
            summary.lines().any(|line| line == expected),
            "{expected} is missing for {field_type}:\n{summary}"
        );
    }
}

#[test]
fn a_contract_without_sources_has_no_summary() {
    let declaration = contract::typescript(
        &contract::compile("component App\n  view\n    text \"hi\"\n").unwrap(),
    )
    .unwrap();
    assert!(!declaration.contains("What app.ts writes"));
    assert!(declaration.starts_with(
        "// @generated from Contract source signatures; do not edit.\n\
         // Static types do not replace runtime shape, identity, or grant checks.\n\n"
    ));
}

#[test]
fn unknown_handlers_continue_through_siblings_children_and_timer_targets() {
    let source="component App\n  action save\n    let done = true\n  task first mount\n    every(1000, saev)\n  task second mount\n    every(2000, svae)\n  view\n    column\n      button \"Save\" press=saev\n      column\n        button \"Save again\" press=svae\n";
    let timers = source
        .replace("press=saev", "press=save")
        .replace("press=svae", "press=save");
    let errors = contract::compile_path_source_all(Path::new("app.contract"), &timers, false)
        .err()
        .expect("unknown actions refuse");
    let unknown: Vec<_> = errors
        .iter()
        .filter(|e| e.id == "analyze-unknown-action")
        .collect();
    assert_eq!(unknown.len(), 2, "{errors:?}");
    assert!(
        unknown.iter().all(
            |e| e.message.contains("save") || e.related.iter().any(|r| r.note.contains("save"))
        ),
        "{unknown:?}"
    );
}

#[test]
fn types_check_is_read_only_and_build_reports_only_changed_declarations() {
    let fixture = Fixture::new();
    fixture.write("app.contract", CONTRACT);
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_contract"))
            .args(args)
            .current_dir(&fixture.0)
            .output()
            .unwrap()
    };
    let check = || run(&["types", "--check", "app.contract"]);
    assert_eq!(check().status.code(), Some(1));
    assert!(!fixture.0.join("app.contract.d.ts").exists());
    fixture.write("app.contract.d.ts", "stale");
    assert_eq!(check().status.code(), Some(1));
    assert_eq!(
        std::fs::read_to_string(fixture.0.join("app.contract.d.ts")).unwrap(),
        "stale"
    );
    // Under --json the array is the whole reply: the declaration is rewritten unsaid.
    let built = run(&["build", "app.contract", "--json"]);
    assert!(built.status.success(), "{built:?}");
    assert_eq!(built.stdout, b"[]\n");
    assert!(built.stderr.is_empty(), "{built:?}");
    assert!(check().status.success());
    fixture.write("app.contract.d.ts", "stale");
    let built = run(&["build", "app.contract"]);
    assert!(String::from_utf8_lossy(&built.stderr)
        .contains("app.contract.d.ts: regenerated, since a source's signature changed"));
    assert!(check().status.success());
    let repeated = run(&["build", "app.contract", "--json"]);
    assert!(repeated.status.success());
    assert!(repeated.stderr.is_empty());
    assert!(run(&["types", "app.contract", "-o", "other.d.ts"])
        .status
        .success());
    assert!(
        run(&["types", "app.contract", "--check", "-o", "other.d.ts"])
            .status
            .success()
    );
}

#[test]
fn refreshes_does_not_declare_a_typescript_overlay_hook() {
    let dts = contract::typescript(&contract::compile(CONTRACT).unwrap()).unwrap();
    assert!(dts.contains("export type MutationSource = \"save\";"));
    assert!(!dts.contains("export type Overlay ="));
    assert!(!dts.contains("export type Write ="));
}

#[test]
fn mutation_source_types_follow_compiled_sends_in_imported_and_inlined_actions() {
    let fixture = Fixture::new();
    fixture.write(
        "composer.contract",
        "component Composer\n  props\n    post: action\n  state taps = 0\n  action activate\n    taps = taps + 1\n    post()\n  view\n    button \"Post\" press=activate\n",
    );
    fixture.write(
        "app.contract",
        "use Composer from \"./composer.contract\"\ncomponent App\n  resource status = status() as shape bool\n  mutation posted as shape bool\n  mutation changed as shape bool\n  action post\n    send posted = post-note()\n  action change\n    send changed = change-note()\n  view\n    column\n      Composer(post=post)\n      Composer(post=post)\n      button \"Change\" press=change\n",
    );
    let plan = contract::compile_path(&fixture.0.join("app.contract")).unwrap();
    let declarations = contract::typescript(&plan).unwrap();
    assert!(
        declarations.contains("export type MutationSource = \"change-note\" | \"post-note\";"),
        "{declarations}"
    );
    let plan = contract::compile(
        "component App\n  resource ready = status() as shape bool\n  view\n    text \"Ready\"\n",
    )
    .unwrap();
    assert!(contract::typescript(&plan)
        .unwrap()
        .contains("export type MutationSource = never;"));
}

#[test]
fn named_record_types_exported_without_builtin_or_container_collisions() {
    let src = r#"type Write = {
  id: number,
}
type Overlay = {
  writes: Write[],
}
type TextStats = {
  words: number,
  chars: number,
}
type Result = {
  code: string,
}
type Store = {
  name: string,
}
component App:
  resource stats = analyze("hi") as shape TextStats else empty(words=0, chars=0)
  resource res = check() as shape Result else empty(code="")
  resource st = loadStore() as shape Store else empty(name="")
  resource layer = loadLayer() as shape Overlay
  view:
    column:
      text stats.words
      text st.name
      text res.code
"#;
    let plan = contract::compile(src).unwrap();
    let dts = contract::typescript(&plan).unwrap();
    for name in ["TextStats", "Overlay", "Write"] {
        assert!(
            dts.contains(&format!("export type {name} = T")),
            "authored record {name} must be exported"
        );
    }
    assert!(
        !dts.contains("export type Result = T"),
        "built-in collision Result must NOT be re-exported"
    );
    assert!(
        !dts.contains("export type Store = T"),
        "built-in collision Store must NOT be re-exported"
    );
    for forbidden in [
        "export type list =",
        "export type option =",
        "export type enum =",
        "export type string =",
        "export type number =",
        "export type bool =",
    ] {
        assert!(!dts.contains(forbidden), "must not export `{forbidden}`");
    }
}
