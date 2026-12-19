use super::*;
use alloc::vec;
use exact_plan::{asm::Asm, builder::PlanBuilder, Opcode, Stdlib, TypeKind};

fn plan(copy: bool) -> Plan {
    let mut b = PlanBuilder::new(0, 0);
    let number = b.primitive(TypeKind::Number);
    let cursor = b.option(number);
    let items = b.list(number);
    let page = b.record("Page", &[("items", items), ("after", cursor)]);
    let pages = b.list_with_maximum(page, core::num::NonZeroU32::new(10));
    let mut arg = Asm::new();
    arg.load_param(0);
    let arg = b.code(arg);
    let key = b.constant(&Value::list(vec![]));
    let mut next = Asm::new();
    next.load_param(0).field(1);
    let next = b.code(next);
    b.source("load", &[cursor], page);
    let feed = b.resource("feed", "load", &[arg], pages, None);
    b.resource_pages(feed, number, key, next, 10);
    let mut body = Asm::new();
    let end = body.label();
    body.load_resource(feed)
        .each_item(Opcode::Map, end)
        .load_local(0)
        .field(0);
    body.place(end).call(Stdlib::Flat);
    if copy {
        body.number(0.).number(1.).call(Stdlib::Slice);
    }
    let body = b.code(body);
    b.derive("rows", items, body);
    b.finish().unwrap()
}

fn project(cache: &Cache, page: &Value, previous: usize) -> Result<Costs, Trap> {
    let mut size = cache.prefix_size(previous);
    size.add_value(page, 0)?;
    cache.project(page, previous, size)
}

#[test]
fn the_flattened_derive_pays_the_same_list_steps_as_map_then_flat() {
    assert!(page_derive(&plan(true), 0).is_none());
    let plan = plan(false);
    assert_eq!(page_derive(&plan, 0).unwrap().resource, 0);
    let mut cache = Cache::new(group_views(&plan).remove(&0).unwrap_or_default());
    let page = |n| Value::record(vec![Value::list(vec![Value::Number(7.); n]), Value::NONE]);
    let first = project(&cache, &page(65_531), 0).unwrap();
    cache.install(first);
    assert!(project(&cache, &page(1), 1).is_ok());
    assert!(matches!(
        project(&cache, &page(2), 1),
        Err(Trap::IterationLimit { .. })
    ));
    assert!(project(&cache, &page(2), 0).is_ok());
}

#[test]
fn an_append_defers_releasing_the_full_prefix_but_a_reset_drops_it() {
    let mut cache = Cache::new(group_views(&plan(false)).remove(&0).unwrap_or_default());
    let page = Value::record(vec![Value::list(vec![Value::Number(9.)]), Value::NONE]);
    let costs = project(&cache, &page, 0).unwrap();
    cache.install(costs);
    let pages = Value::list(vec![page]);
    assert_eq!(
        cache.committed(0, &pages),
        Some(&Value::list(vec![Value::Number(9.)]))
    );
    cache.invalidate(false);
    assert!(cache.views[&0].value.get().is_none());
    assert!(cache.views[&0].previous.borrow().is_some());
    cache.invalidate(true);
    assert!(cache.views[&0].previous.borrow().is_none());
    assert_eq!(
        cache.committed(0, &Value::list(vec![])),
        Some(&Value::list(vec![]))
    );
}
