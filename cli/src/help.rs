//! `--help` at every level, rendered from the rows of the operation table.

use crate::spec::OpSpec;
use crate::table::{GLOBAL_FLAGS, GLOBAL_REFUSALS, HOSTS, OPERATIONS};

fn flag_lines(out: &mut String, flags: &[crate::spec::FlagSpec]) {
    let width = flags.iter().map(|f| f.name.len()).max().unwrap_or(0) + 2;
    for f in flags {
        out.push_str(&format!(
            "  {:<width$}  {}\n",
            format!("--{}", f.name),
            f.help
        ));
    }
}

/// `exact help`.
pub fn top() -> String {
    let mut out = String::from("exact: Exact's one command.\n\nUsage: exact <verb> [host] [target] [--flag]...\n\nVerbs:\n");
    let width = OPERATIONS.iter().map(|o| o.verb.len()).max().unwrap_or(0);
    for op in OPERATIONS {
        out.push_str(&format!("  {:<width$}  {}\n", op.verb, op.summary));
    }
    out.push_str(&format!(
        "\nHosts: {}. Each verb's help names the hosts it runs on.\n\nFlags, for every verb:\n",
        HOSTS.join(", ")
    ));
    flag_lines(&mut out, GLOBAL_FLAGS);
    out.push_str(
        "\nExit codes: 0 pass, 1 findings, 2 usage, 3 environment, 4 internal error.\n\
         `exact help <verb>` describes a verb; `exact ops` prints the table with its schemas.\n",
    );
    out
}

/// `exact help <verb>`.
pub fn verb(op: &OpSpec) -> String {
    let mut out = format!(
        "exact {}: {}\n\nUsage: {}\n\n{}\n\n",
        op.verb,
        op.summary,
        op.usage(),
        op.description
    );
    let hosts = op.hosts.join(", ");
    out.push_str(&match (op.hosts.is_empty(), op.engine, op.without_host) {
        (true, false, _) => "Hosts: none; it takes no host.\n".to_string(),
        (true, true, _) => "Hosts: the session's engine.\n".to_string(),
        (false, false, Some(action)) => {
            format!("Hosts: {hosts}; optional (with none, {action}).\n")
        }
        (false, engine, _) => {
            let none = [" it needs one", " or none, for the session's engine"][engine as usize];
            format!("Hosts: {hosts};{none}.\n")
        }
    });
    match &op.target {
        Some(t) => {
            let need = if t.required { "required" } else { "optional" };
            out.push_str(&format!("Target: <{}>, {need}. {}\n", t.name, t.help));
        }
        None => out.push_str("Target: none.\n"),
    }
    if !op.args.is_empty() {
        out.push_str("Arguments:\n");
        for a in op.args {
            let need = if a.required { "required" } else { "optional" };
            let name = if a.positional {
                format!("<{}>", a.name)
            } else {
                format!("--{} <{}>", a.name, a.kind.word())
            };
            out.push_str(&format!("  {name}  {need}. {}\n", a.help));
        }
    }
    if !op.flags.is_empty() {
        out.push_str("Flags:\n");
        flag_lines(&mut out, op.flags);
    }
    let globals: Vec<String> = GLOBAL_FLAGS
        .iter()
        .map(|f| format!("--{}", f.name))
        .collect();
    out.push_str(&format!("Global flags: {}.\n", globals.join(", ")));
    let effects: Vec<&str> = op.side_effects.iter().map(|s| s.word()).collect();
    out.push_str(&format!(
        "Side effects: {}.\nProgress: {}. Cancellation: {}.\n",
        if effects.is_empty() {
            "none".to_string()
        } else {
            effects.join(", ")
        },
        op.progress.word(),
        op.cancellation.word(),
    ));
    let own: Vec<&str> = op.refusals.iter().map(|id| id.name).collect();
    if !own.is_empty() {
        out.push_str(&format!(
            "Refusals: {}, and the parser's.\n",
            own.join(", ")
        ));
    } else {
        out.push_str("Refusals: the parser's.\n");
    }
    out.push_str("`exact explain <id>` explains a refusal.\n");
    out
}

/// The parser's refusals, which every verb can return.
pub fn parser_refusals() -> Vec<&'static str> {
    GLOBAL_REFUSALS.iter().map(|id| id.name).collect()
}

/// The bytes of `exact help` and every `exact help <verb>`, counted
/// against the table's budget (P17).
pub fn total_bytes() -> usize {
    top().len() + OPERATIONS.iter().map(|op| verb(op).len()).sum::<usize>()
}
