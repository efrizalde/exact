//! Select a GTK resource presenter from the complete plan (LLP 1231.000 D30).
use super::*;

pub fn needs_clock(plan: &Plan) -> bool {
    exact_origin_state::time::reads_wall_clock(plan)
        || plan
            .bindings
            .iter()
            .any(|b| b.kind == BindingKind::Prop && b.id == PropId::Datetime as u16)
}

/// A read of exactActivities never grants authority to send.
pub fn sends(plan: &Plan) -> bool {
    use exact_plan::{Opcode, StrId};
    let mut found = false;
    if !plan.mutations.is_empty() {
        plan.each_code(&mut |code| {
            found |= exact_plan::bytecode::instructions(plan.code(code))
                .flatten()
                .any(|i| i.op == Opcode::Send && is_send(plan.str(StrId(i.args[1] as u32))));
        });
    }
    found
}

pub fn is_send(name: &str) -> bool {
    matches!(name, "startActivity" | "updateActivity" | "endActivity")
}

/// Only the resource families participate. The product must still prove every
/// required query, activity placement and installed field before opening.
pub fn select(plan: &Plan) -> Option<Provider> {
    let queries = exact_core_plan::has_app_sources(plan);
    match (sends(plan), queries) {
        #[cfg(feature = "activity-queries")]
        (true, true) => Some(Provider::ActivityQueries),
        #[cfg(feature = "activities")]
        (true, false) => Some(Provider::Activities),
        #[cfg(feature = "query-clock")]
        (false, true) if needs_clock(plan) => Some(Provider::TimedQueries),
        #[cfg(feature = "queries")]
        (false, true) if !needs_clock(plan) => Some(Provider::Queries),
        (false, false) if needs_clock(plan) => Some(Provider::TimedFacts),
        (false, false) if delivery::requested(plan) => Some(Provider::Facts),
        _ => None,
    }
}

pub(super) fn check(app: &App, plan: &Plan) -> Result<bool, String> {
    match &app.payload {
        Some(Payload::Facts(_)) => {}
        #[cfg(feature = "queries")]
        Some(Payload::Queries(_)) => {}
        #[cfg(feature = "activities")]
        Some(Payload::Activities(_)) => {}
        #[cfg(feature = "activity-queries")]
        Some(Payload::ActivityQueries(..)) => {}
        _ => return Ok(false),
    }
    let provider = app.provider(plan);
    #[cfg(feature = "drawing-activities")]
    let provider = if provider.has_drawing() {
        Provider::ActivityQueries
    } else {
        provider
    };
    if select(plan) != Some(provider) {
        return Err("Linux presenter does not match the plan's services".into());
    }
    Ok(needs_clock(plan))
}

#[cfg(all(test, feature = "queries"))]
#[test]
fn seeded_clock_never_downgrades_a_timed_query_to_an_untimed_worker() {
    use exact_plan::{builder::PlanBuilder, BindingsRow, TypeKind, Value};
    let mut b = PlanBuilder::new(0, 0);
    let number = b.primitive(TypeKind::Number);
    b.source("train", &[], number);
    b.resource("next", "train", &[], number, None);
    assert_eq!(select(b.plan()), Some(Provider::Queries));
    let countdown = BindingsRow {
        kind: BindingKind::Prop,
        id: PropId::Datetime as u16,
        expr: b.constant(&Value::Number(1700000300000.)),
        written: true,
    };
    b.node(NodeType::Text as u8, None, None, 0, &[countdown], &[], None);
    #[cfg(feature = "query-clock")]
    assert_eq!(select(b.plan()), Some(Provider::TimedQueries));
    #[cfg(not(feature = "query-clock"))]
    assert_eq!(select(b.plan()), None);
}
