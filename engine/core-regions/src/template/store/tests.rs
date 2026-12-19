use super::*;
use crate::template::Template;
use exact_core::{layout_seam::LayoutKind, scene_delta::Field};
use exact_plan::{builder::PlanBuilder, ArmsId, BindingKind, BindingsRow};

fn conditional() -> (PlanBuilder, [ArmsId; 2]) {
    let mut b = PlanBuilder::new(1, 1);
    let root = b.node(0, None, None, 0, &[], &[], None);
    let off = b.constant(&Value::Bool(false));
    let (_, arms) = b.region(RegionKind::When, Some(root), None, 0, off, off, 2);
    (b, [arms[0], arms[1]])
}

#[test]
fn a_region_requires_a_layout_container() {
    let (builder, _) = conditional();
    let plan = builder.finish().unwrap();
    let admit = |kind| Template::check(&plan, Vec::new(), |_| kind, |_| Ok(None));
    assert_eq!(admit(Some(LayoutKind::Dialog)), Ok(()));
    for kind in [None, Some(LayoutKind::Text), Some(LayoutKind::Metadata)] {
        assert_eq!(admit(kind), Err("regions.container"), "{kind:?}");
    }
}

#[test]
fn a_compiled_field_holds_three_words() {
    assert_eq!(core::mem::size_of::<FieldEntry<BindingsId>>(), 12);
}

#[test]
fn only_the_first_mount_resolves_a_declaration_and_its_program() {
    let (mut b, arms) = conditional();
    let mut sum = exact_plan::asm::Asm::new();
    sum.number(1.0).number(2.0).simple(Opcode::Add);
    let field = BindingsRow {
        kind: BindingKind::Prop,
        id: 0,
        expr: b.code(sum),
        written: true,
    };
    let first = b.node(0, None, Some(arms[0]), 0, &[field], &[], None);
    let second = b.node(0, None, Some(arms[1]), 0, &[field], &[], None);
    let resolved = Rc::new(core::cell::Cell::new(0));
    let calls = resolved.clone();
    let p = b.finish().unwrap();
    let forest = Template::declared(
        &p,
        Vec::new(),
        None,
        |_, _| Some(LayoutKind::Container),
        move |_, _| {
            calls.set(calls.get() + 1);
            Ok(Some(Field::HostStyle(0)))
        },
    )
    .unwrap()
    .lower_forest(&p, exact_core_eval::lower)
    .unwrap();
    assert_eq!(resolved.get(), 0);
    assert!(forest.bodies.borrow().bodies.is_empty());
    forest.ensure_node(&p, first.0).unwrap();
    assert!(!forest.bodies.borrow().bodies.is_empty());
    forest.ensure_node(&p, first.0).unwrap();
    assert_eq!(resolved.get(), 1);
    forest.ensure_node(&p, second.0).unwrap();
    assert_eq!(resolved.get(), 2);
}

#[test]
fn seeded_bound_field_capacity_excludes_text_and_test_id() {
    use exact_core::scene_delta::StringProperty;

    let (mut b, arms) = conditional();
    let expr = b.constant(&Value::Number(1.0));
    let mut sites = Vec::new();
    for width in [0, 1, 10, 4097] {
        let fields = (0..width + 2)
            .map(|id| BindingsRow {
                kind: BindingKind::Prop,
                id,
                expr,
                written: true,
            })
            .collect::<Vec<_>>();
        let id = b.node(0, None, Some(arms[0]), width.into(), &fields, &[], None);
        sites.push((id.0, width));
    }
    let plan = b.finish().unwrap();
    let forest = Template::declared(
        &plan,
        Vec::new(),
        None,
        |_, _| Some(LayoutKind::Container),
        |_, b| {
            Ok(Some(match b.id {
                0 => Field::Text,
                1 => Field::String(StringProperty::TestId),
                n => Field::HostStyle(n - 2),
            }))
        },
    )
    .unwrap()
    .lower_forest(&plan, exact_core_eval::lower)
    .unwrap();

    for &(id, width) in sites.iter().chain(sites.iter().rev()) {
        let node = forest
            .evaluate_node(&plan, id, String::new(), |entry, _| {
                Ok(Some(Value::Number(plan.binding(entry.binding).id.into())))
            })
            .unwrap();
        assert_eq!(node.row.text, Some(Value::Number(0.0)));
        assert_eq!(node.row.test_id, Some(Value::Number(1.0)));
        assert_eq!(node.fields.len(), usize::from(width));
        assert_eq!(node.fields.capacity(), node.fields.len());
        for (i, pair) in node.fields.into_iter().enumerate() {
            assert_eq!(
                pair,
                (
                    Field::HostStyle(i as u16),
                    Some(Value::Number((i + 2) as f64))
                )
            );
        }
    }
}

#[test]
fn direct_literals_match_the_evaluator_and_its_return_offset() {
    struct Empty;
    impl Scope for Empty {
        fn slot(&mut self, _: SlotsId, _: usize) -> Result<Value, Trap> {
            unreachable!()
        }
        fn executable(&self, _: u32) -> Option<Rc<[Step]>> {
            None
        }
        fn cut(&self, _: Option<u32>) -> Option<u16> {
            None
        }
    }

    let mut b = exact_plan::builder::PlanBuilder::new(1, 1);
    let mut arena = StepArena::new(exact_core_eval::lower);
    for value in [
        Value::str("label"),
        Value::Number(-0.0),
        Value::Number(f64::from_bits(0x7ff8_0000_0000_0001)),
        Value::Bool(true),
        Value::Bool(false),
        Value::Unit,
        Value::Option(None),
    ] {
        let code = b.constant(&value);
        let p = b.plan();
        let steps = exact_core_eval::lower(p.code(code)).unwrap();
        let id = arena.intern(p, code).unwrap();
        assert_eq!(id, LITERAL_BODY);
        let body = arena.exec(id, code);
        assert_eq!(body.return_pc(), steps.last().unwrap().pc);
        let direct = body.run(p, &mut Empty).unwrap();
        let expected = run(&steps, p, &mut Empty).unwrap();
        match (direct, expected) {
            (Value::Number(a), Value::Number(b)) => assert_eq!(a.to_bits(), b.to_bits()),
            (a, b) => assert_eq!(a, b),
        }
    }
    assert!(arena.bodies.is_empty());
}
