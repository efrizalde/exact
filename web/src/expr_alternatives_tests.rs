use super::*;
use exact_plan::{asm::Asm, builder::PlanBuilder, Opcode, SlotsId};
use std::cell::Cell;

#[test]
fn alternative_expansion_stops_before_building_the_next_leaf() {
    for (width, expected, exceeded) in [(2, 4, false), (6, 64, false), (18, 64, true)] {
        let args: Vec<_> = (0..width)
            .map(|index| {
                let condition = Condition {
                    js: format!("flag{index}"),
                    key: None,
                    taken: None,
                };
                choice(
                    Entry::default(),
                    (condition, Entry::default(), Entry::default()),
                    true,
                )
            })
            .collect();
        let args: Vec<_> = args.iter().collect();
        let leaves = Cell::new(0);
        let result = lift(&args, false, |_| {
            leaves.set(leaves.get() + 1);
            Some(Entry::default())
        });
        assert_eq!(leaves.get(), expected);
        assert_eq!(result.credential.exceeded(), exceeded);
        eprintln!("{width} choices built {} alternatives", leaves.get());
    }
}

#[test]
fn nested_choices_exhaust_credential_budget_and_stay_conservative() {
    // Each join prints its predecessor in both arms.
    let compiled = contract::compile(
        r#"component App:
  state flag = false
  state seed = "a"
  action toggle:
    flag = !flag
    seed = "b"
  view:
    button press=toggle:
      text (flag ? seed : "a")
"#,
    )
    .unwrap();
    let mut builder = PlanBuilder::from_plan(compiled);
    let mut body = Asm::new();
    let flag = SlotsId(0);
    let seed = SlotsId(1);
    let a = builder.str("a");
    let b = builder.str("b");
    body.load_slot(seed).bind_local();
    for level in 0u16..24 {
        let other = body.label();
        let done = body.label();
        body.load_slot(flag)
            .jump_if_false(other)
            .load_local(level)
            .str(a)
            .simple(Opcode::Concat)
            .jump(done)
            .place(other)
            .load_local(level)
            .str(b)
            .simple(Opcode::Concat)
            .place(done)
            .bind_local();
    }
    body.load_local(24);
    let code = builder.code(body);
    let plan_raw = builder.finish().unwrap();
    let plan = Plan::new(&plan_raw);
    let scope = Scope::default();
    let mut probe_scope = scope.clone();
    probe_scope.alternatives = true;
    probe_scope.budget = Some(Default::default());
    let err = match lower_checked(&plan, code, &probe_scope, None, &mut false, None) {
        Ok(_) => panic!("expected budget exhaustion"),
        Err(err) => err,
    };
    assert_eq!(err, EXHAUSTED);

    assert!(matches(&plan, code, &scope, |s| s == "current-password"));

    // Only a child of the outer scope can spend its remaining allowance.
    let mut outer = scope.clone();
    outer.budget = Some(Default::default());
    let spent = |scope: &Scope| scope.budget.as_ref().unwrap().get();
    outer.spend(7).unwrap();
    assert!(constant(&plan, code, &scope).is_none());
    assert_eq!(
        spent(&outer),
        7,
        "an independent probe moved the outer budget"
    );
    assert!(constant(&plan, code, &outer).is_none());
    assert!(
        spent(&outer) > BUDGET,
        "a probe inside the outer one spends the outer budget"
    );
}

#[test]
fn finite_rows_charge_intermediate_choices_to_the_probe() {
    let items = (0..32)
        .map(|i| format!(r#""item-{i}""#))
        .collect::<Vec<_>>()
        .join(", ");
    let compiled = contract::compile(&format!(
        "component App\n  view\n    column\n      for item in [{items}] key=item\n        text item\n"
    ))
    .unwrap();
    let plan = Plan::new(&compiled);
    let mut scope = Scope::at_arm(&plan, plan.regions[0].arms.iter().next().unwrap());
    scope.finite_items = true;
    scope.budget = Some(Default::default());
    let code = plan
        .bindings
        .iter()
        .find(|b| b.id == exact_kernel_style::PropId::Text as u16)
        .unwrap()
        .expr;
    let rows = Cell::new(0);
    let run = |scope: &Scope| {
        crate::expr::finite(&plan, code, scope, &mut |_| {
            rows.set(rows.get() + 1);
            Ok(String::new())
        })
    };
    run(&scope).unwrap();
    assert_eq!(rows.replace(0), 32);
    // The final expression fits in 4 KiB. Reprinting every prefix costs more.
    scope.budget = Some(Default::default());
    scope.spend(BUDGET - 4096).unwrap();
    assert_eq!(run(&scope).unwrap_err(), EXHAUSTED);
    assert_eq!(rows.get(), 0);
}

#[test]
fn guard_scopes_reuse_match_classification_only_within_the_probe() {
    let compiled = contract::compile(include_str!(
        "../../apps/web-fixture/requests/scalar.contract"
    ))
    .unwrap();
    let plan = Plan::new(&compiled);
    let mut failures = vec![None; plan.regions.len()];
    let cached = |arm, cache: &mut [Option<bool>]| {
        crate::projection::props::site_scope_cached(&plan, None, Some(arm), cache)
    };
    for (index, region) in plan.regions.iter().enumerate() {
        if region.kind != exact_plan::RegionKind::Match {
            continue;
        }
        for arm in region.arms.iter() {
            let direct = Scope::at_arm(&plan, arm);
            for _ in 0..2 {
                assert_eq!(cached(arm, &mut failures).frames, direct.frames);
            }
        }
        assert_eq!(failures[index], Some(true));

        // Seed a different classification. Only the cached probe should see it.
        failures[index] = Some(false);
        let arm = region.arms.iter().next().unwrap();
        assert_ne!(
            cached(arm, &mut failures).frames,
            Scope::at_arm(&plan, arm).frames
        );
    }
    assert!(failures.contains(&Some(false)));
}
