const _: &str = include_str!("../../ratchets/routes_source.toml");
use super::{generate, recorded};
const TABS: &str = "apps/web-fixture/tabs";
#[test]
fn routes_tabs_admission() {
    let dir = tempfile::tempdir().unwrap();
    let plan = contract::compile_path(&generate::root().join(TABS).join("app.contract")).unwrap();
    assert!(
        plan.slots.iter().any(|s| s.owner.is_some()),
        "draft is instance owned"
    );
    let built = exact_static_web::build(&super::publication(TABS, dir.path().join("site"), true));
    let awaited: Vec<String> =
        serde_json::from_str(include_str!("../routes-tabs-awaited.json")).unwrap();
    if !awaited.is_empty() {
        assert_eq!(
            built
                .findings
                .iter()
                .map(|d| d.message.clone())
                .collect::<Vec<_>>(),
            awaited
        );
        assert_ne!(built.exit_code, 0, "a listed refusal must fail");
    } else {
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    }
}
#[test]
fn routes_tabs_movements() {
    comparison(false);
}
#[test]
#[ignore = "Chrome routes, focus, seeds and cold entries run hourly"]
fn routes_emitted_comparison_awaits_url_lowering_tabs() {
    comparison(true);
}
fn comparison(browser: bool) {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let site = dir.path().join("site");
    let built = super::publish(TABS, &site, true);
    let value_seeds = json!({
        "redo-initializes":{"name":"retired","step":4,"field":"value"},
        "reload-initializes":{"name":"reload","step":3,"field":"value"},
        "fallback-initializes":{"name":"fallback-creates","step":5,"field":"value"},
        "reload-keeps-root":{"name":"root-reloads","step":4,"field":"count"}
    });
    let (plan, title) = super::routes::subject(TABS);
    let trace = |name: &str, entry: &str, steps| {
        let case = generate::case(name, TABS, entry, steps, &[]);
        super::routes::trace_plan(&case, plan.clone(), title.clone())
    };
    let press = |id: &str| json!({"op":"press","id":id});
    let edit = |value: &str| json!({"op":"edit","value":value});
    let product = press("push-product");
    let collection = press("push-collection");
    let search = press("tab-search");
    let home = press("tab-home");
    let reload = json!({"op":"reload"});
    let back = json!({"op":"back"});
    let programs = [
        ("stack", json!([collection, search, product, home])),
        ("cross-tab-back", json!([product, search, back])),
        (
            "retired",
            json!([product,edit("typed"),back,{"op":"forward"}]),
        ),
        (
            "retained-draft",
            json!([product, edit("retained"), search, home]),
        ),
        ("reload", json!([product, edit("fresh"), reload, back])),
        (
            "covered-reloads",
            json!([product, edit("covered"), collection, reload, back]),
        ),
        (
            "background-reloads",
            json!([product, edit("background"), search, reload, back]),
        ),
        (
            "root-reloads",
            json!([press("increment"), product, edit("private draft"), reload]),
        ),
        ("cancel", json!([product,back,{"op":"reply","ticket":1}])),
        ("back-tab", json!([search, product, back])),
    ];
    let mut pages: Vec<_> = programs
        .into_iter()
        .map(|(name, steps)| trace(name, "/", steps))
        .collect();
    // Tab Home retires both the product and the collection below it.
    let mut fallback = trace(
        "fallback-creates",
        "/collections/a",
        json!([product, edit("restored"), collection, home, back]),
    );
    assert_ne!(
        fallback["expected"][1]["visit"],
        fallback["expected"][5]["visit"]
    );
    fallback["valueWitness"] = json!(true);
    pages.push(fallback);
    let mut seeds = json!({});
    for (name, changes) in [
        (
            "drops-stack",
            vec![(
                "out.tab=raw;return out;",
                "tab[1]=tab[1].slice(0,1);out.tab=raw;return out;",
            )],
        ),
        (
            "resurrects-state",
            vec![
                ("routeLocals.delete(key);", "void key;"),
                (
                    "nav=routeMove('go',nav,routeAddress(),undefined,current().router);",
                    "nav=routeShape(current().router);",
                ),
            ],
        ),
        (
            "survives-visit",
            vec![(
                "row.active=null;}else if(identity",
                "row.active=row.active;}else if(identity",
            )],
        ),
        (
            "wrong-tab",
            vec![("if(tab)out.tab=tab[0];", "if(tab)out.tab=out.tabs[0][0];")],
        ),
    ] {
        seeds[name] = tabs_seed(&site, &built.result["files"], dir.path(), name, &changes);
    }
    seeds
        .as_object_mut()
        .unwrap()
        .extend(kept_seeds(&site, &built.result["files"], dir.path()));
    let release = if browser {
        let site = dir.path().join("release");
        let built = super::publish(TABS, &site, false);
        json!({"site":site,"seeds":kept_seeds(&site, &built.result["files"], &site),
            "reloads":["covered-reloads","background-reloads"]})
    } else {
        json!(null)
    };
    let mut entries = vec![];
    for entry in self::entries() {
        let page = trace(&format!("cold-{entry}"), &entry, json!([]));
        entries.push(json!({"url":entry,"frame":page["expected"][0]}));
        pages.push(page);
    }
    let a = alphabet();
    let mut state = 1172011u64;
    let history: Vec<_> = (0..if browser { 64 } else { 0 })
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let word = super::product::word(&a, 4, (state >> 33) as usize % a.len().pow(4));
            trace("history", "/", json!(word))
        })
        .collect();
    let history_out = dir.path().join("history.json");
    let file = dir.path().join("payload.json");
    std::fs::write(&file,serde_json::to_vec(&json!({"subject":TABS,"site":site,"pages":pages,"entries":entries,"history":history,"historyOut":history_out,"seedCases":{"drops-stack":"stack","resurrects-state":"retired","survives-visit":"cancel","wrong-tab":"back-tab"},"seeds":seeds,"valueSeeds":value_seeds,"release":release})).unwrap()).unwrap();
    super::carriers(&file, browser);
    if browser {
        let result: serde_json::Value =
            serde_json::from_slice(&std::fs::read(history_out).unwrap()).unwrap();
        assert_eq!(result["failures"], json!([]), "{result}");
        println!("Chrome tabs history: {result}");
    }
}

fn kept_seeds(
    site: &std::path::Path,
    files: &serde_json::Value,
    root: &std::path::Path,
) -> serde_json::Map<String, serde_json::Value> {
    [
        (
            "redo-initializes",
            vec![("keptLoad(id);return out;", "return out;")],
        ),
        (
            "fallback-initializes",
            vec![("keptLoad(visit[0],saved[0]);", "void visit;")],
        ),
        (
            "reload-initializes",
            vec![(
                "if(nav===start.router)for(const [id] of keptVisits())keptLoad(id);",
                "",
            )],
        ),
        (
            "reload-keeps-root",
            vec![
                (",kept});", ",kept,seedCount:read()[0]});"),
                (
                    "let s0=0;",
                    "let s0=globalThis.navigation?.currentEntry?.getState()?.seedCount??0;",
                ),
            ],
        ),
    ]
    .into_iter()
    .map(|(name, changes)| (name.into(), tabs_seed(site, files, root, name, &changes)))
    .collect()
}

fn tabs_seed(
    site: &std::path::Path,
    files: &serde_json::Value,
    root: &std::path::Path,
    seed: &str,
    changes: &[(&str, &str)],
) -> serde_json::Value {
    let mutant = root.join(seed);
    std::fs::create_dir(&mutant).unwrap();
    let list = files.as_array().unwrap();
    let split = list
        .iter()
        .any(|f| f["file"].as_str().is_some_and(|n| n.ends_with(".js")));
    let mut applied = vec![0usize; changes.len()];
    let names = list.iter().map(|row| row["file"].as_str().unwrap());
    super::seed_site(site, &mutant, names, |name, original| {
        let mut text = original.to_owned();
        if (split && name.ends_with(".js")) || (!split && name.ends_with(".html")) {
            for (i, (from, to)) in changes.iter().enumerate() {
                let count = text.matches(from).count();
                if !split {
                    assert_eq!(count, 1, "{seed} {name}: {from}");
                } else {
                    assert!(count <= 1, "{seed} {name}: {from}");
                }
                applied[i] += count;
                if count == 1 {
                    text = text.replacen(from, to, 1);
                }
            }
        }
        text
    });
    for (i, (from, _)) in changes.iter().enumerate() {
        assert!(applied[i] > 0, "{seed}: {from}");
    }
    serde_json::json!(mutant)
}

fn entries() -> Vec<String> {
    let (plan, _) = super::routes::subject(TABS);
    plan.routes
        .iter()
        .map(|r| {
            if r.notfound {
                "/missing".into()
            } else {
                plan.str(r.pattern)
                    .split('/')
                    .map(|s| if s.starts_with(':') { "a" } else { s })
                    .collect::<Vec<_>>()
                    .join("/")
            }
        })
        .collect()
}
fn alphabet() -> Vec<serde_json::Value> {
    use serde_json::json;
    let p = super::routes::trace(&generate::case("controls", TABS, "/", json!([]), &[]));
    p["expected"][0]["plain"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["press"] == true)
        .map(|n| json!({"op":"press","id":n["id"]}))
        .chain([
            json!({"op":"back"}),
            json!({"op":"forward"}),
            json!({"op":"reload"}),
            json!({"op":"edit","value":"draft"}),
        ])
        .collect()
}
fn product(full: bool) {
    let start = std::time::Instant::now();
    let a = alphabet();
    let mut all = super::product::Run::default();
    let destinations = entries();
    for entry in if full {
        destinations.as_slice()
    } else {
        &destinations[..1]
    } {
        // A cold load opens a new session. Its prefix is already checked, and its suffix is
        // a prefix of a length-three word at that cold URL. No state crosses the reset.
        let length = if entry == "/" {
            if full {
                4
            } else {
                2
            }
        } else {
            3
        };
        let words: Vec<_> = (0..a.len().pow(length))
            .map(|i| super::product::word(&a, length as usize, i))
            .collect();
        let r = super::product::run_at(words, if full { 8 } else { 1 }, TABS, entry);
        all.include(r);
    }
    if full {
        std::fs::write(
            generate::root().join("target/tabs-history-failures.json"),
            serde_json::to_vec_pretty(&all.failures).unwrap(),
        )
        .unwrap();
    }
    println!("{}", all.report("tabs history product", start.elapsed()));
    let rows = super::disagreements();
    let (redo, errors) = all.redo_ledger(&rows, "tabs-history", |_| full);
    let unlisted = all.failures.len() - redo.len();
    assert!(
        unlisted == 0 && errors.is_empty(),
        "{unlisted} unlisted tabs disagreements\n{}",
        errors.join("\n")
    );
}
#[test]
fn routes_tabs_history_blocking() {
    product(false);
}
#[test]
#[ignore = "Every length-four tabs history runs hourly, including reload and cold-session suffixes"]
fn routes_history_product_hourly_tabs() {
    product(true);
}

#[test]
fn routes_tabs_script_cost() {
    let dir = tempfile::tempdir().unwrap();
    let site = dir.path().join("site");
    let r = super::publish(TABS, &site, false);
    let html = std::fs::read_to_string(site.join("index.html")).unwrap();
    let script = recorded::inline_scripts(&html);
    let brotli = super::script_brotli(&script);
    let limits: toml::Value = recorded::ratchets();
    println!(
        "tabs release script: {} raw, {brotli} Brotli; documents: {}",
        script.len(),
        r.result["files"]
    );
    let ceilings = [
        limits["tabs"]["script"].as_integer().unwrap() as usize,
        limits["tabs"]["script_brotli"].as_integer().unwrap() as usize,
    ];
    let failures = |raw, compressed| {
        [
            ("script", raw, ceilings[0]),
            ("script_brotli", compressed, ceilings[1]),
        ]
        .into_iter()
        .filter_map(|(key, n, limit)| (n > limit).then_some(key))
        .collect::<Vec<_>>()
    };
    assert!(failures(script.len(), brotli).is_empty());
    assert!(failures(0, 0).is_empty());
    let seeded = format!("{script}{}", " ".repeat(ceilings[0] - script.len() + 1));
    assert_eq!(
        failures(seeded.len(), brotli),
        vec!["script"],
        "a shipped byte over the ceiling is refused"
    );
    recorded::assert_route_source(&limits);
}
#[test]
fn routes_tabs_static_roots_ship_no_script() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(app.join("app.contract"),"routes nav\n  tab home \"/\" render=build\n  tab search \"/search\" render=build\n  tab cart \"/cart\" render=build\ncomponent App\n  view\n    text \"Static\"\n").unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Static","app":{"id":"dev.exact.static","name":"Static"}}"#,
    )
    .unwrap();
    let out = dir.path().join("site");
    super::publish(app, &out, false);
    for name in ["index.html", "search/index.html", "cart/index.html"] {
        assert!(!std::fs::read_to_string(out.join(name))
            .unwrap()
            .contains("<script"));
    }
}
#[test]
fn routes_tabs_named_refusals() {
    let source = std::fs::read_to_string(generate::root().join(TABS).join("app.contract")).unwrap();
    let hidden = ["resource product =", "pending(product)", "failed(product)"];
    let no_record = source
        .lines()
        .filter(|line| !hidden.iter().any(|term| line.contains(term)))
        .collect::<Vec<_>>()
        .join("\n");
    for (name,text,message) in [
        ("resource-independent",no_record,""),
        ("captured-input-mutation",source.replace("  state count = 0","  state count = 0\n  mutation saved as shape Product"),""),
        ("owned-request",source.replace("  state draft = \"\"","  state draft = \"\"\n  resource local = read(\"a\") as shape Product else empty()").replace("  view:\n    input", "  view:\n    text local.title\n    input"),"`Draft` owns a request"),
    ] {
        let dir=tempfile::tempdir().unwrap();let app=dir.path().join(name);std::fs::create_dir(&app).unwrap();std::fs::write(app.join("app.contract"),text).unwrap();std::fs::copy(generate::root().join(TABS).join("app.json"),app.join("app.json")).unwrap();
        let r=exact_static_web::build(&exact_static_web::Build{app,out:dir.path().join("site"),development:true,fragment:None});
        if message.is_empty(){assert_eq!(r.exit_code,0,"{name}: {:?}",r.findings);}else{assert_ne!(r.exit_code,0,"{name}");assert!(r.findings[0].message.starts_with(message),"{name}: {:?}",r.findings);println!("named refusal: {name}: {message}");}
    }
}
#[test]
fn routes_tabs_authored_slot_spelling_is_data() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("literal");
    std::fs::create_dir(&app).unwrap();
    let source = std::fs::read_to_string(generate::root().join(TABS).join("app.contract"))
        .unwrap()
        .replace(
            "text entry.name testId=\"heading\"",
            "text \"s1\" testId=\"heading\"",
        );
    std::fs::write(app.join("app.contract"), source).unwrap();
    std::fs::copy(
        generate::root().join(TABS).join("app.json"),
        app.join("app.json"),
    )
    .unwrap();
    let site = dir.path().join("site");
    super::publish(&app, &site, true);
    let p = super::routes::trace(&generate::case(
        "literal",
        app.to_str().unwrap(),
        "/",
        json!([{"op":"press","id":"push-product"},{"op":"edit","value":"literal"}]),
        &[],
    ));
    let file = dir.path().join("payload.json");
    std::fs::write(
        &file,
        serde_json::to_vec(&json!({"site":site,"pages":[p],"seedCases":{}})).unwrap(),
    )
    .unwrap();
    super::carriers(&file, false);
}
