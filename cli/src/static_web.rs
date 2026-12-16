use exact_static_web as web;
use std::path::PathBuf;

fn build(args: &[String], json: bool) -> Result<exact_op::Envelope, String> {
    let options = parse(args)?;
    let revision = exact_cli::build_why::revision()?;
    let recording = web::build_record::Recording {
        toolchain: &revision,
        previous: options.previous.as_deref(),
    };
    let recording = Some(&recording);
    Ok(if let Some(embed) = &options.embed {
        web::build_recorded_embed(&options.build, embed, recording)
    } else if options.agent_manifest {
        web::build_recorded_with_agent_manifest(&options.build, recording)
    } else if json {
        web::build_recorded(&options.build, recording)
    } else {
        web::build_recorded_with_measure(&options.build, recording, web::Measure::RawOnly)
    })
}

pub fn main() {
    let given: Result<Vec<String>, _> = std::env::args_os()
        .skip(2)
        .map(|s| s.into_string())
        .collect();
    let args = given.as_deref().unwrap_or_default();
    let json = args.iter().any(|s| s == "--json");
    let mut envelope = match &given {
        Ok(args) => build(args, json).unwrap_or_else(web::usage),
        Err(_) => web::usage("Arguments must be UTF-8"),
    };
    let include_closure = args.iter().any(|s| s == "--closure");
    if !include_closure {
        if let Some(obj) = envelope.result.as_object_mut() {
            obj.remove("closure");
        }
    }
    envelope.receipt.argv = given.unwrap_or_default();
    let output = if json {
        serde_json::to_string(&envelope).expect("An operation envelope serializes")
    } else {
        let mut text = format!("{}: {}", envelope.verdict.word(), envelope.text);
        for finding in &envelope.findings {
            text.push_str(&format!("\n{}", exact_diag::render(finding)));
        }
        text
    };
    use std::io::Write;
    if let Err(error) = writeln!(std::io::stdout().lock(), "{output}") {
        eprintln!("Cannot write the build result: {error}");
        std::process::exit(3);
    }
    std::process::exit(envelope.exit_code);
}

pub(super) struct Options {
    build: exact_static_web::Build,
    previous: Option<PathBuf>,
    agent_manifest: bool,
    embed: Option<exact_static_web::EmbedBuild>,
}

pub(super) fn parse(args: &[String]) -> Result<Options, String> {
    if args.first().map(String::as_str) != Some("build") {
        return Err("Expected build APP --out DIRECTORY".into());
    }
    let app = args
        .get(1)
        .filter(|s| !s.starts_with('-'))
        .ok_or("Expected an app directory")?;
    let mut out = None;
    let mut fragment = None;
    let mut previous = None;
    let mut development = false;
    let mut json = false;
    let mut closure = false;
    let mut agent_manifest = false;
    let mut embed_flag = false;
    let mut history: Option<String> = None;
    let mut element: Option<String> = None;
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--dev" if !development => development = true,
            "--json" if !json => json = true,
            "--closure" if !closure => closure = true,
            "--agent-manifest" if !agent_manifest => agent_manifest = true,
            "--embed" if !embed_flag => embed_flag = true,
            flag @ ("--out" | "--fragment" | "--previous" | "--history" | "--element") => {
                i += 1;
                let value = args
                    .get(i)
                    .filter(|s| !s.starts_with('-'))
                    .ok_or_else(|| format!("{flag} needs a value"))?;
                let slot = match flag {
                    "--out" => &mut out,
                    "--fragment" => &mut fragment,
                    "--previous" => &mut previous,
                    "--history" => &mut history,
                    _ => &mut element,
                };
                if slot.replace(value.clone()).is_some() {
                    return Err(format!("{flag} is repeated"));
                }
            }
            flag => return Err(format!("Unexpected argument {flag}")),
        }
        i += 1;
    }
    if agent_manifest && fragment.is_some() {
        return Err("--agent-manifest cannot be combined with --fragment".into());
    }
    if embed_flag && fragment.is_some() {
        return Err("--embed cannot be combined with --fragment".into());
    }
    if embed_flag && agent_manifest {
        return Err("--embed cannot be combined with --agent-manifest".into());
    }
    if element.is_some() && !embed_flag {
        return Err("--element requires --embed".into());
    }
    let history_mode = match history.as_deref() {
        None => {
            if embed_flag {
                exact_static_web::route_embed::HistoryMode::Memory
            } else {
                exact_static_web::route_embed::HistoryMode::Document
            }
        }
        Some("document") => exact_static_web::route_embed::HistoryMode::Document,
        Some("memory") => {
            if !embed_flag {
                return Err("--history memory requires --embed".into());
            }
            exact_static_web::route_embed::HistoryMode::Memory
        }
        Some("hash") => {
            if !embed_flag {
                return Err("--history hash requires --embed".into());
            }
            exact_static_web::route_embed::HistoryMode::Hash
        }
        Some(other) => {
            return Err(format!(
                "Unknown --history mode {other:?}; expected document, memory, or hash"
            ));
        }
    };
    let embed = embed_flag.then_some(exact_static_web::EmbedBuild {
        history: history_mode,
        custom_element: element,
    });
    Ok(Options {
        build: exact_static_web::Build {
            app: PathBuf::from(app),
            out: PathBuf::from(out.ok_or("Expected --out DIRECTORY")?),
            development,
            fragment,
        },
        previous: previous.map(PathBuf::from),
        agent_manifest,
        embed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(args: &[&str]) -> Vec<String> {
        args.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn text_build_skips_compressed_sizes() {
        let temp = tempfile::tempdir().unwrap();
        let out = temp.path().join("site");
        let app = concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/hello");
        let result = build(&s(&["build", app, "--out", out.to_str().unwrap()]), false).unwrap();
        assert_eq!(result.exit_code, 0);
        let file = result.result["files"][0].as_object().unwrap();
        assert!(!file.contains_key("brotli"));
    }

    #[test]
    fn embed_history_and_element_cli_flags_validate_cleanly_1212_002() {
        let mem = parse(&s(&["build", "app", "--out", "dist", "--embed"])).unwrap();
        assert_eq!(
            mem.embed,
            Some(exact_static_web::EmbedBuild {
                history: exact_static_web::route_embed::HistoryMode::Memory,
                custom_element: None,
            })
        );
        let hash = parse(&s(&[
            "build",
            "app",
            "--out",
            "dist",
            "--embed",
            "--history",
            "hash",
            "--element",
            "x-notes",
        ]))
        .unwrap();
        assert_eq!(
            hash.embed,
            Some(exact_static_web::EmbedBuild {
                history: exact_static_web::route_embed::HistoryMode::Hash,
                custom_element: Some("x-notes".into()),
            })
        );
        // W1: --history memory without --embed is refused!
        assert!(parse(&s(&[
            "build",
            "app",
            "--out",
            "dist",
            "--history",
            "memory"
        ]))
        .is_err());
        // Mutual exclusions:
        assert!(parse(&s(&[
            "build",
            "app",
            "--out",
            "dist",
            "--embed",
            "--fragment",
            "root"
        ]))
        .is_err());
        assert!(parse(&s(&[
            "build",
            "app",
            "--out",
            "dist",
            "--embed",
            "--agent-manifest"
        ]))
        .is_err());
        assert!(parse(&s(&[
            "build",
            "app",
            "--out",
            "dist",
            "--json",
            "--closure"
        ]))
        .is_ok());
        assert!(parse(&s(&[
            "build",
            "app",
            "--out",
            "dist",
            "--element",
            "x-notes"
        ]))
        .is_err());
    }
}
