use super::{admit, fixture, refuse, Outcome, CHECK};
use crate::seeds::HARNESS;

#[test]
fn a_bare_span_cannot_override_an_earlier_grid_placement() {
    let page = r#"<style>
        #t {display:grid;position:relative;grid-template:10px 20px / 30px 40px}
        #item {grid-area:2 / 2;grid-column:span / span 3!important;grid-row:span / AUTO}
        </style>
        <div id="t"><div id="item" style="grid-column-start:SPAN;grid-area:1/1/span/2"
          data-offset-x="30" data-offset-y="10" data-expected-width="40"></div></div>"#;
    admit(page, CHECK);
    let moved = fixture(
        &page.replace("grid-area:2 / 2", "grid-area:2 / 1"),
        CHECK,
        HARNESS,
    );
    assert!(
        matches!(moved.outcome, Outcome::Differs(d) if d.attribute == "data-expected-width" && d.expected == "40" && d.got == "30")
    );
    refuse(
        &page.replace("span / span 3", "span / var(--count)"),
        CHECK,
        "value grid-column",
    );
}

#[test]
fn span_conflicts_leave_named_and_numeric_spans_different_widths() {
    let page = r#"<div id="t" style="display:grid;position:relative;
          grid-template-columns:[a] 30px [a] 40px [a] 50px;grid-auto-rows:10px">
        <div style="grid-column:2 a span / span 3" data-expected-width="30"></div>
        <div style="grid-column:span 2 / span a" data-offset-x="30" data-expected-width="90"></div>
        <div style="grid-column:1 / a 2 span" data-expected-width="70" data-offset-y="10"></div>
        </div>"#;
    admit(page, CHECK);
}

pub(crate) const FLOW: &str = r#"<script>
    function place(flow, point) {
        const board = document.getElementsByClassName('board')[0];
        board.style.gridAutoFlow = flow;
        const item = document.getElementById('moving');
        item.setAttribute('data-offset-x', point.x);
        item.setAttribute('data-offset-y', point.y);
        checkLayout('.board', false);
    }
    function verify() {
        checkLayout('.board', false);
        place('column', {x:'0', y:'15'});
        place('unknown-flow', {x:'0', y:'15'});
        place('', {x:'25', y:'0'});
        place('dense', {x:'25', y:'0'});
    }
    </script>
    <body onload="document.fonts.ready.then(() => { verify(); done(); })">
    <div>Placement after each change</div>
    <div style="position:relative">
        <div class="board" style="display:grid;grid-template:15px 20px / 25px 35px">
            <div id="moving" style="grid-row-start:auto" data-offset-x="25" data-offset-y="0"></div>
            <div style="grid-area:1 / 1" data-expected-width="25"></div>
        </div>
    </div>"#;

#[test]
fn each_flow_check_uses_the_last_valid_assignment() {
    let run = fixture(FLOW, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!(
        (
            run.reading.calls,
            run.reading.harness_tests,
            run.reading.expectations
        ),
        (5, 5, 15)
    );
    for (from, to, actual) in [
        ("data-offset-x=\"25\"", "data-offset-x=\"0\"", "25"),
        ("'unknown-flow', {x:'0'", "'unknown-flow', {x:'25'", "0"),
        ("'dense', {x:'25'", "'dense', {x:'0'", "25"),
    ] {
        let run = fixture(&FLOW.replace(from, to), "", HARNESS);
        assert!(matches!(run.outcome, Outcome::Differs(d)
            if d.attribute == "data-offset-x" && d.got == actual));
        assert_eq!(run.reading.expectations, 15);
    }
}

const ORDER: &str = r#"<script>
    function move(a, b) {
        let left = document.getElementById('left');
        let right = document.getElementById('right');
        left.style.order = a.rank;
        right.style.order = b.rank;
        left.setAttribute('data-offset-x', a.x);
        right.setAttribute('data-offset-x', b.x);
        checkLayout('.tiles', false);
    }
    function verify() {
        move({rank:'0', x:'0'}, {rank:'0', x:'30'});
        move({rank:'0', x:'30'}, {rank:'-1', x:'0'});
        move({rank:'1', x:'0'}, {rank:'10', x:'30'});
    }
    </script>
    <body onload="document.fonts.ready.then(() => { verify(); done(); })">
    <div id="label">Tiles in order</div>
    <div style="position:relative">
        <div class="tiles" style="display:grid;grid-template:10px / 30px 30px">
            <div id="left"></div><div id="right"></div>
        </div>
    </div>"#;

#[test]
fn changing_order_repositions_same_size_items_in_the_same_grid() {
    let run = fixture(ORDER, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.expectations), (3, 6));
    let stale = fixture(&ORDER.replace("rank:'10'", "rank:'0'"), "", HARNESS);
    assert!(matches!(stale.outcome, Outcome::Differs(d)
        if d.attribute == "data-offset-x" && d.expected == "0" && d.got == "30"));
}

#[test]
fn placement_helpers_require_a_grid_and_in_flow_items_even_without_text() {
    let items = ORDER.replace(r#"<div id="label">Tiles in order</div>"#, "");
    admit(&items, "");
    admit(&items.replace("display:grid", "display:inline-grid"), "");
    let flex = items
        .replace(
            "display:grid;grid-template:10px / 30px 30px",
            "display:flex",
        )
        .replace(r#"id="left""#, r#"id="left" style="width:30px""#)
        .replace(r#"id="right""#, r#"id="right" style="width:30px""#);
    refuse(&flex, "", "script");
    refuse(
        &items.replace(r#"id="left""#, r#"id="left" style="position:absolute""#),
        "",
        "script",
    );
    let flow = FLOW
        .replace("<div>Placement after each change</div>", "")
        .replace("display:grid", "display:block");
    refuse(&flow, "", "script");
}

#[test]
fn the_harness_log_cannot_become_a_target_on_the_second_check() {
    let check = |selector: &str| ORDER.replace("'.tiles'", &format!("'{selector}'"));
    let run = fixture(&check("body .tiles, #other"), "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.harness_tests), (3, 3));
    for selector in [
        ".tiles, #log",
        ".tiles, body > div:nth-child(3)",
        ".tiles, body > div + div + div",
    ] {
        refuse(&check(selector), "", "script");
    }
}

#[test]
fn generated_classes_cannot_change_grid_targets_in_the_reading() {
    let page = FLOW
        .replace(
            "<script>",
            "<style>#label::before{content:'';display:block}</style><script>",
        )
        .replace("<div>Placement after each change", r#"<div id="label">"#);
    let run = fixture(&page, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert!(run.html.unwrap().contains(r#"class="exact-before-8""#));
    refuse(
        &page.replace("'.board'", "'.board, .exact-before-8'"),
        "",
        "script",
    );
    let alias = page.replace(r#"class="board""#, r#"class="board exact-before-8""#);
    refuse(&alias, "", "script");
    refuse(&alias.replace("'board'", "'exact-before-8'"), "", "script");
}

#[test]
fn auto_placement_preserves_completion_cascade_and_local_measurements() {
    for (from, to) in [
        ("verify(); done();", "done(); verify();"),
        ("verify(); done();", "verify(); done(); done();"),
        ("verify(); done();", "verify();"),
        ("verify(); done();", "verify(); extra(); done();"),
        ("{ verify(); done(); }", "verify(); done()"),
        ("verify(); done(); })", "verify(); done(); }//)"),
        ("</script>", "done();</script>"),
        ("function verify()", "function extra()"),
        ("'.tiles', false", "'.tiles', true"),
        ("rank:'10'", "rank:'10', rank:'9'"),
        ("'10'", "compute()"),
        ("a.rank", "a.missing"),
        ("a.rank", "a.rank + 1"),
        ("'.tiles'", "'[data-offset-x]'"),
        ("'.tiles'", "'.tiles:last-child'"),
        ("id=\"label\"", "id=\"log\""),
        (
            "<script>",
            "<style>[data-offset-x]{width:4px}</style><script>",
        ),
        (
            "<script>",
            "<style>div:last-child{width:4px}</style><script>",
        ),
    ] {
        refuse(&ORDER.replace(from, to), "", "script");
    }
    refuse(
        &ORDER.replace("position:relative", "position:static"),
        "",
        "font",
    );
    refuse(&ORDER.replace("'right'", "'label'"), "", "script");
    let label_size = ORDER.replace(
        "right.setAttribute('data-offset-x',",
        "const label = document.getElementById('label');
        label.setAttribute('data-expected-height',",
    );
    refuse(&label_size, "", "font");
    refuse(
        &ORDER.replace("id=\"right\"", "id=\"right\" style=\"order:0!important\""),
        "",
        "script priority",
    );
    for value in ["inherit", "initial", "revert-layer", "var(--flow)"] {
        refuse(
            &FLOW.replace("unknown-flow", value),
            "",
            "value grid-auto-flow",
        );
    }
    refuse(
        &FLOW.replace("display:grid", "display:grid;grid-auto-flow:row"),
        "",
        "value grid-auto-flow",
    );
    let call = "place('unknown-flow', {x:'0', y:'15'});";
    refuse(&FLOW.replace(call, &call.repeat(61)), "", "script");
}
