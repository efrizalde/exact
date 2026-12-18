//! The one grammar, `exact <verb> [host] [target]`, read against the rows of
//! the operation table. Nothing here names a verb but `help`, which `--help`
//! runs. Every refusal is a diagnostic record with its fix.

use std::collections::BTreeMap;
use std::path::Path;

use exact_diag::{ids, Applicability, Diagnostic, Fix, Id, Range};
use exact_op::{Arg, Request};

use crate::spec::{ArgKind, ArgSpec, FlagSpec, OpSpec};

/// The rows and vocabulary the parser reads.
pub struct Grammar {
    pub ops: &'static [OpSpec],
    pub hosts: &'static [&'static str],
    pub global_flags: &'static [FlagSpec],
}

/// The command line as one text, `exact` and the arguments joined by spaces,
/// which is what a record's range in `command` counts bytes of.
pub struct CommandLine {
    pub argv: Vec<String>,
    pub text: String,
    starts: Vec<usize>,
}

/// The name a command line's ranges give as their file.
pub const COMMAND: &str = "command";

impl CommandLine {
    pub fn new(args: &[String]) -> CommandLine {
        let mut argv = vec!["exact".to_string()];
        argv.extend(args.iter().cloned());
        let mut text = String::new();
        let mut starts = Vec::new();
        for (i, arg) in argv.iter().enumerate() {
            if i > 0 {
                text.push(' ');
            }
            starts.push(text.len());
            text.push_str(arg);
        }
        CommandLine { argv, text, starts }
    }

    /// The range of argument `i` (0 is `exact`).
    pub fn token(&self, i: usize) -> Range {
        self.span(i, i)
    }

    /// The range from the start of argument `first` to the end of `last`.
    pub fn span(&self, first: usize, last: usize) -> Range {
        let start = self.starts[first];
        let end = self.starts[last] + self.argv[last].len();
        Range::in_text(COMMAND, &self.text, start, end)
    }

    /// The empty range at the end of the line, where a missing word goes.
    pub fn end(&self) -> Range {
        Range::in_text(COMMAND, &self.text, self.text.len(), self.text.len())
    }

    /// The command line without the given arguments.
    pub fn without(&self, drop: &[usize]) -> Vec<String> {
        self.argv
            .iter()
            .enumerate()
            .filter(|(i, _)| !drop.contains(i))
            .map(|(_, a)| a.clone())
            .collect()
    }

    /// The command line with argument `i` replaced.
    pub fn with(&self, i: usize, word: &str) -> Vec<String> {
        let mut argv = self.argv.clone();
        argv[i] = word.to_string();
        argv
    }
}

/// A usage refusal: what every one of them shares.
pub fn refusal(id: Id, message: String, range: Range) -> Diagnostic {
    Diagnostic::new(id, message)
        .range(range)
        .lost("Nothing ran.")
}

pub fn help_fix(verb: Option<&str>) -> Fix {
    let mut argv = vec!["exact", "help"];
    argv.extend(verb);
    let title = match verb {
        Some(v) => format!("See what `{v}` takes"),
        None => "List the verbs".to_string(),
    };
    Fix::command(title, Applicability::MachineApplicable, argv)
}

/// The word in `candidates` nearest to `word`, if it is near enough to be a
/// likely slip.
pub fn nearest<'a>(word: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let limit = (word.chars().count() / 3).max(1);
    candidates
        .into_iter()
        .map(|c| (distance(word, c), c))
        .filter(|&(d, _)| d <= limit)
        .min_by_key(|&(d, _)| d)
        .map(|(_, c)| c)
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1)
                .min(row[j] + 1)
                .min(diagonal + usize::from(ca != cb));
            diagonal = above;
        }
    }
    row[b.len()]
}

/// `word`, at argument `i`, names no verb of the table.
pub fn unknown_verb(grammar: &Grammar, line: &CommandLine, i: usize) -> Diagnostic {
    let word = &line.argv[i];
    let verbs: Vec<&str> = grammar.ops.iter().map(|o| o.verb).collect();
    let mut d = refusal(
        ids::CLI_UNKNOWN_VERB,
        format!("`{word}` is not a verb"),
        line.token(i),
    )
    .expected(format!("one of: {}", verbs.join(", ")))
    .actual(format!("`{word}`"));
    if let Some(guess) = nearest(word, verbs.iter().copied()) {
        d = d.fix(Fix::command(
            format!("Did you mean `{guess}`?"),
            Applicability::PossiblyWrong,
            line.with(i, guess),
        ));
    }
    d.fix(help_fix(None))
}

/// Longest declared verb, including table-declared subcommands.
fn operation(grammar: &Grammar, line: &CommandLine, at: usize) -> Option<&'static OpSpec> {
    grammar
        .ops
        .iter()
        .filter(|op| {
            op.verb
                .split(' ')
                .enumerate()
                .all(|(n, w)| line.argv.get(at + n).is_some_and(|a| a == w))
        })
        .max_by_key(|op| op.verb.len())
}

enum Token<'a> {
    Word(usize),
    Flag(usize, &'a str),
    /// A named argument: its first and last word, and its value unless it had none.
    Value(usize, usize, &'static ArgSpec, Option<String>),
}

type Args = BTreeMap<&'static str, Option<Arg>>;

/// The words of a command line. Only boolean flags may come before the verb, so the first
/// word is the verb; after it, a name the verb's row declares takes the next word as its
/// value, or the text after `=`.
fn tokens<'a>(grammar: &Grammar, line: &'a CommandLine) -> Vec<Token<'a>> {
    let dashed = |a: &str| a.starts_with('-') && a.len() > 1;
    let verb_at = (1..line.argv.len()).find(|&i| !dashed(&line.argv[i]));
    let op = verb_at.and_then(|v| operation(grammar, line, v));
    let (mut out, mut i) = (Vec::new(), 1);
    while i < line.argv.len() {
        let a = line.argv[i].as_str();
        let named = match (op, a.strip_prefix("--")) {
            (Some(op), Some(body)) if Some(i) > verb_at => {
                let (name, inline) = body
                    .split_once('=')
                    .map_or((body, None), |(n, v)| (n, Some(v)));
                (op.args.iter().find(|s| s.name == name)).map(|s| (s, inline.map(String::from)))
            }
            _ => None,
        };
        out.push(match named {
            Some((spec, Some(inline))) => Token::Value(i, i, spec, Some(inline)),
            Some((spec, None))
                if i + 1 < line.argv.len() && !declared(grammar, op, &line.argv[i + 1]) =>
            {
                i += 1;
                Token::Value(i - 1, i, spec, Some(line.argv[i].clone()))
            }
            Some((spec, None)) => Token::Value(i, i, spec, None),
            None if a == "-h" => Token::Flag(i, "help"),
            None if a.starts_with("--") && a.len() > 2 => Token::Flag(i, &a[2..]),
            None if dashed(a) => Token::Flag(i, a),
            None => Token::Word(i),
        });
        i += 1;
    }
    out
}

/// Whether a word is an option the verb's row or the table declares: never a value.
fn declared(grammar: &Grammar, op: Option<&OpSpec>, word: &str) -> bool {
    let name = word
        .strip_prefix("--")
        .map(|n| n.split('=').next().unwrap_or(n));
    let own = |name| {
        op.is_some_and(|op| takes_flag(grammar, op, name) || op.args.iter().any(|a| a.name == name))
    };
    word == "-h" || name.is_some_and(|n| own(n) || grammar.global_flags.iter().any(|f| f.name == n))
}

/// A value read as its declared type; a path must name a file under `cwd`.
fn read_arg(spec: &ArgSpec, value: &str, cwd: &Path) -> Result<Arg, String> {
    match (spec.kind, spec.range) {
        (ArgKind::String, _) => Ok(Arg::String(value.to_string())),
        (ArgKind::Integer, Some((min, max))) => match value.parse() {
            Ok(n) if (min..=max).contains(&n) => Ok(Arg::Integer(n)),
            _ => Err(format!("an integer from {min} to {max}")),
        },
        (ArgKind::Integer, None) => value.parse().map(Arg::Integer).or(Err("an integer".into())),
        (ArgKind::Path, _) if cwd.join(value).is_file() => Ok(Arg::Path(value.into())),
        (ArgKind::Path, _) => Err("a file that exists".into()),
    }
}

/// Each named argument's value, checked against its type; every refusal is pushed.
fn read_args(
    op: &OpSpec,
    line: &CommandLine,
    tokens: &[Token],
    asked_help: bool,
    cwd: &Path,
    errors: &mut Vec<Diagnostic>,
) -> Args {
    let mut args: Args = op.args.iter().map(|a| (a.name, None)).collect();
    let mut seen = std::collections::BTreeSet::new();
    for token in tokens {
        let Token::Value(first, last, spec, value) = token else {
            continue;
        };
        let (range, name) = (line.span(*first, *last), spec.name);
        let refuse = |id, message: String, expected: String| {
            refusal(id, message, range.clone())
                .expected(expected)
                .actual(format!("`{}`", line.argv[*first..=*last].join(" ")))
                .fix(help_fix(Some(op.verb)))
        };
        let expected = format!("`--{name} <{}>`", spec.kind.word());
        if !seen.insert(name) {
            let message = format!("`--{name}` is given twice");
            errors.push(refuse(ids::CLI_UNEXPECTED_ARGUMENT, message, expected));
        } else if let Some(value) = value {
            match read_arg(spec, value, cwd) {
                Ok(arg) => drop(args.insert(name, Some(arg))),
                Err(want) => {
                    let message = format!("`--{name}` takes {want}, not `{value}`");
                    errors.push(refuse(ids::CLI_ARGUMENT_MALFORMED, message, want));
                }
            }
        } else {
            let next = line
                .argv
                .get(*last + 1)
                .map(|w| format!("; `{w}` is an option"));
            let message = format!("`--{name}` needs a value{}", next.unwrap_or_default());
            errors.push(refuse(ids::CLI_MISSING_ARGUMENT, message, expected));
        }
    }
    for spec in op
        .args
        .iter()
        .filter(|a| a.required && !seen.contains(a.name))
    {
        if !asked_help {
            let message = format!("`{}` needs `--{}`", op.verb, spec.name);
            let d = refusal(ids::CLI_MISSING_ARGUMENT, message, line.end())
                .expected(op.usage())
                .actual(format!("`{}`", line.text))
                .fix(help_fix(Some(op.verb)));
            errors.push(d);
        }
    }
    args
}

/// Reads a command line. On success every host, target and flag in the
/// request is one its row declares.
pub fn parse(
    grammar: &Grammar,
    args: &[String],
    cwd: &Path,
) -> Result<(&'static OpSpec, Request), Vec<Diagnostic>> {
    let line = CommandLine::new(args);
    let mut tokens = tokens(grammar, &line);
    let words: Vec<usize> = tokens
        .iter()
        .filter_map(|t| {
            if let Token::Word(i) = t {
                Some(*i)
            } else {
                None
            }
        })
        .collect();
    let flags: Vec<(usize, &str)> = tokens
        .iter()
        .filter_map(|t| {
            if let Token::Flag(i, f) = t {
                Some((*i, *f))
            } else {
                None
            }
        })
        .collect();
    let asked_help = flags.iter().any(|&(_, f)| f == "help");
    let help_op = grammar
        .ops
        .iter()
        .find(|o| o.verb == "help")
        .expect("the build requires a help row");

    let Some(&verb_at) = words.first() else {
        if asked_help {
            let errors: Vec<Diagnostic> = flags
                .iter()
                .filter(|&&(_, name)| !takes_flag(grammar, help_op, name))
                .map(|&(at, _)| unknown_flag(grammar, help_op, &line, at))
                .collect();
            if !errors.is_empty() {
                return Err(errors);
            }
            let args = Args::new();
            return Ok((
                help_op,
                request(grammar, help_op, &line, (None, None), &flags, args, cwd),
            ));
        }
        let asked_version = flags.iter().any(|&(_, f)| f == "version");
        if asked_version {
            if let Some(version_op) = grammar.ops.iter().find(|o| o.verb == "version") {
                let rest: Vec<(usize, &str)> = flags
                    .iter()
                    .copied()
                    .filter(|&(_, name)| name != "version")
                    .collect();
                let errors: Vec<Diagnostic> = rest
                    .iter()
                    .filter(|&&(_, name)| !takes_flag(grammar, version_op, name))
                    .map(|&(at, _)| unknown_flag(grammar, version_op, &line, at))
                    .collect();
                if !errors.is_empty() {
                    return Err(errors);
                }
                let args = Args::new();
                return Ok((
                    version_op,
                    request(grammar, version_op, &line, (None, None), &rest, args, cwd),
                ));
            }
        }
        let d = refusal(
            ids::CLI_MISSING_VERB,
            "no verb was given".into(),
            line.end(),
        )
        .expected("`exact <verb> [host] [target]`")
        .actual(format!("`{}`", line.text))
        .fix(help_fix(None));
        return Err(vec![d]);
    };
    let Some(op) = operation(grammar, &line, verb_at) else {
        return Err(vec![unknown_verb(grammar, &line, verb_at)]);
    };
    // `--help` is refused for what any run of the verb is refused for (a host
    // it does not take, an extra word, a flag it does not have) but needs no
    // host or target.
    let mut errors = Vec::new();
    let mut rest = &words[op.verb.split(' ').count()..];
    let mut host = None;
    if let Some(&at) = rest.first() {
        if let Some(&name) = grammar.hosts.iter().find(|&&h| h == line.argv[at]) {
            rest = &rest[1..];
            if op.hosts.contains(&name) {
                host = Some(name);
            } else {
                errors.push(host_unsupported(op, &line, at, name));
            }
        }
    }
    let needs_host = !op.hosts.is_empty() && !op.engine && op.without_host.is_none();
    if host.is_none() && needs_host && errors.is_empty() && !asked_help {
        let d = refusal(
            ids::CLI_MISSING_ARGUMENT,
            format!("`{}` needs a host", op.verb),
            line.end(),
        )
        .expected(format!("one of: {}", op.hosts.join(", ")))
        .actual("no host".to_string())
        .fix(help_fix(Some(op.verb)));
        errors.push(d);
    }
    let mut target = None;
    if let Some(spec) = &op.target {
        if let Some((&at, more)) = rest.split_first() {
            target = Some(line.argv[at].clone());
            rest = more;
        } else if spec.required && !asked_help {
            let d = refusal(
                ids::CLI_MISSING_ARGUMENT,
                format!("`{}` needs <{}>", op.verb, spec.name),
                line.end(),
            )
            .expected(op.usage())
            .actual(format!("`{}`", line.text))
            .fix(help_fix(Some(op.verb)));
            errors.push(d);
        }
    }
    for spec in op.args.iter().filter(|a| a.positional) {
        if let Some((&at, more)) = rest.split_first() {
            tokens.push(Token::Value(at, at, spec, Some(line.argv[at].clone())));
            rest = more;
        }
    }
    if let (Some(&first), Some(&last)) = (rest.first(), rest.last()) {
        let extra: Vec<&str> = rest.iter().map(|&i| line.argv[i].as_str()).collect();
        let takes = if op.target.is_some() {
            "one target"
        } else {
            "no target"
        };
        let message = format!(
            "`{}` takes {takes}, but was given `{}`",
            op.verb,
            extra.join(" ")
        );
        let d = refusal(
            ids::CLI_UNEXPECTED_ARGUMENT,
            message,
            line.span(first, last),
        )
        .expected(op.usage())
        .actual(format!("`{}`", extra.join(" ")));
        errors.push(dropping(
            d,
            op,
            &line,
            rest,
            "Run it without the extra words",
        ));
    }
    for &(at, name) in &flags {
        if !takes_flag(grammar, op, name) {
            errors.push(unknown_flag(grammar, op, &line, at));
        }
    }
    let args = read_args(op, &line, &tokens, asked_help, cwd, &mut errors);
    if !errors.is_empty() {
        Err(errors)
    } else if asked_help {
        let target = Some(op.verb.to_string());
        let (line, flags) = (&line, &flags);
        let request = request(
            grammar,
            help_op,
            line,
            (None, target),
            flags,
            Args::new(),
            cwd,
        );
        Ok((help_op, request))
    } else {
        Ok((
            op,
            request(grammar, op, &line, (host, target), &flags, args, cwd),
        ))
    }
}

fn host_unsupported(op: &OpSpec, line: &CommandLine, at: usize, host: &str) -> Diagnostic {
    let (message, fact, expected) = if op.hosts.is_empty() && op.engine {
        let verb = op.verb;
        (
            format!("`{verb}` acts on the session's engine, and the session holds no `{host}`"),
            format!("the session holds no `{host}`"),
            "no host: the session's engine".to_string(),
        )
    } else if op.hosts.is_empty() {
        (
            format!("`{}` takes no host, and `{host}` is one", op.verb),
            format!("`{}` takes no host", op.verb),
            "no host".to_string(),
        )
    } else {
        let list = op.hosts.join(", ");
        (
            format!("`{}` does not run on `{host}`", op.verb),
            format!("`{}` runs on {list} only", op.verb),
            format!("one of: {list}"),
        )
    };
    let d = refusal(ids::CLI_HOST_UNSUPPORTED, message, line.token(at))
        .expected(expected)
        .actual(format!("`{host}`"))
        .host_fact(host, fact);
    if op.engine {
        // Without the host it acts on another app: a guess to read.
        let (title, argv) = ("Run it on the session's engine", line.without(&[at]));
        let fix = Fix::command(title, Applicability::PossiblyWrong, argv);
        d.fix(fix).fix(help_fix(Some(op.verb)))
    } else if op.hosts.is_empty() {
        dropping(d, op, line, &[at], "Run it without the host")
    } else {
        d.fix(help_fix(Some(op.verb)))
    }
}

/// Adds the fix that drops arguments: machine-applicable unless the verb
/// changes files, when it is a guess to read and the help comes first.
fn dropping(
    d: Diagnostic,
    op: &OpSpec,
    line: &CommandLine,
    drop: &[usize],
    title: &str,
) -> Diagnostic {
    let fix = |level| Fix::command(title, level, line.without(drop));
    if op.writes() {
        d.fix(fix(Applicability::PossiblyWrong))
            .fix(help_fix(Some(op.verb)))
    } else {
        d.fix(fix(Applicability::MachineApplicable))
    }
}

fn takes_flag(grammar: &Grammar, op: &OpSpec, name: &str) -> bool {
    grammar
        .global_flags
        .iter()
        .chain(op.flags)
        .any(|f| f.name == name)
}

fn unknown_flag(grammar: &Grammar, op: &OpSpec, line: &CommandLine, at: usize) -> Diagnostic {
    let word = &line.argv[at];
    let names: Vec<&str> = grammar
        .global_flags
        .iter()
        .chain(op.flags)
        .map(|f| f.name)
        .collect();
    let listed: Vec<String> = names.iter().map(|n| format!("--{n}")).collect();
    let bare = word.trim_start_matches('-');
    let mut d = refusal(
        ids::CLI_UNKNOWN_FLAG,
        format!("`{word}` is not a flag of `{}`", op.verb),
        line.token(at),
    )
    .expected(format!("one of: {}", listed.join(", ")))
    .actual(format!("`{word}`"));
    if let Some(guess) = nearest(bare, names.iter().copied()) {
        let argv = line.with(at, &format!("--{guess}"));
        d = d.fix(Fix::command(
            format!("Did you mean `--{guess}`?"),
            Applicability::PossiblyWrong,
            argv,
        ));
    }
    d.fix(help_fix(Some(op.verb)))
}

fn request(
    grammar: &Grammar,
    op: &'static OpSpec,
    line: &CommandLine,
    (host, target): (Option<&'static str>, Option<String>),
    given: &[(usize, &str)],
    args: Args,
    cwd: &Path,
) -> Request {
    let flags: BTreeMap<&'static str, bool> = grammar
        .global_flags
        .iter()
        .chain(op.flags)
        .map(|f| (f.name, given.iter().any(|&(_, g)| g == f.name)))
        .collect();
    Request {
        verb: op.verb,
        host,
        target,
        flags,
        args,
        argv: line.argv.clone(),
        cwd: cwd.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{Cancellation, Progress, TargetSpec};
    use exact_op::Outcome;

    fn nothing(_: &Request) -> Outcome {
        Outcome::default()
    }

    fn op(
        verb: &'static str,
        hosts: &'static [&'static str],
        target: Option<TargetSpec>,
    ) -> OpSpec {
        OpSpec {
            verb,
            summary: "s",
            description: "d",
            handler: nothing,
            hosts,
            engine: false,
            without_host: None,
            target,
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

    static GRAMMAR: std::sync::LazyLock<Grammar> = std::sync::LazyLock::new(|| {
        let ops: &'static [OpSpec] = Box::leak(Box::new([
            op("help", &[], None),
            op("version", &[], None),
            op(
                "run",
                &["web", "ios"],
                Some(TargetSpec {
                    name: "app",
                    required: false,
                    help: "h",
                }),
            ),
        ]));
        Grammar {
            ops,
            hosts: &["web", "ios", "watchos"],
            global_flags: &[FlagSpec {
                name: "help",
                help: "h",
            }],
        }
    });

    fn parse_line(line: &str) -> Result<Request, Vec<String>> {
        let args: Vec<String> = line.split_whitespace().skip(1).map(String::from).collect();
        parse(&GRAMMAR, &args, Path::new("."))
            .map(|(_, r)| r)
            .map_err(|ds| ds.into_iter().map(|d| d.id).collect())
    }

    #[test]
    fn a_verb_with_hosts_reads_its_host_then_its_target() {
        let r = parse_line("exact run ios shop").unwrap();
        assert_eq!((r.host, r.target.as_deref()), (Some("ios"), Some("shop")));
    }

    #[test]
    fn a_verb_with_hosts_needs_one() {
        assert_eq!(
            parse_line("exact run").unwrap_err(),
            ["cli.missing-argument"]
        );
        assert_eq!(
            parse_line("exact run shop").unwrap_err(),
            ["cli.missing-argument"]
        );
    }

    #[test]
    fn a_host_the_row_does_not_name_is_refused_by_name() {
        let args: Vec<String> = ["run", "watchos"].map(String::from).to_vec();
        let errors = parse(&GRAMMAR, &args, Path::new(".")).unwrap_err();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].id, "cli.host-unsupported");
        assert_eq!(errors[0].message, "`run` does not run on `watchos`");
        assert_eq!(errors[0].host_fact.as_ref().unwrap().host, "watchos");
    }

    #[test]
    fn every_problem_in_a_command_is_reported() {
        let errors = parse_line("exact help ios extra --nope").unwrap_err();
        assert_eq!(
            errors,
            [
                "cli.host-unsupported",
                "cli.unexpected-argument",
                "cli.unknown-flag"
            ]
        );
    }

    #[test]
    fn help_flag_runs_help_for_the_verb() {
        let r = parse_line("exact run --help").unwrap();
        assert_eq!((r.verb, r.target.as_deref()), ("help", Some("run")));
    }

    #[test]
    fn version_flag_runs_version_verb() {
        let r = parse_line("exact --version").unwrap();
        assert_eq!((r.verb, r.target.as_deref()), ("version", None));
    }

    #[test]
    fn help_is_refused_for_what_the_verb_is_refused_for_but_needs_no_host() {
        assert_eq!(parse_line("exact run --help").unwrap().verb, "help");
        assert_eq!(
            parse_line("exact run watchos --help").unwrap_err(),
            ["cli.host-unsupported"]
        );
        assert_eq!(
            parse_line("exact run ios shop extra --help").unwrap_err(),
            ["cli.unexpected-argument"]
        );
        assert_eq!(
            parse_line("exact --help --nope").unwrap_err(),
            ["cli.unknown-flag"]
        );
    }

    #[test]
    fn nearest_finds_a_slip_and_nothing_else() {
        assert_eq!(nearest("verison", ["help", "version"]), Some("version"));
        assert_eq!(nearest("deploy", ["help", "version"]), None);
    }
}
