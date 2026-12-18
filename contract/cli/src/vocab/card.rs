//! The vocabulary card, printed by `contract vocab` with no name (LLP 1116.010 D1),
//! generated from the function roster, grammar tables, component calls, test-step
//! table, session commands and symbols. `card.md` supplies only the prose those tables do
//! not carry. Tests hold its examples and the generated card to those declarations and
//! a 12 KB cap.

use contract::functions::{self, Function};
use std::collections::BTreeMap;

const SOURCE: &str = include_str!("card.md");
const TESTS: &str = include_str!("../../../reference/docs/recipes/tests.md");
const HELP: &str = include_str!("../../../reference/operations.txt");

/// A section of `card.md`: its body, after `## <name>`.
fn section(name: &str) -> &'static str {
    SOURCE
        .split("\n## ")
        .skip(1)
        .find_map(|s| {
            let (head, body) = s.split_once('\n')?;
            (head.trim() == name).then_some(body.trim())
        })
        .unwrap_or_else(|| panic!("card.md has no section `{name}`"))
}

/// `name: text` lines of the `functions` section.
fn overrides() -> BTreeMap<&'static str, &'static str> {
    section("functions")
        .lines()
        .filter_map(|l| l.split_once(": "))
        .collect()
}

/// One function's line: the grammar's call and the roster's result (else the
/// type its rule opens with), or the card's own words in its place or after it.
fn function_line(f: &Function, over: &BTreeMap<&str, &str>) -> String {
    let words = over.get(f.name.as_str());
    if let Some(text) = words.filter(|t| !t.starts_with('(')) {
        return (*text).to_owned();
    }
    let row = &f.rows[0];
    let call = row.call.replace('`', "");
    let signature = f.signature.as_deref().unwrap_or_default();
    let mut result = signature
        .rsplit_once(" -> ")
        .map_or("", |(_, r)| r)
        .to_owned();
    if result == "any" {
        let head = row.rule.split([';', ':']).next().unwrap_or_default();
        if head.starts_with('`') && head.ends_with('`') {
            result = head.replace('`', "");
        }
    }
    let mut line = format!("{call} -> {result}");
    if let Some(text) = words {
        line += &format!("  {text}");
    }
    line
}

/// Every standard function's line, in name order, and the intrinsics' calls.
pub fn function_lines() -> (Vec<String>, String) {
    let over = overrides();
    let (mut standard, intrinsic): (Vec<Function>, Vec<Function>) = functions::functions()
        .into_iter()
        .partition(|f| f.signature.is_some());
    standard.sort_by_key(|f| f.name.to_lowercase());
    let lines = standard.iter().map(|f| function_line(f, &over)).collect();
    let intrinsics = intrinsic
        .iter()
        .filter_map(|f| f.rows.first())
        .map(|r| r.call.replace('`', ""))
        .collect::<Vec<_>>()
        .join("  ");
    (lines, intrinsics)
}

/// A `tags` line: the tags, their attributes, their events.
pub struct TagLine {
    pub tags: Vec<&'static str>,
    pub attrs: Vec<&'static str>,
    pub events: Vec<&'static str>,
}

pub fn tag_lines() -> Vec<TagLine> {
    let words = |s: Option<&'static str>| s.unwrap_or_default().split_whitespace().collect();
    section("tags")
        .lines()
        .map(|l| {
            let mut cells = l.split('|');
            TagLine {
                tags: words(cells.next()),
                attrs: words(cells.next()),
                events: words(cells.next()),
            }
        })
        .collect()
}

/// The test steps: the first cell of each row of the recipe's table.
pub fn steps() -> Vec<String> {
    TESTS
        .lines()
        .skip_while(|l| !l.starts_with("| Step |"))
        .skip(2)
        .take_while(|l| l.starts_with('|'))
        .map(|l| {
            let cell = l.trim_start_matches('|').split(" | ").next().unwrap_or(l);
            cell.trim().replace('`', "")
        })
        .collect()
}

/// The session's commands: the `Ops` block of `contract/reference/operations.txt`.
pub fn operations() -> String {
    let start = HELP
        .find("Ops      ")
        .expect("operations.txt has the session's commands");
    let block = &HELP[start..];
    let end = block.find("`,").expect("the operations end the text");
    block[..end].replacen("Ops      ", "ops: ", 1)
}

/// The `exact:content` parts, each as its call.
pub fn part_calls() -> Vec<(String, String)> {
    super::PARTS
        .iter()
        .flat_map(|(_, source)| source.lines())
        .filter_map(|l| l.strip_prefix("component "))
        .map(|name| name.trim_end_matches(':').trim_end_matches('{').trim())
        .filter_map(|name| {
            let call = super::part(name)?.call?;
            Some((name.to_owned(), call))
        })
        .collect()
}

/// One entry of `card.md`'s `how` section: a title, its rule, and one
/// fenced snippet with the fence's kind (`contract`, `contract-test`, `sh`).
pub struct How {
    pub title: String,
    pub rule: String,
    /// Read by the tests, which check each kind another way.
    #[cfg_attr(not(test), allow(dead_code))]
    pub kind: String,
    pub code: String,
}

pub fn hows() -> Vec<How> {
    section("how")
        .split("\n### ")
        .map(|entry| entry.trim_start_matches("### "))
        .filter(|entry| !entry.trim().is_empty())
        .map(|entry| {
            let (title, rest) = entry.split_once('\n').expect("a how entry has a rule");
            let (mut rule, mut kind, mut code) = (Vec::new(), String::new(), String::new());
            let mut open = false;
            for line in rest.lines() {
                match (open, line.strip_prefix("```")) {
                    (false, Some(info)) => {
                        assert!(kind.is_empty(), "how `{title}` has two snippets");
                        kind = info.trim().to_owned();
                        open = true;
                    }
                    (true, Some("")) => open = false,
                    (true, _) => code += &format!("{line}\n"),
                    (false, None) => rule.push(line.trim()),
                }
            }
            assert!(
                !open && !kind.is_empty(),
                "how `{title}` has no closed snippet"
            );
            How {
                title: title.trim().to_owned(),
                rule: rule.join(" "),
                kind,
                code,
            }
        })
        .collect()
}

pub fn card() -> String {
    let (functions, intrinsics) = function_lines();
    let mut out = format!("{}\n\n", section("intro"));
    out += "functions: call -> result\n";
    for l in &functions {
        out += &format!("  {l}\n");
    }
    out += &format!("  {intrinsics}\n\n");
    out += "tags: attributes; on events. Every tag also takes CSS style attributes and colour roles (`contract vocab <style>`)\n";
    for t in tag_lines() {
        // A tag with a positional value (`text "…"`, `image "…"`) is written with it.
        let names: Vec<String> = t
            .tags
            .iter()
            .map(|n| match contract_lower::tags::tag(n) {
                Some(tag) if tag.positional.is_some() => format!("{n} \"…\""),
                _ => (*n).to_owned(),
            })
            .collect();
        out += &format!("  {}: {}", names.join(" "), t.attrs.join(" "));
        if !t.events.is_empty() {
            out += &format!("; on {}", t.events.join(" "));
        }
        out += "\n";
    }
    out += "\nparts: use X from \"exact:content\"; an option is none or some(…)\n";
    for (_, call) in part_calls() {
        out += &format!("  {call}\n");
    }
    out += "\ntest steps (app.test.contract; every other form: contract/reference/docs/contract-grammar.md)\n";
    for s in steps() {
        out += &format!("  {s}\n");
    }
    out += &format!("\n{}\n\n", operations());
    out += "how (snippets compile)\n";
    for h in hows() {
        out += &format!("{}: {}\n", h.title, h.rule);
        for line in h.code.lines() {
            out += &format!("  {line}\n");
        }
    }
    out += &format!("\nrules\n{}\n", section("rules"));
    out += &format!(
        "idioms with code (vocab <name>): {}\n",
        super::concepts::concepts()
            .iter()
            .map(|c| c.name)
            .collect::<Vec<_>>()
            .join(" ")
    );
    // A filled state is named once, by its outline's role, which keeps the card under its size.
    let roles = exact_kernel_style::generated::SYMBOL_ROLES;
    let (filled, outlines): (Vec<&str>, Vec<&str>) =
        roles.iter().partition(|role| role.ends_with("-fill"));
    out += &format!(
        "symbol roles: {}; with a <role>-fill: {}\n",
        outlines.join(" "),
        filled
            .iter()
            .map(|role| role.trim_end_matches("-fill"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vocab::concepts::Concept;
    use contract_lower::{tags, vocab};

    /// The `exact` CLI's operation table, the source of the verbs and flags the card names.
    fn operation_table() -> Vec<toml::Value> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../cli/tables/operations.toml"
        );
        let table: toml::Table = std::fs::read_to_string(path).unwrap().parse().unwrap();
        table["operation"].as_array().unwrap().clone()
    }

    fn operation_arguments(op: &toml::Value) -> Vec<String> {
        ["args", "flags"]
            .iter()
            .filter_map(|key| op.get(key).and_then(toml::Value::as_array))
            .flatten()
            .map(|entry| entry["name"].as_str().unwrap().to_owned())
            .collect()
    }

    fn operation_specs() -> BTreeMap<String, (Vec<String>, Vec<String>)> {
        operation_table()
            .iter()
            .map(|op| {
                let verb = op["verb"].as_str().unwrap().to_owned();
                let hosts = op
                    .get("hosts")
                    .and_then(toml::Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(toml::Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let args = operation_arguments(op);
                (verb, (hosts, args))
            })
            .collect()
    }

    fn verify_arguments() -> Vec<String> {
        operation_specs()
            .remove("verify")
            .expect("the operation table has `verify`")
            .1
    }

    /// The card's page on the docs site: what `contract vocab` prints, checked in.
    fn card_page() -> String {
        format!(
            "# Contract lookup card\n\n\
             `contract vocab` prints this card: the functions, tags, parts, test steps, \
             session commands and short how-tos of Contract. Run `contract vocab <name>` \
             for one entry and `contract vocab --all` for every table. Generated from the \
             compiler's tables; do not edit.\n\n````text\n{}````\n",
            card()
        )
    }

    #[test]
    fn the_card_page_is_current() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../reference/CARD.md");
        let page = card_page();
        if std::env::var_os("EXACT_BLESS").is_some() {
            std::fs::write(path, &page).unwrap();
            return;
        }
        let committed = std::fs::read_to_string(path).unwrap_or_default();
        assert!(
            committed == page,
            "contract/reference/CARD.md is not what `contract vocab` prints; regenerate it \
             with `EXACT_BLESS=1 cargo test -p contract --bin contract vocab::card`"
        );
    }

    /// The card's size, in bytes: a builder's context is re-sent at every step
    /// (12 KB since LLP 1116.011 D1 added the how-to).
    const LIMIT: usize = 12 * 1024;

    #[test]
    fn the_card_holds_its_size() {
        let card = card();
        assert!(
            card.len() <= LIMIT,
            "the card is {} bytes, over {LIMIT}: cut words, not sections",
            card.len()
        );
        // A card that is a few lines is not the card.
        assert!(card.len() > LIMIT / 2, "{} bytes", card.len());
    }

    #[test]
    fn every_function_every_part_every_step_and_the_operations_are_on_it() {
        let (lines, intrinsics) = function_lines();
        let standard: Vec<_> = functions::functions()
            .into_iter()
            .filter(|f| f.signature.is_some())
            .collect();
        assert_eq!(lines.len(), standard.len());
        for f in &standard {
            assert!(
                lines.iter().any(|l| l.starts_with(&format!("{}(", f.name))
                    || l.split(" -> ").next().is_some_and(|call| {
                        call.contains(&format!(".{}(", f.name))
                            || call.ends_with(&format!(".{}", f.name))
                    })),
                "{} has no line: {lines:#?}",
                f.name
            );
        }
        // A result of `any` says nothing: the card's own words give the type.
        for l in &lines {
            assert!(!l.contains("-> any"), "{l}: give it a line in card.md");
        }
        for f in functions::functions()
            .iter()
            .filter(|f| f.signature.is_none())
        {
            assert!(intrinsics.contains(&format!("{}(", f.name)), "{}", f.name);
        }
        // Each override names a function there is.
        for name in overrides().keys() {
            assert!(
                standard.iter().any(|f| f.name == *name),
                "card.md rewrites `{name}`, which is no standard function"
            );
        }
        let source = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../lib/content.contract"
        ))
        .unwrap();
        let components = source
            .lines()
            .filter(|l| l.starts_with("component "))
            .count();
        assert_eq!(part_calls().len(), components);
        let steps = steps();
        for verb in [
            "tap",
            "type",
            "expect text",
            "clock data",
            "reload",
            "back",
            "fail fetch",
            "request",
        ] {
            assert!(
                steps.iter().any(|s| s.contains(verb)),
                "no step `{verb}`: {steps:#?}"
            );
        }
        let ops = operations();
        let specs = operation_specs();
        let mut named = Vec::new();
        let mut no_host_count = 0usize;
        for line in ops.lines().skip(1) {
            let trimmed = line.trim();
            let (takes_host, rest) = match trimmed.strip_prefix("no host:") {
                Some(rest) => (false, rest.trim()),
                None => (true, trimmed),
            };
            for item in rest.split(" · ") {
                let Some(verb) = item.split_whitespace().next() else {
                    continue;
                };
                named.push(verb);
                let Some((hosts, args)) = specs.get(verb) else {
                    panic!(
                        "the card names `exact {verb}`, which cli/tables/operations.toml does not: {ops}"
                    );
                };
                if takes_host {
                    assert!(
                        hosts.iter().any(|h| h == "web") && hosts.iter().any(|h| h == "ios"),
                        "the card lists `exact {verb}` under `[web|ios]`, but cli/tables/operations.toml declares hosts {hosts:?}"
                    );
                } else {
                    no_host_count += 1;
                    assert!(
                        hosts.is_empty(),
                        "the card lists `exact {verb}` under `no host:`, but cli/tables/operations.toml declares hosts {hosts:?}"
                    );
                }
                for flag in item
                    .split([' ', '|', '[', ']'])
                    .filter(|w| w.starts_with("--"))
                {
                    assert!(
                        args.iter().any(|a| *a == flag[2..]),
                        "`{flag}` on `exact {verb}` is not in cli/tables/operations.toml ({args:?})"
                    );
                }
            }
        }
        assert!(named.len() >= 15 && no_host_count >= 1, "{ops}");
        let card = card();
        for c in super::super::concepts::concepts() {
            assert!(card.contains(c.name), "{}", c.name);
        }
    }

    #[test]
    fn every_tag_attribute_and_event_the_card_names_is_real() {
        let tag_names: Vec<&str> = vocab::tags().iter().map(|(n, _)| *n).collect();
        let attrs = vocab::attrs();
        let is_event = |n: &str| {
            attrs
                .iter()
                .any(|(a, t)| *a == n && matches!(t, tags::AttrTarget::Handler(_)))
        };
        let is_attr = |n: &str| {
            attrs
                .iter()
                .any(|(a, t)| *a == n && !matches!(t, tags::AttrTarget::Handler(_)))
        };
        let mut failures = Vec::new();
        for line in tag_lines() {
            assert!(!line.tags.is_empty());
            failures.extend(
                line.tags
                    .iter()
                    .filter(|t| !tag_names.contains(t))
                    .map(|t| format!("`{t}` is no tag")),
            );
            failures.extend(
                line.attrs
                    .iter()
                    .filter(|a| !is_attr(a))
                    .map(|a| format!("`{a}` is no attribute (an event? a typo?)")),
            );
            failures.extend(
                line.events
                    .iter()
                    .filter(|e| !is_event(e))
                    .map(|e| format!("`{e}` is no event")),
            );
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn the_names_the_card_says_are_absent_say_what_to_write() {
        let rule = section("rules")
            .lines()
            .find(|l| l.starts_with("- Not in Contract"))
            .expect("the rule that lists the web's names Contract lacks");
        let names = rule.split(": ").nth(1).unwrap().trim_end_matches('.');
        for name in names.split_whitespace() {
            assert!(
                contract_syntax::idioms::refusal(name).is_some(),
                "`{name}` has no refusal saying what to write"
            );
            assert!(
                functions::function(name).is_none(),
                "`{name}` is a function now: take it off the card's list"
            );
        }
    }

    #[test]
    fn the_cards_example_compiles_with_no_diagnostic() {
        let rules = Concept {
            name: "card",
            title: "",
            names: Vec::new(),
            answer: section("rules"),
        };
        let blocks = rules.contract();
        assert!(!blocks.is_empty(), "the rules hold an example");
        let dir = std::env::temp_dir().join(format!("exact-card-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.contract");
        let mut failures = Vec::new();
        for body in &blocks {
            std::fs::write(&path, body).unwrap();
            let (compiled, warnings) = contract::compile_path_all_warned(&path, false);
            if let Err(all) = compiled {
                failures.extend(all.iter().map(|e| format!("[{}] {}", e.id, e.message)));
            }
            failures.extend(
                warnings
                    .iter()
                    .map(|w| format!("warning [{}] {}", w.id, w.message)),
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(failures.is_empty(), "{failures:#?}");
    }

    /// The lines of a `how` snippet as a whole app: the card shows the lines
    /// that teach, and this puts the frame back. A top-level line opening
    /// `routes`, `shape`, `fn` or `use` stays at the file's level; `state`,
    /// `action`, `resource`, `mutation`, `task` and `derive` go in the
    /// component; any other is the view (one root, else a `column`'s children).
    fn framed(code: &str) -> String {
        let (mut file, mut body, mut view) = (String::new(), String::new(), Vec::new());
        let (mut roots, mut at, mut brace_depth) = (0usize, 0usize, 0i32);
        for line in code.lines().filter(|l| !l.trim().is_empty()) {
            let trimmed = line.trim_start();
            if brace_depth == 0 && !line.starts_with(' ') && !trimmed.starts_with('}') {
                at = match trimmed
                    .split([' ', '(', '{', ':'])
                    .next()
                    .unwrap_or_default()
                {
                    "routes" | "shape" | "type" | "fn" | "use" | "api" | "app" | "assert"
                    | "preview" | "style" | "enum" | "source" => 0,
                    "state" | "action" | "resource" | "mutation" | "task" | "derive" | "query"
                    | "fragment" | "chrome" => 1,
                    _ => {
                        roots += 1;
                        2
                    }
                };
            }
            match at {
                0 => file += &format!("{line}\n"),
                1 => body += &format!("  {line}\n"),
                _ => view.push(line),
            }
            for ch in line.chars() {
                match ch {
                    '{' => brace_depth += 1,
                    '}' => brace_depth = (brace_depth - 1).max(0),
                    _ => {}
                }
            }
        }
        let shown = match roots {
            0 => "    text \"-\"\n".to_owned(),
            1 => view.iter().map(|l| format!("    {l}\n")).collect(),
            _ => format!(
                "    column:\n{}",
                view.iter()
                    .map(|l| format!("      {l}\n"))
                    .collect::<String>()
            ),
        };
        format!("{file}\ncomponent App:\n{body}  view:\n{shown}")
    }

    /// Check that the snippet compiles and has only its expected warnings.
    fn problems(app: &str, list_warnings: usize) -> Vec<String> {
        let dir = std::env::temp_dir().join(format!("exact-how-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.contract");
        std::fs::write(&path, app).unwrap();
        let (compiled, warnings) = contract::compile_path_all_warned(&path, false);
        std::fs::remove_dir_all(&dir).unwrap();
        let mut out: Vec<String> = Vec::new();
        if let Err(all) = compiled {
            out.extend(
                all.iter()
                    .map(|e| format!("[{}] {} (line {})", e.id, e.message, e.span.line)),
            );
        }
        let (termination, other): (Vec<_>, Vec<_>) = warnings
            .iter()
            .partition(|w| w.id == "lower-termination-bound");
        if termination.len() != list_warnings {
            out.push(format!(
                "expected {list_warnings} list-step warnings, got {termination:?}"
            ));
        }
        out.extend(
            other
                .iter()
                .map(|w| format!("warning [{}] {}", w.id, w.message)),
        );
        out
    }

    #[test]
    fn every_how_to_snippet_compiles_parses_or_names_real_flags() {
        let hows = hows();
        assert!(hows.len() >= 9, "{} how-tos", hows.len());
        let mut failures = Vec::new();
        for h in &hows {
            match h.kind.as_str() {
                "contract" => {
                    let app = framed(&h.code);
                    let list_warnings = usize::from(matches!(
                        h.title.as_str(),
                        "reading and writing data" | "a dated record"
                    ));
                    failures.extend(
                        problems(&app, list_warnings)
                            .into_iter()
                            .map(|p| format!("`{}`: {p}\n{app}", h.title)),
                    );
                }
                "contract-test" => {
                    if let Err(e) = contract::tests(&h.code) {
                        failures.push(format!("`{}`: [{}] {}", h.title, e.id, e.message));
                    }
                }
                other => failures.push(format!("`{}`: a `{other}` snippet has no check", h.title)),
            }
        }
        // The flags a rule names are the verb's.
        let verify = HELP
            .split("verify: {")
            .nth(1)
            .and_then(|s| s.split("usage: '").nth(1))
            .and_then(|s| s.split('\'').next())
            .expect("operations.txt gives verify's usage");
        let rule = hows
            .iter()
            .find(|h| h.title.contains("verify"))
            .map(|h| h.rule.as_str());
        let rule = rule.expect("a how-to for verify");
        for flag in ["--depth", "--states"] {
            assert!(rule.contains(flag), "the verify how-to names `{flag}`");
            assert!(verify.contains(flag), "`{flag}` is not in `{verify}`");
        }
        let table = verify_arguments();
        for flag in verify
            .split(['[', ']', ' '])
            .filter(|w| w.starts_with("--"))
        {
            assert!(
                table.iter().any(|a| *a == flag[2..]),
                "`{flag}` is not an argument of `exact verify` in cli/tables/operations.toml"
            );
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        // The how-tos the lookups ask for, by title.
        for want in [
            "screen",
            "sheet",
            "confirmation",
            "timer",
            "keeping a value",
            "colour",
            "data",
            "dated record",
            "test",
            "verify",
            "composing",
        ] {
            assert!(
                hows.iter().any(|h| h.title.contains(want)),
                "no how-to for `{want}`"
            );
        }
    }

    #[test]
    fn the_roles_the_how_to_names_are_colour_roles() {
        let (roles, _) = vocab::color_roles();
        let text: String = hows()
            .iter()
            .map(|h| format!("{}\n{}\n", h.rule, h.code))
            .collect();
        let named: Vec<&str> = text
            .split("-exact-")
            .skip(1)
            .map(|s| {
                s.split(|c: char| !(c.is_ascii_lowercase() || c == '-'))
                    .next()
                    .unwrap()
            })
            .collect();
        assert!(named.len() >= 3, "the colour how-to names roles: {named:?}");
        let bad: Vec<_> = named.iter().filter(|r| !roles.contains(r)).collect();
        assert!(bad.is_empty(), "{bad:?} are no colour role");
        // A role named bare in a rule (`secondary-label`) is one too.
        let colour = hows().into_iter().find(|h| h.title == "colour").unwrap();
        for word in colour.rule.split('`').skip(1).step_by(2) {
            assert!(
                roles.contains(&word)
                    || ["separator", "link"].contains(&word)
                    || word.contains(' '),
                "`{word}` in the colour rule is no role"
            );
        }
    }
}
