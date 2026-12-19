use super::*;
use exact_engine_api::{Measurement, Metrics, DEFAULT_VIEWPORT};
use exact_origin_start::Progress;
use exact_store_api::StoreDirectory;
use std::{path::Path, sync::mpsc};

pub(crate) fn notebook_app() -> contract::CompiledCollection {
    if cfg!(all(
        feature = "projected-order",
        not(feature = "notebook-write-stamps")
    )) {
        return notebook("  order (id desc)\n");
    }
    let path = if cfg!(feature = "notebook-write-stamps") {
        "../../apps/notes/fixtures/local/app.contract"
    } else {
        "../tool/tests/origin/default-order/app.contract"
    };
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    contract::compile_path_collection_mapped(&source).unwrap()
}

/// The product the generator makes for `envelope`: these typed links and the clock entries
/// its plan needs.
pub(crate) fn product(envelope: &[u8], links: OriginRegistry) -> Product {
    let opened = CollectionPlan::decode(envelope, Admission::Open).unwrap();
    Product::new(links, ClockEntries::for_plan(&opened))
}

#[cfg(target_os = "linux")]
pub(super) fn draw_key(key: &mut [u8]) {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")
        .and_then(|mut source| source.read_exact(key))
        .expect("the secure source refused an origin key");
}

pub(crate) struct Styled;

impl StyledPlatform for Styled {
    fn measure(&self, _: &Measurement<'_>) -> Metrics {
        Metrics {
            width: 40.,
            height: 45.,
            baseline: 24.,
        }
    }
}

#[test]
fn a_stale_registry_refuses_before_leasing_the_notebook_partition() {
    let app = notebook_app();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().canonicalize().unwrap().join("notebook");
    let (wake, wakes) = mpsc::channel();
    let start = |registry| {
        let wake = wake.clone();
        collection::start(
            app.envelope.clone(),
            path.clone(),
            1,
            Box::new(Styled),
            DEFAULT_VIEWPORT,
            Duration::from_secs(10),
            Box::new(move || {
                let _ = wake.send(());
            }),
            {
                let envelope = app.envelope.clone();
                move || product(&envelope, registry)
            },
            #[cfg(feature = "startup-probe")]
            Default::default(),
        )
    };
    let refused = start(OriginRegistry::core())
        .err()
        .expect("refuse before launch");
    assert_eq!(refused.name, app.plan.declaration().name);
    assert!(matches!(refused.why, Why::Engine(reason) if reason.contains("lists")));
    assert!(!path.exists());

    // Notebook reads only the runner's clock, so its registry selects no request entry.
    let mut registry = OriginRegistry::core();
    registry.select_lists();
    let mut starting = start(registry).unwrap().joining();
    loop {
        wakes.recv_timeout(Duration::from_secs(10)).unwrap();
        match starting.pump() {
            Progress::Waiting(next) => starting = next,
            Progress::Ready(live) => {
                drop(live);
                break;
            }
            Progress::Refused(why) => panic!("{}", why.message()),
        }
    }
    let partition = collection_partition(&app.plan.plan().app_id, &app.plan.declaration().name);
    let directory = NativeDirectory::new(partition, Default::default());
    let handle = directory
        .open(&path, 1)
        .expect("the first valid launch takes epoch one");
    directory.close(handle).unwrap();
}

/// Notebook compiled from a copy whose order line is `order`, under the app's own id.
fn notebook(order: &str) -> contract::CompiledCollection {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/fixtures/local");
    let copy = tempfile::tempdir().unwrap();
    std::fs::copy(app.join("app.json"), copy.path().join("app.json")).unwrap();
    let source = std::fs::read_to_string(app.join("app.contract")).unwrap();
    let declared = source
        .lines()
        .filter(|line| line.starts_with("  order ("))
        .count();
    assert_eq!(declared, 1, "Notebook declares one order");
    let source: String = source
        .split_inclusive('\n')
        .map(|line| {
            if line.starts_with("  order (") {
                order
            } else {
                line
            }
        })
        .collect();
    std::fs::write(copy.path().join("app.contract"), source).unwrap();
    contract::compile_path_collection_mapped(&copy.path().join("app.contract")).unwrap()
}

/// A list without seek and no request entry: the clock fixture's `exactTime()` is the
/// runner's own answer.
#[cfg(not(feature = "startup-probe"))]
pub(crate) fn listing() -> OriginRegistry {
    let mut registry = OriginRegistry::core();
    registry.select_lists();
    registry
}

#[cfg(not(feature = "startup-probe"))]
type Start = fn(
    Vec<u8>,
    PathBuf,
    u64,
    Box<dyn StyledPlatform>,
    Viewport,
    Duration,
    Box<dyn Fn() + Send + Sync>,
    Box<dyn FnOnce() -> Product>,
) -> Result<Starting<OriginEngine>, StartRefused>;

#[cfg(not(feature = "startup-probe"))]
fn started_with(
    start: Start,
    envelope: &[u8],
    registry: fn() -> OriginRegistry,
) -> (Option<StartRefused>, bool) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().canonicalize().unwrap().join("notebook");
    let (wake, wakes) = mpsc::channel();
    let starting = start(
        envelope.to_vec(),
        path.clone(),
        1,
        Box::new(Styled),
        DEFAULT_VIEWPORT,
        Duration::from_secs(10),
        Box::new(move || {
            let _ = wake.send(());
        }),
        Box::new({
            let envelope = envelope.to_vec();
            move || product(&envelope, registry())
        }),
    );
    let mut starting = match starting {
        Ok(starting) => starting.joining(),
        Err(refused) => return (Some(refused), path.exists()),
    };
    loop {
        wakes.recv_timeout(Duration::from_secs(10)).unwrap();
        match starting.pump() {
            Progress::Waiting(next) => starting = next,
            Progress::Ready(live) => {
                drop(live);
                return (None, path.exists());
            }
            Progress::Refused(why) => panic!("{}", why.message()),
        }
    }
}

#[cfg(not(feature = "startup-probe"))]
/// Start `envelope` in a fresh directory with `start`, returning the refusal or pumping the
/// start to ready; the directory exists afterwards only when the writer took its lease.
fn started(start: Start, envelope: &[u8]) -> (Option<StartRefused>, bool) {
    started_with(start, envelope, listing)
}

#[cfg(not(feature = "startup-probe"))]
#[test]
fn each_selection_starts_its_own_order_and_refuses_the_other_before_the_lease() {
    let flat: Start = |e, p, s, pl, v, si, w, r| {
        start_with_registry(e, p, s, pl, v, si, w, move || r().as_flat())
    };
    let projected: Start = |e, p, s, pl, v, si, w, r| {
        collection::projected(collection::PROJECTED, e, p, s, pl, v, si, w, r)
    };
    let ascending = notebook("  order (id)\n");
    let descending = notebook("  order (id desc)\n");
    for (envelope, plan) in [(&ascending, false), (&descending, true)] {
        assert_eq!(
            plan,
            envelope.plan.declaration().projected_order().is_some()
        );
        for (selected, start) in [(false, flat), (true, projected)] {
            let (refused, leased) = started(start, &envelope.envelope);
            if selected == plan {
                let refused = refused.map(|refused| refused.message());
                assert!(
                    refused.is_none() && leased,
                    "the {selected} selection: {refused:?}"
                );
                continue;
            }
            let refused = refused.expect("a mismatched selection was started");
            eprintln!("selection {selected}, plan {plan}: {}", refused.message());
            assert_eq!(refused.name, "notes");
            assert!(
                refused.message().contains("regenerate its product links"),
                "{}",
                refused.message()
            );
            assert!(!leased, "a mismatched selection took the lease");
        }
    }
}

#[cfg(not(feature = "startup-probe"))]
#[test]
fn a_selection_that_disagrees_with_the_plan_is_refused_by_name_before_linking() {
    let projected: Start = |e, p, s, pl, v, si, w, r| {
        collection::projected(collection::PROJECTED, e, p, s, pl, v, si, w, r)
    };
    let stamped: Start = |e, p, s, pl, v, si, w, r| {
        collection::projected(CollectionLinks::NOTEBOOK, e, p, s, pl, v, si, w, r)
    };
    let eligible = notebook("  order (updatedAt desc)\n");
    let ineligible = notebook("  order (id desc)\n");
    fn lists_only() -> OriginRegistry {
        let mut registry = OriginRegistry::core();
        registry.select_lists();
        registry
    }
    for (start, app, registry) in [
        (projected, &eligible, listing as fn() -> OriginRegistry),
        (projected, &eligible, lists_only as fn() -> OriginRegistry),
        (stamped, &ineligible, listing as fn() -> OriginRegistry),
    ] {
        let (refused, leased) = started_with(start, &app.envelope, registry);
        let refused = refused.expect("mismatched stamp links were accepted");
        assert_eq!(refused.name, "notes");
        assert!(
            matches!(
                refused.why,
                Why::Store(exact_partition_writer::Refused::Partition(
                    exact_collection_door::OriginRefusal::ProductLinks { ref name }
                )) if name.as_ref() == "notes"
            ),
            "{refused:?}"
        );
        assert!(!leased, "mismatched stamp links opened the directory");
    }
}

/// Notebook's ordinary product binds the wall and elapsed openers and no wake. Given a plan
/// that schedules a timer it would never wake, so the start refuses it before the lease.
#[cfg(not(feature = "startup-probe"))]
#[test]
fn a_product_without_the_wake_refuses_a_timer_plan_before_the_lease() {
    let view = "  view:\n";
    assert_eq!(CLOCK_FIXTURE.matches(view).count(), 1);
    let timer = "  state fired = false\n  action tick\n    fired = true\n  task wait when !fired key=fired\n    after(250, tick)\n  view:\n";
    let app = clock_fixture(&CLOCK_FIXTURE.replace(view, timer));
    let ordinary = ClockEntries {
        wake: false,
        ..ClockEntries::for_plan(&app.plan)
    };
    assert_eq!(
        ClockEntries::for_plan(&clock_fixture(CLOCK_FIXTURE).plan),
        ordinary
    );
    let start = |clock: ClockEntries| {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().canonicalize().unwrap().join("timer");
        let started = collection::projected(
            CollectionLinks::for_admitted_plan(&app.plan),
            app.envelope.clone(),
            path.clone(),
            1,
            Box::new(Styled),
            DEFAULT_VIEWPORT,
            Duration::from_secs(10),
            Box::new(|| {}),
            move || Product::new(listing(), clock),
        );
        (started.err(), path.exists())
    };
    let (refused, leased) = start(ordinary);
    let refused = refused.expect("a product with no wake started a timer plan");
    assert_eq!(
        refused.message(),
        "collection \"notes\": regenerate its product links from the admitted plan"
    );
    assert!(!leased, "the refused start leased the directory");
    // The product the generator makes for this plan binds the wake, and starts.
    let (refused, _) = start(ClockEntries::for_plan(&app.plan));
    assert!(
        refused.is_none(),
        "{:?}",
        refused.map(|refused| refused.message())
    );
}

/// A request link that classifies no account resource refuses a plan with a
/// credentialed fetch before the writer starts: the partition's first epoch
/// is still the next launch's.
#[test]
fn an_unclassifying_request_link_refuses_a_credentialed_plan_before_leasing() {
    let notebook = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/fixtures/local");
    let source = std::fs::read_to_string(notebook.join("app.contract")).unwrap();
    let anchor = "component Notebook:\n  state draft = \"\"\n";
    assert_eq!(source.matches(anchor).count(), 1);
    let profile = "type Profile = {\n  subject: string,\n}\n\nsource whoAmI() -> Profile:\n  url \"https://example.test/me\"\n  header \"Authorization\" \"Bearer test\"\n\n";
    let resource = "  resource profile = whoAmI() as shape Profile else empty(subject=\"\")\n";
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let entry = root.join("app.contract");
    std::fs::write(
        &entry,
        source.replacen(anchor, &format!("{profile}{anchor}{resource}"), 1),
    )
    .unwrap();
    std::fs::copy(notebook.join("app.json"), root.join("app.json")).unwrap();
    let app = contract::compile_path_collection_mapped(&entry).unwrap();
    assert!(app.plan.plan().needs_account_classification());
    let path = root.join("notebook");
    let (wake, wakes) = mpsc::channel();
    let start = |account: bool| {
        let mut registry = OriginRegistry::core();
        registry.select_lists();
        if account {
            registry.select_account_requests();
        } else {
            registry.select_requests();
        }
        let wake = wake.clone();
        let product = Product::for_plan(&app.plan, registry);
        start_with_registry(
            app.envelope.clone(),
            path.clone(),
            1,
            Box::new(Styled),
            DEFAULT_VIEWPORT,
            Duration::from_secs(10),
            Box::new(move || {
                let _ = wake.send(());
            }),
            move || product,
            #[cfg(feature = "startup-probe")]
            Default::default(),
        )
    };
    let refused = start(false).err().expect("refuse before launch");
    assert!(
        matches!(&refused.why, Why::Engine(reason) if reason.contains("account resource classification")),
        "{refused}"
    );
    assert!(!path.exists());
    assert!(
        wakes.try_recv().is_err(),
        "the refused launch woke no writer"
    );

    // The account row's link launches the same plan, and that launch is the first.
    let mut starting = start(true).unwrap().joining();
    loop {
        wakes.recv_timeout(Duration::from_secs(10)).unwrap();
        match starting.pump() {
            Progress::Waiting(next) => starting = next,
            Progress::Ready(live) => {
                drop(live);
                break;
            }
            Progress::Refused(why) => panic!("{}", why.message()),
        }
    }
    let partition = collection_partition(&app.plan.plan().app_id, &app.plan.declaration().name);
    let directory = NativeDirectory::new(partition, Default::default());
    let handle = directory
        .open(&path, 1)
        .expect("the first valid launch takes epoch one");
    directory.close(handle).unwrap();
}

#[test]
fn apple_admits_account_envelopes_with_the_generated_reader_and_order_links() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contract/tests/fixtures/account");
    let source = std::fs::read_to_string(fixture.join("app.contract")).unwrap();
    let manifest = std::fs::read(fixture.join("app.json")).unwrap();
    assert_eq!(source.matches("order (id)").count(), 1);
    for (order, projected) in [("order (id)", false), ("order (title desc)", true)] {
        let app = tempfile::tempdir().unwrap();
        let root = app.path().canonicalize().unwrap();
        let entry = root.join("app.contract");
        std::fs::write(&entry, source.replace("order (id)", order)).unwrap();
        std::fs::write(root.join("app.json"), &manifest).unwrap();
        let compiled = contract::compile_path_collection_mapped(&entry).unwrap();
        assert_eq!(
            compiled.plan.declaration().projected_order().is_some(),
            projected
        );
        let path = root.join("stores/notes");
        let clock = ClockEntries::for_plan(&compiled.plan).bits();
        let product = || unsafe {
            let links = create_links(clock);
            exact_origin_links_lists(links);
            exact_origin_links_requests(links);
            exact_origin_links_requests_account(links);
            if projected {
                exact_origin_links_projected(links);
                exact_origin_links_account_projected(links);
            } else {
                let product = &mut *links.cast::<Product>();
                product.product_links = ProductLinks {
                    collection: CollectionLinks::FLAT,
                    writer: None,
                };
                exact_origin_links_account(links);
            }
            let mut product = Product::take(links);
            product.wakes = product.clock.wake;
            product
        };
        let reason = start_with_registry(
            compiled.envelope,
            path.clone(),
            1,
            Box::new(Styled),
            DEFAULT_VIEWPORT,
            Duration::from_secs(10),
            Box::new(|| panic!("a refused launch must never start the writer")),
            product,
            #[cfg(feature = "startup-probe")]
            Default::default(),
        )
        .err()
        .expect("the installation directory cannot open an account");
        assert_eq!(reason.why, Why::AccountDirectory);
        assert!(
            reason.message().contains("account-capable directory"),
            "{reason}"
        );
        assert!(!path.parent().unwrap().exists());
    }
}

/// The archive's own wake entry is checked as the product's clock entries are, through the
/// exported constructor: an archive built with `timer` refuses the product generated for an
/// untimed plan, and one built without it the product for a timed plan, before the lease.
/// The product generated for the plan the archive matches is admitted, with no request
/// entry.
#[cfg(not(feature = "startup-probe"))]
#[test]
fn a_product_whose_wake_differs_from_its_archive_refuses_before_the_lease() {
    let view = "  view:\n";
    let timer = "  state fired = false\n  action tick\n    fired = true\n  task wait when !fired key=fired\n    after(250, tick)\n  view:\n";
    let base = if cfg!(feature = "notebook-write-stamps") {
        CLOCK_FIXTURE.to_owned()
    } else if cfg!(feature = "projected-order") {
        CLOCK_FIXTURE.replace("  order (updatedAt desc)\n", "  order (id desc)\n")
    } else {
        CLOCK_FIXTURE.replace("  order (updatedAt desc)\n", "  order (id)\n")
    };
    assert_eq!(base.matches(view).count(), 1);
    let timed = clock_fixture(&base.replacen(view, timer, 1));
    let untimed = clock_fixture(&base);
    let start = |app: &contract::CompiledCollection| {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().canonicalize().unwrap().join("timer");
        let bits = ClockEntries::for_plan(&app.plan).bits();
        let started = start_with_registry(
            app.envelope.clone(),
            path.clone(),
            1,
            Box::new(Styled),
            DEFAULT_VIEWPORT,
            Duration::from_secs(10),
            Box::new(|| {}),
            move || unsafe {
                let raw = crate::create_links(bits);
                crate::exact_origin_links_lists(raw);
                Product::take(raw)
            },
        );
        (
            started.err().map(|refused| refused.message()),
            path.exists(),
        )
    };
    let (other, own) = if cfg!(feature = "timer") {
        (&untimed, &timed)
    } else {
        (&timed, &untimed)
    };
    let (refused, leased) = start(other);
    assert_eq!(
        refused.as_deref(),
        Some("collection \"notes\": regenerate its product links from the admitted plan")
    );
    assert!(!leased, "the refused start leased the directory");
    assert_eq!(start(own).0, None);
}

pub(crate) const CLOCK_FIXTURE: &str = r#"type Note = {
  id: string,
  updatedAt: number,
}
collection notes: Note key id origin:
  order (updatedAt desc)
type Clock = {
  epochAtZero: number,
  utcOffset: number,
  locale: string,
}
component App:
  resource wall = exactTime() as shape Clock
  state sampled = 0
  action sample:
    sampled = performanceNow()
  action write:
    write added = notes.add(Note(updatedAt=sampled))
  view:
    column:
      button "Sample" press=sample testId="sample"
      list virtualized=true height=384 estimated-item-height=48:
        for n in notes:
          row height=48:
            text n.id
"#;

pub(crate) fn clock_fixture(source: &str) -> contract::CompiledCollection {
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("app.contract");
    std::fs::write(&source_path, source).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/fixtures/local/app.json"),
        dir.path().join("app.json"),
    )
    .unwrap();
    contract::compile_path_collection_mapped(&source_path).unwrap()
}

fn clock_engine(app: &contract::CompiledCollection) -> Collecting {
    struct Measure;
    impl exact_engine_api::Platform for Measure {
        fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
            Metrics {
                width: size,
                height: size,
                baseline: size,
            }
        }
    }
    Collecting::new_selected(
        &app.envelope,
        1,
        Box::new(Measure),
        DEFAULT_VIEWPORT,
        CollectionLinks::for_admitted_plan(&app.plan),
        Origin {
            app_id: app.plan.plan().app_id.clone(),
            epoch: 1,
            draws: Draws::Live(Box::new(|| [0; 16])),
        },
    )
    .unwrap()
}

#[test]
fn clocked_origin_open_uses_the_first_supplied_exact_time_answer() {
    use exact_origin_state::time::{launching_with, Launch, Place, WallTime};
    use exact_plan::Value;
    let app = clock_fixture(CLOCK_FIXTURE);
    let mut engine = clock_engine(&app);
    let facts = Launch {
        time: Some(WallTime {
            epoch_at_zero: 10_000_000.,
            utc_offset: 120.,
        }),
        place: Some(Place {
            locale: "fr-FR".into(),
            ..Place::default()
        }),
        ..Launch::NONE
    };
    launching_with(facts, || {
        clock::open_clocked(
            &mut engine,
            "/",
            clock::monotonic(),
            std::time::SystemTime::now,
            None,
        )
    })
    .unwrap();
    assert_eq!(
        engine.resource("wall"),
        Some(&Value::record(vec![
            Value::Number(10_000_000.),
            Value::Number(120.),
            Value::str("fr-FR"),
        ])),
    );
}

#[test]
fn fallback_wall_sample_excludes_the_pause_since_elapsed_start() {
    use exact_engine_api::{Answered, Engine, Event, Question};
    use exact_plan::Value;
    use std::{cell::Cell, rc::Rc};

    let mut engine = clock_engine(&clock_fixture(CLOCK_FIXTURE));
    let elapsed = Rc::new(Cell::new(0.));
    let sample = elapsed.clone();
    clock::open_clocked(
        &mut engine,
        "/",
        move || sample.get(),
        || {
            elapsed.set(80.);
            std::time::UNIX_EPOCH + std::time::Duration::from_secs(10)
        },
        None,
    )
    .unwrap();
    assert_eq!(engine.wall_time().epoch_at_zero, 9_920.);
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "sample".into(),
    }) else {
        panic!("the sample button is mounted");
    };
    elapsed.set(100.);
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let Some(Value::Number(sampled)) = engine.slot("sampled") else {
        panic!("the authored action sampled elapsed time");
    };
    assert_eq!(engine.wall_time().epoch_at_zero + sampled, 10_020.);
}

#[test]
fn bracketed_wall_sample_retries_a_stall_between_wall_and_elapsed() {
    use exact_engine_api::{Answered, Engine, Event, Question};
    use exact_plan::Value;
    use std::{cell::Cell, rc::Rc};

    let mut engine = clock_engine(&clock_fixture(CLOCK_FIXTURE));
    // Attempt 1: elapsed_before=0, wall=10_000 (at t=0), then an 80 ms stall before
    // elapsed_after=80. Attempt 2: elapsed_before=80, wall=10_080, elapsed_after=80.
    let elapsed_reads = Rc::new(Cell::new(0usize));
    let elapsed_for_sample = elapsed_reads.clone();
    let live_elapsed = Rc::new(Cell::new(0.));
    let live_for_sample = live_elapsed.clone();
    let wall_calls = Cell::new(0usize);
    clock::open_clocked(
        &mut engine,
        "/",
        move || {
            let read = elapsed_for_sample.get();
            elapsed_for_sample.set(read + 1);
            match read {
                0 => 0.,
                1..=3 => 80.,
                _ => live_for_sample.get(),
            }
        },
        || {
            let call = wall_calls.get();
            wall_calls.set(call + 1);
            let ms = if call == 0 { 10_000 } else { 10_080 };
            std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms)
        },
        None,
    )
    .unwrap();
    assert_eq!(wall_calls.get(), 2, "wide bracket must trigger a retry");
    assert_eq!(engine.wall_time().epoch_at_zero, 10_000.);
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "sample".into(),
    }) else {
        panic!("the sample button is mounted");
    };
    live_elapsed.set(100.);
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let Some(Value::Number(sampled)) = engine.slot("sampled") else {
        panic!("the authored action sampled elapsed time");
    };
    assert_eq!(engine.wall_time().epoch_at_zero + sampled, 10_100.);
}

#[cfg(unix)]
#[test]
fn wall_only_origin_open_reads_the_local_offset_and_keeps_the_seek_clock() {
    use exact_engine_api::{Answered, Engine, Event, Question};
    use exact_plan::Value;
    const CHILD: &str = "EXACT_TEST_LOCAL_WALL_OFFSET";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "startup_tests::wall_only_origin_open_reads_the_local_offset_and_keeps_the_seek_clock"])
            .env(CHILD, "1")
            .env("TZ", "UTC-2")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}"
        );
        return;
    }
    let source = CLOCK_FIXTURE.replace("sampled = performanceNow()", "sampled = 1");
    let app = clock_fixture(&source);
    assert!(exact_engine_origin::reads_wall_clock(&app.plan));
    assert!(!exact_engine_origin::reads_elapsed_clock(&app.plan));
    let mut engine = clock_engine(&app);
    clock::open_wall(&mut engine, "/", || (std::time::SystemTime::now(), 0.)).unwrap();
    let Some(Value::Record(wall)) = engine.resource("wall") else {
        panic!("the first resource answer contains wall time");
    };
    assert_eq!(wall[1], Value::Number(120.));
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "sample".into(),
    }) else {
        panic!("the sample button is mounted");
    };
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.now_ms(), 0.);
}

#[test]
fn elapsed_only_origin_open_samples_the_live_clock_on_each_action() {
    use exact_engine_api::{Answered, Engine, Event, Question};
    use exact_origin_state::time::WallTime;
    use exact_plan::Value;
    use std::{cell::Cell, rc::Rc};
    let anchor = "  resource wall = exactTime() as shape Clock\n";
    assert_eq!(CLOCK_FIXTURE.matches(anchor).count(), 1);
    let app = clock_fixture(&CLOCK_FIXTURE.replace(anchor, ""));
    assert!(exact_engine_origin::reads_elapsed_clock(&app.plan));
    assert!(!exact_engine_origin::reads_wall_clock(&app.plan));
    let mut engine = clock_engine(&app);
    let sample = Rc::new(Cell::new(0.));
    let clock = sample.clone();
    clock::open_monotonic(&mut engine, "/", move || clock.get(), None).unwrap();
    assert_eq!(engine.wall_time(), WallTime::default());
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "sample".into(),
    }) else {
        panic!("the sample button is mounted");
    };
    for instant in [12., 38.] {
        sample.set(instant);
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(engine.slot("sampled"), Some(&Value::Number(instant)));
    }
    // The production sampler also reaches the same action.
    let mut real = clock_engine(&app);
    clock::open_monotonic(&mut real, "/", clock::monotonic(), None).unwrap();
    let Ok(Answered::Node(Some(node))) = real.sync(Question::Find {
        test_id: "sample".into(),
    }) else {
        panic!("the sample button is mounted");
    };
    assert_eq!(real.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(real.run(), Verdict::Accepted);
    assert!(matches!(real.slot("sampled"), Some(Value::Number(ms)) if *ms > 0.));
}

#[test]
fn a_string_updated_at_order_and_a_wall_resource_open_without_stamps() {
    let app = clock_fixture(
        &CLOCK_FIXTURE
            .replace("updatedAt: number", "updatedAt: string")
            .replace("updatedAt=sampled", "updatedAt=\"recent\""),
    );
    assert!(exact_engine_origin::reads_wall_clock(&app.plan));
    assert!(!exact_engine_origin::notebook_write_stamps(&app.plan));
    clock::open_wall(&mut clock_engine(&app), "/", || {
        (std::time::SystemTime::now(), 0.)
    })
    .unwrap();
}

#[test]
fn a_numeric_updated_at_order_with_remove_opens_without_stamps() {
    let app = clock_fixture(&CLOCK_FIXTURE.replace(
        "  action write",
        "  action remove\n    write removed = notes.remove(\"old\")\n  action write",
    ));
    assert!(app
        .plan
        .declaration()
        .sites
        .iter()
        .any(|site| { site.operation == exact_plan::collection::Operation::Remove }));
    assert!(!exact_engine_origin::notebook_write_stamps(&app.plan));
    clock::open_wall(&mut clock_engine(&app), "/", || {
        (std::time::SystemTime::now(), 0.)
    })
    .unwrap();
}

#[test]
fn wall_correction_reaches_the_next_tick_without_moving_its_deadline() {
    use exact_plan::Value;
    use std::{cell::Cell, rc::Rc, time::UNIX_EPOCH};

    let source = CLOCK_FIXTURE
        .replace("locale: string", "timeZone: string")
        .replace(
            "sampled = performanceNow()",
            "sampled = wall.epochAtZero + performanceNow()",
        )
        .replace(
            "  view:",
            "  task tick mount:\n    every(1000, sample)\n  view:",
        );
    let mut engine = clock_engine(&clock_fixture(&source));
    let now = Rc::new(Cell::new(0.));
    let elapsed = now.clone();
    clock::open_clocked(
        &mut engine,
        "/",
        move || elapsed.get(),
        || UNIX_EPOCH + std::time::Duration::from_secs(10),
        None,
    )
    .unwrap();
    let deadline = engine.timer_deadline().unwrap();
    now.set(500.);
    let corrected = 10_000. + 86_400_000.;
    let date = UNIX_EPOCH + std::time::Duration::from_millis(86_410_500);
    clock::refresh_wall(&mut engine, || date, "America/Vancouver".into()).unwrap();
    assert_eq!(engine.now_ms(), 0.);
    assert_eq!(
        engine.resource("wall"),
        Some(&Value::record(vec![
            Value::Number(corrected),
            Value::Number(engine.wall_time().utc_offset),
            Value::str("America/Vancouver"),
        ]))
    );
    let zone_change = exact_origin_state::time::WallSample {
        time: exact_origin_state::time::WallTime {
            epoch_at_zero: corrected,
            utc_offset: 345.,
        },
        zone: "Asia/Kathmandu".into(),
    };
    assert_eq!(engine.refresh_wall_clock(&zone_change), Verdict::Accepted);
    assert_eq!(
        engine.resource("wall"),
        Some(&Value::record(vec![
            Value::Number(corrected),
            Value::Number(345.),
            Value::str("Asia/Kathmandu"),
        ]))
    );
    assert_eq!(engine.timer_deadline(), Some(deadline));
    now.set(1000.);
    assert_eq!(engine.clock_to(now.get()), Verdict::Accepted);
    assert_eq!(
        engine.slot("sampled"),
        Some(&Value::Number(corrected + 1000.))
    );
}
