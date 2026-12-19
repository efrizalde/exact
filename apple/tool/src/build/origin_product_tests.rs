use super::*;
use crate::selection::OriginCollection;

#[test]
fn origin_archives_have_distinct_directories_under_a_shared_target() {
    use OriginCollection::{Flat, Projected};
    let target = Path::new("shared");
    let out = Path::new("product");
    for (probe, timer, collection, name) in [
        (false, false, Flat, "rust-origin"),
        (false, false, Projected, "rust-origin-projected"),
        (true, false, Flat, "rust-origin-probes"),
        (true, false, Projected, "rust-origin-projected-probes"),
        (false, true, Flat, "rust-origin-timer"),
        (false, true, Projected, "rust-origin-projected-timer"),
    ] {
        let actual =
            origin_product::archive_directory(out, Some(target), probe, (collection, timer));
        assert_eq!(actual, target.join(name));
    }
}

#[test]
fn scroll_reports_use_the_origin_session_for_every_callback() {
    let (mut header, mut swift) = (String::new(), String::new());
    origin_product::startup(
        &mut header,
        &mut swift,
        &mut Vec::new(),
        false,
        false,
        None,
        None,
    );
    for name in [
        "scrolled",
        "scroll_quiet",
        "scroll_interactive",
        "take_renewed",
    ] {
        assert!(swift.contains(&format!(
            "let exact_session_{name} = exact_origin_view_{name}"
        )));
        assert!(include_str!("../../../include/Origin.h")
            .contains(&format!("exact_origin_view_{name}(")));
    }
}

const RELEASE: Options = Options {
    simulator: true,
    development: false,
    reference: false,
};

const CONSTRUCTOR: &[u8] = b"18exact_apple_origin11open_styled";
const IDENTIFIERS: &[u8] = b"_exact_origin_view_identifiers";
const ORDINARY_CONSTRUCTORS: &[&[u8]] = &[b"_exact_clock_shown_create", b"_exact_session_create"];
/// The projected specialisation by its live symbols' mangled parts: the origin's projected
/// advance and the store's ordered staging (`stage_ordered::<true>`). The fold inlines away.
const PROJECTED_ENTRIES: &[&[u8]] = &[b"17advance_projected", b"13stage_orderedKb1_"];
const DIRECT_PROJECTED: &[u8] = b"15advance_orderedKb1_";
const WRITE_STAMP: &[u8] = b"11OriginState14prepare_stamps";
const REQUESTS: &[u8] = b"_exact_origin_links_requests";
const REQUEST_DRIVERS: &[&[u8]] = &[
    b"15collect_replies",
    b"19land_observed_reply",
    b"14append_request",
];

pub(super) type LinkEdit<'a> = dyn Fn(&mut Vec<String>) -> Result<()> + 'a;

fn check_map(app: &str, map: &[u8], envelope: Option<&[u8]>) -> Result<()> {
    let collection = envelope
        .map(crate::selection::OriginArchive::for_envelope)
        .transpose()?
        .map(|archive| archive.collection);
    let projected = matches!(
        collection,
        Some(OriginCollection::Projected | OriginCollection::Notebook)
    );
    check_projected(app, map, projected)?;
    check_write_stamps(app, map, collection == Some(OriginCollection::Notebook))?;
    check_requests(app, map, collection.is_some())?;
    check_live(app, map, collection)
}

/// Every origin fixture these tests link asks no source but the runner's clock, which the
/// runner answers itself, so none links the request entry or its reply/request drivers.
fn check_requests(app: &str, map: &[u8], origin: bool) -> Result<()> {
    let names = ledger::live_symbols(map)?;
    let count = names.iter().filter(|&&name| name == REQUESTS).count();
    if count != 0 {
        return Err(format!(
            "{app}: {count} live _exact_origin_links_requests entries for a plan that asks no source"
        )
        .into());
    }
    if origin {
        for symbol in REQUEST_DRIVERS {
            if let Some(name) = names.iter().find(|name| contains(name, symbol)) {
                return Err(format!(
                    "{app}: live request driver {} for a plan that asks no source",
                    String::from_utf8_lossy(name)
                )
                .into());
            }
        }
    }
    Ok(())
}

#[test]
fn a_request_entry_in_an_origin_map_that_asks_no_source_is_refused() -> Result<()> {
    let map = b"# Symbols:\n# Address\tSize\tFile  Name\n0x1000\t0x10\t[  1] _main\n";
    check_requests("notebook", map, true)?;
    let mut linked = map.to_vec();
    linked.extend_from_slice(b"0x1010\t0x10\t[  1] _exact_origin_links_requests\n");
    refuse(
        check_requests("notebook", &linked, true),
        "notebook: 1 live _exact_origin_links_requests entries",
    );
    // Seed: a live request driver is refused in an origin map even with the selector absent.
    for driver in [
        b"__RINvMs_NtCs0_17exact_core_engine7repliesNtB4_10CoreEngine15collect_replies".as_slice(),
        b"__RINvMs_NtCs0_17exact_core_engine7repliesNtB4_10CoreEngine19land_observed_reply",
        b"__RINvMs_NtCs0_12exact_runner6runnerNtB4_6Runner14append_request",
    ] {
        let mut seeded = map.to_vec();
        seeded.extend_from_slice(b"0x1010\t0x10\t[  1] ");
        seeded.extend_from_slice(driver);
        seeded.push(b'\n');
        refuse(
            check_requests("notebook", &seeded, true),
            "notebook: live request driver ",
        );
        check_requests("notes", &seeded, false)?;
    }
    Ok(())
}

/// A product links the projected entries exactly when its plan declares a projected order.
fn check_projected(app: &str, map: &[u8], projected: bool) -> Result<()> {
    let names = ledger::live_symbols(map)?;
    let entries = PROJECTED_ENTRIES
        .iter()
        .copied()
        .chain((!projected).then_some(DIRECT_PROJECTED));
    for entry in entries {
        match (names.iter().find(|name| contains(name, entry)), projected) {
            (Some(name), false) => {
                return Err(format!(
                    "{app}: unselected projected entry {}",
                    String::from_utf8_lossy(name)
                )
                .into());
            }
            (None, true) => {
                return Err(format!(
                    "{app}: the declared order links no {}",
                    String::from_utf8_lossy(entry)
                )
                .into());
            }
            _ => {}
        }
    }
    Ok(())
}

fn check_write_stamps(app: &str, map: &[u8], stamped: bool) -> Result<()> {
    let names = ledger::live_symbols(map)?;
    let entry = names.iter().any(|name| contains(name, WRITE_STAMP));
    if entry != stamped {
        return Err(
            format!("{app}: write stamp selection differs from its plan ({stamped})",).into(),
        );
    }
    Ok(())
}

#[test]
fn a_write_stamp_entry_in_a_flat_origin_map_is_refused() -> Result<()> {
    let map = b"# Symbols:\n# Address\tSize\tFile  Name\n0x1000\t0x10\t[  1] _main\n";
    check_write_stamps("notebook", map, false)?;
    let mut linked = map.to_vec();
    linked.extend_from_slice(b"0x1010\t0x10\t[  1] __RINv11OriginState14prepare_stamps\n");
    check_write_stamps("notebook", &linked, true)?;
    refuse(
        check_write_stamps("notebook", &linked, false),
        "notebook: write stamp selection differs",
    );
    Ok(())
}

fn check_live(app: &str, map: &[u8], collection: Option<OriginCollection>) -> Result<()> {
    let origin = collection.is_some();
    let names = ledger::live_symbols(map)?;
    let starts = names
        .iter()
        .filter(|&&name| name == origin_product::START.as_bytes())
        .count();
    let selected = names
        .iter()
        .filter(|name| name.ends_with(CONSTRUCTOR))
        .count();
    if (starts, selected) != (usize::from(origin), usize::from(origin)) {
        return Err(
            format!("{app}: {starts} origin starts, {selected} selected constructors").into(),
        );
    }
    if origin {
        if let Some(name) = names.iter().find(|name| {
            ORDINARY_CONSTRUCTORS
                .iter()
                .any(|prefix| name.starts_with(prefix))
        }) {
            return Err(format!(
                "{app}: second engine root {}",
                String::from_utf8_lossy(name)
            )
            .into());
        }
    }
    if let Some(name) = names.iter().find(|name| {
        name.starts_with(b"_exact_origin_probe_")
            || (!origin && name.starts_with(b"_exact_origin_view_"))
            || contains(name, b"OriginReading")
                && (contains(name, b"RowBinding") || contains(name, b"checkRowReuse"))
    }) {
        return Err(format!(
            "{app}: unselected origin entry {}",
            String::from_utf8_lossy(name)
        )
        .into());
    }
    if origin && !names.iter().any(|name| scroll_input(name)) {
        return Err(format!("{app}: selected origin constructor has no scroll input").into());
    }
    let registry = [
        IDENTIFIERS,
        b"_exact_apple_origin_product_links".as_slice(),
        b"_exact_origin_links_lists",
    ];
    for symbol in registry {
        let count = names.iter().filter(|&&name| name == symbol).count();
        if count != usize::from(origin) {
            return Err(format!(
                "{app}: {count} live {} entries",
                String::from_utf8_lossy(symbol)
            )
            .into());
        }
    }
    for mode in [
        OriginCollection::Flat,
        OriginCollection::Projected,
        OriginCollection::Notebook,
    ] {
        let symbol = format!("_{}", mode.constructor());
        let count = names
            .iter()
            .filter(|&&name| name == symbol.as_bytes())
            .count();
        if count != usize::from(collection == Some(mode)) {
            return Err(format!("{app}: {count} live {symbol} entries").into());
        }
    }
    if let Some(name) = names.iter().find(|name| {
        contains(name, b"exact_engine_origin_development")
            || (contains(name, b"7Calling") && contains(name, b"8compiled"))
    }) {
        return Err(format!(
            "{app}: development constructor {}",
            String::from_utf8_lossy(name)
        )
        .into());
    }
    Ok(())
}

fn scroll_input(name: &[u8]) -> bool {
    contains(name, b"exact_engine_host") && name.ends_with(b"4Host12scroll_input")
}

fn contains(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|window| window == part)
}

fn check_origin(product: &Product) -> Result<()> {
    check_origin_of(
        product,
        &root().join("apps/notes/fixtures/local/app.contract"),
        "exact_origin_view_open_clocked",
    )
}

fn check_origin_of(product: &Product, source: &Path, expected_open: &str) -> Result<()> {
    let map = ledger::product_link_map(product)?;
    let envelope =
        fs::read(product.bundle.join(origin_product::RESOURCE)).map_err(|e| e.to_string())?;
    check_map("notebook", &map, Some(&envelope))?;
    let (removed, retained): (Vec<_>, Vec<_>) = map
        .split_inclusive(|&byte| byte == b'\n')
        .partition(|line| {
            line.strip_suffix(b"\n")
                .unwrap_or(line)
                .ends_with(IDENTIFIERS)
        });
    assert_eq!(removed.len(), 1, "remove the selected identifier entry");
    refuse(
        check_map("notebook", &retained.concat(), Some(&envelope)),
        "notebook: 0 live _exact_origin_view_identifiers entries",
    );
    let contract::PortCompiled::Collection(compiled) = contract::compile_path_ported(source)
        .map_err(|errors| contract::format_compile_errors(&errors))?
    else {
        return Err("Notebook must compile to a collection envelope".into());
    };
    assert_eq!(
        crate::selection::origin_open(&compiled.plan),
        expected_open,
        "origin_open selector must match the fixture's literal opener"
    );
    let wake = exact_engine_origin::ClockEntries::for_plan(&compiled.plan).wake;
    check_origin_clock(&map, expected_open, wake)?;
    assert_eq!(envelope, compiled.envelope, "deliver the compiled envelope");
    assert_eq!(
        product.ledger[&format!("resource:{}", origin_product::RESOURCE)],
        envelope.len() as u64
    );
    Ok(())
}

const WAKE: [&[u8]; 3] = [
    b"_exact_origin_view_live_clock",
    b"_exact_origin_view_deadline",
    b"_exact_origin_view_wake",
];

/// The opener's clock setup and the wake entries are linked exactly when the plan reads
/// their clocks: the wall bracket for the wall clock, the live boot for the elapsed clock
/// (a timer's arm included), and the wake for a scheduled timer.
fn check_origin_clock(map: &[u8], open: &str, wake: bool) -> Result<()> {
    let names = ledger::live_symbols(map)?;
    let expected = format!("_{open}");
    let entries: Vec<_> = names
        .iter()
        .copied()
        .filter(|name| name.starts_with(b"_exact_origin_view_open"))
        .collect();
    let wall = matches!(
        open,
        "exact_origin_view_open_clocked" | "exact_origin_view_open_wall"
    );
    let elapsed = matches!(
        open,
        "exact_origin_view_open_clocked" | "exact_origin_view_open_monotonic"
    );
    let plain = open == "exact_origin_view_open";
    if entries != [expected.as_bytes()]
        || (!elapsed && names.iter().any(|name| contains(name, b"5clock9open_live")))
        || names.iter().any(|name| {
            !wall && (contains(name, b"5clock9wall_time") || contains(name, b"5clock9open_wall"))
                || plain
                    && (contains(name, b"exact_apple_origin5clock")
                        || contains(name, b"16extending_launch"))
        })
    {
        return Err(
            format!("Notebook clock setup selection differs from its plan ({open})").into(),
        );
    }
    let linked = WAKE.iter().filter(|entry| names.contains(entry)).count();
    if linked != if wake { WAKE.len() } else { 0 } {
        return Err(format!("Notebook links {linked} wake entries; its plan wakes: {wake}").into());
    }
    Ok(())
}

#[test]
fn clock_setup_entries_are_refused_when_their_facts_are_unused() -> Result<()> {
    let map = b"# Symbols:\n# Address\tSize\tFile  Name\n0x1000\t0x10\t[  1] _exact_origin_view_open_monotonic\n";
    check_origin_clock(map, "exact_origin_view_open_monotonic", false)?;
    for symbol in ["5clock9wall_time", "5clock9open_wall"] {
        let mut linked = map.to_vec();
        linked.extend_from_slice(format!("0x1010\t0x10\t[  1] __RINv{symbol}\n").as_bytes());
        refuse(
            check_origin_clock(&linked, "exact_origin_view_open_monotonic", false),
            "Notebook clock setup selection differs",
        );
    }
    let plain =
        b"# Symbols:\n# Address\tSize\tFile  Name\n0x1000\t0x10\t[  1] _exact_origin_view_open\n";
    check_origin_clock(plain, "exact_origin_view_open", false)?;
    let mut linked = plain.to_vec();
    linked.extend_from_slice(b"0x1010\t0x10\t[  1] __RINv16extending_launch\n");
    refuse(
        check_origin_clock(&linked, "exact_origin_view_open", false),
        "Notebook clock setup selection differs",
    );
    let wall = b"# Symbols:\n# Address\tSize\tFile  Name\n0x1000\t0x10\t[  1] _exact_origin_view_open_wall\n";
    check_origin_clock(wall, "exact_origin_view_open_wall", false)?;
    let mut linked = wall.to_vec();
    linked.extend_from_slice(b"0x1010\t0x10\t[  1] __RINv5clock9open_live\n");
    refuse(
        check_origin_clock(&linked, "exact_origin_view_open_wall", false),
        "Notebook clock setup selection differs",
    );
    // A timed product without one wake entry, and an untimed one with one.
    let mut timed = map.to_vec();
    for entry in &WAKE[..2] {
        timed.extend_from_slice(b"0x1010\t0x10\t[  1] ");
        timed.extend_from_slice(entry);
        timed.push(b'\n');
    }
    refuse(
        check_origin_clock(&timed, "exact_origin_view_open_monotonic", true),
        "Notebook links 2 wake entries; its plan wakes: true",
    );
    refuse(
        check_origin_clock(&timed, "exact_origin_view_open_monotonic", false),
        "Notebook links 2 wake entries; its plan wakes: false",
    );
    Ok(())
}

fn check_ordinary(app: &str, product: &Product, controls: &Path) -> Result<()> {
    check_map(app, &ledger::product_link_map(product)?, None)?;
    let control = controls.join(format!("simulator-{app}-release"));
    let out = product
        .bundle
        .parent()
        .ok_or("product has no build directory")?;
    assert!(!product.bundle.join(origin_product::RESOURCE).exists());
    let executable_rel = product
        .executable
        .strip_prefix(out)
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();
    same_bytes(app, &executable_rel, out, &control)?;
    if app == "hello" {
        let expected = fs::read_to_string(control.join("bundle-bytes"))
            .map_err(|error| format!("record the same-path Hello control's bundle-bytes: {error}"))?
            .trim()
            .parse()
            .map_err(|error| format!("read Hello's recorded bundle byte total: {error}"))?;
        same_bundle_bytes(product.bundle_bytes, expected)?;
        for artifact in ["Hello.app/hello.plan", "Links.h", "Links.swift"] {
            same_bytes(app, artifact, out, &control)?;
        }
    }
    Ok(())
}

fn same_bundle_bytes(actual: u64, expected: u64) -> Result<()> {
    if actual != expected {
        return Err(format!("hello: bundle is {actual} B, control is {expected} B").into());
    }
    eprintln!("hello: bundle {actual} B");
    Ok(())
}

#[test]
fn an_extra_resource_fails_the_hello_bundle_comparison() -> Result<()> {
    same_bundle_bytes(10, 10)?;
    refuse(
        same_bundle_bytes(11, 10),
        "hello: bundle is 11 B, control is 10 B",
    );
    Ok(())
}

fn same_bytes(app: &str, file: &str, out: &Path, control: &Path) -> Result<()> {
    let actual = artifact(&out.join(file))?;
    let expected = artifact(&control.join(file))?;
    same_digest(app, file, &actual.revision, &expected.revision)
}

fn same_digest(app: &str, file: &str, actual: &str, expected: &str) -> Result<()> {
    if actual != expected {
        return Err(format!(
            "{app}: {file} differs from its recorded bytes ({actual} versus {expected})"
        )
        .into());
    }
    eprintln!("{app}: {file} {actual}");
    Ok(())
}

struct SeedDirectory(PathBuf);

impl SeedDirectory {
    fn new(name: &str) -> Result<Self> {
        let directory =
            product_directory(&format!("origin-link-seed-{name}-{}", std::process::id()));
        fs::create_dir_all(directory.parent().ok_or("seed needs a parent directory")?)
            .map_err(|error| error.to_string())?;
        fs::create_dir(&directory).map_err(|error| error.to_string())?;
        Ok(Self(directory))
    }
}

impl Drop for SeedDirectory {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("remove the origin link seed directory");
    }
}

fn build_seed(app: &str, origin: bool, out: &Path, edit: &LinkEdit<'_>) -> Result<Product> {
    build_seed_of(
        app,
        &root().join(format!("apps/{app}/app.contract")),
        origin,
        out,
        edit,
    )
}

fn build_seed_of(
    app: &str,
    source: &Path,
    origin: bool,
    out: &Path,
    edit: &LinkEdit<'_>,
) -> Result<Product> {
    let edit = |args: &mut Vec<String>| {
        edit(args)?;
        check_output(args, out)
    };
    app_product_at(
        RELEASE,
        (app, source),
        true,
        false,
        None,
        BuildAction::OriginLinkSeed {
            origin,
            out,
            edit: &edit,
        },
        None,
    )
}

fn refuse(actual: Result<()>, starts_with: &str) {
    let reason = actual.unwrap_err().to_string();
    eprintln!("Seed refused: {reason}");
    assert!(reason.starts_with(starts_with), "{reason}");
}

#[test]
fn the_projected_entries_are_refused_unless_the_plan_declares_an_order() -> Result<()> {
    let map = b"# Symbols:\n# Address\tSize\tFile  Name\n0x1000\t0x10\t[  1] _main\n";
    let mut linked = map.to_vec();
    let direct = b"0x1008\t0x10\t[  1] __RINvMs2_NtCs3GschUrmtWN_20exact_collection_api6originNtB6_13OriginInterim15advance_orderedKb1_NCNvB2_7advance0EB8_\n";
    refuse(
        check_projected("flat", &[map.as_slice(), direct].concat(), false),
        "flat: unselected projected entry __RINvMs2_",
    );
    // Real entries of a projected Notebook simulator release.
    linked.extend_from_slice(b"0x1010\t0x10\t[  1] __RINvMs2_NtCsdBoNDWSU40h_20exact_collection_api6originNtB6_13OriginInterim15advance_orderedKb1_NCNvB6_17advance_projected0EB8_\n");
    linked.extend_from_slice(b"0x1020\t0x10\t[  1] __RINvNtNtCs1Ew4B7w0NR5_16exact_collection6origin7records13stage_orderedKb1_DNtCsiRnwrk61RKy_15exact_store_api5StoreEL_ECslKMTCo5ft56_18exact_apple_origin\n");
    check_projected("notebook", map, false)?;
    check_projected("notebook", &linked, true)?;
    check_map("hello", map, None)?;
    refuse(
        check_projected("notebook", &linked, false),
        "notebook: unselected projected entry __RINvMs2_",
    );
    refuse(
        check_map("hello", &linked, None),
        "hello: unselected projected entry",
    );
    refuse(
        check_projected("notebook", map, true),
        "notebook: the declared order links no 17advance_projected",
    );
    Ok(())
}

#[test]
fn a_development_origin_constructor_in_the_live_map_is_refused() -> Result<()> {
    let map = b"# Symbols:\n# Address\tSize\tFile  Name\n0x1000\t0x10\t[  1] _main\n";
    check_map("hello", map, None)?;
    let mut seeded = map.to_vec();
    seeded.extend_from_slice(
        b"0x1010\t0x10\t[  1] __RNvX31exact_engine_origin_development11Development8compiled\n",
    );
    refuse(
        check_map("hello", &seeded, None),
        "hello: development constructor",
    );
    Ok(())
}

#[test]
#[ignore = "relinks a simulator product with a second shown constructor"]
fn a_product_with_a_live_shown_back_guards_constructor_is_refused() -> Result<()> {
    let ordinary_root = "_exact_clock_shown_create_styled_inputs_back_guards";
    let seed = SeedDirectory::new("second-root")?;
    let local = root().join("apps/notes/fixtures/local/app.contract");
    let double = build_seed_of("notebook", &local, true, &seed.0, &|args| {
        args.extend(strings(&["-Xlinker", "-u", "-Xlinker", ordinary_root]));
        Ok(())
    })?;
    refuse(
        check_origin(&double),
        &format!("notebook: second engine root {ordinary_root}"),
    );
    Ok(())
}

#[test]
#[ignore = "links an ordinary simulator control at the seed's output path"]
fn an_origin_link_seed_stays_in_the_directory_owned_by_the_test() -> Result<()> {
    let seed = SeedDirectory::new("control")?;
    let out = seed.0.clone();
    let control = build_seed("notes", false, &out, &|_| Ok(()))?;
    assert_eq!(control.bundle.parent(), Some(out.as_path()));
    drop(seed);
    assert!(!out.exists());
    Ok(())
}

fn check_output(args: &[String], out: &Path) -> Result<()> {
    let Some([_, executable]) = args.windows(2).find(|pair| pair[0] == "-o") else {
        return Err("the origin link seed has no executable output".into());
    };
    let path = Path::new(executable);
    let inside_out = path.parent().is_some_and(|bundle| {
        bundle.parent() == Some(out) && bundle.extension().is_some_and(|e| e == "app")
    });
    if !inside_out {
        return Err("the origin link seed is outside the directory owned by the test".into());
    }
    Ok(())
}

#[test]
#[ignore = "links a simulator product to qualify the carrier's scroll input"]
fn the_origin_carrier_links_scrolling_input() -> Result<()> {
    let seed = SeedDirectory::new("flat-scroll")?;
    let source = default_notebook();
    let product = build_seed_of("notebook", &source, true, &seed.0, &|_| Ok(()))?;
    let map = ledger::product_link_map(&product)?;
    let envelope =
        fs::read(product.bundle.join(origin_product::RESOURCE)).map_err(|e| e.to_string())?;
    check_map("notebook", &map, Some(&envelope))?;
    check_origin_clock(&map, "exact_origin_view_open", false)?;
    // A release compiled with INPUTS=false loses this host entry.
    let (missing, kept): (Vec<_>, Vec<_>) = map
        .split_inclusive(|&byte| byte == b'\n')
        .partition(|line| scroll_input(line.strip_suffix(b"\n").unwrap_or(line)));
    assert_eq!(
        missing.len(),
        1,
        "remove one scroll entry from the live map"
    );
    refuse(
        check_map("notebook", &kept.concat(), Some(&envelope)),
        "notebook: selected origin constructor has no scroll input",
    );
    Ok(())
}

#[test]
#[ignore = "links simulator SDK products against recorded same-path control builds"]
fn origin_product_links_once_and_ordinary_products_keep_their_bytes() -> Result<()> {
    // Save ordinary release products built on main at these same output paths, with Hello's
    // Product.bundle_bytes as bundle-bytes beside the saved bundle.
    // A different path can change the Mach-O UUID and simulator signature.
    let controls = PathBuf::from(std::env::var_os("EXACT_ORIGIN_CONTROL_PRODUCTS").ok_or(
        "set EXACT_ORIGIN_CONTROL_PRODUCTS to the directory of recorded simulator control products",
    )?);
    let origin = build_origin_product(RELEASE)?;
    check_origin(&origin)?;
    let out = origin
        .bundle
        .parent()
        .ok_or("product has no build directory")?;
    // Cargo names the archive it already built.
    let envelope =
        fs::read(origin.bundle.join(origin_product::RESOURCE)).map_err(|e| e.to_string())?;
    let selected = crate::selection::OriginArchive::for_envelope(&envelope)?;
    let archive = origin_product::archive(
        out,
        catalogue::target(RELEASE.simulator),
        "rust",
        "shown",
        (false, selected, false),
    )?;
    assert!(archive.is_file());
    let seed = SeedDirectory::new("wrong-archive")?;
    let control = build_seed("notes", false, &seed.0, &|_| Ok(()))?;
    let revision = artifact(&control.executable)?.revision;
    let wrong = build_seed("notes", false, &seed.0, &|args| {
        let matches: Vec<_> = args
            .iter_mut()
            .filter(|arg| arg.ends_with("/libexact_apple_shown.a"))
            .collect();
        let [arg]: [_; 1] = matches
            .try_into()
            .map_err(|_| "the Notes seed needs one shown archive argument")?;
        *arg = archive.display().to_string();
        Ok(())
    })?;
    check_map("notes", &ledger::product_link_map(&wrong)?, None)?;
    refuse(
        same_digest(
            "notes",
            "Notes.app/Notes",
            &artifact(&wrong.executable)?.revision,
            &revision,
        ),
        "notes: Notes.app/Notes differs from its recorded bytes",
    );
    drop(seed);

    for app in ["hello", "apple-list", "notes"] {
        check_ordinary(app, &build_app(RELEASE, app)?, &controls)?;
    }
    Ok(())
}

#[test]
#[ignore = "links and records the Notebook release with the iOS device SDK"]
fn origin_product_device_ledger_records_the_release_link() -> Result<()> {
    let product = build_origin_product(Options {
        simulator: false,
        ..RELEASE
    })?;
    check_origin(&product)?;
    eprintln!(
        "Notebook device release: executable {} B, bundle {} B",
        product.executable_bytes, product.bundle_bytes
    );
    if std::env::var_os("EXACT_RECORD_ORIGIN_LEDGER").is_some_and(|value| value == "1") {
        crate::ratchets::recording::record_device_product("notes", "notebook", &product)
    } else {
        crate::ratchets::check_product("notebook", &product)
    }
}

fn default_notebook() -> PathBuf {
    root().join("apple/tool/tests/origin/default-order/app.contract")
}

#[test]
#[ignore = "links two simulator Notebook products, one per collection selection"]
fn only_a_declared_order_links_the_projected_fold() -> Result<()> {
    let seed = SeedDirectory::new("orders")?;
    let default = default_notebook();
    let notebook = root().join("apps/notes/fixtures/local/app.contract");
    let generic = seed.0.join("elapsed");
    fs::create_dir(&generic).map_err(|e| e.to_string())?;
    fs::copy(default.with_file_name("app.json"), generic.join("app.json"))
        .map_err(|e| e.to_string())?;
    let mut source = fs::read_to_string(&default).map_err(|e| e.to_string())?;
    let add = "notes.add(Note(title=draft))";
    assert_eq!(source.matches(add).count(), 1);
    let order = "  order (id)\n";
    assert_eq!(source.matches(order).count(), 1);
    source = source.replace(add, "notes.add(Note(title=performanceNow().toString()))");
    let projected = generic.join("app.contract");
    fs::write(&projected, source.replace(order, "  order (id desc)\n"))
        .map_err(|e| e.to_string())?;

    let mut maps = Vec::new();
    let mut archives = Vec::new();
    let out = seed.0.join("product");
    fs::create_dir(&out).map_err(|e| e.to_string())?;
    for (name, source, expected_open) in [
        ("default", &default, "exact_origin_view_open"),
        (
            "projected elapsed only",
            &projected,
            "exact_origin_view_open_monotonic",
        ),
        ("notebook", &notebook, "exact_origin_view_open_clocked"),
    ] {
        let selected_archive = std::cell::OnceCell::new();
        let product = build_seed_of("notebook", source, true, &out, &|args| {
            let archive = PathBuf::from(archive_argument(args)?.as_str());
            selected_archive
                .set(archive)
                .map_err(|_| "archive selected twice")?;
            Ok(())
        })?;
        check_origin_of(&product, source, expected_open)?;
        let map = ledger::product_link_map(&product)?;
        let archive = selected_archive
            .into_inner()
            .ok_or("no origin archive was selected")?;
        let digest = artifact(&archive)?.revision;
        archives.push((archive, digest));
        eprintln!(
            "Notebook {name}: executable {} B, bundle {} B, {}",
            product.executable_bytes,
            product.bundle_bytes,
            artifact(&product.executable)?.revision
        );
        maps.push(map);
    }
    let wall = seed.0.join("wall");
    fs::create_dir(&wall).map_err(|e| e.to_string())?;
    fs::copy(notebook.with_file_name("app.json"), wall.join("app.json"))
        .map_err(|e| e.to_string())?;
    let source = fs::read_to_string(&notebook).map_err(|e| e.to_string())?;
    let elapsed = " + performanceNow()";
    assert_eq!(source.matches(elapsed).count(), 2);
    let path = wall.join("app.contract");
    fs::write(&path, source.replace(elapsed, "")).map_err(|e| e.to_string())?;
    let wall = build_seed_of("notebook", &path, true, &out, &|_| Ok(()))?;
    check_origin_of(&wall, &path, "exact_origin_view_open_wall")?;

    let timed_dir = seed.0.join("timed");
    fs::create_dir(&timed_dir).map_err(|e| e.to_string())?;
    fs::copy(
        notebook.with_file_name("app.json"),
        timed_dir.join("app.json"),
    )
    .map_err(|e| e.to_string())?;
    let view_anchor = "  view\n";
    assert_eq!(source.matches(view_anchor).count(), 1);
    let timed_path = timed_dir.join("app.contract");
    fs::write(
        &timed_path,
        source.replace(
            view_anchor,
            "  task closeSoon when opened != \"\" key=opened\n    after(250, done)\n  view\n",
        ),
    )
    .map_err(|e| e.to_string())?;
    let timed_archive = std::cell::OnceCell::new();
    let timed = build_seed_of("notebook", &timed_path, true, &out, &|args| {
        let archive = PathBuf::from(archive_argument(args)?.as_str());
        timed_archive
            .set(archive)
            .map_err(|_| "archive selected twice")?;
        Ok(())
    })?;
    check_origin_of(&timed, &timed_path, "exact_origin_view_open_clocked")?;
    let timed_envelope =
        fs::read(timed.bundle.join(origin_product::RESOURCE)).map_err(|e| e.to_string())?;
    let timed_archive = timed_archive.into_inner().ok_or("no timed archive")?;
    assert_ne!(
        timed_archive.parent(),
        archives[2].0.parent(),
        "the timer archive must not replace the untimed Notebook archive"
    );

    // A timer with no authored elapsed read opens on the live clock and links its wake.
    let timer_only_dir = seed.0.join("timer-only");
    fs::create_dir(&timer_only_dir).map_err(|e| e.to_string())?;
    fs::copy(
        notebook.with_file_name("app.json"),
        timer_only_dir.join("app.json"),
    )
    .map_err(|e| e.to_string())?;
    let timer_only_path = timer_only_dir.join("app.contract");
    let timer = "  task closeSoon when opened != \"\" key=opened\n    after(250, done)\n  view\n";
    fs::write(
        &timer_only_path,
        source.replace(elapsed, "").replace(view_anchor, timer),
    )
    .map_err(|e| e.to_string())?;
    let timer_only = build_seed_of("notebook", &timer_only_path, true, &out, &|_| Ok(()))?;
    check_origin_of(
        &timer_only,
        &timer_only_path,
        "exact_origin_view_open_clocked",
    )?;

    // A timed product linked with the untimed Notebook archive has no wake entries.
    let result = build_seed_of("notebook", &timed_path, true, &out, &|args| {
        *archive_argument(args)? = archives[2].0.display().to_string();
        Ok(())
    });
    let message = result.unwrap_err().to_string();
    assert!(
        message.contains("Undefined symbols") && message.contains("_exact_origin_view_wake"),
        "{message}"
    );
    eprintln!("Untimed archive refused at link: missing _exact_origin_view_wake");

    // The ordinary Notebook executable given the timer plan refuses it before its lease.
    let swapped_out = seed.0.join("swapped");
    fs::create_dir(&swapped_out).map_err(|e| e.to_string())?;
    let swapped = build_seed_of("notebook", &notebook, true, &swapped_out, &|_| {
        let resource = swapped_out
            .join("Notebook.app")
            .join(origin_product::RESOURCE);
        fs::write(resource, &timed_envelope).map_err(|e| e.to_string().into())
    })?;
    check_origin_clock(
        &ledger::product_link_map(&swapped)?,
        "exact_origin_view_open_clocked",
        false,
    )?;
    refused_before_lease(&swapped)?;

    let [(flat, original), (ordered, _), (stamped, _)] =
        <[_; 3]>::try_from(archives).map_err(|_| "three archives")?;
    assert_ne!(ordered.parent(), stamped.parent());
    assert_ne!(
        flat.parent(),
        ordered.parent(),
        "the archive directories must differ"
    );
    assert_eq!(
        artifact(&flat)?.revision,
        original,
        "the ordered build replaced the flat archive"
    );
    for (source, archive, mode) in [
        (&projected, &flat, OriginCollection::Projected),
        (&default, &ordered, OriginCollection::Flat),
        (&notebook, &ordered, OriginCollection::Notebook),
        (&projected, &stamped, OriginCollection::Projected),
    ] {
        let result = build_seed_of("notebook", source, true, &out, &|args| {
            *archive_argument(args)? = archive.display().to_string();
            Ok(())
        });
        let message = result.unwrap_err().to_string();
        let symbol = format!("_{}", mode.constructor());
        assert!(
            message.contains("Undefined symbols") && message.contains(&symbol),
            "{message}"
        );
        eprintln!("Swapped archive refused at link: missing {symbol}");
    }
    let [default, projected, stamped] = <[_; 3]>::try_from(maps).map_err(|_| "three maps")?;
    refuse(
        check_write_stamps("notebook", &stamped, false),
        "notebook: write stamp selection differs",
    );
    // A registry that always selected the projected entries links the fold into the default.
    refuse(
        check_projected("notebook", &projected, false),
        "notebook: unselected projected entry",
    );
    // One that always selected the flat entries links none for the declared order.
    refuse(
        check_projected("notebook", &default, true),
        "notebook: the declared order links no 17advance_projected",
    );
    Ok(())
}

/// Launch `product` on a fresh simulator: its start refuses the plan by its product links,
/// and the collection's directory was never created.
fn refused_before_lease(product: &Product) -> Result<()> {
    let mut device = crate::simulator::Simulator::fresh_named("origin-swap")?;
    let result = (|| -> Result<()> {
        device.install(product)?;
        let documents = device.documents(product)?;
        let data = documents
            .parent()
            .ok_or("the documents directory has a container")?
            .join("Library/Application Support/Origin");
        let (frame, pid) = device.launch(product, "origin.json", &[])?;
        device.stop(pid)?;
        eprintln!("swapped plan: {frame}");
        let expected = "collection \"notes\": regenerate its product links from the admitted plan";
        if frame["refusal"] != expected || !frame["firstRevision"].is_null() {
            return Err(
                format!("the swapped plan was not refused before it opened: {frame}").into(),
            );
        }
        if data.exists() {
            return Err(format!("the refused start created {}", data.display()).into());
        }
        Ok(())
    })();
    let deleted = device.delete();
    result.and(deleted)
}

fn archive_argument(args: &mut [String]) -> Result<&mut String> {
    let matches: Vec<_> = args
        .iter_mut()
        .filter(|arg| arg.ends_with("/libexact_apple_origin.a"))
        .collect();
    let [archive]: [_; 1] = matches
        .try_into()
        .map_err(|_| "the link needs one origin archive")?;
    Ok(archive)
}
