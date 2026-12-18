//! The vendored `ibex3` VM (`vendor/ibex3/`: `ibex-compile` to `.ibc`, run by
//! `ibex-vm`) as an engine under test (LLP 1208 Bar 2).
//!
//! The realm is the production configuration: capability-safe (`eval` and
//! `Function` refused), strict code only, and the intrinsics locked down as
//! the carrier locks them, after the suite's host object is installed and
//! before the harness or the test runs.
//!
//! A program the compiler accepts is run. A program it rejects is
//! classified: an early error in the test's own text is found by the front
//! end `ibex-compile` runs (the parser and the semantic checker), which gives
//! its offset; a link error the compiler raises in a module the graph served
//! (`<id>: SyntaxError: …`), a module fixture that fails the front end, or a
//! JSON fixture that fails the compiler's JSON parse, is the test's
//! resolution error, at its first module request. Anything else is the
//! engine's refusal.
use crate::vm_api::{
    BufferHandle, CallOutcome, Completion, EncodedSnapshot, Generation, Host, HostBuffer,
    LimitKind, Refusal, RequestId, SessionInputs, Shape, Thrown, ThrownHandle, TurnOutcome, Value,
};
use crate::{Called, Engine, Failure, JsRealm, Kind, Limits, Phase, Profile, Program, Refused};
use ibex_compile::{
    compile_source, compile_with_resolver, CompileOptions, ImportKind, ModuleFormat,
    ModuleResolver, ResolveError, ResolveRequest, ResolvedModule,
};
use ibex_vm::builtins::BuiltinId;
use ibex_vm::inspect_hooks::{JsBoundaryKind, NativeCallee, ProfilerSink};
use ibex_vm::{HostRoot, Vm, VmConfig, VmError};
use oxc_allocator::Allocator;
use oxc_ast::ast::Statement;
use oxc_diagnostics::OxcDiagnostic;
use oxc_parser::{ParseOptions, Parser};
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Instant;

pub struct Ibex3;

/// The same `ibex3` VM configured to measure strict ES2024 conformance
/// without intrinsic lockdown, `intl402/`, `annexB/`, post-ES2024 proposals,
/// or mobile-excluded Unicode property tables / GC-observable weak hooks.
pub struct Ibex3Es2024;

/// The mark that opens the text of a thrown value: `\u{1}Name\u{1}message`.
const MARK: char = '\u{1}';

/// The suite's host object, run as its own script before the test. It holds
/// its own `call`, so a test that replaces `Function.prototype.call` does
/// not reach `$262.detachArrayBuffer`.
const TEST_HOST: &str = "(function () {
  const apply = Function.prototype.call.bind(Function.prototype.call);
  const transfer = ArrayBuffer.prototype.transferToFixedLength;
  const detached = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, 'detached').get;
  globalThis.$262 = {
    global: globalThis,
    detachArrayBuffer(buffer) {
      if (!apply(detached, buffer)) apply(transfer, buffer, 0);
    },
  };
})();
";

/// The `.ibc` units one run evaluates in order: the host object, then (with
/// the intrinsics locked down) a module test's harness, then the program.
pub struct Unit {
    host: Vec<u8>,
    harness: Option<Vec<u8>>,
    program: Vec<u8>,
    /// The program is a module, whose evaluation is read once its jobs
    /// drain.
    pub module: bool,
    /// The intrinsics are locked down after the host object. [`Ibex3`]
    /// always sets it; a seed clears it.
    pub lockdown: bool,
}

/// Compiles a program's own unit: `Ok` with its bytes, or `Err` with the
/// compiler's message. [`Ibex3`] uses `ibex-compile`; a test supplies
/// another to check the classification of what it answers.
pub type Compiler = fn(&Program<'_>, &mut dyn ModuleResolver) -> Result<Vec<u8>, String>;

fn source_type(kind: Kind) -> SourceType {
    match kind {
        Kind::Module => SourceType::mjs(),
        Kind::Script { .. } => SourceType::script(),
    }
}

/// The first diagnostic's offset in the text it was raised over.
fn offset(diagnostic: &OxcDiagnostic) -> Option<usize> {
    diagnostic
        .labels
        .first()
        .map(|label| label.offset() as usize)
}

/// The front end `ibex-compile` runs: the parser, then the semantic checker
/// with syntax errors on. The first early error and its offset, if any; and
/// the offset of the first module request when there is none.
fn front_end(text: &str, kind: Kind) -> Result<Option<usize>, (String, Option<usize>)> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, text, source_type(kind))
        .with_options(ParseOptions {
            parse_regular_expression: true,
            ..ParseOptions::default()
        })
        .parse();
    let first = |d: &[OxcDiagnostic]| d.first().map(|d| (d.message.to_string(), offset(d)));
    if let Some(e) = first(&parsed.diagnostics) {
        return Err(e);
    }
    let semantic = SemanticBuilder::new()
        .with_check_syntax_error(true)
        .build(&parsed.program);
    if let Some(e) = first(&semantic.diagnostics) {
        return Err(e);
    }
    let request = parsed.program.body.iter().find_map(|s| match s {
        Statement::ImportDeclaration(d) => Some(d.span.start as usize),
        Statement::ExportAllDeclaration(d) => Some(d.span.start as usize),
        Statement::ExportFromDeclaration(d) => Some(d.span.start as usize),
        _ => None,
    });
    Ok(request)
}

/// The test's module graph: the test's own text at its path, and each
/// module fixture it names, by the suite's resolution. What the resolver
/// saw on the test's static graph is kept, so a rejection of that graph is
/// classified by where it arose rather than by its text.
///
/// The static graph is the entry and what it reaches through static
/// imports alone. A module a dynamic import reaches, and everything it
/// imports, is outside it: its failure is a rejection at run time, never
/// the graph's resolution error.
struct Fixtures<'p, 'a> {
    program: &'p Program<'a>,
    /// The ids of the modules on the static graph.
    reachable: HashSet<String>,
    /// Every module the static graph served, by id and format.
    served: Vec<(String, ModuleFormat)>,
    /// A fixture on the static graph that failed the front end.
    broken: Option<String>,
    /// A request on the static graph the resolver itself refused.
    unresolved: Option<String>,
}

impl Fixtures<'_, '_> {
    /// The request is an edge of the static graph: a static import from a
    /// module on it, or the entry itself.
    fn on_static_graph(&self, req: &ResolveRequest<'_>) -> bool {
        req.import_kind != ImportKind::DynamicImport
            && req
                .importer_id
                .is_none_or(|from| self.reachable.contains(from))
    }

    fn serve(&mut self, req: &ResolveRequest<'_>) -> Result<ResolvedModule, String> {
        let program = self.program;
        let Some(from) = req.importer_id else {
            let source = program.text[program.prelude_len..].to_string();
            return Ok(module(program.path.to_string(), source, ModuleFormat::Esm));
        };
        let id = crate::suite::resolve(from, req.specifier)
            .ok_or_else(|| format!("unresolved {:?}", req.specifier))?;
        let asset = req.import_kind == ImportKind::Asset;
        let format = match (asset, id.ends_with(".json")) {
            (true, true) => ModuleFormat::Json,
            (false, false) => ModuleFormat::Esm,
            (true, false) => return Err(format!("{id}: an asset import names no JSON file")),
            (false, true) => return Err(format!("{id}: a JSON module is imported without type")),
        };
        let source = (program.fixture)(from, req.specifier)
            .ok_or_else(|| format!("no fixture {:?}", req.specifier))?;
        if format == ModuleFormat::Esm && self.on_static_graph(req) && self.broken.is_none() {
            if let Err((detail, _)) = front_end(&source, Kind::Module) {
                self.broken = Some(format!("{id}: {detail}"));
            }
        }
        Ok(module(id, source, format))
    }

    /// Where a rejection of the graph arose: the resolver, a fixture's
    /// front end, a JSON fixture's parse, or a link error in a served
    /// module. `None` when it arose elsewhere.
    fn origin(&self, message: &str) -> Option<Origin> {
        if let Some(why) = &self.unresolved {
            return Some(Origin::Unresolved(why.clone()));
        }
        if let Some(detail) = &self.broken {
            return Some(Origin::Link(detail.clone()));
        }
        self.served.iter().find_map(|(id, format)| {
            let rest = message.strip_prefix(id.as_str())?.strip_prefix(':')?;
            // A linker diagnostic can point to the import in the served module.
            let rest = rest.strip_prefix(' ').or_else(|| {
                let (line, rest) = rest.split_once(':')?;
                let (column, detail) = rest.split_once(": ")?;
                line.parse::<usize>().ok()?;
                column.parse::<usize>().ok()?;
                Some(detail)
            })?;
            match format {
                ModuleFormat::Json => Some(Origin::Link(one_line(message))),
                _ if rest.starts_with("SyntaxError: ") => Some(Origin::Link(one_line(message))),
                _ => None,
            }
        })
    }
}

enum Origin {
    Unresolved(String),
    Link(String),
}

fn module(id: String, source: String, format: ModuleFormat) -> ResolvedModule {
    ResolvedModule {
        id,
        source,
        format,
        package_id: String::new(),
        side_effects: true,
        inject_globals: Vec::new(),
    }
}

impl ModuleResolver for Fixtures<'_, '_> {
    fn resolve(&mut self, req: ResolveRequest<'_>) -> Result<ResolvedModule, ResolveError> {
        let on_static_graph = self.on_static_graph(&req);
        match self.serve(&req) {
            Ok(m) => {
                if on_static_graph {
                    self.reachable.insert(m.id.clone());
                    self.served.push((m.id.clone(), m.format));
                }
                Ok(m)
            }
            Err(why) => {
                if on_static_graph && self.unresolved.is_none() {
                    self.unresolved = Some(why.clone());
                }
                Err(ResolveError::new(why))
            }
        }
    }
}

fn options(filename: &str) -> CompileOptions {
    CompileOptions {
        filename: filename.into(),
        ..CompileOptions::default()
    }
}

fn script_options(filename: &str) -> CompileOptions {
    CompileOptions {
        filename: filename.into(),
        is_script: true,
        ..CompileOptions::default()
    }
}

/// A compiler refusal on one line: its text with each run of white space
/// made one space, at most 240 characters.
fn one_line(message: &str) -> String {
    let flat = message.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(240).collect()
}

fn unsupported(code: &str, message: &str) -> Refused {
    Refused::Unsupported {
        code: code.into(),
        detail: one_line(message),
        at: None,
    }
}

/// `ibex-compile` over the program's own text: the module graph through
/// `graph`, or the script.
fn ibex_compile(program: &Program<'_>, graph: &mut dyn ModuleResolver) -> Result<Vec<u8>, String> {
    let compiled = match program.kind {
        Kind::Module => compile_with_resolver(program.path, graph, &options(program.path)),
        Kind::Script { .. } => compile_source(program.text, &script_options("test.js")),
    };
    compiled.map_err(|e| e.message)
}

/// The program's unit by `compiler`. The front end runs only after the
/// compiler has rejected the program, to locate and classify the rejection;
/// a program the compiler accepts is never refused.
pub fn compile_with(program: &Program<'_>, compiler: Compiler) -> Result<Unit, Refused> {
    if program.kind == (Kind::Script { strict: false }) {
        return Err(Refused::Unsupported {
            code: "ibex3.sloppy-mode".into(),
            detail: "the realm runs strict code only".into(),
            at: None,
        });
    }
    let (harness, own) = match program.kind {
        Kind::Module => program.text.split_at(program.prelude_len),
        Kind::Script { .. } => ("", program.text),
    };
    let base = program.text.len() - own.len();
    let host = compile_source(TEST_HOST, &script_options("host.js"))
        .map_err(|e| unsupported("ibex3.host", &e.message))?;
    // A module test's harness is a script run before the module graph,
    // so it has loaded before any module of the graph evaluates.
    let harness = match harness.is_empty() {
        true => None,
        false => Some(
            compile_source(harness, &script_options("harness.js"))
                .map_err(|e| unsupported("ibex3.harness", &e.message))?,
        ),
    };
    let mut graph = Fixtures {
        program,
        reachable: HashSet::new(),
        served: Vec::new(),
        broken: None,
        unresolved: None,
    };
    let message = match compiler(program, &mut graph) {
        Ok(bytes) => {
            return Ok(Unit {
                host,
                harness,
                program: bytes,
                module: program.kind == Kind::Module,
                lockdown: true,
            })
        }
        Err(message) => message,
    };
    let request = front_end(own, program.kind).map_err(|(detail, at)| Refused::Error {
        phase: Phase::Parse,
        name: "SyntaxError".into(),
        detail,
        at: at.map(|at| at + base),
    })?;
    Err(match (request, graph.origin(&message)) {
        (_, Some(Origin::Unresolved(why))) => unsupported("ibex3.resolve", &why),
        (Some(at), Some(Origin::Link(detail))) => Refused::Error {
            phase: Phase::Resolution,
            name: "SyntaxError".into(),
            detail,
            at: Some(base + at),
        },
        _ => unsupported("ibex3.compile", &message),
    })
}

impl Engine for Ibex3 {
    type Realm = Realm;
    type Unit = Unit;
    fn name(&self) -> &'static str {
        "ibex3"
    }
    /// Bar 2's settled ES2024 denominator: `Temporal` is outside ES2024,
    /// and a test that calls `eval` or `Function`, which the production
    /// profile refuses, is outside it too: by its text, or by the realm's
    /// report of either entered.
    fn profile(&self) -> Profile {
        Profile {
            sloppy: false,
            can_block: false,
            unsupported: &[
                "Atomics",
                "cross-realm",
                "IsHTMLDDA",
                "host-gc-required",
                "Temporal",
            ],
            unsupported_prefixes: &[],
            refused_calls: &["eval", "Function"],
        }
    }
    fn compile(&self, program: &Program<'_>) -> Result<Unit, Refused> {
        compile_with(program, ibex_compile)
    }
    fn instantiate(&self, unit: Unit, limits: Limits) -> Result<Realm, Failure> {
        let mut realm = Realm::new(limits, SessionInputs::default());
        realm.unit = Some(unit);
        Ok(realm)
    }
    fn called(&self, realm: &Realm) -> Option<Called> {
        realm.called.get()
    }
    fn thrown(&self, thrown: &Thrown, _: Option<&mut Realm>) -> (Option<String>, String) {
        match thrown
            .text
            .strip_prefix(MARK)
            .and_then(|text| text.split_once(MARK))
        {
            Some((name, message)) => ((!name.is_empty()).then(|| name.into()), message.into()),
            None => (None, thrown.text.clone()),
        }
    }
}

/// Strictly non-ES2024 / post-ES2024 proposals, single-threaded static-bundle
/// profile exclusions, GC-observable weak hooks, and mobile-excluded Unicode
/// property escape tables (`Script_Extensions`) for [`Ibex3Es2024`].
const ES2024_UNSUPPORTED: &[&str] = &[
    // Host / multi-thread / strict-mode / static-bundle exclusions
    "Atomics",
    "Atomics.pause",
    "Atomics.waitAsync",
    "SharedArrayBuffer",
    "cross-realm",
    "IsHTMLDDA",
    "host-gc-required",
    "caller",
    "legacy-regexp",
    "tail-call-optimization",
    "dynamic-import",
    // Post-ES2024 (ES2025 / ES2026 / Stage 3) proposals in test262 4db99ac
    "Temporal",
    "Array.fromAsync",
    "await-dictionary",
    "Error.isError",
    "Float16Array",
    "Iterator.prototype.join",
    "Math.sumPrecise",
    "RegExp.escape",
    "ShadowRealm",
    "decorators",
    "error-stack-accessor",
    "explicit-resource-management",
    "immutable-arraybuffer",
    "import-bytes",
    "import-defer",
    "import-text",
    "iterator-chunking",
    "iterator-helpers",
    "iterator-includes",
    "iterator-sequencing",
    "joint-iteration",
    "json-parse-with-source",
    "promise-try",
    "regexp-duplicate-named-groups",
    "regexp-modifiers",
    "set-methods",
    "source-phase-imports",
    "source-phase-imports-module-source",
    "uint8array-base64",
    "upsert",
    // Intentionally excluded to avoid mobile binary bloat / GC observability
    "FinalizationRegistry",
    "WeakRef",
    "regexp-unicode-property-escapes",
];

impl Engine for Ibex3Es2024 {
    type Realm = Realm;
    type Unit = Unit;
    fn name(&self) -> &'static str {
        "ibex3-es2024"
    }
    fn profile(&self) -> Profile {
        Profile {
            sloppy: false,
            can_block: false,
            unsupported: ES2024_UNSUPPORTED,
            unsupported_prefixes: &["test/intl402/", "test/annexB/"],
            refused_calls: &["eval", "Function"],
        }
    }
    fn compile(&self, program: &Program<'_>) -> Result<Unit, Refused> {
        let mut unit = compile_with(program, ibex_compile)?;
        unit.lockdown = false;
        Ok(unit)
    }
    fn instantiate(&self, unit: Unit, limits: Limits) -> Result<Realm, Failure> {
        Ibex3.instantiate(unit, limits)
    }
    fn called(&self, realm: &Realm) -> Option<Called> {
        Ibex3.called(realm)
    }
    fn thrown(&self, thrown: &Thrown, realm: Option<&mut Realm>) -> (Option<String>, String) {
        Ibex3.thrown(thrown, realm)
    }
}

/// One `ibex3` VM under the runner's limits, with what the program printed.
pub struct Realm {
    vm: Result<Vm, String>,
    unit: Option<Unit>,
    /// A module's evaluation, held across the run until its jobs drain.
    evaluation: Option<HostRoot>,
    printed: Rc<RefCell<String>>,
    /// The last refused builtin the program entered, by any callee.
    called: Rc<Cell<Option<Called>>>,
    retired: bool,
}

/// Watches every native entry for the builtins the realm refuses (`eval`
/// and the `Function` constructor, which every dynamic function
/// constructor is). A call is seen whatever reaches it: a member callee,
/// `new`, `Reflect`, `call` or `apply`, including one a test catches.
struct Refusals {
    called: Rc<Cell<Option<Called>>>,
    printed: Rc<RefCell<String>>,
}

impl ProfilerSink for Refusals {
    fn on_js_boundary(&mut self, _: &Vm, _: JsBoundaryKind, _: Instant, _: u64) {}
    fn on_native_enter(&mut self, _: &Vm, callee: NativeCallee, _: Instant, _: u64) {
        let name = match callee.builtin_id {
            BuiltinId::Eval => "eval",
            BuiltinId::FunctionCtor => "Function",
            _ => return,
        };
        let printed = self.printed.borrow().len();
        self.called.set(Some(Called { name, printed }));
    }
    fn on_native_exit(&mut self, _: &Vm, _: NativeCallee, _: Instant, _: u64) {}
    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
    fn into_any(self: Box<Self>) -> Box<dyn core::any::Any> {
        self
    }
}

impl Realm {
    fn vm(&mut self) -> Result<&mut Vm, Failure> {
        if self.retired {
            return Err(Refusal::new("ibex3.retired", "the realm ended at a limit").into());
        }
        self.vm
            .as_mut()
            .map_err(|e| Refusal::new("ibex3.vm", e.clone()).into())
    }

    fn run_bytes(&mut self, bytes: Vec<u8>) -> Result<ibex_value::Value, Failure> {
        let vm = self.vm()?;
        let result = vm.run_module(bytes);
        result.map_err(|e| self.failure(e))
    }

    /// The host object, the lockdown the carrier applies, the harness and
    /// the program; a module's evaluation is held for [`Realm::settle`].
    fn run(&mut self, unit: Unit) -> Result<(), Failure> {
        self.run_bytes(unit.host)?;
        if unit.lockdown {
            self.vm()?.lockdown_intrinsics();
        }
        if let Some(harness) = unit.harness {
            self.run_bytes(harness)?;
        }
        let value = self.run_bytes(unit.program)?;
        if unit.module {
            let vm = self.vm()?;
            self.evaluation = Some(vm.pin_host_root(value, 0));
        }
        Ok(())
    }

    /// After the jobs drained: a module whose evaluation rejected threw its
    /// reason; one whose evaluation is still pending never finished.
    fn settle(&mut self) -> Result<(), Failure> {
        let Some(root) = self.evaluation.take() else {
            return Ok(());
        };
        let vm = self.vm()?;
        let value = vm.read_host_root(&root);
        vm.unpin_host_root(root);
        let Some(value) = value.filter(|v| ibex_vm::promise::is_promise(vm, *v)) else {
            return Ok(());
        };
        if let Some(reason) = vm.promise_rejection(value) {
            vm.roots.pending_exception = reason;
            let text = vm.format_value_inert(reason);
            return Err(self.failure(VmError::Thrown(text)));
        }
        let probe = pending(vm, value);
        if probe.is_err() {
            self.retired = true;
        }
        if probe? {
            return Err(Refusal::new(
                "ibex3.pending",
                "the module's evaluation did not settle once its jobs drained",
            )
            .into());
        }
        Ok(())
    }

    /// The realm's limit, read from the VM, or `None` while it has none.
    fn limit(&mut self, error: Option<&VmError>) -> Option<Failure> {
        let vm = self.vm.as_ref().ok()?;
        let kind = if vm.memory_exhausted() {
            LimitKind::Heap
        } else if vm.budget_exhausted() {
            LimitKind::Fuel
        } else {
            match error? {
                VmError::OutOfMemory => LimitKind::Heap,
                VmError::BudgetExceeded => LimitKind::Fuel,
                _ => return None,
            }
        };
        self.retired = true;
        Some(Failure::Limit(kind))
    }

    /// A VM error as the door's failure. A thrown value is described from
    /// the VM's pending exception by its constructor's name, as the suite's
    /// harness reads it; a limit, reached before or while it is described,
    /// retires the realm.
    fn failure(&mut self, error: VmError) -> Failure {
        if let Some(limit) = self.limit(Some(&error)) {
            return limit;
        }
        let Ok(vm) = self.vm.as_mut() else {
            return Refusal::new("ibex3.vm", "no VM").into();
        };
        match error {
            VmError::Thrown(text) => {
                // A getter run while describing is not the test's call.
                let recorded = self.called.get();
                let (name, message) = describe(vm, text);
                self.called.set(recorded);
                if let Some(limit) = self.limit(None) {
                    return limit;
                }
                Failure::Thrown(format!("{MARK}{name}{MARK}{message}").into())
            }
            VmError::Verify(detail) => Refusal::new("ibex3.verify", detail).into(),
            other => Refusal::new("ibex3.fault", other.to_string()).into(),
        }
    }
}

/// True while `promise` is pending. A reaction attached to a settled
/// promise queues its job at once and one attached to a pending promise
/// waits, so the probe is a reaction with no handlers, whose job, if
/// queued, is taken back.
fn pending(vm: &mut Vm, promise: ibex_value::Value) -> Result<bool, Failure> {
    let Some(ptr) = promise.as_ptr() else {
        return Ok(false);
    };
    let before = vm.roots.microtasks.len();
    let none = ibex_value::Value::UNDEFINED;
    ibex_vm::promise::perform_promise_then(vm, ptr, none, none, ibex_value::HeapPtr32::NULL)
        .map_err(|_| Failure::Limit(LimitKind::Heap))?;
    let queued = vm.roots.microtasks.len() > before;
    if queued {
        vm.roots.microtasks.pop_back();
    }
    Ok(!queued)
}

/// The pending exception's constructor name (empty unless it has a
/// callable constructor whose `name` is a string) and its message, or the
/// VM's text of it when it is not an object.
fn describe(vm: &mut Vm, text: String) -> (String, String) {
    let e = vm.roots.pending_exception;
    if !e.is_object() {
        return (String::new(), text);
    }
    let saved = vm.push_root(e);
    let atom = |vm: &mut Vm, name: &str| vm.roots.atoms.intern(name);
    let (constructor, name_atom, message_atom) = (
        atom(vm, "constructor"),
        atom(vm, "name"),
        atom(vm, "message"),
    );
    let c = ibex_vm::object::get_prop_by_atom(vm, e, constructor);
    let mut name = String::new();
    if c.is_object() && ibex_vm::proxy::is_callable(vm, c) {
        let n = ibex_vm::object::get_prop_by_atom(vm, c, name_atom);
        if n.is_string() {
            name = vm.format_value(n);
        }
    }
    let m = ibex_vm::object::get_prop_by_atom(vm, vm.root_at(saved), message_atom);
    let message = if m.is_string() {
        vm.format_value(m)
    } else {
        text
    };
    vm.pop_roots(saved);
    (name, message)
}

impl JsRealm for Realm {
    type VerifiedBytecode = Vec<u8>;
    type Snapshot = ();
    fn new(limits: Limits, _: SessionInputs) -> Self {
        let printed = Rc::new(RefCell::new(String::new()));
        let called = Rc::new(Cell::new(None));
        let vm = Vm::new(VmConfig {
            max_heap_bytes: limits.heap_bytes,
            fuel_budget: limits.call_fuel,
            lockdown: false,
            allow_eval: false,
            ..VmConfig::default()
        })
        .map(|mut vm| {
            let sink = printed.clone();
            vm.print_sink = Some(Box::new(move |line: &str| {
                let mut out = sink.borrow_mut();
                out.push_str(line);
                out.push('\n');
            }));
            vm.set_profiler(Some(Box::new(Refusals {
                called: called.clone(),
                printed: printed.clone(),
            })));
            vm
        })
        .map_err(|e| e.to_string());
        Self {
            vm,
            unit: None,
            evaluation: None,
            printed,
            called,
            retired: false,
        }
    }
    fn verify_bytecode(bytes: &[u8]) -> Result<Vec<u8>, Refusal> {
        ibex_bc::verify_module_header(bytes)
            .map_err(|e| Refusal::new("ibex3.verify", e.to_string()))?;
        Ok(bytes.to_vec())
    }
    fn load(&mut self, _: Vec<u8>) -> Result<(), Failure> {
        Err(Refusal::new("ibex3.load", "the realm runs the unit it was made with").into())
    }
    fn start_call(
        &mut self,
        export: &str,
        _: &[Value],
        _: &[Shape],
        _: &Shape,
        _: &mut dyn Host,
    ) -> CallOutcome {
        CallOutcome::Settled(match export {
            "run" => match self.unit.take() {
                None => Err(Refusal::new("ibex3.run", "no program loaded").into()),
                Some(unit) => self.run(unit).map(|()| Value::Unit),
            },
            "printed" => {
                let printed = self.printed.borrow().clone();
                self.vm().map(|_| Value::from(printed))
            }
            other => Err(Refusal::new("ibex3.export", format!("no export {other}")).into()),
        })
    }
    fn deliver(
        &mut self,
        _: Generation,
        _: RequestId,
        _: Completion,
        _: &mut dyn Host,
    ) -> TurnOutcome {
        TurnOutcome {
            failed: Some(Refusal::new("ibex3.deliver", "no host operation is posted").into()),
            ..TurnOutcome::default()
        }
    }
    fn step_task(&mut self, _: &mut dyn Host) -> TurnOutcome {
        let drained = match self.vm() {
            Ok(vm) => vm.drain_microtasks(),
            Err(f) => {
                return TurnOutcome {
                    failed: Some(f),
                    ..TurnOutcome::default()
                }
            }
        };
        let failed = match drained {
            Err(e) => Some(self.failure(e)),
            Ok(()) => self.settle().err(),
        };
        TurnOutcome {
            failed,
            ..TurnOutcome::default()
        }
    }
    fn read_thrown(
        &mut self,
        _: &ThrownHandle,
        _: Option<&str>,
        _: &Shape,
    ) -> Result<Option<Value>, Failure> {
        Ok(None)
    }
    fn thrown_error_class(&mut self, _: &ThrownHandle) -> Result<Option<String>, Refusal> {
        Ok(None)
    }
    fn release_thrown(&mut self, _: &ThrownHandle) -> Result<(), Refusal> {
        Ok(())
    }
    fn share_buffer(&mut self, _: HostBuffer) -> Result<BufferHandle, Failure> {
        Err(Refusal::new("ibex3.buffer", "the test realm shares no buffer").into())
    }
    fn detach(&mut self, _: BufferHandle) -> Result<(), Failure> {
        Err(Refusal::new("ibex3.buffer", "the test realm shares no buffer").into())
    }
    fn snapshot(&self) -> Result<(), Refusal> {
        Err(Refusal::new(
            "ibex3.snapshot",
            "the test realm takes no image",
        ))
    }
    fn fork(_: &()) -> Result<Self, Refusal> {
        Err(Refusal::new(
            "ibex3.snapshot",
            "the test realm takes no image",
        ))
    }
    fn encode_snapshot(_: &()) -> EncodedSnapshot {
        EncodedSnapshot {
            bytes: Vec::new(),
            digest: [0; 32],
        }
    }
    fn restore_in_session(
        &self,
        _: &EncodedSnapshot,
        _: Limits,
        _: Option<SessionInputs>,
    ) -> Result<Self, Refusal> {
        Err(Refusal::new(
            "ibex3.snapshot",
            "the test realm takes no image",
        ))
    }
    fn from_checkpoint(_: &EncodedSnapshot, _: Limits) -> Result<Self, Refusal> {
        Err(Refusal::new(
            "ibex3.snapshot",
            "the test realm takes no image",
        ))
    }
    fn from_launch_snapshot(
        _: &EncodedSnapshot,
        _: Limits,
        _: SessionInputs,
    ) -> Result<Self, Refusal> {
        Err(Refusal::new(
            "ibex3.snapshot",
            "the test realm takes no image",
        ))
    }
    fn charged_bytes(&self) -> usize {
        0
    }
    fn fuel_spent(&self) -> u64 {
        self.vm.as_ref().map_or(0, Vm::fuel_spent)
    }
    fn generation(&self) -> Generation {
        Generation(0)
    }
    fn is_retired(&self) -> bool {
        self.retired
    }
}
