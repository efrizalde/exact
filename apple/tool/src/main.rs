use exact_apple_tool::{
    build::{self, Options},
    envelope, envelope_of,
    launch::Command,
    Failure, Result,
};
use exact_diag::ids;
use exact_op::Outcome;
use std::time::Instant;

const USAGE: &str =
    "exact-apple-tool <prebuild|build> <simulator|device> [--app <name|path>] [--manifest-id] [development] [reference] [core|core-seed|tier2], prebuild host, test host, test simulator, stage device core <directory>, or launch device core <core-identifier> <core-seed-identifier>";

enum AppTarget {
    Named(String),
    Path(String, std::path::PathBuf),
}

fn parse_app_target(raw: &str) -> Result<AppTarget> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(Failure::usage(
            ids::CLI_UNEXPECTED_ARGUMENT,
            "--app requires a non-empty app name or .contract path",
        ));
    }
    let path = std::path::Path::new(trimmed);
    if trimmed.ends_with(".contract") {
        let app_name = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("app")
            .to_owned();
        return Ok(AppTarget::Path(app_name, path.to_path_buf()));
    }
    if trimmed.contains("..") || trimmed.contains('/') || trimmed.contains('\\') {
        return Err(Failure::usage(
            ids::CLI_UNEXPECTED_ARGUMENT,
            format!(
                "invalid app name {trimmed:?}; pass an apps/<name> folder name or a .contract path"
            ),
        ));
    }
    Ok(AppTarget::Named(trimmed.to_owned()))
}

fn operation(args: &[String]) -> Result<Outcome> {
    if let Some(command) = Command::of(args) {
        return command.run(args);
    }
    if args == ["prebuild", "host"] {
        build::prebuild_host()?;
        return Ok(Outcome::new(
            serde_json::json!({"prebuilt": true}),
            "The optimized host inputs are prebuilt.",
        ));
    }
    if args == ["test", "host"] {
        let inputs = build::prebuild_host()?;
        let status = std::process::Command::new(&inputs.check)
            .arg(&inputs.session)
            .arg(&inputs.development)
            .status()
            .map_err(|e| format!("run {}: {e}; rerun prebuild host", inputs.check.display()))?;
        if !status.success() {
            return Err(format!("input-check refused the optimized host inputs ({status})").into());
        }
        return Ok(Outcome::new(
            serde_json::json!({"checked": true}),
            "The optimized host inputs pass input-check.",
        ));
    }
    if let Some(verb @ ("pack-dev-sim" | "pack-dev-device")) = args.first().map(String::as_str) {
        let Some(out) = args.get(1) else {
            return Err(Failure::usage(
                ids::CLI_MISSING_ARGUMENT,
                format!("{verb} requires an output directory: exact-apple-tool {verb} <out> [--commit <40-hex>]"),
            ));
        };
        let commit = if args.get(2).map(String::as_str) == Some("--commit") {
            args.get(3).cloned().ok_or_else(|| {
                Failure::usage(
                    ids::CLI_MISSING_ARGUMENT,
                    "--commit requires a 40-hex commit",
                )
            })?
        } else {
            exact_apple_tool::run("git", &exact_apple_tool::strings(&["rev-parse", "HEAD"]))?
                .trim()
                .to_string()
        };
        let manifest = if verb == "pack-dev-sim" {
            build::dev_host::pack_dev_sim(std::path::Path::new(out), &commit)?
        } else {
            build::dev_host::pack_dev_device(std::path::Path::new(out), &commit)?
        };
        return Ok(Outcome::new(
            serde_json::json!({ "manifest": manifest.display().to_string(), "commit": commit }),
            format!(
                "Packed unsigned {} host at {}",
                &verb[5..],
                manifest.display()
            ),
        ));
    }
    let simulator = match args.get(1).map(String::as_str) {
        Some("simulator") => true,
        Some("device") => false,
        Some(other) => {
            return Err(Failure::usage(
                ids::CLI_UNEXPECTED_ARGUMENT,
                format!("{other} is not a target; use {USAGE}"),
            ))
        }
        None => {
            return Err(Failure::usage(
                ids::CLI_MISSING_ARGUMENT,
                format!("name a target: {USAGE}"),
            ))
        }
    };
    let verb = args.first().map(String::as_str);
    let mut app_target: Option<AppTarget> = None;
    let mut flags: Vec<&str> = Vec::new();
    let mut i = 2;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--app" {
            if verb != Some("build") {
                return Err(Failure::usage(
                    ids::CLI_UNEXPECTED_ARGUMENT,
                    format!("--app is only supported with `build`; use {USAGE}"),
                ));
            }
            if app_target.is_some() {
                return Err(Failure::usage(
                    ids::CLI_UNEXPECTED_ARGUMENT,
                    "pass --app at most once",
                ));
            }
            let Some(value) = args.get(i + 1) else {
                return Err(Failure::usage(
                    ids::CLI_MISSING_ARGUMENT,
                    "--app requires an app name or .contract path",
                ));
            };
            app_target = Some(parse_app_target(value)?);
            i += 2;
            continue;
        }
        if ![
            "development",
            "reference",
            "core",
            "core-seed",
            "tier2",
            "--ibex-carrier",
            "--manifest-id",
        ]
        .contains(&arg)
        {
            return Err(Failure::usage(
                ids::CLI_UNKNOWN_FLAG,
                format!(
                    "unknown Apple build option {arg}; use --app <name|path>, development, reference, core, core-seed, tier2, --manifest-id or --ibex-carrier"
                ),
            ));
        }
        flags.push(arg);
        i += 1;
    }
    if flags.contains(&"--manifest-id") {
        if verb == Some("build") && simulator && flags.len() == 2 && flags.contains(&"core") {
            if let Some(AppTarget::Path(name, path)) = app_target {
                return build::outcome(&build::build_simulator_app(&name, &path)?);
            }
        }
        return Err(Failure::usage(
            ids::CLI_UNEXPECTED_ARGUMENT,
            "use --manifest-id with build simulator core --app <path/to/app.contract>",
        ));
    }
    match verb {
        Some("prebuild") => {
            if flags.contains(&"--ibex-carrier") {
                build::prebuild_ibex_carrier(simulator)?;
                Ok(Outcome::new(
                    serde_json::json!({"prebuilt": true, "ibexCarrier": true}),
                    "The opt-in ibex-carrier archives are prebuilt.",
                ))
            } else {
                build::prebuild(simulator)?;
                Ok(Outcome::new(
                    serde_json::json!({"prebuilt": true}),
                    "The Rust catalogue is prebuilt.",
                ))
            }
        }
        Some("build") => {
            let named = |name: &str| flags.contains(&name);
            let options = Options {
                simulator,
                development: named("development"),
                reference: named("reference"),
            };
            // `core` builds on the incremental core, beside the default build;
            // `core-seed` is that build with the current engine in the core's place.
            // Each refuses `reference`, which builds an app with no engine.
            let product = match (named("core"), named("core-seed"), named("tier2"), app_target) {
                (true, true, _, _) | (true, _, true, _) | (_, true, true, _) => {
                    return Err(Failure::usage(
                        ids::CLI_UNEXPECTED_ARGUMENT,
                        "core, core-seed and tier2 are distinct builds; name one",
                    ))
                }
                (_, _, _, Some(_)) if options.reference => {
                    return Err(Failure::usage(
                        ids::CLI_UNEXPECTED_ARGUMENT,
                        "--app cannot combine with reference",
                    ))
                }
                (_, _, true, Some(_)) => {
                    return Err(Failure::usage(
                        ids::CLI_UNEXPECTED_ARGUMENT,
                        "tier2 builds apps/tier2-text directly; omit --app (other apps auto-promote Tier-2 when needed)",
                    ))
                }
                (true, false, false, None) => build::build_core(options)?,
                (false, true, false, None) => build::build_core_seed(options)?,
                (false, false, true, None) => build::build_tier2(options)?,
                (false, false, false, None) => build::build(options)?,
                (true, false, false, Some(AppTarget::Named(name))) => {
                    build::build_app_core(options, &name)?
                }
                (true, false, false, Some(AppTarget::Path(name, path))) => {
                    build::build_app_core_from(options, &name, &path)?
                }
                (false, true, false, Some(AppTarget::Named(name))) => {
                    build::build_app_core_seed(options, &name)?
                }
                (false, true, false, Some(AppTarget::Path(_, _))) => {
                    return Err(Failure::usage(
                        ids::CLI_UNEXPECTED_ARGUMENT,
                        "core-seed accepts an in-tree --app <name>, not a custom path",
                    ))
                }
                (false, false, false, Some(AppTarget::Named(name))) => {
                    build::build_app(options, &name)?
                }
                (false, false, false, Some(AppTarget::Path(name, path))) => {
                    build::build_app_from(options, &name, &path)?
                }
            };
            build::outcome(&product)
        }
        Some("test") if simulator && args.len() == 2 => exact_apple_tool::qualify(),
        _ => Err(Failure::usage(
            ids::CLI_UNKNOWN_VERB,
            format!("unknown Apple operation; use {USAGE}"),
        )),
    }
}

fn main() {
    let started = Instant::now();
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = operation(&args);
    let value = match Command::of(&args) {
        Some(command) => {
            let argv = command.template().into_iter().map(String::from).collect();
            envelope_of(command.verb(), argv, started, result)
        }
        None => {
            let verb = args.first().cloned().unwrap_or_else(|| "build".into());
            envelope(&verb, started, result)
        }
    };
    println!(
        "{}",
        serde_json::to_string(&value).expect("envelope serializes")
    );
    // What a person reads follows the envelope, so it ends the terminal's output.
    let lines = value.result["lines"].as_array();
    for line in lines.into_iter().flatten().filter_map(|l| l.as_str()) {
        eprintln!("{line}");
    }
    std::process::exit(value.exit_code);
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
