//! The replay side of the SDK matrix (LLP 1208 D5 Bars 1 and 5): the pinned matrix, the
//! fixture's module graph, the turn host that answers each request from node's recorded
//! trace, and one call's verdict.
use exact_js_api::{CompiledModule, EngineConfig, RuntimeFault};
use exact_js_ibex::{IbexEngine, TurnCall, TurnHost};
use exact_plan::Value;
use serde::Deserialize;
use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const PLATFORM: &str = include_str!("platform.mjs");
/// The units the recording host can give a fixture (`trace.mjs`'s `PLATFORM`).
const PLATFORM_UNITS: [&str; 6] = [
    "Console",
    "Fetch",
    "Url",
    "TextEncoding",
    "Timers",
    "WebSocket",
];
/// The export the carrier pumps between microtask drains.
pub const PUMP: &str = "pump";
/// The top level of a fresh-evaluation reference: a clock read makes the engine evaluate the
/// module for every call instead of keeping a template.
pub const FRESH: &str = "if (Date.now() !== 0) throw new Error(\"the clock is not the epoch\");";
/// The export that runs the fixture's operation and answers its JSON text.
pub const RUN: &str = "runFixture";

#[derive(Clone, Debug, Deserialize)]
pub struct Matrix {
    pub bundle: Vec<Fixture>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Fixture {
    pub name: String,
    pub sha256: String,
    pub answer: String,
    pub operation: String,
    #[serde(default)]
    pub host_replies: Vec<String>,
}

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn matrix() -> Matrix {
    let path = repo_root().join("js/ibex/sdk-matrix/matrix.toml");
    let text = std::fs::read_to_string(&path).expect("js/ibex/sdk-matrix/matrix.toml reads");
    toml::from_str(&text).expect("the matrix parses")
}

/// The platform units the recording host linked for `name`: the ledger row's units that are
/// platform units, or every platform unit when the row lists none (`trace.mjs`'s `record`).
pub fn platform_units(name: &str) -> Vec<String> {
    let path = repo_root().join("js/ibex/sdk-matrix/ledger.tsv");
    let text = std::fs::read_to_string(path).expect("the SDK ledger reads");
    let units = text
        .lines()
        .map(|line| line.split('\t').collect::<Vec<_>>())
        .find(|row| row.first() == Some(&name))
        .and_then(|row| row.get(2).copied())
        .filter(|units| !units.is_empty());
    match units {
        Some(units) => units
            .split(',')
            .filter(|unit| PLATFORM_UNITS.contains(unit))
            .map(str::to_string)
            .collect(),
        None => PLATFORM_UNITS.iter().map(|unit| unit.to_string()).collect(),
    }
}

/// The trace node wrote for `name`, one request per line.
pub fn trace(name: &str) -> Vec<Json> {
    let path = repo_root().join(format!("js/ibex/sdk-matrix/traces/{name}.jsonl"));
    let text = std::fs::read_to_string(path).expect("the fixture's trace reads");
    text.lines()
        .map(|line| serde_json::from_str(line).expect("a trace line parses"))
        .collect()
}

/// Refuses a bundle whose SHA-256 is not the matrix's.
pub fn verify_bundle(fixture: &Fixture, source: &[u8]) -> Result<(), String> {
    let digest: String = Sha256::digest(source)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if digest == fixture.sha256 {
        Ok(())
    } else {
        Err(format!(
            "{}: bundle SHA-256 {digest} is not the matrix's {}; rebuild with bun bundle.mjs",
            fixture.name, fixture.sha256
        ))
    }
}

/// The fixture's entry module, as `trace.mjs`'s wrapper: the platform first, then the bundle.
/// `top_level` runs at the entry's top level (a fresh-evaluation reference reads the clock).
pub fn entry_source(operation: &str, top_level: &str) -> String {
    format!(
        "export {{ {PUMP} }} from \"./platform.mjs\";\n\
         import * as sdk from \"./bundle.mjs\";\n\
         {top_level}\n\
         async function fixtureOperation() {{ {operation} }}\n\
         export async function {RUN}() {{ return JSON.stringify(await fixtureOperation()); }}\n"
    )
}

pub fn platform_source(units: &[String]) -> String {
    let units = serde_json::to_string(units).expect("units serialize");
    format!("const UNITS = {units};\n{PLATFORM}")
}

/// Compile the fixture's graph with `exact-js-ibex-compile`.
pub fn compile(
    bundle: &str,
    operation: &str,
    units: &[String],
    top_level: &str,
) -> Result<CompiledModule, RuntimeFault> {
    let entry = entry_source(operation, top_level);
    let platform = platform_source(units);
    let bell = "export { silence } from \"./platform.mjs\";";
    exact_js_ibex_compile::compile_module_graph(
        "fixture.mjs",
        &[
            ("fixture.mjs", entry.as_str()),
            ("./platform.mjs", platform.as_str()),
            ("./bundle.mjs", bundle),
            ("@fixture/bell", bell),
        ],
    )
    .map(|module| module.with_grants(exact_js_api::StatelessGrants::BOTH))
}

/// The hardened profile: intrinsics locked down, `eval` and `Function` refused, the clock at
/// the Unix epoch, and a turn host whose calls draw the zero-seeded stream.
pub fn hardened_config() -> EngineConfig {
    EngineConfig {
        disable_eval: true,
        freeze_intrinsics: true,
        runaway_timeout_ms: 0,
        memory_limit_bytes: 256 << 20,
        ..EngineConfig::default()
    }
}

/// The realm node recorded in: no web-event globals, since `trace.mjs`'s recording context
/// links only the platform units, and none of them is `AbortController` or `EventTarget`.
pub fn hardened_engine() -> IbexEngine {
    IbexEngine::new(hardened_config())
        .expect("the engine opens")
        .with_fixed_now_ms(0)
        .with_turn_host()
        .without_web_events()
}

/// Answers each request with the next line of node's trace, compared field by field.
pub struct ReplayHost {
    trace: Vec<Json>,
    next: usize,
    /// The replies given, as `{op, ...reply}`, to compare with the matrix's `host_replies`.
    pub replies: Vec<Json>,
    pub mismatch: Option<String>,
}

impl ReplayHost {
    pub fn new(trace: Vec<Json>) -> Self {
        Self {
            trace,
            next: 0,
            replies: Vec::new(),
            mismatch: None,
        }
    }

    /// The first divergence from the trace, including lines the call never reached.
    pub fn verdict(&self) -> Result<(), String> {
        if let Some(mismatch) = &self.mismatch {
            return Err(mismatch.clone());
        }
        if self.next != self.trace.len() {
            return Err(format!(
                "trace line {} was never requested: {}",
                self.next + 1,
                self.trace[self.next]
            ));
        }
        Ok(())
    }
}

impl TurnHost for ReplayHost {
    fn request(&mut self, op: &str, text: &str) -> Result<String, String> {
        let refuse = |host: &mut Self, message: String| {
            host.mismatch.get_or_insert(message.clone());
            Err(message)
        };
        let request: Json = match serde_json::from_str(text) {
            Ok(request) => request,
            Err(error) => return refuse(self, format!("{op}: request is not JSON: {error}")),
        };
        let Some(line) = self.trace.get(self.next).cloned() else {
            return refuse(self, format!("request past the trace's end: {text}"));
        };
        let mut expected = line.clone();
        let reply = expected
            .as_object_mut()
            .and_then(|line| line.remove("reply"));
        if expected != request || request["op"] != op {
            let line_number = self.next + 1;
            let field = first_difference(&expected, &request);
            return refuse(
                self,
                format!("trace line {line_number}: {field}; expected {expected}, sent {request}"),
            );
        }
        self.next += 1;
        let Some(reply) = reply else {
            return Ok("{}".into());
        };
        let mut given = serde_json::Map::new();
        given.insert("op".into(), Json::String(op.into()));
        if let Some(fields) = reply.as_object() {
            given.extend(fields.clone());
        }
        self.replies.push(Json::Object(given));
        Ok(reply.to_string())
    }
}

/// The first field, in key order, whose value node's trace line and the request differ in.
fn first_difference(expected: &Json, sent: &Json) -> String {
    let shown = |value: Option<&Json>| value.map_or("absent".to_string(), Json::to_string);
    let (Some(expected), Some(sent)) = (expected.as_object(), sent.as_object()) else {
        return "the request is not an object".into();
    };
    let mut keys: Vec<&String> = expected.keys().chain(sent.keys()).collect();
    keys.sort();
    keys.into_iter()
        .find(|key| expected.get(*key) != sent.get(*key))
        .map_or("no field differs".into(), |key| {
            format!(
                "field `{key}`: node sent {}, this run sent {}",
                shown(expected.get(key)),
                shown(sent.get(key))
            )
        })
}

/// The matrix's `host_replies`, as `{op, ...reply}` values.
pub fn matrix_replies(fixture: &Fixture) -> Vec<Json> {
    fixture
        .host_replies
        .iter()
        .map(|line| serde_json::from_str(line).expect("a matrix reply parses"))
        .collect()
}

/// One call's result: the answer text, the host's verdict, and what the call cost.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub answer: Result<String, String>,
    pub host: Result<(), String>,
    pub replies_match: bool,
    pub console: Vec<String>,
    pub entropy_draws: u64,
    pub pumps: u64,
    pub fuel: u64,
    pub charged_bytes: usize,
    pub used_template: bool,
    pub wall: Duration,
}

impl Run {
    /// Everything a call shows its caller: answer, host effects, console and entropy.
    pub fn effects(&self) -> (&Result<String, String>, &Result<(), String>, &[String], u64) {
        (&self.answer, &self.host, &self.console, self.entropy_draws)
    }

    /// Whether the call answered the matrix's answer with node's trace and replies.
    pub fn passes(&self, fixture: &Fixture) -> Result<(), String> {
        match &self.answer {
            Ok(answer) if *answer == fixture.answer => {}
            Ok(answer) => return Err(format!("answer {answer} is not {}", fixture.answer)),
            Err(fault) => return Err(fault.clone()),
        }
        self.host.clone()?;
        if !self.replies_match {
            return Err("the replies given are not the matrix's host_replies".into());
        }
        if !self.console.is_empty() {
            return Err(format!(
                "console lines node did not write: {:?}",
                self.console
            ));
        }
        Ok(())
    }
}

/// Run the fixture once on `engine` with a fresh replay host of `trace`.
pub fn run(
    engine: &mut IbexEngine,
    module: &CompiledModule,
    fixture: &Fixture,
    trace: Vec<Json>,
) -> Run {
    let host = Rc::new(RefCell::new(ReplayHost::new(trace)));
    run_with_host(engine, module, fixture, host)
}

/// Run the fixture once on `engine`, answering from `host`.
pub fn run_with_host(
    engine: &mut IbexEngine,
    module: &CompiledModule,
    fixture: &Fixture,
    host: Rc<RefCell<ReplayHost>>,
) -> Run {
    let turn = TurnCall {
        host: host.clone(),
        pump: PUMP.into(),
        entropy_seed: Some(0),
    };
    let started = Instant::now();
    let outcome = engine.call_with_turn_host(module, RUN, &[], None, &turn);
    let wall = started.elapsed();
    let host = host.borrow();
    let (answer, console, entropy_draws) = match outcome {
        Ok(outcome) => {
            let answer = match Value::from_bytes(&outcome.value_bytes) {
                Ok(value) if value.is_str() => Ok(value.text().to_string()),
                _ => Err("the operation answered a value that is not JSON text".to_string()),
            };
            (answer, outcome.console_lines, outcome.entropy_draws)
        }
        Err(fault) => (Err(fault.to_string()), Vec::new(), 0),
    };
    Run {
        answer,
        host: host.verdict(),
        replies_match: host.replies == matrix_replies(fixture),
        console,
        entropy_draws,
        pumps: engine.last_pumps(),
        fuel: engine.last_fuel_spent(),
        charged_bytes: engine.last_charged_bytes(),
        used_template: engine.last_used_template(),
        wall,
    }
}
