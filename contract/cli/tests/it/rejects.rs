//! The reject fixtures (`contract/corpus/rejects.txt`, LLP 1004 D6): each is
//! refused with exactly its diagnostic id, and the compiler diagnostic page
//! (`contract/reference/DIAGNOSTICS.md`) shows the first fixture of each id.

use super::corpus::Schedule;
use contract_syntax::fmt::format_canonical;

struct Reject {
    id: String,
    source: String,
}

fn rejects() -> Vec<Reject> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../corpus/rejects.txt");
    let text = std::fs::read_to_string(path).unwrap();
    let lines: Vec<_> = text.lines().collect();
    lines
        .split(|line| *line == "---")
        .map(|case| {
            let mut lines = case
                .iter()
                .copied()
                .filter(|l| !l.starts_with('#'))
                .skip_while(|l| l.trim().is_empty());
            let head = lines.next().unwrap_or_default();
            let id = head.strip_prefix("== ").unwrap_or_else(|| {
                panic!("expected `== <id>` at the start of a fixture, got `{head}`")
            });
            let source: Vec<_> = lines.collect();
            assert!(
                !source.iter().any(|line| line.starts_with("== ")),
                "missing `---` after fixture `{id}`"
            );
            Reject {
                id: id.into(),
                source: source.join("\n") + "\n",
            }
        })
        .collect()
}

fn refusal(source: &str) -> Option<(String, String)> {
    match contract::compile(source) {
        Err(error) => Some((error.id.clone(), error.to_string())),
        Ok(plan) => match contract::bake(plan, Schedule) {
            Err(error @ contract::BakeError::Lint { id, .. }) => {
                Some((id.into(), error.to_string()))
            }
            Err(error) => panic!("unexpected bake failure for {source:?}: {error}"),
            Ok(_) => None,
        },
    }
}

#[test]
fn reject_fixtures_are_refused_by_exactly_their_id() {
    let rejects = rejects();
    for reject in &rejects {
        let (id, report) =
            refusal(&reject.source).unwrap_or_else(|| panic!("fixture `{}` compiled", reject.id));
        assert_eq!(
            id, reject.id,
            "fixture `{}` was refused as `{id}`: {report}",
            reject.id
        );
    }
    assert!(rejects.len() >= 275, "{} reject fixtures", rejects.len());
}

const SECTIONS: &[(&str, &str)] = &[
    ("Syntax", "syntax-"),
    ("Types", "type-"),
    ("Analysis", "analyze-"),
    ("Routes", "route-"),
    ("Lowering", "lower-"),
    ("Imports and blocks", "contract-"),
    ("First frame", "bake-"),
];

fn shown(reject: &Reject) -> (String, String) {
    if let Ok(source) = format_canonical(&reject.source) {
        if let Some((id, report)) = refusal(&source) {
            if id == reject.id {
                return (source, report);
            }
        }
    }
    let (id, report) = refusal(&reject.source).expect("expected a refused example");
    assert_eq!(id, reject.id, "{report}");
    (reject.source.clone(), report)
}

fn page(rejects: &[Reject]) -> String {
    let mut out = String::from(
        "# Compiler diagnostic reference\n\n\
         For a [`check.finding`](../../diag/REFERENCE.md#check.finding) message such as \
         `[type-unknown-name] unknown name`, look up the ID in brackets. In the output of \
         `contract build app.contract --json`, look for the `id` field. If `exact check` \
         reports the ID directly, as it does for `analyze-read-after-assign`, see the \
         [diagnostic reference](../../diag/REFERENCE.md#compiler).\n\n\
         This reference is generated from `contract/corpus/rejects.txt`. Each entry shows \
         the first example for that ID and the report from compiling the source text \
         or baking the first frame. The report includes the line and column when available.\n\n\
         Choose a section by ID prefix.\n\n",
    );
    for (title, prefix) in SECTIONS {
        let anchor = title.to_lowercase().replace(' ', "-");
        out.push_str(&format!("- [{title}](#{anchor}): `{prefix}*`\n"));
    }
    for (title, prefix) in SECTIONS {
        out.push_str(&format!("\n## {title}\n"));
        if *prefix == "bake-" {
            out.push_str(
                "\n`exact check` catches the unknown page field during compilation. \
                 The viewport, transport and MIDI examples pass that check and fail when \
                 `contract::bake` prepares the first frame.\n",
            );
        }
        let mut seen = std::collections::BTreeSet::new();
        for reject in rejects.iter().filter(|r| r.id.starts_with(prefix)) {
            if !seen.insert(&reject.id) {
                continue;
            }
            let (source, report) = shown(reject);
            let context = match reject.id.as_str() {
                "lower-native-attr" => "This example assumes `app.json` lists `ghostty-terminal` \
                    in `modules`. Without that declaration, the build reports `bake-unknown-module` first.\n\n",
                "contract-use-unresolved" => "This example passes source text to `contract::compile` \
                    without a file path. When you build a file, the compiler resolves the import \
                    relative to that file.\n\n",
                _ => "",
            };
            out.push_str(&format!(
                "\n### `{}`\n\n{context}```contract\n{source}```\n\n```text\n{}\n```\n",
                reject.id,
                report.trim_end()
            ));
        }
    }
    out
}

#[test]
fn the_compiler_diagnostic_page_is_current() {
    let rejects = rejects();
    for reject in &rejects {
        assert!(
            SECTIONS
                .iter()
                .any(|(_, prefix)| reject.id.starts_with(prefix)),
            "`{}` needs a section in SECTIONS",
            reject.id
        );
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../reference/DIAGNOSTICS.md");
    let page = page(&rejects);
    if std::env::var_os("EXACT_BLESS").is_some() {
        std::fs::write(path, &page).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        committed == page,
        "contract/reference/DIAGNOSTICS.md is not what contract/corpus/rejects.txt gives; \
         regenerate it with `EXACT_BLESS=1 cargo test -p contract --test behavior rejects::`"
    );
}
