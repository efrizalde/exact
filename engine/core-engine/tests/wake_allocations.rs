//! LLP 1172.008.001 D1: an unrelated edit and an idle take cost a page of a thousand screen
//! holders what they cost the same page holding none. Neither judges a holder or copies
//! the holder index.
#![cfg(feature = "development")]
use exact_core_engine::{Compiled, CoreEngine};
use exact_engine_api::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;
thread_local! {
    static COUNT: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}
fn counted(bytes: usize) {
    let _ = COUNT.try_with(|c| c.set(c.get().map(|(n, b)| (n + 1, b + bytes))));
}
// SAFETY: every call forwards to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        counted(layout.size());
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        counted(size);
        System.realloc(ptr, layout, size)
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

/// The allocations and bytes of `run`.
fn measured(run: impl FnOnce()) -> (usize, usize) {
    COUNT.with(|c| c.set(Some((0, 0))));
    run();
    COUNT.with(|c| c.take()).unwrap()
}

fn present(engine: &mut CoreEngine) {
    while let Some(revision) = engine.take_revision().unwrap() {
        let h = revision.header;
        let shown = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    }
}

/// The cost of a renamed label and of an idle take, with `rows` columns binding `request`.
fn costs(request: &str, rows: usize) -> [(usize, usize); 2] {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("app.contract");
    std::fs::write(
        &entry,
        format!(
            "component App\n  state label = \"x\"\n  action rename\n    label = label + \"y\"\n  view\n    column\n      button \"Rename\" press=rename testId=\"rename\"\n      text label\n      for i in range({rows}) key=i\n        column {request} height=1\n"
        ),
    )
    .unwrap();
    let app = Compiled::new(&entry).unwrap();
    let mut engine = CoreEngine::compiled(&app, 1).unwrap();
    engine.open("/").unwrap();
    present(&mut engine);
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "rename".into(),
    }) else {
        panic!("no rename button");
    };
    // A first edit settles what the engine keeps between turns.
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    present(&mut engine);
    let holders = engine.wakelock();
    assert_eq!(holders.held, request == r#"wakelock="screen""#);
    let orientation = engine.orientationlock();
    if request.starts_with("orientationlock") {
        assert_eq!(orientation.mask, 12);
    }
    let visits = engine.wake_visits();
    let edit = measured(|| {
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        present(&mut engine);
    });
    let idle = measured(|| present(&mut engine));
    assert_eq!(
        engine.wake_visits(),
        visits,
        "{request}: a holder was judged"
    );
    assert_eq!(engine.wakelock(), holders);
    assert_eq!(engine.orientationlock(), orientation);
    [edit, idle]
}

#[test]
fn an_unrelated_edit_costs_a_thousand_holders_nothing() {
    let held = costs(r#"wakelock="screen""#, 1000);
    let none = costs(r#"wakelock="none""#, 1000);
    for (what, (held, none)) in ["edit", "idle take"]
        .into_iter()
        .zip(held.into_iter().zip(none))
    {
        // A copy of the index would be thousands of allocations and hundreds of kilobytes.
        assert!(
            held.0 <= none.0 + 8 && held.1 <= none.1 + 1024,
            "{what}: {held:?} with holders, {none:?} without"
        );
    }
}

#[test]
fn orientation_adds_no_allocations_to_a_label_edit_or_idle_take() {
    for rows in [100, 1000] {
        let plain = costs("", rows);
        let locked = costs(r#"orientationlock="landscape""#, rows);
        eprintln!("{rows} rows, edit and idle (allocations, bytes) with locks {locked:?}, without {plain:?}");
        assert_eq!(locked, plain);
        assert_eq!(locked[1], (0, 0));
    }
}
