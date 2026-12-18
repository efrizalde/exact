//! Compiler-owned dependency resolution for local development (LLP 1172.008.002 D3).
use crate::{run, run_swift, strings, swift_module_cache, Result};
use std::fs;
use std::path::{Path, PathBuf};

pub(in crate::build) fn cache_flags(out: &Path) -> Result<Vec<String>> {
    let mut command = Vec::new();
    let help = run("xcrun", &strings(&["swiftc", "-help-hidden"]))?;
    let flags = [
        "-explicit-module-build",
        "-cache-compile-job",
        "-cas-path",
        "-pch-output-dir",
    ];
    if flags
        .iter()
        .all(|f| help.split_whitespace().any(|a| a == *f))
    {
        command.extend(strings(&flags[..3]));
        command.push(swift_module_cache(out).join("cas").display().to_string());
        command.extend(["-pch-output-dir".into(), out.display().to_string()]);
    }
    Ok(command)
}

/// Give each optional SDK its own import path. A later build may deselect
/// it without removing other SDKs or exposing private provider modules.
pub(in crate::build) fn sdk_directory(
    out: &Path,
    name: &str,
    host: &mut Vec<String>,
) -> Result<PathBuf> {
    let dir = out.join("HostSDK").join(name);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    host.extend(["-I".into(), dir.display().to_string()]);
    Ok(dir)
}

/// Ask Clang to scan the selected SDK and headers on every invocation. The
/// compiler can replay the object only when that resolution still matches.
pub fn clock_object(out: &Path, args: &[String]) -> Result<PathBuf> {
    let path = out.join("Clock.o");
    let mut command = args.to_vec();
    let help = run("xcrun", &strings(&["clang", "-cc1", "--help"]))?;
    if help.contains("-fcache-compile-job") && help.contains("-fcas-path") {
        command.extend(strings(&[
            "-fdepscan=inline",
            "-Xclang",
            "-fcache-compile-job",
            "-Xclang",
            "-fcas-path",
            "-Xclang",
        ]));
        command.push(
            swift_module_cache(out)
                .join("clang-cas")
                .display()
                .to_string(),
        );
    }
    command.extend(["-o".to_owned(), path.display().to_string()]);
    run("xcrun", &command)?;
    Ok(path)
}

/// Build against the public, resilient declarations alone. In particular the
/// Swift scanner must never prefer a serialized registration implementation
/// over the textual interface or discover private imports of a provider.
pub fn host_object(out: &Path, args: &[String], sources: &[PathBuf]) -> Result<PathBuf> {
    let (command, object) = host_command(out, args, sources)?;
    run_swift(&command, out)?;
    Ok(object)
}

fn host_command(
    out: &Path,
    args: &[String],
    sources: &[PathBuf],
) -> Result<(Vec<String>, PathBuf)> {
    let stage = |dir: &Path, filename: &str| -> Result<()> {
        let dest = dir.join(filename);
        let bytes = fs::read(out.join(filename)).map_err(|e| format!("read {filename}: {e}"))?;
        if fs::read(&dest).ok().as_ref() != Some(&bytes) {
            fs::write(dest, bytes).map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    let api = out.join("HostAPI");
    fs::create_dir_all(&api).map_err(|e| e.to_string())?;
    for name in ["ExactModules", "ExactAppModules", "ExactRegistration"] {
        stage(&api, &format!("{name}.swiftinterface"))?;
    }
    let mut command = Vec::new();
    let mut it = args.iter().peekable();
    while let Some(arg) = it.next() {
        command.push(arg.clone());
        if arg == "-I" && it.next_if(|s| Path::new(s) == out).is_some() {
            command.push(api.display().to_string());
            command.extend(strings(&["-Xcc", "-I", "-Xcc"]));
            command.push(out.display().to_string());
        }
    }
    if args.windows(2).any(|pair| pair == ["-D", "TRANSPORT"]) {
        let dir = sdk_directory(out, "ExactTransport", &mut command)?;
        stage(&dir, "ExactTransport.swiftmodule")?;
    }
    command.extend(sources.iter().map(|s| s.display().to_string()));
    let path = out.join("ExactHost.o");
    command.extend([
        "-emit-object".into(),
        "-o".into(),
        path.display().to_string(),
    ]);
    if !command.iter().any(|arg| arg == "-cache-compile-job") {
        command.extend(cache_flags(out)?);
    }
    Ok((command, path))
}

#[cfg(test)]
#[path = "reuse_tests.rs"]
mod tests;
