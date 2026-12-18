//! LLP 1208 D5 Bar 4 (`1208/template-stateless-burst`) and Bar 7
//! (`1208/pay-for-use`), each with the seeds its check refuses.
//!
//! Cost law of a stateless burst on one `StatelessDispatcher<IbexEngine, _>`:
//! a burst of `N` calls, `R` of which end in a containment fault, makes
//! `1 + R` engines (each evaluates the module once, into its template, and
//! keeps it by the module's bytes), one template capture per engine and none
//! on a call to an engine that holds its template, `N` template resets, `0`
//! fresh module evaluations, and spends the same fuel on every ordinary call
//! whatever `N` is; at most one VM is live at any point and none after the
//! dispatcher is dropped. The runtime crate links no compiler (the
//! pay-for-use check below), so no call parses or compiles.
//!
//! The pay-for-use rules are read from `cargo tree --offline --locked
//! --target <triple>`, the resolved graph of each selection on each target
//! it ships on, without a build.
use exact_engine_api::{Call, Reply};
use exact_js_api::{
    decode_arg_list, BytecodeFormat, CallOutcome, CallSignature, CompiledModule, EngineConfig,
    JsEngine, RuntimeFault, StatelessDispatcher,
};
use exact_js_ibex::IbexEngine;
use exact_js_ibex_compile::compile_module;
use exact_js_value::Shape;
use exact_plan::Value;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

const MODULE: &str = r#"
const table: number[] = [];
for (let i = 0; i < 4096; i++) table.push(i * 3);
let calls = 0;
export function step(x: number): { calls: number; size: number; leaked: boolean; wrote: boolean } {
    calls += 1;
    table.push(x);
    const g = globalThis as any;
    const leaked = g.burstMarker !== undefined;
    let wrote = false;
    try {
        g.burstMarker = x;
        wrote = g.burstMarker === x;
    } catch (_) {}
    return { calls, size: table.length, leaked, wrote };
}
export function boom(x: number): number {
    calls += 1;
    table.push(x);
    (globalThis as any).burstMarker = x;
    throw new Error("boom " + x);
}
export function exhaust(x: number): number {
    calls += 1;
    table.push(x);
    (globalThis as any).burstMarker = x;
    const held: ArrayBuffer[] = [];
    for (let i = 0; i < 64; i++) held.push(new ArrayBuffer(1 << 20));
    return held.length;
}
"#;

/// The table's length after one call's push onto the module's 4,096 rows.
const SIZE_AFTER_ONE_CALL: f64 = 4097.0;

fn module() -> CompiledModule {
    let module = compile_module("burst.ts", MODULE).expect("the burst module compiles");
    assert_eq!(module.format, BytecodeFormat::Ibex);
    module
}

fn signatures() -> BTreeMap<String, CallSignature> {
    let step = CallSignature {
        args: vec![Shape::Number],
        result: Some(Shape::record(vec![
            ("calls".into(), Shape::Number),
            ("size".into(), Shape::Number),
            ("leaked".into(), Shape::Bool),
            ("wrote".into(), Shape::Bool),
        ])),
    };
    let number = CallSignature {
        args: vec![Shape::Number],
        result: Some(Shape::Number),
    };
    BTreeMap::from([
        ("step".into(), step),
        ("boom".into(), number.clone()),
        ("exhaust".into(), number),
    ])
}

fn config() -> EngineConfig {
    EngineConfig {
        memory_limit_bytes: 8 << 20,
        // A fuel backstop rather than a wall clock, so every count is exact.
        runaway_timeout_ms: 0,
        ..EngineConfig::default()
    }
}

/// What every engine of one dispatcher did, read from the real engine
/// after each call.
#[derive(Default)]
struct Meter {
    made: Cell<u64>,
    live: Cell<i64>,
    template_resets: Cell<u64>,
    fresh_evaluations: Cell<u64>,
    /// Templates captured, read from each engine.
    captures: Cell<u64>,
    /// Templates captured by an engine that already held one.
    recaptures: Cell<u64>,
    fuel: RefCell<Vec<u64>>,
}

/// How a seeded engine differs from the real one.
#[derive(Clone, Copy, PartialEq)]
enum Seed {
    None,
    /// Reports itself retired after every call, so the dispatcher makes a
    /// new engine, which evaluates the module again, for each call.
    ReplacedEveryCall,
    /// Calls with the same module compiled under another name on every
    /// other call, so the surviving engine's cache misses and it captures
    /// a template again.
    RecapturesEveryCall,
}

/// `IbexEngine`, unchanged, with its counters copied into the meter.
struct Metered {
    engine: IbexEngine,
    meter: Rc<Meter>,
    seed: Seed,
    /// The other compilation [`Seed::RecapturesEveryCall`] alternates with.
    alternate: CompiledModule,
    calls: u64,
}

impl Drop for Metered {
    fn drop(&mut self) {
        self.meter.live.set(self.meter.live.get() - 1);
    }
}

impl JsEngine for Metered {
    fn format(&self) -> BytecodeFormat {
        self.engine.format()
    }
    fn config(&self) -> &EngineConfig {
        self.engine.config()
    }
    fn compile_module(&self, name: &str, source: &str) -> Result<CompiledModule, RuntimeFault> {
        self.engine.compile_module(name, source)
    }
    fn call_stateless(
        &mut self,
        module: &CompiledModule,
        export: &str,
        args: &[Value],
        signature: Option<&CallSignature>,
    ) -> Result<CallOutcome, RuntimeFault> {
        let bytes = Value::list(args.to_vec()).to_bytes();
        self.call_stateless_bytes(module, export, &bytes, signature)
    }
    fn call_stateless_bytes(
        &mut self,
        module: &CompiledModule,
        export: &str,
        args_bytes: &[u8],
        signature: Option<&CallSignature>,
    ) -> Result<CallOutcome, RuntimeFault> {
        let (resets, fresh) = (self.engine.template_resets(), self.engine.fresh_fallbacks());
        let captures = self.engine.template_captures();
        self.calls += 1;
        let module = match self.seed {
            Seed::RecapturesEveryCall if self.calls % 2 == 0 => &self.alternate,
            _ => module,
        };
        let result = self
            .engine
            .call_stateless_bytes(module, export, args_bytes, signature);
        let m = &self.meter;
        let captured = self.engine.template_captures() - captures;
        m.captures.set(m.captures.get() + captured);
        if captured > 0 && captures + captured > 1 {
            m.recaptures.set(m.recaptures.get() + captured);
        }
        m.template_resets
            .set(m.template_resets.get() + self.engine.template_resets() - resets);
        m.fresh_evaluations
            .set(m.fresh_evaluations.get() + self.engine.fresh_fallbacks() - fresh);
        if export == "step" && result.is_ok() {
            m.fuel.borrow_mut().push(self.engine.last_fuel_spent());
        }
        result
    }
    fn is_retired(&self) -> bool {
        self.seed == Seed::ReplacedEveryCall || self.engine.is_retired()
    }
    fn live_vm_count(&self) -> usize {
        self.engine.live_vm_count()
    }
}

/// A carrier that keeps one VM across calls and never resets it: the
/// state leak the burst check exists to refuse.
struct Retained {
    vm: Option<ibex_vm::Vm>,
    exports: ibex_value::Value,
    config: EngineConfig,
    meter: Rc<Meter>,
}

impl Drop for Retained {
    fn drop(&mut self) {
        self.meter.live.set(self.meter.live.get() - 1);
    }
}

impl Retained {
    fn new(config: &EngineConfig, module: &CompiledModule, meter: Rc<Meter>) -> Self {
        let mut vm = ibex_vm::Vm::new(ibex_vm::VmConfig {
            max_heap_bytes: config.memory_limit_bytes,
            fuel_budget: 50_000_000,
            lockdown: false,
            ..ibex_vm::VmConfig::default()
        })
        .expect("a VM");
        let exports = vm.run_module(module.bytes.clone()).expect("module runs");
        vm.push_root(exports);
        Self {
            vm: Some(vm),
            exports,
            config: config.clone(),
            meter,
        }
    }
}

impl JsEngine for Retained {
    fn format(&self) -> BytecodeFormat {
        BytecodeFormat::Ibex
    }
    fn config(&self) -> &EngineConfig {
        &self.config
    }
    fn compile_module(&self, _: &str, _: &str) -> Result<CompiledModule, RuntimeFault> {
        Err(RuntimeFault::runtime_error("the runtime compiles nothing"))
    }
    fn call_stateless(
        &mut self,
        module: &CompiledModule,
        export: &str,
        args: &[Value],
        signature: Option<&CallSignature>,
    ) -> Result<CallOutcome, RuntimeFault> {
        let bytes = Value::list(args.to_vec()).to_bytes();
        self.call_stateless_bytes(module, export, &bytes, signature)
    }
    fn call_stateless_bytes(
        &mut self,
        _: &CompiledModule,
        export: &str,
        args_bytes: &[u8],
        _: Option<&CallSignature>,
    ) -> Result<CallOutcome, RuntimeFault> {
        let Some(Value::Number(x)) = decode_arg_list(args_bytes)?.first().cloned() else {
            return Err(RuntimeFault::BadArguments {
                detail: "one number".into(),
            });
        };
        let vm = self.vm.as_mut().ok_or(RuntimeFault::EngineRetired {
            prior_fault: "out of memory".into(),
        })?;
        let atom = vm.roots.atoms.intern(export);
        let f = ibex_vm::object::get_prop_by_atom(vm, self.exports, atom);
        let this = ibex_value::Value::UNDEFINED;
        let result = vm.call_value(f, this, &[ibex_value::Value::from_f64(x)]);
        if vm.memory_exhausted() {
            self.vm = None;
            return Err(RuntimeFault::MemoryLimitExceeded {
                limit_bytes: self.config.memory_limit_bytes,
            });
        }
        let out = result.map_err(|e| RuntimeFault::runtime_error(vm.format_value(e)))?;
        let mut field = |name: &str| {
            let atom = vm.roots.atoms.intern(name);
            ibex_vm::object::get_prop_by_atom(vm, out, atom)
        };
        let number = |v: ibex_value::Value| Value::Number(v.as_f64().unwrap_or(f64::NAN));
        let bool = |v: ibex_value::Value| Value::Bool(v.as_bool().unwrap_or(false));
        let value = Value::record(vec![
            number(field("calls")),
            number(field("size")),
            bool(field("leaked")),
            bool(field("wrote")),
        ]);
        Ok(CallOutcome {
            value_bytes: value.to_bytes(),
            entropy_draws: 0,
            clock_reads: 0,
            console_lines: Vec::new(),
            engine_crossings: 1,
        })
    }
    fn is_retired(&self) -> bool {
        self.vm.is_none()
    }
    fn live_vm_count(&self) -> usize {
        usize::from(self.vm.is_some())
    }
}

/// Which export call `i` of a burst makes: every tenth call from the fifth
/// exhausts the heap, every tenth from the tenth throws, the rest step.
fn export_of(i: usize) -> &'static str {
    match i % 10 {
        4 => "exhaust",
        9 => "boom",
        _ => "step",
    }
}

/// What one burst did, by the meter's deltas.
#[derive(Debug, PartialEq)]
struct Burst {
    steps: u64,
    faults: u64,
    engines_made: u64,
    template_resets: u64,
    fresh_evaluations: u64,
    template_captures: u64,
    /// The distinct fuel figures of the burst's ordinary calls.
    step_fuel: BTreeSet<u64>,
}

/// Run `n` calls on `dispatcher`, collecting every violation of the burst
/// law rather than stopping at the first.
fn burst<E: JsEngine, F: FnMut(&EngineConfig) -> Result<E, RuntimeFault>>(
    dispatcher: &mut StatelessDispatcher<E, F>,
    meter: &Meter,
    n: usize,
) -> (Burst, Vec<String>) {
    let mut errors = Vec::new();
    let (made, resets, fresh) = (
        meter.made.get(),
        meter.template_resets.get(),
        meter.fresh_evaluations.get(),
    );
    let (captures, recaptures) = (meter.captures.get(), meter.recaptures.get());
    let fuel_from = meter.fuel.borrow().len();
    let (mut steps, mut faults) = (0, 0);
    for i in 0..n {
        let export = export_of(i);
        let reply = dispatcher.answer(&Call {
            capability: (),
            target: export.into(),
            source: export.into(),
            args: Value::list(vec![Value::Number(i as f64)]).to_bytes(),
        });
        match (export, reply) {
            ("step", Reply::Called(Ok(bytes))) => {
                steps += 1;
                let want = Value::record(vec![
                    Value::Number(1.0),
                    Value::Number(SIZE_AFTER_ONE_CALL),
                    Value::Bool(false),
                    Value::Bool(true),
                ]);
                let got = Value::from_bytes(&bytes);
                if got.as_ref() != Ok(&want) {
                    errors.push(format!(
                        "call {i}: state from an earlier call is visible: {got:?}"
                    ));
                }
            }
            ("boom", Reply::Called(Err(f))) if f.message.contains("boom") => {}
            ("exhaust", Reply::Called(Err(f))) if f.message.starts_with("[js:oom]") => {
                faults += 1;
                if dispatcher.live_vm_count() != 0 {
                    errors.push(format!("call {i}: a VM outlives its containment fault"));
                }
            }
            (export, reply) => errors.push(format!("call {i} ({export}): {reply:?}")),
        }
        if dispatcher.live_vm_count() > 1 || meter.live.get() > 1 {
            errors.push(format!(
                "call {i}: {} VMs and {} engines live",
                dispatcher.live_vm_count(),
                meter.live.get()
            ));
        }
    }
    let report = Burst {
        steps,
        faults,
        engines_made: meter.made.get() - made,
        template_resets: meter.template_resets.get() - resets,
        fresh_evaluations: meter.fresh_evaluations.get() - fresh,
        template_captures: meter.captures.get() - captures,
        step_fuel: meter.fuel.borrow()[fuel_from..].iter().copied().collect(),
    };
    // Each burst begins and ends with a live engine; only a containment
    // fault replaces it.
    if report.engines_made != faults {
        errors.push(format!(
            "{} engines made for {faults} containment faults: the module was evaluated again",
            report.engines_made
        ));
    }
    let recaptured = meter.recaptures.get() - recaptures;
    if recaptured != 0 {
        errors.push(format!(
            "{recaptured} templates captured by an engine that held one: the template was captured again"
        ));
    }
    if report.template_captures > report.engines_made + 1 {
        errors.push(format!(
            "{} template captures for {} engines made",
            report.template_captures, report.engines_made
        ));
    }
    if report.template_resets != n as u64 {
        errors.push(format!(
            "{} template resets for {n} calls",
            report.template_resets
        ));
    }
    if report.fresh_evaluations != 0 {
        errors.push(format!(
            "{} fresh module evaluations",
            report.fresh_evaluations
        ));
    }
    if report.step_fuel.len() > 1 {
        errors.push(format!(
            "ordinary calls spent unequal fuel: {:?}",
            report.step_fuel
        ));
    }
    (report, errors)
}

fn metered(
    seed: Seed,
) -> (
    StatelessDispatcher<Metered, impl FnMut(&EngineConfig) -> Result<Metered, RuntimeFault>>,
    Rc<Meter>,
) {
    let meter = Rc::new(Meter::default());
    let m = meter.clone();
    let alternate = compile_module("burst-again.ts", MODULE).expect("the burst module compiles");
    assert_ne!(
        alternate.bytes,
        module().bytes,
        "two compilations differ in bytes"
    );
    let factory = move |cfg: &EngineConfig| {
        m.made.set(m.made.get() + 1);
        m.live.set(m.live.get() + 1);
        Ok(Metered {
            engine: IbexEngine::new(cfg.clone())?,
            meter: m.clone(),
            seed,
            alternate: alternate.clone(),
            calls: 0,
        })
    };
    let dispatcher =
        StatelessDispatcher::new(config(), factory, module(), signatures()).expect("a dispatcher");
    (dispatcher, meter)
}

#[test]
fn template_stateless_burst_obeys_its_cost_law_at_20_and_200_calls() {
    let (mut dispatcher, meter) = metered(Seed::None);
    let mut fuel = BTreeSet::new();
    for n in [20, 200, 20] {
        let (report, errors) = burst(&mut dispatcher, &meter, n);
        assert!(errors.is_empty(), "burst of {n}:\n{}", errors.join("\n"));
        println!("burst of {n}: {report:?}");
        let tenths = (n / 10) as u64;
        assert_eq!(report.steps, 8 * tenths, "{report:?}");
        assert_eq!(report.faults, tenths, "{report:?}");
        fuel.extend(report.step_fuel);
    }
    assert_eq!(fuel.len(), 1, "one fuel figure across the bursts: {fuel:?}");
    assert!(*fuel.first().unwrap() > 0, "an ordinary call spends fuel");
    assert_eq!(
        meter.made.get(),
        1 + 24,
        "the first engine and one per fault"
    );
    assert_eq!(
        meter.captures.get(),
        meter.made.get(),
        "one template capture per engine"
    );
    assert!(meter.live.get() <= 1);
    drop(dispatcher);
    assert_eq!(meter.live.get(), 0, "no engine outlives its dispatcher");
}

#[test]
fn seeded_engine_replaced_every_call_is_refused() {
    let (mut dispatcher, meter) = metered(Seed::ReplacedEveryCall);
    let (_, errors) = burst(&mut dispatcher, &meter, 20);
    assert!(
        errors
            .iter()
            .any(|e| e.contains("the module was evaluated again")),
        "{errors:?}"
    );
}

#[test]
fn seeded_engine_that_recaptures_its_template_is_refused() {
    let (mut dispatcher, meter) = metered(Seed::RecapturesEveryCall);
    let (_, errors) = burst(&mut dispatcher, &meter, 20);
    assert!(
        errors
            .iter()
            .any(|e| e.contains("the template was captured again")),
        "{errors:?}"
    );
}

#[test]
fn seeded_carrier_that_retains_its_vm_is_refused() {
    let meter = Rc::new(Meter::default());
    let m = meter.clone();
    let module = module();
    let held = module.clone();
    let factory = move |cfg: &EngineConfig| {
        m.made.set(m.made.get() + 1);
        m.live.set(m.live.get() + 1);
        Ok(Retained::new(cfg, &held, m.clone()))
    };
    let mut dispatcher =
        StatelessDispatcher::new(config(), factory, module, signatures()).expect("a dispatcher");
    let (_, errors) = burst(&mut dispatcher, &meter, 20);
    assert!(
        errors
            .iter()
            .any(|e| e.starts_with("call 1: state from an earlier call is visible")),
        "{errors:?}"
    );
}

/// A resolved package: its name and version. Two versions of one crate
/// are two packages, each linked.
type Package = (String, String);

/// The package a `cargo tree` node names: `name vX.Y.Z`, then perhaps its
/// source.
fn package_of(node: &str) -> Package {
    let mut words = node.split(' ');
    let name = words.next().unwrap().to_string();
    let version = words.next().and_then(|v| v.strip_prefix('v'));
    (name, version.unwrap_or_default().to_string())
}

fn shown((name, version): &Package) -> String {
    format!("{name} v{version}")
}

/// One selection's resolved graph, as `cargo tree --offline --locked -e
/// normal --target <triple>` reports it without a build: every package
/// linked for that target, by name and version, with the features Cargo
/// unified onto it.
#[derive(Clone, Default)]
struct Build {
    links: BTreeMap<Package, BTreeSet<String>>,
}

impl Build {
    /// Any version of the package `name` is linked.
    fn has(&self, name: &str) -> bool {
        self.links.keys().any(|(n, _)| n == name)
    }
}

/// The build machine's own target, which `cargo tree` resolves by name.
const HOST: &str = "host-tuple";
const IOS: &str = "aarch64-apple-ios";
const ANDROID: &str = "aarch64-linux-android";

fn root_manifest() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml")
}

/// `cargo tree` over the workspace at `manifest` with `args`, its lines.
/// `cargo tree --target` reads manifests and the lock file only, so a
/// target needs no installed standard library.
fn cargo_tree(manifest: &std::path::Path, args: &[&str]) -> Vec<String> {
    let output = std::process::Command::new(env!("CARGO"))
        .args(["tree", "--offline", "--locked"])
        .args(args)
        .arg("--manifest-path")
        .arg(manifest)
        .output()
        .expect("cargo tree runs");
    assert!(
        output.status.success(),
        "cargo tree {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

/// What `package` links on `target`, built with its default features and
/// `features`.
fn build_at(manifest: &std::path::Path, package: &str, features: &[&str], target: &str) -> Build {
    let joined = features.join(",");
    let mut args = vec!["-e", "normal", "--prefix", "none", "--format", "{p}|{f}"];
    if !features.is_empty() {
        args.extend(["--features", &joined]);
    }
    args.extend(["--target", target, "-p", package]);
    let mut out = Build::default();
    for line in cargo_tree(manifest, &args) {
        let (p, f) = line.split_once('|').expect("a {p}|{f} line");
        let f = f.trim_end_matches(" (*)").trim();
        out.links
            .entry(package_of(p))
            .or_default()
            .extend(f.split(',').filter(|f| !f.is_empty()).map(str::to_string));
    }
    out
}

/// The packages `package` names as normal dependencies itself on `target`.
fn direct(package: &str, target: &str) -> BTreeSet<String> {
    let lines = cargo_tree(
        &root_manifest(),
        &[
            "-e", "normal", "--depth", "1", "--prefix", "none", "--format", "{p}", "--target",
            target, "-p", package,
        ],
    );
    lines
        .iter()
        .skip(1)
        .map(|l| l.split(' ').next().unwrap().to_string())
        .collect()
}

/// The package name of an `-e features` node: `name vX`, or
/// `name feature "f"`.
fn node_package(node: &str) -> &str {
    node.split(' ').next().unwrap()
}

/// For `crate_`'s `compiled_data` feature in `package`'s default build on
/// `target`, the packages that enable it: on each path from the feature
/// towards `package`, the first node of a package other than `crate_` (one
/// of its own features may enable `compiled_data` on behalf of the package
/// that selects it).
fn compiled_data_enablers(package: &str, crate_: &Package, target: &str) -> BTreeSet<String> {
    let spec = format!("{}@{}", crate_.0, crate_.1);
    let crate_ = crate_.0.as_str();
    let lines = cargo_tree(
        &root_manifest(),
        &[
            "-e",
            "normal,features",
            "--prefix",
            "depth",
            "--format",
            "{p}",
            "--target",
            target,
            "-p",
            package,
            "-i",
            &spec,
        ],
    );
    let feature = format!("{crate_} feature \"compiled_data\"");
    let mut enablers = BTreeSet::new();
    // Whether every node from the feature down to each depth is `crate_`'s.
    let mut own: Vec<bool> = Vec::new();
    let mut inside: Option<usize> = None;
    for line in &lines {
        let digits = line.chars().take_while(char::is_ascii_digit).count();
        let depth: usize = line[..digits].parse().unwrap();
        let node = line[digits..].trim_end_matches(" (*)");
        if inside.is_some_and(|d| depth <= d) {
            inside = None;
        }
        match inside {
            None if node == feature => {
                inside = Some(depth);
                own.truncate(depth);
                own.resize(depth + 1, true);
            }
            None => {}
            Some(_) => {
                own.truncate(depth);
                let chain = own[depth - 1];
                let same = node_package(node) == crate_;
                if chain && !same {
                    enablers.insert(node_package(node).to_string());
                }
                own.push(chain && same);
            }
        }
    }
    enablers
}

/// Each product and the targets it ships on.
const PRODUCTS: [(&str, &[&str]); 4] = [
    ("exact-core-engine", &[HOST, IOS, ANDROID]),
    ("exact-apple-session", &[IOS]),
    ("exact-android-session", &[ANDROID]),
    ("exact-android", &[ANDROID]),
];
const CARRIER: &str = "exact-js-ibex";
const CARRIER_TARGETS: [&str; 3] = [HOST, IOS, ANDROID];
/// The product whose default build is the baseline of ICU data.
const BASELINE: &str = "exact-core-engine";
/// What no default product build links (LLP 1208 Bar 7).
const NOT_IN_PRODUCTS: [&str; 5] = [
    "exact-js-ibex",
    "ibex-vm",
    "ibex-compile",
    "oxc_parser",
    "exact-js-intl-catalogue",
];
/// Only the opt-in `intl` feature selects the catalogue and its blob provider.
const NOT_IN_CARRIER: [&str; 10] = [
    "ibex-aot",
    "ibex-ssa",
    "ibex-standalone",
    "libuv-sys2",
    "oxc_parser",
    "oxc_codegen",
    "exact-js-ibex-compile",
    "ibex-compile",
    "icu_provider_blob",
    "exact-js-intl-catalogue",
];

/// A selection: package, features and target.
type Selection = (String, String, String);

fn selection(package: &str, features: &[&str], target: &str) -> Selection {
    (package.into(), features.join(","), target.into())
}

/// Everything the pay-for-use rules read, from `cargo tree`.
#[derive(Clone)]
struct Graphs {
    /// Each selection to what that build links.
    builds: BTreeMap<Selection, Build>,
    /// The carrier's own normal dependencies, on any of its targets.
    carrier_direct: BTreeSet<String>,
    /// Each `(target, name vX)` with `compiled_data` on in the carrier's
    /// build, and the packages that enable it there.
    compiled_data: BTreeMap<(String, String), BTreeSet<String>>,
}

fn selections() -> Vec<Selection> {
    let mut out = Vec::new();
    for (product, targets) in PRODUCTS {
        for target in targets {
            out.push(selection(product, &[], target));
            out.push(selection(product, &["ibex-carrier"], target));
        }
    }
    for target in CARRIER_TARGETS {
        out.push(selection(CARRIER, &[], target));
    }
    out.push(selection(CARRIER, &["intl"], HOST));
    out.push(selection("exact-js-ibex-compile", &[], HOST));
    out
}

fn graphs() -> Graphs {
    let manifest = root_manifest();
    let builds: BTreeMap<_, _> = selections()
        .into_iter()
        .map(|s| {
            let features: Vec<&str> = s.1.split(',').filter(|f| !f.is_empty()).collect();
            let build = build_at(&manifest, &s.0, &features, &s.2);
            (s, build)
        })
        .collect();
    let mut compiled_data = BTreeMap::new();
    let mut carrier_direct = BTreeSet::new();
    for target in CARRIER_TARGETS {
        let carrier = &builds[&selection(CARRIER, &[], target)];
        for (package, features) in &carrier.links {
            if features.contains("compiled_data") {
                let enablers = compiled_data_enablers(CARRIER, package, target);
                compiled_data.insert((target.to_string(), shown(package)), enablers);
            }
        }
        carrier_direct.extend(direct(CARRIER, target));
    }
    Graphs {
        builds,
        carrier_direct,
        compiled_data,
    }
}

impl Graphs {
    fn of(&self, package: &str, features: &[&str], target: &str) -> &Build {
        &self.builds[&selection(package, features, target)]
    }
}

/// ICU data: a package named `icu_*_data`, or one built with its
/// `compiled_data` feature.
fn icu_data(build: &Build) -> impl Iterator<Item = (&Package, bool)> {
    build.links.iter().filter_map(|(package, features)| {
        let name = &package.0;
        let data_crate = name.starts_with("icu") && name.ends_with("_data");
        let compiled = features.contains("compiled_data");
        (data_crate || compiled).then_some((package, compiled))
    })
}

/// The ICU data `build` links that `baseline` does not: a data package, by
/// name and version, it lacks, or `compiled_data` it leaves off. A second
/// version of a data crate the baseline links is a second copy of its data.
fn icu_data_beyond(
    errors: &mut Vec<String>,
    what: &str,
    build: &Build,
    baseline_name: &str,
    baseline: &Build,
) {
    for (package, compiled) in icu_data(build) {
        let package_ = shown(package);
        match baseline.links.get(package) {
            None => errors.push(format!(
                "{what} links {package_}, which {baseline_name} does not"
            )),
            Some(features) if compiled && !features.contains("compiled_data") => {
                errors.push(format!(
                    "{what} enables compiled_data on {package_}, which {baseline_name} does not"
                ))
            }
            Some(_) => {}
        }
    }
}

/// Check resolved features too. Another dependency can enable the JIT
/// hooks without pulling in the compiler crate.
fn check_runtime(errors: &mut Vec<String>, what: &str, build: &Build) {
    for name in NOT_IN_CARRIER {
        if build.has(name) {
            errors.push(format!("{what} links {name}"));
        }
    }
    for ((name, _), features) in &build.links {
        if matches!(name.as_str(), "ibex-vm" | "ibex-heap") {
            for hook in ["jit", "ssa-abi"] {
                if features.contains(hook) {
                    errors.push(format!("{what} enables {name}/{hook}"));
                }
            }
        }
    }
}

/// Every breach of the pay-for-use rules, and of the controls that show
/// the graphs were read.
fn pay_for_use_violations(g: &Graphs) -> Vec<String> {
    let mut errors = Vec::new();
    for (product, targets) in PRODUCTS {
        for target in targets {
            let default = g.of(product, &[], target);
            let what = format!("default {product} on {target}");
            for name in NOT_IN_PRODUCTS {
                if default.has(name) {
                    errors.push(format!("{what} links {name}"));
                }
            }
            let with = g.of(product, &["ibex-carrier"], target);
            let what = format!("{product} with ibex-carrier on {target}");
            check_runtime(&mut errors, &what, with);
            // ICU data the carrier brings into a product, by whatever edge.
            icu_data_beyond(
                &mut errors,
                &what,
                with,
                &format!("default {product}"),
                default,
            );
            if !with.has(CARRIER) {
                errors.push(format!("control: {what} links no carrier"));
            }
        }
    }
    for target in CARRIER_TARGETS {
        let carrier = g.of(CARRIER, &[], target);
        let what = format!("default exact-js-ibex on {target}");
        check_runtime(&mut errors, &what, carrier);
        let baseline = g.of(BASELINE, &[], target);
        icu_data_beyond(
            &mut errors,
            &what,
            carrier,
            "default exact-core-engine",
            baseline,
        );
        if icu_data(baseline).next().is_none() {
            errors.push(format!(
                "control: default exact-core-engine on {target} links no ICU data"
            ));
        }
        if !icu_data(baseline).any(|(_, compiled)| compiled) {
            errors.push(format!(
                "control: default exact-core-engine on {target} links no compiled_data"
            ));
        }
    }
    // The carrier selects no ICU crate and no ICU compiled data itself: what
    // it links of either comes through the workspace crates it depends on.
    for name in g.carrier_direct.iter().filter(|n| n.starts_with("icu")) {
        errors.push(format!("exact-js-ibex depends on {name} itself"));
    }
    for ((target, name), enablers) in &g.compiled_data {
        if enablers.contains(CARRIER) {
            errors.push(format!(
                "exact-js-ibex enables compiled_data on {name} on {target}"
            ));
        }
        if enablers.is_empty() {
            errors.push(format!(
                "control: no enabler of {name}/compiled_data found on {target}"
            ));
        }
    }
    let carrier_has_compiled = CARRIER_TARGETS
        .iter()
        .any(|t| icu_data(g.of(CARRIER, &[], t)).any(|(_, compiled)| compiled));
    if carrier_has_compiled && g.compiled_data.is_empty() {
        errors.push("control: the carrier's build has compiled_data without enablers".into());
    }
    if !g
        .of(CARRIER, &["intl"], HOST)
        .has("exact-js-intl-catalogue")
    {
        errors.push("control: exact-js-ibex with intl links no catalogue".into());
    }
    let compiler = g.of("exact-js-ibex-compile", &[], HOST);
    if !compiler.has("ibex-compile") || !compiler.has("oxc_parser") {
        errors.push("control: the compiler crate links no compiler".into());
    }
    let carrier = g.of(CARRIER, &[], HOST);
    if carrier.links.len() < 25 || !carrier.has("ibex-vm") || g.carrier_direct.len() < 5 {
        errors.push(format!(
            "control: the carrier links {} packages, {} directly",
            carrier.links.len(),
            g.carrier_direct.len()
        ));
    }
    errors
}

fn real_graphs() -> &'static Graphs {
    static GRAPHS: std::sync::OnceLock<Graphs> = std::sync::OnceLock::new();
    GRAPHS.get_or_init(graphs)
}

#[test]
fn pay_for_use_default_products_and_carrier_link_no_compiler() {
    let g = real_graphs();
    let errors = pay_for_use_violations(g);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    for ((package, features, target), build) in &g.builds {
        println!(
            "{package} [{features}] on {target}: {} packages",
            build.links.len()
        );
    }
    for ((target, name), enablers) in &g.compiled_data {
        println!("exact-js-ibex on {target}: {name}/compiled_data enabled by {enablers:?}");
    }
}

/// The real graphs with `edit` applied to what `cargo tree` reported.
fn seeded(edit: impl FnOnce(&mut Graphs)) -> Vec<String> {
    let mut g = real_graphs().clone();
    edit(&mut g);
    pay_for_use_violations(&g)
}

/// Links each `name vX` node with its features at `at`.
fn link(g: &mut Graphs, at: Selection, nodes: &[(&str, &[&str])]) {
    let build = g.builds.get_mut(&at).unwrap();
    for (node, features) in nodes {
        let features = features.iter().map(|f| f.to_string()).collect();
        build.links.insert(package_of(node), features);
    }
}

fn refused(errors: &[String], wanted: &[&str]) {
    for want in wanted {
        assert!(
            errors.iter().any(|e| e == want),
            "{want} missing from {errors:?}"
        );
    }
}

#[test]
fn seeded_product_edge_to_the_carrier_is_refused() {
    let errors = seeded(|g| {
        let at = selection(BASELINE, &[], IOS);
        link(
            g,
            at,
            &[("exact-js-ibex v0.0.0", &[]), ("ibex-vm v0.1.0", &[])],
        );
    });
    refused(
        &errors,
        &[
            "default exact-core-engine on aarch64-apple-ios links exact-js-ibex",
            "default exact-core-engine on aarch64-apple-ios links ibex-vm",
        ],
    );
}

#[test]
fn seeded_carrier_edge_to_the_compiler_is_refused() {
    let errors = seeded(|g| {
        let at = selection(CARRIER, &[], HOST);
        link(
            g,
            at,
            &[("ibex-compile v0.1.0", &[]), ("oxc_parser v0.1.0", &[])],
        );
        let at = selection("exact-apple-session", &["ibex-carrier"], IOS);
        link(g, at, &[("exact-js-intl-catalogue v0.0.0", &[])]);
    });
    refused(
        &errors,
        &[
            "default exact-js-ibex on host-tuple links ibex-compile",
            "default exact-js-ibex on host-tuple links oxc_parser",
            "exact-apple-session with ibex-carrier on aarch64-apple-ios links exact-js-intl-catalogue",
        ],
    );
}

#[test]
fn seeded_mobile_jit_and_standalone_host_are_refused() {
    let errors = seeded(|g| {
        let apple = selection("exact-apple-session", &["ibex-carrier"], IOS);
        link(g, apple, &[("ibex-vm v0.1.0", &["jit"])]);
        let android = selection("exact-android-session", &["ibex-carrier"], ANDROID);
        link(g, android, &[("ibex-heap v0.1.0", &["jit"])]);
        let library = selection("exact-android", &["ibex-carrier"], ANDROID);
        link(g, library, &[("ibex-vm v0.1.0", &["ssa-abi"])]);
        let host = selection(CARRIER, &[], HOST);
        link(g, host, &[("ibex-standalone v0.1.0", &["node-api"])]);
    });
    refused(
        &errors,
        &[
            "exact-apple-session with ibex-carrier on aarch64-apple-ios enables ibex-vm/jit",
            "exact-android-session with ibex-carrier on aarch64-linux-android enables ibex-heap/jit",
            "exact-android with ibex-carrier on aarch64-linux-android enables ibex-vm/ssa-abi",
            "default exact-js-ibex on host-tuple links ibex-standalone",
        ],
    );
}

#[test]
fn seeded_carrier_that_selects_icu_data_itself_is_refused() {
    let key = (HOST.to_string(), "icu_properties v2.0.0".to_string());
    let errors = seeded(|g| {
        g.carrier_direct.insert("icu_properties_data".into());
        g.compiled_data
            .entry(key.clone())
            .or_default()
            .insert(CARRIER.into());
    });
    refused(
        &errors,
        &[
            "exact-js-ibex depends on icu_properties_data itself",
            &format!(
                "exact-js-ibex enables compiled_data on {} on {}",
                key.1, key.0
            ),
        ],
    );
}

/// ICU data the carrier links only through `ibex-vm`, which the carrier's
/// own feature edges never name.
fn indirect_icu_calendar(g: &mut Graphs, at: Selection) {
    link(
        g,
        at,
        &[
            ("icu_calendar v2.0.0", &["compiled_data"]),
            ("icu_calendar_data v2.0.0", &[]),
        ],
    );
}

#[test]
fn seeded_indirect_carrier_only_icu_data_is_refused() {
    let errors = seeded(|g| {
        indirect_icu_calendar(g, selection(CARRIER, &[], HOST));
        let key = (HOST.to_string(), "icu_calendar v2.0.0".to_string());
        g.compiled_data.insert(key, ["ibex-vm".to_string()].into());
        indirect_icu_calendar(
            g,
            selection("exact-android-session", &["ibex-carrier"], ANDROID),
        );
    });
    refused(
        &errors,
        &[
            "default exact-js-ibex on host-tuple links icu_calendar v2.0.0, which default exact-core-engine does not",
            "default exact-js-ibex on host-tuple links icu_calendar_data v2.0.0, which default exact-core-engine does not",
            "exact-android-session with ibex-carrier on aarch64-linux-android links icu_calendar_data v2.0.0, which default exact-android-session does not",
        ],
    );
    // The feature-origin check alone would accept it: the carrier is not
    // the enabler.
    assert!(
        !errors
            .iter()
            .any(|e| e.starts_with("exact-js-ibex enables")),
        "{errors:?}"
    );
}

#[test]
fn seeded_compiled_data_on_a_shared_icu_crate_is_refused() {
    let errors = seeded(|g| {
        let baseline = g.of(BASELINE, &[], HOST);
        let (package, _) = icu_data(baseline)
            .find(|(_, compiled)| !compiled)
            .expect("a data crate the baseline links");
        let package = package.clone();
        let at = selection(CARRIER, &[], HOST);
        link(g, at, &[(&shown(&package), &["compiled_data"])]);
        // The same package without the feature in the baseline's build.
        let at = selection(BASELINE, &[], HOST);
        g.builds
            .get_mut(&at)
            .unwrap()
            .links
            .insert(package, BTreeSet::new());
    });
    assert!(
        errors.iter().any(|e| e
            .starts_with("default exact-js-ibex on host-tuple enables compiled_data on ")
            && e.ends_with(", which default exact-core-engine does not")),
        "{errors:?}"
    );
}

/// A second version of a data crate the baseline already links: the carrier
/// would link both copies of its data, though the name is the baseline's.
#[test]
fn seeded_second_version_of_a_data_crate_is_refused() {
    let data = "icu_properties_data";
    let baseline = real_graphs().of(BASELINE, &[], HOST);
    let linked: Vec<_> = baseline.links.keys().filter(|(n, _)| n == data).collect();
    assert_eq!(linked.len(), 1, "the baseline links one {data}: {linked:?}");
    assert_ne!(linked[0].1, "1.5.0");
    let second = format!("{data} v1.5.0");
    let errors = seeded(|g| {
        link(g, selection(CARRIER, &[], HOST), &[(&second, &[])]);
        let at = selection("exact-android-session", &["ibex-carrier"], ANDROID);
        link(g, at, &[(&second, &[])]);
    });
    refused(
        &errors,
        &[
            &format!("default exact-js-ibex on host-tuple links {second}, which default exact-core-engine does not"),
            &format!("exact-android-session with ibex-carrier on aarch64-linux-android links {second}, which default exact-android-session does not"),
        ],
    );
}

#[test]
fn seeded_graph_with_no_compiled_data_fails_its_control() {
    let errors = seeded(|g| {
        let baseline = g.builds.get_mut(&selection(BASELINE, &[], HOST)).unwrap();
        for features in baseline.links.values_mut() {
            features.remove("compiled_data");
        }
    });
    refused(
        &errors,
        &["control: default exact-core-engine on host-tuple links no compiled_data"],
    );
}

/// A workspace in which `exact-android-session` depends on a stub
/// `ibex-compile` only under `cfg(target_os = "android")`, with its lock
/// file.
fn android_only_edge_workspace() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("exact-pay-for-use-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let write = |path: &str, text: &str| {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"session\", \"compile\"]\nresolver = \"2\"\n",
    );
    write(
        "session/Cargo.toml",
        "[package]\nname = \"exact-android-session\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n\
         [target.'cfg(target_os = \"android\")'.dependencies]\n\
         ibex-compile = { path = \"../compile\" }\n",
    );
    write("session/src/lib.rs", "");
    write(
        "compile/Cargo.toml",
        "[package]\nname = \"ibex-compile\"\nversion = \"0.0.0\"\nedition = \"2021\"\n",
    );
    write("compile/src/lib.rs", "");
    let locked = std::process::Command::new(env!("CARGO"))
        .args(["generate-lockfile", "--offline", "--manifest-path"])
        .arg(dir.join("Cargo.toml"))
        .status()
        .expect("cargo generate-lockfile runs");
    assert!(locked.success());
    dir
}

#[test]
fn seeded_android_only_edge_to_the_compiler_is_refused() {
    let dir = android_only_edge_workspace();
    let manifest = dir.join("Cargo.toml");
    let session = "exact-android-session";
    // Read for the build machine, the edge is not there.
    assert!(!build_at(&manifest, session, &[], HOST).has("ibex-compile"));
    let android = build_at(&manifest, session, &[], ANDROID);
    assert!(android.has("ibex-compile"));
    std::fs::remove_dir_all(dir).unwrap();
    let errors = seeded(|g| {
        let at = selection(session, &[], ANDROID);
        let build = g.builds.get_mut(&at).unwrap();
        build.links.extend(android.links);
    });
    refused(
        &errors,
        &["default exact-android-session on aarch64-linux-android links ibex-compile"],
    );
}
