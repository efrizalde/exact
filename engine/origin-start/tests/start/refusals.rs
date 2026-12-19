//! Promise 4: a refused start carries the sentence a host shows and whether a retry may
//! succeed. Every reason is listed through an exhaustive match, so a new one fails to
//! compile here until it has its case; the real ones a store can give are produced by it.

use super::support::*;
use exact_collection_api::origin::StoreWhy;
use exact_collection_door::OriginRefusal;
use exact_engine_origin::{CollectionLinks, SelectedCollection};
use exact_origin_start::{Launched, ProductLinks, Progress, Retry, StartRefused, Why};
use exact_partition_writer::Refused;
use exact_plan::collection::CollectionPlan;
use exact_store_api::Refusal;
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// Each store refusal, and whether a start it refuses may succeed later.
fn stores() -> Vec<(Refusal, Retry)> {
    let all = [
        (Refusal::KeyOutOfBounds { bytes: 0 }, Retry::Never),
        (Refusal::ReservedKey, Retry::Never),
        (Refusal::BatchOutOfBounds, Retry::Never),
        (
            Refusal::Superseded {
                requested: 1,
                recorded: 2,
            },
            Retry::Later,
        ),
        (Refusal::Busy, Retry::Later),
        (Refusal::Full, Retry::Later),
        (
            Refusal::HostFailure("Input/output error (os error 5)".into()),
            Retry::Later,
        ),
        (
            Refusal::AccessDenied("Operation not permitted (os error 1)".into()),
            Retry::Later,
        ),
        (Refusal::NotAByteStore, Retry::Never),
        (Refusal::UnsupportedFormat { version: 9 }, Retry::Never),
        (
            Refusal::DifferentStoreKind {
                found: exact_store_api::StoreKind::NativeFileDirectory,
            },
            Retry::Never,
        ),
        (Refusal::DifferentPartition, Retry::Never),
        (Refusal::CannotRecover("torn".into()), Retry::Never),
    ];
    for (why, _) in &all {
        // A new refusal fails to compile until it is listed above.
        match why {
            Refusal::KeyOutOfBounds { .. }
            | Refusal::ReservedKey
            | Refusal::BatchOutOfBounds
            | Refusal::Superseded { .. }
            | Refusal::Busy
            | Refusal::Full
            | Refusal::HostFailure(_)
            | Refusal::AccessDenied(_)
            | Refusal::NotAByteStore
            | Refusal::UnsupportedFormat { .. }
            | Refusal::DifferentStoreKind { .. }
            | Refusal::DifferentPartition
            | Refusal::CannotRecover(_) => {}
        }
    }
    all.into()
}

/// Each origin refusal at the start's open, and its retry.
fn origins() -> Vec<(OriginRefusal, Retry)> {
    let invalid = exact_collection_api::Invalid::Version;
    let mut all = vec![
        (OriginRefusal::SourceAssigned, Retry::Never),
        (OriginRefusal::IdCollision, Retry::Never),
        (OriginRefusal::InvalidCatalog, Retry::Never),
        (
            OriginRefusal::ProductLinks {
                name: "notes".into(),
            },
            Retry::Never,
        ),
        (OriginRefusal::NotOpen, Retry::Never),
        (OriginRefusal::Damaged, Retry::Never),
        (OriginRefusal::RecoveryRequired, Retry::Later),
        (OriginRefusal::EditSize(1), Retry::Never),
        (OriginRefusal::KeyPresent { index: 0 }, Retry::Never),
        (OriginRefusal::KeyMissing { index: 0 }, Retry::Never),
        (
            OriginRefusal::InvalidWrite {
                index: 0,
                reason: invalid,
            },
            Retry::Never,
        ),
        (OriginRefusal::InvalidWindow(invalid), Retry::Never),
    ];
    for why in [
        StoreWhy::OpenAsCurrentWriter,
        StoreWhy::RetryWhenAvailable,
        StoreWhy::FreeSpaceAndRetry,
        StoreWhy::ReopenStore,
    ] {
        all.push((OriginRefusal::Store(why), Retry::Later));
    }
    for why in [
        StoreWhy::CorrectKeySize,
        StoreWhy::UseApplicationKey,
        StoreWhy::ReduceBatch,
        StoreWhy::UseByteStoreDirectory,
        StoreWhy::UseCompatibleBuild,
        StoreWhy::RestoreIntactStore,
    ] {
        all.push((OriginRefusal::Store(why), Retry::Never));
    }
    all
}

/// Every reason a start is refused, with its retry and a phrase its message holds.
fn cases() -> Vec<(Why, Retry, String)> {
    let mut all = vec![
        (
            Why::Envelope("BadMagic".into()),
            Retry::Never,
            "envelope does not open: BadMagic".into(),
        ),
        (Why::NoAppId, Retry::Never, "the app states none".into()),
        (
            Why::AccountDirectory,
            Retry::Never,
            "requires an account-capable directory".into(),
        ),
        (
            Why::AccountSource("exactAccount".into()),
            Retry::Never,
            "Declare `partition account keep-sealed`".into(),
        ),
        (
            Why::Catalog("no key".into()),
            Retry::Never,
            "cannot open: no key".into(),
        ),
        (
            Why::Engine("no map".into()),
            Retry::Never,
            "cannot open: no map".into(),
        ),
        (
            Why::Descriptor,
            Retry::Never,
            "another declaration of its shape".into(),
        ),
        (
            Why::OtherApp {
                app: "dev.exact.other".into(),
                name: "kept".into(),
            },
            Retry::Never,
            "are the collection `kept` of the app with id `dev.exact.other`".into(),
        ),
        (Why::Relative, Retry::Never, "is not absolute".into()),
        (
            Why::AccountKey,
            Retry::Never,
            "64 lowercase hexadecimal digits".into(),
        ),
        (Why::Silent, Retry::Later, "did not answer in time".into()),
    ];
    for (why, retry) in stores() {
        let text = match why {
            Refusal::AccessDenied(_) => "denies access to its files".into(),
            _ => why.to_string(),
        };
        all.push((Why::Store(Refused::Store(why)), retry, text));
    }
    for (why, retry) in origins() {
        let text = why.to_string();
        all.push((
            Why::Store(Refused::Origin(why.clone())),
            retry,
            text.clone(),
        ));
        all.push((Why::Store(Refused::Partition(why)), retry, text));
    }
    for (why, retry) in [
        (Refused::Ended, Retry::Later),
        (Refused::Full, Retry::Later),
        (Refused::ReadLimit(300), Retry::Never),
    ] {
        let text = why.to_string();
        all.push((Why::Store(why), retry, text));
    }
    for (why, _, _) in &all {
        // A new reason fails to compile until it has a case above.
        match why {
            Why::Envelope(_)
            | Why::NoAppId
            | Why::Catalog(_)
            | Why::Engine(_)
            | Why::AccountDirectory
            | Why::AccountSource(_)
            | Why::Store(_)
            | Why::Descriptor
            | Why::OtherApp { .. }
            | Why::AccountKey
            | Why::Relative
            | Why::Silent => {}
        }
    }
    all
}

/// A device's container path, which a person is not shown.
const CONTAINER: &str = "/private/var/mobile/Containers/Data/Application/\
    5A1C9E2B-7F3D-4E8A-9B6C-0D2E4F6A8B1C/Library/Application Support/exact.store";

#[test]
fn each_refusal_says_what_to_show_and_whether_a_retry_may_succeed() {
    let cases = cases();
    for (why, retry, phrase) in &cases {
        let refused = StartRefused {
            name: "notes".into(),
            path: PathBuf::from(CONTAINER),
            why: why.clone(),
        };
        let message = refused.message();
        assert_eq!(refused.retry(), *retry, "{why:?}: {message}");
        assert!(message.contains(phrase.as_str()), "{why:?}: {message}");
        assert!(!message.contains("app.json"), "{message}");
        assert_eq!(refused.to_string(), message);
        let shown: Vec<_> = refused
            .path
            .iter()
            .map(|part| part.to_string_lossy())
            .filter(|part| part.len() > 1 && message.contains(part.as_ref()))
            .collect();
        assert!(shown.is_empty(), "{why:?} shows {shown:?}: {message}");
    }
    assert_eq!(cases.len(), 11 + 13 + 2 * 22 + 3);
}

#[test]
fn a_slow_engine_build_does_not_spend_the_stores_bound() {
    let (_dir, path) = directory();
    let signal = Arc::new(Signal::default());
    // Hold the collection's first commit so the launch pump cannot also take the opening reply.
    let gate = Arc::new(Gate::default());
    let plan = Plan::default();
    *plan.hold_commit.lock().unwrap() = Some(gate.clone());
    let (record, built) = mpsc::channel();
    let silent = Duration::from_millis(1_500);
    let starting = exact_origin_start::start(
        CollectionLinks::FLAT,
        envelope(),
        path,
        factory(&Log::default(), plan),
        exact_engine_origin::descriptor,
        silent,
        waker(&signal),
        move |launched, selection| {
            let engine = open(launched, selection)?;
            record.send(Instant::now()).unwrap();
            Ok(engine)
        },
    )
    .unwrap();

    let seen = signal.after(0, Instant::now() + STALL);
    assert!(seen > 0, "missing launch report");
    let progress = starting.pump();
    let returned = Instant::now();
    gate.release();
    let Progress::Waiting(opening) = progress else {
        panic!("the start must wait for the opening reply");
    };
    let built = built.try_recv().unwrap();
    let began = opening.deadline() - silent;
    assert!(
        (built..=returned).contains(&began),
        "store wait began at {began:?}, engine built at {built:?}, pump returned at {returned:?}"
    );
    assert!(
        signal.after(seen, Instant::now() + STALL) > seen,
        "missing opening reply"
    );
    assert!(matches!(opening.joining().pump(), Progress::Ready(_)));
}

#[test]
fn a_directory_the_system_denies_is_refused_until_access_is_allowed() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, path) = directory();
    let locked = dir.path().join("locked");
    std::fs::create_dir(&locked).unwrap();
    let path = locked
        .canonicalize()
        .unwrap()
        .join(path.file_name().unwrap());
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let denied = refused(
        &path,
        envelope(),
        exact_engine_origin::descriptor,
        BOUND,
        open,
        Plan::default(),
    );
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    let Why::Store(Refused::Store(Refusal::AccessDenied(system))) = &denied.why else {
        panic!("{:?}: {}", denied.why, denied.message());
    };
    assert_eq!(denied.retry(), Retry::Later);
    assert!(
        denied.message().contains("denies access to its files"),
        "{}",
        denied.message()
    );
    assert!(
        !system.is_empty() && !denied.message().contains(system.as_str()),
        "{}",
        denied.message()
    );
    let again = started(&path, factory(&Log::default(), Plan::default()));
    assert!(matches!(again, Progress::Ready(_)), "allowed, it opens");
}

#[test]
fn a_relative_path_is_refused_before_any_thread_and_never_retried() {
    let log = Log::default();
    let started = exact_origin_start::start(
        CollectionLinks::FLAT,
        envelope(),
        PathBuf::from("data/notes"),
        factory(&log, Plan::default()),
        exact_engine_origin::descriptor,
        BOUND,
        || {},
        open,
    );
    let refused = started.err().expect("a relative path is refused");
    assert_eq!(
        (refused.why.clone(), refused.retry()),
        (Why::Relative, Retry::Never)
    );
    assert!(!refused.message().contains("data"), "{}", refused.message());
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(log.whats(), Vec::<&str>::new(), "no factory ran");
}

/// What a start of the fixture with these parts refused, driven to its end.
fn refused(
    path: &std::path::Path,
    envelope: &[u8],
    catalog: exact_origin_start::Catalog,
    silent: Duration,
    open: fn(Launched, SelectedCollection) -> Result<Engine, String>,
    plan: Plan,
) -> StartRefused {
    let signal = Arc::new(Signal::default());
    let started = exact_origin_start::start(
        CollectionLinks::FLAT,
        envelope,
        path.to_owned(),
        factory(&Log::default(), plan),
        catalog,
        silent,
        waker(&signal),
        open,
    );
    match started.map(|starting| drive(starting, &signal).0) {
        Err(why) | Ok(Progress::Refused(why)) => why,
        Ok(_) => panic!("the start was not refused"),
    }
}

#[test]
fn the_store_and_the_host_refuse_a_start_by_name() {
    let (_dir, path) = directory();
    let descriptor = exact_engine_origin::descriptor;
    let bad = refused(
        &path,
        b"not an envelope",
        descriptor,
        BOUND,
        open,
        Plan::default(),
    );
    assert!(matches!(bad.why, Why::Envelope(_)), "{bad:?}");
    let catalog = |_: &_, _: &str| Err("no catalog".to_string());
    let none = refused(&path, envelope(), catalog, BOUND, open, Plan::default());
    assert_eq!(none.why, Why::Catalog("no catalog".into()));
    // The engine is refused after the writer launched: its own directory, since the
    // refused start's writer releases its lease after the refusal returns.
    let engine = |_, _| Err("no engine".to_string());
    let (_launched, launched) = directory();
    let unbuilt = refused(
        &launched,
        envelope(),
        descriptor,
        BOUND,
        engine,
        Plan::default(),
    );
    assert_eq!(unbuilt.why, Why::Engine("no engine".into()));
    // A live writer holds the lease: busy, and later.
    let lived = Log::default();
    let Progress::Ready(live) = started(&path, factory(&lived, Plan::default())) else {
        panic!("the first start is ready");
    };
    let held = refused(&path, envelope(), descriptor, BOUND, open, Plan::default());
    assert_eq!(
        held.why,
        Why::Store(Refused::Store(Refusal::Busy)),
        "{held:?}"
    );
    assert_eq!(held.retry(), Retry::Later);
    drop(live);
    lived.until_released();
    // Rows another declaration of the shape wrote: never.
    let typed = |plan: &exact_plan::collection::CollectionPlan, app_id: &str| {
        exact_engine_origin::catalog(plan, app_id, plan.declaration().shape.0)
    };
    let other = refused(&path, envelope(), typed, BOUND, open, Plan::default());
    assert_eq!(other.why, Why::Descriptor, "{other:?}");
    assert_eq!(other.retry(), Retry::Never);
    // No report within the host's bound: later.
    let gate = Arc::new(Gate::default());
    let hold = Plan {
        hold: Some(gate.clone()),
        ..Plan::default()
    };
    let short = Duration::from_millis(50);
    let (_quiet, quiet) = directory();
    let silent = refused(&quiet, envelope(), descriptor, short, open, hold);
    gate.release();
    assert_eq!(silent.why, Why::Silent);
    assert_eq!(silent.retry(), Retry::Later);
}

#[test]
fn a_flat_start_refuses_projected_links_before_taking_epoch_one() {
    let (_dir, path) = directory();
    let signal = Arc::new(Signal::default());
    let log = Log::default();
    let wrong = exact_origin_start::start(
        CollectionLinks::FLAT.with_projected_order(),
        envelope(),
        path.clone(),
        factory(&log, Plan::default()),
        exact_engine_origin::descriptor,
        BOUND,
        waker(&signal),
        |_, _| -> Result<Engine, String> { panic!("a refused selection reached the opener") },
    )
    .err()
    .expect("refuse before launch");
    assert_eq!(
        wrong.why,
        Why::Store(Refused::Partition(OriginRefusal::ProductLinks {
            name: "notes".into(),
        }))
    );
    assert_eq!(wrong.name, "notes");
    assert!(!path.exists());
    assert!(log.whats().is_empty());
    let valid = exact_origin_start::start(
        CollectionLinks::FLAT,
        envelope(),
        path,
        factory(&Log::default(), Plan::default()),
        exact_engine_origin::descriptor,
        BOUND,
        waker(&signal),
        |launched, selection| {
            assert_eq!(launched.epoch, 1);
            open(launched, selection)
        },
    )
    .unwrap();
    assert!(matches!(drive(valid, &signal).0, Progress::Ready(_)));
}

#[test]
fn a_fresh_partition_refuses_a_catalog_missing_its_collection() {
    let (_dir, path) = directory();
    let missing = |_: &CollectionPlan, _: &str| {
        Ok(exact_collection_api::Descriptor {
            collections: &[],
            sources: &[],
        })
    };
    let wrong = refused(&path, envelope(), missing, BOUND, open, Plan::default());
    assert_eq!(wrong.name, "notes");
    assert_eq!(wrong.retry(), Retry::Never);
    assert_eq!(wrong.message(), "the collection `notes` cannot open: supply a valid origin catalog containing the collection");
    assert!(!path.exists());
}

#[test]
fn a_mapped_served_envelope_names_the_collection_when_its_reader_is_unselected() {
    use exact_plan::collection::Admission;

    const WRONG: CollectionLinks = CollectionLinks::FLAT
        .with_mapped_fields()
        .with_projected_order();
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../origin/tests/fixtures/mapped_served.contract");
    let app = contract::compile_path_collection_mapped(&source).unwrap();
    let (_dir, path) = directory();
    let log = Log::default();
    let start = exact_origin_start::start_reading(
        |bytes, admission| WRONG.decode(bytes, admission),
        |_| ProductLinks {
            collection: WRONG,
            writer: None,
        },
        &app.envelope,
        path.clone(),
        factory(&log, Plan::default()),
        exact_engine_origin::descriptor,
        BOUND,
        || {},
        open,
    );
    let refused = start.err().expect("the wrong reader refused the envelope");
    assert_eq!(refused.why, product_links("items"));
    assert_eq!(refused.name, "items");
    assert_eq!(
        refused.message(),
        "collection \"items\": regenerate its product links from the admitted plan"
    );
    assert!(!path.exists());
    assert!(log.whats().is_empty());

    let read = CollectionLinks::FLAT.with_mapped_fields();
    assert_eq!(
        read.decode(&app.envelope, Admission::Open)
            .unwrap()
            .declaration()
            .name,
        "items"
    );
}

fn product_links(name: &str) -> Why {
    Why::Store(Refused::Partition(OriginRefusal::ProductLinks {
        name: name.into(),
    }))
}

#[test]
fn a_catalog_with_another_order_refuses_the_named_collection() {
    use exact_partition_writer::ProjectedOrigin;
    use exact_plan::collection::{encode_origin_order, Admission};

    const LINKS: CollectionLinks = CollectionLinks::FLAT.with_projected_order();
    let (_dir, path) = directory();
    let default = CollectionPlan::decode(envelope(), Admission::Open).unwrap();
    let mut declared = default.declaration().clone();
    declared.order = encode_origin_order(declared.key, declared.key, true);
    let descending = CollectionPlan::encode(default.plan(), &[declared]).unwrap();
    let descriptor = exact_engine_origin::descriptor;
    let unlinked = refused(&path, &descending, descriptor, BOUND, open, Plan::default());
    assert_eq!(unlinked.why, product_links("notes"));
    assert_eq!(
        unlinked.message(),
        "collection \"notes\": regenerate its product links from the admitted plan"
    );

    let notebook_source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apple/tool/tests/origin/default-order/app.contract");
    let contract::PortCompiled::Collection(notebook) =
        contract::compile_path_ported(&notebook_source).unwrap()
    else {
        panic!("default-order Notebook declares a collection");
    };
    let flat = CollectionLinks::FLAT;
    let projected = ProjectedOrigin::LINKS;
    let cases = [
        (descending.as_slice(), flat, projected),
        (envelope(), LINKS, None),
        (descending.as_slice(), flat, None),
        (envelope(), LINKS, projected),
        (descending.as_slice(), LINKS, None),
        (envelope(), flat, projected),
        (
            notebook.envelope.as_slice(),
            CollectionLinks::NOTEBOOK,
            projected,
        ),
    ];
    for (bytes, links, writer) in cases {
        let log = Log::default();
        let signal = Arc::new(Signal::default());
        let starting = exact_origin_start::start_reading(
            CollectionPlan::decode,
            |_| ProductLinks {
                collection: links,
                writer,
            },
            bytes,
            path.clone(),
            factory(&log, Plan::default()),
            descriptor,
            BOUND,
            waker(&signal),
            |_, _| -> Result<Engine, String> { panic!("a refused selection reached the opener") },
        );
        let refusal = starting.err().expect("a mismatched selection was launched");
        assert_eq!(refusal.why, product_links("notes"));
        assert_eq!(
            refusal.message(),
            "collection \"notes\": regenerate its product links from the admitted plan"
        );
        assert_eq!(refusal.retry(), Retry::Never);
        assert!(
            log.whats().is_empty(),
            "a mismatched product touched the store"
        );
        assert!(!path.exists());
    }
    assert!(
        !path.exists(),
        "a missing order entry never takes the lease"
    );

    let open_descending = |log: &Log| {
        let signal = Arc::new(Signal::default());
        let start = exact_origin_start::start_reading(
            CollectionPlan::decode,
            |_| ProductLinks {
                collection: LINKS,
                writer: ProjectedOrigin::LINKS,
            },
            &descending,
            path.clone(),
            factory(log, Plan::default()),
            descriptor,
            BOUND,
            waker(&signal),
            open,
        )
        .unwrap();
        let Progress::Ready(live) = drive(start, &signal).0 else {
            panic!("the installed descending declaration opens");
        };
        drop(live);
        log.until_released();
    };
    open_descending(&Log::default());
    let signal = Arc::new(Signal::default());
    let start = exact_origin_start::start(
        CollectionLinks::FLAT,
        envelope(),
        path.clone(),
        factory(&Log::default(), Plan::default()),
        descriptor,
        BOUND,
        waker(&signal),
        open,
    )
    .unwrap()
    .joining();
    let Progress::Refused(mismatch) = drive(start, &signal).0 else {
        panic!("the default order differs from the installed order");
    };
    assert_eq!(mismatch.why, Why::Descriptor);
    assert_eq!(mismatch.retry(), Retry::Never);
    assert_eq!(mismatch.name, "notes");
    assert!(mismatch.message().contains("`notes`"));
    open_descending(&Log::default());
}

/// A start of the fixture over `path`, its rows written by another declaration of the
/// shape, refused: whether the refused start's handle was dropped when its refusal was
/// returned, and the outcome of a start right after it. `joining` is what a host whose
/// thread may wait asks for; a start that does not join, its handle's drop held until the
/// refusal is read, is the seed.
fn refused_then_started(joining: bool) -> (bool, Result<(), StartRefused>) {
    let (_dir, path) = directory();
    let first = Log::default();
    let Progress::Ready(live) = started(&path, factory(&first, Plan::default())) else {
        panic!("the first start is ready");
    };
    drop(live);
    first.until_released();
    let typed = |plan: &exact_plan::collection::CollectionPlan, app_id: &str| {
        exact_engine_origin::catalog(plan, app_id, plan.declaration().shape.0)
    };
    let (log, gate) = (Log::default(), Arc::new(Gate::default()));
    let plan = Plan {
        hold_drop: (!joining).then(|| gate.clone()),
        ..Plan::default()
    };
    let signal = Arc::new(Signal::default());
    let starting = exact_origin_start::start(
        CollectionLinks::FLAT,
        envelope(),
        path.clone(),
        factory(&log, plan),
        typed,
        BOUND,
        waker(&signal),
        open,
    );
    let starting = starting.unwrap();
    let starting = match joining {
        true => starting.joining(),
        false => starting,
    };
    let Progress::Refused(why) = drive(starting, &signal).0 else {
        panic!("another declaration's rows refuse the start");
    };
    assert_eq!(why.why, Why::Descriptor);
    let dropped = log.released();
    gate.release();
    log.until_released();
    let again = match started(&path, factory(&Log::default(), Plan::default())) {
        Progress::Ready(_) => Ok(()),
        Progress::Refused(why) => Err(why),
        Progress::Waiting(_) => unreachable!("driven to its end"),
    };
    (dropped, again)
}

#[test]
fn a_joining_start_has_released_its_store_when_its_refusal_returns() {
    assert_eq!(refused_then_started(true), (true, Ok(())));
}

#[test]
fn seeded_a_start_that_does_not_join_is_refused() {
    assert_eq!(refused_then_started(false), (false, Ok(())));
}

#[test]
fn account_envelope_never_opens_or_advances_an_installation_directory() {
    use exact_plan::collection::{AccountPartition, Admission};
    use exact_store_api::StoreDirectory;
    use exact_store_file_host::{collection_partition, NativeDirectory};

    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contract/tests/fixtures/account/app.contract");
    let app = contract::compile_path_collection_mapped(&fixture).unwrap();
    let (plan, partition) =
        CollectionPlan::decode_account(&app.envelope, Admission::Open, CollectionPlan::decode)
            .unwrap();
    assert_eq!(
        plan.account_partition(),
        Some(AccountPartition::keep_sealed())
    );
    assert_eq!(plan.account_partition(), Some(partition));
    let app_id = &plan.plan().app_id;
    let name = &plan.declaration().name;
    let directory_for =
        || NativeDirectory::new(collection_partition(app_id, name), Default::default());
    let (_temp, path) = directory();
    let dir = directory_for();
    let (handle, epoch) = dir.open_next(&path).unwrap();
    assert_eq!(epoch, 1);
    dir.close(handle).unwrap();

    fn files(path: &std::path::Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut contents = Vec::new();
        for entry in path.read_dir().unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                contents.extend(files(&entry.path()));
            } else {
                contents.push((entry.path(), std::fs::read(entry.path()).unwrap()));
            }
        }
        contents.sort();
        contents
    }
    let before = files(path.parent().unwrap());
    let opened = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let used = opened.clone();
    let refused = exact_origin_start::start_reading(
        |bytes, admission| {
            CollectionPlan::decode_with_account(bytes, admission, CollectionPlan::decode_flat)
        },
        |_| ProductLinks {
            collection: CollectionLinks::FLAT,
            writer: None,
        },
        &app.envelope,
        path.clone(),
        move || {
            used.store(true, std::sync::atomic::Ordering::SeqCst);
            dir
        },
        exact_engine_origin::descriptor,
        BOUND,
        || {},
        open,
    )
    .err()
    .expect("admission must refuse synchronously");
    assert_eq!(&refused.name, name);
    assert_eq!(refused.why, Why::AccountDirectory);
    assert!(refused.message().contains("account-capable directory"));
    assert!(!opened.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(files(path.parent().unwrap()), before);
    let dir = directory_for();
    let (handle, next) = dir.open_next(&path).unwrap();
    assert_eq!(next, epoch + 1);
    dir.close(handle).unwrap();
}

#[test]
fn account_calls_without_the_partition_never_start_an_installation_writer() {
    use exact_store_api::StoreDirectory;
    use exact_store_file_host::{collection_partition, NativeDirectory};

    let app = tempfile::tempdir().unwrap();
    let entry = app.path().join("app.contract");
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contract/tests/fixtures/account");
    let source = std::fs::read_to_string(fixture.join("app.contract")).unwrap();
    let partition = "  partition account keep-sealed\n";
    assert_eq!(source.matches(partition).count(), 1);
    let source = source.replace(partition, "");
    std::fs::copy(fixture.join("app.json"), app.path().join("app.json")).unwrap();
    for (source, expected) in [
        (source.clone(), "exactAccount"),
        (
            source.replace("exactAccount()", "readAccount()"),
            "exactSignIn",
        ),
    ] {
        std::fs::write(&entry, source).unwrap();
        let compiled = contract::compile_path_collection_mapped(&entry).unwrap();
        assert_eq!(compiled.plan.account_partition(), None);
        let factory = || {
            let app_id = compiled.plan.plan().app_id.clone();
            let name = compiled.plan.declaration().name.clone();
            move || NativeDirectory::new(collection_partition(&app_id, &name), Default::default())
        };
        let (_temp, path) = directory();
        let check = || {
            let refusal = exact_origin_start::start(
                CollectionLinks::FLAT,
                &compiled.envelope,
                path.clone(),
                factory(),
                exact_engine_origin::descriptor,
                BOUND,
                || {},
                open,
            )
            .err()
            .expect("account calls must be refused before the writer starts");
            assert_eq!(refusal.why, Why::AccountSource(expected.into()));
        };
        check();
        assert!(!path.exists());
        let dir = factory()();
        let (handle, epoch) = dir.open_next(&path).unwrap();
        assert_eq!(epoch, 1);
        dir.close(handle).unwrap();
        check();
        let (handle, next) = dir.open_next(&path).unwrap();
        assert_eq!(next, epoch + 1);
        dir.close(handle).unwrap();
    }
}
