//! Seeds for inputs the converter once read differently from the browser,
//! or that could exhaust the test process. Each fails on the converter
//! before its repair.

use crate::{
    seeds::{admit, fixture, refuse, CHECK},
    values::Units,
    Outcome,
};

mod alignment;
pub(crate) mod auto_placement;
mod baselines;
mod margins;
mod sizing;
mod stretch;
mod tables;
mod track_pairs;
pub(crate) mod track_resizing;

const AHEM: &str = r#"<link rel="stylesheet" href="/fonts/ahem.css">"#;
const READY: &str = "<script>document.fonts.ready.then(()=>checkLayout('#t'))</script>";

pub(crate) const TABLE_CAPTION: &str = r#"<style>
        #t {display:flex;position:relative;align-items:baseline}
        table {border-spacing:0}
        #t > div,td {font-size:20px;line-height:0}
        td {padding:4px}
        span {display:inline-block;width:1em;height:1em}
        </style><div id="t"><div data-offset-y="4"><span></span></div>
        <table data-offset-y="0">
          <caption style="block-size:24px;caption-side:bottom">Bottom</caption>
          <tr style="vertical-align:baseline"><td><span></span><br><span></span></td></tr>
        </table></div>"#;

pub(crate) const INLINE_IMAGES: &str = r#"<div id="t">
    <div style="position:relative" data-expected-height="18">
        <img width="12" height="1" data-offset-y="13"></div>
    <div style="position:relative" data-expected-height="24">
        <img width="12" height="20" data-offset-y="0"></div>
    <div style="position:relative;line-height:17px" data-expected-height="17">
        <img width="12" height="1" style="font-size:0;margin-bottom:2px" data-offset-y="11"></div>
    <div style="position:relative;font:16px Ahem" data-expected-height="16">
        <img width="12" height="1" data-offset-y="12"></div>
    </div>"#;

#[test]
fn inline_images_share_the_parent_font_baseline_without_text() {
    admit(&format!("{AHEM}{INLINE_IMAGES}"), READY);
}

pub(crate) const VERTICAL_SCROLLPORT: &str = r#"<div id="t" style="overflow:auto;width:200px;height:180px;border:3px solid"
        data-expected-client-width="200" data-expected-client-height="180">
        <div style="height:1200px" data-expected-height="1200"></div></div>"#;

#[test]
fn vertical_scrollports_clip_content_at_the_viewport_boundary() {
    let page = VERTICAL_SCROLLPORT;
    admit(page, CHECK);
    for outside in [
        page.replace("overflow:auto", "overflow:visible"),
        page.replace("height:180px", "height:700px"),
        page.replace("height:180px", "height:180px;margin-bottom:500px"),
        page.replace("height:1200px", "height:1200px;width:300px"),
        page.replace("height:1200px", "height:1200px;position:absolute;top:0"),
        page.replace(
            "overflow:auto",
            "overflow:auto;display:flex;flex-direction:column-reverse",
        )
        .replace("height:1200px", "height:1200px;flex:none"),
        format!(r#"{page}<div style="height:600px"></div>"#),
    ] {
        refuse(&outside, CHECK, "scrollbar geometry");
    }
    let nested = r#"<div id="t" style="overflow:auto;height:100px" data-expected-height="100">
        <div style="overflow:auto;width:100px;height:200px">
            <div style="width:110px;height:5px"></div>
        </div></div>"#;
    refuse(nested, CHECK, "scrollbar geometry");
    admit(&nested.replace("110px", "90px"), CHECK);
    let reveal = r#"<script>t.style.overflow = 'visible'; checkLayout('#t');</script>"#;
    refuse(page, reveal, "scrollbar geometry");
}

#[test]
fn sticky_grid_offsets_follow_the_nearest_scrollport() {
    for (overflow, top, expected) in [
        ("visible", "40px", 10),
        ("auto", "40px", 40),
        ("visible", "50%", 60),
        ("auto", "50%", 130),
        ("visible", "500px", 238),
        ("auto", "500px", 338),
        ("visible", "35.5px", 6),
    ] {
        let page = format!(
            r#"<div style="overflow:auto;width:200px;height:180px;border:3px solid">
            <div style="height:30px"></div>
            <div id="t" style="display:grid;grid-template-rows:100px 100px 160px;
                grid-template-columns:100px;height:260px;position:relative;overflow:{overflow}">
                <div style="position:-webkit-sticky!important;position:sticky;top:{top};
                    height:20px;border:1px solid;align-self:start"
                    data-offset-y="{expected}" data-total-y="{}">
                    <div style="margin-top:4px;height:5px" data-offset-y="4"></div>
                </div>
                <div style="grid-row:3" data-offset-y="200"></div>
            </div><div style="height:1200px"></div></div>"#,
            expected + 1
        );
        admit(&page, CHECK);
        let natural = page.replace(&format!("position:sticky;top:{top}"), "position:relative");
        let run = fixture(&natural, CHECK, crate::seeds::HARNESS);
        assert!(matches!(run.outcome, Outcome::Differs(d)
            if d.attribute == "data-offset-y" && d.got == "0"));
    }
}

#[test]
fn sticky_offsets_respect_alignment_and_the_viewport() {
    for (insets, x, y) in [
        ("top:20px;left:35px", 40, 30),
        ("bottom:50px;right:50px", 30, 10),
        ("left:30px;right:70px;top:10px;bottom:90px", 30, 10),
    ] {
        admit(
            &format!(
                r#"<div id="t" style="position:relative;overflow:auto;width:120px;height:100px;border:3px solid">
                <div style="display:grid;grid-template-rows:100px;place-items:center;height:200px">
                    <div style="position:sticky;width:40px;height:40px;{insets}"
                        data-offset-x="{x}" data-offset-y="{y}"></div>
                </div></div>"#
            ),
            CHECK,
        );
    }
    admit(
        r#"<div id="t" style="height:270px">
            <div style="width:90px;position:sticky;top:40px;left:30px;height:31px;border:2px solid"
                data-offset-x="30" data-offset-y="40">
                <div style="position:absolute;top:6px;left:3px;height:4px" data-offset-x="3" data-offset-y="6"></div>
            </div></div>"#,
        CHECK,
    );
}

#[test]
fn a_lone_sticky_inset_can_move_the_box_past_the_scrollport() {
    for (height, insets, expected) in [
        (40, "top:90px", 140),
        (40, "top:90px;bottom:0", 110),
        (40, "top:auto", 80),
        (120, "top:10px", 60),
        (120, "top:10px;bottom:0", 30),
    ] {
        let page = format!(
            r#"<div style="overflow:hidden;width:100px;height:100px">
            <div id="t" style="display:grid;grid-template-columns:200px;grid-template-rows:100px;
                place-items:center;position:relative;top:-50px;width:100px;height:200px;
                writing-mode:vertical-lr;direction:rtl">
                <div style="position:sticky;width:40px;height:{height}px;{insets}"
                    data-offset-y="{expected}"></div>
            </div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn opposing_sticky_insets_yield_at_the_containing_blocks_logical_end() {
    for (mode, direction, x, y) in [
        ("vertical-rl", "ltr", 20, 40),
        ("vertical-lr", "rtl", 40, 20),
        ("vertical-rl", "rtl", 20, 20),
        ("vertical-lr", "ltr", 40, 40),
        ("horizontal-tb", "rtl", 20, 40),
        ("horizontal-tb", "ltr", 40, 40),
    ] {
        for child in ["", "writing-mode:horizontal-tb;direction:ltr"] {
            let page = format!(
                r#"<div id="t" style="position:relative;overflow:hidden;
                writing-mode:{mode};direction:{direction};width:100px;height:100px">
                <div style="position:sticky;left:40px;right:40px;top:40px;bottom:40px;
                    width:40px;height:40px;{child}" data-offset-x="{x}" data-offset-y="{y}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

pub(crate) const STICKY_GRID: &str = r#"<style>
    #item { position: sticky; position: -WEBKIT-STICKY !important; top: 40px; height: 20px }
    </style><div style="overflow:auto;width:200px;height:100px">
    <div style="height:30px"></div>
    <div id="t" style="display:grid;position:relative;height:180px">
        <div id="item" data-offset-y="10"></div>
    </div></div>"#;

pub(crate) const CHANGE_SCROLLPORT: &str = r#"setup({explicit_done:true});
    checkLayout('#t', false);
    t.style.overflow = 'auto';
    item.setAttribute('data-offset-y', '40');
    checkLayout('#t', true);"#;

#[test]
fn sticky_offsets_follow_scrollport_edits() {
    let script = format!("<script>{CHANGE_SCROLLPORT}</script>");
    let run = fixture(STICKY_GRID, &script, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.expectations), (2, 2));
    let stale = fixture(
        STICKY_GRID,
        &script.replace("'auto'", "'visible'"),
        crate::seeds::HARNESS,
    );
    assert!(matches!(stale.outcome, Outcome::Differs(d)
        if d.attribute == "data-offset-y" && d.got == "10" && d.expected == "40"));
}

pub(crate) const STICKY_ROWS: &str = r#"<div style="position:relative;padding-top:4px">
    <div id="board" style="display:grid;grid-template-columns:30px">
        <div id="tile" style="position:sticky;bottom:570px;grid-row:mark;height:100%"></div>
    </div></div>"#;

pub(crate) const MOVE_STICKY_LINE: &str = r#"setup({explicit_done:true});
    board.style.gridTemplateRows = '10px [mark] 20px';
    tile.setAttribute('data-offset-y', '4');
    checkLayout('#board', false);
    board.style.gridTemplateRows = '22px [mark] 8px';
    tile.setAttribute('data-offset-y', '14');
    checkLayout('#board', false);
    board.style.gridTemplateRows = '12px [mark] 18px';
    tile.setAttribute('data-offset-y', '4');
    checkLayout('#board', true);"#;

#[test]
fn sticky_offsets_follow_a_line_move_inside_an_unchanged_grid() {
    let script = format!("<script>{MOVE_STICKY_LINE}</script>");
    let run = fixture(STICKY_ROWS, &script, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.expectations), (3, 3));
    let stale = fixture(
        STICKY_ROWS,
        &script.replace("'14'", "'16'"),
        crate::seeds::HARNESS,
    );
    assert!(matches!(stale.outcome, Outcome::Differs(d)
        if d.attribute == "data-offset-y" && d.got == "14" && d.expected == "16"));
}

#[test]
fn sticky_offsets_require_the_text_that_positions_their_parent() {
    let page = r#"<p>Track positions</p>
        <div id="t" style="float:left;display:grid;position:relative;width:40px;height:90px;
            grid-template-rows:repeat(auto-fill,30px)">
            <div style="grid-row:1;position:sticky;top:60px" data-offset-y="10"></div>
        </div>"#;
    refuse(page, CHECK, "font");
    admit(
        &page
            .replace("Track positions", "")
            .replace("\"10\"", "\"44\""),
        CHECK,
    );
    admit(
        &page.replace("data-offset-y=\"10\"", "data-expected-height=\"30\""),
        CHECK,
    );
}

#[test]
fn a_float_or_wrapping_column_can_move_a_sticky_box_across_axes() {
    let atom = r#"<span style="display:inline-block;height:1px;width:1px"></span>"#;
    let sticky = r#"<div style="position:sticky;left:150px;width:10px;height:10px"
        data-offset-x="42"></div>"#;
    let float = format!(
        r#"<div style="float:left;width:100px;font-size:60px">{atom}</div>
        <div style="height:65px"></div>
        <div id="t" style="position:relative;display:flow-root;width:200px;height:180px">
            {sticky}</div>"#
    );
    let wrap = format!(
        r#"<div style="display:flex;flex-direction:column;flex-wrap:wrap;width:300px;height:90px;align-content:start">
        <div style="font-size:60px;width:100px">{atom}</div>
        <div id="t" style="position:relative;width:200px;height:25px">{sticky}</div></div>"#
    );
    for page in [float, wrap] {
        refuse(&page, CHECK, "font");
        admit(
            &page
                .replace(atom, "")
                .replace("font-size:60px", "height:69px"),
            CHECK,
        );
    }
}

#[test]
fn a_body_break_can_move_the_sticky_parent_below_a_float() {
    let page = r#"<div style="float:left;width:100px;height:10px"></div><br>
        <div id="t" style="display:flow-root;position:relative;width:200px;height:180px">
        <div style="position:sticky;left:150px;width:10px;height:10px"
            data-offset-x="142"></div></div>"#;
    refuse(page, CHECK, "br context");
    admit(
        &page.replace("<br>", "").replace("\"142\"", "\"42\""),
        CHECK,
    );
}

#[test]
fn sticky_offsets_depend_on_the_parent_line_strut_even_without_text() {
    let page = r#"<div style="font-size:60px">
        <span style="display:inline-block;height:1px;width:1px"></span></div>
        <div id="t" style="position:relative;height:180px">
            <div style="position:sticky;top:150px;height:10px" data-offset-y="73"></div>
        </div>"#;
    refuse(page, CHECK, "font");
    admit(
        &page.replace("data-offset-y=\"73\"", "data-expected-height=\"10\""),
        CHECK,
    );
    let horizontal = page
        .replace("top:150px", "left:50px;width:10px")
        .replace("data-offset-y=\"73\"", "data-offset-x=\"42\"");
    refuse(&horizontal, CHECK, "font");
    let verified = horizontal.replace("font-size:60px", "font:60px/1 Ahem");
    admit(&format!("{AHEM}{verified}"), READY);
}

#[test]
fn sticky_offsets_require_the_block_extent_of_body_breaks() {
    let page = r#"<br><div id="t" style="height:180px;position:relative">
        <div style="position:sticky;top:100px;height:10px" data-offset-y="74"></div></div>"#;
    refuse(page, CHECK, "br context");
    admit(&page.replace("<br>", "").replace("\"74\"", "\"92\""), CHECK);
    admit(
        &page.replace("data-offset-y=\"74\"", "data-expected-height=\"10\""),
        CHECK,
    );
    let horizontal = page
        .replace("top:100px", "left:50px;width:10px")
        .replace("data-offset-y=\"74\"", "data-offset-x=\"42\"");
    refuse(&horizontal, CHECK, "br context");
    admit(&horizontal.replace("<br>", ""), CHECK);
}

#[test]
fn sticky_margins_need_the_containing_blocks_inline_basis() {
    let page = r#"<div id="t" style="display:grid;position:relative;overflow:hidden;
        width:200px;height:100px;grid-template-columns:200px;grid-template-rows:100px">
        <div style="writing-mode:vertical-rl;position:sticky;height:20px;
            top:90px;margin-bottom:20px" data-offset-y="60"></div></div>"#;
    admit(page, CHECK);
    for value in ["10%", "calc(5% + 10px)"] {
        let percentage = page.replace("margin-bottom:20px", &format!("margin-bottom:{value}"));
        admit(&percentage.replace("vertical-rl", "horizontal-tb"), CHECK);
        refuse(&percentage, CHECK, "sticky orthogonal margin");
    }
}

#[test]
fn sticky_offsets_require_the_space_between_atomic_inlines() {
    let page = r#"<div style="display:inline-grid;width:100px;height:30px"></div> <div id="t"
        style="position:relative;display:inline-grid;width:100px;height:30px">
        <div style="position:sticky;left:130px;width:20px;height:10px" data-offset-x="18"></div>
        </div>"#;
    for prefix in ["", "<div></div>"] {
        let spaced = format!("{prefix}{page}");
        refuse(&spaced, CHECK, "font");
        let adjacent = spaced.replace("> <", "><").replace("\"18\"", "\"22\"");
        refuse(&adjacent, CHECK, "font");
        admit(
            &format!(r#"{AHEM}<body style="font:16px/1 Ahem">{adjacent}"#),
            READY,
        );
        admit(
            &spaced.replace("data-offset-x=\"18\"", "data-expected-width=\"20\""),
            CHECK,
        );
    }
    refuse(
        &page.replace("data-offset-x", "data-total-x"),
        CHECK,
        "font",
    );
    refuse(
        &page.replace("data-offset-x=\"18\"", "id=\"item\""),
        "<script>item.setAttribute('data-offset-x', '18'); checkLayout('#t');</script>",
        "font",
    );
}

#[test]
fn sticky_projection_refuses_unmodeled_limits() {
    for (from, to, reason) in [
        (
            "width:200px",
            "width:200px;padding:10px",
            "sticky scroller padding",
        ),
        (
            "position:relative",
            "position:sticky",
            "sticky-nested-or-inline",
        ),
        (
            "height: 20px",
            "height: 20px;margin:auto",
            "sticky placement",
        ),
    ] {
        refuse(&STICKY_GRID.replace(from, to), CHECK, reason);
    }
    refuse(
        STICKY_GRID,
        "<script>item.style.position = '-webkit-sticky'; checkLayout('#t');</script>",
        "value position",
    );
}

#[test]
fn grid_template_changes_recompute_names_and_clear_areas() {
    let page = r#"<style>
        .board {display:grid;position:relative;grid-auto-flow:row dense;
                grid-auto-columns:5px;grid-auto-rows:10px}
        #anchor {grid-column:mark}
        </style>
        <script>
        function place(columns, areas, point) {
            var grid = document.getElementsByClassName('board')[0];
            grid.style.gridTemplateColumns = columns;
            grid.style.gridTemplateAreas = areas;
            var probe = document.getElementById('probe');
            probe.setAttribute('data-offset-x', point.left);
            probe.setAttribute('data-offset-y', point.top);
            checkLayout('.board', false);
        }
        function run() {
            place('[mark] 20px', '"a ."', {'left':'20', 'top':'0'});
            place('[mark] 20px', '', {'left':'0', 'top':'10'});
            place('30px [mark] 10px', '', {'left':'0', 'top':'0'});
            done();
        }
        </script>
        <script>setup({explicit_done:true});</script>
        <body onload="document.fonts.ready.then(() => { run(); })">
        <div class="other board"><div id="anchor"></div><div id="probe"></div></div>"#;
    let run = fixture(page, "", crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.expectations), (3, 6));
    let stale = fixture(
        &page.replace("'top':'10'", "'top':'0'"),
        "",
        crate::seeds::HARNESS,
    );
    assert!(matches!(stale.outcome, Outcome::Differs(d)
        if d.attribute == "data-offset-y" && d.got == "10"));
    for (from, to) in [
        ("point.top", "other.top"),
        ("point.top", "point.top + 10"),
        ("columns, areas", "columns, columns"),
        ("'left':'20'", "'left':'10', left:'20'"),
        ("'left':'20'", "left:probe.offsetLeft"),
        ("'top':'10'", "unused:'10'"),
        ("function place", "functionplace"),
        ("var grid", "var document"),
        ("var probe", "if (false) return; var probe"),
        ("'board')[0]", "'board')[1]"),
        ("'probe'", "'missing'"),
        ("checkLayout('.board'", "checkLayout('[data-offset-y]'"),
        ("() =>", "()\n=>"),
        ("done();", "done(); run();"),
        ("done();", ""),
    ] {
        refuse(&page.replace(from, to), "", "script");
    }
    for selector in ["[data-offset-x]", "body > div:last-child #probe"] {
        let unstable = page.replace("</style>", &format!("{selector}{{height:5px}}</style>"));
        refuse(&unstable, "", "script");
    }
    refuse(
        &page.replace("display:grid", "display:grid;grid-template-areas:'x y'"),
        "",
        "value grid-template-areas",
    );
    refuse(
        &page.replace(
            "display:grid",
            "display:grid;grid-template-columns:5px!important",
        ),
        "",
        "script priority",
    );
    refuse(
        &page.replace("30px [mark]", "calc(10px + 5%) [mark]"),
        "",
        "script dynamic calc",
    );
    let call = "place('[mark] 20px', '', {'left':'0', 'top':'10'});";
    refuse(&page.replace(call, &call.repeat(50)), "", "script");
}

#[test]
fn grid_template_line_moves_inside_an_unchanged_grid_box() {
    let page = r#"<div style="position:relative;padding-top:4px">
        <div id="board" style="display:grid;grid-template-columns:30px">
            <div id="tile" style="grid-row:mark;height:100%"></div>
        </div></div>"#;
    let script = r#"<script>
        board.style.gridTemplateRows = '10px [mark] 20px';
        tile.setAttribute('data-expected-height', '20');
        tile.setAttribute('data-offset-y', '14');
        checkLayout('#board', false);
        board.style.gridTemplateRows = '10px 20px [mark]';
        tile.setAttribute('data-expected-height', '0');
        tile.setAttribute('data-offset-y', '34');
        checkLayout('#board', false);
        board.style.gridTemplateRows = '20px [mark] 10px';
        tile.setAttribute('data-expected-height', '10');
        tile.setAttribute('data-offset-y', '24');
        checkLayout('#board', false);
        board.style.gridTemplateRows = '20px [mark] 40px';
        tile.setAttribute('data-expected-height', '40');
        checkLayout('#board');
    </script>"#;
    admit(page, script);
    let stale = fixture(
        page,
        &script.replace("10px 20px [mark]", "10px [mark] 20px"),
        crate::seeds::HARNESS,
    );
    assert!(matches!(stale.outcome, Outcome::Differs(d)
        if d.attribute == "data-expected-height" && d.got == "20"));
}

#[test]
fn grid_template_auto_repeat_rechecks_each_item_after_collapsing_tracks() {
    let page = r#"<div id="board" style="display:grid;position:relative;width:60px">
        <div id="a"></div><div id="b"></div></div>"#;
    let script = r#"<script>
        function tracks(id, columns) {
            const board = document.getElementById(id);
            board.style.gridTemplateColumns = columns;
        }
        function move(id, column) {
            let child = document.getElementById(id);
            child.style.gridColumn = column;
        }
        function observe(...items) {
            for (let item of items) {
                let box = document.getElementById(item.name);
                box.setAttribute('data-offset-x', item.x);
            }
            checkLayout('#board', false);
        }
        move('b', '3');
        tracks('board', 'repeat(auto-fill, 20px)');
        observe({name:'a', x:'0'}, {name:'b', x:'40'});
        tracks('board', 'repeat(auto-fit, 20px)');
        observe({name:'a', x:'0'}, {name:'b', x:'20'});
        done();
        </script>"#;
    let run = fixture(page, script, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.expectations), (2, 4));
    admit(&format!(r#"<div id="log"></div>{page}"#), script);
    let stale = fixture(
        page,
        &script.replace("auto-fit", "auto-fill"),
        crate::seeds::HARNESS,
    );
    assert!(matches!(stale.outcome, Outcome::Differs(d)
        if d.attribute == "data-offset-x" && d.got == "40"));
    for (from, to) in [
        ("name:'b'", "name:other.name"),
        ("name:'b'", "other:'b'"),
        ("of items", "of others"),
        ("of items", "of items.slice(1)"),
        ("item of items", "items of items"),
        ("let box", "if (!item.x) continue; let box"),
        ("let box", "let item"),
        ("item.x);", "item.x); box.style.width = item.x;"),
        ("gridColumn =", "opacity ="),
        ("function tracks", "function done"),
        ("tracks(", "Math("),
        ("move('b', '3');", "move('b');"),
        ("'repeat(auto-fit, 20px)'", "getTracks()"),
        ("checkLayout('#board', false)", "checkLayout('#board')"),
        ("done();", "done(); done();"),
        ("done();", "move('a', '1'); done();"),
    ] {
        refuse(page, &script.replace(from, to), "script");
    }
    refuse(
        &format!(r#"{page}<div id="other"></div>"#),
        &script.replace("#board", "#board, #other"),
        "unchecked target",
    );
    let strict = script.replace("<script>", "<script>'use strict';");
    refuse(page, &strict.replace("tracks(", "static("), "script");
    // The other eight actions include both checks, one per record list.
    let row = "{name:'a', x:'0'}, ";
    let repeat = |count| script.replacen(row, &row.repeat(count), 1);
    admit(page, &repeat(248));
    refuse(page, &repeat(249), "script");
}

#[test]
fn grid_auto_margins_follow_direct_and_inherited_font_size() {
    let page = format!(
        r#"{AHEM}<div id="grid" style="display:grid;position:relative;width:120px;height:80px;font:10px/1 Ahem">
        <div id="item" style="margin:auto" data-offset-x="50" data-offset-y="35">XX</div></div>"#
    );
    for target in ["item", "grid"] {
        let script = format!(
            r#"<script>setup({{explicit_done:true}});
            document.fonts.ready.then(() => {{
                checkLayout('#grid', false);
                {target}.style.fontSize = "20px";
                item.setAttribute("data-offset-x", "40");
                item.setAttribute("data-offset-y", "30");
                checkLayout('#grid', true);
            }});</script>"#
        );
        let run = fixture(&page, &script, crate::seeds::HARNESS);
        assert!(
            matches!(run.outcome, Outcome::Matched),
            "{target}: {:?}",
            run.outcome
        );
        assert_eq!((run.reading.calls, run.reading.expectations), (2, 4));
        admit(&page.replace("10px/1", "10px"), &script);
        let stale = fixture(&page, &script.replace("40", "50"), crate::seeds::HARNESS);
        assert!(matches!(stale.outcome, Outcome::Differs(d)
            if d.attribute == "data-offset-x" && d.got == "40"));
    }
}

#[test]
fn font_resize_requires_live_sizes_on_element_boxes() {
    let script = r#"<script>document.fonts.ready.then(() => {
        grid.style.fontSize = "20px";
        checkLayout('#grid');
    });</script>"#;
    let empty = r#"<div id="grid" data-expected-height="0"></div>"#;
    refuse(empty, script, "script dynamic font");
    for contents in [
        "XX",
        r#"<canvas width="10" height="10"></canvas>"#,
        r#"<div style="font-size:150%">XX</div>"#,
        r#"<div style="width:calc(1em + 10%)">XX</div>"#,
    ] {
        let page = format!(
            r#"{AHEM}<div id="grid" style="display:grid;width:120px;font:10px/1 Ahem"
                data-expected-width="120">{contents}</div>"#
        );
        refuse(&page, script, "script dynamic font");
    }
    let fixed = format!(
        r#"{AHEM}<div id="grid" style="font:10px/1 Ahem" data-expected-height="10">X</div>"#
    );
    refuse(
        &fixed,
        &script.replace("fontSize", "lineHeight"),
        "script dynamic font",
    );
}

#[test]
fn seeded_repeated_checker_calls_are_bounded_before_they_are_stored() {
    let targets = r#"<div class="t" data-expected-height="0"></div>"#.repeat(1000);
    let calls = |n: usize| {
        format!(
            "<script>{}checkLayout('.t')</script>",
            "checkLayout('.t', false);".repeat(n - 1)
        )
    };
    // Each call visits 1,000 targets and their parent: 2,000 visits a call.
    admit(&targets, &calls(32));
    refuse(&targets, &calls(33), "checker visits");
}

#[test]
fn seeded_calc_cancels_before_it_narrows() {
    admit(
        r#"<div id="t" style="width:calc(1000000px + 50.03125px - 1000000px)" data-expected-bounding-client-rect-width="51"></div>"#,
        CHECK,
    );
    // Every additive calculation over these terms is exact in f64.
    let units = Units {
        em: 16.,
        rem: 16.,
        ahem: false,
    };
    let terms = [
        ("1000000px", 1_000_000.),
        ("999999.5px", 999_999.5),
        ("50.03125px", 50.031_25),
        ("0.03125px", 0.031_25),
        ("62500em", 1_000_000.),
        ("3.5em", 56.),
    ];
    let mut accepted = 0;
    for (a, x) in terms {
        for (b, y) in terms {
            for (c, z) in terms {
                for (op1, s1) in [("+", 1.), ("-", -1.)] {
                    for (op2, s2) in [("+", 1.), ("-", -1.)] {
                        let exact: f64 = x + s1 * y + s2 * z;
                        let value = format!("calc({a} {op1} {b} {op2} {c})");
                        let Ok(px) = units.translate_length(&value, true) else {
                            assert!(exact.abs() > 1_000_000., "{value} refused");
                            continue;
                        };
                        accepted += 1;
                        assert_eq!(px, format!("{}px", exact as f32), "{value}");
                    }
                }
            }
        }
    }
    assert!(accepted >= 500, "{accepted} calculations accepted");
}

#[test]
fn seeded_every_selected_target_supplies_an_expectation() {
    let page =
        r#"<div><div class="case" data-expected-height="0"></div><div class="case"></div></div>"#;
    refuse(
        page,
        "<script>checkLayout('.case')</script>",
        "unchecked target",
    );
    admit(
        &page.replace(
            r#"class="case">"#,
            r#"class="case" data-expected-width="784">"#,
        ),
        "<script>checkLayout('.case')</script>",
    );
}

#[test]
fn seeded_titled_style_elements_are_refused() {
    refuse(
        r#"<style title="first">#t{width:20px}</style><style title="second">#t{width:40px}</style><div id="t" data-expected-width="20"></div>"#,
        CHECK,
        "stylesheet title",
    );
}

#[test]
fn seeded_atomic_inline_spacing_only_allows_local_geometry() {
    let page = r#"<div></div><canvas width="30" height="20"></canvas>
        <div id="t" style="display:inline-grid;position:relative;grid-template:20px / 10px 40px"
             data-expected-width="50">
          <div style="grid-column:2" data-offset-x="10" data-expected-height="20"></div>
        </div>"#;
    let run = fixture(page, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.elements, run.reading.expectations), (2, 3));
    assert!(run.html.unwrap().contains("</canvas>\n        <div"));
    admit(
        &page.replace(
            r#"<canvas width="30" height="20"></canvas>"#,
            r#"<div style="display:inline-flex;width:30px;height:20px"></div>"#,
        ),
        CHECK,
    );
    let changed = page.replace(r#"data-offset-x="10""#, r#"data-offset-x="11""#);
    assert!(matches!(
        fixture(&changed, CHECK, crate::seeds::HARNESS).outcome,
        Outcome::Differs(diff) if diff.attribute == "data-offset-x" && diff.got == "10"
    ));
    for unsafe_page in [
        page.replace("position:relative", "position:static"),
        page.replace("data-expected-width", "data-offset-y"),
        page.replace("data-expected-width", "data-expected-client-width"),
        format!(r#"<body data-expected-height="20">{page}"#),
        page.replace("</canvas>", "</canvas>X"),
        page.replace("<div></div>", r#"<div style="float:left"></div>"#),
        page.replace("<div></div>", r#"<div style="position:absolute"></div>"#),
        format!("<style>#t::before {{ content:''; display:block }}</style>{page}"),
    ] {
        refuse(&unsafe_page, CHECK, "font");
    }
    refuse(
        page,
        r#"<script>document.getElementById('t').setAttribute('data-offset-x','0'); checkLayout('#t');</script>"#,
        "font",
    );
}

#[test]
fn seeded_an_empty_inline_needs_a_verified_face() {
    let page = |family: &str| {
        format!(
            r#"{AHEM}<pre id="t" style="font:10px/1 Ahem" data-expected-width="784">X<span style="font:100px {family}"></span></pre>"#
        )
    };
    admit(&page("Ahem"), READY);
    refuse(&page("serif"), READY, "font");
    refuse(&page("Ahem").replace("100px", "bold 100px"), READY, "font");
}

#[test]
fn seeded_arrow_parameters_end_on_their_line() {
    let page =
        r#"<meta charset="utf-8"><div id="t" style="height:20px" data-expected-height="20"></div>"#;
    let forms = [
        "window.onload = () => {checkLayout('#t');};",
        r#"window.addEventListener("load", () => {checkLayout('#t');});"#,
        "document.fonts.ready.then(() => checkLayout('#t'))",
    ];
    let (mut refused, mut admitted) = (0, 0);
    for form in forms {
        for line in ['\n', '\r', '\u{2028}', '\u{2029}'] {
            let variant = |from: &str, to: String| {
                assert_eq!(form.matches(from).count(), 1, "{form}");
                format!("<script>{}</script>", form.replace(from, &to))
            };
            refuse(page, &variant("() =>", format!("(){line}=>")), "script");
            refused += 1;
            admit(page, &variant("=> ", format!("=>{line}")));
            admitted += 1;
        }
    }
    assert_eq!((refused, admitted), (12, 12));
}

fn check_positioned_items(writing: &str, items: &str) {
    for display in ["block", "flex", "grid"] {
        let page = format!(
            r#"<div id="t" style="display:{display};position:relative;writing-mode:{writing};width:60px;height:60px">{items}</div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn positioned_stretch_uses_the_containing_blocks_axes() {
    for (container, justify, align) in [("horizontal-tb", 40, 50), ("vertical-rl", 50, 40)] {
        for child in ["horizontal-tb", "vertical-rl"] {
            for (alignment, width, height) in [
                ("justify-self:stretch", justify, justify),
                ("align-self:stretch", align, align),
                ("justify-self:stretch;align-self:start", justify, justify),
                ("justify-self:start;align-self:stretch", align, align),
                ("justify-self:stretch;align-self:stretch", 40, 50),
            ] {
                let items = format!(
                    r#"<div style="position:absolute;writing-mode:{child};inset:5px 10px;aspect-ratio:1/1;{alignment}"
                        data-expected-width="{width}" data-expected-height="{height}"></div>
                    <canvas width="10" height="10" style="position:absolute;writing-mode:{child};inset:5px 10px;{alignment}"
                        data-expected-width="{width}" data-expected-height="{height}"></canvas>"#
                );
                check_positioned_items(container, &items);
            }
        }
    }
}

#[test]
fn positioned_stretch_respects_auto_insets_and_size_limits() {
    for (rule, width, height) in [
        ("right:auto", 10, 10),
        ("width:25px", 25, 25),
        ("max-width:25px", 25, 25),
        ("min-width:55px", 55, 55),
        ("margin:2px 3px;padding:4px", 34, 34),
        ("width:20px;align-self:stretch", 20, 50),
        ("min-width:min-content", 40, 40),
        ("max-width:max-content", 10, 10),
        ("max-height:max-content;align-self:stretch", 40, 40),
    ] {
        let item = format!(
            r#"<canvas width="10" height="10" style="position:absolute;inset:5px 10px;justify-self:stretch;{rule}"
                data-expected-width="{width}" data-expected-height="{height}"></canvas>"#
        );
        check_positioned_items("horizontal-tb", &item);
    }
}

#[test]
fn positioned_canvas_suppresses_generated_children() {
    let page = r#"<style>.item::before {content:'';display:block;width:25px;height:30px}</style>
        <div id="t" style="position:relative">
          <canvas class="item" style="position:absolute" width="10" height="10" data-expected-height="10"></canvas>
          <div class="item" style="position:absolute" data-expected-height="30"></div>
        </div>"#;
    admit(page, CHECK);
}

#[test]
fn redundant_body_start_must_leave_the_parsed_document_unchanged() {
    let page =
        r#"<body onload="checkLayout('#t')"><body><div id="t" data-expected-height="0"></div>"#;
    admit(page, "");
    for tag in [
        r#"<body style="margin:0">"#,
        "<body></span>",
        "<body><body>",
    ] {
        refuse(&page.replace("<body>", tag), "", "HTML parse error");
    }
}

#[test]
fn seeded_aspect_ratio_requires_a_ratio_after_auto() {
    let tokens = ["auto", "1", "2/1", "2 / 1", "0", "1/0", "-1", "x"];
    let mut values: Vec<String> = tokens.iter().map(|t| (*t).to_owned()).collect();
    for a in tokens {
        for b in tokens {
            values.push(format!("{a} {b}"));
        }
    }
    let mut accepted = 0;
    for value in &values {
        let run = fixture(
            &format!(
                r#"<div id="t" style="width:20px;aspect-ratio:{value}" data-expected-width="20"></div>"#
            ),
            CHECK,
            crate::seeds::HARNESS,
        );
        match &run.outcome {
            Outcome::Matched => accepted += 1,
            Outcome::Unsupported(reason) => assert_eq!(reason, "value aspect-ratio", "{value}"),
            other => panic!("{value}: {other:?}"),
        }
    }
    refuse(
        r#"<div id="t" style="aspect-ratio:auto auto" data-expected-width="784"></div>"#,
        CHECK,
        "value aspect-ratio",
    );
    assert!(accepted >= 7, "{accepted} of {} accepted", values.len());
}

#[test]
fn repeated_line_names_share_edges_and_count_collapsed_tracks() {
    let columns = r#"<div id="t" style="position:relative;display:grid;width:125px;
        grid-template-columns:repeat(2, 10px [tick]) repeat(auto-fill, [tick] 20px [tick]) [tail] 5px">
        <div style="grid-column:tick 3 / span 2 tick" data-offset-x="40" data-expected-width="40"></div>
        <div style="grid-column:-2 tick / tail" data-offset-x="100" data-expected-width="20"></div>
    </div>"#;
    admit(columns, CHECK);

    let rows = r#"<div id="t" style="position:relative;display:grid;height:115px;row-gap:5px;
        grid-template-rows:[start] repeat(auto-fit, [start] 30px [end]) [tail] 10px">
        <div style="grid-row:start 3 / end 3" data-offset-y="0" data-expected-height="30"></div>
        <div style="grid-row:tail" data-offset-y="35" data-expected-height="10"></div>
    </div>"#;
    admit(rows, CHECK);
    let fill = rows.replace("auto-fit", "auto-fill");
    let run = fixture(&fill, CHECK, crate::seeds::HARNESS);
    assert!(
        matches!(&run.outcome, Outcome::Differs(d) if d.attribute == "data-offset-y" && d.got == "70"),
        "{:?}",
        run.outcome
    );
    admit(
        &fill
            .replace(r#"y="0""#, r#"y="70""#)
            .replace(r#"y="35""#, r#"y="105""#),
        CHECK,
    );
}

#[test]
fn repeated_line_names_keep_case_and_require_a_known_count() {
    let page = r#"<div id="t" style="display:grid;position:relative;width:80px;
        grid-template-columns:REPEAT(auto-fill,[Tick] 10PX [tick] 10px)">
        <div style="grid-column:tick 2 / SPAN 1 Tick" data-offset-x="30" data-expected-width="10"></div>
    </div>"#;
    let run = fixture(page, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    let reading = run.html.unwrap();
    assert!(reading.contains("repeat(auto-fill, [Tick] 10px [tick] 10px)"));
    assert!(reading.contains("grid-column-end:span 1 Tick;"));

    let bounded = r#"<div id="t" style="display:grid;row-gap:20px;max-height:90px;min-height:130px;
        grid-template-rows:[Top] repeat(auto-fill,30px [Row]) [End]">
        <div style="grid-row:Top / End" data-expected-height="130"></div>
    </div>"#;
    admit(bounded, CHECK);
    admit(
        &bounded
            .replace("min-height:130px;", "")
            .replace("130", "80"),
        CHECK,
    );

    for size in [
        "auto",
        "50%",
        "80px;min-width:20%",
        "80px;aspect-ratio:1",
        "80px;padding:5%",
        "80px;position:absolute",
    ] {
        refuse(&page.replace("80px", size), CHECK, "grid repeat constraint");
    }
    for parent in ["flex", "grid"] {
        refuse(
            &format!(r#"<div style="display:{parent}">{page}</div>"#),
            CHECK,
            "grid repeat constraint",
        );
    }
    for list in [
        "repeat(auto-fill, [x] 1fr)",
        "repeat(2, [x] repeat(2, 5px))",
        "repeat(4096, 1px [x]) 1px",
    ] {
        refuse(
            &page.replace("REPEAT(auto-fill,[Tick] 10PX [tick] 10px)", list),
            CHECK,
            "value grid-template-columns",
        );
    }
}

#[test]
fn floated_grid_checks_use_local_offsets_after_a_paragraph() {
    let page = r#"<p>Track positions</p>
        <div id="t" style="float:left;display:grid;position:relative;width:40px;height:90px;
            grid-template-rows:repeat(auto-fill, 30px)" data-expected-height="90">
          <div style="grid-row:3" data-offset-y="60" data-expected-height="30"></div>
        </div>"#;
    let run = fixture(page, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!(run.reading.expectations, 3);
    assert!(run.html.unwrap().contains("Track positions"));
    let wrong = fixture(
        &page.replace("grid-row:3", "grid-row:2"),
        CHECK,
        crate::seeds::HARNESS,
    );
    assert!(
        matches!(wrong.outcome, Outcome::Differs(d) if d.attribute == "data-offset-y" && d.got == "30")
    );

    admit(&page.replace("float:left", "float:none"), CHECK);
    for bad in [
        page.replace("position:relative", "position:static"),
        page.replace("grid-row:3", "grid-row:3;position:absolute"),
        page.replace("float:left", "float:none;position:sticky;top:60px")
            .replace("position:relative;", ""),
        page.replace("width:40px", "width:auto"),
        page.replace("<p>", r#"<p style="margin:0">"#),
        page.replace("</p>", "</p><div></div>"),
        format!("<style>body{{margin:0}}</style>{page}"),
        format!("<style>html{{width:200px}}</style>{page}"),
        format!("<style>#t::before{{content:'';display:block;width:1px;height:1px}}</style>{page}"),
        page.replace(r#"id="t""#, r#"id="t" data-offset-y="0""#),
        page.replace("data-offset-y", "data-total-y"),
        page.replace("data-offset-y", "data-expected-client-height"),
        page.replace("data-offset-y", "data-expected-scroll-height"),
        page.replace("data-offset-y", "data-expected-margin-top"),
    ] {
        refuse(&bad, CHECK, "font");
    }
    refuse(
        &page.replace("<p>", r#"<p data-expected-height="0">"#),
        "<script>checkLayout('body')</script>",
        "font",
    );
    refuse(
        page,
        "<script>document.getElementById('t').style.width='40px';checkLayout('#t');</script>",
        "font",
    );
}

#[test]
fn seeded_automatic_repeat_takes_only_fixed_tracks() {
    let page = |tracks: &str| {
        format!(
            r#"<div style="display:grid;width:100px;grid-template-columns:{tracks}"><div id="t" data-expected-width="20"></div></div>"#
        )
    };
    for invalid in [
        "repeat(auto-fill, minmax(1fr, 20px))",
        "repeat(auto-fit, minmax(auto, 1fr))",
        "repeat(auto-fill, 20px) 1fr",
    ] {
        refuse(&page(invalid), CHECK, "value grid-template-columns");
    }
    for valid in [
        "repeat(auto-fill, 20px)",
        "repeat(auto-fill, minmax(20px, 1fr))",
        "repeat(auto-fill, minmax(auto, 20px))",
    ] {
        let run = fixture(&page(valid), CHECK, crate::seeds::HARNESS);
        assert!(run.outcome.state() <= 1, "{valid}: {:?}", run.outcome);
    }
}

#[test]
fn seeded_viewport_overflow_counts_reachable_edges_and_resolved_margins() {
    for page in [
        r#"<style>body{margin:0}</style><div id="t" style="height:10px;margin-bottom:200%" data-expected-height="10"></div>"#,
        r#"<style>body{margin:0}</style><div id="t" style="height:10px;margin-bottom:calc(100% + 1px)" data-expected-height="10"></div>"#,
        r#"<style>html{direction:rtl;overflow:auto}</style><div id="t" style="position:absolute;left:-20px;width:10px;height:10px" data-expected-width="10"></div>"#,
    ] {
        refuse(page, CHECK, "scrollbar geometry");
    }
    // Leftward overflow in a left-to-right document cannot be scrolled to.
    admit(
        r#"<style>html{overflow:auto}</style><div id="t" style="position:absolute;left:-20px;width:10px;height:10px" data-expected-width="10"></div>"#,
        CHECK,
    );
}

#[test]
fn seeded_checker_calls_admit_only_the_literal_grammar() {
    let page = r#"<div id="t" style="height:20px" data-expected-height="20"></div>"#;
    let (mut admitted, mut refused) = (0, 0);
    for prefix in ["", "window.", "self.", "window ."] {
        for quote in ['\'', '"', '`'] {
            for selector in ["#t", "#t, #t", "", "#t\\n"] {
                for argument in ["", ", true", ", false", ", 1", ","] {
                    for end in ["", ";", ";;", ")"] {
                        let call =
                            format!("{prefix}checkLayout({quote}{selector}{quote}{argument}){end}");
                        let run = fixture(
                            &format!(r#"<meta charset="utf-8">{page}"#),
                            &format!("<script>{call}</script>"),
                            crate::seeds::HARNESS,
                        );
                        // The browser runs one literal call that completes the harness.
                        let literal = matches!(prefix, "" | "window.")
                            && quote != '`'
                            && matches!(selector, "#t" | "#t, #t")
                            && matches!(argument, "" | ", true")
                            && matches!(end, "" | ";");
                        match run.outcome {
                            Outcome::Matched => {
                                assert!(literal, "{call} admitted");
                                admitted += 1;
                            }
                            Outcome::Unsupported(_) => {
                                assert!(!literal, "{call}: {:?}", run.outcome);
                                refused += 1;
                            }
                            other => panic!("{call}: {other:?}"),
                        }
                    }
                }
            }
        }
    }
    assert_eq!((admitted, refused), (32, 928));
}

#[test]
fn seeded_invalid_align_self_preserves_the_cascade() {
    admit(
        r#"<style>#t { align-self:center }</style>
        <div style="display:flex;position:relative;height:50px">
          <div id="t" style="align-self:LEFT !important;height:10px" data-offset-y="20"></div>
        </div>"#,
        CHECK,
    );
    admit(
        r#"<style>#t { align-self:end; align-self:right; -webkit-align-self:left; justify-self:right }</style>
        <div style="display:grid;position:relative;grid-template:50px / 60px">
          <div id="t" style="width:20px;height:10px" data-offset-x="40" data-offset-y="40"></div>
        </div>"#,
        CHECK,
    );
    let page = |declaration: &str| {
        format!(
            r#"<div style="display:flex;position:relative;align-items:end;height:50px">
              <div id="t" style="{declaration};height:10px" data-expected-height="10" data-offset-y="40"></div>
            </div>"#
        )
    };
    admit(&page("align-self:left"), CHECK);
    refuse(
        &page("align-self:auto"),
        r#"<script>document.getElementById('t').style.alignSelf = 'center';
        document.getElementById('t').style.alignSelf = 'right'; checkLayout('#t');</script>"#,
        "value align-self",
    );
    for declaration in [
        "align-self:inherit",
        "align-self:safe left",
        "place-self:right center",
    ] {
        refuse(&page(declaration), CHECK, "value align-self");
    }
}

#[test]
fn seeded_honest_declarative_admissions_and_fail_closed_refusals() {
    // Non-flex intrinsic keywords lower natively onto `LengthValue::Keyword(SizeKeyword::...)`
    // and are solved by the production block/grid/positioned solvers with zero converter hacks.
    for page in [
        r#"<div id="t" style="width:min-content" data-expected-width="20"><div style="width:20px"></div></div>"#,
        r#"<div id="t" style="float:left;width:max-content" data-expected-width="20"><div style="width:20px"></div></div>"#,
        r#"<div style="display:grid"><div id="t" style="width:fit-content" data-expected-width="20"><div style="width:20px"></div></div></div>"#,
        r#"<div style="display:flex"><div id="t" style="position:absolute;width:min-content" data-expected-width="20"><div style="width:20px"></div></div></div>"#,
    ] {
        admit(page, CHECK);
    }

    // Flex-item intrinsic sizing keywords lower natively onto BoxStyle::flex_item_keywords.
    admit(
        r#"<div style="display:flex;width:100px"><div id="t" style="width:min-content" data-expected-width="30"><div style="float:left;width:30px;height:10px"></div><div style="float:left;width:20px;height:10px"></div></div></div>"#,
        CHECK,
    );
    admit(
        r#"<div style="display:flex;width:100px"><div id="t" style="flex-shrink:0;flex-basis:max-content" data-expected-width="50"><div style="float:left;width:30px;height:10px"></div><div style="float:left;width:20px;height:10px"></div></div></div>"#,
        CHECK,
    );

    // `<br style="clear: ...">` and `br { clear: ... }` are natively handled by block clearance.
    admit(
        r#"<div id="t" data-expected-height="0"><br style="clear:both"></div>"#,
        CHECK,
    );
    admit(
        r#"<style>br{clear:both}</style><div id="t" data-expected-height="0"><br></div>"#,
        CHECK,
    );
    // Unmodeled `<br>` properties still fail closed.
    refuse(
        r#"<style>br{width:10px}</style><div id="t" data-expected-height="0"><br></div>"#,
        CHECK,
        "br style",
    );

    // Unknown named grid lines on in-flow items resolve to implicit grid lines (CSS Grid 2 §8.3.1),
    // while positioned items with unknown named lines remain fail-closed (`auto` / out-of-range).
    admit(
        r#"<div style="display:grid;grid-template-columns:[a] 50px [b];grid-auto-columns:25px"><div id="t" style="grid-column:missing / auto" data-expected-width="25"></div></div>"#,
        CHECK,
    );
    // Known named lines and grid-template-areas with auto-tracks rotation are admitted.
    admit(
        r#"<div style="display:grid;grid-template-columns:[a] 40px [b] 60px [c];grid-template-rows:20px"><div id="t" style="grid-column:b / c" data-expected-width="60" data-offset-x="48"></div></div>"#,
        CHECK,
    );
    admit(
        r#"<div style="display:grid;grid-template-areas:'a b c' 'd e f';grid-template-columns:20px;grid-auto-columns:30px 40px;grid-template-rows:10px;grid-auto-rows:15px"><div id="t" style="grid-area:c" data-expected-width="40" data-expected-height="10"></div></div>"#,
        CHECK,
    );

    // Bounded single-pass style mutations execute through real `LayoutJob::txn_set_style`;
    // unverified external scripts and arbitrary JS loops remain strictly refused.
    admit(
        r#"<div id="t" style="width:100px;height:10px" data-expected-width="40"></div>"#,
        r#"<script>document.body.offsetTop; document.getElementById('t').style.width = '40px'; checkLayout('#t');</script>"#,
    );
    refuse(
        r#"<script src="support/unknown-helper.js"></script><div id="t" data-expected-height="0"></div>"#,
        "<script>checkLayout('#t');</script>",
        "external script",
    );

    // Flex justify-content: left|right, first baseline, last baseline, and align-items/self
    // self-start/self-end are admitted.
    admit(
        r#"<div style="display:flex;width:100px;justify-content:right;position:relative"><div id="t" style="width:20px;height:10px" data-offset-x="80"></div></div>"#,
        CHECK,
    );
    admit(
        r#"<div style="display:flex;direction:rtl;width:100px;justify-content:left;position:relative"><div id="t" style="width:20px;height:10px" data-offset-x="0"></div></div>"#,
        CHECK,
    );
    admit(
        r#"<div style="display:flex;flex-direction:column;height:100px;justify-content:right;position:relative"><div id="t" style="width:20px;height:10px" data-offset-y="0"></div></div>"#,
        CHECK,
    );
    admit(
        r#"<div style="display:flex;height:50px;align-items:self-end;position:relative"><div id="t" style="width:20px;height:10px" data-offset-y="40"></div></div>"#,
        CHECK,
    );
    admit(
        r#"<div style="display:flex;align-items:first baseline;position:relative"><div style="width:20px;height:30px"></div><div id="t" style="width:20px;height:10px" data-offset-y="20"></div></div>"#,
        CHECK,
    );
    admit(
        r#"<div style="display:flex;align-items:last baseline;position:relative"><div style="width:20px;height:30px"></div><div id="t" style="width:20px;height:10px" data-offset-y="20"></div></div>"#,
        CHECK,
    );

    // Viewport units (800x600), CSS color functions, z-index, scrollbar-gutter: stable with
    // scrollbar-width: none, and inner overflow: auto validated post-layout via ScrollGeometry.
    admit(
        r#"<div id="t" style="width:10vw;height:10vh;min-width:5vmin;max-width:20vmax;background:rgba(10, 20, 30, 0.5);border:2px solid hsla(120, 50%, 50%, 0.5);z-index:2" data-expected-width="84" data-expected-height="64"></div>"#,
        CHECK,
    );
    admit(
        r#"<div id="t" style="width:100px;height:40px;overflow:auto;scrollbar-gutter:stable;scrollbar-width:none" data-expected-width="100"><div style="width:80px;height:20px"></div></div>"#,
        CHECK,
    );
    refuse(
        r#"<div id="t" style="width:100px;height:40px;overflow:auto;scrollbar-gutter:stable" data-expected-width="100"><div style="width:80px;height:20px"></div></div>"#,
        CHECK,
        "scrollbar geometry",
    );
    refuse(
        r#"<div id="t" style="width:100px;height:40px;overflow:auto" data-expected-width="100"><div style="width:200px;height:20px"></div></div>"#,
        CHECK,
        "scrollbar geometry",
    );
    admit(
        r#"<div id="t" style="width:100px;height:40px;overflow:auto" data-expected-width="100"><div style="width:80px;height:20px"></div></div>"#,
        CHECK,
    );

    // Safe atomic-inline strut dominance: line-height: 0 and verified Ahem inline-grid admit;
    // non-Ahem Display::Inline (<span>) and unverified text inside an inline-grid stay refused.
    admit(
        r#"<div style="line-height:0"><div id="t" style="display:inline-block;width:30px;height:20px" data-expected-width="30" data-expected-height="20"></div></div>"#,
        CHECK,
    );
    admit(
        &format!(
            r#"{AHEM}<div id="t" style="display:inline-grid;font:20px/1 Ahem" data-expected-width="20" data-expected-height="20"><div>X</div></div>"#
        ),
        READY,
    );
    admit(
        &format!(
            r#"{AHEM}<div id="t" style="display:inline-grid;font:10px/1 Ahem" data-expected-width="10" data-expected-height="10"><div>X</div></div>"#
        ),
        READY,
    );
    refuse(
        r#"<div id="t" style="display:inline-grid;font:10px/1 serif" data-expected-width="10" data-expected-height="10"><div>X</div></div>"#,
        CHECK,
        "font",
    );

    // Replaced elements (<canvas>, inline <svg>) route through `LeafSizing::Replaced`
    // and honor natural dimensions, aspect-ratio transfer, and fail-closed on missing img src.
    admit(
        r#"<div style="display:flex"><canvas id="t" width="40" height="20" style="height:40px" data-expected-width="80" data-expected-height="40"></canvas></div>"#,
        CHECK,
    );
    admit(
        r#"<div style="display:flex"><svg id="t" viewBox="0 0 20 10" style="width:60px" data-expected-width="60" data-expected-height="30"></svg></div>"#,
        CHECK,
    );
    refuse(
        r#"<img id="t" src="missing-asset.png" data-expected-width="10">"#,
        CHECK,
        "img src",
    );

    // Bucket D solver polish: `display: flow-root`, `fit-content(...)` grid tracks,
    // multi-occurrence named grid lines, and abspos self-alignment between insets.
    admit(
        r#"<div id="t" style="display:flow-root;width:100px" data-expected-height="30"><div style="float:left;width:20px;height:30px"></div></div>"#,
        CHECK,
    );
    admit(
        r#"<div style="display:grid;width:200px;grid-template-columns:fit-content(60px) 1fr"><div id="t" data-expected-width="60"><div style="float:left;width:40px;height:10px"></div><div style="float:left;width:40px;height:10px"></div></div></div>"#,
        CHECK,
    );
    admit(
        r#"<div style="display:grid;grid-template-columns:[a] 20px [a] 30px [a] 40px"><div id="t" style="grid-column:a 2 / a 3" data-expected-width="30"></div></div>"#,
        CHECK,
    );
    admit(
        r#"<div style="position:relative;width:100px;height:80px"><div id="t" style="position:absolute;inset:0;width:20px;height:30px;justify-self:end;align-self:center" data-offset-x="80" data-offset-y="25"></div></div>"#,
        CHECK,
    );

    // Phase 3: vertical writing modes (`vertical-rl` / `vertical-lr`), orthogonal items,
    // fixed-box `::before` pseudo-elements, and CSS Sizing 4 `stretch`.
    admit(
        r#"<div style="writing-mode:vertical-rl;width:100px;height:60px;position:relative"><div id="t" style="width:20px;height:30px" data-offset-x="80" data-offset-y="0"></div></div>"#,
        CHECK,
    );
    admit(
        r#"<div style="display:grid;writing-mode:vertical-lr;grid-template-columns:40px 50px;grid-template-rows:30px;position:relative"><div id="t" style="grid-column:2;grid-row:1" data-offset-x="0" data-offset-y="40" data-expected-width="30" data-expected-height="50"></div></div>"#,
        CHECK,
    );
    admit(
        r#"<style>.item::before{content:'';display:block;width:20px;height:20px}</style><div style="position:relative;writing-mode:vertical-rl;width:40px;height:40px"><div id="t" class="item" style="position:absolute;inset:0;align-self:end" data-expected-width="20" data-offset-x="0"></div></div>"#,
        CHECK,
    );
    admit(
        r#"<div style="height:100px"><div id="t" style="height:stretch" data-expected-height="100"><div style="height:20px"></div></div></div>"#,
        CHECK,
    );
    refuse(
        r#"<div id="t" style="writing-mode:sideways-rl;width:20px;height:20px" data-expected-width="20"></div>"#,
        CHECK,
        "writing mode",
    );
}
