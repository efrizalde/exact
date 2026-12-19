use super::*;

#[derive(Clone, Copy)]
pub(super) enum Seed {
    None,
    AddCallback,
    BoundReply,
    Rescan,
    UnscopedThird,
    ReformatNames,
    OmitRenderRows,
}

const LITERAL: &str =
    include_str!("../../../cli/tests/fixtures/termination/literal-over-bound.contract");
const REPLY: &str =
    include_str!("../../../../diag/fixtures/lower-termination-bound/input/app.contract");
const WITHIN: &str =
    include_str!("../../../../diag/fixtures/lower-termination-bound/within/app.contract");

fn compile(source: &str) -> Plan {
    let file = contract_syntax::parse(source).unwrap();
    let checked = contract_types::check(&file, crate::tags::style).unwrap();
    let analysis = contract_analyze::check(&checked).unwrap();
    crate::lower(&checked, &analysis, None).unwrap()
}

fn accepts(seed: Seed) -> Result<(), String> {
    for (source, expected) in [
        (LITERAL, Bound::AtMost(132_612)),
        (REPLY, Bound::FromInput(Input::Reply(ResourcesId(0)))),
        (WITHIN, Bound::AtMost(12)),
    ] {
        let plan = compile(source);
        let mut pass = Pass::new(&plan);
        pass.seed = seed;
        let (sites, _) = pass.run();
        let estimate = sites
            .iter()
            .find(|e| e.site == Site::Action(ActionsId(0)))
            .unwrap();
        if estimate.steps != expected {
            return Err(format!("expected {expected:?}, got {:?}", estimate.steps));
        }
    }
    Ok(())
}

#[test]
fn seeded_callback_addition_and_assumed_reply_limit_fail_the_same_plan_check() {
    accepts(Seed::None).unwrap();
    let addition = accepts(Seed::AddCallback).unwrap_err();
    let reply = accepts(Seed::BoundReply).unwrap_err();
    assert_eq!(addition, "expected AtMost(132612), got AtMost(1030)");
    assert_eq!(
        reply,
        "expected FromInput(Reply(ResourcesId(0))), got AtMost(4)"
    );
    println!("addition seed refused {addition}");
    println!("reply seed refused {reply}");
}

const WORK_PER_BYTE: usize = 2048;

fn work_size(n: usize, uses: u32) -> (Plan, u64) {
    use exact_kernel_style::{NodeType, PropId};
    use exact_plan::{asm::Asm, builder::PlanBuilder, BindingKind, BindingsRow, Opcode, Stdlib};

    let mut builder = PlanBuilder::new(0, 1);
    let mut body = Asm::new();
    for _ in 0..n {
        body.number(2.0).call(Stdlib::Range).simple(Opcode::Pop);
    }
    body.str(builder.str("done"));
    let expr = builder.code(body);
    let root = builder.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    for order in 0..uses {
        builder.node(
            NodeType::Text as u8,
            Some(root),
            None,
            order,
            &[BindingsRow {
                kind: BindingKind::Prop,
                id: PropId::Text as u16,
                expr,
                written: true,
            }],
            &[],
            None,
        );
    }
    (builder.finish().unwrap(), 2 * n as u64)
}

fn counted(plan: &Plan, expected: u64, uses: usize, seed: Seed) -> Result<(usize, usize), String> {
    let start = std::time::Instant::now();
    let mut pass = Pass::new(plan);
    pass.seed = seed;
    let (sites, work) = pass.run();
    let work = work.total;
    let time = start.elapsed();
    let accepted = sites
        .iter()
        .filter(|s| matches!(s.site, Site::RenderNode(_)) && s.steps == Bound::AtMost(expected))
        .count();
    assert_eq!(accepted, uses, "every generated binding was accepted");
    let bytes = plan.encode().len();
    let limit = WORK_PER_BYTE * bytes + 64;
    println!("{bytes} bytes, {accepted} admitted bindings, {work} visits, {time:?}");
    if work > limit {
        return Err(format!("{work} visits exceed the limit of {limit}"));
    }
    Ok((bytes, work))
}

#[test]
fn work_is_linear_in_admitted_plan_size_and_shared_code_is_only_counted_once() {
    let mut sizes = Vec::new();
    for n in [8, 384, 5632] {
        let (plan, max) = work_size(n, 1);
        sizes.push(counted(&plan, max, 1, Seed::None).unwrap());
    }
    assert!(
        sizes.windows(2).all(|pair| pair[1].0 >= 8 * pair[0].0),
        "{sizes:?}"
    );
    assert!(
        sizes
            .windows(2)
            .all(|pair| { pair[1].1 - pair[0].1 <= 2 * (pair[1].0 - pair[0].0) }),
        "{sizes:?}"
    );
    let (plan, max) = work_size(2048, 1);
    let reason = counted(&plan, max, 1, Seed::Rescan).unwrap_err();
    assert!(reason.contains("visits exceed the limit"), "{reason}");
    println!("rescan seed refused {reason}");

    let (plan, max) = work_size(512, 128);
    let (bytes, visits) = counted(&plan, max, 128, Seed::None).unwrap();
    assert!(
        visits <= 4 * bytes,
        "{visits} visits for {bytes} bytes of shared plan"
    );
}

fn scoped_readings(references: usize, seed: Seed) -> Result<(usize, usize), String> {
    use exact_kernel_style::PropId;
    use exact_plan::BindingKind;

    let mut source = String::from("component App\n  view\n    column\n");
    for _ in 0..references {
        source.push_str(
            "      for row in [[1, 2]] key=row.length\n        text row.map(n => n).join(\",\")\n",
        );
    }
    let plan = compile(&source);
    let bodies: Vec<_> = plan
        .bindings
        .iter()
        .filter(|b| b.kind == BindingKind::Prop && b.id == PropId::Text as u16)
        .map(|b| b.expr)
        .collect();
    assert_eq!(bodies.len(), references);
    assert!(bodies.iter().all(|body| *body == bodies[0]));
    let mut pass = Pass::new(&plan);
    pass.seed = seed;
    let start = std::time::Instant::now();
    let (sites, work) = pass.run();
    let work = work.total;
    let time = start.elapsed();
    let mut checked = 0;
    for site in sites {
        if matches!(site.site, Site::RenderNode(_)) && site.steps != Bound::AtMost(0) {
            checked += 1;
            if site.steps != Bound::AtMost(4) {
                return Err(format!(
                    "scope {checked} expected AtMost(4), got {:?}",
                    site.steps
                ));
            }
        }
    }
    assert_eq!(checked, references, "every generated binding was admitted");
    let bytes = plan.encode().len();
    let repeated_bytes = (references - 1) * bodies[0].len as usize;
    // The row key also reads its own frame and is interned across the same scopes.
    let repeated_keys: usize = plan
        .regions
        .iter()
        .skip(1)
        .map(|r| r.key.len as usize)
        .sum();
    let frames = references;
    let limit = WORK_PER_BYTE * (bytes + repeated_bytes + repeated_keys) + 4 * frames + 64;
    assert!(work <= limit, "{work} visits exceed {limit}");
    println!("{bytes} plan bytes, {} repeated code bytes, {checked} admitted distinct scopes, {work} visits, {time:?}", repeated_bytes + repeated_keys);
    Ok((bytes, work))
}

#[test]
fn every_shared_context_is_read_and_the_scope_elision_seed_is_refused() {
    let readings: Vec<_> = [3, 24, 192]
        .into_iter()
        .map(|n| scoped_readings(n, Seed::None).unwrap())
        .collect();
    assert!(readings[2].0 >= 8 * readings[0].0, "{readings:?}");
    assert!(readings[2].1 <= 10 * readings[1].1, "{readings:?}");
    let refusal = scoped_readings(3, Seed::UnscopedThird).unwrap_err();
    assert_eq!(
        refusal,
        "scope 3 expected AtMost(4), got FromInput(Row(None))"
    );
    println!("scope elision seed refused: {refusal}");
}

fn formatting_work(n: usize, seed: Seed) -> Result<(usize, usize), String> {
    use exact_kernel_style::{NodeType, PropId};
    use exact_plan::{builder::PlanBuilder, BindingKind, NodesId};

    let mut source = String::from(
        "source readA() as shape string\n  url \"https://bounds.example/a\"\n\
         source readB() as shape string\n  url \"https://bounds.example/b\"\n\
         component App\n  resource a = readA() as shape string\n  resource b = readB() as shape string\n  view\n    column\n",
    );
    let tail = ", a".repeat(n - 2);
    source.push_str(&format!(
        "      text [a, b{tail}].map(word => word.split(\"\").length).join(\",\")\n",
    ));
    let plan = compile(&source);
    let binding = plan
        .bindings
        .iter()
        .find(|b| b.kind == BindingKind::Prop && b.id == PropId::Text as u16)
        .unwrap();
    let mut builder = PlanBuilder::from_plan(plan);
    for order in 1..n as u32 {
        builder.node(
            NodeType::Text as u8,
            Some(NodesId(0)),
            None,
            order,
            &[binding],
            &[],
            None,
        );
    }
    let plan = builder.finish().unwrap();
    let mut bodies = plan
        .bindings
        .iter()
        .filter(|b| b.kind == BindingKind::Prop && b.id == PropId::Text as u16)
        .map(|b| b.expr);
    let first = bodies.next().unwrap();
    assert_eq!(bodies.filter(|body| *body == first).count(), n - 1);

    let start = std::time::Instant::now();
    let (sites, mut visits) = Pass::new(&plan).run();
    let analysis = visits.total;
    let mut warnings = Vec::new();
    warnings::format_for(
        &plan,
        (None, None),
        sites,
        false,
        |_, warning| warnings.push(warning),
        &mut visits,
        seed,
    );
    let time = start.elapsed();
    assert_eq!(warnings.len(), n, "all generated bindings have a warning");
    assert!(warnings.iter().all(|warning| {
        warning.message.contains("The reply to `a`") && warning.message.contains("The reply to `b`")
    }));
    let output: usize = warnings.iter().map(|warning| warning.message.len()).sum();
    let formatting = visits.total - analysis;
    let limit = output + 8 * n + 16 * warnings.len() + 64;
    println!("{n} shared bindings, {} bytes, {analysis} analysis visits, {formatting} formatting visits including {output} output bytes, {time:?}", plan.encode().len());
    if formatting > limit {
        return Err(format!("{formatting} formatting visits exceed {limit}"));
    }
    Ok((plan.encode().len(), formatting - output))
}

#[test]
fn shared_warning_names_are_recovered_once_within_the_visit_budget() {
    let readings: Vec<_> = [16, 128, 1024]
        .into_iter()
        .map(|n| formatting_work(n, Seed::None).unwrap())
        .collect();
    assert!(readings[2].0 >= 8 * readings[0].0, "{readings:?}");
    assert!(readings[2].1 <= 8 * readings[1].1, "{readings:?}");
    let refusal = formatting_work(128, Seed::ReformatNames).unwrap_err();
    assert!(refusal.contains("formatting visits exceed"), "{refusal}");
    println!("reformatting seed refused: {refusal}");
}

#[test]
fn plan_tables_require_a_decision_for_new_input_surfaces() {
    let format: serde_json::Value =
        serde_json::from_str(include_str!("../../../../plan/tables/format.json")).unwrap();
    let mut rows = std::collections::BTreeMap::new();
    for (table, fields) in std::iter::once(("header", &format["header"])).chain(
        format["tables"]
            .as_array()
            .unwrap()
            .iter()
            .map(|table| (table["name"].as_str().unwrap(), &table["fields"])),
    ) {
        let fields = fields
            .as_array()
            .unwrap()
            .iter()
            .map(|field| field["name"].as_str().unwrap())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(rows.insert(table, fields).is_none(), "{table}");
    }
    let classified = [
        // Admission and delivery.
        ("resource_pages", "resource cursor_ty query_key_expr next_expr max_pages"),
        ("resources", "name source args context ty initial initial_args reader placeholder placeholder_value each transient keep gate"),
        ("mutations", "name slot ty refreshes then mode"),
        ("mutation_failures", "mutation action"),
        ("sources", "name params ty"),
        ("modules", "source extension package declared send live request sync substitute"),
        ("fetch_parts", "name value"),
        ("fetches", "source method url origin params headers body document pointer"),
        ("module_events", "extension package declared action raised hold budget"),
        ("tools", "name consequence additive idempotent closed description action returns fails available face"),
        ("source_params", "ty"),
        ("params", "name ty"),
        ("timers", "change wait max_ms tolerance_ms interval_ms action once frame name gated gate keyed key"),
        ("sequences", "name gated gate keyed key tracks bpm from count_in clock clock_out ended"),
        ("activity_slots", "name root"),
        ("handlers", "event action args"),
        ("routes", "name pattern parent tab notfound render activate paint pages pages_args presentation detents"),
        ("route_params", "route name is_query kind identity required default_value enum_values"),
        ("redirects", "from_pattern to_route param_map status"),
        (
            "route_guards",
            "route predicate redirect_to slot_name resources pending_component hold_slot",
        ),
        ("route_splits", "route width min_width min_pane max_pane"),
        ("route_windows", "route policy"),
        ("route_inspectors", "route"),
        ("query_params", "name"),
        // Hosts or authored state.
        ("header", "app_id router locale format snapshot_entry surface snapshot_refresh"),
        ("slots", "name ty init owner late persist"),
        // Authored expressions and their uses.
        ("derives", "name ty body owner unsettled"),
        ("args", "expr"),
        ("actions", "name params writes body"),
        ("writes", "slot"),
        ("regions", "kind parent arm order subject key arms"),
        ("arms", "region"),
        ("surface_args", "name expr"),
        ("surfaces", "mode name args"),
        ("nodes", "node_type parent arm order bindings handlers surface"),
        ("bindings", "kind id expr written"),
        ("looks", "node state bindings"),
        ("component_defs", "name arm props"),
        ("component_uses", "def parent arm order args"),
        ("component_def_frames", "def slots action_props"),
        ("component_use_actions", "target curried"),
        ("component_use_frames", "use_id action_args slot_arm"),
        ("component_slots", "def parent arm order"),
        // Declarations and literal data.
        ("types", "kind elem fields name"),
        ("list_maxima", "maximum"),
        ("fields", "name ty"),
        ("faces", "source weight weight_max stretch_min stretch_max italic"),
        ("families", "name faces"),
        ("stacks", "members"),
        ("stack_members", "kind family"),
        ("mutation_refreshes", "resource"),
        ("keyframes", "name css"),
        ("sounds", "src frames rate channels digest"),
        ("profiles", "name src intent"),
        ("theme", "name role value kind slices"),
        ("theme_slices", "value"),
        ("axes", "name values"),
        ("icons", "name sf view_box path svg"),
        ("hatches", "word platforms"),
        ("views", "tag extension package displayed binds agent"),
        ("texts", "key text"),
        ("locales", "name rtl format texts"),
    ].into_iter().map(|(table, fields)| (table, fields.to_string())).collect();
    assert_eq!(
        rows, classified,
        "classify each plan field by its value origin"
    );
}

#[test]
fn seeded_omission_of_render_instances_is_refused() {
    fn check(seed: Seed) -> Result<(), String> {
        let plan = compile(
            "component App\n  state items = [1]\n  view\n    column\n      for outer, i in [1] key=i\n        column\n          for inner, j in items key=j\n            text (outer + inner).toString()\n",
        );
        let (estimates, mut visits) = Pass::new(&plan).run();
        let mut warnings = Vec::new();
        warnings::format_for(
            &plan,
            (None, None),
            estimates,
            true,
            |_, warning| warnings.push(warning),
            &mut visits,
            seed,
        );
        if warnings.len() == 1 && warnings[0].message.contains("Carried state `items`") {
            Ok(())
        } else {
            Err(format!(
                "expected a warning for the render loop over carried state, got {warnings:?}"
            ))
        }
    }

    check(Seed::None).unwrap();
    let refusal = check(Seed::OmitRenderRows).unwrap_err();
    assert!(refusal.ends_with("got []"), "{refusal}");
    println!("{refusal}");
}

#[test]
fn incomplete_analysis_identifies_the_fault_and_affected_body() {
    let file = contract_syntax::parse(LITERAL).unwrap();
    let checked = contract_types::check_all(&file, true, crate::tags::style, None).unwrap();
    let analysis = contract_analyze::check(&checked).unwrap();
    let (plan, mapped) =
        crate::lower_all(&checked, &analysis, None, true, crate::Profile::Web, None).unwrap();
    let mut check = Check::new(&plan);
    let action = check
        .bounds
        .iter_mut()
        .find(|b| matches!(b.site, Site::Action(_)))
        .unwrap();
    assert_eq!(action.steps, Bound::AtMost(132_612));
    action.steps = Bound::FromInput(Input::AnalysisIncomplete);
    let mut observed = Vec::new();
    check.warnings(&mapped.unwrap(), |site, warning| {
        if matches!(site, Site::Action(_)) {
            observed.push(warning);
        }
    });
    let [warning] = observed.as_slice() else {
        panic!("{observed:?}")
    };
    assert_ne!(warning.span.line, 0, "{warning:?}");
    for part in [
        "1 affected body site",
        "action `compute`",
        "Report this diagnostic",
        "This is a fault in the analysis, not in the app.",
    ] {
        assert!(
            warning.message.contains(part),
            "missing {part:?}: {warning:?}"
        );
    }
}

#[test]
fn callback_nesting_remedy_names_the_followup_analysis() {
    use exact_plan::{asm::Asm, builder::PlanBuilder, Opcode};

    let check = |depth| {
        let mut code = Asm::new();
        let ends: Vec<_> = (0..depth).map(|_| code.label()).collect();
        for &end in &ends {
            code.number(1.0).list(1).each_item(Opcode::Map, end);
        }
        code.number(0.0);
        for end in ends.into_iter().rev() {
            code.simple(Opcode::Return)
                .place(end)
                .simple(Opcode::Pop)
                .number(0.0);
        }
        let mut builder = PlanBuilder::new(0, 1);
        let body = builder.code(code);
        builder.action("compute", &[], &[], body);
        let plan = builder.finish().unwrap().redecode().unwrap();
        let analysis = Check::new(&plan);
        assert_eq!(
            analysis.coverage().rows().find(|row| row.0 == "actions"),
            Some(("actions", 1, 1))
        );
        plan_warnings(&plan)
    };
    assert!(check(64).is_empty());
    let warnings = check(65);
    let [warning] = warnings.as_slice() else {
        panic!("{warnings:?}")
    };
    assert!(
        warning.message.contains("callback nesting limit"),
        "{warning:?}"
    );
    assert!(
        warning
            .message
            .contains("then rebuild: what the limit hid is reported next"),
        "{warning:?}"
    );
}
