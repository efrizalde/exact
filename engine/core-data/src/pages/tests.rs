use super::*;
use exact_plan::{asm::Asm, builder::PlanBuilder};

fn feed() -> Plan {
    let mut builder = PlanBuilder::new(0, 0);
    let token = builder.primitive(TypeKind::Number);
    let page = builder.option(token);
    let pages = builder.list_with_maximum(page, core::num::NonZeroU32::new(10));
    let mut param = Asm::new();
    param.load_param(0);
    let value = builder.code(param);
    let key = builder.constant(&Value::list(vec![]));
    let gate = builder.constant(&Value::Bool(true));
    builder.source("load", &[page], page);
    let feed = builder.resource("feed", "load", &[value], pages, None);
    builder.set_resource_gate(feed, gate);
    builder.resource_pages(feed, token, key, value, 10);
    builder.finish().unwrap()
}

#[test]
fn page_plan_needs_a_selected_reader() {
    let plan = feed();
    let lower = READS(
        &plan,
        exact_core_eval::lower,
        None,
        vec![],
        &[],
        None,
        None,
        None,
    );
    assert_eq!(lower.err().as_deref(), Some("link paginated resources"));
}

struct Constant;
impl Scope for Constant {
    fn slot(&mut self, _: exact_plan::SlotsId, pc: usize) -> Result<Value, Trap> {
        Err(Trap::Malformed { pc })
    }
    fn executable(&self, _: u32) -> Option<alloc::rc::Rc<[Step]>> {
        None
    }
    fn cut(&self, _: Option<u32>) -> Option<u16> {
        None
    }
}

fn book(plan: &Plan) -> Box<dyn Book> {
    paginated(false, false, false)(
        plan,
        exact_core_eval::lower,
        None,
        vec![],
        &[],
        None,
        None,
        None,
    )
    .unwrap()
}

#[test]
fn malformed_gate_or_page_key_refuses_the_request_at_its_site() {
    for site in [QuestionSite::Gate, QuestionSite::PageKey] {
        let mut plan = feed();
        let gate = plan.resources[0].gate.start as usize;
        if site == QuestionSite::Gate {
            plan.args[gate].expr = plan.resource_pages[0].query_key_expr;
        } else {
            plan.resource_pages[0].query_key_expr = plan.args[gate].expr;
        }
        let result = book(&plan).ask(
            0,
            &plan,
            exact_core_eval::run,
            &mut Constant,
            Demand::Observe,
            None,
            None,
        );
        assert_eq!(result.err(), Some(Trap::Malformed { pc: 0 }.asking(site)));
    }
}

#[test]
fn ten_app_calls_append_without_reading_the_prefix() {
    use exact_core::door::{CapabilityClass, Completion};
    let plan = feed();
    let mut core = exact_core::CoreSession::new(7);
    let mut book = book(&plan);
    let mut expected = vec![];
    let mut size = exact_core_eval::ValueSize::container();
    let run = exact_core_eval::run;
    for index in 0..10 {
        let demand = if index == 0 {
            Demand::Observe
        } else {
            Demand::More
        };
        let ask = book
            .ask(0, &plan, run, &mut Constant, demand, None, None)
            .unwrap()
            .unwrap();
        let prepared = core
            .turn(|turn| book.prepare(&plan, turn, [(0, ask)].into(), None, &|_| None))
            .unwrap();
        book.install(prepared, 0.);
        let [issued]: [Issued; 1] = book.take_calls().try_into().ok().unwrap();
        let cursor = expected.last().cloned().unwrap_or(Value::NONE);
        assert_eq!(issued.call.args, Value::list(vec![cursor]).to_bytes());
        let page = Value::some(Value::Number((index + 1) as f64));
        let cap = issued.capability;
        assert_eq!(book.page_budget(cap), Some(size.remaining()));
        size.add_value(&page, 0).unwrap();
        let completion = Completion {
            class: CapabilityClass::Resource,
            seq: None,
        };
        let prepared = core
            .deliver(cap.record(), completion, |turn| {
                let question = book
                    .page_answer(0, &plan, run, &mut Constant, Ok(page.clone()))
                    .unwrap();
                assert_eq!(
                    question.appended_page(),
                    (index != 0).then_some((index, &page))
                );
                // A simultaneous demand sees the staged page, including the last one.
                let next = book
                    .ask(
                        0,
                        &plan,
                        run,
                        &mut Constant,
                        Demand::More,
                        Some(&question),
                        None,
                    )
                    .unwrap();
                let pending = next.as_ref().map(|q| {
                    let state = &q.page_change().unwrap().state;
                    state.pending.as_ref().unwrap().index
                });
                assert_eq!(pending, (index < 9).then_some(index + 1));
                book.prepare(&plan, turn, [(0, question)].into(), None, &|_| None)
            })
            .unwrap();
        book.spent(cap, None, Ok(()));
        assert_eq!(book.page_budget(cap), None);
        book.install(prepared, 0.);
        expected.push(page);
        let data = (&*book as &dyn Any)
            .downcast_ref::<Data<false, false, false, true>>()
            .unwrap();
        let live = data.resources[0].pages().unwrap();
        assert_eq!(live.chunks.len(), expected.len());
        assert!(
            live.aggregate.get().is_none(),
            "unexpected full read at page {index}"
        );
    }
    assert_eq!(book.aggregate(0, None), Some(&Value::list(expected)));
    assert!(book
        .ask(0, &plan, run, &mut Constant, Demand::More, None, None)
        .unwrap()
        .is_none());
}

#[test]
fn an_oversized_page_is_rejected_before_its_continuation_runs() {
    let plan = feed();
    let mut pages = Pages::new(
        &plan,
        &plan.resource_pages[0],
        exact_core_eval::lower,
        0,
        BTreeMap::new(),
    )
    .unwrap();
    pages.state.pending = Some(Request {
        generation: 0,
        index: 0,
        cursor: Value::NONE,
    });
    // The shared tree counts as 2^24 - 1 nodes. The page fits on its own,
    // but the enclosing chain costs one more node.
    let mut tree = Value::list(vec![]);
    for _ in 0..23 {
        tree = Value::list(vec![tree.clone(), tree]);
    }
    let page = Value::list(vec![tree]);
    let result = pages.answer(
        &plan,
        |_, _, _| panic!("ran the continuation on an oversized reply"),
        &mut Constant,
        Ok(page),
    );
    assert!(matches!(result, Err(Trap::ValueTooLarge { .. })));
}
