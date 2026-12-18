use super::{codec, emit_url_prelude, Plan};
use std::{cell::Cell, fmt::Write, time::Instant};

const SIZES: [usize; 3] = [8, 64, 512];

struct ParameterName<'a> {
    text: &'a str,
    comparisons: &'a Cell<usize>,
}

impl std::hash::Hash for ParameterName<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.text.hash(state);
    }
}

impl PartialEq for ParameterName<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.comparisons.set(self.comparisons.get() + 1);
        self.text == other.text
    }
}

impl Eq for ParameterName<'_> {}

fn tables() -> impl Iterator<Item = (usize, exact_plan::Plan)> {
    SIZES.into_iter().map(|count| {
        let mut source = String::from("routes nav\n  home \"/\" render=build\n");
        for n in 1..count {
            writeln!(source, "  r{n} \"/r{n}/:value{n}/:shared\" render=request").unwrap();
        }
        source.push_str("component App\n  view\n    text \"Welcome\"\n");
        let plan = contract::compile(&source).unwrap();
        assert_eq!(plan.routes.len(), count);
        (count, plan)
    })
}

// Every repeated name requires an equality check. Hash bucket collisions can
// add comparisons, bounded here by the number of path segments.
fn law(comparisons: [usize; 3]) -> Result<(), String> {
    if SIZES
        .into_iter()
        .zip(comparisons)
        .any(|(routes, count)| count < routes - 2 || count > 2 * (routes - 1))
        || comparisons[2] > 9 * comparisons[1]
    {
        return Err(format!("route parameter comparisons {comparisons:?}"));
    }
    Ok(())
}

fn measure(select: impl Fn(&codec::CodecSpec, &Cell<usize>) -> Vec<String>) -> [usize; 3] {
    let mut counts = [0; 3];
    for (i, (count, plan)) in tables().enumerate() {
        let plan = Plan::new(&plan);
        let spec = codec::CodecSpec::from_plan(&plan);
        let comparisons = Cell::new(0);
        let start = Instant::now();
        let selected = select(&spec, &comparisons);
        counts[i] = comparisons.get();
        println!(
            "{count} routes: {} comparisons in {:?}",
            counts[i],
            start.elapsed()
        );
        let mut expected = vec!["value1".into(), "shared".into()];
        expected.extend((2..count).map(|n| format!("value{n}")));
        assert_eq!(selected, expected);
        let prelude = super::url_prelude(&plan);
        let names = format!(
            "\"paramNames\":{}",
            serde_json::to_string(&expected).unwrap()
        );
        assert!(
            prelude.contains(&names),
            "parameter order for {count} routes"
        );
    }
    counts
}

#[test]
fn route_parameter_walk_is_linear() {
    law(measure(|spec, comparisons| {
        spec.param_names_by(|text| ParameterName { text, comparisons })
    }))
    .unwrap();
}

#[test]
fn seeded_quadratic_route_parameter_walk_is_refused() {
    let comparisons = measure(|spec, comparisons| {
        let mut seen = Vec::new();
        for param in spec.routes.iter().flat_map(|r| &r.path_params) {
            let name = ParameterName {
                text: &param.name,
                comparisons,
            };
            if !seen.contains(&name) {
                seen.push(name);
            }
        }
        seen.into_iter().map(|name| name.text.to_owned()).collect()
    });
    assert!(law(comparisons)
        .unwrap_err()
        .starts_with("route parameter comparisons"));
    assert!(comparisons[2] > 9 * comparisons[1], "{comparisons:?}");
}

#[derive(Debug)]
#[cfg(debug_assertions)]
struct Reading {
    visits: u64,
    launch_visits: usize,
    copied_route_rows: usize,
    router_metadata: usize,
    table_check_count: usize,
    location_checks: usize,
    location_validation_visits: usize,
    location_lookup_visits: usize,
    name_guard_evaluations: usize,
    name_guard_selections: usize,
    timer_guard_reads: usize,
    url_bytes: u64,
    url_writes: u64,
    max_single_write_bytes: u64,
    activation_bytes: u64,
    brotli_bytes: u64,
    published_bytes: u64,
    integrity_entries: usize,
    route_candidates: usize,
    shared_url: bool,
}

#[cfg(debug_assertions)]
fn index_law(routes: usize, visits: u64) -> Result<(), String> {
    let bound = 12 * routes as u64;
    ((12 * routes as u64 - 5..=bound).contains(&visits))
        .then_some(())
        .ok_or_else(|| format!("{routes} routes visited {visits} index nodes, limit {bound}"))
}

#[cfg(debug_assertions)]
fn launch_law(routes: usize, visits: usize) -> Result<(), String> {
    // At most three boots per document (head discovery, paint and activation).
    // The fixture's two-entry stack allows twenty indexed operations per boot,
    // including matching, validating the retained entries and reading route facts.
    // The once-built pattern and name indexes take at most four visits per route.
    let bound = 64 * routes;
    (visits <= bound)
        .then_some(())
        .ok_or_else(|| format!("{routes} routes used {visits} launch visits, limit {bound}"))
}

#[cfg(debug_assertions)]
fn route_copy_law(routes: usize, copies: usize) -> Result<(), String> {
    (copies == routes)
        .then_some(())
        .ok_or_else(|| format!("{routes} routes copied {copies} rows, expected one shared program"))
}

#[cfg(debug_assertions)]
fn timer_guard_law(
    entries: &[String],
    reads: &std::collections::BTreeMap<String, usize>,
) -> Result<(), String> {
    for entry in entries {
        let count = reads.get(entry).copied().unwrap_or_default();
        if count != 1 {
            return Err(format!(
                "{entry} evaluated its timer guard {count} times, expected 1"
            ));
        }
    }
    if entries.len() != reads.len() {
        return Err("A timer guard read belongs to an unexpected cold entry".into());
    }
    Ok(())
}

#[cfg(debug_assertions)]
fn one_routing_pass(routes: usize, operation: &str, count: usize) -> Result<(), String> {
    (count == 1)
        .then_some(())
        .ok_or_else(|| format!("{routes} routes recorded {count} {operation}, expected 1"))
}

#[cfg(debug_assertions)]
fn guard_law(routes: usize, work: &Reading) -> Result<(), String> {
    let bound = 16 * routes;
    if work.name_guard_evaluations > bound || work.name_guard_selections > bound {
        return Err(format!(
            "{routes} routes evaluated {} name guards and stored {} selections, limit {bound} each",
            work.name_guard_evaluations, work.name_guard_selections
        ));
    }
    Ok(())
}

// A shared publication's map names the URL module, the continuation, a template and
// a press loader. The repeated manifests of an unshared publication stay under a
// fixed count, so the entries of all documents grow with the routes.
#[cfg(debug_assertions)]
fn manifest_law(routes: usize, work: &Reading) -> Result<(), String> {
    let bound = 4 * routes + crate::regions::REPEATED_MANIFEST;
    (work.integrity_entries <= bound)
        .then_some(())
        .ok_or_else(|| {
            format!(
                "{routes} routes published {} integrity entries, limit {bound}",
                work.integrity_entries
            )
        })
}

// In a shared publication each emission visits the route guards its own route can emit
// at a site, and the other regions there: a template, a cold document and the
// continuation per route. An unshared publication writes every guard into each
// template, and its documents times routes stay under the share threshold.
#[cfg(debug_assertions)]
fn candidate_law(routes: usize, work: &Reading) -> Result<(), String> {
    let bound = 16 * routes;
    (!work.shared_url || work.route_candidates <= bound)
        .then_some(())
        .ok_or_else(|| {
            format!(
                "{routes} routes visited {} region candidates, limit {bound}",
                work.route_candidates
            )
        })
}

#[cfg(debug_assertions)]
fn timer_delivery_law(routes: usize, work: &Reading) -> Result<(), String> {
    // Runtime and manifest overhead, plus a document, its template, its
    // local clock, and one row's URL projection per declared route.
    let bound = 72_000 + 16_000 * routes as u64;
    (work.published_bytes <= bound)
        .then_some(())
        .ok_or_else(|| {
            format!(
                "{routes} timer routes delivered {} bytes, limit {bound}",
                work.published_bytes
            )
        })
}

fn url_write_law(routes: u64, writes: u64, largest: u64, total: u64) -> Result<(), String> {
    let limit = 4_096 + 96 * routes;
    if largest > limit {
        return Err(format!(
            "a URL prelude wrote {largest} bytes, limit {limit}"
        ));
    }
    if !(16 * routes..=writes * limit).contains(&total) {
        return Err(format!(
            "URL preludes wrote {total} bytes over {writes} writes"
        ));
    }
    Ok(())
}

#[cfg(debug_assertions)]
fn publish_walk(count: usize, distinct: bool, scan: bool, rebuild: Option<&str>) -> Reading {
    use crate::{
        build_for,
        census::{Census, PublicationWork},
        drawing, Build, ColdEntries,
    };
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    let out = temp.path().join("site");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Route walk","app":{"id":"dev.exact.route-walk","name":"Route walk"}}"#,
    )
    .unwrap();
    let mut source = String::from("routes nav\n  home \"/\" render=build\n");
    // A mixed table declares literal routes and one parameter route, the link target.
    let literal = rebuild == Some("literal routes") || rebuild == Some("shells share");
    for n in 1..count {
        if literal && n + 1 < count {
            writeln!(source, "  r{n} \"/r{n}\" render=build").unwrap();
        } else {
            writeln!(source, "  r{n} \"/r{n}/:value\" render=request").unwrap();
        }
    }
    // A head publishes discovered documents, which past 64 literal routes refuse.
    let head = if literal {
        ""
    } else {
        "      head title=\"Catalog\"\n"
    };
    let all_timers = matches!(rebuild, Some("all timers" | "inline timer tables"));
    let timer_guard = if all_timers {
        "true"
    } else {
        "top(nav).name == \"home\""
    };
    source.push_str(&format!(
        r#"component App
  state count = 0
  action follow(url: string)
    nav = go(nav, url)
  action increment
    count = count + 1
  task timer when {timer_guard}
    after(300, increment)
  view
    column navigationKey=top(nav).id.toString() navigate=follow
{head}      link href=path("home") testId="home"
        text "Home"
      if top(nav).name == "home"
        link href=path("r{}", "__exact_param") testId="open"
          text "Open"
      button press=increment
        text count.toString()
"#,
        count - 1
    ));
    if distinct {
        for n in 1..count {
            writeln!(
                source,
                "      if top(nav).name == \"r{n}\"\n        text \"Route {n}\""
            )
            .unwrap();
        }
    }
    std::fs::write(app.join("app.contract"), source).unwrap();
    let start = Instant::now();
    let mut census = Census::default();
    census.scan_route_patterns = scan;
    census.publication_work = std::rc::Rc::new(PublicationWork {
        rebuild_router: rebuild == Some("boot"),
        rebuild_evaluation_router: rebuild == Some("timer"),
        rebuild_location_table: rebuild == Some("href"),
        scan_name_guards: rebuild == Some("name guards"),
        scan_route_siblings: rebuild == Some("route siblings"),
        share_by_shells: rebuild == Some("shells share"),
        inline_timer_tables: rebuild == Some("inline timer tables"),
        routing: Some(Default::default()),
        ..Default::default()
    });
    let publication = build_for(
        &Build {
            app,
            out: out.clone(),
            development: false,
            fragment: None,
        },
        None,
        ColdEntries::Automatic,
        drawing::Transport::Worker,
        crate::Measure::ExactBrotli,
        &mut census,
    );
    let elapsed = start.elapsed();
    assert_eq!(publication.exit_code, 0, "{:?}", publication.findings);
    let routes: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(out.join("routes.json")).unwrap()).unwrap();
    // A literal route also redirects its percent-encoded spelling.
    let routes: Vec<_> = routes
        .into_iter()
        .filter(|row| row["redirect"].is_null())
        .collect();
    assert_eq!(routes.len(), count);
    let regions = &publication.result["regions"];
    let policies = regions["policies"].as_object().unwrap();
    assert_eq!(policies.len(), count);
    let templates = regions["templates"].as_object().unwrap();
    let unique = templates
        .values()
        .map(|value| value.as_str().unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(unique.len(), if distinct { count } else { 2 });
    let index = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(index.contains(&format!("href=\"/r{}/__exact_param\"", count - 1)));
    let mut integrity_entries = 0;
    for row in &routes {
        let file = row["document"].as_str().unwrap();
        assert!(policies.contains_key(file));
        let html = std::fs::read_to_string(out.join(file)).unwrap();
        assert!(literal || html.contains("<title>Catalog</title>"), "{file}");
        if all_timers {
            assert!(html.contains("const T=["), "timer absent from {file}");
            if count >= 64 && rebuild != Some("inline timer tables") && file != "index.html" {
                assert!(
                    html.contains("coldParams"),
                    "timer has no local opening in {file}"
                );
            }
        }
        if let Some((_, map)) = html.split_once("<script type=\"importmap\">") {
            let map: serde_json::Value =
                serde_json::from_str(map.split_once("</script>").unwrap().0).unwrap();
            let entries = map["integrity"].as_object().unwrap().len();
            // A shared map names the URL module, the continuation, a template and a press loader.
            assert!(
                regions["shared_url"].is_null() || entries <= 4,
                "{file}: {entries} integrity entries"
            );
            integrity_entries += entries;
        }
    }
    let work = &regions["publication_work"];
    let reads = census.publication_work.timer_guard_reads.borrow();
    let entries = census
        .route_cases
        .iter()
        .map(|(url, _)| url.clone())
        .collect::<Vec<_>>();
    if rebuild.is_none() {
        assert_eq!(entries.len(), count);
        timer_guard_law(&entries, &reads).unwrap();
    }
    let (router_metadata, table_check_count, launch_visits) =
        census.publication_work.routing.as_ref().unwrap().counts();
    let reading = Reading {
        visits: work["index_visits"].as_u64().unwrap(),
        launch_visits,
        copied_route_rows: census.publication_work.copied_route_rows.get(),
        router_metadata,
        table_check_count,
        location_checks: census.publication_work.location_checks.get(),
        location_validation_visits: census.publication_work.location_validation_visits.get(),
        location_lookup_visits: census.publication_work.location_lookup_visits.get(),
        name_guard_evaluations: census.publication_work.name_guard_evaluations.get(),
        name_guard_selections: census.publication_work.name_guard_selections.get(),
        timer_guard_reads: reads.values().sum(),
        url_bytes: work["url_bytes"].as_u64().unwrap(),
        url_writes: work["url_writes"].as_u64().unwrap(),
        max_single_write_bytes: work["max_single_write_bytes"].as_u64().unwrap(),
        activation_bytes: work["activation_bytes"].as_u64().unwrap(),
        brotli_bytes: publication.result["compression_work"]["bytes"]
            .as_u64()
            .unwrap(),
        published_bytes: publication.artifacts.iter().map(|file| file.bytes).sum(),
        integrity_entries,
        route_candidates: census.publication_work.route_candidates.get(),
        shared_url: regions["shared_url"].is_string(),
    };
    println!(
        "{count} routes (distinct={distinct}, scan={scan}, rebuild={rebuild:?}): {reading:?}, {} files in {elapsed:?}",
        publication.artifacts.len()
    );
    reading
}

#[test]
#[cfg(debug_assertions)]
#[ignore = "publishes the complete large-route fixtures and measures their work"]
fn route_publication_walk() {
    for distinct in [false, true] {
        let readings = SIZES.map(|count| {
            let work = publish_walk(count, distinct, false, None);
            index_law(count, work.visits).unwrap();
            launch_law(count, work.launch_visits).unwrap();
            route_copy_law(count, work.copied_route_rows).unwrap();
            one_routing_pass(count, "metadata constructions", work.router_metadata).unwrap();
            one_routing_pass(count, "table checks", work.table_check_count).unwrap();
            one_routing_pass(count, "typed location table checks", work.location_checks).unwrap();
            // Each route's overlap check reads one pair of stored lengths per literal
            // segment; distinct first segments leave the overlap index nothing to compare.
            assert!(
                (count..=3 * count).contains(&work.location_validation_visits),
                "{work:?}"
            );
            assert!(
                (count..=32 * count).contains(&work.location_lookup_visits),
                "{work:?}"
            );
            guard_law(count, &work).unwrap();
            manifest_law(count, &work).unwrap();
            candidate_law(count, &work).unwrap();
            assert_eq!(work.timer_guard_reads, count, "{work:?}");
            // Inline emission writes up to one prelude per draft, one for
            // the continuation and one cached across the cold documents.
            // Shared emission writes the shared module's prelude, can write
            // a helper for the literal entry, and writes the whole table once
            // for the documents whose links resolve at run time.
            let routes = count as u64;
            let writes = if count == SIZES[0] { routes + 2 } else { 3 };
            assert!((1..=writes).contains(&work.url_writes), "{work:?}");
            url_write_law(routes, writes, work.max_single_write_bytes, work.url_bytes).unwrap();
            assert!(work.activation_bytes >= 256 * routes, "{work:?}");
            work
        });
        for pair in readings.windows(2) {
            assert!(
                pair[1].published_bytes <= 9 * pair[0].published_bytes,
                "{readings:?}"
            );
            assert!(
                pair[1].brotli_bytes <= 9 * pair[0].brotli_bytes,
                "{readings:?}"
            );
        }
        let [_, small, large] = readings;
        assert!(
            large.url_bytes <= 9 * small.url_bytes,
            "{small:?} {large:?}"
        );
        if !distinct {
            assert!(
                large.activation_bytes <= 9 * small.activation_bytes,
                "{small:?} {large:?}"
            );
            assert!(
                large.brotli_bytes < large.published_bytes,
                "duplicate artifacts share a measurement"
            );
        }
    }
    for count in SIZES[1..].iter().copied() {
        let all_timers = publish_walk(count, true, false, Some("all timers"));
        timer_delivery_law(count, &all_timers).unwrap();
        guard_law(count, &all_timers).unwrap();
    }
    // Literal routes with their own views beside one parameter route repeat no
    // manifest either, and deliver a bounded document, template and row per route.
    for count in SIZES {
        let work = publish_walk(count, true, false, Some("literal routes"));
        manifest_law(count, &work).unwrap();
        candidate_law(count, &work).unwrap();
        let bound = 72_000 + 16_000 * count as u64;
        assert!(work.published_bytes <= bound, "{work:?}, limit {bound}");
    }
    let seed = publish_walk(128, true, false, Some("shells share"));
    let refusal = manifest_law(128, &seed)
        .expect_err("the walk accepted a manifest repeated in every literal document");
    println!("parameter-shell share seed refused: {refusal}");
    let seed = publish_walk(SIZES[1], true, false, Some("route siblings"));
    let refusal = candidate_law(SIZES[1], &seed)
        .expect_err("the walk accepted visiting every sibling route guard");
    println!("sibling guard scan seed refused: {refusal}");
    let seed = publish_walk(SIZES[1], true, false, Some("name guards"));
    let refusal =
        guard_law(SIZES[1], &seed).expect_err("the walk accepted scanning every name guard");
    println!("guard scan seed refused: {refusal}");
    let seed = publish_walk(SIZES[2], false, false, Some("inline timer tables"));
    let refusal = timer_delivery_law(SIZES[2], &seed)
        .expect_err("the walk accepted the whole table in each timer shell");
    println!("inline timer table seed refused: {refusal}");
    let count = SIZES[2];
    let seed = publish_walk(count, false, true, None);
    let refusal =
        index_law(count, seed.visits).expect_err("the publisher accepted the quadratic scan");
    assert!(seed.visits > (count * count / 2) as u64);
    one_routing_pass(count, "metadata constructions", seed.router_metadata).unwrap();
    println!("quadratic seed refused: {refusal}");

    for count in SIZES[..2].iter().copied() {
        let seed = publish_walk(count, false, false, Some("href"));
        assert!(seed.location_checks >= count, "{seed:?}");
        let refusal = one_routing_pass(count, "typed location table checks", seed.location_checks)
            .expect_err("the publisher accepted rechecking the typed location table on each link");
        println!("typed location reconstruction seed refused: {refusal}");
    }

    for count in SIZES {
        for operation in ["boot", "timer"] {
            let seed = publish_walk(count, false, false, Some(operation));
            index_law(count, seed.visits).unwrap();
            assert!(seed.router_metadata >= count, "{seed:?}");
            let refusal = one_routing_pass(count, "metadata constructions", seed.router_metadata)
                .expect_err("the publisher accepted rebuilding routing metadata per route");
            println!("router reconstruction seed refused: {refusal}");
            if operation == "boot" {
                assert!(seed.copied_route_rows >= count * count, "{seed:?}");
                let refusal = route_copy_law(count, seed.copied_route_rows)
                    .expect_err("the publisher accepted copying the program per route");
                println!("program copy seed refused: {refusal}");
                let refusal = one_routing_pass(count, "table checks", seed.table_check_count)
                    .expect_err("the publisher accepted rechecking the table on every boot");
                println!("table check seed refused: {refusal}");
            }
        }
    }
}

#[test]
fn seeded_oversized_url_write_fails_even_within_the_total_budget() {
    let compiled = exact_plan::Plan::default();
    for routes in [8, 64, 512] {
        let limit = 4_096 + 96 * routes;
        let record = |first, second| {
            let plan = Plan::new(&compiled);
            let mut emitted = emit_url_prelude(&plan, || "x".repeat(first));
            emitted.push_str(&emit_url_prelude(&plan, || "y".repeat(second)));
            assert_eq!(emitted.len(), limit + 2);
            let work = &plan.facts.publication_work;
            assert_eq!(work.url_writes.get(), 2);
            assert_eq!(work.url_bytes.get(), limit + 2);
            url_write_law(
                routes as u64,
                work.url_writes.get() as u64,
                work.max_single_write_bytes.get() as u64,
                work.url_bytes.get() as u64,
            )
        };
        record(limit, 2).unwrap();
        let refusal = record(limit + 1, 1).unwrap_err();
        assert!(refusal.starts_with("a URL prelude wrote"));
    }
}

#[test]
fn lowering_one_input_borrows_every_unmodified_handler() {
    let mut compiled = contract::compile(
        "component App\n  state count = 0\n  action tap\n    count = count + 1\n  view\n    button press=tap\n      text \"Tap\"\n",
    )
    .unwrap();
    compiled
        .handlers
        .resize(1_001, compiled.handlers[0].clone());
    compiled.handlers[0].event = exact_plan::EventKind::Input;
    let mut plan = Plan::new(&compiled);
    plan.facts.route_inputs.insert(0);
    assert_eq!(
        plan.handler(exact_plan::HandlersId(0)).event,
        exact_plan::EventKind::Press
    );
    assert_eq!(compiled.handlers[0].event, exact_plan::EventKind::Input);
    for (index, authored) in compiled.handlers.iter().enumerate().skip(1) {
        let emitted = plan.handler(exact_plan::HandlersId(index as u32));
        assert!(std::ptr::eq(emitted.as_ref(), authored));
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_launch_scan_and_duplicate_timer_reads_fail_the_walk() {
    let count = SIZES[2];
    let routes = (0..count)
        .map(|i| exact_route::Route {
            name: format!("r{i}"),
            pattern: if i == 0 {
                "/".into()
            } else {
                format!("/r{i}/:value")
            },
            parent: None,
            tab: false,
            notfound: false,
            allowed_values: None,
        })
        .collect();
    let work = std::sync::Arc::<exact_route::TableWork>::default();
    let table =
        exact_route::CheckedTable::observed(exact_route::Table { routes }, false, work.clone())
            .unwrap();
    for i in 0..count {
        let url = if i == 0 {
            "/".into()
        } else {
            format!("/r{i}/test")
        };
        let (router, refusal) = table.launch(&url, false);
        assert_eq!(refusal, None);
        assert_eq!(exact_route::top(&router).unwrap().url, url);
    }
    let (checks, visits) = work.counts();
    assert_eq!(checks, 1);
    assert_eq!(visits, count * (count + 1) / 2);
    let refusal = launch_law(count, visits).unwrap_err();
    assert!(refusal.contains("launch visits"));
    let entries = ["/".into(), "/r1/test".into()];
    let work = crate::census::PublicationWork::default();
    work.record_timer_guard("/");
    work.record_timer_guard("/");
    let reads = work.timer_guard_reads.borrow();
    assert_eq!(reads.values().sum::<usize>(), entries.len());
    assert_eq!(
        timer_guard_law(&entries, &reads).unwrap_err(),
        "/ evaluated its timer guard 2 times, expected 1"
    );
    println!("launch scan seed refused: {refusal}");
}
