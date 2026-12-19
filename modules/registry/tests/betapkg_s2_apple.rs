//! The Beta Apple adapters on the iOS Simulator (LLP 1172.008 E3, E7, E9).
//!
//! Every Swift slice of the thirteen Beta packages typechecks alone with
//! `-swift-version 6 -warnings-as-errors` against the `iphonesimulator` SDK, from the sources
//! the slice declares and the protocol `generate_swift6` emits; each package with two slices
//! typechecks both in one module from `generate_swift6_package`. A behavioural probe per
//! package (`betapkg_s2_apple/<package>.swift`) is linked with its adapter, its generated
//! interface and the runtime, and runs on a Simulator device this test creates and deletes.
//! Clipboard and local-server link their Rust core, built for the Simulator. Each seed removes
//! one guard from an adapter and its probe refuses it by name.
#![forbid(unsafe_code)]

#[path = "betapkg_s2_apple/harness.rs"]
mod harness;
#[path = "betapkg_s2_apple/seeds.rs"]
mod seeds;

use exact_module_schema::codegen::{generate_swift6, generate_swift6_package};
use exact_module_schema::ModuleSchema;
use harness::*;
use std::path::{Path, PathBuf};

/// One Swift slice: its package directory, schema and the sources it declares, relative to
/// the package directory.
pub struct Slice {
    pub dir: &'static str,
    pub slice: &'static str,
    pub schema: fn() -> ModuleSchema,
    pub swift: &'static [&'static str],
}

pub const SLICES: &[Slice] = &[
    Slice {
        dir: "auth-session",
        slice: "core",
        schema: exact_pkg_auth_session::schema,
        swift: &["swift/ExactAuthSession.swift"],
    },
    Slice {
        dir: "background",
        slice: "sync",
        schema: exact_pkg_background::schema,
        swift: &[
            "swift/ExactBackgroundStore.swift",
            "swift/ExactBackground.swift",
        ],
    },
    Slice {
        dir: "clipboard",
        slice: "core",
        schema: exact_pkg_clipboard::schema,
        swift: &["swift/ExactClipboard.swift"],
    },
    Slice {
        dir: "device",
        slice: "core",
        schema: exact_pkg_device::schema,
        swift: &["swift/ExactDevice.swift"],
    },
    Slice {
        dir: "keyboard",
        slice: "core",
        schema: exact_pkg_keyboard::schema,
        swift: &["swift/ExactKeyboard.swift"],
    },
    Slice {
        dir: "local-auth",
        slice: "core",
        schema: exact_pkg_local_auth::schema,
        swift: &["swift/ExactLocalAuth.swift"],
    },
    Slice {
        dir: "local-server",
        slice: "loopback",
        schema: exact_pkg_local_server::schema,
        swift: &["swift/ExactLocalServer.swift"],
    },
    Slice {
        dir: "media",
        slice: "audio",
        schema: exact_pkg_media::schema,
        swift: &["swift/ExactMedia.swift"],
    },
    Slice {
        dir: "media",
        slice: "camera",
        schema: exact_pkg_media::schema,
        swift: &["swift/ExactMediaCamera.swift"],
    },
    Slice {
        dir: "notifications",
        slice: "local",
        schema: exact_pkg_notifications::schema,
        swift: &["swift/ExactNotifications.swift"],
    },
    Slice {
        dir: "oauth",
        slice: "protocol",
        schema: exact_pkg_oauth::schema,
        swift: &["swift/ExactOAuth.swift"],
    },
    Slice {
        dir: "photos",
        slice: "picker",
        schema: exact_pkg_photos::schema,
        swift: &["swift/ExactPhotos.swift"],
    },
    Slice {
        dir: "sign-in",
        slice: "apple",
        schema: exact_pkg_sign_in::schema,
        swift: &["swift/ExactSignIn.swift"],
    },
    Slice {
        dir: "sign-in",
        slice: "google",
        schema: exact_pkg_sign_in::schema,
        swift: &["swift/ExactSignInGoogle.swift"],
    },
    Slice {
        dir: "webview",
        slice: "embed",
        schema: exact_pkg_webview::schema,
        swift: &[],
    },
    Slice {
        dir: "webview",
        slice: "partitioned",
        schema: exact_pkg_webview::schema,
        swift: &[],
    },
];

/// The Swift sources `slice` declares. The WebView slices name theirs in the shipped
/// declaration (`declarations/webview.json`, `slices.<slice>.adapterSources.ios`).
pub fn declared_sources(slice: &Slice) -> Vec<String> {
    if !slice.swift.is_empty() {
        return slice.swift.iter().map(|s| s.to_string()).collect();
    }
    let path = modules_root().join(format!("registry/declarations/{}.json", slice.dir));
    let declaration: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    declaration["slices"][slice.slice]["adapterSources"]["ios"]
        .as_array()
        .unwrap_or_else(|| panic!("{} declares no iOS sources for {}", slice.dir, slice.slice))
        .iter()
        .map(|p| p.as_str().unwrap().to_string())
        .collect()
}

/// The packages whose slices are compiled into one module.
fn packages() -> Vec<&'static str> {
    let mut dirs: Vec<&str> = SLICES.iter().map(|s| s.dir).collect();
    dirs.dedup();
    dirs
}

/// The generated interfaces and declared sources of `slices` (one package), written into
/// `out`, each source passed through `edit`.
pub fn module_sources(
    slices: &[&Slice],
    out: &Path,
    edit: &dyn Fn(&str, String) -> String,
) -> Vec<PathBuf> {
    std::fs::create_dir_all(out).unwrap();
    let schema = (slices[0].schema)();
    let generated = if slices.len() == 1 {
        vec![generate_swift6(&schema, slices[0].slice, "ExactModules").unwrap()]
    } else {
        let names: Vec<&str> = slices.iter().map(|s| s.slice).collect();
        generate_swift6_package(&schema, &names, "ExactModules").unwrap()
    };
    let mut files = Vec::new();
    for file in generated {
        let path = out.join(name_of(Path::new(&file.relative_path)));
        std::fs::write(&path, file.content).unwrap();
        files.push(path);
    }
    let package = modules_root().join("packages").join(slices[0].dir);
    let mut sources: Vec<String> = slices.iter().flat_map(|s| declared_sources(s)).collect();
    sources.sort();
    sources.dedup();
    for rel in sources {
        let original = std::fs::read_to_string(package.join(&rel)).unwrap();
        let path = out.join(name_of(Path::new(&rel)));
        std::fs::write(&path, edit(&rel, original)).unwrap();
        files.push(path);
    }
    files
}

/// Typechecks `slices` (one package) in one module; the compiler's report when it refuses.
fn typecheck(
    slices: &[&Slice],
    tag: &str,
    edit: &dyn Fn(&str, String) -> String,
) -> Result<(), String> {
    let out = scratch(&format!("typecheck-{tag}"));
    let runtime = runtime_module();
    let files = module_sources(slices, &out, edit);
    // Whole-module object emission: Swift 6's data-race diagnostics run on SIL, which
    // `-typecheck` never reaches.
    let module = format!("Probe{}", slices[0].dir.replace('-', "_"));
    let mut args = swift6_args();
    args.extend([
        "-wmo".into(),
        "-c".into(),
        "-module-name".into(),
        module,
        "-o".into(),
    ]);
    args.extend([
        path_str(&out.join("module.o")),
        "-I".into(),
        path_str(&runtime),
    ]);
    args.extend(include_args(slices[0].dir));
    args.extend(files.iter().map(|f| path_str(f)));
    let result = swiftc(&args);
    let _ = std::fs::remove_dir_all(&out);
    result
}

#[test]
#[ignore = "needs xcrun and the iOS Simulator SDK"]
fn every_swift_slice_typechecks_alone_and_with_its_package() {
    let mut failures = Vec::new();
    let mut passed = 0;
    for slice in SLICES {
        let tag = format!("{}-{}", slice.dir, slice.slice);
        match typecheck(&[slice], &tag, &|_, s| s) {
            Ok(()) => passed += 1,
            Err(e) => failures.push(format!("{tag}:\n{e}")),
        }
    }
    for dir in packages() {
        let slices: Vec<&Slice> = SLICES.iter().filter(|s| s.dir == dir).collect();
        if slices.len() < 2 {
            continue;
        }
        match typecheck(&slices, &format!("{dir}-package"), &|_, s| s) {
            Ok(()) => passed += 1,
            Err(e) => failures.push(format!("{dir} (all slices):\n{e}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    // Sixteen slices alone, and media, sign-in and webview with both slices.
    assert_eq!(passed, 19);
    assert_eq!(packages().len(), 13);
    println!("Swift 6 typecheck against iphonesimulator: {passed} modules");
}

/// Seed: the partitioned slice built without the profile helpers it declares fails.
#[test]
#[ignore = "needs xcrun and the iOS Simulator SDK"]
fn seeded_partitioned_slice_without_its_declared_helpers_fails_to_typecheck() {
    let partitioned = SLICES.iter().find(|s| s.slice == "partitioned").unwrap();
    assert!(declared_sources(partitioned)
        .iter()
        .any(|s| s.ends_with("ExactWebViewProfileHelpers.swift")));
    let err = typecheck(&[partitioned], "seed-partitioned-helpers", &|rel, s| {
        if rel.ends_with("ExactWebViewProfileHelpers.swift") {
            String::new()
        } else {
            s
        }
    })
    .unwrap_err();
    assert!(err.contains("cannot find"), "{err}");
}

/// Seed: an adapter that captures a non-`Sendable` value across a concurrency boundary fails
/// Swift 6's strict checking under `-warnings-as-errors`.
#[test]
#[ignore = "needs xcrun and the iOS Simulator SDK"]
fn seeded_strict_concurrency_violation_fails_to_typecheck() {
    let oauth = SLICES.iter().find(|s| s.dir == "oauth").unwrap();
    let err = typecheck(&[oauth], "seed-sendable", &|_, s| {
        s + "\nfinal class SeededUnchecked { var count = 0 }\n\
             func seededRace(_ value: SeededUnchecked) {\n\
             \x20 Task.detached { value.count += 1 }\n}\n"
    })
    .unwrap_err();
    assert!(err.contains("SeededUnchecked"), "{err}");
    assert!(
        err.contains("Sendable") || err.contains("data race"),
        "{err}"
    );
}

/// P12: no adapter declares process-wide mutable state. A `static var`, a file-scope `var`, a
/// `nonisolated(unsafe)` binding, or a `static let` or file-scope `let` that holds a class,
/// actor, lock, atomic or mutable container is refused, except where the platform resource
/// itself is process-wide and the line is named here with its reason.
const PROCESS_WIDE_EXCEPTIONS: &[(&str, &str, &str)] = &[(
    "media/swift/ExactMedia.swift",
    "public static let process = ExactMediaAudioSessions()",
    "AVAudioSession is one per process, so the count of its holders is too",
)];

/// Types whose instances hold mutable state: the classes and actors any of `sources`
/// declares, and the platform's locks, atomics and mutable containers.
fn reference_types<'a>(sources: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut types: Vec<String> = [
        "OSAllocatedUnfairLock",
        "NSLock",
        "NSRecursiveLock",
        "NSCondition",
        "NSMutable",
        "NSCache",
        "Mutex",
        "Atomic",
    ]
    .map(String::from)
    .to_vec();
    for line in sources.into_iter().flat_map(str::lines) {
        let words: Vec<&str> = line
            .split("//")
            .next()
            .unwrap_or("")
            .split_whitespace()
            .collect();
        if let Some(i) = words.iter().position(|w| *w == "class" || *w == "actor") {
            if let Some(name) = words.get(i + 1) {
                let name = name.split(['<', ':', '{', '(']).next().unwrap();
                if name.chars().next().is_some_and(char::is_uppercase) {
                    types.push(name.to_string());
                }
            }
        }
    }
    types
}

/// Persistent lexer state across Swift lines for comments and multiline strings.
#[derive(Default)]
struct SwiftScanState {
    block_comment: usize,
    multiline_str: Option<usize>, // Some(hash_count) while inside `#*""" ... """#*`
}

/// Strips `//` and nested `/* ... */` comments outside Swift string literals (single-line,
/// multiline `"""`, and `#`-delimited raw strings) in one UTF-8-preserving pass, returning the
/// uncommented code and its net `{`/`}` brace delta outside strings and comments.
fn scan_swift_line(line: &str, state: &mut SwiftScanState) -> (String, i32) {
    let bytes = line.as_bytes();
    let mut code = String::with_capacity(line.len());
    let mut delta: i32 = 0;
    let mut single_str: Option<usize> = None;
    let mut escaped = false;
    let mut iter = line.char_indices().peekable();
    let hashes_at = |pos: usize, count: usize| -> bool {
        (0..count).all(|k| bytes.get(pos + k) == Some(&b'#'))
    };
    while let Some((i, ch)) = iter.next() {
        if state.block_comment > 0 {
            if ch == '/' && bytes.get(i + 1) == Some(&b'*') {
                state.block_comment += 1;
                iter.next();
            } else if ch == '*' && bytes.get(i + 1) == Some(&b'/') {
                state.block_comment -= 1;
                iter.next();
            }
            continue;
        }
        if let Some(hashes) = state.multiline_str {
            code.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' && hashes_at(i + 1, hashes) {
                for _ in 0..hashes {
                    if let Some((_, c)) = iter.next() {
                        code.push(c);
                    }
                }
                escaped = true;
            } else if ch == '"'
                && bytes.get(i + 1) == Some(&b'"')
                && bytes.get(i + 2) == Some(&b'"')
                && hashes_at(i + 3, hashes)
            {
                for _ in 0..(2 + hashes) {
                    if let Some((_, c)) = iter.next() {
                        code.push(c);
                    }
                }
                state.multiline_str = None;
            }
            continue;
        }
        if let Some(hashes) = single_str {
            code.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' && hashes_at(i + 1, hashes) {
                for _ in 0..hashes {
                    if let Some((_, c)) = iter.next() {
                        code.push(c);
                    }
                }
                escaped = true;
            } else if ch == '"' && hashes_at(i + 1, hashes) {
                for _ in 0..hashes {
                    if let Some((_, c)) = iter.next() {
                        code.push(c);
                    }
                }
                single_str = None;
            }
            continue;
        }
        if ch == '/' && bytes.get(i + 1) == Some(&b'/') {
            break;
        }
        if ch == '/' && bytes.get(i + 1) == Some(&b'*') {
            state.block_comment += 1;
            iter.next();
            continue;
        }
        if ch == '#' || ch == '"' {
            let mut hashes = 0;
            let mut pos = i;
            while bytes.get(pos) == Some(&b'#') {
                hashes += 1;
                pos += 1;
            }
            if bytes.get(pos) == Some(&b'"') {
                let is_multi =
                    bytes.get(pos + 1) == Some(&b'"') && bytes.get(pos + 2) == Some(&b'"');
                let extra = hashes + if is_multi { 2 } else { 0 };
                code.push(ch);
                for _ in 0..extra {
                    if let Some((_, c)) = iter.next() {
                        code.push(c);
                    }
                }
                if is_multi {
                    state.multiline_str = Some(hashes);
                } else {
                    single_str = Some(hashes);
                }
                continue;
            }
        }
        if ch == '{' {
            delta += 1;
        } else if ch == '}' {
            delta -= 1;
        }
        code.push(ch);
    }
    (code, delta)
}

/// The lines of `source` that declare process-wide mutable state, given the reference
/// `types` of every source in the slice.
fn process_wide_state(source: &str, types: &[String]) -> Vec<String> {
    let holds = |text: &str| {
        let text = text.trim_start();
        types.iter().any(|t| text.starts_with(t.as_str()))
    };
    let mut found = Vec::new();
    let mut depth: i32 = 0;
    let mut scan = SwiftScanState::default();
    for (index, line) in source.lines().enumerate() {
        let (code, delta) = scan_swift_line(line, &mut scan);
        let trimmed = code.trim_start();
        let file_scope = depth == 0;
        let words: Vec<&str> = trimmed.split_whitespace().collect();
        let binds = |keyword: &str| {
            words.iter().position(|w| *w == keyword).is_some_and(|i| {
                words[..i].iter().all(|w| {
                    matches!(
                        *w,
                        "private" | "fileprivate" | "internal" | "public" | "package" | "static"
                    ) || w.starts_with('@')
                })
            })
        };
        let is_static = words.contains(&"static");
        let shared_let = binds("let") && (is_static || file_scope);
        // The declared type, after the name's colon, and the initial value.
        let (head, value) = code.split_once('=').unwrap_or((code.as_str(), ""));
        let annotated = head.split_once(':').map(|(_, t)| t).unwrap_or("");
        let constructs = shared_let
            && (holds(value) || (holds(annotated) && value.trim_start().starts_with(".init(")));
        let mutable =
            (binds("var") && (is_static || file_scope)) || code.contains("nonisolated(unsafe)");
        if mutable || constructs {
            found.push(format!("{}: {}", index + 1, line.trim()));
        }
        depth = (depth + delta).max(0);
    }
    found
}

#[test]
fn no_adapter_declares_process_wide_mutable_state() {
    let mut sources = Vec::new();
    for slice in SLICES {
        for rel in declared_sources(slice) {
            let path = modules_root().join("packages").join(slice.dir).join(&rel);
            let named = format!("{}/{rel}", slice.dir);
            if !sources.iter().any(|(n, _)| *n == named) {
                sources.push((named, std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    let types = reference_types(sources.iter().map(|(_, s)| s.as_str()));
    let mut found = Vec::new();
    let mut excepted = 0;
    for (named, source) in &sources {
        for hit in process_wide_state(source, &types) {
            let exception = PROCESS_WIDE_EXCEPTIONS
                .iter()
                .any(|(file, text, _)| named.ends_with(file) && hit.contains(text));
            if exception {
                excepted += 1;
            } else {
                found.push(format!("{named}:{hit}"));
            }
        }
    }
    assert!(sources.len() >= 17, "read {} sources", sources.len());
    assert!(
        found.is_empty(),
        "process-wide state:\n{}",
        found.join("\n")
    );
    assert_eq!(
        excepted,
        PROCESS_WIDE_EXCEPTIONS.len(),
        "an exception names no line"
    );
    // A class declared in one source is a reference type in every other.
    assert!(types.iter().any(|t| t == "ExactMediaAudioSessions"));
    assert!(
        types.iter().any(|t| t == "ExactWebViewInstance"),
        "{types:?}"
    );
    // Seed: each form is refused.
    let seeded_types = reference_types([
        "final class Coordinator {}\n",
        "actor Registry {}\n",
        "final class Café {}\n",
    ]);
    for seeded in [
        "  static var cache: [String] = []\n",
        "var shared = 0\n",
        "private var shared = 0\n",
        "  nonisolated(unsafe) let registry = Registry()\n",
        "  static let shared = Coordinator()\n",
        "let shared = Coordinator()\n",
        "fileprivate let registry = Registry()\n",
        "  static let held = OSAllocatedUnfairLock(initialState: 0)\n",
        "let held = NSLock()\n",
        "private let counts = Mutex<[String: Int]>([:])\n",
        "  static let next = Atomic<Int>(0)\n",
        "  static let images = NSCache<NSString, NSData>()\n",
        "let pending = NSMutableArray()\n",
        "  static let shared: Coordinator = .init()\n",
        "let held: OSAllocatedUnfairLock<Int> = .init(initialState: 0)\n",
        "#if os(iOS)\n  private let cache = NSCache<NSString, NSData>()\n#endif\n",
        "func endpoint() -> String { \"https://example.com\" }\nprivate var cache = 0\n",
        "let mime = \"\"\"\nimage/*\n\"\"\"\nprivate var cache = 0\n",
        "let marker = #\"a\"b\\#\"# {\"#\nprivate var cache = 0\n",
        "private let shared = Café()\n",
    ] {
        assert_eq!(
            process_wide_state(seeded, &seeded_types).len(),
            1,
            "{seeded}"
        );
    }
    for allowed in [
        "  static let limit: Int = 64 * 1024\n",
        "  static let error = ModuleCallError.custom(code: \"x\")\n",
        "let maxBytes = 4096\n",
        "  static let empty: Data = .init()\n",
        "struct S {\n    let shared = Coordinator()\n    var count = 0\n}\n",
        "let sample = #\"\"\"\n\"\"\"\n\"\"\"#\nfunc work() {\n    var local = 0\n}\n",
    ] {
        assert!(
            process_wide_state(allowed, &seeded_types).is_empty(),
            "{allowed}"
        );
    }
}

#[test]
#[ignore = "needs xcrun, the iOS Simulator SDK and a Simulator runtime"]
fn probes_pass_on_the_simulator() {
    let probes = seeds::all_probes();
    assert_eq!(probes.len(), seeds::PROBE_COUNT, "all probes must run");
    let device = Device::create();
    let mut failures = Vec::new();
    let mut total = 0;
    for &probe in &probes {
        match run_probe(&device, probe, &probe_tag(probe, "pass"), &|_, _, s| s) {
            Ok(count) if count == probe.checks => {
                total += count;
                println!("{}: {count} checks passed", probe.name);
            }
            Ok(count) => failures.push(format!(
                "{}: passed {count} checks, expected {}",
                probe.name, probe.checks
            )),
            Err(e) => failures.push(format!("{}:\n{e}", probe.name)),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    let ran = probes.len();
    assert!(ran > 0 && total > 0, "no probe ran");
    println!("Simulator probes: {total} checks in {ran} probes");
}

/// Probes whose seeds must not run beside another run of the same probe.
const DEVICE_WIDE: &[&str] = &["local-auth"];

#[test]
#[ignore = "needs xcrun, the iOS Simulator SDK and a Simulator runtime"]
fn seeded_adapter_guards_fail_their_probes() {
    let all = seeds::all_seeds();
    assert_eq!(all.len(), seeds::SEED_COUNT, "all seeds must run");
    let device = Device::create();
    let mut failures = Vec::new();
    // A probe that holds a device-wide resource (LocalAuthentication shows one prompt per
    // device) runs its seeds one at a time; the others run four at a time.
    let (alone, shared): (Vec<_>, Vec<_>) = all
        .iter()
        .copied()
        .partition(|s| DEVICE_WIDE.contains(&s.probe));
    let batches: Vec<&[&harness::Seed]> = alone.chunks(1).chain(shared.chunks(4)).collect();
    for batch in batches {
        std::thread::scope(|scope| {
            let runs: Vec<_> = batch
                .iter()
                .map(|seed| {
                    let probe = seeds::probe_of(seed);
                    let device = &device;
                    scope.spawn(move || {
                        run_probe(
                            device,
                            probe,
                            &format!("seed-{}", seed.tag),
                            &|dir, rel, s| {
                                if dir == seed.dir && rel.ends_with(seed.file) {
                                    mutated(s, seed.edits)
                                } else {
                                    s
                                }
                            },
                        )
                    })
                })
                .collect();
            for (seed, run) in batch.iter().zip(runs) {
                match run.join().unwrap() {
                    Ok(count) => failures.push(format!("{}: accepted ({count} checks)", seed.tag)),
                    Err(e) if e.contains(&format!("FAIL {}", seed.message)) => {
                        println!("{}: refused: {}", seed.tag, seed.message)
                    }
                    Err(e) => {
                        failures.push(format!("{}: failed for another reason:\n{e}", seed.tag))
                    }
                }
            }
        });
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    assert!(!all.is_empty(), "no seed ran");
    println!("seeds refused: {}", all.len());
}
