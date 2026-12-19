use super::*;

const FEED: &str = r#"type Page = {
  items: number[64],
  after: number?,
}
component App:
  resource feed = read(cursor)
    pages cursor: number
    next page => page.after
    limit 10
    as shape Page
  derive rows = feed.map(page => page.items).flat()
  action advance:
    more feed
  action reload:
    refresh feed
  view:
    column:
      text `${rows.length}` height=24 testId="count"
      list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="list":
        for i in rows key=i:
          view height=24 testId=`row-${i}`
"#;

fn boot_feed(p: &Plan) -> Session {
    const LINKS: crate::Links = crate::Links {
        property_mask: crate::DYNAMIC.property_mask | crate::PAGINATED,
        data: Some(&crate::SOURCES.with_pages()),
        fetches: Some(exact_core_fetch::with_pages(
            exact_core_fetch::FAILURE_RECORDS,
        )),
        ..crate::DYNAMIC
    };
    crate::boot_selected(p, 1, Constraints::new(120 * 64, 120 * 64), "/", 0., LINKS).unwrap()
}

fn count(s: &Session) -> String {
    let node = s.reader().get(s.target("count").unwrap()).unwrap();
    node.text.try_string().unwrap()
}

fn deliver(s: &mut Session, items: std::ops::Range<i32>, cursor: i32) {
    let [work] = s.take_calls().try_into().ok().expect("one page");
    let page = Value::record(vec![
        numbers(items),
        Value::some(Value::Number(cursor.into())),
    ]);
    let delivery = s
        .deliver_answer_at(work.capability, Ok(page), None)
        .unwrap();
    assert!(delivery.answer_committed, "{delivery:?}");
}

#[test]
fn appending_a_page_keys_only_its_items_and_keeps_the_mounted_window() {
    for subject in [
        "rows",
        "feed.map(page => page.items).flat()",
        "rows.slice(0, rows.length)",
    ] {
        let source = FEED.replace("in rows key=", &format!("in {subject} key="));
        let p = Plan::decode(&contract::compile(&source).unwrap().encode()).unwrap();
        let mut s = boot_feed(&p);
        let id = s.target("list").unwrap();
        assert_eq!(count(&s), "0");
        deliver(&mut s, 0..64, 1);
        assert_eq!(count(&s), "64");
        settle(&mut s, id, 240.);
        let mounted = rows(&s, id);
        let mounts = s.list(id).unwrap().mounts.clone();
        #[cfg(debug_assertions)]
        let reads = |s: &Session| {
            s.state
                .as_ref()
                .unwrap()
                .data
                .as_ref()
                .unwrap()
                .page_projections(0)
                .unwrap()
                .full_reads(0)
                .unwrap()
        };
        let mut start = 64;
        for page in 1..10 {
            s.action(ActionsId(0), &[]).unwrap();
            let added = if page == 5 { 0 } else { 64 };
            let before = s.core().table_work().read();
            #[cfg(debug_assertions)]
            let full = reads(&s);
            deliver(&mut s, start..start + added, page + 1);
            #[cfg(debug_assertions)]
            assert_eq!(
                reads(&s) - full,
                usize::from(subject.contains("slice")),
                "{subject}, page {page}"
            );
            let after = s.core().table_work().read();
            start += added;
            assert_eq!(count(&s), start.to_string());
            assert_eq!(s.list(id).unwrap().len(), start as usize);
            assert_eq!(rows(&s, id), mounted);
            assert!(Rc::ptr_eq(&mounts, &s.list(id).unwrap().mounts));
            assert_eq!(s.window_position(id).unwrap().0, 240.);
            if cfg!(debug_assertions) {
                let visits = after.rows_visited - before.rows_visited;
                let keyed = after.keys_compared - before.keys_compared;
                assert_eq!(keyed, added as u64, "{subject}, page {page}");
                assert_eq!(after.rows_rendered, before.rows_rendered);
                // The slice has identical contents and deliberately walks the complete prefix.
                assert_eq!(
                    visits < 64,
                    !subject.contains("slice"),
                    "{subject}, page {page}: {visits}"
                );
            }
            if page == 4 || page == 9 {
                assert_eq!(s.derive(exact_plan::DerivesId(0)), Some(&numbers(0..start)));
                #[cfg(debug_assertions)]
                {
                    let book = s.state.as_ref().unwrap().data.as_ref().unwrap();
                    assert_eq!(
                        book.page_materialized(0),
                        Some(false),
                        "{subject}, page {page}"
                    );
                }
            }
        }
        settle(&mut s, id, f64::from(start * 24));
        assert!(s.target(&format!("row-{}", start - 1)).is_some());
        s.action(ActionsId(1), &[]).unwrap();
        assert_eq!(count(&s), start.to_string());
        deliver(&mut s, 40..55, 1);
        assert_eq!(count(&s), "15");
        assert_eq!(s.derive(exact_plan::DerivesId(0)), Some(&numbers(40..55)));
        assert_eq!(s.list(id).unwrap().len(), 15);
    }
}

#[test]
fn page_counts_follow_the_selected_list_and_clear_with_the_query() {
    let source = FEED
        .replace("  resource feed", "  state enabled = true\n  resource feed")
        .replace("    limit 10", "    limit 10\n    when enabled")
        .replace(
            "  action advance",
            "  derive size = rows.length\n  action advance",
        )
        .replace("  view:", "  action close:\n    enabled = false\n  view:")
        .replace(
            "${rows.length}",
            "${size} ${(size > 2 ? [0, 1] : rows).length} ${[1, 2, 3].map(i => rows).length} ${feed.length}",
        );
    let p = contract::compile(&source).unwrap();
    let mut s = boot_feed(&p);
    assert_eq!(count(&s), "0 0 3 0");
    deliver(&mut s, 0..1, 1);
    assert_eq!(count(&s), "1 1 3 1");
    s.action(ActionsId(0), &[]).unwrap();
    deliver(&mut s, 1..5, 2);
    assert_eq!(count(&s), "5 2 3 2");
    s.action(ActionsId(1), &[]).unwrap();
    deliver(&mut s, 10..15, 1);
    assert_eq!(count(&s), "5 2 3 1");
    assert!(s.target("row-10").is_some());
    assert!(s.target("row-0").is_none());
    s.action(ActionsId(2), &[]).unwrap();
    assert_eq!(count(&s), "0 0 3 0");

    // The gate closure and the first answer settle in the same turn.
    let mut s = boot_feed(&p);
    s.set_slots_direct(&[(exact_plan::SlotsId(0), Value::Bool(false))]);
    deliver(&mut s, 0..1, 1);
    assert_eq!(s.list(s.target("list").unwrap()).unwrap().len(), 0);
    assert_eq!(count(&s), "0 0 3 0");
}

#[test]
fn a_refresh_due_on_the_first_answer_keeps_that_page_visible() {
    let source = FEED
        .replace(
            "  derive rows",
            "  mutation saved as shape number refreshes feed\n  derive rows",
        )
        .replace(
            "  view:",
            "  action save:\n    send saved = write()\n  view:",
        );
    let p = contract::compile(&source).unwrap();
    let mut s = boot_feed(&p);
    let page = s.take_calls().pop().unwrap();
    s.action(ActionsId(2), &[]).unwrap();
    let send = s.take_calls().pop().unwrap();
    // Defer the failed mutation's refresh until the feed reply settles.
    s.core.limits().outcome_records = s.core.outcomes().len() + 1;
    assert!(s
        .settle_reply(send.capability, Ok(Value::Number(1.)), |_, _| Err(
            CoreFault::InvalidPlan
        ))
        .is_err());
    s.core.limits().outcome_records = usize::MAX;
    let value = Value::record(vec![numbers(0..2), Value::NONE]);
    s.settle_work(page.capability, Some(value)).unwrap();
    assert_eq!(s.take_calls().len(), 1);
    assert_eq!(count(&s), "2");
    assert_eq!(s.list(s.target("list").unwrap()).unwrap().len(), 2);
    assert_eq!(s.derive(exact_plan::DerivesId(0)), Some(&numbers(0..2)));
}

#[test]
fn a_repeated_cursor_discards_the_page_before_projecting_its_rows() {
    let (feed, _) = FEED.split_once("  view:").unwrap();
    let source = feed.replace("number[64]", "number[]")
        + r#"  derive reason = match failureMore(feed) { case some(f) => f.code, case none => "" }
  view:
    text `${rows.length} ${reason}` testId="count"
"#;
    let plan = contract::compile(&source).unwrap();
    let mut s = boot_feed(&plan);
    deliver(&mut s, 0..65_532, 1);
    s.action(ActionsId(0), &[]).unwrap();
    // Flattening both pages would cost 65,537 steps.
    deliver(&mut s, 65_532..65_533, 1);
    assert_eq!(count(&s), "65532 pagination");
}

#[test]
fn a_visible_failure_read_must_match_the_failed_end_of_the_feed() {
    let (feed, _) = FEED.split_once("  view:").unwrap();
    let source = feed.to_owned()
        + r#"  derive headError = match failure(feed) { case some(f) => f.message, case none => "" }
  derive tailError = match failureMore(feed) { case some(f) => f.message, case none => "" }
  view:
    column:
      text `${failed(feed)}` testId="head"
      text headError testId="headError"
      text `${failedMore(feed)}` testId="tail"
      text tailError testId="tailError"
"#;
    let p = contract::compile(&source).unwrap();
    let mut s = boot_feed(&p);
    let observed = |s: &Session| {
        ["head", "headError", "tail", "tailError"].map(|id| {
            s.failure_read_target(&[s.target(id).unwrap()], Some(0), None)
                .unwrap()
        })
    };
    let fail = |s: &mut Session, message| {
        let [work] = s.take_calls().try_into().ok().expect("one page");
        let failure = exact_core_data::Failure::new("offline", message, "");
        let result = s
            .deliver_answer_at(work.capability, Err(failure), None)
            .unwrap();
        assert!(result.answer_committed);
        assert_eq!(
            s.failed_resources(),
            [("feed".to_owned(), message.to_owned())]
        );
    };
    deliver(&mut s, 0..2, 1);
    s.action(ActionsId(0), &[]).unwrap();
    fail(&mut s, "tail failed");
    assert_eq!(observed(&s), [false, false, true, true]);
    let (_, failed, current, _, message) = s.resource_snapshot("feed").unwrap();
    assert!(!failed && current && message.is_none());
    s.action(ActionsId(1), &[]).unwrap();
    assert!(s.failed_resources().is_empty());
    assert_eq!(observed(&s), [false; 4]);
    fail(&mut s, "refresh failed");
    assert_eq!(observed(&s), [true, true, false, false]);
}

#[test]
fn appending_a_page_preserves_indices_in_a_window_of_whole_pages() {
    let source = FEED
        .replace("for i in rows", "for page, i in feed")
        .replace("rows.length", "feed.length");
    let p = contract::compile(&source).unwrap();
    let mut s = boot_feed(&p);
    let id = s.target("list").unwrap();
    deliver(&mut s, 0..3, 1);
    let first = s.target("row-0").unwrap();
    for page in 1..10 {
        s.action(ActionsId(0), &[]).unwrap();
        let before = s.core().table_work().read();
        deliver(&mut s, 0..3, page + 1);
        let after = s.core().table_work().read();
        assert_eq!(s.list(id).unwrap().len(), page as usize + 1);
        assert_eq!(count(&s), (page + 1).to_string());
        #[cfg(debug_assertions)]
        {
            let book = s.state.as_ref().unwrap().data.as_ref().unwrap();
            assert_eq!(book.page_materialized(0), Some(false), "page {page}");
        }
        assert_eq!(s.target("row-0"), Some(first));
        if cfg!(debug_assertions) {
            assert_eq!(after.keys_compared - before.keys_compared, 3);
            assert_eq!(after.rows_visited, before.rows_visited);
        }
    }
}

#[test]
fn appending_a_page_numbers_duplicate_keys_across_the_boundary() {
    let p = contract::compile(FEED).unwrap();
    let mut s = boot_feed(&p);
    let id = s.target("list").unwrap();
    deliver(&mut s, 0..4, 1);
    s.action(ActionsId(0), &[]).unwrap();
    deliver(&mut s, 3..5, 2);
    let list = s.list(id).unwrap();
    assert_eq!(list.len(), 6);
    assert_eq!(list.row(3).identity, "n:3");
    assert_eq!(list.row(4).identity, "d1:n:3");
    assert_eq!(list.row(5).identity, "n:4");
}

#[test]
fn appending_a_page_charges_the_retained_keys_before_new_keys() {
    let p = contract::compile(FEED).unwrap();
    for left in [23, 24] {
        let mut s = boot_feed(&p);
        let id = s.target("list").unwrap();
        deliver(&mut s, 0..1, 1);
        s.action(ActionsId(0), &[]).unwrap();
        // Seed a prefix occupying all but one numeric key, or one byte less.
        let region = s.list(id).unwrap().site.region;
        let keys = |s: &Session| {
            let book = s.state.as_ref().unwrap().data.as_ref().unwrap();
            book.page_projections(0)
                .unwrap()
                .keys()
                .unwrap()
                .get(region)
        };
        assert_eq!(keys(&s), Some(24));
        let book = s.state.as_ref().unwrap().data.as_ref().unwrap();
        book.page_projections(0)
            .unwrap()
            .keys()
            .unwrap()
            .record(region, MAX_STRING - left);
        let work = s.take_calls().pop().unwrap();
        let page = Value::record(vec![numbers(1..2), Value::NONE]);
        let result = s.settle_work(work.capability, Some(page));
        if left == 24 {
            result.unwrap();
            assert_eq!(keys(&s), Some(MAX_STRING));
        } else {
            assert!(
                matches!(result, Err(ActionError::Trap(Trap::Reader {cause, ..}))
                if matches!(*cause, Trap::ValueTooLarge { .. }))
            );
            assert_eq!(keys(&s), Some(MAX_STRING - left));
            assert_eq!(count(&s), "1");
            assert_eq!(s.list(id).unwrap().len(), 1);
            assert_eq!(s.derive(exact_plan::DerivesId(0)), Some(&numbers(0..1)));
        }
    }
}

#[test]
fn appending_a_page_in_an_eager_region_only_renders_the_suffix() {
    let source = FEED.replace(
        "list listStyle=\"none\" virtualized=true estimated-item-height=24 height=96 width=120",
        "column",
    );
    let p = contract::compile(&source).unwrap();
    let mut s = boot_feed(&p);
    deliver(&mut s, 0..16, 1);
    let first = s.target("row-0").unwrap();
    for page in 1..10 {
        s.action(ActionsId(0), &[]).unwrap();
        let before = s.core().table_work().read();
        let start = 16 * page;
        deliver(&mut s, start..start + 16, page + 1);
        let after = s.core().table_work().read();
        assert_eq!(s.target("row-0"), Some(first));
        assert!(s.target(&format!("row-{}", start + 15)).is_some());
        if cfg!(debug_assertions) {
            assert_eq!(after.rows_rendered - before.rows_rendered, 16);
            assert_eq!(after.rows_visited, before.rows_visited);
        }
    }
}

#[test]
fn appending_pages_keeps_eager_index_keys_in_place() {
    let source = FEED
        .replace(
            "list listStyle=\"none\" virtualized=true estimated-item-height=24 height=96 width=120",
            "column",
        )
        .replace("for i in rows", "for page, i in feed");
    let p = contract::compile(&source).unwrap();
    let mut s = boot_feed(&p);
    deliver(&mut s, 0..3, 1);
    let first = s.target("row-0").unwrap();
    for page in 1..10 {
        s.action(ActionsId(0), &[]).unwrap();
        let before = s.core().table_work().read();
        deliver(&mut s, 0..3, page + 1);
        let after = s.core().table_work().read();
        assert_eq!(s.target("row-0"), Some(first));
        assert!(s.target(&format!("row-{page}")).is_some());
        if cfg!(debug_assertions) {
            assert_eq!(after.rows_rendered - before.rows_rendered, 1);
            assert_eq!(after.rows_visited, before.rows_visited);
        }
    }
}

#[test]
fn appending_a_page_through_default_list_cells_keeps_the_window() {
    let source = FEED.replace("listStyle=\"none\" ", "");
    let p = contract::compile(&source).unwrap();
    let mut s = boot_feed(&p);
    let id = s.target("list").unwrap();
    deliver(&mut s, 0..64, 1);
    settle(&mut s, id, 240.);
    let mounted = rows(&s, id);
    s.action(ActionsId(0), &[]).unwrap();
    deliver(&mut s, 64..96, 2);
    assert_eq!(s.list(id).unwrap().len(), 96);
    assert_eq!(rows(&s, id), mounted);
}

#[test]
fn a_page_reply_reserves_the_prefix_and_a_refresh_starts_over() {
    let plan = contract::compile(
        r#"type Row = { first: string?, second: string? }
type Page = { rows: Row[][], token: number? }
source read(n: number) -> Page:
  url "https://requests.example/pages/{n}"
component App:
  resource feed = read(cursor ?? 0) pages cursor: number next p => p.token limit 3
  action advance:
    more feed
  action again:
    retry feed
  action reload:
    refresh feed
  view:
    text `${feed.length} ${failedMore(feed)}` testId="count"
"#,
    )
    .unwrap();
    let mut s = boot_feed(&plan);
    // Each shared list counts as 4,096 nodes at every occurrence.
    // The first page and its enclosing chain leave 4,092 nodes.
    let row = Value::record(vec![Value::NONE, Value::NONE]);
    let group = Value::list(vec![row; 1365]);
    let head = Value::record(vec![
        Value::list(vec![group; 4095]),
        Value::some(Value::Number(1.)),
    ]);
    let work = s.take_http().pop().unwrap();
    s.settle_work(work.capability, Some(head)).unwrap();
    let ask = |s: &mut Session, action, n| {
        s.action(ActionsId(action), &[]).unwrap();
        let work = s.take_http().pop().unwrap();
        let json = format!(r#"{{"rows":[[{}]]}}"#, vec!["{}"; n].join(","));
        let answer = s.http_answer(work.capability, json.as_bytes());
        let accepted = answer.is_ok();
        let result = s.deliver_answer_at(work.capability, answer, None).unwrap();
        assert_eq!(result.answer_committed, accepted);
        assert_eq!(result.refused.is_some(), !accepted);
        accepted
    };
    assert!(!ask(&mut s, 0, 1363));
    assert_eq!(count(&s), "1 true");
    assert!(ask(&mut s, 1, 1362));
    assert_eq!(count(&s), "2 false");
    assert!(ask(&mut s, 2, 1363));
    assert_eq!(count(&s), "1 false");
}
