use super::*;

/// An app with one `app.ts` source beside the host's account source, and its plan.
fn app() -> (tempfile::TempDir, Vec<u8>) {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.ts"),
        "export const appSource = () => ({state: 'local'});\n",
    )
    .unwrap();
    let plan = contract::compile(
        "type Account = {\n  state: string,\n}\ncomponent App:\n  resource account = exactAccount() as shape Account\n  resource own = appSource() as shape Account\n  view:\n    text account.state + own.state\n",
    )
    .unwrap()
    .encode();
    (app, plan)
}

type Keep = fn(
    &mut Option<Compiled>,
    Result<(Execution, Compiled), String>,
    bool,
    Duration,
) -> Result<Execution, BuildFailure>;

/// A build that succeeded and opened, but past its deadline, is refused; the next runtime
/// builds again. Bundles counted by that runtime.
#[cfg(debug_assertions)]
fn over_deadline(keep: Keep) -> Result<usize, String> {
    let (app, plan) = app();
    let counts = Counts::default();
    let options = Options {
        counts: counts.clone(),
        ..Options::default()
    };
    let slot = Mutex::new(None);
    let over = Execution::prepare_with(
        app.path(),
        &plan,
        &options,
        &slot,
        Deadline::expire_now,
        keep,
    );
    if !matches!(over, Err(BuildFailure::Deadline(_))) {
        return Err("the build over its deadline was not refused".into());
    }
    let next = Execution::prepare(app.path(), &plan, &options, &slot);
    if next.is_err() || slot.lock().unwrap().is_none() {
        return Err("the next runtime did not build and keep its bytecode".into());
    }
    match counts.read().bundles {
        1 => Err("the build over its deadline was kept: the next runtime reused it".into()),
        bundles => Ok(bundles),
    }
}

#[cfg(debug_assertions)]
#[test]
fn a_build_over_its_deadline_is_not_kept() {
    assert_eq!(over_deadline(Execution::keep), Ok(2));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_build_kept_before_its_deadline_is_read_is_refused() {
    let kept_first: Keep = |held, built, expired, limit| {
        let (execution, compiled) = built.map_err(BuildFailure::Invalid)?;
        *held = Some(compiled);
        match expired {
            true => Err(BuildFailure::Deadline(limit)),
            false => Ok(execution),
        }
    };
    let why = over_deadline(kept_first).unwrap_err();
    assert!(why.contains("the next runtime reused it"), "{why}");
    println!("{why}");
}

#[test]
fn native_bundle_selects_app_exports_beside_host_account_sources() {
    if Tools::resolve().is_err() {
        return;
    }
    let (app, plan) = app();
    for mode in [
        BuildMode::Release,
        BuildMode::Development {
            skip_typecheck: false,
        },
    ] {
        let options = Options {
            mode,
            ..Options::default()
        };
        let deadline = Deadline::new(options.bundle_timeout);
        let compiled = Compiled::build(app.path(), &plan, &options, &deadline).unwrap();
        let execution = Execution::open(&compiled, &options).unwrap();
        assert_eq!(
            execution.carrier.source_names().collect::<Vec<_>>(),
            ["appSource"]
        );
    }
}

#[test]
fn execution_preserves_source_error_code_across_stateless_reply() {
    let plan = contract::compile(
        r#"component App:
  resource syncItem = syncCode() as shape string else empty()
  resource asyncItem = asyncCode() as shape string else empty()
  resource plainItem = plainError() as shape string else empty()
  resource badItem = badCode() as shape string else empty()
  view:
    text syncItem + asyncItem + plainItem + badItem
"#,
    )
    .unwrap();
    let ibc = exact_js_ibex_compile::compile_module(
        "app.ts",
        r#"
        export function syncCode(): string {
            const err = new Error("sync") as Error & { code: string };
            err.code = "XX000";
            throw err;
        }
        export async function asyncCode(): Promise<string> {
            await null;
            const err = new Error("async") as Error & { code: string };
            err.code = "23505";
            throw err;
        }
        export function plainError(): string { throw new Error("plain"); }
        export function badCode(): string {
            const err = new Error("bad") as Error & { code: string };
            err.code = "bad code";
            throw err;
        }
        "#,
    )
    .unwrap();
    let options = Options::default();
    let compiled = Compiled {
        plan,
        bytecode: ibc.bytes,
    };
    let mut execution = Execution::open(&compiled, &options).unwrap();
    let empty_args = exact_plan::Value::list(vec![]).to_bytes();
    for (key, source, expected_code) in [
        (1, "syncCode", Some("XX000")),
        (2, "asyncCode", Some("23505")),
        (3, "plainError", None),
        (4, "badCode", None),
    ] {
        let reply = execution.run(
            &Asked {
                key,
                source: source.into(),
                args: empty_args.clone(),
            },
            &options,
        );
        match reply {
            Reply::Called(Err(failure)) => {
                assert_eq!(failure.kind, CallFailureKind::Unavailable, "{source}");
                assert_eq!(
                    failure.source_code.as_deref(),
                    expected_code,
                    "{source}: {failure:?}"
                );
                assert_eq!(failure.failure_code(), expected_code.unwrap_or("error"));
            }
            other => panic!("{source}: expected Called(Err), got {other:?}"),
        }
    }
}
