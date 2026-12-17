use super::*;

#[test]
fn seeded_final_continuation_checks_omitted_identifiers() {
    let definition = "const view=()=>[]";
    for (snippet, helper) in [
        ("deliver?.();", Some("deliver")),
        ("const f=deliver;f();", Some("deliver")),
        ("const f=`before${deliver}after`;", Some("deliver")),
        ("routeGates();", Some("routeGates")),
        ("release();", Some("release")),
        ("schedule();", Some("schedule")),
        ("send();", Some("send")),
        ("/* deliver(); */ // routeGates();\n", None),
        ("const text='deliver(';const re=/deliver/;", None),
        ("const f=carried.deliver;const g=carried?.deliver;", None),
        ("function routePop(){const release=()=>{};release();}", None),
        (
            "function routePop(){const release=()=>{};release();}release();",
            Some("release"),
        ),
    ] {
        let start = crate::expr::SCRIPT_START.len();
        let script = format!(
            "{}{definition};{snippet}{}",
            crate::expr::SCRIPT_START,
            "function commitView(){patch(r,prepared);routeCommit();}})();</script>"
        );
        let document = Document {
            cold: Default::default(),
            rebind_controls: false,
            shape_bytes: 0,
            activation: 0..script.len(),
            view: start + "const view=".len()..start + definition.len(),
            edits: Vec::new(),
            sites: BTreeMap::new(),
            covered: false,
            pattern_shell: false,
            deferred_href: false,
            draft: None,
            own_selection: false,
            early_controls: false,
        };
        let result = continuation(
            &script,
            &document,
            definition,
            "",
            Handoff {
                literal_build: false,
                redirects: false,
                timers: false,
                covering: false,
                keep_covering: false,
                ..Default::default()
            },
            true,
        );
        if let Some(helper) = helper {
            let diagnostic = result.expect_err(snippet);
            assert!(
                diagnostic.contains(&format!("omitted {helper};")),
                "{diagnostic}"
            );
            println!("final continuation refuses {snippet}");
        } else {
            assert!(result.is_ok(), "{snippet}: {result:?}");
        }
    }
}

#[test]
fn seeded_continuation_template_refuses_missing_or_duplicate_points() {
    let point = "routeInput(destination,owner);";
    assert!(Edit::template(0, point, point, "elsewhere();").is_ok());
    for seed in [String::new(), point.repeat(2)] {
        let error = Edit::template(0, &seed, point, "elsewhere();")
            .err()
            .unwrap();
        assert!(error.contains(point));
    }
}

#[test]
fn seeded_region_loader_refuses_missing_and_duplicate_hooks() {
    for (press, single) in [(false, false), (true, false), (true, true)] {
        for (redirects, integrity) in [(false, false), (true, false), (false, true), (true, true)] {
            let template = if press { PRESS_LOADER } else { LOADER };
            let single = single && !redirects;
            let source = loader_template(template, true, press, single, redirects, integrity);
            let author_text = "/*region.kernel*//*region.data*//*region.redirects*//*region.hints*//*region.source*/";
            let source_row = (press && !single).then_some("0");
            assert!(loader_from(
                &source,
                "/kernel.js",
                author_text,
                "",
                source_row,
                redirects
            )
            .unwrap()
            .contains(author_text));
            for marker in ["/*region.kernel*/", "/*region.data*/"]
                .into_iter()
                .chain(source_row.map(|_| "/*region.source*/"))
                .chain(
                    redirects
                        .then_some(["/*region.redirects*/", "/*region.hints*/"])
                        .into_iter()
                        .flatten(),
                )
            {
                for value in [String::new(), marker.repeat(2)] {
                    assert!(loader_from(
                        &source.replace(marker, &value),
                        "/kernel.js",
                        "",
                        "",
                        source_row,
                        redirects
                    )
                    .is_err());
                }
            }
        }
    }
}

// A sparse route selection takes the false arm of a route-name guard it leaves out, but a
// baked app-data guard beside it must not drop the sites under that guard from the plan:
// the cold bridge indexes the continuation's slots by the plan's reached slots.
#[test]
fn sparse_route_selection_keeps_continuation_slots_beside_a_baked_guard() {
    let source = r#"routes nav:
  home "/" render=build
  detail "/detail" render=request

type GuardAnswers = {
  available: bool,
}

component App:
  resource guards = arrangementSupport() as shape GuardAnswers
  state count = 0
  state label = "Home"
  view:
    main:
      if guards.available:
        text "Available"
      if top(nav).name == "detail":
        text count.toString()
      else:
        text label
"#;
    let mut builder =
        exact_plan::builder::PlanBuilder::from_plan(contract::compile(source).unwrap());
    builder.set_resource_initial(
        exact_plan::ResourcesId(0),
        &Value::record(vec![Value::Bool(true)]),
    );
    builder.set_resource_initial_args(exact_plan::ResourcesId(0), &[]);
    let guards = crate::baked_arms::mark(&mut builder, &[true]);
    assert_eq!(guards.len(), 1);
    let mut compiled = builder.finish().unwrap();
    for (region, subject) in guards {
        compiled.regions[region].subject = subject;
    }
    let plan = Plan::new(&compiled);
    assert_eq!(plan.baked_arms().len(), 1);
    let guard = plan
        .regions
        .iter()
        .position(|region| direct_name_guard(&plan, region.subject) == Some("detail"))
        .unwrap() as u32;
    let mut selected = plan.selection();
    selected.facts.route_arms = Some(BTreeMap::from([(SPARSE_NAME_GUARDS, 0)]));
    assert_eq!(selected.route_arm(guard), Some(1));
    let count = compiled
        .slots
        .iter()
        .position(|slot| compiled.str(slot.name) == "count")
        .unwrap() as u32;
    assert!(resource::slots(&plan).contains(&count));
    assert_eq!(resource::slots(&selected), resource::slots(&plan));
    // The selection still settles the route's arms: the detail arm is not included.
    let region = plan.region(exact_plan::RegionsId(guard));
    let [detail, home] = [0, 1].map(|n| region.arms.iter().nth(n).unwrap());
    assert!(!included(&selected, None, Some(detail)));
    assert!(included(&selected, None, Some(home)));
}

#[test]
fn browser_only_pane_guard_leaves_native_and_other_viewport_facts_live() {
    let source = r#"type Facts = { prefersReducedMotion: bool, arrangementAvailable: bool }
component App:
  resource viewport = exactViewport() as shape Facts
  derive panes = viewport.arrangementAvailable
  view:
    main:
      if panes:
        text "Arrangement"
      else:
        text "Authored"
      if viewport.prefersReducedMotion:
        text "Still"
"#;
    for (guard, count) in [
        ("viewport.arrangementAvailable", 1),
        ("viewport.prefersReducedMotion", 0),
        ("!viewport.arrangementAvailable", 0),
    ] {
        let compiled =
            contract::compile(&source.replace("viewport.arrangementAvailable", guard)).unwrap();
        let plan = Plan::new(&compiled);
        let arms = plan.baked_arms();
        assert_eq!(arms.len(), count, "{guard}");
        for (&region, &choice) in arms {
            assert_eq!(choice, 1);
            let region = compiled.region(region);
            for arm in region.arms.iter() {
                assert!(!crate::rust_snapshot::excludes_arm(&compiled, arm));
            }
        }
    }
}
