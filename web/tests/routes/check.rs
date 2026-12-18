mod address_refusal;
mod declared_split;
mod generate;
mod history;
mod history_commits;
mod links;
mod product;
#[path = "model/publish.rs"]
mod publish_model;
#[allow(dead_code)]
#[path = "../support/records.rs"]
mod recorded;
#[path = "../support/routes.rs"]
mod routes;
mod tab_stops;
mod tabs;
use serde_json::{json, Value};
mod awaited;
mod keyboard;
fn run_bun(program: &str, input: &[u8]) -> Vec<u8> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new("bun")
        .args(["-e", program])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    result.stdout
}

fn script_brotli(script: &str) -> usize {
    let size = run_bun("import{brotliCompressSync,constants as c}from'node:zlib';console.log(brotliCompressSync(Buffer.from(await Bun.stdin.arrayBuffer()),{params:{[c.BROTLI_PARAM_QUALITY]:11,[c.BROTLI_PARAM_LGWIN]:22}}).length)", script.as_bytes());
    serde_json::from_slice(&size).unwrap()
}

fn publication(
    app: impl AsRef<std::path::Path>,
    out: impl Into<std::path::PathBuf>,
    development: bool,
) -> exact_static_web::Build {
    exact_static_web::Build {
        app: generate::root().join(app),
        out: out.into(),
        development,
        fragment: None,
    }
}

fn publish(
    app: impl AsRef<std::path::Path>,
    out: impl Into<std::path::PathBuf>,
    development: bool,
) -> exact_op::Envelope {
    let build = publication(app, out, development);
    let result = exact_static_web::build(&build);
    assert_eq!(
        result.exit_code, 0,
        "{:?} → {:?} {:#?}",
        build.app, build.out, result.findings
    );
    result
}

#[test]
fn parent_path_capture_must_be_in_the_leaf_path() {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.json"),
        include_str!("history-app.json"),
    )
    .unwrap();
    for query in ["", "  derive group = searchParam(top(nav), \"group\")\n"] {
        let source = format!(
            "routes nav\n  home \"/\"\n    groups \"/groups/:group\"\n      item \"/items/:id\"\ncomponent App\n{query}  view\n    text \"Item\"\n"
        );
        let compiler =
            contract::compile(&source).expect_err("the leaf must supply group in its path");
        assert_eq!(
            compiler.message,
            "item cannot supply its parent's parameters"
        );
        std::fs::write(app.path().join("app.contract"), source).unwrap();
        for development in [false, true] {
            let out = app.path().join("site");
            let result = exact_static_web::build(&publication(app.path(), &out, development));
            assert_ne!(result.exit_code, 0);
            assert_eq!(result.findings[0].message, compiler.message);
            assert!(!out.join("routes.json").exists());
        }
    }
}
#[test]
fn routes_publication_awaits_named_lowering() {
    let rows: Vec<Value> = serde_json::from_value(recorded::json("routes-awaited")).unwrap();
    let results = awaited::observations();
    let failures = awaited::validate(&rows, &results);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
#[test]
#[ignore = "Chrome movement and emitted seed comparison runs hourly"]
fn routes_emitted_comparison_awaits_url_lowering() {
    emitted_comparison(generate::FIXTURE, true);
}
#[test]
#[ignore = "Awaits gate route publication and emitted routing"]
fn routes_gates_emitted_comparison_awaits_url_lowering() {
    emitted_comparison(generate::GATES, true);
}
#[test]
#[ignore = "Chrome notes publication and emitted seeds run hourly"]
fn routes_emitted_comparison_awaits_url_lowering_notes() {
    emitted_comparison(generate::NOTES, true);
}
#[test]
#[ignore = "Chrome drives the Notes release publication hourly"]
fn routes_emitted_comparison_awaits_url_lowering_notes_release_save() {
    let dir = tempfile::tempdir().unwrap();
    publish(generate::NOTES, dir.path().join("site"), false);
    assert!(std::process::Command::new("bun")
        .args([
            "test",
            "web/tests/routes/browser.test.mjs",
            "--test-name-pattern",
            "Notes release saves"
        ])
        .env("EXACT_NOTES_RELEASE", dir.path().join("site"))
        .current_dir(generate::root())
        .status()
        .unwrap()
        .success());
}
#[test]
fn routes_hostless_emitted_movements() {
    emitted_comparison(generate::FIXTURE, false);
}
#[test]
fn routes_gates_hostless_emitted() {
    emitted_comparison(generate::GATES, false);
}
#[test]
fn routes_notes_hostless_emitted() {
    emitted_comparison(generate::NOTES, false);
}
#[test]
fn routes_placeholder_hostless_emitted() {
    emitted_comparison(generate::PLACEHOLDER, false);
}
#[test]
#[ignore = "Chrome placeholder dimension runs hourly"]
fn routes_emitted_comparison_awaits_url_lowering_placeholder() {
    emitted_comparison(generate::PLACEHOLDER, true);
}
fn emitted_comparison(label: &str, browser: bool) {
    let dir = tempfile::tempdir().unwrap();
    let subject = &generate::app(label, dir.path());
    publish(subject, dir.path().join("site"), true);
    let mut cases = generate::programs()
        .into_iter()
        .filter(|c| c.subject == *subject)
        .collect::<Vec<_>>();
    cases.extend(generate::shapes(label, subject));
    if label == generate::FIXTURE {
        let push = |url: &str| json!({"op":"push","url":url});
        let replace = |url: &str| json!({"op":"replace","url":url});
        let about = push("/about");
        let a = push("/items/a");
        let b = push("/items/b");
        let back = json!({"op":"back"});
        let forward = json!({"op":"forward"});
        let reply = json!({"op":"reply","ticket":1});
        let mut add = |name: &str, entry: &str, steps| {
            cases.push(generate::case(name, subject, entry, steps, &[]))
        };
        for (name, steps) in [
            ("redo-visit", json!([about, back, forward])),
            ("redo-push-root", json!([push("/"), back, forward])),
            (
                "redo-changed-ancestor",
                json!([about, back, replace("/items/b"), forward]),
            ),
            (
                "redo-next-visit",
                json!([about, b, back, replace("/?q=first"), back, forward, forward]),
            ),
        ] {
            add(name, "/items/a", steps);
        }
        for (i, op) in generate::alphabet().into_iter().enumerate() {
            add(&format!("movement-{i}-1"), "/items/a", json!([op]));
            add(
                &format!("movement-{i}-3"),
                "/items/a",
                json!([op, back, forward]),
            );
        }
        add("double-back", "/", json!([a, b, back]));
        add("back-cancel", "/", json!([a, back, reply]));
        add("stateless", "/unknown", json!([]));
        add("kept", "/items/a", json!([reply, b, back]));
    }
    let pages: Vec<_> = cases.iter().map(routes::trace).collect();
    let (seeds, seed_cases) = if label == generate::PLACEHOLDER || label == generate::GATES {
        (json!({}), json!({}))
    } else {
        seed_publications(&dir, label)
    };
    let visit_seeds = if label == generate::FIXTURE {
        Value::Object(
            VISIT_SEEDS
                .iter()
                .map(|(name, _, _, step)| {
                    (
                        name.to_string(),
                        json!({"step":step,"stack":*name=="redo-push-root"}),
                    )
                })
                .collect(),
        )
    } else {
        json!({})
    };
    let release = if browser && label == generate::FIXTURE {
        let site = dir.path().join("release");
        publish(subject, &site, false);
        json!({"site":site,"seeds":write_seeds(&site, &site, VISIT_SEEDS.iter().map(|&(name, from, to, _)| (name, from, to)))})
    } else {
        Value::Null
    };
    // Chrome also runs 1,024 length-four words from seed 1172012, judged as the hostless product is.
    let words = if browser && label == generate::FIXTURE {
        product::seeded(1172012, 1024)
    } else {
        vec![]
    };
    let (plan, title) = routes::subject(subject);
    let history: Vec<Value> = words
        .iter()
        .map(|w| product::page(w, &plan, &title))
        .collect();
    let (file, out) = (
        tempfile::NamedTempFile::new().unwrap(),
        dir.path().join("history.json"),
    );
    std::fs::write(
        file.path(),
        serde_json::to_vec(&json!({"subject":label,"site":dir.path().join("site"),"pages":pages,"entries":entry_pages(label,subject),"seeds":seeds,"seedCases":seed_cases,"browserSeeds":if label==generate::NOTES{json!({"painted-inactive":"notes-back-request","body-on-back":"notes-back-request"})}else if label==generate::FIXTURE{json!({"painted-inactive":"overlay","body-on-back":"counter-back"})}else{json!({})},"visitSeeds":visit_seeds,"release":release,"history":history,"historyOut":out})).unwrap(),
    )
    .unwrap();
    carriers(file.path(), browser);
    if !words.is_empty() {
        let r: Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
        let run = product::Run {
            runs: words.len(),
            frames: r["frames"].as_u64().unwrap() as usize,
            ms: r["ms"].as_f64().unwrap(),
            failures: r["failures"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| {
                    (
                        f["history"].as_str().unwrap().into(),
                        f["reason"].as_str().unwrap().into(),
                    )
                })
                .collect(),
            ..Default::default()
        };
        let rows = disagreements();
        let failures = product::judge(&run, &words, &rows);
        println!("Chrome history sample: {} runs, {} checkpoints agreed, {} listed disagreements, {:.0} ms", run.runs, run.frames, run.failures.len(), run.ms);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
fn entry_pages(label: &str, subject: &str) -> Vec<Value> {
    let (plan, _) = routes::subject(subject);
    let mut urls = std::collections::BTreeSet::new();
    for r in &plan.routes {
        let pattern = plan.str(r.pattern);
        for value in [if label == generate::NOTES { "1" } else { "a" }, "missing"] {
            urls.insert(if r.notfound {
                "/unknown".into()
            } else {
                pattern
                    .split('/')
                    .map(|s| if s.starts_with(':') { value } else { s })
                    .collect::<Vec<_>>()
                    .join("/")
            });
        }
    }
    urls.insert("/unknown".into());
    urls.into_iter()
        .map(|url| {
            let p = routes::trace(&generate::case("entry", subject, &url, json!([]), &[]));
            let f = if p["expected"][0]["plain"].is_array() {
                p["expected"][0].clone()
            } else {
                json!({"url":url,"plain":[],"painted":[]})
            };
            json!({"url":url,"frame":f})
        })
        .collect()
}
fn seed_publications(dir: &tempfile::TempDir, subject: &str) -> (Value, Value) {
    let seeds = emitted_seeds(&dir.path().join("site"), dir.path(), subject);
    let mut seed_cases = if subject == generate::NOTES {
        json!({"notes-late-save":"notes-save-left","notes-drop-refresh":"notes-slice","notes-back-request":"notes-back-request","notes-wrong-id":"notes-slice","entry-on-load":"newest-save"})
    } else {
        json!({"late-reply-applied":"return-A-old-first","back-does-not-cancel":"back-cancel","raw-url-entry":"plus","refused-address":"refused-live","double-back":"double-back","stateless-script":"stateless","entry-on-load":"counter-back"})
    };
    if subject == generate::FIXTURE {
        for (name, _, _, _) in VISIT_SEEDS {
            seed_cases[name] = json!(name);
        }
    }
    (seeds, seed_cases)
}
fn carriers(file: &std::path::Path, browser: bool) {
    let hostless = std::process::Command::new("bun")
        .arg("web/tests/routes-hostless.mjs")
        .arg(file)
        .current_dir(generate::root())
        .status()
        .unwrap();
    assert!(hostless.success());
    if browser {
        assert!(std::process::Command::new("bun")
            .args([
                "test",
                "web/tests/routes/browser.test.mjs",
                "--test-name-pattern",
                "routes emitted"
            ])
            .env("EXACT_ROUTES_EMITTED", file)
            .current_dir(generate::root())
            .status()
            .unwrap()
            .success());
    }
}
#[test]
fn routes_product_dimensions_and_engine_entries() {
    let rows = generate::url_rows();
    let entries = generate::entries();
    assert!(!rows.is_empty());
    for r in &rows {
        assert!(r["urls"]
            .as_array()
            .unwrap()
            .iter()
            .all(|u| entries.iter().any(|s| s == u.as_str().unwrap())));
        assert!(
            !r["urls"].as_array().unwrap().is_empty()
                || !r["inapplicable"].as_str().unwrap().is_empty()
        );
    }
    let alphabet = generate::alphabet();
    let sequences = generate::sequences();
    assert_eq!(alphabet.len(), 23);
    assert_eq!(sequences.len(), 292561);
    let source = std::fs::read_to_string(generate::root().join("route/src/router.rs")).unwrap();
    for line in source.lines().filter(|line| line.starts_with("pub fn ")) {
        assert!(
            generate::operations_classified(line.as_bytes()),
            "unclassified router operation: {line}"
        );
    }
    let mut refusals = 0;
    for subject in [generate::FIXTURE, generate::NOTES] {
        let plan =
            contract::compile_path(&generate::root().join(subject).join("app.contract")).unwrap();
        for entry in &entries {
            if routes::admission(&plan, entry).get("refusal").is_some() {
                refusals += 1;
            }
        }
    }
    println!("Engine literal rows: {}; runnable tokens: {}; named non-entry tokens: {}; unique URLs: {}; admissions: {}; refusals: {refusals}; operations: {}; sequences up to four: {}",rows.len(),rows.iter().filter(|r|!r["urls"].as_array().unwrap().is_empty()).count(),rows.iter().filter(|r|r["urls"].as_array().unwrap().is_empty()).count(),entries.len(),entries.len()*2,alphabet.len(),sequences.len());
}
#[test]
fn routes_programs_run_against_runner() {
    let mut failures = vec![];
    for c in generate::programs() {
        let p = routes::trace(&c);
        if !p["unavailable"].is_null() {
            failures.push(format!("{}: {}", c.name, p["unavailable"]));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
#[test]
#[ignore = "Carrier payload entry; called with an explicit request"]
fn routes_payload() {
    let r: Value =
        serde_json::from_str(&std::env::var("EXACT_WEB_ROUTES_REQUEST").unwrap()).unwrap();
    let answer = match r.as_str() {
        Some("witnesses") => json!(generate::witnesses()
            .iter()
            .map(routes::trace)
            .collect::<Vec<_>>()),
        Some("programs") => json!(generate::programs()
            .iter()
            .map(routes::trace)
            .collect::<Vec<_>>()),
        Some("inventory") => json!(generate::url_rows()),
        _ => routes::trace(&serde_json::from_value(r).unwrap()),
    };
    println!("ROUTES_JSON={answer}");
}
#[test]
fn routes_check_stays_under_its_line_ceiling() {
    let files = [
        "web/tests/routes/check.rs",
        "web/tests/routes/history.rs",
        "web/tests/routes/history.mjs",
        "web/tests/routes/history_commits.rs",
        "web/tests/routes/history-commits.mjs",
        "web/tests/routes/history-server.mjs",
        "web/tests/routes/awaited-pop.mjs",
        "web/tests/routes/request-lifecycle.mjs",
        "web/tests/routes/entry-stamp.mjs",
        "web/tests/routes/history-commits-whole.contract",
        "web/tests/routes/history-commits-private.contract",
        "web/tests/routes/history-commits-native-cold.contract",
        "web/tests/routes/history-commits-awaited.json",
        "web/tests/routes/history-commits.contract",
        "web/tests/routes/history-commits-scalar.contract",
        "web/tests/routes/history-commits-scalar-password.contract",
        "web/tests/routes/history-commits-expanded-password.contract",
        "web/tests/routes/visit-privacy.mjs",
        "web/tests/routes/private-paths.contract",
        "web/tests/routes/sensitive_fields.rs",
        "web/tests/routes/cold-entry.mjs",
        "web/tests/cold-entries.rs",
        "web/tests/cold-entries/generate.mjs",
        "web/tests/cold-entries/compare.mjs",
        "web/tests/cold-entries/awaited.json",
        "web/tests/routes/cold-visit.contract",
        "web/tests/routes/cold-validation.contract",
        "web/tests/routes/cold-timer.contract",
        "web/tests/routes/cold-fragment.contract",
        "web/tests/routes/visit-resource.contract",
        "web/tests/routes/visit-write-graph.contract",
        "web/tests/routes/history-commits-split.contract",
        "web/tests/routes/history-restore.contract",
        "web/tests/routes/scroll-recovery.mjs",
        "web/tests/routes/history.contract",
        "web/tests/routes/history-awaited.json",
        "web/tests/routes/history-table.json",
        "web/tests/routes/links.rs",
        "web/tests/routes/links.mjs",
        "apps/web-fixture/routes/links/app.contract",
        "apps/web-fixture/routes/navigate/app.contract",
        "apps/web-fixture/routes/gates/boolean.contract",
        "web/tests/routes/awaited.rs",
        "web/src/route_tests.rs",
        "web/tests/routes-publication.test.mjs",
        "web/tests/comparison.mjs",
        "web/tests/routes/browser.test.mjs",
        "web/tests/routes/publication-scope.mjs",
        "web/tests/routes/delivery-order.mjs",
        "web/tests/routes/declared-split.contract",
        "web/tests/routes/declared-split.mjs",
        "web/tests/routes/declared-split-bytes.json",
        "web/tests/routes/declared-split-bytes.mjs",
        "web/tests/routes/declared_split.rs",
        "web/tests/routes/cold-stack.mjs",
        "web/tests/routes/forward-fallback.mjs",
        "web/tests/routes/redo-browser.mjs",
        "web/tests/routes/traversal.test.mjs",
        "web/tests/routes/generate.rs",
        "web/tests/routes/product.rs",
        "web/tests/routes/tabs.rs",
        "web/tests/routes/tab_stops.rs",
        "web/tests/routes/tab-stops.mjs",
        "web/tests/routes/same-address-focus.mjs",
        "web/tests/routes/scroll-ownership.mjs",
        "web/tests/routes/scroll-ownership/blur-two-tabs.contract",
        "web/tests/routes/scroll-ownership/cold-link-placement.contract",
        "web/tests/routes/scroll-ownership/cold-link.mjs",
        "web/tests/routes/scroll-ownership/deferred-refusal.contract",
        "web/tests/routes/scroll-ownership/departures-before-placement.contract",
        "web/tests/routes/scroll-ownership/fallback-back.contract",
        "web/tests/routes/scroll-ownership/jump-before-restore.contract",
        "web/tests/routes/scroll-ownership/keyboard-before-reset.contract",
        "web/tests/routes/scroll-ownership/link-before-reset.contract",
        "web/tests/routes/scroll-ownership/literal-link.contract",
        "web/tests/routes/scroll-ownership/literal-store.contract",
        "web/tests/routes/scroll-ownership/manual-window-back.contract",
        "web/tests/routes/scroll-ownership/post-write-refusal.contract",
        "web/tests/routes/scroll-ownership/saved-same-address.contract",
        "web/tests/routes/scroll-ownership/split-narrow-before-restore.contract",
        "web/tests/routes/scroll-ownership/tab-owned.contract",
        "web/tests/routes/scroll-ownership/window-link-home.contract",
        "web/tests/support/routes.rs",
        "web/tests/routes-browser.mjs",
        "web/tests/routes-publication.mjs",
        "web/tests/routes-visible.mjs",
        "web/tests/routes-hostless.mjs",
        "apps/web-fixture/routes/app.contract",
        "apps/web-fixture/routes/appearance/app.contract",
        "apps/web-fixture/routes/gates/app.contract",
        "apps/web-fixture/tabs/app.contract",
    ];
    let lines: usize = files
        .iter()
        .map(|p| {
            std::fs::read_to_string(generate::root().join(p))
                .unwrap()
                .lines()
                .count()
        })
        .sum();
    ceiling(lines);
    println!("routes check: {lines}/{ROUTES_CHECK_CEILING}");
}
#[test]
fn seeded_routes_source_rows_cannot_disappear() {
    let text = "fn table(){for url in [\"/?q=first\",\"/?_campaign=1\"] {}}";
    let rows = generate::literals(text);
    let entries = generate::entries();
    let covered = |entries: &[String]| rows.iter().all(|(_, raw)| entries.contains(raw));
    assert!(covered(&entries));
    assert!(!covered(
        &entries
            .into_iter()
            .filter(|s| s != "/?_campaign=1")
            .collect::<Vec<_>>()
    ));
}
#[test]
fn seeded_routes_ceiling_refuses_growth() {
    ceiling(0);
    ceiling(ROUTES_CHECK_CEILING);
    assert!(std::panic::catch_unwind(|| ceiling(ROUTES_CHECK_CEILING + 1)).is_err());
}
const ROUTES_CHECK_CEILING: usize = 20935;
fn ceiling(lines: usize) {
    assert!(
        lines <= ROUTES_CHECK_CEILING,
        "routes check: {lines}/{ROUTES_CHECK_CEILING}"
    );
}
#[test]
fn reference_server_refuses_the_seeded_root_fallback() {
    assert!(std::process::Command::new("bun")
        .args([
            "test",
            "web/tests/routes-publication.test.mjs",
            "web/tests/saves-recorder.test.mjs"
        ])
        .current_dir(generate::root())
        .status()
        .unwrap()
        .success());
}
// URL Standard query parsing preserves +; only form decoding maps it to a space.
#[test]
fn seeded_url_lowering_compares_every_engine_url_row() {
    let mut all_failures = vec![];
    let mut comparisons = 0;
    let mut seeds = 0;
    let dir = tempfile::tempdir().unwrap();
    let (punctuation, literals) = generate::punctuation(dir.path());
    for (subject, urls) in [generate::FIXTURE, generate::GATES, generate::NOTES]
        .map(|s| (s.to_owned(), generate::entries()))
        .into_iter()
        .chain([(punctuation, literals)])
    {
        let plan =
            contract::compile_path(&generate::root().join(&subject).join("app.contract")).unwrap();
        let source = url_lowering_source(&plan);
        let expected = |raw: &str, external: bool| {
            let result = if subject.ends_with("/punctuation") {
                let (routes, initial) = exact_core_route::Routes::from_launch(&plan, raw).unwrap();
                let router = routes.router(&initial).unwrap();
                Ok(exact_route::top(&router).unwrap().location())
            } else if external {
                // Document admission sees only the path and query. The browser owns the hash.
                let address = raw.split('#').next().unwrap();
                exact_core_route::web_entry_url(&plan, address).map(|mut url| {
                    let fragment = exact_location::url::fragment_of(raw);
                    if !fragment.is_empty() {
                        url.push('#');
                        url.push_str(&fragment);
                    }
                    url
                })
            } else {
                exact_core_route::canonical_url(&plan, Some(raw))
            };
            match result {
                Ok(url) => json!({"url":url}),
                Err(e) => {
                    json!({"refusal":{"reason":format!("{:?}",e.reason),"detail":e.detail,"fix":e.fix}})
                }
            }
        };
        let mut rows = Vec::new();
        for raw in &urls {
            for external in [false, true] {
                rows.push(json!({"raw":raw,"external":external,"expected":expected(raw,external)}));
            }
        }
        fn compare(source: &str, rows: &[Value]) -> Vec<Value> {
            let input = serde_json::to_vec(&json!({"source":source,"rows":rows})).unwrap();
            let result = run_bun(
                r#"
const {isDeepStrictEqual}=await import('node:util');
const p=await Bun.stdin.json();
const run=new Function(p.source+`;return p=>{
  try {
    const {url,fragment}=routeURL(p.raw,p.external);
    return {url:fragment?url+'#'+fragment:url};
  } catch(refusal){return {refusal}}
}`)();
const failures=p.rows.filter(r=>!isDeepStrictEqual(run(r),r.expected));
console.log(JSON.stringify(failures.map(r=>({...r,actual:run(r)}))));
"#,
                &input,
            );
            serde_json::from_slice(&result).unwrap()
        }
        let failures = compare(&source, &rows);
        if subject == generate::FIXTURE {
            let mut lost: Vec<_> = rows
                .iter()
                .filter(|r| r["raw"] == "/items/a#end")
                .cloned()
                .collect();
            assert_eq!(lost.len(), 2);
            for row in &mut lost {
                row["raw"] = json!("/items/a");
            }
            assert_eq!(
                compare(&source, &lost).len(),
                2,
                "both modes detect a lost fragment"
            );
        }
        let refusals = if plan.query_params.is_empty() {
            vec![]
        } else {
            let anchor = "urlDecode(pair.slice(equal+1))";
            let count = source.matches(anchor).count();
            assert_eq!(count, 1, "URL plus seed needs {anchor:?}");
            let replacement = "urlDecode(pair.slice(equal+1).replaceAll('+','%20'))";
            let seeded = source.replacen(anchor, replacement, 1);
            let refusals = compare(&seeded, &rows);
            assert!(
                !refusals.is_empty(),
                "plus seed must fail the same URL comparison"
            );
            refusals
        };
        println!(
            "URL plus seed refused at {} applicable rows",
            refusals.len()
        );
        comparisons += rows.len();
        seeds += refusals.len();
        all_failures.extend(failures.into_iter().map(|mut f| {
            f["subject"] = json!(subject);
            f
        }));
    }
    // Literal punctuation is listed by route: the spellings and modes in which the page disagrees.
    let (listed, failures): (Vec<_>, Vec<_>) = all_failures
        .into_iter()
        .partition(|f| f["subject"].as_str().unwrap().ends_with("/punctuation"));
    let mut observed = std::collections::BTreeMap::<String, Vec<String>>::new();
    for f in &listed {
        let raw = f["raw"].as_str().unwrap();
        observed
            .entry(format!("url {raw}"))
            .or_default()
            .push(format!(
                "{} as {}",
                if f["external"] == true {
                    "external"
                } else {
                    "internal"
                },
                f["actual"]["url"].as_str().unwrap_or("a refusal")
            ));
    }
    std::fs::write(
        generate::root().join("target/webrt-url-literals.json"),
        serde_json::to_vec_pretty(&listed).unwrap(),
    )
    .unwrap();
    let rows = disagreements();
    let mismatched = judge_named(
        "url",
        &observed
            .into_iter()
            .map(|(k, v)| (k, v.join(", ")))
            .collect::<Vec<_>>(),
        &rows,
    );
    assert!(mismatched.is_empty(), "{}", mismatched.join("\n"));
    std::fs::write(
        generate::root().join("target/webrt-url-failures.json"),
        serde_json::to_vec_pretty(&failures).unwrap(),
    )
    .unwrap();
    println!(
        "{} URL comparisons, {} failures",
        comparisons,
        failures.len()
    );
    println!("URL plus seed refused at {seeds} total rows");
    assert!(
        failures.is_empty(),
        "{}",
        serde_json::to_string_pretty(&failures.iter().take(8).collect::<Vec<_>>()).unwrap()
    );
}
fn url_lowering_source(plan: &exact_plan::Plan) -> String {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    std::fs::create_dir(&app).unwrap();
    let mut source = "routes nav\n".to_owned();
    for row in plan.routes.iter().filter(|r| !r.notfound) {
        let mut depth = 1;
        let mut parent = row.parent;
        while let Some(p) = parent {
            depth += 1;
            parent = plan.routes[p.0 as usize].parent;
        }
        source.push_str(&format!(
            "{}{} {}\n",
            "  ".repeat(depth),
            plan.str(row.name),
            serde_json::to_string(plan.str(row.pattern)).unwrap()
        ));
    }
    if plan.routes.iter().any(|r| r.notfound) {
        source.push_str("  notfound render=build\n");
    }
    source.push_str("component UrlShell\n  view\n    column\n      text top(nav).url\n");
    for q in &plan.query_params {
        source.push_str(&format!(
            "      text searchParam(top(nav), {})\n",
            serde_json::to_string(plan.str(q.name)).unwrap()
        ));
    }
    std::fs::write(app.join("app.contract"), source).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"URL check","app":{"id":"dev.exact.urlcheck","name":"URL check"}}"#,
    )
    .unwrap();
    let out = dir.path().join("site");
    publish(app, &out, false);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    html.split_once("const {routeRows")
        .unwrap()
        .1
        .split_once("let nav;")
        .map(|(source, _)| format!("const {{routeRows{source}"))
        .unwrap()
}
const VISIT_SEEDS: [(&str, &str, &str, usize); 4] = [
    (
        "redo-push-root",
        "if(id!=null&&index<0",
        "if(false&&id!=null&&index<0",
        3,
    ),
    (
        "redo-visit",
        "if(id!=null&&index<0",
        "if(false&&id!=null&&index<0",
        3,
    ),
    (
        "redo-changed-ancestor",
        "stack.every((e,i)=>{const v=saved[i];return v?.[0]===e[0]&&v?.[2]===e[2];})",
        "true",
        4,
    ),
    (
        "redo-next-visit",
        "out.next=Math.max(out.next,id+1);",
        "out.next=id;",
        7,
    ),
];
fn emitted_seeds(site: &std::path::Path, root: &std::path::Path, subject: &str) -> Value {
    let mut rows = if subject == generate::NOTES {
        vec![
            (
                "notes-late-save",
                "if(success)mutation.value=answer.value;",
                "if(success){mutation.value=answer.value;resources[1].value=answer.value;}",
            ),
            (
                "notes-drop-refresh",
                "for(const r of mutation.refresh)forced.add(r);",
                "for(const r of [])forced.add(r);",
            ),
            (
                "notes-back-request",
                "row.failure=null;row.active=null;",
                "row.failure=null;",
            ),
            (
                "notes-wrong-id",
                "paramNames.map(n=>params?.[n]||'')",
                "paramNames.map(n=>'1')",
            ),
        ]
    } else {
        vec![
        ("stateless-script", "</body>", "<script>0</script></body>"),
        ("late-reply-applied", "if(entry.status!=='Pending')return entry.status;", "if(entry.status==='Consumed')return entry.status;"),
        ("back-does-not-cancel", "row.failure=null;row.active=null;", "row.failure=null;"),
        ("raw-url-entry", "nav=routeMove('open',nav,d.url,d);", "nav=routeMove('open',nav,d.url,d);nav.stack.at(-1)[2]=location.pathname+location.search;"),
        ("refused-address", "d??=routeURL(raw);if(op==='reset'){out.stack=[];}const stack=out.stack,found=", "history.replaceState(history.state,'',raw);d??=routeURL(raw);if(op==='reset'){out.stack=[];}const stack=out.stack,found="),
        ("double-back", "out.stack=stack.slice(0,index+1);", "out.stack=stack.slice(0,Math.max(1,index));"),
    ]
    };
    rows.extend([
        ("entry-on-load", "function routeCommit(){", "function routeCommit(){if(!published)queueMicrotask(()=>{const s=current();history.pushState(null,'',location.pathname+location.search+location.hash);navigation.updateCurrentEntry({state:s});});"),
        ("body-on-back", "node?.focus({preventScroll:true});", "void node;"),
        if subject==generate::NOTES {("painted-inactive","@layer{:where([data-route-pane=\"\"][inert]){visibility:hidden}[data-route-pane]{transition-behavior:normal!important}[data-route-pane=\"\"][inert]{clip-path:polygon(0 0)!important}}","@layer{:where([data-route-pane=\"\"][inert]){visibility:visible}[data-route-pane]{transition-behavior:normal!important}[data-route-pane=\"\"][inert]{clip-path:none!important}}")}else{("painted-inactive","function routeCommit(){","function routeCommit(){r.insertAdjacentHTML('beforeend','<div inert>Inactive route</div>');")},
    ]);
    if subject == generate::FIXTURE {
        rows.extend(
            VISIT_SEEDS
                .iter()
                .map(|&(name, from, to, _)| (name, from, to)),
        );
    }
    write_seeds(site, root, rows)
}
fn write_seeds<'a>(
    site: &std::path::Path,
    root: &std::path::Path,
    rows: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>,
) -> Value {
    let table: Vec<Value> =
        serde_json::from_slice(&std::fs::read(site.join("routes.json")).unwrap()).unwrap();
    let mut files = table
        .iter()
        .map(|r| r["document"].as_str().unwrap().to_owned())
        .collect::<std::collections::BTreeSet<_>>();
    files.extend(["404.html".into(), "routes.json".into()]);
    let regions = site.join("regions");
    if regions.is_dir() {
        for entry in std::fs::read_dir(regions).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            files.insert(format!("regions/{name}"));
        }
    }
    let mut seeds = serde_json::Map::new();
    for (name, from, to) in rows {
        let out = root.join(name);
        std::fs::create_dir(&out).unwrap();
        let mut changed = false;
        seed_site(
            site,
            &out,
            files.iter().map(String::as_str),
            |file, text| {
                let count = text.matches(from).count();
                assert!(count <= 1, "{name} seed: {file} repeats {from:?}");
                let mutant = text.replacen(from, to, 1);
                changed |= text != mutant;
                mutant
            },
        );
        assert!(changed, "{name} seed needs published anchor {from:?}");
        seeds.insert(name.into(), json!(out));
    }
    Value::Object(seeds)
}

// A seed replaces a script at its original URL. Change only the corresponding
// integrity value in the temporary documents. The server sends controls verbatim.
fn seed_site<'a>(
    site: &std::path::Path,
    out: &std::path::Path,
    files: impl IntoIterator<Item = &'a str>,
    mut edit: impl FnMut(&str, &str) -> String,
) {
    use exact_static_web::chunk_api::{digest, inline_digest};
    let mut documents = Vec::new();
    let mut hashes = Vec::new();
    for file in files {
        let original = std::fs::read_to_string(site.join(file)).unwrap();
        let text = edit(file, &original);
        let path = out.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        if file.ends_with(".html") {
            documents.push((path, text));
            continue;
        }
        if file.starts_with("regions/") && file.ends_with(".js") && original != text {
            for encode in [digest, inline_digest] {
                hashes.push((
                    format!("sha256-{}", encode(original.as_bytes())),
                    format!("sha256-{}", encode(text.as_bytes())),
                ));
            }
        }
        std::fs::write(path, text).unwrap();
    }
    for (path, mut html) in documents {
        for (old, new) in &hashes {
            html = html.replace(old, new);
        }
        std::fs::write(path, html).unwrap();
    }
}

/// Every word through length two (all 529 pairs of operations, so every shortest history of two steps),
/// and 32 length-four words drawn from seed 1172011: 561 histories in about 1.5 processor seconds,
/// so the route unit stays under its budget.
#[test]
fn routes_history_blocking() {
    history_product(product::blocking(1172011, 32), 1);
}
/// All 279,841 length-four words, which run every one of the 292,561 words as a checkpoint prefix.
#[test]
#[ignore = "The whole history product runs hourly"]
fn routes_history_product_hourly() {
    history_product(product::length_four(), 8);
}
fn history_product(words: Vec<Vec<Value>>, workers: usize) {
    let start = std::time::Instant::now();
    let r = product::run(words.clone(), workers);
    let rows = disagreements();
    let failures = product::judge(&r, &words, &rows);
    std::fs::write(
        generate::root().join("target/routes-history-failures.json"),
        serde_json::to_vec_pretty(&r.failures).unwrap(),
    )
    .unwrap();
    println!("history product: {} runs, {} checkpoints agreed, {} observed disagreements, {:.0} carrier ms", r.runs, r.frames, r.failures.len(), r.ms);
    println!("{}", r.report("routes history product", start.elapsed()));
    assert!(
        failures.is_empty(),
        "{} history ledger disagreements\n{}",
        failures.len(),
        failures
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
#[test]
fn seeded_history_judge_refuses_unlisted_and_passing() {
    let words = vec![vec![json!({"op":"back"})]];
    let history = "/items/a · back";
    let reason = "checkpoint 1: deliveries";
    let rows = [json!({"subject":"history","check":history,"reason":reason})];
    let run = |history: &str, reason: &str| product::Run {
        runs: 1,
        failures: vec![(history.into(), reason.into())],
        ..Default::default()
    };
    let exact = run(history, reason);
    let changed = run(history, "checkpoint 1: url");
    let longer = run("/items/a · forward · back", "checkpoint 2: deliveries");
    let passing = product::Run {
        runs: 1,
        ..Default::default()
    };
    assert!(product::judge(&exact, &words, &rows).is_empty());
    assert!(product::judge(&longer, &[], &rows).is_empty());
    assert_eq!(product::judge(&longer, &[], &[]).len(), 1, "unlisted");
    assert_eq!(
        product::judge(&passing, &words, &rows).len(),
        1,
        "listed and passing"
    );
    assert_eq!(product::judge(&changed, &words, &rows).len(), 2, "changed");
}
fn disagreements() -> Vec<Value> {
    serde_json::from_str(include_str!("../routes-disagreements.json")).unwrap()
}

/// Observed (check, reason) pairs against the list's rows for `subject`: an unlisted disagreement,
/// a changed reason and a listed check that agreed each fail.
fn judge_named(subject: &str, observed: &[(String, String)], rows: &[Value]) -> Vec<String> {
    let rows: Vec<_> = rows.iter().filter(|w| w["subject"] == subject).collect();
    let mut out: Vec<String> = observed
        .iter()
        .filter(|(c, r)| {
            !rows
                .iter()
                .any(|w| w["check"] == c.as_str() && w["reason"] == r.as_str())
        })
        .map(|(c, r)| format!("{c}: {r}: unlisted or changed disagreement"))
        .collect();
    out.extend(
        rows.iter()
            .filter(|w| !observed.iter().any(|(c, _)| w["check"] == c.as_str()))
            .map(|w| format!("{}: listed but agreed", w["check"])),
    );
    out
}
/// Build shapes: script is reachable per document, and a link is refused while links are awaited.
#[test]
fn routes_build_shapes() {
    let dir = tempfile::tempdir().unwrap();
    let build = |name: &str, source: &str| {
        let app = dir.path().join(name.replace(' ', "-"));
        std::fs::create_dir(&app).unwrap();
        std::fs::write(app.join("app.contract"), source).unwrap();
        std::fs::copy(
            generate::root().join(generate::FIXTURE).join("app.json"),
            app.join("app.json"),
        )
        .unwrap();
        let out = dir.path().join(format!("{}-site", name.replace(' ', "-")));
        publish(app, &out, false);
        out
    };
    let mut observed = vec![];
    // `/` reads only its own route name, which its document fixes; the item shell renders its URL.
    let out = build("documents", "routes nav\n  home \"/\"\n    item \"/items/:id\"\ncomponent S\n  view\n    column\n      if top(nav).name == \"home\"\n        text \"Home\"\n      if top(nav).name == \"item\"\n        text top(nav).params.id\n");
    for (document, reached) in [("index.html", 0), ("routes/1.html", 1)] {
        let scripts = std::fs::read_to_string(out.join(document))
            .unwrap()
            .matches("<script")
            .count();
        if scripts != reached {
            observed.push((
                format!("script {document}"),
                format!("{scripts} scripts where its view reaches {reached}"),
            ));
        }
    }
    let fixture = std::fs::read_to_string(
        generate::root()
            .join(generate::FIXTURE)
            .join("app.contract"),
    )
    .unwrap();
    let link = "      link role=\"link\" href=\"/about\" press=pushTo(\"/about\") testId=\"link\"\n        text \"About\"\n      text \"End\"";
    let stateful = fixture.replace("      text \"End\"", link);
    assert_ne!(
        stateful, fixture,
        "the fixture's last row moved: update the link shape"
    );
    for (name, source) in [
        ("link stateless", "routes nav\n  home \"/\"\n    about \"/about\"\n    item \"/items/:id\"\ncomponent S\n  view\n    column\n      text top(nav).url\n      link role=\"link\" href=\"/about\" testId=\"link\"\n        text \"About\"\n".to_owned()),
        ("link stateful", stateful),
    ] {
        let out = build(name, &source);
        assert!(std::fs::read_to_string(out.join("index.html")).unwrap().contains("href=\"/about\""));
    }
    let rows = disagreements();
    let mismatched = judge_named("build", &observed, &rows);
    assert!(mismatched.is_empty(), "{}", mismatched.join("\n"));
}
#[test]
fn seeded_named_judge_refuses_unlisted_changed_and_agreed() {
    let (rows, o) = (
        json!([{"subject":"build","check":"a","reason":"r"}]),
        |c: &str, r: &str| (c.to_owned(), r.to_owned()),
    );
    for (observed, refusals) in [
        (vec![o("a", "r")], 0),
        (vec![o("a", "other")], 1),
        (vec![], 1),
        (vec![o("a", "r"), o("b", "r")], 1),
    ] {
        assert_eq!(
            judge_named("build", &observed, rows.as_array().unwrap()).len(),
            refusals,
            "{observed:?}"
        );
    }
}
