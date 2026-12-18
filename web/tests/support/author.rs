use crate::{
    projection::{nodes, styles},
    Build,
};
use contract_lower::{style_names::STYLE_NAMES, tags::AttrTarget, vocab};
use exact_kernel_style::{NodeType, PropId, PropList, PropValue, StyleId};
use std::{collections::BTreeMap, fs, path::Path};

const GUIDE: &str = "AUTHORING.md";
const REFERENCE: &str = "ELEMENTS-AND-STYLES.md";
const ADMISSION: &str = "<!-- Generated admission table -->\n";

fn guide() -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(GUIDE)).unwrap()
}

fn rows(out: &mut String, groups: BTreeMap<String, Vec<String>>) {
    for (result, mut names) in groups {
        names.sort_unstable();
        for names in names.chunks(12) {
            out.push_str(&format!("| {} | {result} |\n", names.join(", ")));
        }
    }
}

fn admission() -> String {
    let mut elements: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, tag) in vocab::tags() {
        let mut props = PropList::new();
        for &(id, value) in tag.fixed_props {
            props.set(id, value.into());
        }
        if name == "link" {
            props.set(PropId::Href, "/".into());
        }
        let result = match tag.node_type {
            NodeType::Head => "Document metadata".into(),
            NodeType::Canvas => match nodes::disposition(tag.node_type) {
                nodes::Disposition::Behaviour(why) => {
                    format!("Drawing only. Otherwise refused because {why}.")
                }
                other => panic!("changed drawing projection: {other:?}"),
            },
            _ => match nodes::element(&exact_plan::Plan::default(), tag.node_type, &props) {
                Ok((html, nodes::SVG)) if html == name => "SVG element of the same name".into(),
                Ok((html, nodes::SVG)) => format!("SVG `<{html}>`"),
                Ok((html, _)) if html == name => "HTML element of the same name".into(),
                Ok((html, _)) => format!("`<{html}>`"),
                Err(why) => format!("Refused. {why}."),
            },
        };
        elements
            .entry(result)
            .or_default()
            .push(format!("`{name}`"));
    }
    for kind in [
        "checkbox",
        "range",
        "radio",
        "file",
        "date",
        "time",
        "datetime-local",
    ] {
        let mut props = PropList::new();
        props.set(PropId::Type, kind.into());
        let result = match nodes::element(&exact_plan::Plan::default(), NodeType::Control, &props) {
            Ok((tag, _)) => format!("`<{tag}>`"),
            Err(why) => format!("Refused. {why}."),
        };
        elements
            .entry(result)
            .or_default()
            .push(format!("`input type=\"{kind}\"`"));
    }
    let mut heading = PropList::new();
    heading.set(PropId::AccessibilityRole, "heading".into());
    for level in 1..=6 {
        heading.set(PropId::AccessibilityHeadingLevel, PropValue::Int(level));
        let tag = crate::projection::heading_tag(&heading).unwrap().unwrap();
        elements
            .entry("HTML element of the same name".into())
            .or_default()
            .push(format!("`{tag}`"));
    }
    for (name, repair) in vocab::html_tags() {
        if contract_lower::tags::tag(name).is_none() {
            elements
                .entry(format!("Contract spelling — {repair}."))
                .or_default()
                .push(format!("`{name}`"));
        }
    }

    let mut attributes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut covered = std::collections::BTreeSet::new();
    for &(name, _, _) in STYLE_NAMES {
        let attr = contract_syntax::Attr {
            name: name.into(),
            value: contract_syntax::Expr::Str("none".into(), Default::default()),
            span: Default::default(),
            written: true,
        };
        let targets = contract_lower::tags::rows(&attr);
        if targets.is_empty() {
            // A style shorthand can also write a prop or be consumed by lowering.
            if matches!(
                contract_lower::tags::attr(name),
                Some(AttrTarget::Shorthand)
            ) {
                attributes
                    .entry("Handled by Contract before projection".into())
                    .or_default()
                    .push(format!("`{name}`"));
            }
            continue;
        }
        covered.extend(targets.iter().copied().map(|id| id as u16));
        let mut printed: Vec<_> = targets
            .iter()
            .map(|id| match styles::disposition(*id) {
                _ if styles::part(*id).is_some() => {
                    "Literal color on the control’s CSS state or part".into()
                }
                _ if *id == StyleId::PressHaptic => "Requests vibration on primary pointer-down on an enabled control when the browser supports it".into(),
                _ if *id == StyleId::Mode => "Forma mode selection".into(),
                styles::Disposition::MergedInto(owner) => format!("`{}`", styles::css_name(owner)),
                styles::Disposition::Print(_) => format!("`{}`", styles::css_name(*id)),
                styles::Disposition::Behaviour(why) | styles::Disposition::NotYet(why) => {
                    format!("Refused by the CSS projector ({why})")
                }
            })
            .collect();
        printed.sort_unstable();
        printed.dedup();
        let result = if printed.len() == 1 && printed[0] == format!("`{name}`") {
            "CSS property of the same name".into()
        } else if printed.len() > 1 && printed.iter().all(|row| row.starts_with('`')) {
            "Expands to CSS longhands".into()
        } else {
            printed.join(", ")
        };
        attributes
            .entry(result)
            .or_default()
            .push(format!("`{name}`"));
    }
    for id in StyleId::ALL {
        if !covered.contains(&(id as u16)) {
            attributes
                .entry("No direct style attribute".into())
                .or_default()
                .push(format!("`{}`", id.name()));
        }
    }
    let mut table = String::from("\n| Contract element | Web projection |\n|---|---|\n");
    rows(&mut table, elements);
    table.push_str("\n| Contract style | Web projection |\n|---|---|\n");
    rows(&mut table, attributes);
    table
}

#[test]
fn author_admission_is_current() {
    let guide = guide();
    let lines = guide.lines().count();
    assert!(lines <= 200, "Website guide takes {lines} lines");
    assert!(guide.contains(&format!("]({REFERENCE})")));
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(REFERENCE);
    let reference = fs::read_to_string(&path).unwrap();
    let (intro, generated) = reference
        .split_once(ADMISSION)
        .expect("admission table marker");
    let expected = admission();
    if std::env::var_os("EXACT_BLESS").is_some() {
        fs::write(path, format!("{intro}{ADMISSION}{expected}")).unwrap();
    } else {
        assert!(
            generated == expected,
            "Run EXACT_BLESS=1 cargo test -p exact-static-web --lib author_admission_is_current"
        );
    }
}

fn blocks<'a>(markdown: &'a str, language: &str) -> Vec<&'a str> {
    markdown
        .split(&format!("\n```{language}\n"))
        .skip(1)
        .map(|block| {
            block
                .split_once("\n```\n")
                .expect("closing example fence")
                .0
        })
        .collect()
}

fn publish(
    manifest: &str,
    source: &str,
    development: bool,
) -> (tempfile::TempDir, exact_op::Envelope) {
    let work = tempfile::tempdir().unwrap();
    let app = work.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::write(app.join("app.json"), manifest).unwrap();
    fs::write(app.join("app.contract"), source).unwrap();
    let manifest: serde_json::Value = serde_json::from_str(manifest).unwrap();
    if manifest.get("web_worlds").is_some() {
        let bundle = app.join("worlds/preview");
        fs::create_dir_all(&bundle).unwrap();
        fs::write(bundle.join("bridge.json"), r#"{"files":["embed.mjs"],"messagesIn":{"commands":"Str","add":{"record":[["amount","I32"]]}}}"#).unwrap();
        fs::write(
            bundle.join("embed.mjs"),
            "export function mount(){return {ready:Promise.resolve(true),post(){},send(){},close(){}}}",
        )
        .unwrap();
    }
    let result = crate::build(&Build {
        app,
        out: work.path().join("site"),
        development,
        fragment: None,
    });
    (work, result)
}

fn checked_site(
    manifest: &str,
    source: &str,
    development: bool,
) -> Result<tempfile::TempDir, Vec<exact_diag::Diagnostic>> {
    let (work, result) = publish(manifest, source, development);
    if result.exit_code == 0 {
        Ok(work)
    } else {
        assert!(!work.path().join("site").exists());
        Err(result.findings)
    }
}

fn contains(site: &Path, document: &str, snippets: &[&str]) -> Result<(), String> {
    let text =
        fs::read_to_string(site.join(document)).map_err(|error| format!("{document}: {error}"))?;
    let missing: Vec<_> = snippets
        .iter()
        .filter(|snippet| !text.contains(**snippet))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("{document}: missing {missing:?}"))
    }
}

#[test]
fn author_examples_publish() {
    let markdown = guide();
    let [manifest, world_config] = blocks(&markdown, "json")
        .try_into()
        .expect("page manifest and game configuration");
    let mut world_manifest: serde_json::Value = serde_json::from_str(manifest).unwrap();
    let world_config: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(world_config).unwrap();
    world_manifest.as_object_mut().unwrap().extend(world_config);
    let world_manifest = world_manifest.to_string();
    let [welcome, pages, game, messages, routes] = blocks(&markdown, "contract")
        .try_into()
        .expect("five runnable Contract examples");
    let examples = [
        ("welcome", manifest, welcome, false),
        ("pages", manifest, pages, false),
        ("game", world_manifest.as_str(), game, true),
        ("game messages", world_manifest.as_str(), messages, true),
        ("routes", manifest, routes, true),
    ];
    let expected: &[&[(&str, &[&str])]] = &[
        &[
            (
                "index.html",
                &[
                    "<html lang=\"en\">",
                    "<title>Field Notes</title>",
                    ">Welcome<",
                ],
            ),
            ("404.html", &["Not found"]),
        ],
        &[
            (
                "index.html",
                &[
                    "href=\"/about\"",
                    "role=\"list\"",
                    "role=\"listitem\"",
                    "aria-labelledby=\"email-label\"",
                    "aria-label=\"Short message\"",
                    "light-dark(",
                    "line-height:1.5",
                ],
            ),
            (
                "about/index.html",
                &["About</h1>", "The field guide</span>"],
            ),
            ("404.html", &["Page missing</h1>"]),
        ],
        &[("index.html", &["data-exact-world=\"world\"", "/embed.mjs"])],
        &[("index.html", &["data-exact-world=\"world\"", "Add both"])],
        &[
            ("index.html", &["/entries/one"]),
            ("routes.json", &["/entries/:id", "routes/1.html"]),
            ("routes/1.html", &["<script"]),
            ("404.html", &["Not found"]),
        ],
    ];
    assert_eq!(examples.len(), expected.len());
    let mut failures = Vec::new();
    for development in [false, true] {
        for ((name, config, source, interactive), files) in examples.iter().zip(expected) {
            let label = format!("{name} (development={development})");
            match checked_site(config, source, development) {
                Ok(work) => {
                    let site = work.path().join("site");
                    for (file, snippets) in *files {
                        if let Err(error) = contains(&site, file, snippets) {
                            failures.push(format!("{label}: {error}"));
                        }
                    }
                    if !development
                        && !interactive
                        && fs::read_to_string(site.join("index.html"))
                            .is_ok_and(|html| html.contains("<script"))
                    {
                        failures.push(format!("{label}: static page ships script"));
                    }
                }
                Err(findings) => failures.push(format!("{label}: {findings:#?}")),
            }
        }

        let manifest: serde_json::Value = serde_json::from_str(manifest).unwrap();
        let exact_path = serde_json::json!({"name": manifest["name"], "app": manifest["app"], "web_host": "exact-path"});
        let (_, refused) = publish(&exact_path.to_string(), routes, development);
        if !refused.findings.iter().any(|d| {
            d.id == "web.static-required" && d.message.contains("needs a pattern-capable host")
        }) {
            failures.push(format!(
                "exact-path (development={development}): {:#?}",
                refused.findings
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn author_inline_link_example_publishes() {
    let reference =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(REFERENCE)).unwrap();
    let [example] = blocks(&reference, "contract")
        .try_into()
        .expect("inline-link example in the element reference");
    let mut source = String::from("component App:\n  view:\n    main:\n");
    for line in example.lines() {
        source.push_str(&format!("      {line}\n"));
    }
    let markdown = guide();
    let work = checked_site(blocks(&markdown, "json")[0], &source, false).unwrap();
    let html = fs::read_to_string(work.path().join("site/index.html")).unwrap();
    let (_, anchor) = html
        .split_once(r#"See </span><a href="https://example.org/details""#)
        .expect("anchor immediately after the first run");
    let (_, following) = anchor.split_once('>').unwrap();
    assert!(following.starts_with("details</a><span> here."), "{html}");
}

#[test]
fn author_fixture_links_publish() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let markdown = guide();
    for (fixture, document, snippet) in [
        (
            "../apps/web-fixture/counter",
            "counter/index.html",
            "<script",
        ),
        ("../apps/web-fixture/products", "routes.json", "snapshots/"),
    ] {
        assert!(markdown.contains(&format!("]({fixture})")));
        for development in [false, true] {
            let work = tempfile::tempdir().unwrap();
            let out = work.path().join("site");
            let result = crate::build(&Build {
                app: root.join(fixture),
                out: out.clone(),
                development,
                fragment: None,
            });
            assert_eq!(result.exit_code, 0, "{fixture}: {:#?}", result.findings);
            contains(&out, document, &[snippet]).unwrap();
        }
    }
}

#[test]
fn seeded_author_example_refuses_an_unknown_tag() {
    let markdown = guide();
    let manifest = blocks(&markdown, "json")[0];
    let source = blocks(&markdown, "contract")[0];
    let anchor = "text \"Welcome\"";
    let unknown = "unknownExampleTag";
    assert_eq!(source.matches(anchor).count(), 1);
    assert!(contract_lower::tags::tag(unknown).is_none());
    let seeded = source.replace(anchor, unknown);
    for development in [false, true] {
        let refusal = checked_site(manifest, &seeded, development).unwrap_err();
        assert!(refusal.iter().any(|d| d.id == "web.input-invalid"
            && d.message.contains(&format!("unknown tag `{unknown}`"))));
    }
}
