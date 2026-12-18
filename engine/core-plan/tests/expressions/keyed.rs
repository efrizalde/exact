use super::refuse_rotation;

#[test]
fn uikit_rotation_checks_an_inlined_guard_in_its_own_row() {
    use exact_plan::Opcode;
    let mut plan = contract::compile(
        r#"component App:
  state rows = ["a", "b"]
  view:
    column:
      for s in rows key=s:
        text s
      for r in rows key=r:
        Disclosure(expanded=(r == "a"))
component Disclosure(expanded: bool):
  state visible = true
  view:
    if visible:
      image "symbol:forward-chevron" width=10 height=10 rotate=(expanded ? "90deg" : "0deg")
"#,
    )
    .unwrap();
    assert!(plan.component_defs.is_empty());
    assert_eq!(plan.derives.len(), 1);
    let guard = plan.derives[0].clone();
    assert!(guard.unsettled && guard.owner.is_some());
    exact_core_link::admit_ios(&plan, false).unwrap();
    exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();

    // A sibling has the same item type but is outside the disclosure's scope.
    for owner in [None, Some(exact_plan::ArmsId(plan.regions[0].arms.start))] {
        plan.derives[0].owner = owner;
        refuse_rotation(&plan);
    }
    plan.derives[0].owner = guard.owner;
    assert_eq!(plan.code(guard.body)[0], Opcode::LoadItem as u8);
    plan.code.to_mut()[guard.body.offset as usize] = Opcode::LoadIndex as u8;
    refuse_rotation(&plan);
}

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
