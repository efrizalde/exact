use super::refuse_rotation;

#[test]
fn uikit_rotation_checks_the_selected_field_of_each_keyed_record() {
    use exact_plan::{bytecode::instructions, Opcode};
    let mut plan = contract::compile(
        r#"type Card = {
  id: string,
  distance: number,
}
component App:
  state cards = [Card(id="a", distance=-1), Card(id="b", distance=1)]
  view:
    row:
      for card in cards key=card.id:
        text "Photo" rotate=(card.distance < 0 ? "-5deg" : "5deg") transition="rotate 250ms linear"
"#,
    )
    .unwrap();
    exact_core_link::admit_ios(&plan, false).unwrap();
    exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
    let expr = plan
        .bindings
        .iter()
        .find(exact_core_plan::presentation::rotates)
        .unwrap()
        .expr;
    let field = instructions(plan.code(expr))
        .map(Result::unwrap)
        .find(|i| i.op == Opcode::Field)
        .unwrap();
    // The first field is a string. The third lies outside the card.
    for index in [0, 2] {
        plan.code.to_mut()[expr.offset as usize + field.pc + 1] = index;
        refuse_rotation(&plan);
    }
}
