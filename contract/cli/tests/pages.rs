//! LLP 1262. Cursor scope, query identity and Format-7 admission.
use exact_plan::{bytecode::instructions, Code, Opcode, Plan};
use sha2::{Digest, Sha256};
use std::path::Path;

const FEED: &str = r#"
type Page = {
  items: number[4],
  after: string?,
}
type Query = {
  term: string,
  after: string?,
}

component App:
  state term = "new"
  state visible = true
  state accept = true
  resource feed = read(Query(term=term, after=cursor))
    pages cursor: string
    next (page, prev) => accept ? page.after : none
    limit 3
    when visible
    as shape Page
  derive rows = feed.map(p => p.items).flat()
  derive tail = hasMore(feed) && !pendingMore(feed) && !failedMore(feed) && !capped(feed)
  derive error = failureMore(feed)
  action advance:
    more feed
  action again:
    retry feed
  view:
    text rows.length.toString()
"#;

fn ops(plan: &Plan, code: Code) -> Vec<(Opcode, u64)> {
    instructions(plan.code(code))
        .map(|ins| {
            let ins = ins.unwrap();
            (ins.op, ins.args[0])
        })
        .collect()
}

#[test]
fn baking_leaves_page_zero_for_launch() {
    let source = r#"component App:
  resource feed = read(cursor)
    pages cursor: string
    next page => some(page)
    limit 3
    as shape string
  view:
    text feed.length.toString()
"#;
    for input in [source, FEED] {
        let plan = contract::bake(contract::compile(input).unwrap(), ()).unwrap();
        let feed = plan.resource(plan.resource_pages[0].resource);
        assert_eq!(feed.initial.len, 0);
        assert_eq!(feed.initial_args.len, 0);
    }
}

#[test]
fn paginated_query_key_includes_gate_and_continuation_but_excludes_private_parameters() {
    let plan = contract::compile(FEED).unwrap();
    let plan = Plan::decode(&plan.encode()).unwrap();
    let [page] = plan.resource_pages.as_slice() else {
        panic!("expected a single page description")
    };
    let resource = plan.resource(page.resource);
    assert_eq!(page.max_pages, 3);
    assert_eq!(plan.list_maximum(resource.ty).unwrap().get(), 3);
    assert_eq!(
        ops(&plan, page.query_key_expr),
        [
            (Opcode::LoadSlot, 0),
            (Opcode::LoadSlot, 1),
            (Opcode::LoadSlot, 2),
            (Opcode::List, 3),
            (Opcode::Return, 0),
        ]
    );
    let arg = plan.arg(resource.args.iter().next().unwrap());
    assert!(ops(&plan, arg.expr).contains(&(Opcode::LoadParam, 0)));
    assert!(ops(&plan, page.next_expr).contains(&(Opcode::LoadParam, 0)));
    for (action, expected) in plan
        .actions
        .iter()
        .zip([Opcode::MoreResource, Opcode::RetryResource])
    {
        assert_eq!(
            ops(&plan, action.body),
            [(expected, 0), (Opcode::Return, 0)]
        );
    }
    let derives = plan
        .derives
        .iter()
        .flat_map(|d| ops(&plan, d.body))
        .collect::<Vec<_>>();
    for op in [
        Opcode::HasMoreResource,
        Opcode::CappedResource,
        Opcode::PendingMoreResource,
        Opcode::FailedMoreResource,
        Opcode::FailureMoreResource,
    ] {
        assert!(derives.contains(&(op, 0)), "{op:?}");
    }
    assert!(contract_lower::termination::plan_warnings(&plan).is_empty());
}

#[test]
fn html_escaping_in_page_expressions_keeps_the_query_key_on_the_input() {
    let plan = contract::compile(
        r#"component App:
  state term = "A & B"
  resource feed = read(escapeHtml(term), cursor)
    pages cursor: string
    next page => some(escapeHtml(page))
    limit 2
    as shape string
  view:
    text feed.length.toString()
"#,
    )
    .unwrap();
    let plan = Plan::decode(&plan.encode()).unwrap();
    assert_eq!(
        ops(&plan, plan.resource_pages[0].query_key_expr),
        [
            (Opcode::LoadSlot, 0),
            (Opcode::List, 1),
            (Opcode::Return, 0)
        ]
    );
}

#[test]
fn admission_requires_the_exact_page_query_tuple() {
    use exact_plan::{asm::Asm, builder::PlanBuilder, PlanError, SlotsId};

    let source = FEED.replace("when visible", "when visible && term != \"\"");
    let plan = contract::compile(&source).unwrap();
    let mut builder = PlanBuilder::from_plan(plan);
    for (slots, wrap) in [
        (&[][..], false),
        (&[0, 1], false),
        (&[0, 2, 1], false),
        (&[0, 1, 0, 2], false),
        (&[0, 1, 2], true),
    ] {
        let mut key = Asm::new();
        for &slot in slots {
            key.load_slot(SlotsId(slot));
        }
        key.list(slots.len() as u32);
        if wrap {
            key.list(1);
        }
        let code = builder.code(key);
        let mut bad = builder.plan().clone();
        bad.resource_pages[0].query_key_expr = code;
        assert_eq!(
            Plan::decode(&bad.encode()).err(),
            Some(PlanError::BadReference {
                table: "resource_pages",
                row: 0,
                field: "query_key_expr",
            }),
            "slots {slots:?}, wrap {wrap}"
        );
    }
}

#[test]
fn admission_checks_page_inputs_and_the_derives_they_read() {
    use exact_plan::{asm::Asm, builder::PlanBuilder, PlanError, SlotsId, Stdlib, StrId};

    let source = FEED
        .replace(
            "  resource feed",
            "  derive sample = 1\n  derive label = sample + 1\n  resource feed",
        )
        .replace("read(Query(", "read(0, label, Query(")
        .replace(
            "    text rows",
            "    column:\n      if visible:\n        text rows",
        );
    let plan = contract::compile(&source).unwrap();
    let sample = plan
        .derives
        .iter()
        .position(|r| plan.str(r.name) == "sample")
        .unwrap();
    let owner = Some(exact_plan::ArmsId(0));
    for derive in [false, true] {
        let mut bad = plan.clone();
        if derive {
            bad.derives[sample].unsettled = true;
            bad.derives[sample].owner = owner;
        } else {
            bad.slots[0].owner = owner;
        }
        assert_eq!(
            Plan::decode(&bad.encode()).err(),
            Some(PlanError::BadReference {
                table: "resource_pages",
                row: 0,
                field: "args",
            }),
            "row-owned derive: {derive}"
        );
    }
    let arg = plan.resources[0].args.start as usize;
    let mut builder = PlanBuilder::from_plan(plan);
    let invalid: &[fn(&mut Asm) -> &mut Asm] = &[
        |a| a.load_index(0),
        |a| a.load_item(0),
        |a| a.load_bound(0),
        |a| a.native_props(0),
        |a| a.call(Stdlib::PerformanceNow),
        |a| a.str(StrId(0)).call(Stdlib::Frame).field(0),
        |a| a.bool(true).store_slot(SlotsId(1)).number(0.0),
    ];
    for indirect in [true, false] {
        for build in invalid {
            let mut body = Asm::new();
            build(&mut body);
            let code = builder.code(body);
            let mut bad = builder.plan().clone();
            if indirect {
                bad.derives[sample].body = code;
            } else {
                bad.args[arg].expr = code;
            }
            assert_eq!(
                Plan::decode(&bad.encode()).err(),
                Some(PlanError::BadReference {
                    table: "resource_pages",
                    row: 0,
                    field: "args",
                }),
                "indirect {indirect}, code {:?}",
                ops(&bad, code)
            );
        }
    }
}

#[test]
fn page_derives_capture_shared_files_but_cannot_read_the_private_cursor() {
    use exact_plan::{asm::Asm, builder::PlanBuilder, PlanError};

    let source = r#"routes nav:
  tab home "/"

component App:
  derive count = sharedFiles(top(nav), "files").files.length
  resource feed = read(count, cursor)
    pages cursor: string
    next page => some(page)
    limit 2
    as shape string
  view:
    text feed.length.toString()
"#;
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut builder = PlanBuilder::from_plan(plan);
    let mut body = Asm::new();
    body.load_param(0);
    let code = builder.code(body);
    let mut bad = builder.plan().clone();
    bad.derives[0].body = code;
    assert_eq!(
        Plan::decode(&bad.encode()).err(),
        Some(PlanError::BadReference {
            table: "resource_pages",
            row: 0,
            field: "args",
        })
    );
}

#[test]
fn page_limit_bounds_list_work() {
    let src = FEED.replace(
        "feed.map(p => p.items).flat()",
        "feed.map(p => p.items.length)",
    );
    for (limit, refused) in [(3, false), (70000, true)] {
        let p = contract::compile(&src.replace("limit 3", &format!("limit {limit}"))).unwrap();
        let warnings = contract_lower::termination::plan_warnings(&p);
        assert_eq!(
            warnings.iter().any(|w| w.id == "lower-termination-bound"),
            refused,
            "{warnings:?}"
        );
    }
}

#[test]
fn plain_plans_keep_their_wire_image() {
    let hello = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract");
    let plan = contract::compile_path(&hello).unwrap();
    assert!(plan.resource_pages.is_empty());
    let mut bytes = plan.encode();
    assert_eq!(bytes.len(), 257);
    // The two tables can change independently of Hello's plan layout.
    assert_eq!(bytes[8..16], exact_plan::FORMAT_DIGEST.to_le_bytes());
    assert_eq!(
        bytes[16..24],
        exact_kernel_style::SCHEMA_DIGEST.to_le_bytes()
    );
    bytes[8..24].fill(0);
    assert_eq!(
        format!("{:x}", Sha256::digest(bytes)),
        "704a97aefb46bbfb39633930a38a976f02832643a709b145840b8ad4094b6638"
    );
}

#[test]
fn plain_retry_is_a_failure_guarded_refresh_with_no_extension() {
    let p = contract::compile("component App:\n  resource r = fetch() as shape string\n  action again:\n    retry r\n  view:\n    text r\n").unwrap();
    let p = Plan::decode_admitted::<{ exact_plan::table_id::BASE_MASK }>(&p.encode()).unwrap();
    let body = ops(&p, p.actions[0].body);
    assert!(matches!(
        body.as_slice(),
        [
            (Opcode::FailedResource, 0),
            (Opcode::JumpIfFalse, skip),
            (Opcode::Refresh, 0),
            (Opcode::Jump, end),
            (Opcode::Return, 0)
        ] if skip == end
    ));
}

#[test]
fn account_reads_inside_next_scope_the_whole_chain() {
    let source = FEED
        .replace(
            "  state accept = true",
            "  resource account = exactAccount() as shape Account",
        )
        .replace("accept ?", "account.subject != \"\" ?");
    let p = contract::compile(&format!("type Account = {{ subject: string }}\n{source}")).unwrap();
    let sources = p.resource_sources();
    assert!(sources[0].account_scoped());
    assert!(sources[1].account_scoped());
}

#[test]
fn bounded_cursor_fields_keep_their_limits_in_both_parameter_frames() {
    let src = r#"type Cursor = { ids: string[2] }
component App:
  resource feed = read((c?.ids ?? []).map(i => i))
    pages c: Cursor
    next (p, prev) => (prev?.ids ?? []).map(i => i).length > 0 ? none : some(Cursor(ids=[p]))
    limit 2
    as shape string
  view:
    text feed.length.toString()
"#;
    let plan = contract::compile(src).unwrap();
    assert!(contract_lower::termination::plan_warnings(&plan).is_empty());
}

#[test]
fn host_facts_cannot_serve_pages() {
    let src = FEED.replace("read(Query(term=term, after=cursor))", "exactViewport()");
    let error = contract::compile(&src).unwrap_err();
    assert_eq!(error.id, "lower-pages-source", "{error}");
}
