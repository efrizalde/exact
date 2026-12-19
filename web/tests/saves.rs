#[allow(dead_code)]
#[path = "support/records.rs"]
mod recorded;
#[path = "support/saves.rs"]
mod saves;
#[path = "support/saves_product.rs"]
mod saves_product;
#[allow(dead_code)]
mod support;

#[test]
fn saves_comparison_reaches_publication() {
    let temp = tempfile::tempdir().unwrap();
    let options = support::options(&saves_product::app(), &temp.path().join("site"));
    let result = exact_static_web::build(&options);
    assert_eq!(
        result.exit_code, 0,
        "saves comparison requires mutation publication: {:?}",
        result.findings
    );
}

#[test]
fn saves_product_dimensions_are_closed() {
    let product = saves_product::product();
    assert_eq!(product.len(), 30130);
    let rows: Vec<_> = product.iter().filter(|s| !s.case.is_empty()).collect();
    assert_eq!(
        rows.len(),
        (saves_product::CASES.len()
            + saves_product::PROGRAMS.len()
            + saves_product::NEW_CASES.len())
            * 2
            - 6
    );
    for s in rows
        .iter()
        .filter(|s| !s.case.starts_with("equal-depth-") || s.case.ends_with("-0"))
    {
        let t = saves::trace(s);
        assert!(!t["steps"].as_array().unwrap().is_empty());
    }
    let history =
        |s: &saves_product::Scenario| serde_json::to_string(&saves::trace(s)["steps"]).unwrap();
    let a = rows
        .iter()
        .find(|s| s.case == "then-state" && !s.automatic)
        .unwrap();
    let b = rows
        .iter()
        .find(|s| s.case == "then-state" && s.automatic)
        .unwrap();
    assert_ne!(
        history(a),
        history(b),
        "automatic landing executes a distinct history"
    );
    let a = product
        .iter()
        .find(|s| {
            s.case.is_empty()
                && s.mode == "queue"
                && s.continuation
                && !s.trap
                && !s.reverse
                && s.outcomes == [200, 200]
                && !s.assign
                && !s.gap
                && s.count == 1
                && s.sends == 1
                && s.refresh == 0
                && s.input == 0
                && !s.hide
                && s.bound == 0
                && !s.deferred
        })
        .unwrap();
    let b = product
        .iter()
        .find(|s| s.name == a.name.replace("deferfalse", "defertrue"))
        .unwrap();
    assert_ne!(
        history(a),
        history(b),
        "queue no longer forces a deferred coordinate to immediate landing"
    );
    println!("saves product: {} schedules", product.len());
}

#[test]
fn saves_hostless_engine_witnesses() {
    emitted(false, None);
}

#[test]
#[ignore = "The complete engine and web product runs hourly."]
fn saves_hourly_engine_product() {
    emitted(true, None);
}

fn emitted(hourly: bool, seed: Option<&str>) {
    let start = std::time::Instant::now();
    let mut payloads = vec![];
    let mut pages = std::collections::BTreeMap::<String, (String, exact_plan::Plan)>::new();
    let mut refused = std::collections::BTreeMap::<String, String>::new();
    let mut failures = vec![];
    let seeds: serde_json::Value = serde_json::from_str(include_str!("saves-seeds.json")).unwrap();
    let automatic = seed.filter(|n| *n != "all").is_some_and(|name| {
        seeds
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .unwrap()["automatic"]
            == true
    });
    let fixture = seed.filter(|n| *n != "all").map(|name| {
        seeds
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .unwrap()["fixture"]
            .as_str()
            .unwrap()
    });
    for s in saves_product::product().into_iter().filter(|s| {
        if seed.is_none() {
            if let Ok(name) = std::env::var("EXACT_WEB_SAVES_CASE") {
                return s.name.contains(&name);
            }
        }
        if seed == Some("all") {
            return seeds.as_array().unwrap().iter().any(|r| {
                r["browser"] != true
                    && r["fixture"] == s.case
                    && (r["automatic"] == true) == s.automatic
            });
        }
        fixture.map_or(hourly || saves::blocking(s), |name| {
            s.case == name && s.automatic == automatic
        })
    }) {
        let source = saves_product::source(&s);
        if let Some(message) = refused.get(&source) {
            assert_eq!(saves_product::refusal(&s), Some(message.as_str()));
            continue;
        }
        if !pages.contains_key(&source) {
            let temp = tempfile::tempdir().unwrap();
            let app = temp.path().join("app");
            std::fs::create_dir(&app).unwrap();
            std::fs::copy(saves_product::app().join("app.json"), app.join("app.json")).unwrap();
            std::fs::write(app.join("app.contract"), &source).unwrap();
            let mut options = support::options(&app, &temp.path().join("site"));
            options.development = true;
            let build = exact_static_web::build(&options);
            if build.exit_code != 0 {
                if saves_product::refusal(&s).is_some_and(|message| {
                    build
                        .findings
                        .iter()
                        .any(|f| f.message.starts_with(message))
                }) {
                    refused.insert(source.clone(), saves_product::refusal(&s).unwrap().into());
                    continue;
                }
                failures.push(format!("{}: {:?}", s.name, build.findings));
                continue;
            }
            assert!(
                saves_product::refusal(&s).is_none(),
                "a refused program unexpectedly published: {}",
                s.name
            );
            pages.insert(
                source.clone(),
                (
                    std::fs::read_to_string(options.out.join("index.html")).unwrap(),
                    saves::plan(&s),
                ),
            );
        }
        let (html, plan) = &pages[&source];
        let mut payload =
            match std::panic::catch_unwind(|| saves::trace_with_plan(&s, plan.clone())) {
                Ok(trace) => trace,
                Err(_) => {
                    failures.push(format!("{}: reference trace refused", s.name));
                    continue;
                }
            };
        payload["html"] = html.clone().into();
        payload["name"] = s.name.into();
        payloads.push(payload);
        if hourly && payloads.len() == 64 {
            if !compare_pages(&payloads, seed) {
                failures.push(format!(
                    "batch ending at {}",
                    payloads.last().unwrap()["name"]
                ));
            }
            payloads.clear();
        }
    }
    if !payloads.is_empty() && !compare_pages(&payloads, seed) {
        failures.push("final emitted batch".into());
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    println!(
        "hostless with compilation/publication: {:?}",
        start.elapsed()
    );
}
fn compare_pages(payloads: &[serde_json::Value], seed: Option<&str>) -> bool {
    use std::io::Write;
    let mut child = std::process::Command::new("bun")
        .args(["web/tests/saves-hostless.mjs", seed.unwrap_or("")])
        .current_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap(),
        )
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&payloads).unwrap())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    println!("{}", String::from_utf8_lossy(&output.stdout));
    if !output.status.success() {
        println!("{}", String::from_utf8_lossy(&output.stderr));
    }
    output.status.success()
}

// Each seed must mutate the emitted artifact and fail the shared feed comparison.
#[test]
fn seeded_saves_reply_applied_twice() {
    seed("duplicate");
}
#[test]
fn seeded_saves_then_after_failed_reply() {
    seed("failed-then");
}
#[test]
fn seeded_saves_refresh_before_commit() {
    seed("early-refresh");
}
#[test]
fn seeded_saves_body_read_at_reply_time() {
    seed("late-body");
}
#[test]
fn seeded_saves_queued_send_past_bound() {
    seed("queue-bound");
}

fn seed(name: &str) {
    emitted(false, Some(name));
}

#[test]
fn saves_release_has_no_development_landing_controls() {
    let temp = tempfile::tempdir().unwrap();
    let options = support::options(&saves_product::app(), &temp.path().join("release"));
    let result = exact_static_web::build(&options);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(options.out.join("index.html")).unwrap();
    for word in ["deferLanding", ".land", ".verdict", "exactClockNow"] {
        assert!(!html.contains(word), "release contains {word}");
    }
}

fn distinct_histories(rows: &[saves_product::Scenario]) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    rows.iter().all(|s| {
        let t = saves::trace(s);
        seen.insert(
            serde_json::to_string(
                &serde_json::json!({"program":saves_product::source(s),"steps":t["steps"],"expected":t["expected"]}),
            )
            .unwrap(),
        )
    })
}
#[test]
fn seeded_saves_product_history_alias_is_refused() {
    let rows: Vec<_> = saves_product::product()
        .into_iter()
        .filter(|s| {
            s.case.is_empty()
                && s.bound == 0
                && [
                    s.mode != "queue",
                    s.count != 1,
                    s.sends != 1,
                    s.trap,
                    s.reverse,
                    s.outcomes[0] != 200,
                    s.outcomes[1] != 200,
                    s.assign,
                    s.deferred,
                    s.gap,
                    s.refresh != 0,
                    s.input != 0,
                    s.hide,
                    !s.continuation,
                ]
                .into_iter()
                .filter(|b| *b)
                .count()
                    <= 1
        })
        .collect();
    assert!(
        distinct_histories(&rows),
        "each default-axis coordinate must execute a different history"
    );
    let a = rows[0].clone();
    let mut alias = a.clone();
    alias.name.push_str("-alias");
    assert!(
        !distinct_histories(&[a, alias]),
        "a new name cannot hide the same executed history"
    );
}

fn saves_byte_refusals(html: &str) -> Vec<String> {
    use std::io::Write;
    let script = recorded::inline_scripts(&html);
    let mut child=std::process::Command::new("bun").args(["-e", "const {brotliCompressSync,constants:c}=require('node:zlib');const rows=await Bun.stdin.json();console.log(JSON.stringify(rows.map(s=>brotliCompressSync(Buffer.from(s),{params:{[c.BROTLI_PARAM_QUALITY]:11,[c.BROTLI_PARAM_LGWIN]:22}}).length)))"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&[html, &script]).unwrap())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let counts: Vec<usize> = serde_json::from_slice(&out.stdout).unwrap();
    let table: toml::Value = recorded::ratchets();
    [
        ("raw", html.len()),
        ("brotli", counts[0]),
        ("script", script.len()),
        ("script_brotli", counts[1]),
    ]
    .into_iter()
    .filter_map(|(name, count)| {
        println!("saves.{name} = {count}");
        (count > table["saves"][name].as_integer().unwrap() as usize)
            .then(|| format!("saves.{name}: {count} exceeds ceiling"))
    })
    .collect()
}
#[test]
fn seeded_saves_byte_growth_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    let options = support::options(&saves_product::app(), &temp.path().join("site"));
    let result = exact_static_web::build(&options);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(options.out.join("index.html")).unwrap();
    assert!(saves_byte_refusals(&html).is_empty());
    let ceiling = recorded::ratchets()["saves"]["raw"].as_integer().unwrap() as usize;
    let padding = " ".repeat(ceiling + 1 - html.len());
    assert!(
        saves_byte_refusals(&(html + &padding))
            .iter()
            .any(|error| error.starts_with("saves.raw:")),
        "one shipped byte over the ceiling must fail"
    );
}

#[test]
fn seeded_saves_widened_behaviors_are_refused() {
    emitted(false, Some("all"));
}

fn awaiting(name: &str, passes: bool) {
    let rows: Vec<String> = serde_json::from_str(include_str!("saves-awaited.json")).unwrap();
    assert_eq!(
        passes,
        !rows.iter().any(|n| n == name),
        "{name}: awaited must fail; fixed must pass"
    );
}
#[test]
fn saves_record_argument_refusal() {
    refusal_shape(false);
}
#[test]
fn saves_parameter_order_refusal() {
    refusal_shape(true);
}
fn refusal_shape(order: bool) {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::copy(saves_product::app().join("app.json"), app.join("app.json")).unwrap();
    let source = std::fs::read_to_string(saves_product::app().join("app.contract")).unwrap();
    let source = if order {
        source
            .replace(
                "rename(id: string, title: string)",
                "rename(title: string, id: string)",
            )
            .replace("rename(currentId, title)", "rename(title, currentId)")
    } else {
        source
            .replace("rename(id: string, title: string)", "rename(note: Note)")
            .replace(
                "https://feed.example/notes/{id}",
                "https://feed.example/notes/save",
            )
            .replace(
                "rename(currentId, title)",
                "rename(Note(id=currentId, title=title))",
            )
    };
    std::fs::write(app.join("app.contract"), source).unwrap();
    let build = exact_static_web::build(&support::options(&app, &temp.path().join("site")));
    awaiting(
        if order {
            "parameter-order"
        } else {
            "record-argument"
        },
        build.exit_code != 0
            && build.findings.iter().any(|f| {
                f.message.contains(if order {
                    "mutation JSON parameters need lexical declaration order"
                } else {
                    "mutation source arguments need scalar types"
                })
            }),
    );
}
#[test]
#[ignore = "Whole-product history audit runs hourly."]
fn saves_hourly_distinct_histories() {
    use sha2::{Digest, Sha256};
    let rows = saves_product::candidates();
    let mut seen = std::collections::BTreeMap::new();
    let mut aliases = vec![];
    let mut representatives = vec![];
    for (i, s) in rows.iter().enumerate() {
        // A program the compiler refuses is a history of its declared refusal;
        // a refusal the product does not declare fails the census.
        let t = match saves::compiled(s) {
            Ok(plan) => saves::trace_with_plan(s, plan),
            Err(e) => {
                let declared = saves_product::refusal(s)
                    .filter(|d| e.message.starts_with(d))
                    .unwrap_or_else(|| panic!("{}: an undeclared refusal: {}", s.name, e.message));
                serde_json::json!({"steps":[],"expected":{"refused":declared}})
            }
        };
        let bytes = serde_json::to_vec(
            &serde_json::json!({"program":saves_product::source(s),"steps":t["steps"],"expected":t["expected"]}),
        )
        .unwrap();
        let hash = Sha256::digest(bytes).to_vec();
        if let Some(first) = seen.get(&hash) {
            aliases.push(serde_json::json!({"alias":s,"first":first}));
        } else {
            seen.insert(hash, s.name.clone());
            representatives.push(i);
        }
        if (i + 1) % 5000 == 0 {
            println!(
                "histories: {}/{}; aliases {}",
                i + 1,
                rows.len(),
                aliases.len()
            );
        }
    }
    std::fs::write(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target/webrt-history-aliases.json"),
        serde_json::to_vec(&aliases).unwrap(),
    )
    .unwrap();
    let mut ranges: Vec<[usize; 2]> = vec![];
    for i in representatives {
        if let Some(last) = ranges.last_mut().filter(|r| r[1] == i) {
            last[1] = i + 1;
        } else {
            ranges.push([i, i + 1]);
        }
    }
    std::fs::write(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target/webrt-history-ranges.json"),
        serde_json::to_vec(&ranges).unwrap(),
    )
    .unwrap();
    println!(
        "saves histories: {} unique / {} schedules",
        seen.len(),
        rows.len()
    );
    let table: serde_json::Value =
        serde_json::from_str(include_str!("../../apps/web-fixture/saves/histories.json")).unwrap();
    assert_eq!(
        serde_json::to_value(&ranges).unwrap(),
        table["ranges"],
        "every candidate must resolve to the first equal program history"
    );
    assert_eq!(seen.len(), table["histories"].as_u64().unwrap() as usize);
    assert_eq!(saves_product::product().len(), seen.len());
}

#[test]
fn saves_bounded_history_alias_witness() {
    let rows: Vec<_> = saves_product::product()
        .into_iter()
        .filter(|s| {
            s.case.is_empty()
                && s.mode == "parallel"
                && s.bound == 65
                && !s.separate
                && s.input == 0
                && !s.hide
                && !s.continuation
        })
        .collect();
    assert_eq!(rows.len(), 1);
    let mut alias = rows[0].clone();
    alias.name.push_str("-alias");
    assert!(!distinct_histories(&[rows[0].clone(), alias]));
}

#[test]
fn publication_refuses_to_drop_a_mutation_failure_handler() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::copy(saves_product::app().join("app.json"), app.join("app.json")).unwrap();
    let source = std::fs::read_to_string(saves_product::app().join("app.contract")).unwrap();
    std::fs::write(
        app.join("app.contract"),
        source.replace(
            "then follow0",
            "then follow0\n    on failed(e):\n      captured = e.message",
        ),
    )
    .unwrap();
    let result = exact_static_web::build(&support::options(&app, &temp.path().join("site")));
    assert_ne!(result.exit_code, 0);
    assert!(
        result
            .findings
            .iter()
            .any(|d| d.message.contains("on failed(e)")),
        "{:?}",
        result.findings
    );
}
