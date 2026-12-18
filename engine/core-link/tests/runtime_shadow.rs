#[test]
fn uikit_reads_shadow_layers_from_state() {
    let p = contract::compile(
        r##"component App
  state shade = "0 2px 4px #112233"
  action change(value: string)
    shade = value
  view
    column box-shadow=shade
      input type="text" aria-label="Shadow" value=shade input=change
"##,
    )
    .unwrap();
    exact_core_link::emit_uikit(&p, false, false, true, true).unwrap();
    use exact_core_plan::{parse_scalar_open, Declaration};
    let b = p
        .bindings
        .iter()
        .find(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == exact_kernel_style::StyleId::BoxShadow as u16
        })
        .unwrap();
    let parse = |s: &str| parse_scalar_open(&p, &b, &exact_plan::Value::str(s));
    let Some(Declaration::Shadows(list)) = parse("0 2px 4px #112233, -1px 0 0 #00000088") else {
        panic!("expected two shadows")
    };
    assert_eq!(list.layers().len(), 2);
    assert_eq!(
        list.layers()[0].geometry.map(f32::from_bits),
        [0., 2., 4., 0.]
    );
    assert_eq!(parse("none"), Some(Declaration::EmptyShadow));
    for invalid in [
        "0 0 -1px red",
        "0 0 1px bad-color",
        "0 0 4 red",
        "0 0 1px red,",
    ] {
        assert_eq!(parse(invalid), None);
    }
}
