use exact_core_eval::{
    equal, equivalent, lower, native_props, run, strings, Scope, Scratch, Step, Trap,
};
use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;
use exact_plan::{Opcode, Plan, SlotsId, Stdlib, TypeKind, Value};
use std::cmp::Ordering;
use std::rc::Rc;

struct TestScope {
    slots: Vec<Value>,
    derives: Vec<Rc<[Step]>>,
}

impl Scope for TestScope {
    fn slot(&mut self, slot: SlotsId, pc: usize) -> Result<Value, Trap> {
        self.slots
            .get(slot.0 as usize)
            .cloned()
            .ok_or(Trap::Malformed { pc })
    }
    fn executable(&self, id: u32) -> Option<Rc<[Step]>> {
        self.derives.get(id as usize).cloned()
    }
    fn cut(&self, region: Option<u32>) -> Option<u16> {
        region.is_none().then_some(0)
    }
}

fn test_plan() -> (Plan, SlotsId, SlotsId) {
    let mut b = PlanBuilder::new(0, 1);
    let ty_num = b.primitive(TypeKind::Number);
    let ty_str = b.primitive(TypeKind::String);
    let init_n = b.constant(&Value::Number(0.0));
    let init_s = b.constant(&Value::str(""));
    let s0 = b.slot("s0", ty_num, init_n);
    let s1 = b.slot("s1", ty_str, init_s);
    let empty_code = b.code(Asm::new());
    let d0 = b.derive("d0", ty_num, empty_code);
    b.set_derive_unsettled(d0, None);
    let d1 = b.derive("d1", ty_num, empty_code);
    b.set_derive_unsettled(d1, None);
    let d2 = b.derive("d2", ty_num, empty_code);
    b.set_derive_unsettled(d2, None);
    let plan = b.finish().unwrap();
    (plan, s0, s1)
}

#[test]
fn growing_stacks_isolate_derives_and_callbacks() {
    let (plan, s0, _) = test_plan();
    let mut a = Asm::new();
    for i in 0..20 {
        a.number(i as f64);
    }
    a.list(20);
    let list_steps = lower(&a.finish()).unwrap();
    let mut scope = TestScope {
        slots: vec![Value::Number(7.0), Value::str("ok")],
        derives: vec![],
    };
    let got = run(&list_steps, &plan, &mut scope).unwrap();
    assert_eq!(
        got,
        Value::list((0..20).map(|i| Value::Number(i as f64)).collect())
    );

    let mut a = Asm::new();
    for i in 1..=6 {
        a.number(i as f64).bind_local();
    }
    a.load_local(0);
    for i in 1..6u16 {
        a.load_local(i).simple(Opcode::Add);
    }
    for _ in 0..6 {
        a.drop_local();
    }
    let locals_steps = lower(&a.finish()).unwrap();
    assert_eq!(
        run(&locals_steps, &plan, &mut scope).unwrap(),
        Value::Number(21.0)
    );

    // Leave an unused operand and local in the innermost derive.
    let d0_wire = {
        let mut a = Asm::new();
        a.number(99.0)
            .number(42.0)
            .bind_local()
            .load_slot(s0)
            .number(1.0)
            .simple(Opcode::Add);
        a.finish()
    };
    let d1_wire = {
        let mut a = Asm::new();
        a.load_derive(exact_plan::DerivesId(0))
            .load_derive(exact_plan::DerivesId(0))
            .simple(Opcode::Add);
        a.finish()
    };
    let d2_wire = {
        let mut a = Asm::new();
        a.load_local(0);
        a.finish()
    };
    scope.derives = vec![
        lower(&d0_wire).unwrap().into(),
        lower(&d1_wire).unwrap().into(),
        lower(&d2_wire).unwrap().into(),
    ];

    // Map over [10, 20, 30] calling d1 inside the callback and adding item + index.
    let map_wire = {
        let mut a = Asm::new();
        let end = a.label();
        a.number(10.0)
            .number(20.0)
            .number(30.0)
            .list(3)
            .each_item(Opcode::Map, end)
            .load_local(0)
            .load_local(1)
            .simple(Opcode::Add)
            .load_derive(exact_plan::DerivesId(1))
            .simple(Opcode::Add)
            .place(end);
        a.finish()
    };
    let map_steps = lower(&map_wire).unwrap();
    // Each callback adds its index and twice the derived value of 8.
    assert_eq!(
        run(&map_steps, &plan, &mut scope).unwrap(),
        Value::list(vec![
            Value::Number(26.0),
            Value::Number(37.0),
            Value::Number(48.0),
        ])
    );

    // A derive cannot read a local in its caller.
    let bad_wire = {
        let mut a = Asm::new();
        a.number(5.0)
            .bind_local()
            .load_derive(exact_plan::DerivesId(2))
            .drop_local();
        a.finish()
    };
    assert_eq!(
        run(&lower(&bad_wire).unwrap(), &plan, &mut scope),
        Err(Trap::BadScope { pc: 0, depth: 0 })
    );

    let mut scratch = Scratch::default();
    assert_eq!(
        scratch.run(&list_steps, &plan, &mut scope).unwrap(),
        Value::list((0..20).map(|i| Value::Number(i as f64)).collect())
    );
    assert!(scratch
        .run(&lower(&bad_wire).unwrap(), &plan, &mut scope)
        .is_err());
    assert_eq!(
        scratch.run(&locals_steps, &plan, &mut scope).unwrap(),
        Value::Number(21.0)
    );
}

#[test]
fn concat_equality_and_order_keep_string_and_number_semantics() {
    let (plan, _, s1) = test_plan();
    let long_a = "é😀".repeat(80); // 480 bytes (> 256)
    let long_b = "次-".repeat(60); // 240 bytes
    let eval_concat = |lhs: Value, rhs: Value| {
        let mut a = Asm::new();
        a.load_slot(SlotsId(0)).load_slot(s1).simple(Opcode::Concat);
        let mut scope = TestScope {
            slots: vec![lhs, rhs],
            derives: vec![],
        };
        run(&lower(&a.finish()).unwrap(), &plan, &mut scope)
    };
    assert_eq!(
        eval_concat(Value::str("hello"), Value::str("")).unwrap(),
        Value::str("hello")
    );
    assert_eq!(
        eval_concat(Value::str(""), Value::str(&long_a)).unwrap(),
        Value::str(&long_a)
    );
    assert_eq!(
        eval_concat(Value::str(&long_a), Value::str("")).unwrap(),
        Value::str(&long_a)
    );
    assert_eq!(
        eval_concat(Value::str("prefix-é😀-"), Value::str("suffix-次")).unwrap(),
        Value::str("prefix-é😀-suffix-次")
    );
    assert_eq!(
        eval_concat(Value::str(&long_a), Value::str(&long_b)).unwrap(),
        Value::str(&format!("{long_a}{long_b}"))
    );

    let inline_s = Value::str("short");
    let shared_s = Value::str_shared_for_tests("short");
    assert_eq!(equal(&inline_s, &shared_s), Some(true));
    assert!(equivalent(&inline_s, &shared_s));
    let nan_opt = Value::some(Value::Number(f64::NAN));
    assert_eq!(equal(&nan_opt, &nan_opt), Some(false));
    assert!(equivalent(&nan_opt, &nan_opt));
    assert_eq!(equal(&Value::Number(-0.0), &Value::Number(0.0)), Some(true));
    assert!(!equivalent(&Value::Number(-0.0), &Value::Number(0.0)));

    // UTF-16 order parity across ASCII, multi-byte continuation bytes, BMP U+E000 vs astral
    let samples = [
        "",
        "a",
        "ab",
        "b",
        "é",
        "ê",
        "prefix-é",
        "prefix-ê",
        "\u{D7FF}",
        "\u{E000}",
        "\u{FF5E}",
        "\u{10000}",
        "😀",
        "prefix-\u{E000}",
        "prefix-\u{10000}",
        "0123456789abcdef-é",
        "0123456789abcdef-ê",
        "0123456789abcdef-\u{E000}",
        "0123456789abcdef-\u{10000}",
    ];
    for &x in &samples {
        for &y in &samples {
            let expected: Ordering = x.encode_utf16().cmp(y.encode_utf16());
            assert_eq!(strings::order(x, y), expected, "order({x:?}, {y:?})");
        }
    }
}

#[test]
fn string_stdlib_and_native_props_match_unicode_and_number_edges() {
    let (plan, s0, _) = test_plan();
    let eval_call = |val: Value, f: Stdlib| {
        let mut a = Asm::new();
        a.load_slot(s0).call(f);
        let mut scope = TestScope {
            slots: vec![val],
            derives: vec![],
        };
        run(&lower(&a.finish()).unwrap(), &plan, &mut scope).unwrap()
    };
    let long_upper = "ABC-DEF-".repeat(40);
    let long_lower = long_upper.to_ascii_lowercase();
    assert_eq!(
        eval_call(Value::str("already-lower"), Stdlib::ToLowerCase),
        Value::str("already-lower")
    );
    assert_eq!(
        eval_call(Value::str("Hello World!"), Stdlib::ToLowerCase),
        Value::str("hello world!")
    );
    assert_eq!(
        eval_call(Value::str(&long_upper), Stdlib::ToLowerCase),
        Value::str(&long_lower)
    );
    assert_eq!(
        eval_call(Value::str(&long_lower), Stdlib::ToUpperCase),
        Value::str(&long_upper)
    );
    assert_eq!(
        eval_call(Value::str("ß"), Stdlib::ToUpperCase),
        Value::str("SS")
    );
    assert_eq!(
        eval_call(Value::str("ΟΣ"), Stdlib::ToLowerCase),
        Value::str("ος")
    );
    assert_eq!(
        eval_call(Value::str("hello"), Stdlib::Length),
        Value::Number(5.0)
    );
    assert_eq!(
        eval_call(Value::str("a😀b"), Stdlib::Length),
        Value::Number(4.0)
    );

    let props = native_props::serialize(&[
        Value::str("n1"),
        Value::Number(-0.0),
        Value::str("n2"),
        Value::Number(f64::NAN),
        Value::str("b"),
        Value::Bool(true),
        Value::str("s"),
        Value::str("a\"b\\c"),
        Value::str("skip"),
        Value::NONE,
        Value::list(vec![
            Value::str("typed"),
            Value::str(r#"{"r":[["x",{"n":1.5e+2}],["y",{"o":{"s":true}}]]}"#),
        ]),
        Value::record(vec![Value::Number(42.0), Value::some(Value::str("ok"))]),
    ])
    .unwrap();
    assert_eq!(
        props,
        r#"{"n1":"0","n2":"NaN","b":"true","s":"a\"b\\c","typed":"{\"x\":42,\"y\":\"ok\"}"}"#
    );
}

#[test]
fn bounds_depth_limit_is_exact_at_64_vs_65() {
    let (plan, s0, _) = test_plan();
    let mut empty_deep = Value::list(vec![]);
    let mut scalar_deep = Value::list(vec![Value::Number(1.0)]);
    for _ in 0..63 {
        empty_deep = Value::list(vec![empty_deep]);
        scalar_deep = Value::list(vec![scalar_deep]);
    }
    let mut a = Asm::new();
    a.load_slot(s0).list(1);
    let steps = lower(&a.finish()).unwrap();

    let mut scope_ok = TestScope {
        slots: vec![empty_deep],
        derives: vec![],
    };
    assert!(run(&steps, &plan, &mut scope_ok).is_ok());

    let mut scope_too_deep = TestScope {
        slots: vec![scalar_deep],
        derives: vec![],
    };
    assert_eq!(
        run(&steps, &plan, &mut scope_too_deep),
        Err(Trap::ValueTooDeep { pc: 5 })
    );
}

#[test]
fn missing_jump_target_never_resumes_a_callback() {
    let (plan, _, _) = test_plan();
    let mut scope = TestScope {
        slots: vec![],
        derives: vec![],
    };
    let steps = [Step {
        run: exact_core_eval::op::jump,
        pc: 0,
        operand: usize::MAX as u64,
    }];
    assert_eq!(run(&steps, &plan, &mut scope), Err(Trap::NoResult));
    assert_eq!(
        exact_core_eval::run_marked(&steps, &[], &plan, &mut scope, &[], |_, _, _, _| Ok(None)),
        Err(Trap::NoResult)
    );
}

#[test]
fn a_short_callback_cannot_use_its_callers_operands() {
    let (plan, _, _) = test_plan();
    let mut scope = TestScope {
        slots: vec![],
        derives: vec![],
    };
    for call in [true, false] {
        let mut a = Asm::new();
        let end = a.label();
        a.number(9.0)
            .number(2.0)
            .list(1)
            .each_item(Opcode::Map, end)
            .load_local(0);
        let pc = a.position() as usize;
        let trap = if call {
            a.call(Stdlib::Max);
            Trap::Arity { pc, expected: 2 }
        } else {
            a.list(2);
            Trap::StackUnderflow { pc }
        };
        a.place(end);
        assert_eq!(
            run(&lower(&a.finish()).unwrap(), &plan, &mut scope),
            Err(trap)
        );
    }
}
