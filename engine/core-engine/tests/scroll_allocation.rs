//! Allocation bounds for routing scroll input and publishing list rows.
use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::*;
use exact_scene::{Item, Node, Producer, Tables, Text};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;
thread_local! {
    static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
}
fn counted() {
    let _ = ALLOCATIONS.try_with(|c| c.set(c.get().map(|n| n + 1)));
}
// SAFETY: every call forwards to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        counted();
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        counted();
        System.realloc(ptr, layout, size)
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

struct Fixed;
impl StyledPlatform for Fixed {
    fn measure(&self, _: &exact_scene::text::Measurement<'_>) -> Metrics {
        Metrics::new(20., 10., 8.)
    }
}

fn source(tab: &str) -> String {
    format!(
        "routes nav\n  {tab}home \"/\"\n    item \"/item/:id\"\n  {tab}away \"/away\"\n  notfound\ncomponent App\n  action open\n    nav = push(nav, \"/item/1\")\n  action pick(name: string)\n    nav = select(nav, name)\n  view\n    main navigationKey=`${{top(nav).id}}`\n      button press=open testId=\"open\"\n        text \"open\"\n      button press=pick(\"home\") testId=\"home\"\n        text \"home\"\n      button press=pick(\"away\") testId=\"away\"\n        text \"away\"\n      for t in nav.tabs key=t.name\n        for e in t.stack key=e.id\n          column navigationKey=`${{e.id}}`\n            if e.name == \"home\"\n              list height=40 overflow-y=\"auto\" testId=\"rows\"\n                text \"row\"\n"
    )
}

/// The same list on a page with no router.
const PLAIN: &str = "component App\n  view\n    main\n      list height=40 overflow-y=\"auto\" testId=\"rows\"\n        text \"row\"\n";

fn find(engine: &mut CoreEngine, id: &str) -> u32 {
    let question = Question::Find { test_id: id.into() };
    match engine.sync(question) {
        Ok(Answered::Node(Some(node))) => node,
        other => panic!("{id}: {other:?}"),
    }
}

fn settle(engine: &mut CoreEngine) {
    while let Some(revision) = engine.take_revision().unwrap() {
        let h = revision.header;
        let shown = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    }
}

fn open(source: &str) -> CoreEngine {
    let plan = contract::compile(source).unwrap();
    let host = HostInputs {
        viewport: Viewport {
            width: 320.,
            height: 640.,
            font: 16.,
        },
        platform: Box::new(Fixed),
        column: exact_kernel_style::style::metrics::Column::Web,
    };
    let mut engine = CoreEngine::new(&plan, 7, host).unwrap();
    engine.open("/").unwrap();
    engine
}

/// The allocations of one scroll turn of the page's list, after `presses` are presented.
fn scroll(source: &str, presses: &[&str], verdict: Verdict) -> usize {
    let mut engine = open(source);
    settle(&mut engine);
    for id in presses {
        let node = find(&mut engine, id);
        engine.post(Event::Press { node });
        assert_eq!(engine.run(), Verdict::Accepted);
    }
    settle(&mut engine);
    let node = find(&mut engine, "rows");
    // The first turns apply what the last revisions left behind and give the turn list room.
    let mut made = 0;
    for _ in 0..8 {
        engine.forget_turns(u64::MAX);
        let event = Event::Scroll {
            node,
            motion: ScrollMotion::Offset(0.),
            position: None,
        };
        ALLOCATIONS.with(|c| c.set(Some(0)));
        engine.post(event);
        let answered = engine.run();
        made = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
        assert_eq!(answered, verdict);
    }
    made
}

#[test]
fn a_clean_scroll_allocates_nothing_for_what_was_visited() {
    let plain = scroll(PLAIN, &[], Verdict::Accepted);
    let mut read = Vec::new();
    for visits in [1, 8, 64] {
        let pushed = vec!["open"; visits];
        // A list of the selected tab under its pushed pages, of the selected tab beside
        // another's, and of a router that declares no tab.
        read.push(scroll(&source("tab "), &pushed, Verdict::Dropped));
        let beside = [&["away"], &*pushed, &["home"]].concat();
        read.push(scroll(&source("tab "), &beside, Verdict::Accepted));
        read.push(scroll(&source(""), &pushed, Verdict::Dropped));
    }
    println!("{plain} without a router; by visits {read:?}");
    let accepted = |at: usize| at % 3 == 1;
    let dropped: Vec<_> = (0..9)
        .filter(|at| !accepted(*at))
        .map(|at| read[at])
        .collect();
    assert!(dropped.iter().all(|n| *n <= plain), "{plain}: {read:?}");
    let taken: Vec<_> = (0..9)
        .filter(|at| accepted(*at))
        .map(|at| read[at])
        .collect();
    assert!(taken.iter().all(|n| *n == plain), "{plain}: {read:?}");
}

fn rows(count: u32) -> Tables {
    let mut tables = Tables {
        roots: vec![1],
        ..Tables::default()
    };
    let mut add = |node, children| {
        tables.items.push(Item {
            node: Node {
                node,
                generation: 1,
                ..Node::default()
            },
            children,
        })
    };
    add(1, (1..=count).map(|i| i * 2).collect());
    for i in 1..=count {
        let node = i * 2 + 1;
        add(node - 1, vec![node]);
        add(node, vec![]);
        tables.sides.texts.insert(
            node.into(),
            (
                Text {
                    node,
                    ..Text::default()
                },
                format!("✉ {i}"),
            ),
        );
    }
    tables
}

#[test]
fn retiring_a_window_packs_removals_without_per_node_allocations() {
    fn retire(count: u32) -> usize {
        let mut producer = Producer::new(1, 1).unwrap();
        let whole = producer.next(rows(count)).unwrap().unwrap();
        producer
            .acknowledge(&exact_scene::Acknowledgement::new(
                1,
                whole.header.revision,
                1,
            ))
            .unwrap();
        let next = rows(64);
        ALLOCATIONS.with(|c| c.set(Some(0)));
        let delta = producer.next(next).unwrap().unwrap();
        let allocated = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
        assert_eq!(delta.removals.len(), 2 * (count as usize - 64));
        assert_eq!(delta.nodes.len(), 1);
        allocated
    }

    let small = retire(128);
    let large = retire(1024);
    println!("retire 128 rows: {small}, 1024 rows: {large}");
    assert!(large <= small + 8);
}

#[test]
fn packing_a_window_allocates_for_arenas_instead_of_each_child_list_and_string() {
    fn pack(count: u32, clone_children: bool, clone_text: bool) -> usize {
        let tables = rows(count);
        let before = tables.clone();
        let mut producer = Producer::new(1, 1).unwrap();
        ALLOCATIONS.with(|c| c.set(Some(0)));
        if clone_children {
            for item in &tables.items {
                std::hint::black_box(item.children.clone());
            }
        }
        if clone_text {
            for (_, text) in tables.sides.texts.values() {
                std::hint::black_box(text.clone());
            }
        }
        let whole = producer.next(tables).unwrap().unwrap();
        let made = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
        assert_eq!(Tables::of(&whole).unwrap(), before);
        made
    }

    let window = pack(128, false, false);
    let long = pack(1024, false, false);
    println!("128 rows: {window}, 1024 rows: {long}");
    let bounded = |n: usize| n <= window + 8;
    assert!(bounded(long));
    assert!(!bounded(pack(1024, true, false)));
    assert!(!bounded(pack(1024, false, true)));
}

#[cfg(exact_native)]
#[test]
fn packing_a_list_change_adds_only_arena_storage_to_the_cost_of_applying_it() {
    let mut producer = Producer::new(1, 1).unwrap();
    let mut consumer = exact_scene::Snapshot::default();
    let mut base = Box::new(rows(0));
    let whole = producer.walked((*base).clone()).unwrap().unwrap();
    consumer.apply(&whole).unwrap();
    producer
        .acknowledge(&exact_scene::Acknowledgement {
            session: 1,
            generation: 1,
            revision: 1,
        })
        .unwrap();
    let staged = rows(1024);
    let children = staged.items[0].children.as_ptr();
    let expected = staged.clone();
    ALLOCATIONS.with(|c| c.set(Some(0)));
    let delta = producer
        .publish_projected_delta(
            &mut base,
            staged,
            |next| {
                (
                    next.items.iter().collect(),
                    std::mem::take(&mut next.sides),
                    vec![],
                )
            },
            |_, _| {},
            |held, mut next, rows, _| {
                next.sides = rows;
                **held = next;
                Ok(())
            },
        )
        .unwrap()
        .unwrap();
    let published = ALLOCATIONS.with(|c| c.replace(Some(0))).unwrap();
    consumer.apply(&delta).unwrap();
    let applied = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
    println!("publish {published}, apply {applied}");
    assert!(published <= applied + 32);
    assert_eq!(base.items[0].children.as_ptr(), children);
    assert_eq!(*base, expected);
    assert_eq!(consumer.tables(), expected);
}

#[cfg(exact_native)]
#[test]
fn editing_a_label_after_a_list_rebind_does_not_copy_host_numbers() {
    fn measure(count: usize) -> usize {
        let source = r#"component App
  state shift = 0
  state n = 0
  action swap
    shift = shift + 2000
  action bump
    n = n + 1
  view
    column
      button testId="swap" press=swap
        text "swap"
      button testId="bump" press=bump
        for j in range(1) key=j + shift
          text n.toString()
      for i in range(SIZE) key=i + shift
        text i.toString()
"#
        .replace("SIZE", &count.to_string());
        let plan = contract::compile(&source).unwrap();
        let mut engine = CoreEngine::new(
            &plan,
            7,
            HostInputs {
                viewport: Viewport {
                    width: 320.,
                    height: 640.,
                    font: 16.,
                },
                platform: Box::new(Fixed),
                column: exact_kernel_style::style::metrics::Column::Web,
            },
        )
        .unwrap();
        engine.open("/").unwrap();
        settle(&mut engine);
        let mut press = |id: &str| {
            let node = find(&mut engine, id);
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            ALLOCATIONS.with(|c| c.set(Some(0)));
            let rev = engine.take_revision().unwrap().unwrap();
            let made = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
            let h = rev.header;
            assert_eq!(
                engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
                Verdict::Accepted
            );
            (rev, made)
        };
        // Replace enough windows that even the edited label occupies a reused slot.
        press("swap");
        press("swap");
        let (window, _) = press("swap");
        let reused = window
            .nodes
            .iter()
            .filter(|row| row.node > exact_core::slot::SLOT_LIMIT)
            .count();
        assert!(reused >= count, "{reused} reused for {count} rows");
        let (first, _) = press("bump");
        let (rev, made) = press("bump");
        assert_eq!(rev.header.whole, 0);
        assert_eq!(rev.texts.len(), 1);
        assert!(rev.texts[0].node > exact_core::slot::SLOT_LIMIT);
        assert_eq!(rev.texts[0].node, first.texts[0].node);
        assert_eq!(rev.utf8, b"2");
        made
    }
    let short = measure(32);
    let long = measure(1024);
    println!("edit after 32 rows: {short}, 1024 rows: {long}");
    assert!(long <= short + 8);
}

#[test]
fn numeric_rows_do_not_allocate_a_size_table_per_record() {
    let source = r#"type Row = {
  cells: number[],
}
component App:
  state count = 0
  derive rows = range(count).map(i => Row(cells=range(100).map(j => i * 100 + j)))
  derive last = match rows.at(count - 1) { case some(row) => match row.cells.at(99) { case some(c) => c, case none => 0 }, case none => 0 }
  action load(n: number):
    count = n
  view:
    column:
      button press=load(10) testId="few":
        text "Few"
      button press=load(100) testId="many":
        text "Many"
      text `${rows.length}` testId="count"
      text `${last}` testId="last"
"#;
    let mut engine = open(source);
    let mut scene = exact_scene::Snapshot::default();
    let present = |engine: &mut CoreEngine, scene: &mut exact_scene::Snapshot| {
        let revision = engine.take_revision().unwrap().unwrap();
        scene.apply(&revision).unwrap();
        let h = revision.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        engine.forget_turns(u64::MAX);
    };
    present(&mut engine, &mut scene);
    let count = find(&mut engine, "count");
    let last = find(&mut engine, "last");
    let mut load = |button, rows: usize| {
        let node = find(&mut engine, button);
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        ALLOCATIONS.with(|c| c.set(Some(0)));
        let verdict = engine.run();
        let made = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
        assert_eq!(verdict, Verdict::Accepted);
        present(&mut engine, &mut scene);
        assert_eq!(scene.row::<Text>(count).unwrap().1, rows.to_string());
        assert_eq!(
            scene.row::<Text>(last).unwrap().1,
            (rows * 100 - 1).to_string()
        );
        made
    };
    let few = load("few", 10);
    let many = load("many", 100);
    println!("numeric rows allocations ten={few} hundred={many}");
    assert!(many <= few + 6 * 90, "ten rows {few}, one hundred {many}");
}
