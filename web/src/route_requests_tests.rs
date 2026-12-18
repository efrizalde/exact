use super::*;

#[test]
fn seeded_route_request_templates_refuse_missing_and_duplicate_hooks() {
    let template = include_str!("mutation.js");
    for anchor in [
        "/*request.factory*/",
        "/*request.encode*/",
        "/*request.transport*/",
        "/*request.startup*/",
        "/*request.grant*/",
        "/*request.send*/",
        "/*request.decode*/",
        "/*request.retire*/",
    ] {
        for seed in ["".to_owned(), anchor.repeat(2)] {
            assert!(wire_transport(
                &template.replacen(anchor, &seed, 1),
                true,
                Transport::default(),
                true,
                false,
            )
            .is_err());
        }
    }
    let template = include_str!("request-transport.js");
    for anchor in ["/*reply{*/", "/*keep-headers{*/", "/*}else{*/"] {
        for seed in ["".to_owned(), anchor.repeat(2)] {
            assert!(response_body(&template.replacen(anchor, &seed, 1), true, false).is_err());
        }
    }
    let template = include_str!("route-request-launch.js");
    for (marker, seed) in [
        ("/*work{*/", ""),
        ("/*work{*/", "/*work{*//*work{*/"),
        ("/*args{*/", ""),
        ("/*settle{*/", ""),
    ] {
        assert!(launch_template(&template.replacen(marker, seed, 1), true, true, true).is_err());
    }
}

fn gates_close_on_the_other_route(at: impl Fn(&Term, &str) -> Option<Value>) -> Result<(), String> {
    let source = include_str!("../tests/route-requests/route-gate.contract");
    let original = r#"route.name == "detail" && query != "mute""#;
    assert_eq!(source.matches(original).count(), 1);
    for gate in [original, r#"query != "mute" && route.name == "detail""#] {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("app.contract");
        std::fs::write(&app, source.replace(original, gate)).unwrap();
        let (plan, _) = contract::compile_path_mapped(&app).unwrap();
        let set = LaunchSet::<String>::derive(&plan);
        let [row] = &set.rows[..] else {
            panic!("{gate}: {set:?}")
        };
        let decided = [at(&row.gate, "archive"), at(&row.gate, "detail")];
        if decided != [Some(Value::Bool(false)), None] {
            return Err(format!("{gate}: {decided:?}"));
        }
    }
    Ok(())
}

#[test]
fn either_order_of_a_query_and_route_gate_is_closed_on_the_other_route() {
    gates_close_on_the_other_route(|t, name| at(t, name, &mut vec![])).unwrap();
    // Seed: a branch the URL does not decide forgets its condition in each way.
    let forgetful = |t: &Term, name: &str| match t {
        Term::If(c, a, b) if at(c, name, &mut vec![]).is_none() => {
            let (a, b) = (at(a, name, &mut vec![])?, at(b, name, &mut vec![])?);
            (a == b).then_some(a)
        }
        t => at(t, name, &mut vec![]),
    };
    assert!(gates_close_on_the_other_route(forgetful).is_err());
}

type Own = fn(&exact_route::Table, usize) -> Vec<u16>;

fn notes_detail_gate(own: Own) {
    let app = concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/notes/app.contract");
    let (plan, _) = contract::compile_path_mapped(std::path::Path::new(app)).unwrap();
    let set = LaunchSet::<String>::derive(&plan);
    let row = set
        .rows
        .iter()
        .find(|row| row.resource == "detail")
        .unwrap();
    let draft = Plan::new(&plan);
    let route = |find: &dyn Fn(&exact_plan::RoutesRow) -> bool| {
        own(
            draft.route_table(),
            plan.routes.iter().position(find).unwrap(),
        )
    };
    let decided = ["notes", "note"].map(|name| {
        let own = route(&|r| plan.str(r.name) == name);
        at(&on_route(&row.gate, &own), name, &mut vec![])
    });
    assert_eq!(decided, [Some(Value::Bool(false)), Some(Value::Bool(true))]);
    // `isOpen` without its route test is closed at `/`: that route binds no `id`, which the
    // router makes "" at every URL it matches there.
    let bare = match &row.gate {
        Term::If(_, open, _) => &**open,
        gate => panic!("{gate:?}"),
    };
    let own = route(&|r| plan.str(r.pattern) == "/");
    let closed = Some(Value::Bool(false));
    assert_eq!(at(&on_route(bare, &own), "notes", &mut vec![]), closed);
}

#[test]
fn a_document_whose_rows_never_open_publishes_no_launch_script() {
    let source = r#"routes nav:
  tab list "/":
    detail "/items/:id"
  tab other "/other"
type Reply = {
  value: string,
}
source item(id: string) -> Reply:
  url "https://requests.example/api/item/{id}"
component App:
  derive route = top(nav)
  resource answer = item(route.params.id) when route.params.id != "" as shape Reply else empty()
  action follow(url: string):
    nav = go(nav, url)
  action leave:
    nav = back(nav)
  view:
    main navigationKey=`${route.id}` navigate=follow:
      for tab in nav.tabs key=tab.name:
        for visit in tab.stack key=visit.id:
          column navigationKey=`${visit.id}`:
            if visit.name == "list":
              link href="/items/7" testId="item-link":
                text "Open detail"
            if visit.name == "detail":
              button press=leave testId="back":
                text "Back"
              text answer.value testId="answer"
"#;
    let (_temp, mut request) = crate::regressions_tests::fixture(source);
    for development in [false, true] {
        request.development = development;
        request.out = request
            .out
            .with_file_name(["release", "dev"][development as usize]);
        let result = crate::build(&request);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let mut launches = vec![];
        for file in walkdir(&request.out) {
            let html = std::fs::read_to_string(&file).unwrap();
            if let Some((_, script)) = html.split_once("<script data-exact-route-requests>") {
                launches.extend(
                    ["list", "detail", "other"]
                        .into_iter()
                        .filter(|name| script.contains(&format!("row.name!=={}", quote(name)))),
                );
            }
        }
        assert_eq!(launches, ["detail"], "development {development}");
    }
}

/// `route.params.id == route.params.slug` at `/items/:id`, where `slug` is unbound and so "":
/// the route's own `id` is never empty, so the comparison is false there.
#[test]
fn a_comparison_with_an_unbound_parameter_folds_on_the_route() {
    let gate = Term::Eq(Box::new(Term::Param(0)), Box::new(Term::Param(1)));
    let decided = [&[0][..], &[1], &[]].map(|own| decide(&gate, Some(own), "items").1);
    let closed = Some(Value::Bool(false));
    assert_eq!(decided, [closed.clone(), closed, Some(Value::Bool(true))]);
}

fn second_route_places(own: Own) {
    let route = |name: &str, pattern: &str, notfound| exact_route::Route {
        name: name.into(),
        pattern: pattern.into(),
        parent: None,
        tab: false,
        notfound,
        allowed_values: None,
    };
    let table = exact_route::Table {
        routes: vec![
            route("missing", "", true),
            route("pair", "/pair/:a/:b", false),
            route("swap", "/swap/:c/:a", false),
        ],
    };
    assert_eq!(own(&table, 2), [2, 0]);
}

#[test]
fn a_route_decides_a_test_of_its_own_path_parameter() {
    notes_detail_gate(own_params);
    second_route_places(own_params);
    // Seeds: every parameter of the table taken as the route's own; the route's parameters
    // placed in its own pattern's order rather than the table's.
    let every: Own = |_, _| (0..8).collect();
    assert!(std::panic::catch_unwind(|| notes_detail_gate(every)).is_err());
    let pattern: Own = |table, route| {
        let own = exact_route::Table {
            routes: vec![table.routes[route].clone()],
        };
        (0..own.param_names().len() as u16).collect()
    };
    assert!(std::panic::catch_unwind(|| second_route_places(pattern)).is_err());
}

fn an_or_gate_is_open_on_its_route(
    at: impl Fn(&Term, &str) -> Option<Value>,
) -> Result<(), String> {
    let source = include_str!("../tests/route-requests/route-gate.contract");
    let original = r#"route.name == "detail" && query != "mute""#;
    let mut published = 0;
    for gate in [
        r#"query == "a" || route.name == "detail""#,
        r#"route.name == "detail" || query == "a""#,
    ] {
        let source = source.replace(original, gate);
        let (temp, mut request) = crate::regressions_tests::fixture(&source);
        let (plan, _) = contract::compile_path_mapped(&request.app.join("app.contract")).unwrap();
        let set = LaunchSet::<String>::derive(&plan);
        let [row] = &set.rows[..] else {
            panic!("{gate}: {set:?}")
        };
        let decided = [at(&row.gate, "archive"), at(&row.gate, "detail")];
        if decided != [None, Some(Value::Bool(true))] {
            return Err(format!("{gate}: {decided:?}"));
        }
        // The published call at the detail route is unguarded, as the decided gate is.
        request.development = false;
        let result = crate::build(&request);
        assert_eq!(result.exit_code, 0, "{gate}: {:?}", result.findings);
        for file in walkdir(&request.out) {
            let html = std::fs::read_to_string(&file).unwrap();
            let Some((_, script)) = html.split_once("<script data-exact-route-requests>") else {
                continue;
            };
            if !script.contains(r#"row.name!=="detail""#) {
                continue;
            }
            let calls = script.split_once("for(const send of [").unwrap().1;
            let calls = calls.split_once("])send?.()").unwrap().0;
            assert!(
                calls.starts_with("start(") && !calls.contains('?'),
                "{gate}: {calls}"
            );
            published += 1;
        }
        drop(temp);
    }
    assert_eq!(published, 2, "one launch script per order");
    Ok(())
}

fn walkdir(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = vec![];
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(walkdir(&path));
        } else if path.extension().is_some_and(|e| e == "html") {
            files.push(path);
        }
    }
    files
}

#[test]
fn an_or_gate_holds_its_negated_condition_in_its_other_way() {
    an_or_gate_is_open_on_its_route(|t, name| at(t, name, &mut vec![])).unwrap();
    // Seed: a branch holds its condition as written, and not what its negation implies.
    let literal = |t: &Term, name: &str| match t {
        Term::If(c, a, b) if at(c, name, &mut vec![]).is_none() => {
            let a = at(a, name, &mut vec![(&**c, true)])?;
            (Some(&a) == at(b, name, &mut vec![(&**c, false)]).as_ref()).then_some(a)
        }
        t => at(t, name, &mut vec![]),
    };
    assert!(an_or_gate_is_open_on_its_route(literal).is_err());
}

#[test]
#[ignore = "Publishes both modes and both request entry paths around the cold selection boundary"]
fn cold_transport_selection_agrees_across_publication_modes_at_the_boundary() {
    const SOURCE: &str = include_str!("../../apps/web-fixture/delivery-turn/startup/app.contract");
    let split = SOURCE
        .find("            if visit.name == \"other\" && marks != 0:\n")
        .unwrap();
    let (shell, panels) = SOURCE.split_at(split);
    let sections: Vec<_> = panels.split_inclusive(" : `Marked ${marks}`)\n").collect();
    assert_eq!(sections.len(), 128);
    for (count, size, expected) in [(62, 1193, false), (63, 1211, true)] {
        let source = format!("{shell}{}", sections[..count].concat());
        let (_temp, mut request) = crate::regressions_tests::fixture(&source);
        let (plan, _) = contract::compile_path_mapped(&request.app.join("app.contract")).unwrap();
        assert_eq!(
            plan.nodes.len() + plan.bindings.len() + plan.regions.len() + plan.arms.len(),
            size
        );
        let selected = [false, true].map(|development| {
            request.development = development;
            request.out = request
                .out
                .with_file_name(if development { "dev" } else { "release" });
            let result = crate::build(&request);
            assert_eq!(result.exit_code, 0, "{development}: {:?}", result.findings);
            ["index.html", "routes/1.html", "other/index.html"].map(|file| {
                const STARTUP: &str = "function startupBoundary(activate)";
                let html = std::fs::read_to_string(request.out.join(file)).unwrap();
                let mut count = html.matches(STARTUP).count();
                for tag in html.split("<script defer src=\"/").skip(1) {
                    let (path, attributes) = tag.split_once('"').unwrap();
                    let script = std::fs::read_to_string(request.out.join(path)).unwrap();
                    let digest = crate::chunk_api::inline_digest(script.as_bytes());
                    assert!(attributes.starts_with(&format!(" integrity=\"sha256-{digest}\"")));
                    count += script.matches(STARTUP).count();
                }
                assert!(count <= 1, "{file} installs {count} startup boundaries");
                count == 1
            })
        });
        eprintln!("{count} panels, {size} rows: {selected:?}");
        assert_eq!(
            selected,
            [[expected, expected, false]; 2],
            "{size} authored view rows"
        );
    }
}

#[test]
fn cold_split_keyed_and_typed_param_sources_emit_launch_sets() {
    // 1. Cold split region (`plan.facts.cold_region.is_some()`): launch set still emits.
    let cold_source = r#"routes nav:
  tab list "/":
    detail "/items/:id" render=request
  tab other "/other"
type Reply = {
  value: string,
}
source item(id: string) -> Reply:
  url "https://requests.example/api/item/{id}"
component App:
  derive route = top(nav)
  resource answer = item(route.params.id) when route.name == "detail" as shape Reply else empty()
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${route.id}` navigate=follow:
      for tab in nav.tabs key=tab.name:
        for visit in tab.stack key=visit.id:
          column navigationKey=`${visit.id}`:
            if visit.name == "list":
              link href="/items/7":
                text "Open"
            if visit.name == "detail":
              text answer.value
"#;
    let compiled = contract::compile(cold_source).unwrap();
    let mut plan = Plan::new(&compiled);
    plan.facts.cold_region = Some(crate::plan::ColdRegion {
        prelude: String::new(),
        module_url: false,
        has_url: true,
        slots: Vec::new(),
    });
    let runner = crate::projection::boot(exact_plan::Plan::clone(&compiled), "/items/7").unwrap();
    let set = LaunchSet::<String>::derive(&plan);
    let launched = document(&plan, &runner, &set, false).unwrap();
    assert!(
        launched.html.contains("<script data-exact-route-requests>")
            && launched.html.contains("start(0,0,[routeTop()[4][0]])"),
        "cold split region must emit launch script: {}",
        launched.html
    );

    // 2. Plan with keyed (`each`) source alongside root resource: root resource launches early
    //    and wire_transport resolves the declared family index for keyed resource promotion.
    let keyed_source = r#"routes nav:
  tab list "/":
    detail "/items/:id" render=request
  tab other "/other"
type Reply = {
  value: string,
}
source item(id: string) -> Reply:
  url "https://requests.example/api/item/{id}"
source tag(name: string) -> Reply:
  url "https://requests.example/api/tag/{name}"
component App:
  state tagKeys = ["a", "b"]
  derive route = top(nav)
  resource answer = item(route.params.id) when route.name == "detail" as shape Reply else empty()
  resource tags = tag(k) for k in tagKeys as shape Reply
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${route.id}` navigate=follow:
      for tab in nav.tabs key=tab.name:
        for visit in tab.stack key=visit.id:
          column navigationKey=`${visit.id}`:
            if visit.name == "detail":
              text answer.value
"#;
    let compiled_keyed = contract::compile(keyed_source).unwrap();
    let plan_keyed = Plan::new(&compiled_keyed);
    assert!(sources::keyed(&plan_keyed));
    let runner_keyed =
        crate::projection::boot(exact_plan::Plan::clone(&compiled_keyed), "/items/9").unwrap();
    let set_keyed = LaunchSet::<String>::derive(&plan_keyed);
    let launched_keyed = document(&plan_keyed, &runner_keyed, &set_keyed, false).unwrap();
    assert!(
        launched_keyed
            .html
            .contains("<script data-exact-route-requests>")
            && launched_keyed
                .html
                .contains("start(0,0,[routeTop()[4][0]])"),
        "keyed source plan must still launch root resource: {}",
        launched_keyed.html
    );
    for mutations in [false, true] {
        let wired = wire_transport(
            include_str!("mutation.js"),
            true,
            Transport {
                keyed: true,
                mutations,
                ..Default::default()
            },
            true,
            false,
        )
        .unwrap();
        assert!(
            wired.contains("resources[e.resource]?.family??e.resource"),
            "keyed transport must promote via declared family index"
        );
        assert_eq!(wired.contains("sourceNames[entry.source]"), mutations);
        assert_eq!(wired.contains("origins[entry.source]"), mutations);
    }

    // 3. Typed `SafeUint`/`SafeInt`/`Number` and `Bool` source parameters emit launch scripts
    //    with type-matching coercions (`Number(...)` / `(...)==='true'`).
    let typed_source = r#"routes nav:
  tab list "/":
    detail "/items/:id" render=request
  tab other "/other"
type Reply = {
  value: string,
}
source item(id: number, active: bool) -> Reply:
  url "https://requests.example/api/item/{id}?active={active}"
component App:
  derive route = top(nav)
  resource answer = item(42, true) when route.name == "detail" as shape Reply else empty()
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${route.id}` navigate=follow:
      for tab in nav.tabs key=tab.name:
        for visit in tab.stack key=visit.id:
          column navigationKey=`${visit.id}`:
            if visit.name == "detail":
              text answer.value
"#;
    let compiled_typed = contract::compile(typed_source).unwrap();
    let plan_typed = Plan::new(&compiled_typed);
    let runner_typed =
        crate::projection::boot(exact_plan::Plan::clone(&compiled_typed), "/items/42").unwrap();
    let set_typed = LaunchSet::<String>::derive(&plan_typed);
    let launched_typed = document(&plan_typed, &runner_typed, &set_typed, false).unwrap();
    assert!(
        launched_typed
            .html
            .contains("<script data-exact-route-requests>")
            && launched_typed.html.contains("start(0,0,[42,true])"),
        "typed number/bool source params must emit launch script: {}",
        launched_typed.html
    );
    assert_eq!(
        js_for_kind(&Term::Param(0), TypeKind::Number),
        "Number(routeTop()[4][0])"
    );
    assert_eq!(
        js_for_kind(&Term::Param(1), TypeKind::Bool),
        "(routeTop()[4][1])==='true'"
    );
    assert_eq!(
        js_for_kind(&Term::Param(2), TypeKind::String),
        "routeTop()[4][2]"
    );
}

#[test]
fn seeded_route_requests_refuses_non_scalar_source_param_while_admitting_scalar_kinds() {
    let source = r#"routes nav:
  tab list "/":
    detail "/items/:id" render=request
  tab other "/other"
type Reply = {
  value: string,
}
source item(id: number, active: bool) -> Reply:
  url "https://requests.example/api/item/{id}?active={active}"
component App:
  derive route = top(nav)
  resource answer = item(7, false) when route.name == "detail" as shape Reply else empty()
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${route.id}` navigate=follow:
      for tab in nav.tabs key=tab.name:
        for visit in tab.stack key=visit.id:
          column navigationKey=`${visit.id}`:
            if visit.name == "detail":
              text answer.value
"#;
    let compiled = contract::compile(source).unwrap();
    let runner = crate::projection::boot(exact_plan::Plan::clone(&compiled), "/items/7").unwrap();
    let set = LaunchSet::<String>::derive(&compiled);
    assert!(
        !document(&Plan::new(&compiled), &runner, &set, false)
            .unwrap()
            .html
            .is_empty(),
        "scalar number + bool source params must emit launch set"
    );

    // Seed: point the first source parameter's type at a non-scalar List type and confirm bailout.
    let mut mutated = exact_plan::Plan::clone(&compiled);
    let list_ty_idx = mutated.types.len() as u32;
    let elem_ty = mutated.source_params[mutated.sources[0].params.start as usize].ty;
    mutated.types.push(exact_plan::TypesRow {
        name: exact_plan::StrId(0),
        kind: TypeKind::List,
        elem: Some(elem_ty),
        fields: Default::default(),
    });
    let param_idx = mutated.sources[0].params.start as usize;
    mutated.source_params[param_idx].ty = exact_plan::TypesId(list_ty_idx);
    let plan_mutated = Plan::new(&mutated);
    let launched = document(&plan_mutated, &runner, &set, false).unwrap();
    assert!(
        launched.html.is_empty(),
        "seeded non-scalar source parameter must still bail out: {}",
        launched.html
    );
}

#[test]
fn apps_shop_emits_web_launch_script_and_preconnect_while_hello_emits_zero() {
    let shop = concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/shop/app.contract");
    let (compiled, _) = contract::compile_path_mapped(std::path::Path::new(shop)).unwrap();
    let runner = crate::projection::boot(exact_plan::Plan::clone(&compiled), "/").unwrap();
    let set = LaunchSet::<String>::derive(&compiled);
    let launched = document(&Plan::new(&compiled), &runner, &set, false).unwrap();
    assert!(
        launched.html.contains("data-exact-route-requests")
            && launched.html.contains("https://shop.example/api")
            && launched.html.contains("$headers")
            && launched.html.contains("start("),
        "apps/shop must emit an inline launch script for shopApi.home: {}",
        launched.html
    );
    assert_eq!(
        launched.preconnect, r#"<link rel="preconnect" href="https://shop.example" crossorigin>"#,
        "apps/shop must emit origin preconnect hint"
    );

    // P9 zero-cost check: hello emits zero launch script and zero preconnect links.
    let hello = concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/hello/app.contract");
    let (hello_plan, _) = contract::compile_path_mapped(std::path::Path::new(hello)).unwrap();
    let hello_runner = crate::projection::boot(exact_plan::Plan::clone(&hello_plan), "/").unwrap();
    let hello_set = LaunchSet::<String>::derive(&hello_plan);
    let hello_launch = document(&Plan::new(&hello_plan), &hello_runner, &hello_set, false).unwrap();
    assert!(hello_launch.html.is_empty());
    assert!(hello_launch.preconnect.is_empty());
}

#[test]
fn launch_queries_use_the_same_decoder_as_route_reads() {
    assert_eq!(
        js(&Term::Query("token".into())),
        crate::routes::query_param("routeTop()", "\"token\"")
    );
}
