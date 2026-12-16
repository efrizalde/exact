use exact_core_plan::{Declaration, StyleColumn, StyleValue};
use exact_kernel_style::StyleId;
use exact_plan::{BindingKind, Value};

#[test]
fn line_clamp_requires_an_exact_unsigned_line_count() {
    let plan = contract::compile(include_str!("../fixtures/line-clamp.contract")).unwrap();
    let binding = plan
        .bindings
        .iter()
        .find(|b| b.kind == BindingKind::Style && b.id == StyleId::LineClamp as u16)
        .unwrap();
    let development = exact_core_link::development(&plan, StyleColumn::Ios, false);
    let full = |v: &Value| (development.styles.unwrap().parse)(&plan, &binding, v);
    let scalar = |v: &Value| exact_core_plan::parse_scalar_open(&plan, &binding, v);
    for count in [0, 1, 2, u32::from(u16::MAX), i32::MAX as u32, u32::MAX] {
        let value = Value::Number(f64::from(count));
        let expected = Some(Declaration::Set(StyleValue::Integer(count)));
        assert_eq!(full(&value), expected);
        assert_eq!(scalar(&value), expected);
    }
    for value in [
        Value::Number(-1.),
        Value::Number(1.5),
        Value::Number(f64::NAN),
        Value::Number(f64::INFINITY),
        Value::Number(f64::NEG_INFINITY),
        Value::Number(f64::from(u32::MAX) + 1.),
        Value::str("none"),
        Value::str("0"),
        Value::str("2"),
    ] {
        assert!(
            matches!(full(&value), Some(Declaration::Invalid(_))),
            "{value:?}"
        );
        assert_eq!(scalar(&value), None, "{value:?}");
    }
}
