//! Select the optional Rust evaluator only for a plan that calls app data.
use super::rust_plan::Refusal;
use exact_diag::{Applicability, Class, Diagnostic, Fix, Id, Severity};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn protocol(error: impl std::fmt::Display) -> Refusal {
    Refusal::new(
        "web.rust-bake-protocol",
        format!("Evaluator exchange failed: {error}"),
    )
}

fn evaluator(_app: &Path) -> Result<Command, Refusal> {
    if let Some(executable) = std::env::var_os("EXACT_WEB_BAKE") {
        return Ok(Command::new(executable));
    }
    #[cfg(feature = "packed-toolchain")]
    if let Some(root) = std::env::var_os("EXACT_TOOLCHAIN_ROOT") {
        use exact_toolchain::{
            component_entry, install_core_parts, manifest, Component, Use, TARGET,
        };
        let root = Path::new(&root);
        let error = |e: exact_toolchain::Refusal| Refusal::new(e.code, e.to_string());
        let core = manifest(root).map_err(error)?;
        let parts = install_core_parts(root, &core, Use::WebBake, _app).map_err(error)?;
        let mut command = Command::new(
            parts["web-bake"]
                .directory
                .join(component_entry(Component::WebBake, TARGET)),
        );
        let compiler = parts["managed-rust"].directory.join("rust");
        command.env("EXACT_WEB_BAKE_RUST_BIN", compiler.join("bin"));
        command.env(
            "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_LINKER",
            compiler.join(format!(
                "lib/rustlib/{TARGET}/bin/rust-lld{}",
                std::env::consts::EXE_SUFFIX
            )),
        );
        return Ok(command);
    }
    let executable = std::env::current_exe()
        .map_err(protocol)?
        .with_file_name(format!("exact-web-bake{}", std::env::consts::EXE_SUFFIX));
    Ok(Command::new(executable))
}

pub(super) fn invoke(
    plan: &exact_plan::Plan,
    app: &Path,
    package: &str,
    action: &str,
) -> Result<(exact_plan::Plan, String), Refusal> {
    let mut child = evaluator(app)?
        .arg(action)
        .arg(app)
        .arg(package)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| {
            Refusal::new(
                "web.rust-bake-tool",
                format!("Cannot start exact-web-bake: {error}"),
            )
        })?;
    let sent = child.stdin.take().expect("piped").write_all(&plan.encode());
    let output = child.wait_with_output().map_err(protocol)?;
    let mut response = output.stdout.splitn(2, |byte| *byte == b'\n');
    let line = response.next().expect("split includes the leading field");
    let bytes = response
        .next()
        .ok_or_else(|| protocol("missing response line"))?;
    if !output.status.success() {
        let refusal: Refusal = serde_json::from_slice(line).map_err(protocol)?;
        return Err(refusal);
    }
    sent.map_err(protocol)?;
    let digest: String = serde_json::from_slice(line).map_err(protocol)?;
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(protocol("invalid artifact digest"));
    }
    let plan = exact_plan::Plan::decode(bytes).map_err(protocol)?;
    Ok((plan, digest))
}

fn report(
    error: Refusal,
    name: &str,
    plan: &exact_plan::Plan,
    map: &contract::SourceMap,
    app: &Path,
) -> Box<Diagnostic> {
    let source = error.source.as_deref().unwrap_or(name);
    let at = plan
        .resources
        .iter()
        .find(|row| plan.str(row.source) == source)
        .map_or(source, |row| plan.str(row.name));
    let mut d = Diagnostic::new(
        Id {
            name: "web.rust-bake",
            class: Class::Finding,
            severity: Severity::Error,
            title: "Rust publication evaluation refused",
        },
        format!("App source {source}: {}", error.detail),
    )
    .lost("No site is published.");
    d.id = error.id;
    d.doc = "web/README.md#refusals".into();
    d.range = crate::provenance::declared(map, at, app).ok().flatten();
    d.fixes.push(if d.id.starts_with("toolchain.") {
        Fix::command(
            "Check the app’s pinned toolchain release",
            Applicability::None,
            ["exact", "update", "--check"],
        )
    } else if d.id == "web.rust-bake-tool" {
        Fix::command(
            "Build exact-web-bake beside exact",
            Applicability::None,
            ["cargo", "build", "--release", "-p", "exact-web-bake"],
        )
    } else {
        Fix::command(
            "Use a checked value-only source with fixed publication arguments, then rebuild",
            Applicability::None,
            [
                "exact",
                "--static-web",
                "build",
                "<app>",
                "--out",
                "<directory>",
            ],
        )
    });
    Box::new(d)
}

pub(super) fn specialize(
    compiled: &exact_plan::Plan,
    map: &contract::SourceMap,
    app: &Path,
    name: &str,
    package: &str,
) -> Result<(exact_plan::Plan, String), Box<Diagnostic>> {
    invoke(compiled, app, package, "plan").map_err(|error| report(error, name, compiled, map, app))
}
