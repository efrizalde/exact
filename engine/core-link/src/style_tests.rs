use super::*;

#[test]
fn grouped_symbol_metrics_follow_the_apple_host_and_fixed_theme() {
    use exact_kernel_style::{style::roles, StyleId};
    use exact_plan::{builder::PlanBuilder, BindingKind, Code};
    let binding = BindingsRow {
        kind: BindingKind::Style,
        id: StyleId::TextColor as u16,
        expr: Code { offset: 0, len: 0 },
        written: false,
    };
    let plan = PlanBuilder::new(0, 0).finish().unwrap();
    let mut override_plan = PlanBuilder::new(0, 0);
    override_plan.theme_token("brand.ink", "AccentColor", "#123456", 0, &[]);
    let themed = override_plan.finish().unwrap();
    let ink = |decl| match decl {
        Some(Declaration::Set(v)) => v,
        _ => panic!("expected a symbol colour"),
    };
    let label = ink(parse_literal_colours(
        &plan,
        &binding,
        &Value::str("-exact-label"),
    ));
    for name in [
        "-exact-grouped-symbol-tint",
        "-exact-grouped-checkmark-tint",
    ] {
        let value = Value::str(name);
        let ios = |p| ink(metric_literal_colours(p, &binding, &value, Column::Web));
        assert_eq!(
            ios(&plan),
            StyleValue::ColorRole(roles::role("AccentColor").unwrap() + 1)
        );
        assert_eq!(ios(&themed), StyleValue::ColorPair([0x123456ff; 2]));
        assert_eq!(
            ink(appkit_metric(&plan, &binding, &value, Column::Web)),
            label
        );
    }
}
