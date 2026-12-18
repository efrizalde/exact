//! LLP 1208 D5 Bar 6: the `.ibc` bytes `IbexEngine` loads. Every malformed artifact in a
//! deterministic corpus (each prefix, a flipped magic or version bit, a wrong format version,
//! an oversized header field or length prefix, bytes appended after the last section) is
//! refused at load with `RuntimeFault::InvalidBytecode`, before any VM exists; 256 seeded
//! random mutations each end in an answer or a typed fault, without a panic and each within
//! five seconds of wall time; and the valid artifact still answers on the same engine
//! afterwards. Each optional part of the IBC v2 layout (an overflow function entry, function
//! packages, per-function source files, four-byte line-stream offsets, a capability manifest)
//! ends where the loader says, so one byte more is refused after each.
//!
//! The corpus is a law over a loader ([`malformed_accepted`]), so a loader that forgives a
//! wrong version, or verifies only the header and sections, is refused by name.
use exact_js_api::{BytecodeFormat, CompiledModule, EngineConfig, JsEngine, RuntimeFault};
use exact_js_ibex::{verify_ibc_bytes, IbexEngine};
use exact_js_ibex_compile::compile_module;
use exact_plan::Value as PlanValue;
use ibex_bc::format::{FuncBuild, ModuleBuilder, HEADER_SIZE, IBC_MAGIC, IBC_VERSION};
use ibex_bc::{
    verify_module_header, LineEntry, Opcode, IBC_FLAG_CAP_MANIFEST, IBC_FLAG_DEBUG_FUNC_FILE,
    IBC_FLAG_FUNC_PACKAGES, IBC_FLAG_HAS_DEBUG,
};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

/// A module with strings, an object and an array literal, a loop, a handler and a line table,
/// so the corpus crosses the bounds of each section it fills.
const SOURCE: &str = r#"export function run(x) {
  const table = { a: 1.5, b: "two" };
  const list = [1, 2, 3];
  let acc = 0;
  for (let i = 0; i < (x & 7); i++) acc += list[i % 3] * 3 + 1;
  try { if (x < 0) throw new Error("negative"); } catch (e) { acc = -1; }
  return acc + table.a + table.b.length;
}
"#;

/// `run(3)`: `4 + 7 + 10 + 1.5 + 3`.
const ANSWER: f64 = 25.5;

/// Random mutations, each a deterministic function of the seed below.
const MUTATIONS: usize = 256;

fn valid() -> Vec<u8> {
    compile_module("fuzz.js", SOURCE)
        .expect("the corpus module compiles")
        .bytes
        .to_vec()
}

fn module(bytes: Vec<u8>) -> CompiledModule {
    CompiledModule {
        name: "fuzz.ibc".into(),
        format: BytecodeFormat::Ibex,
        bytes: bytes.into(),
    }
}

fn config() -> EngineConfig {
    EngineConfig {
        memory_limit_bytes: 4 << 20,
        runaway_timeout_ms: 100,
        ..EngineConfig::default()
    }
}

fn call(engine: &mut IbexEngine, bytes: Vec<u8>) -> Result<f64, RuntimeFault> {
    let out = engine.call_stateless(&module(bytes), "run", &[PlanValue::Number(3.0)], None)?;
    match PlanValue::from_bytes(&out.value_bytes) {
        Ok(PlanValue::Number(n)) => Ok(n),
        other => Err(RuntimeFault::runtime_error(format!(
            "answer {other:?} is not a number"
        ))),
    }
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn with_u32(bytes: &[u8], at: usize, value: u32) -> Vec<u8> {
    let mut out = bytes.to_vec();
    out[at..at + 4].copy_from_slice(&value.to_le_bytes());
    out
}

/// The header's `u32` fields after magic, version and flags, by name and offset.
const HEADER_FIELDS: [(&str, usize); 15] = [
    ("num_functions", 8),
    ("entry_func", 12),
    ("strings_off", 16),
    ("num_strings", 20),
    ("consts_off", 24),
    ("num_consts", 28),
    ("obj_tmpls_off", 32),
    ("num_obj_tmpls", 36),
    ("arr_tmpls_off", 40),
    ("num_arr_tmpls", 44),
    ("funcs_off", 48),
    ("code_off", 52),
    ("code_len", 56),
    ("exc_off", 60),
    ("num_exc", 64),
];

/// Every malformed artifact the corpus holds, by name.
fn corpus(valid: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut cases = Vec::new();
    for cut in 0..valid.len() {
        cases.push((format!("prefix of {cut} bytes"), valid[..cut].to_vec()));
    }
    for bit in 0..48 {
        let mut flipped = valid.to_vec();
        flipped[bit / 8] ^= 1 << (bit % 8);
        let field = if bit < 32 { "magic" } else { "version" };
        cases.push((format!("{field} bit {bit} flipped"), flipped));
    }
    for version in [0, IBC_VERSION - 1, IBC_VERSION + 1, 0x0100, u16::MAX] {
        let mut wrong = valid.to_vec();
        wrong[4..6].copy_from_slice(&version.to_le_bytes());
        cases.push((format!("version {version}"), wrong));
    }
    let len = valid.len() as u32;
    for (field, at) in HEADER_FIELDS {
        for value in [u32::MAX, 0x8000_0000, len + 1] {
            // An index or count may legitimately be any value up to the section's size.
            if field == "entry_func" && value == len + 1 {
                continue;
            }
            cases.push((format!("{field} = {value}"), with_u32(valid, at, value)));
        }
    }
    // The string table opens with its overflow count and data length, then one directory
    // word per string: a UTF-16 bit, a 23-bit offset into the data and an 8-bit length.
    let (strings_off, strings) = (u32_at(valid, 16) as usize, u32_at(valid, 20) as usize);
    let string_data = u32_at(valid, strings_off + 4) as usize;
    for (field, at) in [
        ("string overflow count", strings_off),
        ("string data length", strings_off + 4),
    ] {
        cases.push((format!("{field} u32::MAX"), with_u32(valid, at, u32::MAX)));
    }
    for index in 0..strings {
        let at = strings_off + 8 + index * 4;
        let word = u32_at(valid, at);
        let longest = (word & 0x00ff_ffff) | (254 << 24);
        assert!(((longest >> 1) & 0x007f_ffff) as usize + 254 > string_data);
        cases.push((
            format!("string {index} past the string data"),
            with_u32(valid, at, longest),
        ));
    }
    // The function table's overflow count follows one 12-byte entry per function.
    let overflow = u32_at(valid, 48) as usize + u32_at(valid, 8) as usize * 12;
    cases.push((
        "function overflow count u32::MAX".into(),
        with_u32(valid, overflow, u32::MAX),
    ));
    // The debug section's line-stream length follows its source string id.
    let debug = verify_module_header(valid)
        .unwrap()
        .debug_section_off()
        .expect("the corpus module has a debug section");
    cases.push((
        "debug stream length u32::MAX".into(),
        with_u32(valid, debug + 4, u32::MAX),
    ));
    for extra in [1usize, 7, 64] {
        let mut longer = valid.to_vec();
        longer.extend((0..extra).map(|i| (i * 37 + 11) as u8));
        cases.push((format!("{extra} trailing bytes"), longer));
    }
    cases
}

/// The corpus cases `load` accepts or refuses with a fault other than `InvalidBytecode`, and
/// the valid artifact if it refuses that.
fn malformed_accepted(
    valid: &[u8],
    load: &mut dyn FnMut(&[u8]) -> Result<(), RuntimeFault>,
) -> Vec<String> {
    let mut wrong: Vec<String> = corpus(valid)
        .into_iter()
        .filter_map(|(name, bytes)| match load(&bytes) {
            Err(RuntimeFault::InvalidBytecode { .. }) => None,
            other => Some(format!("{name}: {other:?}")),
        })
        .collect();
    if let Err(fault) = load(valid) {
        wrong.push(format!("the valid artifact: {fault:?}"));
    }
    wrong
}

#[test]
fn every_malformed_artifact_is_refused_at_load_and_the_valid_one_still_runs() {
    let valid = valid();
    assert_eq!(&valid[..4], &IBC_MAGIC);
    assert_eq!(u16::from_le_bytes([valid[4], valid[5]]), IBC_VERSION);
    assert!(valid.len() > HEADER_SIZE);
    // Every section the corpus names is present in the module.
    for field in ["num_strings", "num_exc", "num_functions"] {
        let at = HEADER_FIELDS
            .iter()
            .find(|(name, _)| *name == field)
            .unwrap()
            .1;
        assert!(u32_at(&valid, at) > 0, "{field} is empty");
    }
    let cases = corpus(&valid).len();
    assert!(cases > valid.len() + 100, "{cases} cases");

    let mut engine = IbexEngine::new(config()).unwrap();
    let wrong = malformed_accepted(&valid, &mut |bytes| verify_ibc_bytes(bytes));
    assert!(wrong.is_empty(), "{wrong:#?}");
    let wrong = malformed_accepted(&valid, &mut |bytes| {
        call(&mut engine, bytes.to_vec()).map(drop)
    });
    assert!(wrong.is_empty(), "{wrong:#?}");
    // A refusal at load leaves the engine as it was: the valid artifact answers on it.
    assert_eq!(call(&mut engine, valid.clone()), Ok(ANSWER));
    assert!(!engine.replace_retired_runtime());
}

/// Seed: a loader that forgives a wrong format version (it rewrites the version before
/// verifying) is refused for each wrong version in the corpus, and for nothing else.
#[test]
fn a_loader_that_forgives_a_wrong_version_is_refused() {
    let valid = valid();
    let mut engine = IbexEngine::new(config()).unwrap();
    let wrong = malformed_accepted(&valid, &mut |bytes| {
        let mut forgiven = bytes.to_vec();
        if forgiven.len() >= 6 {
            forgiven[4..6].copy_from_slice(&IBC_VERSION.to_le_bytes());
        }
        call(&mut engine, forgiven).map(drop)
    });
    let named: Vec<&str> = wrong
        .iter()
        .map(|line| line.split(':').next().unwrap())
        .collect();
    assert_eq!(
        named,
        [
            "version bit 32 flipped",
            "version bit 33 flipped",
            "version bit 34 flipped",
            "version bit 35 flipped",
            "version bit 36 flipped",
            "version bit 37 flipped",
            "version bit 38 flipped",
            "version bit 39 flipped",
            "version bit 40 flipped",
            "version bit 41 flipped",
            "version bit 42 flipped",
            "version bit 43 flipped",
            "version bit 44 flipped",
            "version bit 45 flipped",
            "version bit 46 flipped",
            "version bit 47 flipped",
            "version 0",
            "version 1",
            "version 3",
            "version 256",
            "version 65535",
        ],
        "{wrong:#?}"
    );
    assert!(
        wrong.iter().all(|line| line.contains("Ok(())")),
        "{wrong:#?}"
    );
}

/// Seed: the header and section verifier alone (`ibex_bc::verify_module_header`) accepts
/// bytes appended after the last section; the law names exactly those cases.
#[test]
fn a_loader_that_ignores_trailing_bytes_is_refused() {
    let valid = valid();
    let wrong = malformed_accepted(&valid, &mut |bytes| {
        ibex_bc::verify_module_header(bytes)
            .map(drop)
            .map_err(|error| RuntimeFault::InvalidBytecode {
                detail: error.to_string(),
            })
    });
    let named: Vec<&str> = wrong
        .iter()
        .map(|line| line.split(':').next().unwrap())
        .collect();
    assert_eq!(
        named,
        ["1 trailing bytes", "7 trailing bytes", "64 trailing bytes"],
        "{wrong:#?}"
    );
    let refused = verify_ibc_bytes(&[valid.as_slice(), &[0]].concat()).unwrap_err();
    assert_eq!(
        refused,
        RuntimeFault::InvalidBytecode {
            detail: format!(
                "invalid ibex3 bytecode: 1 bytes after the last section, which ends at {}",
                valid.len()
            )
        }
    );
}

fn xorshift(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

/// One random mutation of `valid`: flipped bits anywhere, a byte set in the header, a cut, an
/// inserted run, a section-sized splice, or a byte set past the header.
fn mutate(valid: &[u8], state: &mut u64) -> Vec<u8> {
    let mut bytes = valid.to_vec();
    let mut pick = |n: usize| (xorshift(state) % n.max(1) as u64) as usize;
    match pick(6) {
        0 => {
            for _ in 0..1 + pick(6) {
                let at = pick(bytes.len());
                bytes[at] ^= 1 << pick(8);
            }
        }
        1 => {
            let at = pick(HEADER_SIZE);
            bytes[at] = pick(256) as u8;
        }
        2 => bytes.truncate(pick(bytes.len())),
        3 => {
            let at = pick(bytes.len());
            let run: Vec<u8> = (0..1 + pick(16)).map(|_| pick(256) as u8).collect();
            bytes.splice(at..at, run);
        }
        4 => {
            let (from, to) = (pick(bytes.len()), pick(bytes.len()));
            let len = pick(64).min(bytes.len() - from.max(to));
            bytes.copy_within(from..from + len, to);
        }
        _ => {
            let at = HEADER_SIZE + pick(bytes.len() - HEADER_SIZE);
            bytes[at] = pick(256) as u8;
        }
    }
    bytes
}

/// How the seeded mutations ended: refused at load, faulted in the VM, or answered.
#[derive(Debug, PartialEq)]
struct Outcomes {
    refused_at_load: usize,
    faulted: usize,
    answered: usize,
}

/// Run the 256 seeded mutations through `load`, each on a fresh engine. Refused when one
/// panics, when the engine's fault differs from the load check's refusal, or when a call
/// outlives five seconds of wall time. The five seconds bound load, verification and the
/// run on a loaded build machine; the engine's 100 ms deadline (`config`) bounds only the
/// guest's run and is not what this asserts.
fn mutations(
    valid: &[u8],
    load: &mut dyn FnMut(&mut IbexEngine, Vec<u8>) -> Result<f64, RuntimeFault>,
) -> Result<Outcomes, Vec<String>> {
    let mut state = 0x1208_5eed_0bc0_2026u64;
    let mut outcomes = Outcomes {
        refused_at_load: 0,
        faulted: 0,
        answered: 0,
    };
    let mut wrong = Vec::new();
    for index in 0..MUTATIONS {
        let bytes = mutate(valid, &mut state);
        let at_load = verify_ibc_bytes(&bytes).err();
        let mut engine = IbexEngine::new(config()).unwrap();
        let started = Instant::now();
        let outcome = catch_unwind(AssertUnwindSafe(|| load(&mut engine, bytes)));
        let took = started.elapsed();
        if took > Duration::from_secs(5) {
            wrong.push(format!("mutation {index}: took {took:?}"));
        }
        match (outcome, at_load) {
            (Err(_), _) => wrong.push(format!("mutation {index}: panicked")),
            (Ok(outcome), Some(refusal)) if outcome != Err(refusal.clone()) => {
                wrong.push(format!("mutation {index}: {outcome:?}, not {refusal:?}"))
            }
            (Ok(_), Some(_)) => outcomes.refused_at_load += 1,
            (Ok(Err(_)), None) => outcomes.faulted += 1,
            (Ok(Ok(_)), None) => outcomes.answered += 1,
        }
    }
    if wrong.is_empty() {
        Ok(outcomes)
    } else {
        Err(wrong)
    }
}

/// 256 seeded mutations each end without a panic, in an answer or a typed fault, within five
/// seconds; at least a quarter are refused at load and at least an eighth reach the
/// VM, so the corpus exercises both sides. The valid artifact still answers afterwards.
#[test]
fn seeded_random_mutations_end_in_an_answer_or_a_typed_fault() {
    let valid = valid();
    let started = Instant::now();
    let outcomes = mutations(&valid, &mut call).expect("every mutation ends cleanly");
    eprintln!("{outcomes:?} in {:?}", started.elapsed());
    assert_eq!(
        outcomes.refused_at_load + outcomes.faulted + outcomes.answered,
        MUTATIONS
    );
    assert!(outcomes.refused_at_load >= MUTATIONS / 4, "{outcomes:?}");
    assert!(
        outcomes.faulted + outcomes.answered >= MUTATIONS / 8,
        "{outcomes:?}"
    );
    assert!(outcomes.answered >= 8, "{outcomes:?}");
    assert_eq!(
        call(&mut IbexEngine::new(config()).unwrap(), valid),
        Ok(ANSWER)
    );
}

/// Seed: a loader that reads past a short artifact's header before verifying it panics on
/// the truncated mutations, and the run is refused naming them.
#[test]
fn a_loader_that_panics_on_a_short_artifact_is_refused() {
    let valid = valid();
    let refused = mutations(&valid, &mut |engine, bytes| {
        let _ = bytes[HEADER_SIZE];
        call(engine, bytes)
    })
    .expect_err("a panicking loader is refused");
    assert!(!refused.is_empty());
    assert!(
        refused.iter().all(|line| line.ends_with(": panicked")),
        "{refused:#?}"
    );
}

fn with_trailing_byte(bytes: &[u8]) -> Vec<u8> {
    let mut longer = bytes.to_vec();
    longer.push(0x5a);
    longer
}

fn flags(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[6], bytes[7]])
}

fn function(name_str: u32, num_regs: u16) -> FuncBuild {
    FuncBuild {
        name_str,
        num_regs,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code: vec![Opcode::RetUndef as u8],
        handlers: vec![],
    }
}

/// An artifact whose debug section is followed by a capability manifest of two packages.
fn with_capabilities() -> Vec<u8> {
    let mut builder = ModuleBuilder::new();
    let name = builder.intern_string("main");
    builder.add_function(function(name, 1));
    builder.set_source_file("app.ts");
    builder.add_capability("pkg-a@1.0.0", "exact:http");
    builder.add_capability("pkg-b@2.0.0", "exact:crypto");
    builder.set_entry(0);
    builder.finish()
}

/// An artifact with every optional part of the function table and debug section: a function
/// whose 300 registers need an overflow entry, a package id per function, a function whose
/// source file is not the module's, and a line stream longer than two-byte offsets reach.
fn with_every_optional_section() -> Vec<u8> {
    let mut builder = ModuleBuilder::new();
    let name = builder.intern_string("main");
    let package = builder.intern_string("pkg-a@1.0.0");
    builder.add_function(function(name, 1));
    builder.add_function(function(name, 300));
    builder.set_source_file("app.ts");
    builder.set_func_source_file(1, "lib.ts");
    builder.set_func_package_str(1, package);
    let lines = (0..30_000)
        .map(|line| LineEntry {
            pc: 0,
            line: 1 + line * 1_000,
            col: 1 + line,
        })
        .collect();
    builder.set_func_line_table(0, lines);
    builder.set_entry(0);
    builder.finish()
}

/// Each artifact loads, and one byte after it, or one byte cut from it, is refused at load.
/// The header and section verifier alone accepts the appended byte, so the refusal is the
/// loader's own bound on the artifact's end.
fn ends_where_the_loader_says(name: &str, bytes: &[u8]) {
    assert_eq!(verify_ibc_bytes(bytes), Ok(()), "{name}");
    let longer = with_trailing_byte(bytes);
    assert!(verify_module_header(&longer).is_ok(), "{name}");
    for (case, wrong) in [
        ("one trailing byte", longer),
        ("one byte cut", bytes[..bytes.len() - 1].to_vec()),
    ] {
        assert!(
            matches!(
                verify_ibc_bytes(&wrong),
                Err(RuntimeFault::InvalidBytecode { .. })
            ),
            "{name}, {case}: {:?}",
            verify_ibc_bytes(&wrong)
        );
    }
}

#[test]
fn only_a_complete_known_grant_section_may_follow_the_manifest() {
    let mut bytes = with_capabilities();
    let end = bytes.len();
    exact_js_api::StatelessGrants::BOTH.append_to(&mut bytes);
    ends_where_the_loader_says("stateless grants", &bytes);
    for prefix in end + 1..bytes.len() {
        assert!(verify_ibc_bytes(&bytes[..prefix]).is_err());
    }
    for mask in [0, 4, 255] {
        *bytes.last_mut().unwrap() = mask;
        assert!(verify_ibc_bytes(&bytes).is_err());
    }
    bytes[end + 3] = b'2';
    *bytes.last_mut().unwrap() = 1;
    assert!(verify_ibc_bytes(&bytes).is_err());
}

/// A nonempty capability manifest is the last section.
#[test]
fn a_capability_manifest_ends_the_artifact() {
    let bytes = with_capabilities();
    let wanted = IBC_FLAG_HAS_DEBUG | IBC_FLAG_CAP_MANIFEST;
    assert_eq!(flags(&bytes) & wanted, wanted);
    let manifest = verify_module_header(&bytes)
        .unwrap()
        .cap_manifest()
        .expect("the manifest decodes");
    assert_eq!(manifest.capabilities.len(), 2);
    ends_where_the_loader_says("capability manifest", &bytes);
}

/// The optional parts of the function table and debug section each move the artifact's end,
/// and the loader finds it with all of them present.
#[test]
fn every_optional_section_ends_the_artifact() {
    let bytes = with_every_optional_section();
    let wanted = IBC_FLAG_HAS_DEBUG | IBC_FLAG_DEBUG_FUNC_FILE | IBC_FLAG_FUNC_PACKAGES;
    assert_eq!(flags(&bytes) & wanted, wanted);
    let view = verify_module_header(&bytes).unwrap();
    assert_eq!(view.debug_func_source_file(1).as_deref(), Some("lib.ts"));
    // One overflow entry follows the two 12-byte entries.
    assert_eq!(u32_at(&bytes, view.header.funcs_off as usize + 2 * 12), 1);
    // The line stream's length carries the four-byte offsets bit.
    let debug = view.debug_section_off().unwrap();
    let stream = u32_at(&bytes, debug + 4);
    assert_ne!(stream & (1 << 31), 0, "{stream:#x}");
    assert!((stream & !(1 << 31)) > u32::from(u16::MAX));
    ends_where_the_loader_says("every optional section", &bytes);
}

/// Function package IDs without a debug section still move the artifact's end, so `ibc_end`
/// accounts for `IBC_FLAG_FUNC_PACKAGES` independently of `IBC_FLAG_HAS_DEBUG`.
#[test]
fn func_packages_without_debug_ends_the_artifact() {
    let mut builder = ModuleBuilder::new();
    let name = builder.intern_string("main");
    let package = builder.intern_string("pkg-a@1.0.0");
    builder.add_function(function(name, 1));
    builder.set_func_package_str(0, package);
    builder.set_entry(0);
    let bytes = builder.finish();
    assert_eq!(
        flags(&bytes) & IBC_FLAG_FUNC_PACKAGES,
        IBC_FLAG_FUNC_PACKAGES
    );
    assert_eq!(flags(&bytes) & IBC_FLAG_HAS_DEBUG, 0);
    ends_where_the_loader_says("func packages without debug", &bytes);
}

/// The corpus module, as the compiler writes it, ends where the loader says on a module that
/// runs, and one byte after it is refused by the engine as at load.
#[test]
fn the_compiled_module_ends_the_artifact() {
    let valid = valid();
    ends_where_the_loader_says("corpus module", &valid);
    let mut engine = IbexEngine::new(config()).unwrap();
    let longer = with_trailing_byte(&valid);
    assert_eq!(
        call(&mut engine, longer.clone()),
        Err(verify_ibc_bytes(&longer).unwrap_err())
    );
    assert_eq!(call(&mut engine, valid), Ok(ANSWER));
}

/// P11: `contract/cli/src/build/ts.rs` validates the IBC header without depending on
/// `ibex-bc`; this check prevents its magic and format version from drifting.
#[test]
fn cli_ts_driver_ibc_constants_match_ibex_bc() {
    let ts_src = include_str!("../../../contract/cli/src/build/ts.rs");
    let magic = std::str::from_utf8(&IBC_MAGIC).expect("ASCII IBC magic");
    assert!(
        ts_src.contains(&format!("const IBC_MAGIC: [u8; 4] = *b\"{magic}\";")),
        "contract/cli/src/build/ts.rs IBC_MAGIC drifted from ibex_bc::format::IBC_MAGIC"
    );
    assert!(
        ts_src.contains(&format!("const IBC_VERSION: u16 = {IBC_VERSION};")),
        "contract/cli/src/build/ts.rs IBC_VERSION drifted from ibex_bc::format::IBC_VERSION"
    );
}
