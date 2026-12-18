//! `exact`, the one command, generated from its operation table
//! (LLP 1172.025 A4, LLP 1172.010 E17).
//!
//! `tables/operations.toml` declares every verb. build.rs generates
//! [`table`] from it: the rows the parser reads and the handler each row
//! names. Help, schemas and the reference page are rendered from those rows.
//! Every command returns one [`exact_op::Envelope`].

pub mod build_why;
pub mod help;
pub mod parse;
pub mod render;
pub mod schema;
pub mod spec;

mod ops;

/// The rows of `tables/operations.toml`, generated at build.
pub mod table {
    use crate::spec::{
        ArgKind, ArgSpec, Budget, Cancellation, FlagSpec, OpSpec, Progress, SideEffect, TargetSpec,
    };
    include!(concat!(env!("OUT_DIR"), "/table.rs"));
}

use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::time::Instant;

use exact_diag::{ids, Applicability, Diagnostic, Fix};
use exact_op::{Envelope, Outcome, Receipt};
use serde_json::Value;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(unix)]
pub const APP_BUILDER: exact_session::cli::AppBuilder = exact_session::cli::AppBuilder {
    typescript: |app, declarations, expected| {
        use exact_js_ts_build::{app_bytecode, BuildMode};
        app_bytecode(
            app,
            declarations,
            expected,
            BuildMode::Development {
                skip_typecheck: false,
            },
        )
    },
    rust: rust_answers,
};

#[cfg(unix)]
fn rust_answers(
    app: &Path,
    plan: &exact_plan::Plan,
) -> Result<Option<exact_session::cli::RustAnswers>, String> {
    use exact_static_web::rust_snapshot;
    let Some(package) = rust_snapshot::fixed_package(app).map_err(|e| e.detail)? else {
        return Ok(None);
    };
    let baked = rust_snapshot::queries(app, &package, plan).map_err(|e| match e.id.as_str() {
        "web.rust-bake-tool" => format!("{}. Build exact-web-bake beside exact.", e.detail),
        "rust.snapshot" => format!(
            "{}. Prepare rust/answers.json with exact-web-bake snapshot APP.",
            e.detail
        ),
        _ => format!("Rust module {package}: {}", e.detail),
    })?;
    let sources: std::collections::BTreeSet<_> = exact_core_plan::app_source_names(plan).collect();
    let mut answers = exact_session::cli::RustAnswers::new();
    for row in &baked.resources {
        let name = baked.str(row.source);
        if !sources.contains(name) {
            continue;
        }
        if row.initial.len == 0 || row.initial_args.len == 0 {
            return Err(format!(
                "Rust module {package} supplied no fixed answer for {name}"
            ));
        }
        let key = (name.to_owned(), baked.bytes(row.initial_args).to_vec());
        answers.insert(key, baked.bytes(row.initial).to_vec());
    }
    Ok(Some(answers))
}

pub fn grammar() -> parse::Grammar {
    parse::Grammar {
        ops: table::OPERATIONS,
        hosts: table::HOSTS,
        global_flags: table::GLOBAL_FLAGS,
    }
}

/// The row for a verb.
pub fn operation(verb: &str) -> Option<&'static spec::OpSpec> {
    table::OPERATIONS.iter().find(|o| o.verb == verb)
}

fn receipt(argv: Vec<String>, input: Value, started: Instant) -> Receipt {
    Receipt {
        tool: "exact".to_string(),
        version: VERSION.to_string(),
        argv,
        input,
        elapsed_ms: started.elapsed().as_millis() as u64,
    }
}

/// Runs a command line (the arguments after `exact`), reading relative paths
/// from `cwd`.
pub fn run(args: &[String], cwd: &Path) -> Envelope {
    let started = Instant::now();
    match parse::parse(&grammar(), args, cwd) {
        Ok((op, request)) => {
            let outcome = (op.handler)(&request);
            let receipt = receipt(request.argv.clone(), request.input(), started);
            let env = Envelope::new(Some(op.verb), outcome, receipt, request.flag("strict"));
            ops::feedback::record_cli_exit(cwd, op.verb, request.host, &env);
            env
        }
        Err(findings) => {
            let verb = args
                .iter()
                .find(|a| !a.starts_with('-'))
                .and_then(|w| operation(w))
                .map(|o| o.verb);
            let argv = parse::CommandLine::new(args).argv;
            let strict = args.iter().any(|a| a == "--strict");
            Envelope::new(
                verb,
                Outcome::refused(findings),
                receipt(argv, Value::Null, started),
                strict,
            )
        }
    }
}

/// A source location fit to print: a path inside the workspace as it is, and
/// any other only from its crate's directory on, so that no build machine's
/// directories appear in output.
pub fn public_location(file: &str) -> String {
    let path = Path::new(file);
    if !path.has_root() {
        return file.replace(std::path::MAIN_SEPARATOR, "/");
    }
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    match parts.iter().rposition(|p| p == "src") {
        Some(at) if at >= 1 => parts[at - 1..].join("/"),
        _ => parts.last().cloned().unwrap_or_default(),
    }
}

/// The record of a panic in exact; `location` is `file:line:column`.
pub fn internal(payload: &str, location: Option<&str>) -> Diagnostic {
    let mut d = Diagnostic::new(ids::CLI_INTERNAL, format!("exact panicked: {payload}"))
        .lost("The command did not finish.")
        .fix(Fix::command(
            "Report this defect with the command and this output",
            Applicability::None,
            ["exact", "version", "--json"],
        ));
    if let Some(at) = location {
        d = d.actual(format!("a panic at {at}"));
    }
    d
}

/// The record of the panic a panic hook is given.
pub fn panic_record(info: &std::panic::PanicHookInfo) -> Diagnostic {
    let payload = info
        .payload()
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic without a message".to_string());
    let at = info
        .location()
        .map(|l| format!("{}:{}:{}", public_location(l.file()), l.line(), l.column()));
    internal(&payload, at.as_deref())
}

/// The record emitted when code signing is requested on a host without Apple codesign.
pub fn build_signing_unavailable(host: &str) -> Diagnostic {
    ops::release::signing_unavailable(host)
}

/// The record of output exact could not print: `stream` is stdout or
/// stderr, `error` what writing to it returned.
pub fn output_failed(stream: &str, error: &str) -> Diagnostic {
    Diagnostic::new(
        ids::CLI_OUTPUT_FAILED,
        format!("exact could not print its result on {stream}"),
    )
    .lost("The result was not printed whole; the command itself ran.")
    .expected(format!("{stream} to accept the result"))
    .actual(error.to_string())
    .fix(Fix::command(
        "Free the space, or send the output elsewhere, then run the command again",
        Applicability::None,
        ["exact", "help"],
    ))
}

/// Arguments the OS gave, as text: each that is not UTF-8 is refused by
/// name, since every verb reads its words as text.
fn decode(args: &[OsString]) -> Result<Vec<String>, Vec<Diagnostic>> {
    let lossy: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let line = parse::CommandLine::new(&lossy);
    let refusals: Vec<Diagnostic> = args
        .iter()
        .enumerate()
        .filter(|(_, a)| a.to_str().is_none())
        .map(|(i, _)| {
            parse::refusal(
                ids::CLI_ARGUMENT_ENCODING,
                format!("argument {} is not UTF-8", i + 1),
                line.token(i + 1),
            )
            .expected("UTF-8 text")
            .actual(format!(
                "`{}`, each byte that is not UTF-8 shown as U+FFFD",
                lossy[i]
            ))
            .fix(Fix::command(
                "Give it in UTF-8, such as through a symbolic link with a UTF-8 name",
                Applicability::None,
                ["exact", "help"],
            ))
        })
        .collect();
    if refusals.is_empty() {
        Ok(lossy)
    } else {
        Err(refusals)
    }
}

/// [`run`], for arguments as the OS gives them.
pub fn run_os(args: &[OsString], cwd: &Path) -> Envelope {
    let started = Instant::now();
    match decode(args) {
        Ok(args) => run(&args, cwd),
        Err(findings) => {
            let lossy: Vec<String> = args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            let argv = parse::CommandLine::new(&lossy).argv;
            let strict = lossy.iter().any(|a| a == "--strict");
            Envelope::new(
                None,
                Outcome::refused(findings),
                receipt(argv, Value::Null, started),
                strict,
            )
        }
    }
}

/// Prints an envelope (as JSON under `--json`; for a terminal on `out` when
/// it passes and `err` when not) and returns the process's exit code. A
/// reader that has gone away (`exact help | head`) is not a failure of the
/// command; any other failure to print is an environment error, whose record
/// goes to `err`.
pub fn emit(envelope: &Envelope, json: bool, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let text = if json {
        let mut s = serde_json::to_string_pretty(envelope).expect("an envelope is JSON");
        s.push('\n');
        s
    } else {
        render::envelope(envelope)
    };
    let (stream, name): (&mut dyn Write, &str) = if json || envelope.exit_code == 0 {
        (out, "stdout")
    } else {
        (&mut *err, "stderr")
    };
    match stream
        .write_all(text.as_bytes())
        .and_then(|()| stream.flush())
    {
        Ok(()) => envelope.exit_code,
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => envelope.exit_code,
        Err(e) => {
            let failed = Envelope::new(
                envelope.verb.as_deref().and_then(operation).map(|o| o.verb),
                Outcome::refused(vec![output_failed(name, &e.to_string())]),
                envelope.receipt.clone(),
                false,
            );
            let _ = err
                .write_all(render::envelope(&failed).as_bytes())
                .and_then(|()| err.flush());
            failed.exit_code
        }
    }
}

fn emit_std(envelope: &Envelope, json: bool) -> i32 {
    emit(
        envelope,
        json,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    )
}

/// The process: runs the command, prints its envelope and returns the exit
/// code ([`emit`]). A panic prints the internal-error envelope and exits
/// with its code, under either panic strategy.
pub fn main(args: Vec<OsString>) -> i32 {
    let json = args.iter().any(|a| a == "--json");
    let lossy: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let argv = parse::CommandLine::new(&lossy).argv;
    let started = Instant::now();
    std::panic::set_hook(Box::new(move |info| {
        let outcome = Outcome::refused(vec![panic_record(info)]);
        let envelope = Envelope::new(
            None,
            outcome,
            receipt(argv.clone(), Value::Null, started),
            false,
        );
        // The code of what was printed: an environment error when even the
        // panic's envelope could not be.
        std::process::exit(emit_std(&envelope, json));
    }));
    let cwd = std::env::current_dir().unwrap_or_else(|_| Path::new(".").to_path_buf());
    let envelope = run_os(&args, &cwd);
    emit_std(&envelope, json)
}
