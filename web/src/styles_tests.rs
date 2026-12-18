//! The style table against the browser. Cases are generated from the table:
//! every printed row, at each representative value of its printer, authored in
//! a Contract fixture and lowered by the real build. The hourly comparison
//! (`web/tests/styles-browser.test.mjs`) sets each generated element beside a
//! literal reference rule in Chrome and compares the declared styles, tested
//! property, boxes and paint. This blocking slice holds the build's output to
//! the verdicts in `web/tests/styles-chrome.json`.

use super::styles::{disposition, Disposition, Printer, STYLES};
use exact_kernel_style::StyleId;
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

/// One row at one value: the authored attribute and the literal CSS it means.
pub(crate) struct Case {
    pub style: StyleId,
    pub css: &'static str,
    pub authored: String,
    pub reference: String,
}

impl Case {
    pub fn key(&self) -> String {
        format!(
            "{}={}",
            self.style.name(),
            if self.authored.is_empty() {
                "<absent>"
            } else {
                &self.authored
            }
        )
    }
    /// Declarations both elements carry, so the row under test is observable.
    fn base(&self) -> Vec<(String, String)> {
        let mut base = vec![];
        if matches!(
            self.style,
            StyleId::X | StyleId::Y | StyleId::Rx | StyleId::Ry
        ) {
            return vec![
                ("width".into(), "50".into()),
                ("height".into(), "40".into()),
            ];
        }
        if (97..=140).contains(&(self.style as u16)) {
            return base;
        }
        if self.css != "display"
            && !self.css.starts_with("column-")
            && self.style != StyleId::TextBoxTrim
        {
            base.push(("display".into(), "\"flex\"".into()));
        }
        if self.css != "position" {
            base.push(("position".into(), "\"relative\"".into()));
        }
        if let Some(side) = self
            .css
            .strip_prefix("border-")
            .and_then(|s| s.strip_suffix("-width"))
        {
            base.push((format!("border-{side}-style"), "\"solid\"".into()));
        }
        base
    }
}

fn quoted(values: &[&str]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|v| (format!("\"{v}\""), v.to_string()))
        .collect()
}

/// The representative values of a printer, as `(authored, reference CSS)`.
fn values(id: StyleId, printer: Printer) -> Vec<(String, String)> {
    let pairs = |p: &[(&str, &str)]| {
        p.iter()
            .map(|(a, r)| (a.to_string(), r.to_string()))
            .collect()
    };
    use StyleId::*;
    let maximum = matches!(id, MaxWidth | MaxHeight);
    match id {
        FontSmoothing => return quoted(&["auto", "antialiased"]),
        Fill | Stroke | StopColor | FloodColor | LightingColor => {
            return quoted(&["red", "#008000", "currentcolor", "none"])
        }
        PositionArea => return quoted(&["bottom span-right", "top span-all"]),
        PositionTryFallbacks => return quoted(&["flip-block", "flip-inline, flip-block"]),
        Animation => return quoted(&["none", "probe 1s linear paused"]),
        ClipPath => {
            return quoted(&[
                "none",
                "inset(50%)",
                "inset(2px 5% round 3px)",
                "ellipse(45% 30% at 50% 50%)",
                "circle(8px)",
                "circle(8px at center)",
                "polygon(0 0, 100% 0, 0 100%)",
                "path('M0 0 L10 0 L10 10 Z')",
            ])
        }
        Filter => return quoted(&["none", "blur(2px)", "contrast(1.5) saturate(0.5)"]),
        Rotate => return quoted(&["none", "0deg", "45deg", "x 30deg", "1 2 3 20deg"]),
        BackdropFilter => return quoted(&["none", "blur(4px)", "saturate(1.5) blur(2px)"]),
        BackgroundImage | MaskImage => return pairs(&[
            (
                "\"linear-gradient(to right, white, black)\"",
                "linear-gradient(90deg, white 0%, black 100%)",
            ),
            (
                "\"radial-gradient(circle, white 1px, transparent 1px)\"",
                "radial-gradient(circle farthest-corner at 50% 50%, white 1px, transparent 1px)",
            ),
            (
                "\"repeating-linear-gradient(90deg, black 0px, transparent 18px)\"",
                "repeating-linear-gradient(90deg, black 0px, transparent 18px)",
            ),
        ]),
        BoxShadow => {
            return quoted(&[
                "none",
                "0px 2px 4px #555555",
                "-1px 3px 0px 2px light-dark(#555555, #aaaaaa)",
            ])
        }
        StrokeDasharray => return quoted(&["none", "2 4", "3 1 2"]),
        PaintOrder => return quoted(&["normal", "stroke fill", "markers stroke fill"]),
        MarkerStart | MarkerMid | MarkerEnd | SvgMask => return quoted(&["none", "url(#target)"]),
        AspectRatio => return quoted(&["auto", "2 / 1", "3 / 2"]),
        GridTemplateColumns | GridTemplateRows => {
            return quoted(&["none", "40px 1fr", "repeat(2, 30px)"])
        }
        GridColumn | GridRow => return quoted(&["auto", "1 / 3", "span 2"]),
        Transition => {
            return quoted(&[
                "none",
                "height 120ms ease",
                "opacity 80ms linear 40ms, height 120ms ease",
            ])
        }
        Transform => return quoted(&["none", "translate(10px, 5px)", "scale(2)"]),
        TransformOrigin | PerspectiveOrigin => return quoted(&["0px 0px", "50% 50%", "10px 20px"]),
        TextBoxEdge => return quoted(&["cap alphabetic", "ex alphabetic", "text"]),
        Opacity | FillOpacity | StrokeOpacity | StopOpacity | FloodOpacity => {
            return pairs(&[("0.25", "0.25"), ("0.75", "0.75"), ("1", "1")])
        }
        ColumnCount => return pairs(&[("\"auto\"", "auto"), ("2", "2"), ("3", "3")]),
        Widows | Orphans => return pairs(&[("2", "2"), ("3", "3")]),
        StrokeMiterlimit => return pairs(&[("0", "1"), ("1", "1"), ("4", "4")]),
        Perspective => return pairs(&[("0", "none"), ("100", "100px"), ("300", "300px")]),
        FontStretch => return pairs(&[("\"75%\"", "75%"), ("\"125%\"", "125%")]),
        ContentVisibility => return quoted(&["visible", "auto"]),
        ContainIntrinsicHeight => return quoted(&["none", "auto 36px", "auto 36.5px"]),
        _ => {}
    }
    match printer {
        Printer::Keyword | Printer::Bits => quoted(id.enum_names()),
        Printer::Clamp => pairs(&[("0", "none"), ("2", "2"), ("3", "3")]),
        Printer::Percent => unreachable!(),
        Printer::Color if id == StyleId::AccentColor => {
            quoted(&["#ff0000", "rgb(0 128 0 / 50%)", "auto"])
        }
        Printer::Color => quoted(&[
            "#ff0000",
            "rgb(0 128 0 / 50%)",
            "light-dark(#fff4d6, #40351c)",
            "transparent",
            "currentcolor",
        ]),
        Printer::Number => pairs(&[("0", "0"), ("1", "1"), ("2.5", "2.5"), ("700", "700")]),
        Printer::Px => pairs(&[
            ("0", "0px"),
            ("3", "3px"),
            ("1.5", "1.5px"),
            ("\"1rem\"", "1rem"),
            ("\"2em\"", "2em"),
        ]),
        Printer::Length => pairs(&[
            ("12", "12px"),
            ("\"50%\"", "50%"),
            ("\"auto\"", if maximum { "none" } else { "auto" }),
            ("\"1.5rem\"", "1.5rem"),
            ("\"10vw\"", "10vw"),
        ]),
        Printer::LineHeight => pairs(&[
            ("1.5", "1.5"),
            ("\"20px\"", "20px"),
            ("\"normal\"", "normal"),
        ]),
        Printer::Text => quoted(&["squircle", "bevel round", "superellipse(3)"]),
        Printer::FontStack => quoted(&["Georgia, serif", "monospace", "system-ui"]),
    }
}

pub(crate) fn cases() -> Vec<Case> {
    STYLES
        .iter()
        .flat_map(|&(style, css, printer)| {
            values(style, printer)
                .into_iter()
                .chain(std::iter::once((String::new(), String::new())))
                .map(move |(authored, reference)| Case {
                    style,
                    css,
                    authored,
                    reference,
                })
        })
        .collect()
}

/// What the build did with one case.
#[derive(Debug, PartialEq)]
pub(crate) enum Outcome {
    /// The case element's emitted `style` attribute.
    Generated(String),
    /// The web refused it, with the refusal.
    Refused(String),
    /// The compiler refused the authored value: not a question for the web.
    Unauthorable(String),
}

/// Every case through one build of one fixture; a refused case is set aside
/// and the rest built again, so one run reports every refusal.
pub(crate) fn lower(cases: &[Case]) -> (Vec<Outcome>, String) {
    let temp = std::env::temp_dir().join(format!(
        "exact-styles-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).unwrap();
    let hello = repository().join("apps/hello/app.json");
    std::fs::copy(hello, temp.join("app.json")).unwrap();
    let mut outcomes: Vec<Option<Outcome>> = cases.iter().map(|_| None).collect();
    let page = loop {
        let mut source = String::from(
            "keyframes probe:\n  to opacity=1\ncomponent Styles\n  view\n    column\n",
        );
        let mut lines = BTreeMap::new();
        for (index, case) in cases
            .iter()
            .enumerate()
            .filter(|(i, _)| outcomes[*i].is_none())
        {
            lines.insert(source.lines().count() + 1, index);
            let base: String = case
                .base()
                .iter()
                .map(|(n, v)| format!(" {n}={v}"))
                .collect();
            let name = match case.style {
                StyleId::LineClamp => "line-clamp",
                StyleId::TintColor => "-exact-tint-color",
                StyleId::PressHaptic => "-exact-press-haptic",
                _ => case.css,
            };
            let attr = if case.authored.is_empty() {
                String::new()
            } else {
                format!("{name}={}", case.authored)
            };
            if (97..=140).contains(&(case.style as u16))
                && !matches!(
                    case.style,
                    StyleId::Animation
                        | StyleId::PointerEvents
                        | StyleId::Visibility
                        | StyleId::TextTransform
                )
            {
                let tag = match case.style {
                    StyleId::X | StyleId::Y | StyleId::Rx | StyleId::Ry => {
                        "rect width=50 height=40"
                    }
                    StyleId::StopColor | StyleId::StopOpacity => "stop",
                    StyleId::TextAnchor | StyleId::DominantBaseline => "text \"Ag gA\"",
                    StyleId::MaskType => "mask",
                    StyleId::StrokeLinecap
                    | StyleId::StrokeLinejoin
                    | StyleId::StrokeMiterlimit
                    | StyleId::FillRule
                    | StyleId::ClipRule
                    | StyleId::PaintOrder
                    | StyleId::MarkerStart
                    | StyleId::MarkerMid
                    | StyleId::MarkerEnd => "path d=\"M20 70L60 10L100 70M30 60L60 30L90 60Z\"",
                    _ => "circle",
                };
                if matches!(case.style, StyleId::StopColor | StyleId::StopOpacity) {
                    source.push_str(&format!("      svg width=200 height=120\n        defs\n          linearGradient id=\"target\"\n            {tag} {attr} testId=\"c{index}\"\n"));
                } else {
                    source.push_str(&format!("      svg width=200 height=120\n        {tag} {attr} testId=\"c{index}\"\n"));
                }
            } else {
                let tag = match case.style {
                    StyleId::FieldSizing | StyleId::CaretColor => "input aria-label=\"Field\"",
                    StyleId::Zoom => "iframe",
                    StyleId::PositionArea | StyleId::PositionTryFallbacks => {
                        "view popover=\"auto\""
                    }
                    StyleId::VerticalAlign | StyleId::BaselineShift => "image \"/image.svg\"",
                    StyleId::BorderSpacing => "table",
                    StyleId::TextBoxTrim => "text \"Ag gA\"",
                    _ => "view",
                };
                source.push_str(&format!("      {tag}{base} {attr} testId=\"c{index}\"\n"));
                if tag == "view" {
                    source.push_str("        text \"Ag gA\"\n        view width=10 height=10\n");
                }
            }
        }
        std::fs::write(temp.join("app.contract"), &source).unwrap();
        let out = temp.join("site");
        let _ = std::fs::remove_dir_all(&out);
        if let Err(errors) = contract::compile_path_all(&temp.join("app.contract"), true) {
            for error in errors {
                let index = *lines
                    .range(..=error.span.line as usize)
                    .next_back()
                    .expect("a case owns the compiler error")
                    .1;
                outcomes[index] = Some(Outcome::Unauthorable(error.message));
            }
            continue;
        }
        let result = crate::build(&crate::Build {
            app: temp.clone(),
            out: out.clone(),
            development: false,
            fragment: None,
        });
        if result.exit_code == 0 {
            break std::fs::read_to_string(out.join("index.html")).unwrap();
        }
        for finding in &result.findings {
            let line = finding.range.as_ref().map(|r| r.line);
            let index = line
                .and_then(|line| lines.range(..=line).next_back())
                .map(|(_, i)| *i);
            let index =
                index.unwrap_or_else(|| panic!("a refusal outside every case: {finding:?}"));
            outcomes[index] = Some(if finding.id == "web.static-required" {
                Outcome::Refused(finding.message.clone())
            } else {
                Outcome::Unauthorable(finding.message.clone())
            });
        }
    };
    let _ = std::fs::remove_dir_all(&temp);
    let outcomes = outcomes
        .into_iter()
        .enumerate()
        .map(|(index, outcome)| {
            outcome.unwrap_or_else(|| Outcome::Generated(style_of(&page, index)))
        })
        .collect();
    (outcomes, page)
}

fn style_of(page: &str, index: usize) -> String {
    let at = page
        .find(&format!("data-testid=\"c{index}\""))
        .expect("each case is emitted");
    let tag = &page[page[..at].rfind('<').unwrap()..at + page[at..].find('>').unwrap()];
    let attr = |name| {
        tag.split_once(name)
            .and_then(|(_, rest)| rest.split('"').next())
    };
    let mut css = String::new();
    if let Some(classes) = attr(" class=\"") {
        for class in classes.split_whitespace() {
            let rule = format!(".{class}{{");
            if let Some((_, body)) = page.split_once(&rule) {
                css.push_str(body.split_once('}').unwrap().0);
                if !css.ends_with(';') {
                    css.push(';');
                }
            }
        }
    }
    css.push_str(attr(" style=\"").unwrap_or(""));
    css.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// The repository root; the census compiles this module from its own crate.
fn repository() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("apps/hello/app.json").is_file())
        .unwrap()
}

fn recorded() -> Value {
    let path = repository().join("web/tests/styles-chrome.json");
    std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(json!({"cases": {}}))
}

/// Why `outcome` does not hold to the browser's recorded verdict for `key`.
fn verdict(key: &str, outcome: &Outcome, recorded: &Value) -> Option<String> {
    let entry = &recorded["cases"][key];
    match outcome {
        Outcome::Unauthorable(_) => None,
        Outcome::Refused(why) => Some(format!("{key}: refused: {why}")),
        Outcome::Generated(css) if entry.is_null() => {
            Some(format!("{key}: `{css}` has no browser verdict"))
        }
        Outcome::Generated(css) if entry["generated"] != css.as_str() => Some(format!(
            "{key}: `{css}` is not the `{}` the browser compared",
            entry["generated"].as_str().unwrap_or("")
        )),
        Outcome::Generated(_) if entry["same"] != true => {
            Some(format!("{key}: the browser found {}", entry["differs"]))
        }
        Outcome::Generated(_) => None,
    }
}

#[test]
#[ignore = "hourly: every printed row holds to the browsers recorded verdict"]
fn every_printed_row_holds_to_the_browsers_recorded_verdict() {
    let cases = cases();
    let (outcomes, _) = lower(&cases);
    let recorded = recorded();
    let mut failures: Vec<_> = cases
        .iter()
        .zip(&outcomes)
        .filter_map(|(c, o)| verdict(&c.key(), o, &recorded))
        .collect();
    for &(id, _, _) in &STYLES {
        let accepted = cases
            .iter()
            .zip(&outcomes)
            .filter(|(c, o)| {
                c.style == id && !c.authored.is_empty() && matches!(o, Outcome::Generated(_))
            })
            .count();
        if accepted < 2 {
            failures.push(format!(
                "{}: {accepted} accepted values, expected at least two",
                id.name()
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases differ:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

#[test]
fn every_row_the_web_does_not_print_says_why() {
    let silent: Vec<_> = StyleId::ALL.iter().filter(|id| matches!(disposition(**id), Disposition::Behaviour(w) | Disposition::NotYet(w) if w.trim().is_empty())).map(|id| id.name()).collect();
    assert!(silent.is_empty(), "not printed, and no reason: {silent:?}");
}

/// The retained seeds: each mutates a printed declaration as a wrong table row would,
/// and the recorded verdict refuses it. The browser comparison runs the same seeds.
pub(crate) const SEEDS: &[(&str, &str, &str, &str)] = &[
    (
        "lost percentage clip",
        "clip_path=\"inset(50%)\"",
        "clip-path:inset(50% 50% 50% 50% round 0px)",
        "clip-path:none",
    ),
    (
        "a paused animation runs",
        "animation=\"probe 1s linear paused\"",
        "paused probe",
        "running probe",
    ),
    (
        "lost rotation axis",
        "rotate=\"x 30deg\"",
        "rotate:x 30deg",
        "rotate:30deg",
    ),
    (
        "none creates a stacking context",
        "rotate=\"none\"",
        "rotate:unset;",
        "rotate:0deg;",
    ),
    (
        "lost foreground blur",
        "filter=\"blur(2px)\"",
        "blur(2px)",
        "blur(0px)",
    ),
    (
        "lost hard gradient edge",
        "background_image=\"radial-gradient(circle, white 1px, transparent 1px)\"",
        "#00000000 1px",
        "#00000000 8px",
    ),
    ("cx and cy swapped", "cx=12", "cx:12px;", "cy:12px;"),
    (
        "clamp without its box display",
        "line_clamp=2",
        "display:-webkit-box;",
        "",
    ),
    (
        "kernel keyword spelling",
        "text_box_edge=\"cap alphabetic\"",
        "text-box-edge:cap alphabetic",
        "text-box-edge:cap-alphabetic",
    ),
    (
        "a wrong CSS name",
        "background_color=\"#ff0000\"",
        "background-color:",
        "background-colour:",
    ),
    (
        "a dropped unit",
        "border_width_top=1.5",
        "border-top-width:1.5px",
        "border-top-width:1.5",
    ),
    (
        "two corners swapped",
        "border_radius_top_left=12",
        "border-top-left-radius:",
        "border-top-right-radius:",
    ),
    (
        "a keyword for the wrong property",
        "justify_content=\"center\"",
        "justify-content:center",
        "align-items:center",
    ),
];

#[test]
fn seeded_style_mutations_are_refused_by_the_recorded_verdict() {
    let recorded = recorded();
    for (seed, key, from, to) in SEEDS {
        let css = recorded["cases"][key]["generated"]
            .as_str()
            .unwrap_or_else(|| panic!("{seed}: {key} is recorded"));
        assert_eq!(
            css.matches(from).count(),
            1,
            "{seed}: exactly one anchor in `{css}`"
        );
        assert!(
            verdict(key, &Outcome::Generated(css.into()), &recorded).is_none(),
            "{seed}: unmutated passes"
        );
        let mutated = Outcome::Generated(seed_css(css, from, to).unwrap());
        assert!(
            verdict(key, &mutated, &recorded).is_some(),
            "{seed}: refused"
        );
    }
}

/// Writes the cases, their outcomes, the seeds and the emitted page for the
/// browser comparison to `$EXACT_STYLES_CASES`.
#[test]
#[ignore = "run by web/tests/styles-browser.test.mjs"]
fn styles_cases_for_the_browser() {
    let cases = cases();
    let (outcomes, page) = lower(&cases);
    let rows: Vec<_> = cases.iter().zip(&outcomes).enumerate().map(|(index, (case, outcome))| {
        let (generated, refused, unauthorable) = match outcome {
            Outcome::Generated(css) => (Some(css.as_str()), None, None),
            Outcome::Refused(why) => (None, Some(why.as_str()), None),
            Outcome::Unauthorable(why) => (None, None, Some(why.as_str())),
        };
        let base: String = case.base().iter().map(|(n, v)| format!("{n}:{};", if n == "width" || n == "height" { format!("{}px", v) } else { v.trim_matches('"').to_string() })).collect();
        let reference = if case.style == StyleId::LineClamp && !case.reference.is_empty() && case.reference != "none" {
            format!("{base}display:-webkit-box;-webkit-box-orient:vertical;overflow:hidden;-webkit-line-clamp:{};", case.reference)
        } else if case.reference.is_empty() { base.clone() } else { format!("{base}{}:{};", case.css, case.reference) };
        json!({"expected": case.reference, "absent": case.authored.is_empty(), "css": case.css, "base": base, "inherited": schema_inherits(case.style), "key": case.key(), "testid": format!("c{index}"), "style": case.style.name(), "reference": reference, "generated": generated, "refused": refused, "unauthorable": unauthorable})
    }).collect();
    let unprinted: Vec<_> = StyleId::ALL
        .iter()
        .filter_map(|id| match disposition(*id) {
            Disposition::Behaviour(why) => Some(json!({"style": id.name(), "behaviour": why})),
            Disposition::NotYet(why) => Some(json!({"style": id.name(), "not_yet": why})),
            Disposition::MergedInto(owner) => Some(json!({"style": id.name(), "behaviour": format!("printed with {}", super::styles::css_name(owner))})),
            Disposition::Print(..) => None,
        })
        .collect();
    let seeds: Vec<_> = SEEDS
        .iter()
        .map(|(seed, key, from, to)| json!({"seed": seed, "key": key, "from": from, "to": to}))
        .collect();
    let path =
        std::env::var("EXACT_STYLES_CASES").expect("EXACT_STYLES_CASES names the output file");
    let out = json!({"cases": rows, "unprinted": unprinted, "seeds": seeds, "page": page});
    std::fs::write(path, serde_json::to_vec(&out).unwrap()).unwrap();
}

#[test]
fn census_style_rows_have_printers() {
    use StyleId::*;
    for id in [
        Cx,
        Cy,
        R,
        Fill,
        Stroke,
        StrokeWidth,
        StrokeLinecap,
        StrokeLinejoin,
        AspectRatio,
        TextDecorationLine,
        LineClamp,
        GridTemplateColumns,
        Opacity,
        PointerEvents,
        ScrollSnapAlign,
        ScrollSnapType,
        TextOverflow,
    ] {
        assert!(
            matches!(disposition(id), Disposition::Print(_)),
            "{} needs its browser-qualified printer",
            id.name()
        );
    }
}

fn schema_inherits(id: StyleId) -> bool {
    exact_kernel_style::StyleMask::INHERITED.has(id)
}

fn seed_css(css: &str, from: &str, to: &str) -> Result<String, &'static str> {
    if css.matches(from).count() != 1 {
        return Err("a seed requires exactly one anchor");
    }
    Ok(css.replacen(from, to, 1))
}

#[test]
fn style_seed_anchors_refuse_missing_and_duplicate_matches() {
    assert!(seed_css("", "cx:", "cy:").is_err());
    assert!(seed_css("cx:1px;cx:2px;", "cx:", "cy:").is_err());
    assert_eq!(seed_css("cx:1px;", "cx:", "cy:").unwrap(), "cy:1px;");
}

#[test]
#[ignore = "manual app census measurement"]
fn constant_style_census() {
    fn discover(dir: &Path, paths: &mut Vec<std::path::PathBuf>) {
        if dir.join("app.contract").is_file() {
            paths.push(dir.into());
        }
        let mut children: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.is_dir() && p.file_name().unwrap() != "target")
            .collect();
        children.sort();
        for child in children {
            discover(&child, paths);
        }
    }
    let mut paths = vec![];
    for name in ["hello", "notes", "caltrain", "forma-starter", "duo-lab"] {
        paths.push(repository().join(format!("apps/{name}")));
    }
    discover(&repository().join("apps/web-fixture"), &mut paths);
    assert!(paths.len() >= 17, "the census covers the workload floor");
    println!("census entries: {}", paths.len());
    let mut counts = BTreeMap::<String, usize>::new();
    let mut unknown = vec![];
    for app in paths {
        let (plan, _) = match contract::compile_path_all(&app.join("app.contract"), true) {
            Ok(compiled) => compiled,
            Err(errors) => {
                unknown.push((
                    app.strip_prefix(repository()).unwrap().to_path_buf(),
                    errors.len(),
                ));
                continue;
            }
        };
        for node in plan.nodes.iter() {
            for binding in node.bindings.iter().map(|b| plan.binding(b)) {
                if binding.kind != exact_plan::BindingKind::Style {
                    continue;
                }
                let id = StyleId::ALL
                    .iter()
                    .copied()
                    .find(|s| *s as u16 == binding.id)
                    .unwrap();
                if !matches!(disposition(id), Disposition::Print(_)) {
                    *counts.entry(id.name().into()).or_default() += 1;
                }
            }
        }
    }
    println!("compiler-blocked entries: {unknown:?}");
    println!(
        "style memberships: {counts:?}; total {}",
        counts.values().sum::<usize>()
    );
}

#[test]
fn guide_examples_publish_logical_insets_and_a_script_free_grid() {
    use std::fs;
    let guide = include_str!("../../contract/reference/docs/recipes/corner-overlay.md");
    let mut blocks = guide.split("```contract\n").skip(1);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let app = tempfile::tempdir().unwrap();
    fs::create_dir(app.path().join("assets")).unwrap();
    fs::copy(
        root.join("apps/hello/app.json"),
        app.path().join("app.json"),
    )
    .unwrap();
    fs::copy(
        root.join("apps/apple-images/assets/sample.png"),
        app.path().join("assets/profile.png"),
    )
    .unwrap();
    let mut publish = |name: &str| {
        let source = blocks.next().unwrap().split_once("```").unwrap().0;
        fs::write(app.path().join("app.contract"), source).unwrap();
        let out = app.path().join(name);
        let result = crate::build(&crate::Build {
            app: app.path().into(),
            out: out.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        fs::read_to_string(out.join("index.html")).unwrap()
    };

    let overlay = publish("corner");
    let first_paint = overlay.rsplit_once("<script").unwrap().0;
    let (_, actions) = first_paint
        .split_once("aria-label=\"Open profile\"")
        .unwrap();
    let badge = actions.split_once("aria-label=\"Open updates\"").unwrap().1;
    let badge = badge.split_once('>').unwrap().0;
    for declaration in [
        "position:absolute;",
        "inset-block-start:0px;",
        "inset-inline-end:8px;",
    ] {
        assert!(badge.contains(declaration), "{badge}");
    }

    let grid = publish("grid");
    assert!(!grid.contains("<script"));
    assert!(grid.contains("display:grid;"));
    assert_eq!(grid.matches("grid-row:1;").count(), 2);
    assert_eq!(grid.matches("grid-column:1;").count(), 2);
    assert!(blocks.next().is_none());
}
