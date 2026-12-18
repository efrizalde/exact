use super::*;

#[test]
fn rust_symbols_are_grouped_by_crate_in_either_mangling() {
    assert_eq!(
        rust_crate("__RNvNtCs1a2B_12exact_kernel4node3new"),
        Some("exact_kernel")
    );
    assert_eq!(
        rust_crate("__RINvNtCsddJKuop4qyB_4core3fmt5writeE"),
        Some("core")
    );
    assert_eq!(rust_crate("__RNCNvC5taffy7compute0"), Some("taffy"));
    assert_eq!(rust_crate("__ZN5alloc3vec3VecE"), Some("alloc"));
    assert_eq!(rust_crate("_$s10ExactHello5LabelC"), None);
}

#[test]
fn every_byte_of_the_map_reaches_a_group() {
    let map = b"# Object files:\n[  0] linker synthesized\n[  1] /tmp/ExactHello-1.o\n[  2] /t/libexact_apple_session.a(exact_apple_session.o)\n[  3] /sdk/libswiftCore.tbd\n# Symbols:\n# Address\tSize    \tFile  Name\n0x1000\t0x10\t[  2] __RNvCs1_12exact_kernel3new\n0x1010\t0x08\t[  2] literal string: \xff\n0x1018\t0x04\t[  1] _$s10ExactHello3AppC\n0x101C\t0x02\t[  3] _swift_retain\n0x101E\t0x02\t[  0] __mh_execute_header\n# Dead Stripped Symbols:\n#        \tSize    \tFile  Name\n<<dead>> \t0x80\t[  2] dead\n";
    let groups = of_link_map(map, 64).unwrap();
    assert_eq!(groups["rust:exact_kernel"], 16);
    assert_eq!(groups["rust-unnamed-data"], 8);
    assert_eq!(groups["swift:ExactHello"], 4);
    assert_eq!(groups["system-imports"], 2);
    assert_eq!(groups["linker-synthesized"], 2);
    assert_eq!(groups[UNOWNED], 32);
    assert_eq!(groups.values().sum::<u64>(), 64);
}

#[test]
fn virtual_zero_fill_does_not_inflate_the_stripped_executable() {
    let map = b"# Object files:\n[ 0] linker synthesized\n\
        # Sections:\n0x1000\t0x04\t__DATA\t__thread_data\n\
        0x1004\t0x04\t__DATA\t__thread_bss\n\
        0x1008\t0x2000\t__DATA\t__bss\n\
        0x3008\t0x10\t__DATA\t__common\n\
        # Symbols:\n0x1000\t0x04\t[ 0] initialized\n\
        0x1004\t0x04\t[ 0] tls\n0x1008\t0x2000\t[ 0] buffer\n\
        0x3008\t0x10\t[ 0] common\n0x3018\t0x04\t[ 0] next\n";
    let groups = of_link_map(map, 16).unwrap();
    assert_eq!(groups["linker-synthesized"], 8);
    assert_eq!(groups[UNOWNED], 8);
    assert!(of_link_map(map, 7).is_err());
}

#[test]
fn live_symbol_scan_continues_after_blank_rows() {
    let map = b"# Symbols:\n# Address\tSize\tFile\tName\n0x0\t0x4\t[ 1] _main\n\n0x4\t0x0\t[ 1] _live_root\n# Dead Stripped Symbols:\n<<dead>>\t0x8\t[ 1] _dead_root\n";
    assert_eq!(
        live_symbols(map).unwrap(),
        [b"_main".as_slice(), b"_live_root"]
    );
}

fn groups(rows: &[(&str, u64)]) -> Ledger {
    rows.iter()
        .map(|&(name, bytes)| (name.into(), bytes))
        .collect()
}

fn compare(recorded: &Ledger, measured: &Ledger) -> Vec<String> {
    check(
        "hello",
        measured,
        recorded,
        executable_bytes(measured),
        measured.values().sum(),
    )
}

#[test]
fn component_growth_uses_its_room_even_if_the_total_is_unchanged() {
    let recorded = groups(&[("small", 1024), ("large", 32_768)]);
    let measured = groups(&[("small", 1000), ("large", 30_050)]);
    assert!(compare(&recorded, &measured).is_empty());
    let seeded = groups(&[("small", 1025), ("large", 30_025)]);
    assert_eq!(
        compare(&recorded, &seeded),
        ["hello small: measured 1025 bytes exceeds ceiling 1024 bytes. Remove bytes."]
    );
}

#[test]
fn shrinking_and_disappearing_groups_pass() {
    let recorded = groups(&[("smaller", 1000), ("gone", 500)]);
    assert!(compare(&recorded, &groups(&[("smaller", 1)])).is_empty());
    assert!(compare(&recorded, &Ledger::new()).is_empty());
}

#[test]
fn an_unrecorded_group_fails_even_with_zero_bytes() {
    for bytes in [0, 3] {
        let measured = groups(&[("rust:never_recorded", bytes)]);
        let failures = compare(&Ledger::new(), &measured);
        assert_eq!(failures.len(), 1);
        assert!(failures[0].contains(&format!(
            "rust:never_recorded: unrecorded group of {bytes} bytes"
        )));
    }
}

#[test]
fn attribution_must_sum_to_the_measured_totals() {
    let measured = groups(&[("code", 1000), ("resource:plan", 20)]);
    assert!(check("hello", &measured, &measured, 1000, 1020).is_empty());
    for (executable, bundle) in [(999, 1020), (1000, 1021)] {
        let failures = check("hello", &measured, &measured, executable, bundle);
        assert_eq!(failures.len(), 1);
        assert!(failures[0].contains("Fix the attribution."));
    }
}

#[test]
fn headers_and_resources_obey_their_own_ceilings() {
    let recorded = groups(&[
        ("rust:code", 4096),
        (UNOWNED, 1024),
        ("resource:plan", 1024),
    ]);
    let measured = groups(&[
        ("rust:code", 3000),
        (UNOWNED, 1025),
        ("resource:plan", 1025),
    ]);
    let failures = compare(&recorded, &measured);
    assert_eq!(failures.len(), 2);
    for group in [UNOWNED, "resource:plan"] {
        assert!(failures.iter().any(|message| message.contains(group)
            && message.contains("measured 1025 bytes exceeds ceiling 1024 bytes")));
    }
}

#[test]
fn generated_source_paths_have_a_named_ceiling() {
    let map = |padding: &str| {
        let mut text = "# Object files:\n[  2] /lib/catalogue.a(rust.o)\n# Symbols:\n".to_string();
        for (crate_name, file) in [("kernel", "schema"), ("plan", "format")] {
            let path = format!("exact3/generated/{crate_name}/{padding}{file}.rs");
            text += &format!(
                "0x1000\t0x{:x}\t[  2] literal string: {path}\n",
                path.len() + 1
            );
        }
        text += "0x1100\t0x10\t[  2] literal string: ordinary app data\n";
        text
    };
    let recorded = of_link_map(map("").as_bytes(), 4096).unwrap();
    let measured = of_link_map(map("abc").as_bytes(), 4096).unwrap();
    let failures = compare(&recorded, &measured);
    assert!(failures
        .iter()
        .any(|f| f.contains("build-source-paths") && f.contains("exceeds ceiling")));
    assert_eq!(
        measured["build-source-paths"] - recorded["build-source-paths"],
        6
    );
    assert_eq!(measured["rust-unnamed-data"], 16);
    let mut seed = measured.clone();
    *seed.get_mut("rust-unnamed-data").unwrap() += 1;
    *seed.get_mut(UNOWNED).unwrap() -= 1;
    assert!(compare(&recorded, &seed)
        .iter()
        .any(|f| f.contains("rust-unnamed-data")
            && f.contains("measured 17 bytes exceeds ceiling 16 bytes")));
    assert_eq!(seed.values().sum::<u64>(), 4096);
}

#[test]
fn stable_generated_source_names_reach_the_path_group() {
    assert_eq!(
        group(
            "literal string: exact3/generated/exact-kernel/schema.rs",
            "/lib/catalogue.a(rust.o)",
            None,
        ),
        BUILD_PATHS
    );
}

#[test]
fn vector_archive_bytes_have_their_own_group() {
    let map = b"# Object files:\n[ 1] libExactVectors.a(VectorRecord.o)\n# Symbols:\n0x0\t0x10\t[ 1] _vector_decode\n";
    let actual = super::of_link_map(map, 16).unwrap();
    assert_eq!(actual.get("swift:ExactVectors"), Some(&16));
    assert!(!actual.contains_key("rust-unnamed-data"));
}

#[test]
fn transport_swift_is_counted_against_the_swift_ceiling() {
    let map = b"# Object files:\n[ 1] libExactTransport.a(Carrier.o)\n[ 2] ExactHello-1.o\n[ 3] libexact_apple_transport.a(rust.o)\n# Symbols:\n0x0\t0x18\t[ 1] literal string: carrier\n0x18\t0x8\t[ 2] _$s10ExactHello3AppC\n0x20\t0x10\t[ 3] literal string: rust\n";
    let measured = of_link_map(map, 64).unwrap();
    assert_eq!(measured["swift:ExactTransport"], 24);
    assert_eq!(components(&measured)["swift"], 32);
    assert_eq!(measured["rust-unnamed-data"], 16);

    let mut recorded = components(&measured);
    recorded.insert("swift".into(), 1024);
    assert!(compare(&recorded, &measured).is_empty());
    let mut seed = measured;
    *seed.get_mut("swift:ExactTransport").unwrap() += 5 * 1024;
    assert_eq!(
        compare(&recorded, &seed),
        ["hello swift: measured 5152 bytes exceeds ceiling 1024 bytes. Remove bytes."]
    );
}

#[test]
fn product_module_swift_objects_are_attributed_under_swift() {
    let map = b"# Object files:\n[ 1] /tmp/Plant_Life-1a2b3c.o\n[ 2] /tmp/ExactHost.o\n[ 3] /tmp/Clock.o\n# Symbols:\n0x0\t0x10\t[ 1] _$s10Plant_Life11AppDelegateC\n0x10\t0x8\t[ 1] _main\n0x18\t0x4\t[ 2] _$s10Foundation3URLV\n0x1c\t0x10\t[ 2] _$s5Notes13SceneDelegateC\n0x2c\t0x4\t[ 2] _$s12_Concurrency4TaskV13SceneDelegateC\n0x30\t0x4\t[ 3] _exact_clock_now\n";
    let measured = of_link_map(map, 64).unwrap();
    assert_eq!(measured["swift:Plant_Life"], 24);
    assert_eq!(measured["swift:Notes"], 24);
    assert_eq!(measured["object:Clock.o"], 4);
    assert_eq!(components(&measured)["swift"], 48);

    // An app literally named ExactHost still overrides an earlier foreign symbol in ExactHost.o.
    let exact_host_map = b"# Object files:\n[ 1] /tmp/ExactHost.o\n# Symbols:\n0x0\t0x4\t[ 1] _$s10Foundation3URLV\n0x4\t0x10\t[ 1] _$s9ExactHost13SceneDelegateC\n";
    let exact_host = of_link_map(exact_host_map, 32).unwrap();
    assert_eq!(exact_host["swift:ExactHost"], 20);

    // Substring collisions in object paths (`ExactHelloKit`, `compiler_builtins`) must not
    // override confirmed standalone Swift ownership, while genuine archives stay Rust.
    let edge_map = b"# Object files:\n[ 1] /tmp/ExactHelloKit-1.o\n[ 2] /tmp/compiler_builtins-1.o\n[ 3] /tmp/Clock.o\n[ 4] /tmp/libcompiler_builtins-abc.rlib(compiler_builtins-abc.o)\n# Symbols:\n0x0\t0x10\t[ 1] _$s13ExactHelloKit11AppDelegateC\n0x10\t0x8\t[ 1] _main\n0x18\t0x10\t[ 2] _$s17compiler_builtins11AppDelegateC\n0x28\t0x8\t[ 2] _main\n0x30\t0x4\t[ 3] _exact_clock_now\n0x34\t0x6\t[ 4] ___muloti4\n";
    let edges = of_link_map(edge_map, 64).unwrap();
    assert_eq!(edges["swift:ExactHelloKit"], 24);
    assert_eq!(edges["swift:compiler_builtins"], 24);
    assert_eq!(edges["object:Clock.o"], 4);
    assert_eq!(edges["rust:compiler_builtins"], 6);
    assert_eq!(components(&edges)["swift"], 48);

    // Explicit app module from Info.plist attributes Unicode Swift objects without Punycode parsing.
    let unicode_map = "# Object files:\n[ 1] /tmp/Café-1.o\n# Symbols:\n0x0\t0x10\t[ 1] _$s007Caf_dma11AppDelegateCN\n0x10\t0x8\t[ 1] _main\n".as_bytes();
    let unicode = of_link_map_for_module(unicode_map, 32, Some("Café")).unwrap();
    assert_eq!(unicode["swift:Café"], 24);

    // A "Clock" app with a separate C Clock.o must keep C symbols on object:Clock.o (R7).
    let clock_map = b"# Object files:\n[ 1] /tmp/Clock-1.o\n[ 2] /tmp/Clock.o\n# Symbols:\n0x0\t0x10\t[ 1] _$s5Clock11AppDelegateCN\n0x10\t0x4\t[ 2] _exact_process_start\n";
    let clock = of_link_map_for_module(clock_map, 20, Some("Clock")).unwrap();
    assert_eq!(clock["swift:Clock"], 16);
    assert_eq!(clock["object:Clock.o"], 4);
    assert_eq!(components(&clock)["swift"], 16);

    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("Clock.app");
    std::fs::create_dir_all(&bundle).unwrap();
    std::fs::write(
        bundle.join("Info.plist"),
        "<plist><dict><key>UISceneDelegateClassName</key><string>Clock.SceneDelegate</string></dict></plist>",
    )
    .unwrap();
    let exe_path = bundle.join("Clock");
    std::fs::write(&exe_path, [0u8; 20]).unwrap();
    let map_path = dir.path().join("link.map");
    std::fs::write(&map_path, clock_map).unwrap();
    let from_bundle = of_bundle(&map_path, &bundle, &exe_path).unwrap();
    assert_eq!(from_bundle["swift:Clock"], 16);
    assert_eq!(from_bundle["object:Clock.o"], 4);
}

/// A link map of the linker's shape with `symbols` live and one symbol dead-stripped.
fn link(objects: &str, symbols: &str) -> Vec<u8> {
    format!(
        "# Object files:\n[  0] linker synthesized\n[  1] /t/libexact_apple_session.a(exact_apple_session-f2911ab5986d8c99.exact_apple_session.c2ce7bfe256b05ff-cgu.0.rcgu.o)\n{objects}# Sections:\n# Symbols:\n# Address\tSize    \tFile  Name\n{symbols}# Dead Stripped Symbols:\n#        \tSize    \tFile  Name\n<<dead>> \t0x00000080\t[  1] __RNvCs1_12exact_runner4boot\n<<dead>> \t0x00000010\t[  1] _exact_links_create\n"
    )
    .into_bytes()
}

/// A product on the core: its own crates, the shared ones, a symbol whose name only
/// resembles a forbidden one, and what the linker dead-stripped.
const CLEAN: &str = "0x1000\t0x00000040\t[  1] __RNvCs8ROk3KD5bLw_10exact_core3run\n0x1040\t0x00000020\t[  1] __RINvNtCsddJKuop4qyB_4core3ptr9drop_glueNtCs8ROk3KD5bLw_10exact_core4NodeECshGaCjrDaAHo_19exact_apple_session\n0x1060\t0x00000010\t[  1] __RNvCs2_16exact_kernel_not3new\n0x1070\t0x00000008\t[  1] _exact_session_create\n";

#[test]
fn a_link_that_holds_nothing_forbidden_passes_the_gate() {
    assert_eq!(forbidden(&link("", CLEAN)), Forbidden::default());
}

/// One live symbol of `bytes` added to the clean link.
fn seeded(bytes: u64, symbol: &str) -> Forbidden {
    let row = format!("0x2000\t0x{bytes:08X}\t[  1] {symbol}\n");
    forbidden(&link("", &format!("{CLEAN}{row}")))
}

fn held(group: &'static str, name: &'static str, bytes: [u64; 3]) -> Vec<Held> {
    let [owned, inlined, named] = bytes;
    vec![Held {
        group,
        name,
        owned,
        inlined,
        named,
    }]
}

/// The seed: the clean link with one of each thing the gate forbids added. Each is
/// refused by its class, group and crate, and by nothing else.
#[test]
fn a_link_seeded_with_each_forbidden_thing_is_refused_by_each() {
    let objects = "[  2] /t/libstd-0f1e2d3c4b5a6978.rlib(std-0f1e2d3c4b5a6978.std.9b8c7d6e5f4a3b2c-cgu.0.rcgu.o)\n";
    let seeded = [
        // A forbidden crate's own code.
        "0x2000\t0x00000100\t[  1] __RNvNtCskpv7AZl1AqF_12exact_kernel5style4read\n",
        // Another crate's generic instantiated over a forbidden crate's closure.
        "0x2100\t0x00000014\t[  1] __RINvNtCsddJKuop4qyB_4core4iter4foldNCNvNtCs4K7WHyT7ZMf_10serde_json3map3get0ECs8ROk3KD5bLw_10exact_core\n",
        // A shared generic a forbidden crate only instantiated names nothing of that crate.
        "0x2180\t0x0000001C\t[  1] __RNvXs1g_NtCsddJKuop4qyB_4core3fmtRmNtB6_5Debug3fmtCs4u1MySUn23Y_9cssparser.42\n",
        // A prefix group, in the legacy mangling.
        "0x2200\t0x00000030\t[  1] __ZN14icu_normalizer4data17h0123456789abcdefE\n",
        // A crate root written without a disambiguator.
        "0x2280\t0x00000004\t[  1] __RNvC12exact_runner4boot\n",
        // A reachable sentinel entry point.
        "0x2300\t0x00000008\t[  1] _exact_links_create\n",
    ]
    .concat();
    let read = forbidden(&link(objects, &format!("{CLEAN}{seeded}")));
    assert_eq!(
        read.findings(),
        [
            "object of std: std in /t/libstd-0f1e2d3c4b5a6978.rlib(std-0f1e2d3c4b5a6978.std.9b8c7d6e5f4a3b2c-cgu.0.rcgu.o)",
            "contribution of copied-engine: exact_kernel holds 256 B",
            "contribution of copied-engine: exact_runner holds 4 B",
            "contribution of routing: icu_ holds 48 B",
            "contribution of json-parser: symbols instantiated over serde_json's functions hold 20 B",
            "sentinel of copied-engine: _exact_links_ in 1 live symbols",
        ]
    );
    assert_eq!(read.named_only(), Vec::<String>::new());
}

#[test]
fn taffy_is_refused_and_std_core_copied_engine_gate_allows_std() {
    let std_objects = "[  2] /t/libstd-0f1e2d3c4b5a6978.rlib(std-0f1e2d3c4b5a6978.std.9b8c7d6e5f4a3b2c-cgu.0.rcgu.o)\n";
    let std_only_symbols = "0x2100\t0x00000014\t[  1] __RINvNtCsddJKuop4qyB_4core4iter4foldNCNvNtCs4K7WHyT7ZMf_10serde_json3map3get0ECs8ROk3KD5bLw_10exact_core\n";
    let std_clean = forbidden(&link(std_objects, &format!("{CLEAN}{std_only_symbols}")));
    assert!(
        !std_clean.findings().is_empty(),
        "no_std Core Hello gate still refuses std and serde_json"
    );
    assert_eq!(
        std_clean.copied_engine_findings(),
        Vec::<String>::new(),
        "std Core copied-engine gate allows std and serde_json when copied-engine is absent"
    );

    // W1 seed: a live taffy symbol must be refused by both gates.
    let seeded_taffy = seeded(48, "__RNvCs1_5taffy7compute");
    assert_eq!(
        seeded_taffy.findings(),
        ["contribution of copied-engine: taffy holds 48 B"]
    );
    assert_eq!(
        seeded_taffy.copied_engine_findings(),
        ["contribution of copied-engine: taffy holds 48 B"]
    );
}

/// Ownership is the defining root's, read apart from the instantiating crate (the live
/// symbol a scan for disambiguated roots charged to no one, and its two neighbours).
#[test]
fn a_symbol_is_owned_by_the_crate_that_defines_it() {
    // A forbidden crate's generic, its root written without a disambiguator,
    // instantiated by an allowed crate: the forbidden crate's code.
    let own = seeded(64, "__RINvC12exact_runner4bootmECs1_19exact_apple_session");
    assert_eq!(
        own.crates,
        held("copied-engine", "exact_runner", [64, 0, 0])
    );
    assert_eq!(
        own.findings(),
        ["contribution of copied-engine: exact_runner holds 64 B"]
    );
    // The same with a disambiguator on the defining root.
    let own = seeded(
        64,
        "__RINvCs5_12exact_runner4bootmECs1_19exact_apple_session",
    );
    assert_eq!(
        own.crates,
        held("copied-engine", "exact_runner", [64, 0, 0])
    );
    // The mirror: an allowed crate's generic that a forbidden crate instantiated is the
    // allowed crate's code, and names nothing of the forbidden one.
    let mirror = seeded(
        64,
        "__RINvNtCsddJKuop4qyB_4core3mem4swapmECs1_12exact_runner",
    );
    assert_eq!(mirror, Forbidden::default());
    // An impl is owned by the crate that holds it, whatever its self type and trait.
    let implemented = seeded(
        32,
        "__RNvXs_NtCs5_12exact_kernel5styleNtB4_3RowNtNtCsddJKuop4qyB_4core3fmt5Debug3fmt",
    );
    assert_eq!(
        implemented.crates,
        held("copied-engine", "exact_kernel", [32, 0, 0])
    );
}

/// A symbol of an allowed crate is charged only on evidence: an instance over a
/// forbidden crate's function or closure. One that names only its types is reported
/// apart and refuses nothing.
#[test]
fn another_crates_symbol_is_charged_on_evidence_and_never_for_a_name() {
    // `core::mem::size_of::<serde_json::value::Value>`: an allowed generic that returns
    // a constant, naming a forbidden crate's type and holding none of its code.
    let named = seeded(
        20,
        "__RINvNtCsddJKuop4qyB_4core3mem7size_ofNtNtCs4K7WHyT7ZMf_10serde_json5value5ValueECs8ROk3KD5bLw_10exact_core",
    );
    assert_eq!(named.crates, held("json-parser", "serde_json", [0, 0, 20]));
    assert_eq!(named.findings(), Vec::<String>::new());
    assert_eq!(
        named.named_only(),
        ["named only, not charged, json-parser: symbols naming serde_json's types hold 20 B"]
    );
    // An allowed crate's impl for a forbidden crate's type, and a type defined inside a
    // forbidden crate's function: names, not code.
    for symbol in [
        "__RNvXs_Cs8ROk3KD5bLw_10exact_coreNtNtCs4K7WHyT7ZMf_10serde_json5value5ValueNtB4_4Show4show",
        "__RINvNtCsddJKuop4qyB_4core3mem7size_ofNtNvNtCs4K7WHyT7ZMf_10serde_json3map3get5StateECs8ROk3KD5bLw_10exact_core",
    ] {
        let named = seeded(20, symbol);
        assert_eq!(
            named.crates,
            held("json-parser", "serde_json", [0, 0, 20]),
            "{symbol}"
        );
        assert_eq!(named.findings(), Vec::<String>::new(), "{symbol}");
    }
    // The evidence: a generic instantiated over a forbidden crate's function, over its
    // closure behind a reference, and a closure's own call shim.
    for symbol in [
        "__RINvNtCsddJKuop4qyB_4core4iter4foldNvNtCs4K7WHyT7ZMf_10serde_json3map3getECs8ROk3KD5bLw_10exact_core",
        "__RINvNtCsddJKuop4qyB_4core4iter4foldRNCNvNtCs4K7WHyT7ZMf_10serde_json3map3get0ECs8ROk3KD5bLw_10exact_core",
        "__RNvYNCNvNtCs4K7WHyT7ZMf_10serde_json3map3get0INtNtNtCsddJKuop4qyB_4core3ops8function6FnOnceuE9call_once",
    ] {
        let over = seeded(20, symbol);
        assert_eq!(
            over.crates,
            held("json-parser", "serde_json", [0, 20, 0]),
            "{symbol}"
        );
        assert_eq!(
            over.findings(),
            [
                "contribution of json-parser: symbols instantiated over serde_json's functions hold 20 B"
            ],
            "{symbol}"
        );
        assert_eq!(over.named_only(), Vec::<String>::new(), "{symbol}");
    }
}

/// A Rust symbol whose name the gate cannot read could be any crate's: it refuses the
/// link. A symbol that is not Rust's is not read.
#[test]
fn a_rust_symbol_the_gate_cannot_read_refuses_the_link() {
    let unread = seeded(16, "__RNvCs5_12exact_");
    assert_eq!(
        unread.findings(),
        [
            "unread: 1 Rust symbols holding 16 B have names the gate cannot read, the first __RNvCs5_12exact_"
        ]
    );
    let legacy = seeded(
        16,
        "__ZN54_$LT$serde_json..Value$u20$as$u20$core..fmt..Debug$GT$3fmt17h0123456789abcdefE",
    );
    assert_eq!(
        legacy.unread.map(|(count, bytes, _)| (count, bytes)),
        Some((1, 16))
    );
    for other in [
        "__ZNSt3__112basic_stringIcE6appendEPKc",
        "_swift_release",
        "_main",
    ] {
        assert_eq!(seeded(16, other), Forbidden::default(), "{other}");
    }
}

#[test]
fn the_reading_is_a_table_of_the_three_classes() {
    let read = Forbidden {
        crates: [
            held("std", "std", [49_444, 1_024, 16_136]),
            held("json-parser", "serde_json", [16, 0, 196]),
        ]
        .concat(),
        ..Default::default()
    };
    assert_eq!(
        read.table(),
        "crate                 owned    inlined named only\n\
         std                   49444       1024      16136\n\
         serde_json               16          0        196\n\
         total                 49460       1024      16332\n"
    );
}
