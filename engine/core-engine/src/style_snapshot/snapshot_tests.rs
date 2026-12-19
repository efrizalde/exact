use super::*;

#[test]
fn literal_values_match_the_evaluator_byte_for_byte() {
    let plan = contract::compile("component App:\n  view:\n    text \"literal\"\n").unwrap();
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
    let codes = [
        Value::Unit,
        Value::NONE,
        Value::Bool(false),
        Value::Bool(true),
        Value::Number(-0.0),
        Value::str("a long literal string"),
    ]
    .map(|value| builder.constant(&value));
    let plan = builder.finish().unwrap();
    let snapshot = project_static_snapshot(&plan, &[]).unwrap();
    for code in codes {
        let plan = snapshot.plan();
        let expected = snapshot.eval.eval_program(plan, code, &[], None).unwrap();
        let literal = index::eval_literal(plan, code).unwrap();
        assert_eq!(literal.to_bytes(), expected.to_bytes());
    }
}

#[test]
fn views_in_one_row_share_a_frame() {
    let plan = contract::compile(
        r#"component App:
  view:
    column:
      for item in ["a", "b"] key=item:
        column testId=item:
          text item
"#,
    )
    .unwrap();
    let snapshot = project_static_snapshot(&plan, &[]).unwrap();
    let frames = |view| &snapshot.site_entry(view).unwrap().1;
    let a = snapshot.find_views_by_test_id("a")[0];
    let b = snapshot.find_views_by_test_id("b")[0];
    let child = snapshot.view_node(a).unwrap().children()[0];
    assert!(Rc::ptr_eq(frames(a), frames(child)));
    assert!(!Rc::ptr_eq(frames(a), frames(b)));
}

#[test]
fn blog_lookup_uses_the_article_slug() {
    let path = std::path::Path::new("../../apps/web-fixture/static-blog/app.contract");
    let (plan, _) = contract::compile_path_mapped(path).unwrap();
    let index = Rc::new(PlanIndex::new(Arc::new(plan)));
    let view =
        project_static_snapshot_indexed(&index, "/articles/layout-solvers", None, &[]).unwrap();
    assert!(view.journal().next().is_none());
    assert!(index.groups.borrow().values().any(|rows| {
        rows.as_ref()
            .is_some_and(|m| m.contains_key("layout-solvers"))
    }));
}

#[test]
fn filtering_by_outer_key_keeps_equal_rows_in_source_order() {
    let source = r#"type Ticket = {
  id: number,
  team: string,
}
component App:
  derive tickets = range(3).map(i => Ticket(id=i, team=`team-${i % 2}`))
  view:
    column:
      for team in ["team-0", "missing"] key=team:
        for t in tickets.filter(t => t.team == team) key=t.id:
          text t.team testId=`ticket-${t.id}`
"#;
    let index = Rc::new(PlanIndex::new(Arc::new(contract::compile(source).unwrap())));
    let view = project_static_snapshot_indexed(&index, "/", None, &[]).unwrap();
    assert!(!index.groups.borrow().is_empty());
    let tickets = ["ticket-0", "ticket-2"].map(|id| view.find_views_by_test_id(id)[0]);
    assert_eq!(view.view_node(view.roots()[0]).unwrap().children(), tickets);
}
