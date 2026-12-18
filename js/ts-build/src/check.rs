use crate::{tool_digest, BuildError, BuildRequest, Location, ToolDigest, ToolOutput};
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use std::fmt::Write as _;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

const HARNESS: &str = r#"import type { TypeScriptSources } from "./app.contract";
type Exact<A, E> = A extends null ? E
  : E extends readonly (infer EE)[] ? (A extends readonly (infer AE)[] ? Exact<AE, EE>[] : E)
  : E extends object ? A extends object
    ? { [K in keyof E]: K extends keyof A ? Exact<A[K], E[K]> : E[K] } & { [K in Exclude<keyof A, keyof E>]: never }
    : E : E;
type Shape<F, E extends (...args: any[]) => any> = F extends (...args: any[]) => infer R
  ? Awaited<R> extends infer A ? A extends Exact<A, Awaited<ReturnType<E>>> ? true : Exact<A, Awaited<ReturnType<E>>> : never : never;
"#;

pub fn types(
    checker: &Path,
    stage: &Path,
    req: &BuildRequest<'_>,
    source: &str,
    output: &ToolOutput<'_>,
    roots: Option<&crate::snapshot::PackageRoots>,
    work: &crate::snapshot::CheckerWork,
) -> Result<ToolDigest, BuildError> {
    let stem = req.entry_file.strip_suffix(".ts").unwrap_or(req.entry_file);
    let mut harness = format!(
        "import * as app from {};\n",
        serde_json::json!(format!("./{stem}"))
    );
    if !req.expected_sources.is_empty() {
        harness.push_str(HARNESS);
    }
    let first = harness.lines().count() + 1;
    for (i, name) in req.expected_sources.iter().enumerate() {
        let key = serde_json::json!(name);
        writeln!(harness, "const check{i}: TypeScriptSources[{key}] = app[{key}]; const shape{i}: true = null as unknown as Shape<typeof app[{key}], TypeScriptSources[{key}]>;").unwrap();
    }
    let config = serde_json::json!({
        "compilerOptions": {
            "target": "ES2020", "module": "ESNext", "moduleResolution": "bundler", "strict": true,
            "allowImportingTsExtensions": work.allow_ts_extensions,
            "noEmit": true, "skipLibCheck": true, "lib": [
                "ES2020", "ES2021.String", "ES2022.Array", "ES2022.Object", "ES2022.String",
                "ES2023.Array", "DOM"
            ]
        },
        "files": [req.entry_file, "app.contract.d.ts", "__exact_check.ts"]
    });
    let small = work.small(req.contract_dts.len(), harness.len());
    fs::write(stage.join("__exact_check.ts"), harness)?;
    fs::write(stage.join("__exact_tsconfig.json"), config.to_string())?;
    let mut command = Command::new(checker);
    command
        .args([
            "--noEmit",
            "--pretty",
            "false",
            "--listFiles",
            "-p",
            "__exact_tsconfig.json",
        ])
        .current_dir(stage);
    // Small checks mostly parse the same standard library. Keep the native
    // compiler from scheduling a machine's worth of workers and repeatedly
    // collecting that live graph before the one-shot process exits.
    if small {
        if std::env::var_os("GOMAXPROCS").is_none()
            && std::thread::available_parallelism().is_ok_and(|n| n.get() > 4)
        {
            command.env("GOMAXPROCS", "4");
        }
        if std::env::var_os("GOGC").is_none() && std::env::var_os("GOMEMLIMIT").is_none() {
            // Allow the roughly 40 MiB library parse to finish before collecting.
            // Keep a soft limit for small inputs that instantiate large types.
            command.env("GOGC", "1000").env("GOMEMLIMIT", "128MiB");
        }
    }
    let out = output(&mut command)?;
    let raw = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        return Err(diagnostic(
            stage,
            req,
            source,
            first,
            raw.lines()
                .chain(String::from_utf8_lossy(&out.stderr).lines()),
            roots,
            &work.mounts,
        ));
    }
    let checker_dir = checker.parent().and_then(|p| p.canonicalize().ok());
    for line in raw.lines() {
        if line.is_empty() {
            continue;
        }
        if checker_input(line, stage, checker_dir.as_deref()).is_none() {
            return Err(BuildError::new(
                "contract-ts-typecheck",
                format!("checker input {line:?} is outside the staged sources"),
            ));
        }
    }
    tool_digest("tsc", checker, output)
}

fn checker_input(line: &str, stage: &Path, checker_dir: Option<&Path>) -> Option<PathBuf> {
    let path = Path::new(line);
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let resolved = stage.join(path).canonicalize().ok()?;
    let permitted = resolved.starts_with(stage)
        || checker_dir.is_some_and(|dir| {
            resolved.parent() == Some(dir)
                && resolved
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.starts_with("lib.") && s.ends_with(".d.ts"))
        });
    (permitted && resolved.is_file()).then_some(resolved)
}

fn diagnostic<'a>(
    stage: &Path,
    req: &BuildRequest<'_>,
    source: &str,
    first: usize,
    rows: impl Iterator<Item = &'a str>,
    roots: Option<&crate::snapshot::PackageRoots>,
    mounts: &crate::snapshot::SourceMounts,
) -> BuildError {
    let mut location = None;
    let mut messages = Vec::new();
    for row in rows {
        if Path::new(row).is_absolute() && Path::new(row).is_file() {
            continue;
        }
        let Some((site, message)) = row.split_once("): error TS") else {
            messages.push(row.to_owned());
            continue;
        };
        let Some((file, (line, col))) = site.rsplit_once('(').and_then(|(file, pos)| {
            let (line, col) = pos.split_once(',')?;
            Some((file, (line.parse::<u32>().ok()?, col.parse::<u32>().ok()?)))
        }) else {
            messages.push(row.to_owned());
            continue;
        };
        let Some(resolved) = checker_input(file, stage, None) else {
            messages.push(row.to_owned());
            continue;
        };
        let file = resolved.strip_prefix(stage).expect("staged checker input");
        let position = if file == Path::new("__exact_check.ts") {
            let name = (line as usize)
                .checked_sub(first)
                .and_then(|i| req.expected_sources.get(i));
            let (line, col) = export_position(source, name.map(String::as_str));
            Location {
                file: req.app_dir.join(req.entry_file),
                line,
                col,
            }
        } else {
            let col = fs::read_to_string(&resolved)
                .ok()
                .and_then(|text| {
                    text.lines()
                        .nth(line.saturating_sub(1) as usize)
                        .map(|row| byte_column(row, col))
                })
                .unwrap_or(col);
            let file = match (
                roots.and_then(|r| r.root(file)),
                req.dep_root,
                file.strip_prefix("node_modules"),
            ) {
                (Some(root), _, Ok(rel)) => root.join(rel),
                (_, Some(root), Ok(rel)) => crate::snapshot::dependency_directory(root).join(rel),
                _ => mounts
                    .resolve(file)
                    .map_or_else(|| req.app_dir.join(file), |(path, _)| path),
            };
            Location { file, line, col }
        };
        messages.push(format!(
            "{}({},{}) TS{message}",
            position.file.display(),
            position.line,
            position.col
        ));
        location.get_or_insert(position);
    }
    let mut error = BuildError::new(
        "contract-ts-typecheck",
        format!("TypeScript type check failed:\n{}", messages.join("\n")),
    );
    error.location = location;
    error
}

fn export_position(source: &str, name: Option<&str>) -> (u32, u32) {
    let arena = Allocator::default();
    let parsed = Parser::new(&arena, source, SourceType::ts()).parse();
    let offset = parsed
        .module_record
        .local_export_entries
        .iter()
        .chain(&parsed.module_record.indirect_export_entries)
        .filter_map(|entry| entry.export_name.span())
        .find(|span| name == Some(span.source_text(source)))
        .map_or(0, |span| span.start as usize);
    let before = &source[..offset];
    (
        before.lines().count() as u32 + u32::from(before.is_empty() || before.ends_with('\n')),
        before.rsplit('\n').next().unwrap().len() as u32 + 1,
    )
}

fn byte_column(row: &str, utf16_column: u32) -> u32 {
    let mut units = 1;
    for (offset, ch) in row.char_indices() {
        if units >= utf16_column {
            return offset as u32 + 1;
        }
        units += ch.len_utf16() as u32;
    }
    row.len() as u32 + 1
}
