//! SDK build operations for the walking skeleton (LLP 1177 §5).
pub mod admit;
pub mod build;
pub mod failure;
pub mod interactive;
pub mod launch;
pub mod ledger;
pub mod ratchets;
pub mod selection;
pub mod sign;
pub mod simulator;

pub use admit::{admit_ios_plan, IosAdmissionRefusal};
pub use failure::{Failure, Result};

use exact_diag::ids;
use exact_op::{Artifact, Envelope, Outcome, Receipt, Request};
use sha2::{Digest, Sha256};
use std::{
    borrow::Borrow,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Instant,
};

pub fn root() -> PathBuf {
    if let Some(installed) = std::env::var_os("EXACT_TOOLCHAIN_ROOT") {
        return installed.into();
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace exists")
}

pub fn tool_command(program: impl AsRef<OsStr>) -> Command {
    raise_open_file_limit();
    Command::new(tool_program(
        program.as_ref(),
        std::env::var_os("EXACT_APPLE_TOOLS").as_deref(),
        &std::env::current_dir().unwrap_or_default(),
    ))
}

/// The program a build runs for `program`. `tools` (`EXACT_APPLE_TOOLS`) names a directory
/// whose `xcrun` and `codesign` replace the system's, so a host without Xcode supplies its own.
/// A relative `tools` is taken from `cwd`, never from the directory a child runs in.
fn tool_program(program: &OsStr, tools: Option<&OsStr>, cwd: &Path) -> PathBuf {
    let program = Path::new(program);
    match (tools, program.file_name()) {
        (Some(dir), Some(name)) if name == "xcrun" || name == "codesign" => {
            cwd.join(dir).join(name)
        }
        _ => program.to_path_buf(),
    }
}

/// Raises the soft limit of open files that this process's children inherit. A build that
/// another crate starts in this process, such as an app's data carrier, calls it first.
#[cfg(not(target_os = "macos"))]
pub(crate) fn raise_open_file_limit() {}

/// Raises the soft limit of open files that this process's children inherit. A build that
/// another crate starts in this process, such as an app's data carrier, calls it first.
#[cfg(target_os = "macos")]
pub(crate) fn raise_open_file_limit() {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return;
    }
    // setrlimit(2), COMPATIBILITY: macOS refuses a soft limit above OPEN_MAX.
    let target = limit.rlim_max.min(10_240);
    if limit.rlim_cur < target {
        limit.rlim_cur = target;
        unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) };
    }
}

/// Runs a tool with the supplied arguments. A launch error is an environment failure.
/// A nonzero exit retains the command, status and output for the caller.
pub fn run(program: &str, args: &[String]) -> Result<String> {
    run_in(&root(), program, args)
}

/// Installed compilers have all their inputs in the toolchain and the app directory.
pub fn run_in(directory: &Path, program: &str, args: &[String]) -> Result<String> {
    let mut command = tool_command(program);
    command.args(args).current_dir(directory);
    let output = command.output().map_err(|e| {
        let hint = "install the pinned toolchain and the Xcode SDK";
        Failure::environment(format!("cannot start {program}: {e}; {hint}"))
    })?;
    checked_output(program, args, output)
}

fn checked_output<T: Borrow<str>>(program: &str, args: &[T], output: Output) -> Result<String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.success() {
        return Ok(stdout.trim().into());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let args = args.join(" ");
    let status = output.status;
    Err(Failure::Internal(format!(
        "{program} {args} refused ({status}):\n{stdout}\n{stderr}"
    )))
}

/// The row owns the compiler cache across build products. Local builds keep it with the work.
pub fn swift_module_cache(out: &Path) -> PathBuf {
    std::env::var_os("EXACT_HOURLY_SWIFT_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            // Clang records the spelling of the cache path in each module.
            // Resolve shared links before two slots can name the same module.
            let path = out.join("swift-cache");
            if path.is_symlink() {
                path.canonicalize().unwrap_or(path)
            } else {
                path
            }
        })
}

/// Pass one module cache to every Swift compiler invocation in this build row.
pub fn run_swift(args: &[String], out: &Path) -> Result<String> {
    run_swift_in(&root(), args, out)
}

pub fn run_swift_in(directory: &Path, args: &[String], out: &Path) -> Result<String> {
    let cache = swift_module_cache(out);
    let mut args = args.to_vec();
    args.extend(["-module-cache-path".into(), cache.display().to_string()]);
    run_in(directory, "xcrun", &args)
}

/// Runs an SDK or simulator query whose refusal means the machine lacks what it names.
pub fn sdk_tool(program: &str, args: &[String]) -> Result<String> {
    run(program, args).map_err(|failure| match failure {
        Failure::Internal(message) => Failure::Environment(message),
        other => other,
    })
}

/// Stop a process this operation launched. Accept only success or an already exited process.
pub fn terminate(pid: i32) -> Result<()> {
    termination_result(run("/bin/kill", &strings(&["-TERM", &pid.to_string()])))
}

fn termination_result(signal: Result<String>) -> Result<()> {
    match signal {
        Err(Failure::Internal(message)) if message.contains("No such process") => Ok(()),
        other => other.map(drop),
    }
}

pub fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| s.to_string()).collect()
}

pub fn artifact(path: &Path) -> Result<Artifact> {
    let data = fs::read(path).map_err(|e| format!("read artifact {}: {e}", path.display()))?;
    Ok(Artifact {
        path: path
            .strip_prefix(root())
            .unwrap_or(path)
            .display()
            .to_string(),
        bytes: data.len() as u64,
        revision: format!("sha256:{:x}", Sha256::digest(&data)),
    })
}

pub fn envelope(verb: &str, started: Instant, result: Result<Outcome>) -> Envelope {
    envelope_of(verb, std::env::args().collect(), started, result)
}

/// The envelope of a command whose arguments are said as `argv`, and not as they were given.
pub fn envelope_of(
    verb: &str,
    argv: Vec<String>,
    started: Instant,
    result: Result<Outcome>,
) -> Envelope {
    let outcome = result.unwrap_or_else(|failure| failure.outcome_of(argv.clone()));
    Envelope::new(
        Some(verb),
        outcome,
        Receipt {
            tool: "exact-apple-tool".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            argv,
            input: serde_json::json!({"host": "ios"}),
            elapsed_ms: started.elapsed().as_millis() as u64,
        },
        false,
    )
}

/// Handler for the proposed `build ios hello` operation-table row.
pub fn build_request(request: &Request) -> Outcome {
    build_request_from(
        request,
        &root().join("apps/hello/app.contract"),
        build::prepare_catalogue,
    )
}

fn build_request_from(
    request: &Request,
    source: &Path,
    prebuild: fn(bool) -> Result<PathBuf>,
) -> Outcome {
    let result = (|| {
        target(request, "build")?;
        let options = build::Options {
            simulator: request.flag("simulator"),
            development: request.flag("development"),
            reference: request.flag("reference"),
        };
        build::outcome(&build::build_preparing(options, source, prebuild)?)
    })();
    result.unwrap_or_else(Failure::outcome)
}

/// The M0 Apple rows take only hello on ios.
fn target(request: &Request, verb: &str) -> Result<()> {
    if request.host != Some("ios") {
        return Err(Failure::usage(
            ids::CLI_HOST_UNSUPPORTED,
            format!("the M0 Apple {verb} runs on ios; use exact {verb} ios hello"),
        ));
    }
    match request.target.as_deref() {
        Some(other) if other != "hello" => Err(Failure::usage(
            ids::CLI_UNEXPECTED_ARGUMENT,
            format!("the M0 Apple {verb} target is hello, not {other}; use exact {verb} ios hello"),
        )),
        _ => Ok(()),
    }
}

/// Handler for the proposed `test ios hello` operation-table row.
pub fn test_request(request: &Request) -> Outcome {
    target(request, "test")
        .and_then(|()| qualify())
        .unwrap_or_else(Failure::outcome)
}

/// Runs the single simulator qualification command and preserves its failing envelope.
pub fn qualify() -> Result<Outcome> {
    let path = root().join("target/skelios/qualification-envelope.json");
    if path.exists() {
        fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    let output = tool_command(SUITE[0])
        .args(&SUITE[1..])
        .current_dir(root())
        .output()
        .map_err(|e| {
            Failure::environment(format!(
                "cannot start cargo: {e}; install the pinned toolchain"
            ))
        })?;
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).map_err(|e| {
        format!(
            "qualification wrote no envelope: {e}; {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })?)
    .map_err(|e| e.to_string())?;
    let mut outcome = Outcome::new(
        value["result"].clone(),
        "The Apple simulator qualification ran.",
    );
    outcome.findings =
        serde_json::from_value(value["findings"].clone()).map_err(|e| e.to_string())?;
    if let Some(artifacts) = value["artifacts"].as_array() {
        for item in artifacts {
            let relative = item["path"].as_str().ok_or("artifact path missing")?;
            outcome.artifacts.push(artifact(&root().join(relative))?);
        }
    }
    if !output.status.success() && outcome.findings.is_empty() {
        return Err(Failure::Internal(format!(
            "simulator test exited {} without findings; inspect its test output",
            output.status
        )));
    }
    Ok(outcome)
}

/// The suite's command, which reruns every named check.
pub const SUITE: &[&str] = &[
    "cargo",
    "test",
    "-p",
    "exact-apple-tool",
    "--test",
    "simulator",
    "--",
    "--ignored",
    "--nocapture",
];

/// Failed qualification retains the evidence and artifacts each named check produced.
/// A failed named check is a finding; what no check qualifies is listed under `unqualified`.
pub fn qualification_outcome(evidence: serde_json::Value, artifacts: Vec<Artifact>) -> Outcome {
    let unqualified = evidence["unqualified"].as_array().map_or(0, Vec::len);
    let mut outcome = Outcome::new(
        evidence,
        format!(
            "The walking skeleton's simulator checks ran; {unqualified} items are unqualified."
        ),
    );
    outcome.artifacts = artifacts;
    if let Some(cases) = outcome.result["cases"].as_array() {
        for case in cases.iter().filter(|c| c["pass"] == false) {
            let name = case["name"].as_str().unwrap_or("unnamed check");
            let error = case["error"].as_str().unwrap_or("no error recorded");
            outcome
                .findings
                .push(failure::check_failed(format!("{name}: {error}"), SUITE));
        }
    }
    outcome
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

#[path = "../../development/src/calls_wire.rs"]
pub mod calls_wire;

#[path = "build/order_file.rs"]
pub mod order_file;
pub mod recorded_canvas;
