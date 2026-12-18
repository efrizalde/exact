//! The reference page, `cli/REFERENCE.md`, rendered from the operation
//! table. A test holds the committed page equal to this.

use exact_cli::table::SECTIONS;
use exact_diag::catalog::reference_anchor;

pub(super) fn page() -> String {
    let mut out = String::from(
        "# exact: command reference\n\n\
         Generated from `cli/tables/operations.toml`; do not edit. `exact help <verb>` prints a verb's \
         entry and `exact ops <verb> --json` its input and output schemas. Refusals are explained in \
         [the diagnostic reference](../diag/REFERENCE.md).\n\n### exact\n\n```text\n",
    );
    out.push_str(&exact_cli::help::top());
    out.push_str(&format!(
        "```\n\nThe parser's refusals, for every verb: {}.\n",
        ids(&exact_cli::help::parser_refusals())
    ));
    out.push_str(
        "\n### Build for the web\n\nRun `exact --static-web build APP --out DIRECTORY` to publish a site. \
         See the [website guide](../web/AUTHORING.md).\n\n### Verbs by section\n\n",
    );
    for (title, verbs) in SECTIONS {
        let links: Vec<_> = verbs
            .iter()
            .map(|v| format!("[`{v}`](#{})", reference_anchor(v)))
            .collect();
        let anchor = reference_anchor(title);
        out.push_str(&format!("- [{title}](#{anchor}): {}\n", links.join(", ")));
    }
    for (title, verbs) in SECTIONS {
        out.push_str(&format!("\n## {title}\n"));
        for verb in *verbs {
            let op = exact_cli::operation(verb)
                .expect("a test checks that every section's verbs are operations");
            let output: serde_json::Value =
                serde_json::from_str(op.output).expect("the build checks it is JSON");
            out.push_str(&format!(
                "\n### `{}`\n\n```text\n{}```\n\nIts result, when it passes:\n\n```json\n{}\n```\n",
                op.verb,
                exact_cli::help::verb(op),
                serde_json::to_string_pretty(&output).expect("JSON"),
            ));
        }
    }
    out
}

fn ids(names: &[&str]) -> String {
    names
        .iter()
        .map(|n| format!("[`{n}`](../diag/REFERENCE.md#{n})"))
        .collect::<Vec<_>>()
        .join(", ")
}
