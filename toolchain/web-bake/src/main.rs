mod selection;

use exact_plan::Plan;
use exact_static_web::{rust_snapshot, RustBakeEntry, RustBakeRefusal};
use exact_web_bake::{Module, Refusal, Work};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, Read, Write},
    path::Path,
};

fn protocol(error: impl std::fmt::Display) -> RustBakeRefusal {
    RustBakeRefusal::new("web.rust-bake-protocol", error.to_string())
}

fn line(output: &mut impl Write, value: &Value) -> Result<(), RustBakeRefusal> {
    serde_json::to_writer(&mut *output, value).map_err(protocol)?;
    output.write_all(b"\n").map_err(protocol)
}

fn convert(error: Refusal) -> RustBakeRefusal {
    RustBakeRefusal {
        id: error.id.into(),
        detail: error.detail,
        source: error.source,
    }
}

fn source_names(entry: &RustBakeEntry<'_>) -> BTreeSet<String> {
    entry
        .names()
        .iter()
        .map(|name| (*name).to_owned())
        .collect()
}

fn build_app(
    mut args: impl Iterator<Item = String>,
    mut compile: impl FnMut(&Path, bool) -> Result<Plan, RustBakeRefusal>,
    mut build: impl FnMut(&Path, &str, &BTreeSet<String>) -> Result<(), RustBakeRefusal>,
) -> Result<(), RustBakeRefusal> {
    let usage = || protocol("Expected exact-web-bake build APP [PACKAGE SOURCE...]");
    let app = args.next().ok_or_else(usage)?;
    let app = Path::new(&app).canonicalize().map_err(protocol)?;
    if let Some(package) = args.next() {
        let names: BTreeSet<_> = args.collect();
        if names.is_empty() {
            return Err(usage());
        }
        return build(&app, &package, &names);
    }
    let manifest: Value =
        serde_json::from_reader(File::open(app.join("app.json")).map_err(protocol)?)
            .map_err(protocol)?;
    let Some(package) = manifest["rust"]["module"]["package"].as_str() else {
        return Ok(());
    };
    let entry = app.join("app.contract");
    for development in [false, true] {
        let plan = compile(&entry, development)?;
        match RustBakeEntry::new(&plan) {
            Ok(entry) => build(&app, package, &source_names(&entry))?,
            // A plan with no source has no source to attach to the refusal.
            Err(error) if error.id == "web.rust-bake-plan" && error.source.is_none() => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn compile_publication(entry: &Path, development: bool) -> Result<Plan, RustBakeRefusal> {
    contract::compile_path_mapped_with_omissions(entry, development)
        .map(|(plan, _)| plan)
        .map_err(|errors| protocol(contract::format_compile_errors(&errors)))
}

#[test]
fn build_prepares_the_rust_sources_selected_in_each_publication_mode() {
    use std::fs;

    let directory = tempfile::tempdir().unwrap();
    let app = directory.path().canonicalize().unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Mode selection","app":{"id":"org.exact.test.mode","name":"Mode selection"},"rust":{"module":{"package":"mode-data"}}}"#,
    )
    .unwrap();
    let entry = app.join("app.contract");
    let no_data = "component App\n  view\n    main\n      text \"No data\"\n";
    fs::write(&entry, no_data).unwrap();
    let source = |name| {
        format!(
            "component App\n  resource answer = {name}(\"b\") as shape number\n  view\n    main\n      text \"${{answer}}\"\n",
        )
    };

    for release in [None, Some("releaseAnswer")] {
        let mut selections = Vec::new();
        build_app(
            [app.to_str().unwrap().to_owned()].into_iter(),
            |path, development| {
                assert_eq!(path, entry);
                let selected = if development {
                    Some("developmentAnswer")
                } else {
                    release
                };
                let text = selected.map_or_else(|| no_data.to_owned(), source);
                let mut session = contract::CompileSession::new();
                session.set_contract_overlay(path, text);
                session
                    .compile_path_mapped_with_omissions(path, development)
                    .map(|(plan, _)| plan)
                    .map_err(|errors| protocol(contract::format_compile_errors(&errors)))
            },
            |path, package, names| {
                assert_eq!(path, app);
                assert_eq!(package, "mode-data");
                selections.push(names.clone());
                Ok(())
            },
        )
        .unwrap();
        let expected: Vec<_> = release
            .into_iter()
            .chain(["developmentAnswer"])
            .map(|name| BTreeSet::from([name.to_owned()]))
            .collect();
        assert_eq!(selections, expected);
    }
}

fn plan(
    input: &mut impl Read,
    output: &mut impl Write,
    mut args: impl Iterator<Item = String>,
    fold: bool,
) -> Result<(), RustBakeRefusal> {
    let usage = || protocol("Expected exact-web-bake plan or queries with APP PACKAGE");
    let app = args.next().ok_or_else(usage)?;
    let package = args.next().ok_or_else(usage)?;
    if args.next().is_some() {
        return Err(usage());
    }
    let mut bytes = Vec::new();
    input.read_to_end(&mut bytes).map_err(protocol)?;
    let plan = Plan::decode(&bytes).map_err(protocol)?;
    drop(bytes);
    let entry = RustBakeEntry::new(&plan)?;
    let names = source_names(&entry);
    #[cfg(debug_assertions)]
    let started = std::time::Instant::now();
    #[cfg(debug_assertions)]
    let trace = std::env::var_os("EXACT_WEB_BAKE_TRACE").is_some();
    let work = Work::default();
    let wasm =
        selection::build(Path::new(&app), &package, &names, &work, false).map_err(convert)?;
    let module = Module::compile(&wasm, &work).map_err(convert)?;
    #[cfg(debug_assertions)]
    if trace {
        eprintln!("{}", json!({"wasm": wasm.len(), "sources": names}));
    }
    let mut batch = module.batch(&work);
    let baked = entry.evaluate(|request| {
        let answer = batch.evaluate(request).map_err(convert)?;
        #[cfg(debug_assertions)]
        if trace {
            let request = exact_plan::Value::from_bytes(request)
                .map_err(|error| protocol(format!("{error:?}")))?;
            eprintln!(
                "{}",
                json!({"tuple": format!("{request:?}"), "answer_bytes": answer.len()})
            );
        }
        exact_plan::Value::from_bytes(&answer).map_err(|error| {
            RustBakeRefusal::new(
                "web.rust-bake-reply",
                format!("Expected exactly one plan value: {error:?}"),
            )
        })
    })?;
    batch.finish().map_err(convert)?;
    #[cfg(debug_assertions)]
    if trace {
        eprintln!(
            "{}",
            json!({"work": work.counts(), "elapsed_us": started.elapsed().as_micros()})
        );
    }
    let plan = if fold { entry.fold(baked)? } else { baked };
    line(output, &json!(format!("{:x}", Sha256::digest(&wasm))))?;
    output.write_all(&plan.encode()).map_err(protocol)?;
    output.flush().map_err(protocol)
}

fn snapshot(
    output: &mut impl Write,
    mut args: impl Iterator<Item = String>,
) -> Result<(), RustBakeRefusal> {
    let usage = || protocol("Expected exact-web-bake snapshot APP");
    let app = Path::new(&args.next().ok_or_else(usage)?)
        .canonicalize()
        .map_err(protocol)?;
    if args.next().is_some() {
        return Err(usage());
    }
    let package = &rust_snapshot::package(&app)?
        .ok_or_else(|| protocol("Declare rust.module.package in app.json"))?;
    let plan = contract::CompileSession::new()
        .compile_path_ported_for_target(&app.join("app.contract"), "linux")
        .map_err(|errors| protocol(contract::format_compile_errors(&errors)))?;
    let contract::PortCompiled::Ordinary(plan, _) = plan else {
        return Err(protocol("Snapshots require an ordinary plan"));
    };
    let entry = RustBakeEntry::new(&plan)?;
    let inputs = rust_snapshot::inputs(&app, package)?;
    let work = Work::default();
    let wasm =
        selection::build(&app, package, &source_names(&entry), &work, true).map_err(convert)?;
    let module = Module::compile(&wasm, &work).map_err(convert)?;
    let mut batch = module.batch(&work);
    let data = rust_snapshot::prepare(&entry, inputs.clone(), &wasm, |request| {
        batch.evaluate(request).map_err(convert)
    })?;
    batch.finish().map_err(convert)?;
    if rust_snapshot::inputs(&app, package)? != inputs {
        return Err(protocol("Rust inputs changed during preparation"));
    }
    output.write_all(&data).map_err(protocol)?;
    output.flush().map_err(protocol)
}

fn main() -> std::process::ExitCode {
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    let mut stdin = io::stdin().lock();
    let mut args = std::env::args().skip(1);
    let result = match args.next().as_deref() {
        Some("snapshot") => snapshot(&mut stdout, args),
        Some("plan") => plan(&mut stdin, &mut stdout, args, true),
        Some("queries") => plan(&mut stdin, &mut stdout, args, false),
        Some("build") => {
            let work = Work::default();
            build_app(args, compile_publication, |app, package, names| {
                selection::build(app, package, names, &work, false)
                    .map(|_| ())
                    .map_err(convert)
            })
        }
        _ => Err(protocol(
            "Expected exact-web-bake plan APP PACKAGE, queries APP PACKAGE, build APP or snapshot APP",
        )),
    };
    if let Err(error) = result {
        let _ = serde_json::to_writer(&mut stdout, &error)
            .and_then(|_| stdout.write_all(b"\n").map_err(serde_json::Error::io));
        let _ = stdout.flush();
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
