//! Hostless replay commands use the same positional host names as the CLI parser.
use exact_diag::Applicability;
use exact_op::{Outcome, Request};
use serde_json::Value;

pub fn test(request: &Request) -> Outcome {
    exact_session::cli::test_with_builder(request, crate::APP_BUILDER)
}

pub fn verify(request: &Request) -> Outcome {
    with_replays(exact_session::cli::verify(request))
}

pub fn wait(request: &Request) -> Outcome {
    with_replays(exact_session::cli::wait(request))
}

fn with_replays(mut outcome: Outcome) -> Outcome {
    outcome.next.extend(replays(&outcome.result));
    outcome
}

fn replay_argv(input: &str) -> Option<Vec<String>> {
    let positional =
        |s: &str| (s == "-" || !s.starts_with('-')) && !crate::table::HOSTS.contains(&s);
    if input == "back" {
        return Some(vec!["exact".into(), "back".into()]);
    }
    let (op, arg) = input.split_once(' ')?;
    let mut argv = vec!["exact".into(), op.into()];
    match op {
        "open" if positional(arg) => argv.push(arg.into()),
        "press" if positional(arg) && !arg.starts_with("node ") => argv.push(arg.into()),
        "clock" => {
            let ms: f64 = arg.strip_prefix('+')?.parse().ok()?;
            (ms.is_finite() && ms >= 0.).then_some(())?;
            argv.push(arg.into());
        }
        "type" => {
            // The journal writes the text as a JSON string. A test ID can contain spaces.
            let (target, text) = arg.match_indices(" \"").find_map(|(i, _)| {
                serde_json::from_str::<String>(&arg[i + 1..])
                    .ok()
                    .map(|text| (&arg[..i], text))
            })?;
            let target = positional(target).then_some(target)?;
            argv.extend([target.into(), format!("--text={text}")]);
        }
        _ => return None,
    }
    argv.iter().all(|arg| !arg.contains('\0')).then_some(argv)
}

/// A counterexample gets replay commands only when every input can be repeated by name.
fn replays(result: &Value) -> Vec<exact_op::Next> {
    let claims = ["claims", "properties"]
        .into_iter()
        .flat_map(|k| result[k].as_array().into_iter().flatten());
    let mut next = vec![];
    for claim in claims.filter(|c| c["verdict"] == "false") {
        let inputs = claim["counterexample"]["inputs"]
            .as_array()
            .into_iter()
            .flatten();
        let commands: Option<Vec<_>> = inputs.map(|value| replay_argv(value.as_str()?)).collect();
        let fact = claim["fact"].as_str().unwrap_or_default();
        let why = format!(
            "replays the {fact} counterexample from launch, in a session with no other journal"
        );
        next.extend(commands.into_iter().flatten().map(|argv| exact_op::Next {
            argv,
            why: why.clone(),
            applicability: Applicability::None,
        }));
    }
    next
}

#[cfg(test)]
mod tests {
    use super::replay_argv;

    #[test]
    fn hostless_replays_require_a_positional_target_and_an_os_argument() {
        for input in [
            "press web",
            "press --help",
            r#"type ios "x""#,
            r#"type title "\u0000""#,
        ] {
            assert!(replay_argv(input).is_none(), "{input}");
        }
        assert_eq!(replay_argv("press -").unwrap(), ["exact", "press", "-"]);
    }
}
