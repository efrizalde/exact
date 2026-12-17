//! Equal argument and parameter runs share one span; unequal runs stay apart,
//! and the shared plan decodes to the same plan.

use exact_plan::builder::PlanBuilder;
use exact_plan::{ArgsRange, EventKind, ParamsRange, Plan, TypeKind, Value};

#[test]
fn equal_runs_share_one_span_and_unequal_runs_stay_apart() {
    let mut b = PlanBuilder::new(1, 2);
    let number = b.primitive(TypeKind::Number);
    let string = b.primitive(TypeKind::String);
    let [one, two] = [1.0, 2.0].map(|n| b.constant(&Value::Number(n)));
    let body = b.constant(&Value::Unit);
    let pair = [("a", number), ("b", string)];
    let first = b.action("first", &pair, &[], body);
    let second = b.action("second", &pair, &[], body);
    b.action("swapped", &[("b", string), ("a", number)], &[], body);
    let root = b.node(0, None, None, 0, &[], &[], None);
    let (run, reversed) = ([one, two], [two, one]);
    let handlers = [
        (EventKind::Press, first, &run[..]),
        (EventKind::Press, second, &run[..]),
        (EventKind::Press, first, &reversed[..]),
    ];
    b.node(1, Some(root), None, 0, &[], &handlers, None);
    b.node(1, Some(root), None, 1, &[], &handlers[..1], None);
    let plan = b.finish().unwrap();

    let args: Vec<ArgsRange> = plan.handlers.iter().map(|h| h.args).collect();
    let shared = ArgsRange { start: 0, len: 2 };
    let apart = ArgsRange { start: 2, len: 2 };
    assert_eq!(args, [shared, shared, apart, shared]);
    assert_eq!(plan.args.len(), 4);

    let params: Vec<ParamsRange> = plan.actions.iter().map(|a| a.params).collect();
    let shared = ParamsRange { start: 0, len: 2 };
    let apart = ParamsRange { start: 2, len: 2 };
    assert_eq!(params, [shared, shared, apart]);
    assert_eq!(plan.params.len(), 4);

    let bytes = plan.encode();
    let decoded = Plan::decode(&bytes).unwrap();
    assert_eq!(decoded.encode(), bytes);
    let [a, b] = [0, 1].map(|i| plan.arg(plan.handlers[3].args.iter().nth(i).unwrap()).expr);
    assert_eq!([a, b], [one, two]);
}
