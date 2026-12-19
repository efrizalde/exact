//! W1 seeded-failure and end-to-end tests for LLP 1234 (build-time typed static `data`)
//! and LLP 1235 (pure compile-time `pages=<expr>`).

use super::diagnostics::App as TempApp;
use crate::exact_runner::Runner;
use crate::exact_runner::Kernel;
use exact_plan::Opcode;
use std::fs;

#[test]
fn seeded_static_data_validation_errors_report_exact_json_pointers() {
    let cases: &[(&str, &str, &str, &str, &str)] = &[
        (
            "missing-field",
            r#"type Item = { id: string; price: number }
data items: Item[] from "./items.json"
component App:
  view:
    text(`${items.length}`)"#,
            r#"[{"id": "a"}]"#,
            "data-missing-field",
            "/0/price",
        ),
        (
            "wrong-scalar-type",
            r#"type Item = { id: string; price: number }
data items: Item[] from "./items.json"
component App:
  view:
    text(`${items.length}`)"#,
            r#"[{"id": "a", "price": "42"}]"#,
            "data-type-mismatch",
            "/0/price",
        ),
        (
            "non-finite-number",
            r#"data n: number from "./items.json"
component App:
  view:
    text(`${n}`)"#,
            r#"1e400"#,
            "data-type-mismatch",
            "/",
        ),
        (
            "invalid-enum-value",
            r#"enum Kind = * "open" | "closed"
type Item = { status: Kind}
data items: Item[] from "./items.json"
component App:
  view:
    text(`${items.length}`)"#,
            r#"[{"status": "archived"}]"#,
            "data-enum-value",
            "/0/status",
        ),
        (
            "duplicate-key",
            r#"type Item = { id: string }
data item: Item from "./items.json"
component App:
  view:
    text(item.id)"#,
            r#"{"id": "first", "id": "second"}"#,
            "data-duplicate-key",
            "/id",
        ),
        (
            "unknown-field",
            r#"type Item = { id: string }
data item: Item from "./items.json"
component App:
  view:
    text(item.id)"#,
            r#"{"id": "a", "extra": 1}"#,
            "data-unknown-field",
            "/extra",
        ),
        (
            "list-maximum-overflow",
            r#"data tags: string[2] from "./items.json"
component App:
  view:
    text(`${tags.length}`)"#,
            r#"["a", "b", "c"]"#,
            "data-list-maximum",
            "/",
        ),
        (
            "range-refinement-violated",
            r#"type Item = { score: number where 0..100 }
data items: Item[] from "./items.json"
component App:
  view:
    text(`${items.length}`)"#,
            r#"[{"score": 150}]"#,
            "data-refinement-violated",
            "/0/score",
        ),
        (
            "non-empty-refinement-violated",
            r#"type Item = { title: string where !isEmpty }
data items: Item[] from "./items.json"
component App:
  view:
    text(`${items.length}`)"#,
            r#"[{"title": ""}]"#,
            "data-refinement-violated",
            "/0/title",
        ),
    ];

    for (tag, src, json, expected_id, expected_ptr) in cases {
        let app = TempApp::new(tag);
        let entry = app.write("app.contract", src);
        app.write("items.json", json);
        let err = contract::compile_path(&entry).expect_err(&format!("{tag} must fail"));
        assert_eq!(err.id, *expected_id, "{tag}: {err}");
        assert!(
            err.message.contains(expected_ptr),
            "{tag}: expected pointer {expected_ptr} in: {}",
            err.message
        );
    }
}

#[test]
fn seeded_static_data_path_security_and_text_types() {
    // 1. In-memory compile without path refuses with data-unresolved-path.
    let mem_err = contract::compile(
        r#"data doc: string from "./guide.md"
component App:
  view:
    text(doc)"#,
    )
    .unwrap_err();
    assert_eq!(mem_err.id, "data-unresolved-path", "{mem_err}");

    // 2. Escape outside app root (`../outside.json`).
    let outer = TempApp::new("outer");
    outer.write("outside.json", r#"{"x": 1}"#);
    let inner_entry = outer.write(
        "app/app.contract",
        r#"type S = { x: number }
data s: S from "../outside.json"
component App:
  view:
    text(`${s.x}`)"#,
    );
    let err = contract::compile_path(&inner_entry).unwrap_err();
    assert_eq!(err.id, "data-path-outside-root", "{err}");

    // 3. Symlink pointing outside app root.
    #[cfg(unix)]
    {
        let sym_outer = TempApp::new("sym-outer");
        let outside = sym_outer.write("secret.json", r#"{"x": 1}"#);
        let app_dir = sym_outer.0.join("app");
        fs::create_dir_all(&app_dir).unwrap();
        std::os::unix::fs::symlink(&outside, app_dir.join("link.json")).unwrap();
        let entry = sym_outer.write(
            "app/app.contract",
            r#"type S = { x: number }
data s: S from "./link.json"
component App:
  view:
    text(`${s.x}`)"#,
        );
        let err = contract::compile_path(&entry).unwrap_err();
        assert_eq!(err.id, "data-path-outside-root", "{err}");
    }

    // 4. Absolute path refused.
    let abs_app = TempApp::new("abs");
    let abs_entry = abs_app.write(
        "app.contract",
        r#"data doc: string from "/etc/passwd"
component App:
  view:
    text(doc)"#,
    );
    assert_eq!(
        contract::compile_path(&abs_entry).unwrap_err().id,
        "data-path-invalid"
    );

    // 5. Unsupported extension (.ts / .bin).
    let ext_app = TempApp::new("ext");
    ext_app.write("helper.ts", "export const x = 1;");
    let ext_entry = ext_app.write(
        "app.contract",
        r#"data h: string from "./helper.ts"
component App:
  view:
    text(h)"#,
    );
    assert_eq!(
        contract::compile_path(&ext_entry).unwrap_err().id,
        "data-unsupported-format"
    );

    // 6. Markdown bound to non-string type refused.
    let md_app = TempApp::new("md-type");
    md_app.write("guide.md", "# Hello");
    let md_entry = md_app.write(
        "app.contract",
        r#"data guide: number from "./guide.md"
component App:
  view:
    text(`${guide}`)"#,
    );
    assert_eq!(
        contract::compile_path(&md_entry).unwrap_err().id,
        "data-text-type"
    );

    // 7. Reassignment to `data` binding refused with `type-assign-const`.
    let ro_app = TempApp::new("const");
    ro_app.write("guide.md", "Hello");
    let ro_entry = ro_app.write(
        "app.contract",
        r#"data guide: string from "./guide.md"
component App:
  action overwrite:
    guide = "nope"
  view:
    button("x", press=overwrite)"#,
    );
    assert_eq!(
        contract::compile_path(&ro_entry).unwrap_err().id,
        "type-assign-const"
    );
}

#[test]
fn seeded_static_data_root_state_init_never_uses_late_or_load_derive() {
    let app = TempApp::new("root-state");
    app.write(
        "products.json",
        r#"[
  {"id": "p1", "name": "Mug", "price": 12},
  {"id": "p2", "name": "Kettle", "price": 48}
]"#,
    );
    let entry = app.write(
        "app.contract",
        r#"type Product = {
  id: string,
  name: string,
  price: number,
}
data products: Product[] from "./products.json"
assert products.length === 2

component App:
  state items = products
  state firstId = products.at(0)?.id ?? "" persist
  derive count = items.length
  view:
    column:
      text(`${count}`, testId="count")
      text(firstId, testId="first")"#,
    );

    let plan = contract::compile_path(&entry).expect("compile root state using static data");
    // Dead-data elimination: `products` is only read inside early root state initializers
    // and compile-time `assert`, so ZERO `@data_products` derive row is emitted!
    assert!(
        !plan
            .derives
            .iter()
            .any(|d| plan.str(d.name).starts_with("@data_")),
        "expected dead-data elimination when only early root state reads data"
    );
    // Neither authored root slot is promoted to `slot.late`.
    for slot in &plan.slots {
        assert!(
            !slot.late,
            "root slot `{}` must never be promoted to late",
            plan.str(slot.name)
        );
        let ops: Vec<_> = crate::exact_runner::vm::instructions(plan.code(slot.init))
            .map(Result::unwrap)
            .collect();
        assert!(
            !ops.iter().any(|op| op.op == Opcode::LoadDerive),
            "early root slot `{}` init must not emit LoadDerive",
            plan.str(slot.name)
        );
    }

    // Boot in Runner and verify root derive `count` sees initialized `items` immediately (2, not Unit!).
    let runner = Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
    let k = runner.kernel();
    let count_node = k.node_by_key(k.find_by_test_id("count")[0]).unwrap();
    assert_eq!(count_node.props.str(exact_kernel_style::PropId::Text), Some("2"));
    let first_node = k.node_by_key(k.find_by_test_id("first")[0]).unwrap();
    assert_eq!(first_node.props.str(exact_kernel_style::PropId::Text), Some("p1"));
}

#[test]
fn seeded_static_data_multifile_use_source_graph_and_1000_record_sharing() {
    let app = TempApp::new("scale-1000");
    let records: Vec<String> = (0..1000)
        .map(|i| {
            format!(
                r#"{{"id":"t-{i}","title":"Ticket {i}","open":{},"score":{}}}"#,
                if i % 2 == 0 { "true" } else { "false" },
                i % 100
            )
        })
        .collect();
    app.write("tickets.json", &format!("[{}]", records.join(",")));
    app.write("unused.md", "Unused prose that should emit zero bytes.");
    app.write(
        "catalog.contract",
        r#"type Ticket = {
  id: string,
  title: string,
  open: bool,
  score: number,
}
data tickets: Ticket[] from "./tickets.json"
data unusedNote: string from "./unused.md"
"#,
    );
    let entry = app.write(
        "app.contract",
        r#"use { Ticket, tickets } from "./catalog.contract"

component App:
  derive total = tickets.length
  derive openCount = tickets.filter(t => t.open).length
  derive highScore = tickets.filter(t => t.score >= 90).length
  view:
    column:
      text(`${total}`, testId="total")
      text(`${openCount}`, testId="open")
      text(`${highScore}`, testId="high")"#,
    );

    // SourceGraph must include `tickets.json` for watcher / cache invalidation.
    let graph = contract::source_graph(&entry);
    assert!(graph.errors.is_empty(), "{:?}", graph.errors);
    assert!(
        graph
            .sources
            .iter()
            .any(|s| s.path.file_name().and_then(|n| n.to_str()) == Some("tickets.json")),
        "SourceGraph must include tickets.json: {:?}",
        graph.sources
    );

    // Compile 1,000-record dataset referenced across 3 derives without hitting MAX_FN_STEPS
    // and materializing exactly ONE `@data_*` derive (unusedNote emits 0 derives).
    let plan = contract::compile_path(&entry).expect("compile 1000-record app");
    let data_derives: Vec<&str> = plan
        .derives
        .iter()
        .map(|d| plan.str(d.name))
        .filter(|name| name.starts_with("@data_"))
        .collect();
    assert_eq!(
        data_derives.len(),
        1,
        "expected exactly 1 shared @data_ derive, got {data_derives:?}"
    );

    let runner = Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
    let k = runner.kernel();
    assert_eq!(
        k.node_by_key(k.find_by_test_id("total")[0])
            .unwrap()
            .props
            .str(exact_kernel_style::PropId::Text),
        Some("1000")
    );
    assert_eq!(
        k.node_by_key(k.find_by_test_id("open")[0])
            .unwrap()
            .props
            .str(exact_kernel_style::PropId::Text),
        Some("500")
    );
    assert_eq!(
        k.node_by_key(k.find_by_test_id("high")[0])
            .unwrap()
            .props
            .str(exact_kernel_style::PropId::Text),
        Some("100")
    );
}

#[test]
fn seeded_static_data_cst_and_fmt_roundtrip_and_contextual_keyword() {
    let src = r#"type Item = {
  data: string,
}

data items: Item[] from "./items.json"

component App:
  state data = "ok"
  view:
    text(data)
"#;
    let cst = contract_syntax::parse_cst(src);
    assert_eq!(cst.text(), src);
    let formatted = contract_syntax::fmt::format(src).expect("fmt data decl");
    assert_eq!(
        contract_syntax::fmt::format(&formatted).expect("fmt idempotent"),
        formatted
    );
    let parsed = contract_syntax::parse(&formatted).expect("reparse formatted");
    assert_eq!(parsed.data_decls().len(), 1);
    assert_eq!(parsed.data_decls()[0].name, "items");
    assert_eq!(parsed.data_decls()[0].path, "./items.json");
}

#[test]
fn seeded_pure_pages_validation_refuses_impure_invalid_duplicate_collision_and_type_mismatch() {
    // 1. Impure reference to state / nav.
    let err = contract::compile(
        r#"routes nav:
  home "/" render=build
  article "/articles/:slug" render=build pages=items
component App:
  state items = ["a"]
  view:
    text(top(nav).url)"#,
    )
    .unwrap_err();
    assert_eq!(err.id, "type-route-pages-impure", "{err}");

    // 2. Non-string[] type.
    let err = contract::compile(
        r#"routes nav:
  home "/" render=build
  article "/articles/:slug" render=build pages=[1, 2]
component App:
  view:
    text(top(nav).url)"#,
    )
    .unwrap_err();
    assert_eq!(err.id, "type-route-pages", "{err}");

    // 3. Invalid segments: empty, slash, dot-dot, query.
    for bad in ["\"\"", "\"a/b\"", "\"..\"", "\"a?b\""] {
        let src = format!(
            "routes nav:\n  home \"/\" render=build\n  article \"/articles/:slug\" render=build pages=[{bad}]\ncomponent App:\n  view:\n    text(top(nav).url)\n"
        );
        let err = contract::compile(&src).unwrap_err();
        assert_eq!(err.id, "route-pages-invalid-segment", "{bad}: {err}");
    }

    // 4. Case-folded duplicate ("Guide" vs "guide").
    let err = contract::compile(
        r#"routes nav:
  home "/" render=build
  article "/articles/:slug" render=build pages=["Guide", "guide"]
component App:
  view:
    text(top(nav).url)"#,
    )
    .unwrap_err();
    assert_eq!(err.id, "route-pages-duplicate", "{err}");

    // 5. Collision with literal route.
    let err = contract::compile(
        r#"routes nav:
  home "/" render=build
  featured "/articles/featured" render=build
  article "/articles/:slug" render=build pages=["intro", "featured"]
component App:
  view:
    text(top(nav).url)"#,
    )
    .unwrap_err();
    assert_eq!(err.id, "route-pages-collision", "{err}");

    let crossing = r#"routes nav:
  home "/" render=build
  first "/a/:slug" render=build pages=["x"]
  second "/:section/x" render=build pages=["b"]
component App:
  view:
    text(top(nav).url)"#;
    contract::compile(crossing).expect("disjoint enumerated paths");
    for section in ["a", "A"] {
        let source = crossing.replace(r#"["b"]"#, &format!(r#"["{section}"]"#));
        let err = contract::compile(&source).expect_err("two routes claim one output path");
        assert_eq!(err.id, "route-pages-collision", "{err}");
        assert_eq!(err.span.line, 4);
        assert!(err.message.contains("first") && err.message.contains("second"));
    }

    // 6. Typed param `:id: uint` mismatch.
    let err = contract::compile(
        r#"routes nav:
  home "/" render=build
  item "/items/:id: uint" render=build pages=["1", "abc"]
component App:
  view:
    text(top(nav).url)"#,
    )
    .unwrap_err();
    assert_eq!(err.id, "route-pages-param-type", "{err}");

    // 7. Empty `pages=[]` compiles cleanly, sets `@static` + empty list, and matches zero URLs.
    let plan = contract::compile(
        r#"routes nav:
  home "/" render=build
  article "/articles/:slug" render=build pages=[]
  notfound render=build
component App:
  view:
    text(top(nav).name, testId="route")"#,
    )
    .expect("pages=[] must compile");
    let article_row = plan
        .routes
        .iter()
        .find(|r| plan.str(r.name) == "article")
        .unwrap();
    assert_eq!(plan.str(article_row.pages), exact_plan::STATIC_PAGES);
    assert_eq!(plan.route_static_pages(article_row), Some(vec![]));
    assert!(plan.sources.is_empty());

    // Runner closes domain on `pages=[]`: `/articles/anything` falls through to `notfound`!
    let runner = Runner::boot(
        plan,
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/articles/anything",
    )
    .unwrap();
    let k = runner.kernel();
    assert_eq!(
        k.node_by_key(k.find_by_test_id("route")[0])
            .unwrap()
            .props
            .str(exact_kernel_style::PropId::Text),
        Some("notfound")
    );
}

#[test]
fn seeded_pure_pages_non_empty_closed_domain_parity_in_runner_and_core_route() {
    let article = r#"  article "/articles/:slug" render=build pages=["intro", "guide"]"#;
    let edit = r#"  edit "/articles/edit" render=build"#;
    let app = |first, second| {
        format!(
            r#"routes nav:
  home "/" render=build
{first}
{second}
  notfound render=build
component App:
  view:
    text(`${{top(nav).name}}:${{top(nav).params.slug}}`, testId="out")"#
        )
    };
    let plan = contract::compile(&app(article, edit)).expect("static route before literal");
    let reversed = contract::compile(&app(edit, article)).expect("literal before static route");
    exact_core_route::canonical_url(&reversed, None).expect("disjoint route domains");
    for invalid in ["/articles/%2F", "/articles/.", "/articles/.."] {
        assert_eq!(
            exact_core_route::canonical_url(&plan, Some(invalid))
                .unwrap_err()
                .reason,
            exact_route::loc::Reason::Type
        );
    }
    let core_routes = exact_core_eval::routes::Routes::new(&plan).expect("core routes");
    exact_core_route::canonical_url(&plan, None).expect("disjoint literal and static page");
    assert_eq!(
        core_routes.canonical_url("/articles/edit").unwrap(),
        "/articles/edit"
    );
    assert_eq!(
        core_routes.table.matches("/articles/intro").unwrap().name,
        "article"
    );
    assert_eq!(
        core_routes.table.matches("/articles/missing").unwrap().name,
        "notfound"
    );

    for (url, expected) in [
        ("/articles/intro", "article:intro"),
        ("/articles/guide", "article:guide"),
        ("/articles/edit", "edit:"),
        ("/articles/missing", "notfound:"),
    ] {
        let runner = Runner::boot(
            plan.clone(),
            (),
            Kernel::with_monospace(),
            Default::default(),
            url,
        )
        .unwrap();
        let k = runner.kernel();
        assert_eq!(
            k.node_by_key(k.find_by_test_id("out")[0])
                .unwrap()
                .props
                .str(exact_kernel_style::PropId::Text),
            Some(expected),
            "Runner mismatch for {url}"
        );
    }
}

#[test]
fn seeded_static_data_respects_workspace_policy_and_answers_contract_why() {
    let dir = TempApp::new("policy-why");
    let ws = dir.0.join("workspace");
    let app = ws.join("app");
    fs::create_dir_all(&app).unwrap();
    fs::write(
        ws.join("outside.json"),
        r#"[{"slug":"x","title":"Outside"}]"#,
    )
    .unwrap();
    fs::write(
        app.join("articles.json"),
        r#"[{"slug":"intro","title":"Intro"}]"#,
    )
    .unwrap();
    fs::write(app.join("huge.txt"), "x".repeat(2_048)).unwrap();

    let src = r#"type Article = {
  slug: string,
  title: string,
}

data articles: Article[] from "./articles.json"

routes nav:
  home "/" render=build HomePage
  article "/articles/:slug" render=build pages=articles.map(a => a.slug) ArticlePage
  notfound render=build NotFoundPage

component App:
  view:
    column:
      outlet

component HomePage:
  view:
    main:
      for a in articles key=a.slug:
        text(a.title)

component ArticlePage(slug: string):
  derive item = articles.find(a => a.slug == slug)
  view:
    text(slug)

component NotFoundPage:
  view:
    text("missing")
"#;
    let app_file = app.join("app.contract");
    fs::write(&app_file, src).unwrap();

    // 1. `contract why` resolves `data` bindings and includes `data:` in `shape.usedBy`
    //    and `route:<slot>.<name>.pages` in `data.readBy`.
    let why_data = contract::why_path_json(&app_file, "articles", None);
    let data_matches = why_data["matches"].as_array().unwrap();
    assert_eq!(data_matches.len(), 1, "{why_data}");
    assert_eq!(data_matches[0]["kind"], "data");
    assert_eq!(data_matches[0]["path"], "./articles.json");
    let read_by: Vec<&str> = data_matches[0]["readBy"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(
        read_by.contains(&"route:nav.article.pages")
            && read_by.iter().any(|r| r.starts_with("HomePage."))
            && read_by.iter().any(|r| r.starts_with("ArticlePage.")),
        "expected route pages + component readers in readBy: {read_by:?}"
    );

    let why_shape = contract::why_path_json(&app_file, "Article", None);
    let shape_users: Vec<&str> = why_shape["matches"][0]["usedBy"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(
        shape_users.contains(&"data:articles"),
        "expected data:articles in Article usedBy: {shape_users:?}"
    );

    // 2. Under an active WorkspacePolicy (`LLP 1238.001`), static `data` obeys the policy's
    //    per-file byte cap (refusing a 2 KiB file under a 512 B cap) and workspace root boundary.
    let small_policy = contract::WorkspacePolicy::new(&app, 512, 4_096).unwrap();
    let big_src = r#"data huge: string from "./huge.txt"
component App:
  view:
    text(huge)
"#;
    let rep = contract::check_path_source_with_policy(&app_file, big_src, &small_policy);
    assert!(
        !rep.ok,
        "2 KiB data file must be refused under 512 B policy"
    );
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.error.id == "data-file-too-large"),
        "expected data-file-too-large, got {:?}",
        rep.diagnostics
            .iter()
            .map(|d| (&d.error.id, &d.error.message))
            .collect::<Vec<_>>()
    );

    // Valid small data file inside policy root succeeds under the same policy.
    let ok_rep = contract::check_path_source_with_policy(&app_file, src, &small_policy);
    assert!(
        ok_rep.ok,
        "valid small data file must pass under policy: {:?}",
        ok_rep.diagnostics
    );

    // A policy rooted at a subdirectory refuses reading a sibling data file outside policy root.
    let sub = app.join("sub");
    fs::create_dir_all(&sub).unwrap();
    let sub_policy = contract::WorkspacePolicy::new(&sub, 4_096, 16_384).unwrap();
    let escape_src = r#"type Article = { slug: string; title: string }
data articles: Article[] from "../articles.json"
component App:
  view:
    text(`${articles.length}`)
"#;
    let sub_file = sub.join("app.contract");
    fs::write(&sub_file, escape_src).unwrap();
    let esc_rep = contract::check_path_source_with_policy(&sub_file, escape_src, &sub_policy);
    assert!(
        !esc_rep.ok
            && esc_rep
                .diagnostics
                .iter()
                .any(|d| d.error.id == "data-path-outside-root"),
        "expected data-path-outside-root for policy escape, got {:?}",
        esc_rep.diagnostics
    );
}

#[test]
fn seeded_static_data_and_pages_symbols_editor_types_and_partial_recovery() {
    let dir = TempApp::new("symbols-data-pages");
    dir.write(
        "articles.json",
        r#"[{"slug":"intro","title":"Intro"},{"slug":"guide","title":"Guide"}]"#,
    );
    dir.write(
        "data.contract",
        r#"type Article = {
  slug: string,
  title: string,
}

data catalog: Article[] from "./articles.json"
"#,
    );
    let app = dir.write(
        "app.contract",
        r#"use { Article, catalog } from "./data.contract"

data localItems: Article[] from "./articles.json"

routes nav:
  home "/" render=build HomePage
  article "/articles/:slug" render=build pages=catalog.map(a => a.slug) ArticlePage
  local "/local/:slug" render=build pages=localItems.map(a => a.slug) LocalPage
  legacy "/legacy/:id" render=build pages=legacySlugs("v1") LegacyPage
  notfound render=build NotFoundPage

component App:
  view:
    column:
      outlet

component HomePage:
  view:
    main:
      for a in catalog key=a.slug:
        text(a.title)

component ArticlePage(slug: string):
  view:
    text(slug)

component LocalPage(slug: string):
  state localItems = "shadowed-member"
  view:
    text(localItems)

component LegacyPage(id: string):
  view:
    text(id)

component NotFoundPage:
  view:
    text("missing")
"#,
    );

    let graph: serde_json::Value =
        serde_json::from_str(&contract::editor_symbols_json(&app, None).unwrap()).unwrap();
    let defs = graph["definitions"].as_array().unwrap();
    let refs = graph["references"].as_array().unwrap();

    // 1. `"kind": "data"` definitions exist with `--editor` TS type (`Article[]`).
    let catalog_idx = defs
        .iter()
        .position(|d| d["kind"] == "data" && d["name"] == "catalog")
        .expect("missing catalog data definition");
    assert_eq!(defs[catalog_idx]["type"], "Article[]", "{graph}");
    let local_data_idx = defs
        .iter()
        .position(|d| d["kind"] == "data" && d["name"] == "localItems")
        .expect("missing localItems data definition");
    assert_eq!(defs[local_data_idx]["type"], "Article[]", "{graph}");

    // 2. Shape `Article` is referenced by `data catalog: Article[]` in `data.contract`.
    let shape_idx = defs
        .iter()
        .position(|d| d["kind"] == "shape" && d["name"] == "Article")
        .expect("missing Article shape");
    assert!(
        refs.iter().any(|r| {
            r["to"].as_u64() == Some(shape_idx as u64)
                && r["file"]
                    .as_str()
                    .is_some_and(|f| f.ends_with("data.contract"))
        }),
        "expected data declaration type ref to shape Article: {refs:?}"
    );

    // 3. `use { catalog }` import, `pages=catalog.map(...)`, and `HomePage`'s `for a in catalog`
    //    all resolve to `data catalog`.
    let catalog_refs: Vec<&serde_json::Value> = refs
        .iter()
        .filter(|r| r["to"].as_u64() == Some(catalog_idx as u64))
        .collect();
    assert_eq!(
        catalog_refs.len(),
        3,
        "expected 3 refs to data catalog (use import, route pages=, HomePage for-loop): {catalog_refs:?}"
    );
    // `a.slug` inside `pages=catalog.map(a => a.slug)` resolves to field `Article.slug`.
    let slug_field_idx = defs
        .iter()
        .position(|d| d["kind"] == "field" && d["name"] == "slug" && d["owner"] == "Article")
        .expect("missing Article.slug field");
    assert!(
        refs.iter()
            .any(|r| { r["to"].as_u64() == Some(slug_field_idx as u64) && r["line"] == 7 }),
        "expected Article.slug field ref inside pages= callback on line 7: {refs:?}"
    );

    // 4. Same-file shadowing: `pages=localItems.map(...)` (pure scope) resolves to `data localItems`,
    //    while `LocalPage`'s `text(localItems)` resolves to its shadowing `state localItems`.
    assert!(
        refs.iter()
            .any(|r| r["to"].as_u64() == Some(local_data_idx as u64) && r["line"] == 8),
        "route pages= must resolve to top-level data localItems in pure scope: {refs:?}"
    );
    let shadow_idx = defs
        .iter()
        .position(|d| {
            d["kind"] == "state" && d["name"] == "localItems" && d["component"] == "LocalPage"
        })
        .expect("missing shadowing state localItems");
    assert!(
        refs.iter()
            .any(|r| r["to"].as_u64() == Some(shadow_idx as u64)),
        "shadowing component state must win over top-level data: {refs:?}"
    );

    // 5. Legacy `pages=legacySlugs("v1")` resolves to `"kind": "source"` (via `is_external_pages_call`).
    assert!(
        defs.iter()
            .any(|d| d["kind"] == "source" && d["name"] == "legacySlugs"),
        "expected external pages= source definition for legacySlugs: {defs:?}"
    );

    // 6. Partial recovery seed (`symbols/partial.rs::declared`): a single broken `data` JSON
    //    file must NOT wipe out `--editor` types for unrelated `shape` and `fn` declarations!
    dir.write("broken.json", r#"[{"label": 123}]"#);
    let broken_app = dir.write(
        "broken.contract",
        r#"type Good = {
  label: string,
}

fn greet(g: Good) -> string = g.label

data bad: Good[] from "./broken.json"

component App:
  view:
    text("ok")
"#,
    );
    let partial = contract::editor_symbols_json(&broken_app, None)
        .expect_err("broken JSON data must produce partial symbols with errors");
    assert!(
        partial.errors.iter().any(|e| e.id == "data-type-mismatch"),
        "expected data-type-mismatch error, got {:?}",
        partial.errors
    );
    let pgraph: serde_json::Value = serde_json::from_str(&partial.json).unwrap();
    let pdefs = pgraph["definitions"].as_array().unwrap();
    let good_shape = pdefs
        .iter()
        .find(|d| d["kind"] == "shape" && d["name"] == "Good")
        .expect("Good shape definition preserved");
    assert!(
        good_shape["type"]
            .as_str()
            .is_some_and(|t| t.contains("label: string")),
        "bad data must not wipe out Good shape editor type: {good_shape}"
    );
    let good_fn = pdefs
        .iter()
        .find(|d| d["kind"] == "fn" && d["name"] == "greet")
        .expect("greet fn definition preserved");
    assert_eq!(
        good_fn["type"], "(g: Good) => string",
        "bad data must not wipe out greet fn editor type: {good_fn}"
    );
    let bad_data = pdefs
        .iter()
        .find(|d| d["kind"] == "data" && d["name"] == "bad")
        .expect("bad data definition still present");
    assert!(
        bad_data.get("type").is_none(),
        "left-out bad data must not attach an unsound editor type: {bad_data}"
    );
}

/// Check must refuse the same ambiguous URL table as the engine.
#[test]
fn check_refuses_overlapping_siblings() {
    let app = TempApp::new("routes");
    let src = "routes nav:\n  home \"/\"\n  edit \"/journal/edit\"\n  item \"/journal/:id\"\ncomponent App:\n  view:\n    text \"Home\"";
    let path = app.write("app.contract", src);
    let report = contract::check_path(&path);
    assert!(!report.ok);
    assert_eq!(report.diagnostics[0].error.id, "route-pattern");
    assert_eq!(report.diagnostics[0].error.span.line, 4);
    let with_pages = |source: &str, pages: &str| {
        source.replace(
            "component App:",
            &format!("  guide \"/help/:slug\" render=build pages={pages}\ncomponent App:"),
        )
    };
    for pages in ["[\"intro\"]", "[]"] {
        let mixed = with_pages(src, pages);
        let report = contract::check_path_source(&path, &mixed);
        let error = &report
            .diagnostics
            .iter()
            .find(|d| d.error.id == "route-pattern")
            .expect("an unrelated page list must preserve open route diagnostics")
            .error;
        assert_eq!(error.span.line, 4);
        assert!(
            contract::check_path_source(
                &path,
                &with_pages(&src.replace(":id", ":id: uint"), pages)
            )
            .ok
        );
    }
    let typed = src.replace(":id", ":id: uint");
    let closed = src.replace(":id\"", ":id\" render=build pages=[\"old\"]");
    assert!(contract::check_path_source(&path, &typed).ok);
    assert!(contract::check_path_source(&path, &closed).ok);
}

#[test]
fn web_publication_checks_crossed_captures_with_and_without_a_client_shell() {
    let app = TempApp::new("crossed-captures");
    let source = r#"routes nav:
  tab home "/":
    first "/fixed/:id"
    second "/:id/fixed"
  tab other "/other"
component App:
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=top(nav).id.toString() navigate=follow:
      text top(nav).url
"#;
    let typed = source.replace("/fixed/:id", "/fixed/:id: uint");
    for client_shell in [true, false] {
        let manifest = serde_json::json!({
            "app": {"id": "dev.exact.routes", "name": "Routes"},
            "web_routes": {"client_shell": client_shell}
        });
        app.write("app.json", &manifest.to_string());
        let path = app.write("app.contract", source);
        let publish = || contract::compile_path_mapped_with_omissions(&path, false).map(drop);
        let report = contract::check_path(&path);
        let error = report.diagnostics.into_iter().next().unwrap().error;
        assert_eq!(error.id, "route-pattern");
        assert_eq!(error.span.line, 4);
        assert_eq!(publish(), Err(vec![error]), "client_shell={client_shell}");

        app.write("app.contract", &typed);
        assert!(contract::check_path(&path).ok);
        publish().unwrap();
    }
}

#[test]
fn tabbed_routes_check_reserved_destinations_before_lowering() {
    let app = TempApp::new("tabbed-reserved");
    let source = r#"routes nav:
  tab home "/"
  tab shop "/shop":
    bookmarks "/shop/bookmarks"
    category "/shop/:category"
component App:
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=top(nav).id.toString() navigate=follow:
      link href=path("category", "figures"):
        text top(nav).url
"#;
    let path = app.write("app.contract", source);
    let publish = || contract::compile_path_mapped_with_omissions(&path, false).map(drop);
    let manifest = |reserved: bool| {
        serde_json::json!({
            "app": {"id": "dev.exact.shop", "name": "Shop"},
            "web_routes": {"client_shell": true, "reserved_literals": reserved}
        })
        .to_string()
    };
    app.write("app.json", &manifest(false));
    let report = contract::check_path(&path);
    assert_eq!(report.diagnostics[0].error.id, "route-pattern");
    app.write("app.json", &manifest(true));
    assert!(contract::check_path(&path).ok);
    publish().unwrap();
    app.write(
        "app.contract",
        &source.replace("\"figures\"", "\"bookmarks\""),
    );
    let report = contract::check_path(&path);
    assert_eq!(report.diagnostics[0].error.id, "route-unknown");
    assert_eq!(publish().unwrap_err()[0].id, "route-unknown");
}

#[test]
fn reserved_literals_refuse_redirects_typed_parameters_and_static_pages() {
    let app = TempApp::new("reserved-options");
    app.write(
        "app.json",
        &serde_json::json!({
            "app": {"id": "dev.exact.items", "name": "Items"},
            "web_routes": {"reserved_literals": true}
        })
        .to_string(),
    );
    for row in [
        r#"redirect "/old/:id" -> item"#,
        r#"order "/orders/:number: uint""#,
        r#"guide "/guide/:slug" render=build pages=[]"#,
    ] {
        let source = format!(
            r#"routes nav:
  home "/"
  create "/items/new"
  item "/items/:id"
  {row}
component App:
  view:
    text top(nav).name
"#
        );
        let path = app.write("app.contract", &source);
        let report = contract::check_path(&path);
        let error = report.diagnostics.into_iter().next().expect(row).error;
        assert_eq!(error.id, "route-pattern", "{row}: {error:?}");
        assert!(
            error.message.contains("reserved_literals"),
            "{row}: {error:?}"
        );
        let published = contract::compile_path_mapped_with_omissions(&path, false).map(drop);
        assert_eq!(published, Err(vec![error]), "{row}");
    }
}
