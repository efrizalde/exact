//! The build CLI's human and structured diagnostics. @ref LLP 1035.005 D2.

use std::{io::Write, path::Path, process::ExitCode};

mod ts;

pub(crate) const USAGE: &str = "usage: contract build <file.contract> [--stdin | --stdin-as <used.contract>] [-o <file.plan>] [--json] [--errors-only] [--map | --map-detail (requires -o)] [--entry <kind> (requires -o; no map or --stdin)] [--surface terminal (no --entry)] [--dev [--skip-typecheck]] [--dep-root <dir>] [--target <ios|macos|tvos|android|web|linux|windows>]";
pub(crate) const PREFLIGHT_USAGE: &str = "contract preflight <app-directory> [--target <ios|macos|tvos|android|web|linux|windows>] [--json]";

pub(crate) fn preflight(args: &[String]) -> ExitCode {
    let Some((app, flags)) = args.split_first() else {
        eprintln!("usage: {PREFLIGHT_USAGE}");
        return ExitCode::from(2);
    };
    if matches!(app.as_str(), "--help" | "-h") && flags.is_empty() {
        println!("usage: {PREFLIGHT_USAGE}");
        return ExitCode::SUCCESS;
    }
    let (mut json, mut target) = (false, None);
    let mut flags = flags.iter().map(String::as_str);
    while let Some(flag) = flags.next() {
        match flag {
            "--json" if !json => json = true,
            "--target" if target.is_none() => {
                target = flags
                    .next()
                    .filter(|target| contract::MODULE_TARGETS.contains(target));
                if target.is_none() {
                    eprintln!("usage: {PREFLIGHT_USAGE}");
                    return ExitCode::from(2);
                }
            }
            _ => {
                eprintln!("usage: {PREFLIGHT_USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    match contract::preflight(Path::new(app), target) {
        Ok(()) => {
            println!(
                "{}",
                if json {
                    "[]"
                } else {
                    "Package preflight passed."
                }
            );
            ExitCode::SUCCESS
        }
        Err(errors) => report_preflight(&errors, json),
    }
}

fn report_preflight(errors: &[contract::PreflightDiagnostic], json: bool) -> ExitCode {
    if json {
        let rows: Vec<_> = errors
            .iter()
            .map(contract::PreflightDiagnostic::to_json)
            .collect();
        println!("{}", serde_json::Value::Array(rows));
    } else {
        for error in errors {
            eprintln!(
                "{}{} [{}] {}",
                error.file.display(),
                error.pointer,
                error.code,
                error.remedy
            );
        }
    }
    ExitCode::from(1)
}

enum Map {
    Source,
    Detail,
}

struct Options<'a> {
    input: &'a str,
    output: Option<&'a str>,
    json: bool,
    errors_only: bool,
    map: Option<Map>,
    /// The file's text is stdin's, read as if saved at `input` (an editor's
    /// unsaved buffer): its `use` lines and diagnostics name that path.
    stdin: bool,
    /// `--stdin-as`: stdin's text is instead read as if saved at this file,
    /// one the input uses (the unsaved buffer of a file built with its app).
    stdin_as: Option<&'a str>,
    /// A widget entry's kind (LLP 1126 D2): its plan instead of the app's,
    /// compiled as the bake compiles it from `app.json` beside the input.
    entry: Option<&'a str>,
    /// `--surface terminal`: the terminal's lowering of a GUI source, for
    /// measuring it on the terminal host (LLP 1121 stage 11 C), which runs
    /// only a terminal plan (LLP 1101.003 D9).
    profile: contract_lower::Profile,
    /// `--dev`: development build mode; required to allow `--skip-typecheck`.
    dev: bool,
    skip_typecheck: bool,
    dep_root: Option<&'a str>,
    /// `--target`: check reached first-party modules against this target's support matrix.
    target: Option<&'a str>,
}

fn options(args: &[String]) -> Option<Options<'_>> {
    let (mut input, mut output, mut json, mut map, mut entry) = (None, None, false, None, None);
    let (mut errors_only, mut stdin, mut profile, mut target) = (false, false, None, None);
    let (mut stdin_as, mut dev, mut skip_typecheck, mut dep_root) = (None, false, false, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" if !json => json = true,
            "--errors-only" if !errors_only => errors_only = true,
            "--map" if map.is_none() => map = Some(Map::Source),
            "--map-detail" if map.is_none() => map = Some(Map::Detail),
            "--stdin" if !stdin => stdin = true,
            "--dev" if !dev => dev = true,
            "--skip-typecheck" if !skip_typecheck => skip_typecheck = true,
            "--dep-root" if dep_root.is_none() => {
                dep_root = Some(args.next()?.as_str());
                if dep_root?.starts_with('-') {
                    return None;
                }
            }
            "--stdin-as" if !stdin => {
                stdin = true;
                stdin_as = Some(args.next()?.as_str());
                if stdin_as?.starts_with('-') {
                    return None;
                }
            }
            "-o" if output.is_none() => {
                output = Some(args.next()?.as_str());
                if output?.starts_with('-') {
                    return None;
                }
            }
            "--entry" if entry.is_none() => {
                entry = Some(args.next()?.as_str());
                if entry?.starts_with('-') {
                    return None;
                }
            }
            "--surface" if profile.is_none() => {
                profile = Some(match args.next()?.as_str() {
                    "gui" => contract_lower::Profile::Web,
                    "terminal" => contract_lower::Profile::Terminal,
                    _ => return None,
                });
            }
            "--target" if target.is_none() => {
                target =
                    Some(args.next()?.as_str()).filter(|t| contract::MODULE_TARGETS.contains(t));
                target?;
            }
            name if !name.starts_with('-') && input.is_none() => input = Some(name),
            _ => return None,
        }
    }
    // The build exports a source map only for the app plan; release builds always type-check.
    if (map.is_some() || entry.is_some()) && output.is_none()
        || (map.is_some() || stdin || profile.is_some()) && entry.is_some()
        || (skip_typecheck && !dev)
    {
        return None;
    }
    Some(Options {
        input: input?,
        output,
        json,
        errors_only,
        map,
        stdin,
        stdin_as,
        entry,
        profile: profile.unwrap_or_default(),
        dev,
        skip_typecheck,
        dep_root,
        target,
    })
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// `--entry`: the named widget's plan, from `app.json` beside the input.
fn build_entry(options: &Options, kind: &str, output: &str) -> ExitCode {
    let (input, json) = (options.input, options.json);
    let dir = parent(Path::new(input));
    let session = contract::CompileSession::new();
    let (manifest, entries) =
        match contract::snapshot::compile_entries_for_build(dir, kind, options.target) {
            Ok((manifest, Ok(entries))) => (manifest, entries),
            Ok((_, Err(errors))) => return report_all(&session, &errors, &[], json, 1),
            Err(errors) => return report_preflight(&errors, json),
        };
    let Some(entry) = entries.get(kind) else {
        let message = format!(
            "app.json declares no widget `{kind}`; its kinds are {:?}",
            entries.keys().collect::<Vec<_>>()
        );
        return report(
            &error("contract-build-entry", message, Some(input)),
            json,
            1,
        );
    };
    let warnings = if options.errors_only {
        Vec::new()
    } else {
        contract::snapshot::entry_build_warnings(dir, &manifest, kind, entry)
    };
    let bytes = entry.plan.encode();
    let output_path = Path::new(output);
    let admission_path = contract::package_admission_path(output_path);
    if let Err(error) = contract::publish_plan(
        output_path,
        &bytes,
        [(
            admission_path.as_path(),
            entry.admission.as_deref().map(str::as_bytes),
        )],
    ) {
        return report(&error, json, 1);
    }
    if json {
        return report_all(&session, &[], &warnings, true, 0);
    }
    println!(
        "{input}: entry {kind}, {} nodes, {} bytes",
        entry.plan.nodes.len(),
        bytes.len()
    );
    print_warnings(&session, &warnings);
    ExitCode::SUCCESS
}

fn error(id: &str, message: String, file: Option<&str>) -> contract::CompileError {
    contract::CompileError {
        pass: "cli",
        id: id.into(),
        message,
        span: contract_syntax::Span::default(),
        file: file.map(|file| Path::new(file).into()),
        related: Box::new([]),
    }
}

fn report(error: &contract::CompileError, json: bool, code: u8) -> ExitCode {
    let session = contract::CompileSession::new();
    report_all(&session, std::slice::from_ref(error), &[], json, code)
}

/// Every diagnostic, the refusals and then the warnings (LLP 1116 D6): one
/// JSON array, or each on its own lines.
fn report_all(
    session: &contract::CompileSession,
    errors: &[contract::CompileError],
    warnings: &[contract::CompileError],
    json: bool,
    code: u8,
) -> ExitCode {
    if json {
        let all: Vec<String> = errors.iter().chain(warnings).map(|e| e.to_json()).collect();
        println!("[{}]", all.join(","));
    } else {
        print_errors(session, errors);
        print_warnings(session, warnings);
    }
    ExitCode::from(code)
}

fn print_errors(session: &contract::CompileSession, errors: &[contract::CompileError]) {
    for error in errors {
        eprintln!("{error}{}", session.excerpt(error));
    }
}

/// The warnings as text, in their rank's order (`contract::warning_rank`),
/// with the SF Symbols only the web draws blank in one line
/// (`contract::web_only_line`), and the literal colours that stay one in
/// dark mode in one line past one (`warning_rank::one_scheme_line`).
fn print_warnings(session: &contract::CompileSession, warnings: &[contract::CompileError]) {
    use contract_lower::warning_rank::{one_scheme_close, one_scheme_line, one_scheme_site};
    let (web, rest): (Vec<_>, Vec<_>) = warnings.iter().partition(|w| contract::web_only(w));
    let sites: Vec<String> = rest
        .iter()
        .filter(|w| one_scheme_site(&w.id, &w.message))
        .map(|w| w.to_string())
        .collect();
    let close = rest.iter().find(|w| one_scheme_close(&w.id, &w.message));
    let one = match close {
        Some(close) if sites.len() > 1 => Some(one_scheme_line(&close.to_string(), &sites)),
        _ => None,
    };
    let mut said = false;
    for warning in rest {
        if let Some(line) = one.as_ref().filter(|_| {
            one_scheme_site(&warning.id, &warning.message)
                || one_scheme_close(&warning.id, &warning.message)
        }) {
            if !said {
                eprintln!("{line}{}", session.excerpt(warning));
                said = true;
            }
            continue;
        }
        eprintln!("{warning}{}", session.excerpt(warning));
    }
    if let Some(first) = web.first() {
        eprintln!("{}", contract::web_only_line(&first.to_string(), web.len()));
    }
}

pub(super) fn run(args: &[String]) -> ExitCode {
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let Some(options) = options(args) else {
        return report(
            &error("contract-build-usage", USAGE.into(), None),
            args.iter().any(|arg| arg == "--json"),
            2,
        );
    };
    if let (Some(kind), Some(output)) = (options.entry, options.output) {
        let dir = parent(Path::new(options.input));
        let module = dir.join("app.ts");
        if module.exists() {
            return report(
                &error(
                    "contract-typescript-unsupported",
                    "widget entries do not support TypeScript data modules".into(),
                    module.to_str(),
                ),
                options.json,
                1,
            );
        }
        return build_entry(&options, kind, output);
    }
    let mut session = contract::CompileSession::new();
    if !options.stdin {
        return build(&mut session, &options);
    }
    let mut text = String::new();
    if let Err(cause) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut text) {
        let message = format!("stdin: {cause}");
        return report(
            &error("contract-build-stdin", message, Some(options.input)),
            options.json,
            1,
        );
    }
    let held = options.stdin_as.unwrap_or(options.input);
    session.set_contract_overlay(held, text);
    build(&mut session, &options)
}

fn build(session: &mut contract::CompileSession, options: &Options) -> ExitCode {
    let &Options {
        input,
        output,
        json,
        errors_only,
        stdin,
        profile,
        target,
        ..
    } = options;
    // A game's surface arguments are checked apart: against a declaration older than the
    // game's Rust they are warnings, never hiding the compile's own refusals.
    let advised = match session.compile_path_for_build(Path::new(input), profile, target) {
        Ok(advised) => advised,
        Err(errors) => return report_preflight(&errors, json),
    };
    let contract::Advised {
        compiled: (compiled, mut warnings),
        surfaces,
        clocks,
    } = advised;
    let refused = match &surfaces {
        Ok(s) if s.newer.is_none() => s.findings.clone(),
        Ok(_) => Vec::new(),
        // An unreadable declaration; the compile reports unreadable sources.
        Err(all) => all
            .iter()
            .filter(|e| e.id == "analyze-surface-declaration")
            .cloned()
            .collect(),
    };
    let mut words = 0;
    if let Err(errors) = &compiled {
        // Undeclared `data-*` words lead `compiled` (`Refused::join`) and stay
        // outside `MAX_DIAGNOSTICS`, so text and JSON prepend them to what the
        // build reports once those words are declared.
        words = errors
            .iter()
            .take_while(|e| e.id == "bake-undeclared-data")
            .count();
        debug_assert!(errors[words..]
            .iter()
            .all(|e| e.id != "bake-undeclared-data"));
        if !json {
            print_errors(session, &errors[..words]);
        }
    }
    if !json && !errors_only {
        for finding in &clocks {
            eprintln!("{}", crate::warning(finding.clone()));
        }
    }
    // Warnings never fail the build; they follow its refusals (LLP 1116 D6).
    if let Ok(s) = &surfaces {
        if s.newer.is_some() && !json && !errors_only {
            crate::surface_warnings(s);
        }
    }
    // Under `--json` the advice above joins the array's warnings: stdout is
    // one JSON value and stderr stays empty.
    if json {
        let stale = surfaces.as_ref().ok().filter(|s| s.newer.is_some());
        warnings.extend(
            clocks
                .into_iter()
                .chain(stale.map(|s| s.findings.clone()).unwrap_or_default())
                .map(|e| contract::CompileError {
                    pass: "warning",
                    ..e
                }),
        );
    }
    if errors_only {
        warnings.clear();
    }
    let (plan, map) = match compiled {
        Ok(_) if !refused.is_empty() => {
            let errors = contract::cap_diagnostics(refused);
            return report_all(session, &errors, &warnings, json, 1);
        }
        Ok(compiled) => compiled,
        Err(mut errors) => {
            let leading: Vec<_> = errors.drain(..words).collect();
            errors.extend(refused);
            if !errors
                .iter()
                .any(|e| contract_syntax::migrate::is_retired(&e.id))
            {
                errors = contract::cap_diagnostics(errors);
            }
            if json {
                let mut all = leading;
                all.extend(errors);
                return report_all(session, &all, &warnings, true, 1);
            }
            return report_all(session, &errors, &warnings, false, 1);
        }
    };
    if let Some(errors) = target.and_then(|target| {
        contract::check_plan_target(&plan, target, map.as_ref(), Path::new(input)).err()
    }) {
        return report_all(session, &errors, &warnings, json, 1);
    }
    // When app.ts exists beside the contract, type-check, bundle, and admit it
    // before touching declarations, the plan, or any bundle output (LLP 1207 D3).
    let dir = parent(Path::new(input));
    let module = dir.join("app.ts");
    let declaration = format!("{input}.d.ts");
    let refresh_local = !stdin && Path::new(&declaration).is_file();
    let has_module = module.exists();
    let source_map = map.as_ref().expect("build captures its source map");
    let declarations = if has_module || refresh_local || output.is_some() {
        match source_map.publication_declarations(&plan, has_module || refresh_local, false) {
            Ok(types) => types,
            Err(message) => return report(&error("contract-types", message, Some(input)), json, 1),
        }
    } else {
        None
    };
    let built_ts = if has_module {
        let declarations = declarations.as_ref().expect("the module has declarations");
        let source_plan = declarations.widget_sources.as_ref().unwrap_or(&plan);
        match ts::build(options, source_plan, &module, &declarations.text) {
            Ok(built) => Some(built),
            Err(refusal) => return report_all(session, &[refusal], &warnings, json, 1),
        }
    } else {
        None
    };
    let refresh = declarations
        .as_ref()
        .map(|declarations| &declarations.text)
        .filter(|types| {
            refresh_local && std::fs::read(&declaration).ok().as_deref() != Some(types.as_bytes())
        });
    let bytes = plan.encode();
    let map_json = match options.map {
        Some(Map::Detail) => Some(source_map.detailed_plan_map(&plan, &bytes)),
        _ => contract::module_plan_map(&plan, &bytes, source_map, options.map.is_some()),
    };
    let map_path = output.map(|output| format!("{output}.map.json"));
    let admission_path = output.map(|output| contract::package_admission_path(Path::new(output)));
    let admission_json = output.map(|_| {
        let declarations = declarations
            .as_ref()
            .filter(|declarations| declarations.replay);
        contract::saved_package_admission(
            &bytes,
            source_map,
            declarations.map(|types| types.text.clone()),
        )
    });
    let sidecars: Vec<_> = map_path
        .as_deref()
        .map(Path::new)
        .zip(map_json.as_deref().map(str::as_bytes))
        .into_iter()
        .chain(
            admission_path
                .as_deref()
                .zip(admission_json.as_deref().map(str::as_bytes)),
        )
        .collect();
    let types = refresh.map(|types| (Path::new(&declaration), types.as_bytes()));
    if let (Some(output), Some(built)) = (output, built_ts.as_ref()) {
        if let Err(error) = ts::publish_ts(Path::new(output), &bytes, &sidecars, built, types) {
            return report(&error, json, 1);
        }
    } else if let Some(output) = output {
        let publication = sidecars
            .into_iter()
            .chain(types)
            .map(|(path, bytes)| (path, Some(bytes)));
        if let Err(error) = contract::publish_plan(Path::new(output), &bytes, publication) {
            return report(&error, json, 1);
        }
    } else {
        if let Some(types) = refresh {
            if let Err(error) = write_output(&declaration, types.as_bytes()) {
                return report(&error, json, 1);
            }
        }
    }
    if refresh.is_some() && !json {
        eprintln!("{declaration}: regenerated, since a source's signature changed (the types app.ts imports)");
    }
    if json {
        // A complete JSON value even on success, the warnings its only
        // entries; no prose on either stream.
        return report_all(session, &[], &warnings, true, 0);
    } else {
        println!(
            "{input}: {} slots, {} derives, {} resources, {} actions, {} nodes, {} regions, {} bytes",
            plan.slots.len(),
            plan.derives.len(),
            plan.resources.len(),
            plan.actions.len(),
            plan.nodes.len(),
            plan.regions.len(),
            bytes.len()
        );
        // Every use is inlined: name what the plan's size is made of.
        if let Some(map) = &map {
            let code = map.component_code_costs(&plan);
            let top: Vec<_> = code
                .iter()
                .take(5)
                .map(|(name, instances, bytes)| {
                    format!(
                        "{name}: {bytes} B ({instances} instance{})",
                        if *instances == 1 { "" } else { "s" }
                    )
                })
                .collect();
            println!(
                "  own plan code by component (shared bodies counted per use): {}",
                top.join(", ")
            );
            let costs = map.component_costs();
            if !costs.is_empty() {
                let top: Vec<String> = costs
                    .iter()
                    .take(5)
                    .map(|(name, uses, nodes)| format!("{name} {nodes} ({uses}×)"))
                    .collect();
                println!(
                    "  nodes by component, inlined uses included: {}",
                    top.join(", ")
                );
            }
        }
        print_warnings(session, &warnings);
    }
    ExitCode::SUCCESS
}

// A reader observes either complete output. Only a temporary file this
// invocation successfully created is removed on failure.
fn write_output(path: &str, bytes: &[u8]) -> Result<(), contract::CompileError> {
    let temporary = format!("{path}.{}.tmp", std::process::id());
    let refusal =
        |cause: std::io::Error| error("contract-output-write", cause.to_string(), Some(path));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(refusal)?;
    let written = file.write_all(bytes);
    drop(file);
    let result = written.and_then(|_| std::fs::rename(&temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map_err(refusal)
}

#[cfg(test)]
mod options_tests {
    use super::options;

    #[test]
    fn an_entry_takes_an_output_and_no_map() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(options(&args(&["a.contract", "--entry", "card", "-o", "card.plan"])).is_some());
        assert!(options(&args(&["a.contract", "--entry", "card"])).is_none());
        assert!(options(&args(&[
            "a.contract",
            "--entry",
            "card",
            "--map",
            "-o",
            "card.plan"
        ]))
        .is_none());
        assert!(options(&args(&["a.contract", "--skip-typecheck"])).is_none());
        assert!(options(&args(&["a.contract", "--dev", "--skip-typecheck"])).is_some());
    }
}
