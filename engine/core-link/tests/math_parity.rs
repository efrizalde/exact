//! Parity and edge-case tests for cached dynamic math resolution and single-pass
//! math lowering in `exact-core-link`.
use exact_core::layout_seam::LayoutEnv;
use exact_core_layout::math::{eval_table, CalcId, CalcValue, LengthValue, MathTable};
use exact_core_plan::{Declaration, StyleValue};
use exact_kernel_style::StyleId;
use exact_plan::builder::PlanBuilder;
use exact_plan::{BindingKind, BindingsRow, Code, Value};

fn style_row(id: StyleId) -> BindingsRow {
    BindingsRow {
        kind: BindingKind::Style,
        id: id as u16,
        expr: Code { offset: 0, len: 0 },
        written: false,
    }
}

#[test]
fn cached_math_resolve_matches_static_math_table_including_wide_operands_and_env() {
    let plan = PlanBuilder::new(0, 0).finish().expect("plan");
    let width = style_row(StyleId::Width);

    let exprs = [
        "min(100px, 50vw)",
        "clamp(8px, calc(1rem + 2vw), 24px)",
        "min(10px, 5vw, 10vh, 1rem, 20px, 15vw, 25vh, 2rem, 30px, 1vw)",
        "max(min(50vw, 400px), calc(20px + 2 * 12px))",
        "calc(100% - env(safe-area-inset-top) - env(safe-area-inset-bottom) - 16px)",
    ];
    let mut ids = Vec::new();
    for e in exprs {
        let decl = exact_core_link::parse_style(&plan, &width, &Value::str(e))
            .unwrap_or_else(|| panic!("failed to parse {e}"));
        let Declaration::Set(StyleValue::Math(id)) = decl else {
            panic!("expected StyleValue::Math for {e}");
        };
        let again = exact_core_link::parse_style(&plan, &width, &Value::str(e)).unwrap();
        assert_eq!(again, Declaration::Set(StyleValue::Math(id)));
        ids.push(id);
    }

    let (roots, ops) = exact_core_link::build_math_table(&ids).expect("build math table");
    let table = MathTable {
        roots: Box::leak(roots.into_boxed_slice()),
        ops: Box::leak(ops.into_boxed_slice()),
    };

    let envs = [
        LayoutEnv {
            viewport: [320.0, 640.0],
            safe_area: [0.0, 0.0, 0.0, 0.0],
            ..Default::default()
        },
        LayoutEnv {
            viewport: [1440.0, 900.0],
            safe_area: [47.0, 0.0, 34.0, 0.0],
            ..Default::default()
        },
    ];
    for (idx, &dyn_id) in ids.iter().enumerate() {
        let local_id = (idx + 1) as u32;
        for env in &envs {
            for signed in [false, true] {
                let mut dyn_calcs: Vec<CalcValue> = Vec::new();
                let mut static_calcs: Vec<CalcValue> = Vec::new();
                let got = exact_core_link::resolve_math(dyn_id, env, signed, &mut |c| {
                    let id = CalcId(dyn_calcs.len() as u32);
                    dyn_calcs.push(c);
                    id
                });
                let want = eval_table(&table, local_id, env, signed, &mut |c| {
                    let id = CalcId(static_calcs.len() as u32);
                    static_calcs.push(c);
                    id
                });
                assert_eq!(got, want, "expr={} signed={signed}", exprs[idx]);
                assert_eq!(dyn_calcs, static_calcs, "calcs expr={}", exprs[idx]);
            }
        }
    }

    // Both paths use the same lowering. Check the wide and nested results independently.
    for (env, (wide, nested)) in envs.iter().zip([(3.2, 160.), (10., 400.)]) {
        for (id, px) in [(ids[2], wide), (ids[3], nested)] {
            assert_eq!(
                exact_core_link::resolve_math(id, env, false, &mut |_| unreachable!()),
                Some(LengthValue::Px(px))
            );
        }
    }
    let font = exact_core_link::DYNAMIC.styles.unwrap().font_math.unwrap();
    for (root, points) in [(10., 16.4), (24., 24.)] {
        let reading = font(ids[1], 0., envs[0].viewport, root, 16.).unwrap();
        assert_eq!(reading.points, points);
        assert!(reading.reads_root && reading.reads_viewport);
    }

    assert_eq!(
        exact_core_link::resolve_math(0, &LayoutEnv::default(), false, &mut |_| unreachable!()),
        None
    );
    assert_eq!(
        exact_core_link::resolve_math(
            u32::MAX,
            &LayoutEnv::default(),
            false,
            &mut |_| unreachable!()
        ),
        None
    );
    assert_eq!(exact_core_link::build_math_table(&[0]), None);
}
