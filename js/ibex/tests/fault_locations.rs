//! LLP 1208 D5 Bar 6: a guest error that ends a call reaches the host with the authored
//! location of each frame it was thrown through. `RuntimeFault::RuntimeError`'s text is the
//! thrown value's, then one `    at name (file:line:col)` line per frame, innermost first,
//! from the frames the VM recorded at the throw (never the guest's own `stack`), at the file
//! each function was authored in and through the module's source map when it has one.
use exact_js_api::{
    BytecodeFormat, CompiledModule, EngineConfig, JsEngine, RuntimeFault, StatelessGrants,
};
use exact_js_ibex::IbexEngine;
use exact_js_ibex_compile::{compile_module, compile_module_graph};
use exact_plan::Value as PlanValue;
use ibex_bc::{verify_module_header, IBC_FLAG_DEBUG_FUNC_FILE, IBC_FLAG_HAS_DEBUG};
use ibex_compile::{compile_module_with_exports, CompileOptions};

const LOGIC: &str = r#"function innerBoom(label: string): never {
    throw new Error("boom:" + label);
}
function middleStep(x: string): string {
    return innerBoom(x);
}
export function run(x: string): string {
    return middleStep(x);
}
export async function later(): Promise<number> {
    await null;
    const e = new TypeError("forged");
    (e as any).stack = "TypeError: forged\n    at nowhere (elsewhere.ts:99:1)";
    throw e;
}
"#;

const RUN_FRAMES: [&str; 3] = [
    "innerBoom (app/logic.ts:2:5)",
    "middleStep (app/logic.ts:5:12)",
    "run (app/logic.ts:8:12)",
];

fn fault(engine: &mut IbexEngine, module: &CompiledModule, export: &str) -> String {
    match engine.call_stateless(module, export, &[PlanValue::str("disk")], None) {
        Err(RuntimeFault::RuntimeError { detail, .. }) => detail,
        other => panic!("{export}: {other:?}"),
    }
}

/// Refuses a fault whose text is not `message` followed by exactly `frames`.
fn check_locations(detail: &str, message: &str, frames: &[&str]) -> Result<(), String> {
    let mut lines = detail.split('\n');
    if lines.next() != Some(message) {
        return Err(format!("{detail:?} does not begin with {message:?}"));
    }
    let mut named = Vec::new();
    for line in lines {
        let Some(frame) = line.strip_prefix("    at ") else {
            return Err(format!("line {line:?} is not a frame"));
        };
        named.push(frame);
    }
    if named != frames {
        return Err(format!("frames {named:?} are not {frames:?}"));
    }
    Ok(())
}

/// Each frame of an uncaught error names its function and authored `file:line:col`, alike on
/// a template reset and on fresh evaluation (a module whose top level reads the clock).
#[test]
fn an_uncaught_error_names_each_authored_frame() {
    let module = compile_module("app/logic.ts", LOGIC).unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    for call in 0..2 {
        let detail = fault(&mut engine, &module, "run");
        assert_eq!(
            check_locations(&detail, "Error: boom:disk", &RUN_FRAMES),
            Ok(()),
            "call {call}"
        );
        assert!(engine.last_used_template(), "call {call}");
    }
    let fresh_source = format!("if (Date.now() < 0) throw new Error(\"clock\");\n{LOGIC}");
    let fresh = compile_module("app/logic.ts", &fresh_source)
        .unwrap()
        .with_grants(StatelessGrants::CLOCK);
    let detail = fault(&mut engine, &fresh, "run");
    assert!(!engine.last_used_template());
    // One line was added above the authored text.
    let moved = [
        "innerBoom (app/logic.ts:3:5)",
        "middleStep (app/logic.ts:6:12)",
        "run (app/logic.ts:9:12)",
    ];
    assert_eq!(check_locations(&detail, "Error: boom:disk", &moved), Ok(()));
}

/// The frames are the VM's: a guest that rewrites its error's `stack` does not move them,
/// and a rejection after an `await` names the throw.
#[test]
fn the_vm_frames_not_the_guest_stack_name_the_location() {
    let module = compile_module("app/logic.ts", LOGIC).unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let detail = fault(&mut engine, &module, "later");
    assert!(!detail.contains("elsewhere.ts"), "{detail}");
    assert_eq!(
        check_locations(
            &detail,
            "TypeError: forged",
            &["later (app/logic.ts:14:5)", "<async_step> (app/logic.ts)"],
        ),
        Ok(())
    );
}

/// In a module compiled from a graph each frame names the module its function came from.
#[test]
fn a_graph_frame_names_the_module_it_was_authored_in() {
    let module = compile_module_graph(
        "entry.mjs",
        &[
            (
                "entry.mjs",
                "import { boom } from \"./lib/boom.mjs\";\nexport function run() {\n  return boom();\n}\n",
            ),
            ("./lib/boom.mjs", "export function boom() {\n  null.x;\n}\n"),
        ],
    )
    .unwrap();
    let detail = fault(
        &mut IbexEngine::new(EngineConfig::default()).unwrap(),
        &module,
        "run",
    );
    assert_eq!(
        check_locations(
            &detail,
            "TypeError: Cannot read properties of null or undefined",
            &["boom (./lib/boom.mjs:2:3)", "run (entry.mjs:3:10)"],
        ),
        Ok(())
    );
}

/// A bundle compiled with its source map names the original file, line and column.
#[test]
fn a_source_mapped_bundle_names_the_original_location() {
    let bundle =
        "function innerFail(){throw new Error(\"mapped\");}export function run(){innerFail();}";
    // One segment: generated column 0 maps to source 0, line 42, column 5 (zero-based 41, 4).
    let map = r#"{"version":3,"sources":["src/handler.ts"],"names":[],"mappings":"AAyCI"}"#;
    let options = CompileOptions {
        filename: "dist/bundle.js".into(),
        return_module_namespace: true,
        source_map: Some(map.into()),
        ..CompileOptions::default()
    };
    let module = CompiledModule {
        name: options.filename.clone(),
        format: BytecodeFormat::Ibex,
        bytes: compile_module_with_exports(bundle, &options)
            .unwrap()
            .into(),
    };
    let detail = fault(
        &mut IbexEngine::new(EngineConfig::default()).unwrap(),
        &module,
        "run",
    );
    assert_eq!(
        check_locations(
            &detail,
            "Error: mapped",
            &[
                "innerFail (src/handler.ts:42:5)",
                "run (src/handler.ts:42:5)"
            ],
        ),
        Ok(())
    );
}

/// Seed: the same module with its line table removed (the debug section cut and its flags
/// cleared) still runs, and the check refuses its fault for the locations it lost.
#[test]
fn a_module_without_its_line_table_is_refused_by_the_location_check() {
    let mut bytes = compile_module("app/logic.ts", LOGIC)
        .unwrap()
        .bytes
        .to_vec();
    let debug = verify_module_header(&bytes)
        .unwrap()
        .debug_section_off()
        .expect("the module has a debug section");
    bytes.truncate(debug);
    let flags =
        u16::from_le_bytes([bytes[6], bytes[7]]) & !(IBC_FLAG_HAS_DEBUG | IBC_FLAG_DEBUG_FUNC_FILE);
    bytes[6..8].copy_from_slice(&flags.to_le_bytes());
    let stripped = CompiledModule {
        name: "app/logic.ts".into(),
        format: BytecodeFormat::Ibex,
        bytes: bytes.into(),
    };
    let detail = fault(
        &mut IbexEngine::new(EngineConfig::default()).unwrap(),
        &stripped,
        "run",
    );
    let refused = check_locations(&detail, "Error: boom:disk", &RUN_FRAMES)
        .expect_err("a fault without locations is refused");
    assert_eq!(
        refused,
        format!(
            "frames {:?} are not {RUN_FRAMES:?}",
            ["innerBoom", "middleStep", "run"]
        )
    );
}

/// Seed: the graph's module with each function's own file cleared from its debug index
/// names the entry file for every frame, and the check refuses it.
#[test]
fn a_graph_frame_naming_the_entry_file_is_refused_by_the_location_check() {
    let mut bytes = compile_module_graph(
        "entry.mjs",
        &[
            (
                "entry.mjs",
                "import { boom } from \"./lib/boom.mjs\";\nexport function run() {\n  return boom();\n}\n",
            ),
            ("./lib/boom.mjs", "export function boom() {\n  null.x;\n}\n"),
        ],
    )
    .unwrap()
    .bytes
    .to_vec();
    let word = |bytes: &[u8], at: usize| {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
    };
    let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
    assert_eq!(flags & IBC_FLAG_DEBUG_FUNC_FILE, IBC_FLAG_DEBUG_FUNC_FILE);
    let functions = word(&bytes, 8);
    let debug = verify_module_header(&bytes)
        .unwrap()
        .debug_section_off()
        .unwrap();
    // The debug section is a source string id, the line stream's length (its top bit for
    // four-byte offsets), one offset into the stream per function and one past the last when
    // the stream is not empty, then a word per function: its source file + 1, where 0 falls
    // back to the module's file.
    let stream = word(&bytes, debug + 4) as u32;
    let stride = if stream & (1 << 31) != 0 { 4 } else { 2 };
    let offsets = if stream & !(1 << 31) == 0 {
        0
    } else {
        (functions + 1) * stride
    };
    let files = debug + 8 + offsets;
    for function in 0..functions {
        let at = files + function * 4;
        bytes[at..at + 4].copy_from_slice(&0u32.to_le_bytes());
    }
    let module = CompiledModule {
        name: "entry.mjs".into(),
        format: BytecodeFormat::Ibex,
        bytes: bytes.into(),
    };
    let detail = fault(
        &mut IbexEngine::new(EngineConfig::default()).unwrap(),
        &module,
        "run",
    );
    let refused = check_locations(
        &detail,
        "TypeError: Cannot read properties of null or undefined",
        &["boom (./lib/boom.mjs:2:3)", "run (entry.mjs:3:10)"],
    )
    .expect_err("a frame naming the entry file is refused");
    assert!(
        refused.starts_with(r#"frames ["boom (entry.mjs:2:3)", "run (entry.mjs:3:10)"]"#),
        "{refused}"
    );
}

/// Seed: a frame line without its `    at ` prefix is refused by the location check.
#[test]
fn a_frame_line_without_its_prefix_is_refused_by_the_location_check() {
    let detail = "Error: boom:disk\n    at innerBoom (app/logic.ts:2:5)\nmiddleStep (app/logic.ts:5:12)\n    at run (app/logic.ts:8:12)";
    assert_eq!(
        check_locations(detail, "Error: boom:disk", &RUN_FRAMES),
        Err(r#"line "middleStep (app/logic.ts:5:12)" is not a frame"#.to_owned())
    );
}

const FORGED: &str = r#"let touched = false;
export function forgedLine(): string {
    throw new Error("boom\n    at forged (fake.ts:1:1)\r\u2028x");
}
export function getterStack(): string {
    const e = new Error("getter");
    Object.defineProperty(e, "stack", {
        get() {
            touched = true;
            return "Error: getter\n    at forged (fake.ts:1:1)";
        },
    });
    (e as any).toString = () => "Error: getter " + (touched ? "ran" : "untouched");
    throw e;
}
export function getterRead(): string {
    const e = new Error("getter");
    Object.defineProperty(e, "stack", {
        get() {
            touched = true;
            return "forged";
        },
    });
    (e as any).toString = () => "Error: getter " + (touched ? "ran" : "untouched");
    void e.stack;
    throw e;
}
"#;

/// A message that holds line breaks stays on the fault's first line, its breaks escaped, so
/// the first `\n    at ` line is the VM's throw site and never text the guest wrote.
#[test]
fn a_multiline_message_cannot_forge_a_frame() {
    let module = compile_module("app/forged.ts", FORGED).unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let detail = fault(&mut engine, &module, "forgedLine");
    let message = r"Error: boom\n    at forged (fake.ts:1:1)\r\u{2028}x";
    assert_eq!(
        check_locations(&detail, message, &["forgedLine (app/forged.ts:3:5)"]),
        Ok(())
    );
    let (prefix, first_frame) = detail.split_once("\n    at ").unwrap();
    assert!(prefix.contains("forged (fake.ts:1:1)"), "{detail}");
    assert!(
        first_frame.starts_with("forgedLine (app/forged.ts:3:5)"),
        "{detail}"
    );
}

/// The fault never reads `stack` through a getter: the getter that would record it ran and
/// return forged frames is not called, and its text appears nowhere.
#[test]
fn a_stack_getter_is_never_invoked() {
    let module = compile_module("app/forged.ts", FORGED).unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let detail = fault(&mut engine, &module, "getterStack");
    assert!(!detail.contains("fake.ts"), "{detail}");
    assert_eq!(
        check_locations(
            &detail,
            "Error: getter untouched",
            &["getterStack (app/forged.ts:14:5)"]
        ),
        Ok(())
    );
    // Seed: the guest reads its own `stack` before the throw, and the check refuses the
    // fault for the getter having run.
    let detail = fault(&mut engine, &module, "getterRead");
    assert!(
        check_locations(
            &detail,
            "Error: getter untouched",
            &["getterRead (app/forged.ts:26:5)"]
        )
        .expect_err("a getter that ran is refused")
        .contains("Error: getter ran"),
        "{detail}"
    );
}

const INIT_THROW: &str = r#"export function run(x: string): string {
    return x;
}
function initBoom(): void {
    throw new Error("init");
}
initBoom();
"#;

/// The frames the pinned VM records for a throw out of module evaluation: the module
/// graph's evaluation steps, where the value was caught and thrown on.
const INIT_FRAMES: [&str; 2] = [
    "<mod_run_dep> (app/init.ts)",
    "<ibex-module-graph> (app/init.ts)",
];

/// A module whose evaluation throws names the frames the VM recorded, alike when the template
/// probe evaluates it and on fresh evaluation (a module whose top level reads the clock).
#[test]
fn a_throw_during_module_evaluation_names_its_frames() {
    let module = compile_module("app/init.ts", INIT_THROW).unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let probed = fault(&mut engine, &module, "run");
    assert_eq!(
        check_locations(&probed, "Error: init", &INIT_FRAMES),
        Ok(())
    );
    let fresh_source = format!("if (Date.now() < 0) throw new Error(\"clock\");\n{INIT_THROW}");
    let fresh = compile_module("app/init.ts", &fresh_source)
        .unwrap()
        .with_grants(StatelessGrants::CLOCK);
    let detail = fault(&mut engine, &fresh, "run");
    assert!(!engine.last_used_template());
    assert_eq!(
        check_locations(&detail, "Error: init", &INIT_FRAMES),
        Ok(())
    );
    // Seed: the text alone, as a fault without the module's frames would carry it, is refused.
    assert_eq!(
        check_locations("Error: init", "Error: init", &INIT_FRAMES),
        Err(format!("frames [] are not {INIT_FRAMES:?}"))
    );
}
