//! Host selection for session verbs (LLP 1172.025 A2a) and other verbs with optional hosts.
use exact_cli::parse::{parse, Grammar};
use exact_cli::spec::{Cancellation, OpSpec, Progress, TargetSpec};
use exact_diag::Applicability;
use exact_op::{Outcome, Request};
use std::path::Path;

fn nothing(_: &Request) -> Outcome {
    Outcome::default()
}

/// A session verb that takes a test id, aimed at `hosts` or at the engine.
fn session(verb: &'static str, hosts: &'static [&'static str]) -> OpSpec {
    let target = TargetSpec {
        name: "test-id",
        required: true,
        help: "h",
    };
    OpSpec {
        verb,
        summary: "s",
        description: "d",
        handler: nothing,
        hosts,
        engine: true,
        without_host: None,
        target: Some(target),
        flags: &[],
        args: &[],
        side_effects: &[],
        progress: Progress::None,
        cancellation: Cancellation::Instant,
        refusals: &[],
        output: "{}",
        refused: None,
    }
}

fn line(words: &str) -> Result<Request, Vec<exact_diag::Diagnostic>> {
    let ops: &'static [OpSpec] = Box::leak(Box::new([
        OpSpec {
            engine: false,
            target: None,
            ..session("help", &[])
        },
        session("show", &["web"]),
        session("press", &[]),
    ]));
    let grammar = Grammar {
        ops,
        hosts: &["web", "ios"],
        global_flags: &[],
    };
    let args: Vec<String> = words.split_whitespace().map(String::from).collect();
    parse(&grammar, &args, Path::new(".")).map(|(_, r)| r)
}

#[test]
fn a_session_verb_with_no_host_acts_on_the_engine_and_takes_a_host_its_row_names() {
    let r = line("show list").unwrap();
    assert_eq!((r.host, r.target.as_deref()), (None, Some("list")));
    let r = line("show web list").unwrap();
    assert_eq!((r.host, r.target.as_deref()), (Some("web"), Some("list")));
    assert_eq!(line("press row-1").unwrap().host, None);
}

#[test]
fn a_host_the_session_cannot_hold_is_refused_by_name() {
    let errors = line("press ios row-1").unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].id, "cli.host-unsupported");
    let message = "`press` acts on the session's engine, and the session holds no `ios`";
    assert_eq!(errors[0].message, message);
    assert_eq!(errors[0].host_fact.as_ref().unwrap().host, "ios");
    assert_eq!(
        errors[0].fixes[0].applicability,
        Applicability::PossiblyWrong
    );
    let errors = line("show ios list").unwrap_err();
    assert_eq!(errors[0].message, "`show` does not run on `ios`");
}

/// The parser hands each accepted host to the session. The record reader
/// uses the engine, and the selection pair also serves the web carrier.
#[test]
fn session_rows_take_the_hosts_they_list() {
    let session_rows = exact_cli::table::OPERATIONS.iter().filter(|o| o.engine);
    let listed: Vec<(&str, usize)> = session_rows.map(|o| (o.verb, o.hosts.len())).collect();
    assert_eq!(listed.len(), 23, "{listed:?}");
    for op in exact_cli::table::OPERATIONS.iter().filter(|op| op.engine) {
        let hosts: &[&str] = match op.verb {
            "record" => &[],
            "select" | "deselect" | "undo" => &["web"],
            _ => &["web", "ios"],
        };
        assert_eq!(op.hosts, hosts, "{}", op.verb);
    }

    let run = |words: &[&str]| {
        let words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        exact_cli::run(&words, Path::new("."))
    };
    let envelope = run(&["record", "web", "2"]);
    assert_eq!(envelope.findings[0].id, "cli.host-unsupported");
    let message = "`record` acts on the session's engine, and the session holds no `web`";
    assert_eq!(envelope.findings[0].message, message);
    let missing_session = if cfg!(unix) {
        "session.no-app"
    } else {
        "cli.host-unsupported"
    };
    let envelope = run(&["open", "web", "/"]);
    assert_eq!(envelope.findings[0].id, missing_session);
    let envelope = run(&["set-token", "web", "note.ink", "--value", "#fff"]);
    assert_eq!(envelope.findings[0].id, missing_session);
}

#[test]
fn help_and_input_schemas_explain_each_optional_host() {
    for (verb, action) in [
        ("check", "checks Contract and skips target admission"),
        ("build", "builds for the web"),
        ("dev", "serves the app interactively"),
    ] {
        let op = exact_cli::operation(verb).unwrap();
        let help = exact_cli::help::verb(op);
        let host = &exact_cli::schema::input(op)["properties"]["host"];
        assert!(help.contains(action), "{verb}: {help}");
        assert!(
            host["description"].as_str().unwrap().contains(action),
            "{verb}: {host}"
        );
    }
}
