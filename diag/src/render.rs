//! A record's text for a terminal: what a person acts on, which never
//! contradicts the JSON form.

use std::fmt::Write;

use crate::{Action, Class, Diagnostic, Range, Severity};

/// The record and its consequences, indented under it.
pub fn render(d: &Diagnostic) -> String {
    let mut out = String::new();
    render_into(&mut out, d, 0);
    out
}

/// A command's arguments as one line a shell reads back the same way.
pub fn render_argv(argv: &[String]) -> String {
    argv.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ")
}

fn quote(arg: &str) -> String {
    let plain = !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c));
    if plain {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', "'\\''"))
    }
}

fn at(range: &Range) -> String {
    format!("{}:{}:{}", range.file, range.line, range.column)
}

pub(crate) fn class_word(class: Class) -> &'static str {
    match class {
        Class::Finding => "finding",
        Class::Usage => "usage",
        Class::Environment => "environment",
        Class::Internal => "internal",
    }
}

fn render_into(out: &mut String, d: &Diagnostic, depth: usize) {
    let pad = "  ".repeat(depth);
    let severity = match d.severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
    };
    let title = crate::catalog::find(&d.id).map_or("", |e| e.id.title);
    let class = class_word(d.class);
    let _ = writeln!(out, "{pad}{severity}[{}] {class}: {title}", d.id);
    let _ = writeln!(out, "{pad}  {}", d.message);
    let mut line = |label: &str, value: &str| {
        let _ = writeln!(out, "{pad}  {label:<9} {value}");
    };
    if let Some(r) = &d.range {
        line("at", &format!("{} (bytes {}..{})", at(r), r.start, r.end));
    }
    if let Some(expected) = &d.expected {
        let already_shown = d
            .message
            .strip_suffix(expected.as_str())
            .is_some_and(|before| before.ends_with(". "));
        if !already_shown {
            line("expected", expected);
        }
    }
    if let Some(v) = &d.actual {
        line("actual", v);
    }
    if let Some(v) = &d.lost {
        line("lost", v);
    }
    if let Some(h) = &d.host_fact {
        line("host", &format!("{}: {}", h.host, h.fact));
    }
    for r in &d.related {
        line("related", &format!("{}: {}", at(&r.range), r.note));
    }
    for fix in &d.fixes {
        let level = fix.applicability.describe();
        match &fix.action {
            Action::Command { argv } => {
                line(
                    "fix",
                    &format!("{}: {} [{level}]", fix.title, render_argv(argv)),
                );
            }
            Action::Edit { files } => {
                line("fix", &format!("{} [{level}]", fix.title));
                for file in files {
                    line("", &format!("  edit {} at {}", file.file, file.revision));
                    for r in &file.replacements {
                        let text = serde_json::to_string(&r.text).expect("a string is JSON");
                        line("", &format!("    {}..{} -> {text}", r.start, r.end));
                    }
                }
            }
        }
    }
    line("doc", &d.doc);
    for c in &d.consequences {
        render_into(out, c, depth + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Applicability;

    #[test]
    fn an_expected_value_can_also_end_the_message() {
        let mut item = Diagnostic::new(crate::ids::CHECK_FINDING, "Width must be at least 24");
        item.expected = Some("24".into());
        assert!(render(&item).lines().any(|line| {
            line.trim_start()
                .strip_prefix("expected")
                .is_some_and(|v| v.trim() == "24")
        }));
    }

    #[test]
    fn arguments_with_spaces_or_quotes_are_quoted() {
        let argv = ["exact", "fix", "a b.json", "it's"].map(String::from);
        assert_eq!(render_argv(&argv), "exact fix 'a b.json' 'it'\\''s'");
    }

    #[test]
    fn a_range_inside_a_character_is_clamped_to_its_start() {
        let r = Range::in_text("f", "[\"é", 3, 9);
        assert_eq!((r.start, r.end, r.line, r.column), (2, 4, 1, 3));
    }

    #[test]
    fn an_edit_shows_its_revision_and_each_replacement() {
        let fix = crate::Fix::edit(
            "Rename it",
            Applicability::MachineApplicable,
            vec![crate::FileEdit {
                file: "src/a.ts".into(),
                revision: "sha256:abc".into(),
                replacements: vec![crate::Replacement {
                    start: 4,
                    end: 5,
                    text: "x\n".into(),
                }],
            }],
        );
        let d = Diagnostic::new(crate::ids::FIX_EDIT_INVALID, "m").fix(fix);
        let text = render(&d);
        for want in [
            "error[fix.edit-invalid] finding: An edit does not fit its file",
            "src/a.ts",
            "sha256:abc",
            "4..5",
            "\"x\\n\"",
        ] {
            assert!(text.contains(want), "{want} is not in\n{text}");
        }
    }
}
