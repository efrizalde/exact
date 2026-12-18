//! The reference page, `cli/REFERENCE.md`, rendered from the operation
//! table. A test holds the committed page equal to this.

use super::support::generated;
use exact_cli::table::{OPERATIONS, SECTIONS};
use exact_diag::catalog::reference_anchor;

#[test]
fn every_verb_is_in_one_section() {
    let mut anchors = std::collections::BTreeSet::from(
        [
            "exact",
            "Build for the web",
            "Terminal apps",
            "The Contract compiler",
            "Verbs by section",
        ]
        .map(reference_anchor),
    );
    for (title, verbs) in SECTIONS {
        assert!(
            !title.trim().is_empty(),
            "a `[[section]]` of cli/tables/operations.toml has an empty title"
        );
        let anchor = reference_anchor(title);
        assert!(
            !anchor.is_empty() && anchors.insert(anchor),
            "section `{title}` of cli/tables/operations.toml needs a unique heading anchor"
        );
        assert!(
            !verbs.is_empty(),
            "section `{title}` of cli/tables/operations.toml names no verb"
        );
    }
    let listed: Vec<&str> = SECTIONS
        .iter()
        .flat_map(|(_, verbs)| verbs.iter().copied())
        .collect();
    for op in OPERATIONS {
        assert!(
            anchors.insert(reference_anchor(op.verb)),
            "verb `{}` shares an anchor with another heading in cli/REFERENCE.md",
            op.verb
        );
        let sections = listed.iter().filter(|verb| **verb == op.verb).count();
        assert_eq!(
            sections, 1,
            "`{}` is in {sections} `[[section]]`s of cli/tables/operations.toml; list it in exactly one",
            op.verb
        );
    }
    assert_eq!(
        listed.len(),
        OPERATIONS.len(),
        "a `[[section]]` of cli/tables/operations.toml lists a verb that is no operation"
    );
}

#[test]
fn the_reference_page_is_current() {
    every_verb_is_in_one_section();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("REFERENCE.md");
    generated(&path, &page(), "cargo test -p exact-cli --test table");
}

fn page() -> String {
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
         See the [website guide](../web/AUTHORING.md).\n\n",
    );
    out.push_str(TERMINAL_AND_COMPILER);
    out.push_str("\n### Verbs by section\n\n");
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

const TERMINAL_AND_COMPILER: &str = "\
### Terminal apps

`exact tui dev terminal.contract app.ts` runs a terminal app with live reload, and \
`exact tui build terminal.contract app.ts -o my-app` writes it as one executable. Follow the \
[terminal guide](https://exact.expo.dev/docs/platforms/terminal) to install `exact-tui-build`, the runner for `exact tui`.

### The Contract compiler

`contract` compiles and inspects Contract files without a host. From the root of the checkout, run \
`cargo run --locked -p contract -- <verb>`. `contract --help` lists every verb.

| Verb | What it does |
| --- | --- |
| `contract build <file.contract> --json` | Compiles a file and its imports and prints the diagnostics. `[]` means there are none. |
| `contract vocab [<name>]` | Prints the [Contract lookup card](../contract/reference/CARD.md), or the entry for one function, tag, style or concept. |
| `contract migrate <file.contract>` | Rewrites the Exact 2 spellings in one file in place. See [Migrate from Exact 2](https://exact.expo.dev/docs/migrate#update-contract-files). |
| `contract forma check <app>` | Checks the app's design tokens. See [Forma's commands](https://exact.expo.dev/docs/learn/forma#commands). |
| `contract types <file.contract> [-o app.d.ts]` | Writes the TypeScript types of the file's data shapes. |
| `contract rust <file.contract> [-o shapes.rs]` | Writes the Rust structs of the file's data shapes. |
| `contract symbols <file.contract>` | Prints each definition and reference in the file and its imports, with its file, line and column, as JSON. |
| `contract preflight <app-directory> [--target <host>]` | Checks offline that `app.json` lists each package the app uses, with the grants, configuration and permissions it needs. |
| `contract verify <file.contract>` | Checks the properties in the app’s test file during tests and generated runs. See [State properties](https://exact.expo.dev/docs/learn/testing#state-properties). |
";

fn ids(names: &[&str]) -> String {
    names
        .iter()
        .map(|n| format!("[`{n}`](../diag/REFERENCE.md#{n})"))
        .collect::<Vec<_>>()
        .join(", ")
}
