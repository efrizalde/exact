use super::*;
use crate::seeds::HARNESS;

const GRIDS: &str = r#"<link rel="stylesheet" href="/fonts/ahem.css">
    <style>
        .grid { display:grid; position:relative; grid-template-columns:100px;
                width:max-content; height:100px; place-items:baseline; place-content:start;
                font:40px/1 Ahem; text-orientation:sideways }
        .small { writing-mode:vertical-lr; font-size:20px }
    </style>
    <script>setup({explicit_done:true});</script>
    <body onload="document.fonts.ready.then(() => { measure(); })">
    <div class="grid" id="one" data-expected-width="44">
        <div class="small">A</div><div data-offset-x="4">B</div>
    </div>
    <div class="grid" id="two" data-expected-width="40"><div>B</div></div>"#;

const PAIRS: &str = r##"<script>
    "use strict";
    function measure() {
        let values = ["auto", "max-content"];
        let minima = values.concat(["0px"]);
        var first = document.getElementById("one");
        var second = document.getElementById("two");
        minima.forEach(function (lo) {
            values.forEach(function (hi) {
                first.id = "one-" + lo + "-" + hi
                second.id = "two-" + lo + "-" + hi;
                first.style.gridTemplateColumns = "minmax(" + lo + ", " + hi + ")";
                second.style.gridTemplateColumns = "minmax(" + lo + ", " + hi + ")";
                checkLayout("#" + second.id, false);
                checkLayout("#" + first.id, false);
            });
        });
        done();
    }
</script>"##;

#[test]
fn each_pair_of_track_limits_rechecks_the_renamed_grids() {
    let run = fixture(GRIDS, PAIRS, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.harness_tests), (12, 12));
    assert_eq!((run.reading.elements, run.reading.expectations), (18, 18));
    let script = PAIRS.strip_prefix("<script").unwrap();
    assert!(run.html.unwrap().contains(script));

    let last = fixture(GRIDS, &PAIRS.replace("0px", "60px"), HARNESS);
    assert!(matches!(last.outcome, Outcome::Differs(d)
        if d.element.starts_with("div#two[") && d.expected == "40" && d.got == "60"));
    assert_eq!(last.reading.calls, 12);
}

#[test]
fn a_paragraph_moves_the_floats_without_moving_their_baseline_groups() {
    let page = GRIDS
        .replace("display:grid", "display:grid;float:left")
        .replace("width:max-content", "width:auto")
        .replace("<body ", "<body style='margin:0' ")
        .replace("})\">", "})\"><p>Track positions</p>")
        + "<br clear='all'>";
    for label in ["Track positions".into(), "More text ".repeat(60)] {
        let run = fixture(&page.replace("Track positions", &label), PAIRS, HARNESS);
        assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
        assert_eq!((run.reading.calls, run.reading.expectations), (12, 18));
        assert!(run.html.unwrap().contains(&label));
    }
    let vertical = page
        .replace("writing-mode:vertical-lr", "writing-mode:horizontal-tb")
        .replace(
            "width:auto; height:100px",
            "width:100px; writing-mode:vertical-lr",
        )
        .replace("data-expected-width", "data-expected-height")
        .replace(r#"class="small""#, r#"class="small" data-offset-y="24""#)
        .replace(r#"data-offset-x="4""#, r#"data-offset-y="0""#);
    admit(&vertical, PAIRS);
    for change in [
        page.replace("float:left", "float:none"),
        page.replace("position:relative", "position:static"),
        page.replace("width:auto", "width:50%"),
        page.replace("margin:0", "width:max-content"),
        page.replace("height:100px", "height:50%"),
        page.replace("<p>", "<p data-expected-height='18'>"),
        page.replace("id=\"two\"", "")
            .replace("<p>", "<p id='two'>"),
        page.replace(
            "<p>",
            "<div style='float:right;width:10px;height:50px'></div><p>",
        ),
        page.replace("data-offset-x", "data-total-x"),
        page.replace("data-offset-x", "data-expected-client-height"),
        page.replace("class=\"grid\" id", "class=\"grid\" data-offset-y='0' id"),
        page.replace("class=\"small\"", "class=\"small\" style='position:sticky'"),
    ] {
        refuse(&change, PAIRS, "font");
    }
}

#[test]
fn track_limits_require_stable_targets_and_bounded_writes() {
    for (from, to) in [
        ("let minima", "let values"),
        ("var first", "var document"),
        ("function (lo)", "function (second)"),
        ("function (hi)", "function (lo)"),
        ("+ lo +", "+ hi +"),
        ("+ hi\n", "+ hi "),
        ("+ hi;", "+ hi; first.remove();"),
        ("one-", "two-"),
        ("two-", "two."),
        ("second.id, false", "first.id, false"),
        ("second.id, false", "second.id, true"),
        ("gridTemplateColumns", "width"),
        ("0px", "window.innerWidth"),
        ("0px", "0px) 20px minmax(0px"),
        ("done();", ""),
        ("done();", "done(); measure();"),
    ] {
        refuse(GRIDS, &PAIRS.replacen(from, to, 1), "script");
    }
    for name in ["document", "eval", "checkLayout"] {
        refuse(GRIDS, &PAIRS.replace("first", name), "script");
    }
    for extra in [
        "<div id='one'></div>",
        "<div id='two-auto-auto'></div>",
        "<div id='log'></div>",
        "<style>#one { margin:1px }</style>",
        "<style>[id] { margin:1px }</style>",
        "<style>.grid:last-child { margin:1px }</style>",
    ] {
        refuse(&format!("{GRIDS}{extra}"), PAIRS, "script");
    }
    let wide = PAIRS.replace(
        r#""auto", "max-content""#,
        r#""auto", "min-content", "max-content", "1px", "2px", "3px", "4px""#,
    );
    refuse(GRIDS, &wide, "script");
}
