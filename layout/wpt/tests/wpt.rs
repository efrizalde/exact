#![forbid(unsafe_code)]
mod ahem;
mod compare;
mod css;
mod document;
#[cfg(test)]
mod findings;
#[path = "../../parity/tests/suite/floor.rs"]
mod floor;
mod input;
mod model;
mod model_names;
mod mutations;
#[path = "../../parity/tests/suite/style.rs"]
mod parity;
mod reading;
mod replaced;
mod replay;
mod runner;
mod suite;
mod values;

use ahem::Font;
use compare::{Checks, Difference, Reading};
use document::Document;
use input::Files;
use scraper::Html;
use std::panic::{catch_unwind, AssertUnwindSafe};

const VIEWPORT: [f32; 2] = [800., 600.];

#[derive(Debug, Clone)]
enum Outcome {
    Matched,
    Differs(Difference),
    Unsupported(String),
    Refused(String),
    Trapped(String),
}

impl Outcome {
    fn state(&self) -> usize {
        match self {
            Self::Matched => 0,
            Self::Differs(_) => 1,
            Self::Unsupported(_) => 2,
            Self::Refused(_) => 3,
            Self::Trapped(_) => 4,
        }
    }
}

struct Run {
    outcome: Outcome,
    area: Option<&'static str>,
    reading: Reading,
    /// The converter's reading of the document as HTML, for the browser replay.
    html: Option<String>,
}

impl Run {
    fn unsupported(reason: String) -> Self {
        Self {
            outcome: Outcome::Unsupported(reason),
            area: None,
            reading: Reading::default(),
            html: None,
        }
    }
}

fn evaluate(
    source: &str,
    path: &str,
    files: &Files,
    font: &Font<'_>,
    select: impl Fn(&str) -> bool,
) -> Run {
    let mut area = None;
    let mut html_reading = None;
    let result = catch_unwind(AssertUnwindSafe(|| {
        let html = Html::parse_document(source);
        document::encoding(source, &html)?;
        let doc = Document::parse(&html, source, path, files)?;
        if !doc.actions.is_empty() {
            let (outcome, reading, a, html_r) =
                runner::evaluate_scripted(&doc, path, files, font, select)?;
            area = Some(a);
            html_reading = Some(html_r);
            return Ok::<_, String>((outcome, reading));
        }
        let case = model::convert(&doc, path, files, font)?;
        let checks = Checks::new(&doc, &case)?;
        area = Some(case.area);
        html_reading = Some(reading::html(&doc, &case.reading));
        let nodes = case.nodes.clone();
        let hidden = case.hidden.clone();
        let rtl = case.rtl;
        let laid = match case.run() {
            Ok(laid) => laid,
            Err(exact_layout::LayoutRefusal::InvalidLength(_)) => {
                return Err("length out of range".into())
            }
            Err(reason) => {
                return Ok((Outcome::Refused(format!("{reason:?}")), Reading::default()));
            }
        };
        let reading = checks.compare(&doc, &nodes, &hidden, rtl, &laid, select)?;
        let outcome = reading
            .difference
            .clone()
            .map_or(Outcome::Matched, Outcome::Differs);
        Ok::<_, String>((outcome, reading))
    }));
    match result {
        Ok(Ok((outcome, reading))) => Run {
            outcome,
            area,
            reading,
            html: html_reading,
        },
        Ok(Err(reason)) => Run::unsupported(reason),
        Err(payload) => {
            let reason = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or("non-string panic");
            Run {
                outcome: Outcome::Trapped(reason.into()),
                area,
                reading: Reading::default(),
                html: None,
            }
        }
    }
}

#[cfg(test)]
mod seeds {
    use super::*;

    const WRONG_HEIGHT: &str = r#"
<style>div { width: 30px; height: 20px }</style>
<div id="t" data-expected-width="30" data-expected-height="21"></div>"#;

    #[test]
    fn seeded_width_only_changes_totals() {
        let normal = fixture_with(WRONG_HEIGHT, CHECK, HARNESS, |_| true);
        let seeded = fixture_with(WRONG_HEIGHT, CHECK, HARNESS, |attribute| {
            attribute == "data-expected-width"
        });
        let totals = |run: &Run| {
            let mut totals = [0; 5];
            totals[run.outcome.state()] += 1;
            totals
        };
        assert_eq!(totals(&normal), [0, 1, 0, 0, 0]);
        assert_eq!(totals(&seeded), [1, 0, 0, 0, 0]);
        assert!(matches!(&normal.outcome, Outcome::Differs(diff) if
            diff.element.starts_with("div#t[") && diff.attribute == "data-expected-height" &&
            diff.expected == "21" && diff.got == "20"));
        assert_eq!(
            (normal.reading.elements, normal.reading.expectations),
            (1, 2)
        );
        assert_eq!(
            (seeded.reading.elements, seeded.reading.expectations),
            (1, 1)
        );
    }

    pub(crate) const HARNESS: &str = concat!(
        r#"<script src="/resources/testharness.js"></script>"#,
        r#"<script src="/resources/testharnessreport.js"></script>"#,
        r#"<script src="/resources/check-layout-th.js"></script>"#,
    );
    pub(crate) const CHECK: &str = "<script>checkLayout('#t')</script>";

    pub(crate) fn fixture_files() -> Files {
        [
            "resources/testharness.js",
            "resources/testharnessreport.js",
            "resources/check-layout-th.js",
            "fonts/ahem.css",
        ]
        .into_iter()
        .map(|path| (path.into(), Vec::new()))
        .collect()
    }
    pub(crate) fn fixture(source: &str, script: &str, harness: &str) -> Run {
        fixture_with(source, script, harness, |_| true)
    }

    pub(crate) fn fixture_with(
        source: &str,
        script: &str,
        harness: &str,
        select: impl Fn(&str) -> bool,
    ) -> Run {
        evaluate(
            &format!("<!doctype html>{harness}{source}{script}"),
            "seed.html",
            &fixture_files(),
            &Font::read(None).unwrap(),
            select,
        )
    }

    pub(crate) fn admit(source: &str, script: &str) {
        let result = fixture(source, script, HARNESS);
        assert!(
            matches!(result.outcome, Outcome::Matched),
            "{:?} for {source}",
            result.outcome
        );
    }

    pub(crate) fn refuse(source: &str, script: &str, reason: &str) {
        let result = fixture(source, script, HARNESS);
        assert!(
            matches!(&result.outcome, Outcome::Unsupported(r) if r == reason),
            "{:?} for {source}",
            result.outcome
        );
    }

    #[test]
    fn seeded_checker_uses_coercion_strict_tolerance_and_first_attribute() {
        admit(
            r#"<div id="t" style="width:0; padding:3px; margin-left:4px" data-expected-width="0x6" data-expected-padding-top="3" data-expected-margin-left="4"></div>"#,
            CHECK,
        );
        admit(
            r#"<div id="t" style="width:0" data-expected-width=" "></div>"#,
            CHECK,
        );
        for (expected, got) in [("101", "100"), ("100px", "100")] {
            let result = fixture(
                &format!(
                    r#"<div id="t" style="width:100px" data-expected-width="{expected}" data-expected-height="99"></div>"#
                ),
                CHECK,
                HARNESS,
            );
            assert!(
                matches!(&result.outcome, Outcome::Differs(d)
                if d.attribute == "data-expected-width" && d.got == got),
                "{:?}",
                result.outcome
            );
        }
        admit(
            r#"<div id="t" style="width:100px" data-expected-width="100.99"></div>"#,
            CHECK,
        );
        let result = fixture(
            r#"<div id="t" style="padding:3px" data-expected-padding-top="3px"></div>"#,
            CHECK,
            HARNESS,
        );
        assert!(matches!(result.outcome, Outcome::Differs(d) if d.got == "3"));
    }

    #[test]
    fn seeded_scripts_require_order_and_a_complete_document() {
        for harness in [
            r#"<script src="/resources/check-layout-th.js"></script>"#,
            r#"<script src="/resources/check-layout-th.js"></script><script src="/resources/testharness.js"></script>"#,
        ] {
            let result = fixture(
                r#"<div id="t" data-expected-height="0"></div>"#,
                CHECK,
                harness,
            );
            assert!(
                matches!(result.outcome, Outcome::Unsupported(r) if r == "script harness order")
            );
        }
        for line in ['\n', '\r', '\u{2028}', '\u{2029}'] {
            let script = format!("<script>// comment{line}document.body.unknownMethod('0');\ncheckLayout('#t')</script>");
            refuse(
                r#"<meta charset="utf-8"><div id="t" data-expected-height="0"></div>"#,
                &script,
                "script",
            );
        }
        refuse(
            r#"<div class="t" data-expected-height="0"></div>"#,
            r#"<script>checkLayout('.t')</script><script class="t" data-expected-width="1"></script>"#,
            "script before document is ready",
        );
        let declaration = "<script>function /* gap */ checkLayout(selector) {}</script>";
        assert!(!document::has_check(
            declaration,
            "seed.html",
            &Files::new()
        ));
        assert!(document::has_check(
            "<script>// comment\u{2028}checkLayout('#t')</script>",
            "seed.html",
            &Files::new()
        ));
    }

    #[test]
    fn seeded_tree_and_font_admission() {
        for tag in ["datalist", "dir", "frameset", "noframes", "nobr", "li"] {
            let doc = format!(r#"<{tag} id="t" data-expected-display="inline"></{tag}>"#);
            refuse(&doc, CHECK, &format!("element {tag}"));
        }
        for (doc, reason) in [
            (
                r#"<body marginwidth="0"><div id="t" data-expected-width="800"></div>"#,
                "attribute body.marginwidth",
            ),
            (
                r#"<meta charset="utf-8"><style> .case {width:20px}</style><div class="case" id="t" data-expected-width="20"></div>"#,
                "selector  .case",
            ),
            (
                r#"<style>div:hover {width:20px}</style><div id="t"></div>"#,
                "selector div:hover",
            ),
            (
                r#"<style>#t{border:1px solid; border-width-inline-start:20px}</style><div id="t" data-expected-height="2"></div>"#,
                "property border-width-inline-start",
            ),
            (
                r#"<div id="t" style="margin-trim:inline"></div>"#,
                "value margin-trim",
            ),
            (
                r#"<meta charset="windows-1252"><div id="t" data-expected-height="0">é</div>"#,
                "document encoding",
            ),
            (
                r#"<style>html{margin-left:20px}</style><div id="t" data-offset-x="8"></div>"#,
                "root placement",
            ),
        ] {
            refuse(doc, CHECK, reason);
        }
        for (doc, script) in [
            (
                r#"<div id="t" style="font:10px Ahem;width:10ch" data-expected-width="100"></div>"#,
                CHECK,
            ),
            (
                r#"<link rel="stylesheet" href="/fonts/ahem.css"><div id="t" style="font:10px Ahem;width:10ex" data-expected-width="80"></div>"#,
                CHECK,
            ),
            (
                r#"<link rel="stylesheet" href="/fonts/ahem.css"><body onload="checkLayout('#t')"><div id="t" style="font:10px Ahem" data-expected-height="10">X</div>"#,
                "",
            ),
            (
                r#"<link rel="stylesheet" href="/fonts/ahem.css"><div id="t" data-expected-height="10"><span style="font:10px Ahem">X</span></div>"#,
                "<script>document.fonts.ready.then(()=>checkLayout('#t'))</script>",
            ),
        ] {
            refuse(doc, script, "font");
        }
    }

    #[test]
    fn seeded_anonymous_items_use_text_runs_and_suppress_whitespace() {
        let ready = "<script>document.fonts.ready.then(()=>checkLayout('#t'))</script>";
        let ahem = r#"<link rel="stylesheet" href="/fonts/ahem.css"><style>body{font:10px/1 Ahem}</style>"#;
        for display in ["inline-flex", "inline-grid"] {
            for (separator, width) in [
                ("<!-- split -->", 40),
                (r#"<span style="display:none"></span>"#, 40),
                (r#"<span style="position:absolute"></span>"#, 50),
            ] {
                let doc = format!(
                    r#"{ahem}<div id="t" style="display:{display};grid-auto-flow:column;gap:10px;font:10px/1 Ahem" data-expected-width="{width}">A{separator}B<span style="width:10px"></span></div>"#
                );
                admit(&doc, ready);
            }
            for white_space in [
                "normal",
                "nowrap",
                "pre-line",
                "pre",
                "pre-wrap",
                "break-spaces",
            ] {
                admit(&format!(r#"{ahem}<div id="t" style="display:{display};white-space:{white_space};font:10px/1 Ahem" data-expected-height="0">\n </div>"#).replace(r"\n", "\n"), ready);
            }
        }
    }

    #[test]
    fn seeded_break_separates_ahem_lines_and_refuses_other_break_boxes() {
        let ready = "<script>document.fonts.ready.then(()=>checkLayout('#t'))</script>";
        let source = r#"<link rel="stylesheet" href="/fonts/ahem.css"><style>body{font:10px/1 Ahem}</style><div id="t" style="display:inline-block" data-expected-width="20" data-expected-height="30">
A<br>AB<br>B
</div>"#;
        admit(source, ready);
        refuse(
            &source.replace("<br>", "<br data-x=1>"),
            ready,
            "br attributes",
        );
        refuse(&source.replace("<br>", "<br><br>"), ready, "br context");
        refuse(
            &source.replace("body{", "br{display:none}body{"),
            ready,
            "br style",
        );
    }

    #[test]
    fn seeded_geometry_refuses_unpublished_observations() {
        admit(
            r#"<div style="position:relative;border:3px solid;padding-left:2px">
          <div id="t" style="width:20.5px;height:10px;margin-left:3px;border:2px solid"
          data-offset-x="5" data-total-x="7" data-expected-client-width="21"
          data-expected-width="25" data-expected-bounding-client-rect-width="24.5"></div></div>"#,
            CHECK,
        );
        admit(
            r#"<style>html{position:relative;border:10px solid}body{margin:0}</style><div id="t" data-offset-x="10" data-total-x="10"></div>"#,
            CHECK,
        );
        let root = format!(
            r#"<html id="t" style="width:100px;border:10px solid" data-expected-client-width="800">{HARNESS}"#
        );
        let narrow = fixture("<div></div>", CHECK, &root);
        assert!(
            matches!(narrow.outcome, Outcome::Matched),
            "{:?}",
            narrow.outcome
        );
        let tall = fixture(r#"<div style="height:1000px"></div>"#, CHECK, &root);
        assert!(matches!(tall.outcome, Outcome::Unsupported(r) if r == "scrollbar geometry"));
        refuse(
            r#"<div id="t" style="width:200px;overflow:hidden;padding:10px" data-expected-scroll-width="320"><div style="width:300px"></div></div>"#,
            CHECK,
            "scrolling area",
        );
        refuse(
            r#"<div id="t" style="padding-top:0.1px" data-expected-padding-top="0.1"></div>"#,
            CHECK,
            "padding serialization",
        );
    }

    #[test]
    fn seeded_input_limits_refuse_before_layout() {
        let source = format!(
            r#"{}<div id="t" data-expected-height="0"></div>{}"#,
            "<div>".repeat(160),
            "</div>".repeat(160)
        );
        refuse(&source, CHECK, "document depth");
        for css in [
            "#t{font-size:1000000px;line-height:100}",
            "body{line-height:100}#t{font-size:1000000px}",
            "#t{font-size:1000000px;line-height:10000%}",
        ] {
            refuse(
                &format!(r#"<style>{css}</style><div id="t" data-expected-height="0"></div>"#),
                CHECK,
                "length out of range",
            );
        }
    }

    #[test]
    fn seeded_cascade_keeps_each_precedence_comparison_visible() {
        admit(include_str!("fixtures/cascade.html"), CHECK);
    }

    #[test]
    fn seeded_unmatched_rules_do_not_supply_declarations() {
        let source = r#"<style>.unused{writing-mode:sideways-rl;justify-items:right}</style>
            <div id="t" data-expected-height="0"></div>"#;
        admit(source, CHECK);
        refuse(&source.replace(".unused", "#t"), CHECK, "writing mode");
        refuse(
            &source.replace(".unused", "#t:hover"),
            CHECK,
            "selector #t:hover",
        );
    }

    #[test]
    fn seeded_html_defaults_keep_heading_and_monospace_geometry() {
        admit(
            r#"<h3 id="t" style="font-size:20px" data-expected-margin-top="20"></h3>"#,
            CHECK,
        );
        admit(
            r#"<pre id="t" data-expected-margin-top="13"><code style="display:block;width:2em"
            data-expected-width="26"></code></pre>"#,
            CHECK,
        );
        refuse(
            r#"<pre><code id="t" data-expected-display="inline">Text</code></pre>"#,
            CHECK,
            "font",
        );
    }

    #[test]
    fn seeded_viewport_propagation_requires_room_on_both_axes() {
        let page = r#"<style>body{overflow:auto}</style>
            <div id="t" style="width:20px;height:40px" data-expected-height="40"></div>"#;
        for overflow in ["auto", "scroll"] {
            let page = page.replace("auto", overflow);
            admit(&page, CHECK);
            for (small, large) in [
                ("width:20px", "width:900px"),
                ("height:40px", "height:700px"),
            ] {
                refuse(&page.replace(small, large), CHECK, "scrollbar geometry");
            }
        }
        refuse(
            &page.replace("overflow:auto", "overflow:scroll;display:none"),
            CHECK,
            "scrollbar geometry",
        );
    }

    #[test]
    fn seeded_ahem_units_require_the_face_at_the_check() {
        let page = r#"<link rel="stylesheet" href="/fonts/ahem.css"><style>body{font:10px Ahem}</style>
            <div id="t" style="font-size:2ch;width:4ch;height:5ex" data-expected-width="80"
            data-expected-height="80"></div>"#;
        let ready = "<script>document.fonts.ready.then(()=>checkLayout('#t'))</script>";
        admit(page, ready);
        refuse(page, CHECK, "font");
        refuse(&page.replace("10px Ahem", "10px monospace"), ready, "font");
    }

    #[test]
    fn seeded_static_selectors_and_additive_lengths_keep_their_meaning() {
        let page = r#"
          <style>
          main > div:first-child + div:nth-child(2n)[data-test="case"] {width:calc(25% + 1em - 2px)}
          main > div + div {width:1px}
          </style>
          <main style="width:200px;font:12px serif"><div></div>
          <div id="t" data-test="case" data-expected-width="60"></div></main>"#;
        admit(page, CHECK);
        refuse(
            &page.replace(":first-child", ":hover"),
            CHECK,
            "selector main > div:hover + div:nth-child(2n)[data-test=\"case\"]",
        );
        for calc in [
            "calc(25%+1em)",
            "calc(50% - 50% + 60px)",
            "calc(1dvw + 1px)",
        ] {
            refuse(
                &page.replace("calc(25% + 1em - 2px)", calc),
                CHECK,
                "value width",
            );
        }
    }

    #[test]
    fn seeded_load_callbacks_admit_only_literal_checks() {
        let page = r#"<script>window.addEventListener("load", function () {checkLayout('#t');});</script>
            <div id="t" style="height:20px" data-expected-height="20"></div>"#;
        admit(page, "");
        let assigned = page
            .replace(
                r#"window.addEventListener("load", function () "#,
                "window.onload = () => ",
            )
            .replace("});</script>", "};</script>");
        admit(&assigned, "");
        for effect in [
            "document.body.unknownSideEffect();",
            "for (let i = 0; i < 1; i++) {}",
        ] {
            refuse(
                &page.replace("checkLayout", &format!("{effect}checkLayout")),
                "",
                "script",
            );
        }
        refuse(
            &page.replace(r#""load""#, r#""DOMContentLoaded""#),
            "",
            "script",
        );
    }
}
