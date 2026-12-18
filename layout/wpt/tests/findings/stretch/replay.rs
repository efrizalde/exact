use super::*;

#[test]
fn box_sizing_rechecks_leave_the_browser_observer_and_harness_callbacks_intact() {
    let page = r#"<script>function measure(){
        checkLayout('[data-expected-width]');
        for(let e of document.querySelectorAll('.x')){e.style.boxSizing='border-box';}
        checkLayout('[data-expected-width]');
    }</script><body onload="measure()">
        <div id="t" class="x" style="width:20px" data-expected-width="20"></div>"#;
    admit(page, "");
    for name in [
        "add_start_callback",
        "add_test_state_callback",
        "add_result_callback",
        "add_completion_callback",
        "start_callback",
        "test_state_callback",
        "result_callback",
        "completion_callback",
        "parent",
        "Reflect",
        "Element",
        "Boolean",
        "innerWidth",
        "innerHeight",
        "wptResult",
    ] {
        refuse(&page.replace("measure", name), "", "script");
        let local = page
            .replace("let e ", &format!("let {name} "))
            .replace("e.style", &format!("{name}.style"));
        admit(&local, "");
    }
}

#[test]
fn box_sizing_rechecks_follow_the_authored_selectors_and_guard() {
    let page = r#"<script>function measure() {
        checkLayout('[data-expected-width]');
        for (let box of document.querySelectorAll('.box')) {
            if (!box.hasAttribute('keep-size')) {
                box.style.boxSizing = 'border-box';
            }
        }
        checkLayout('[data-expected-width]:not([keep-size])');
    }</script><body onload="measure()"><div style="width:30px">
        <div class="box" data-expected-width="30" style="width:stretch;border:2px solid"></div>
        <div class="box" keep-size data-expected-width="30" style="width:26px;border:2px solid"></div>
    </div>"#;
    let run = fixture(page, "", crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!(
        (
            run.reading.calls,
            run.reading.harness_tests,
            run.reading.expectations
        ),
        (2, 3, 3)
    );
    for name in [
        "event",
        "arguments",
        "window",
        "undefined",
        "test",
        "done",
        "setTimeout",
        "Array",
        "Math",
        "Set",
        "isNaN",
        "Object",
        "String",
        "assert_true",
    ] {
        refuse(
            &page.replace("measure()", &format!("{name}()")),
            "",
            "script",
        );
    }
    let generated = format!("<style>.box::before {{ content:''; display:block }}</style>{page}")
        .replace("[data-expected-width]", ".box");
    admit(&generated, "");
    refuse(
        &generated.replace(".box:not", ".box:not([keep-size]),style:first-child:not"),
        "",
        "script",
    );
    let unguarded = page
        .replace("if (!box.hasAttribute('keep-size')) {", "")
        .replacen('}', "", 1)
        .replace(":not([keep-size])", "")
        .replace(" keep-size ", " ")
        .replace("width:26px", "width:stretch");
    admit(&unguarded, "");
    let renamed = unguarded
        .replace("let box", "let ifBox")
        .replace("box.style", "ifBox.style");
    admit(&renamed, "");
    let local = unguarded
        .replace("let box", "let Array")
        .replace("box.style", "Array.style");
    admit(&local, "");
    for (source, got) in [
        (page.replace("width:stretch", "width:26px"), "26"),
        (page.replace("width:26px", "width:25px"), "29"),
    ] {
        let stale = fixture(&source, "", crate::seeds::HARNESS);
        assert!(
            matches!(&stale.outcome, Outcome::Differs(d)
                if d.attribute == "data-expected-width" && d.got == got),
            "{:?}",
            stale.outcome
        );
    }
    for bad in [
        page.replace("!box.", "!other."),
        page.replace("!box.", "box."),
        page.replace("hasAttribute", "getAttribute"),
        page.replace("keep-size])", "other-flag])"),
        page.replace("querySelectorAll('.box')", "querySelectorAll('.other')"),
        page.replace(".style.boxSizing", ".style.width"),
        page.replace("[data-expected-width]", "[style]"),
        page.replace("box.style", "extra(); box.style"),
        page.replace("class=\"box\" keep-size", "class=\"other\" keep-size"),
    ] {
        refuse(&bad, "", "script");
    }
    refuse(
        r#"<div id="t" keep-size data-expected-width="10" style="width:10px"></div>"#,
        CHECK,
        "attribute div.keep-size",
    );
}

#[test]
fn a_box_sizing_recheck_cannot_switch_targets_when_the_harness_appends_its_log() {
    let page = r#"<script>function measure() {
        checkLayout('.box');
        for (const b of document.querySelectorAll('.box')) {
            b.style.boxSizing = 'border-box';
        }
        checkLayout('.box:last-child,.peer:nth-last-child(3)');
    }</script><body onload="measure()">
        <div class="peer" style="width:35px" data-expected-width="35"></div>
        <div class="box" style="width:26px;border:2px solid" data-expected-width="30"></div>"#;
    refuse(page, "", "script");
    refuse(&page.replace(",.peer:nth-last-child(3)", ""), "", "script");
    refuse(
        &page.replace(".box:last-child,.peer:nth-last-child(3)", ".box,#log"),
        "",
        "script",
    );
}

#[test]
fn box_sizing_rechecks_require_styles_stable_when_the_harness_appends_its_log() {
    let page = r#"<style>.box{width:40px}.box:first-child{width:30px}</style>
        <script>function measure() {
            checkLayout('[data-expected-width]');
            for (let b of document.querySelectorAll('.box')) {
                b.style.boxSizing = 'border-box';
            }
            checkLayout('[data-expected-width]');
        }</script><body onload="measure()"><div class="box" data-expected-width="30"></div>"#;
    admit(page, "");
    for selector in [
        "last-child",
        "last-of-type",
        "only-child",
        "only-of-type",
        "nth-last-child(1)",
        "nth-last-of-type(1)",
    ] {
        refuse(&page.replace("first-child", selector), "", "script");
    }
}

#[test]
fn box_sizing_checks_keep_their_targets_when_the_reading_adds_generated_styles() {
    let page = r#"<script>function measure() {
        checkLayout('[class=box]');
        for (let box of document.querySelectorAll('.box')) {
            box.style.boxSizing = 'border-box';
        }
        checkLayout('[class=box]');
    }</script><body onload="measure()"><div style="width:30px">
        <div class="box" data-expected-width="30" style="width:stretch;border:2px solid"></div>
    </div>"#;
    refuse(page, "", "script");
    admit(&page.replace("[class=box]", "[data-expected-width]"), "");
    let generated = format!("<style>.box::before {{ content:''; display:block }}</style>{page}");
    admit(&generated.replace("[class=box]", ".box"), "");
    admit(
        &generated.replace("[class=box]", "[data-expected-width]"),
        "",
    );
    let reserved = generated
        .replace("[class=box]", ".box")
        .replace(".box", ".exact-before-8")
        .replace(r#"class="box""#, r#"class="exact-before-8""#);
    refuse(&reserved, "", "script");
    refuse(
        &generated.replace("[class=box]", ".box,style:first-child"),
        "",
        "script",
    );
    refuse(&generated, "", "script");
    refuse(&generated.replacen("[class=box]", ".box", 1), "", "script");
}

#[test]
fn a_box_sizing_recheck_cannot_depend_on_a_removed_stylesheet_url() {
    let page = r#"<script>function measure() {
        checkLayout('link[href]+.box');
        for (let box of document.querySelectorAll('.box')) {
            box.style.boxSizing = 'border-box';
        }
        checkLayout('link[href]+.box');
    }</script><body onload="measure()"><link rel="stylesheet" href="fonts/ahem.css">
        <div class="box" style="width:30px" data-expected-width="30"></div>"#;
    admit(&page.replace("link[href]+", ""), "");
    let kept = page.replace("fonts/ahem.css", "/fonts/ahem.css");
    admit(
        &kept.replace("link[href]+.box", "[data-expected-width]"),
        "",
    );
    refuse(&kept, "", "script");
    refuse(page, "", "script");
    refuse(&page.replace("[href]", "[ HREF ]"), "", "script");
}

#[test]
fn empty_controls_with_definite_boxes_keep_their_native_box_sizing() {
    for (tag, end, other) in [
        ("input", "", 30),
        ("textarea", "</textarea>", 30),
        ("button", "</button>", 20),
    ] {
        for (size, x, y) in [
            ("width:stretch;height:20px", 45, other),
            ("height:0;min-height:stretch;width:20px", other, 35),
            (
                "width:55px;max-width:-webkit-fill-available;height:20px",
                45,
                other,
            ),
        ] {
            let page = format!(
                r#"<div id="t" style="display:inline-block;vertical-align:top;width:50px;height:40px">
                <{tag} style="margin:2px 3px 3px 2px;border:3px solid;padding:2px;{size}"
                    data-expected-width="{x}" data-expected-height="{y}">{end}</div>"#
            );
            let run = fixture(&page, CHECK, crate::seeds::HARNESS);
            assert!(
                matches!(run.outcome, Outcome::Matched),
                "{:?} for {page}",
                run.outcome
            );
            assert_eq!(run.reading.expectations, 2);
            let reading = run.html.unwrap();
            let control = reading
                .split_once(&format!("<{tag} "))
                .unwrap()
                .1
                .split('>')
                .next()
                .unwrap();
            assert!(!control.contains("font-") && !control.contains("line-height"));
            assert!(!reading.contains("</input>"));
        }
    }
}

#[test]
fn empty_controls_require_stable_geometry_when_the_harness_writes_its_log() {
    let page = r#"<div style="display:inline-block;vertical-align:top;width:50px;height:40px">
        <input id="t" style="border:2px solid;padding:1px;width:stretch;height:12px"
            data-expected-width="50"></div>"#;
    admit(page, CHECK);
    refuse(&page.replace("<div", "<div id=log"), CHECK, "form control");
    refuse(&format!("<body id=log>{page}"), CHECK, "form control");
    let wider = page.replace(r#"data-expected-width="50""#, r#"data-expected-width="60""#);
    let styled =
        |selector| format!("<style>div:{selector} {{width:60px!important}}</style>{wider}");
    admit(&styled("first-child"), CHECK);
    refuse(&styled("last-of-type"), CHECK, "form control");
}

#[test]
fn control_metrics_and_unverified_defaults_stay_outside_admission() {
    let page = r#"<div id="t" style="display:inline-block;vertical-align:top;width:50px;height:40px">
        <textarea style="margin:0;border:2px solid;padding:1px;width:stretch;height:12px"
            data-expected-width="50"></textarea></div>"#;
    admit(page, CHECK);
    admit(&page.replace("margin:0", "margin:0.0"), CHECK);
    for unsupported in [
        page.replace("></textarea>", ">value</textarea>"),
        page.replace("height:12px", "height:auto"),
        page.replace("width:stretch", "width:2em"),
        page.replace("border:2px solid;", ""),
        page.replace("padding:1px;", ""),
        page.replace("width:50px", "width:auto"),
        page.replace("vertical-align:top", "vertical-align:baseline"),
        page.replace("data-expected-width", "data-expected-client-width"),
        page.replace("data-expected-width", "data-offset-y"),
        page.replace("</div>", "<div></div></div>"),
        format!("<style>div::before{{content:'';display:block}}</style>{page}"),
    ] {
        refuse(&unsupported, CHECK, "form control");
    }
    refuse(
        &page
            .replace("<textarea", "<input type=checkbox")
            .replace("</textarea>", ""),
        CHECK,
        "attribute input.type",
    );
}

#[test]
fn a_box_sizing_recheck_reserves_the_harness_log() {
    let page = r#"<script>function measure() {
        checkLayout('[data-expected-height]');
        for (let b of document.querySelectorAll('.box')) {
            b.style.boxSizing = 'border-box';
        }
        checkLayout('[data-expected-height]');
    }</script><body onload="measure()">
        <div id="t"><div class="box" data-expected-height="40">
            <div style="height:40px"></div>
        </div></div>"#;
    admit(page, "");
    refuse(&page.replace("class=", r#"id="log" class="#), "", "script");
    refuse(&page.replace(r#"id="t""#, r#"id="log""#), "", "script");
}

#[test]
fn a_box_sizing_recheck_cannot_measure_the_height_added_by_the_harness_log() {
    let page = r#"<script>function measure() {
        checkLayout('[data-expected-height]');
        for (let b of document.querySelectorAll('.box')) {
            b.style.boxSizing = 'border-box';
        }
        checkLayout('[data-expected-height]');
    }</script><body onload="measure()" style="position:relative;line-height:40px">
        <div style="height:20px"></div>
        <div id="t" class="box" style="position:absolute;top:0;height:stretch;width:20px"
            data-expected-height="20"></div>"#;
    refuse(page, "", "script");
    let local = page.replace(
        r#"<body onload="measure()""#,
        r#"<body onload="measure()"><div"#,
    ) + "</div>";
    admit(&local, "");
    refuse(
        &format!("<style>body {{ position:relative }}</style>{local}"),
        "",
        "script",
    );
    refuse(
        &local.replace("<body ", r#"<body data-expected-scroll-height="20" "#),
        "",
        "script",
    );
}

#[test]
fn a_positioned_box_keeps_its_display_before_blockification_for_static_alignment() {
    for (tag, display, computed, height, y) in [
        ("canvas", "inline", "block", 20, 0),
        ("canvas", "block", "block", 20, -10),
        ("div", "inline-block", "block", 100, 0),
        ("div", "inline-flex", "flex", 100, 0),
        ("div", "inline-grid", "grid", 100, 0),
        ("div", "block", "block", 0, 0),
    ] {
        let (attrs, size) = if tag == "canvas" {
            (r#"width="40" height="20""#, "")
        } else {
            ("", "width:40px;height:stretch")
        };
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;width:200px;height:100px">
                <div style="width:70px;height:70px">
                    <{tag} {attrs} style="position:absolute;display:{display};place-self:center;
                        inset:auto 10px;{size}" data-expected-display="{computed}"
                        data-expected-width="40" data-expected-height="{height}"
                        data-offset-x="80" data-offset-y="{y}"></{tag}>
                </div>
            </div>"#
        );
        let run = fixture(&page, CHECK, crate::seeds::HARNESS);
        assert!(
            matches!(run.outcome, Outcome::Matched),
            "{display} {:?}",
            run.outcome
        );
        let html = run.html.unwrap();
        let target = html.split("data-expected-display").nth(1).unwrap();
        assert!(target.contains(&format!("display:{display};")));
    }
}

#[test]
fn a_positioned_inline_stretches_from_the_line_that_fits_its_preceding_space() {
    for (width, x, y, height) in [(100, 50, 0, 20), (55, 0, 10, 10), (110, 60, 0, 10)] {
        for before in ["12345 ", "<span>12345 </span>", "12345<span></span> "] {
            let page = format!(
                r#"{AHEM}<div id="t" style="position:relative;width:{width}px;font:10px/1 Ahem">{before}<span
                    style="position:absolute;height:stretch" data-expected-height="{height}"
                    data-offset-x="{x}" data-offset-y="{y}">span</span> 54321</div>"#
            );
            admit(&page, READY);
        }
    }
}

#[test]
fn an_overflowing_inline_can_leave_a_positioned_box_on_the_next_line() {
    for (before, after, width, x, y, height) in [
        ("<span>12345</span>", " 54321", 40, 0, 10, 10),
        ("<span>12345</span>", " 54321", 50, 50, 0, 20),
        ("<span>12345</span>", "54321", 40, 50, 0, 10),
        ("12345", " 54321", 40, 50, 0, 20),
        ("12345<span></span>", " 54321", 40, 0, 10, 10),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;width:{width}px;font:10px/1 Ahem">{before}<span
                style="position:absolute;height:stretch" data-offset-x="{x}" data-offset-y="{y}"
                data-expected-height="{height}">span</span>{after}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_positioned_box_at_the_start_of_an_inline_wraps_with_it() {
    for (white_space, after, x, y, height) in [
        ("normal", " 54321", 0, 10, 10),
        ("break-spaces", "54321", 0, 10, 10),
        ("pre-wrap", " 54321", 60, 0, 20),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;font:10px/1 Ahem;white-space:{white_space};width:60px">12345 <span><span
                style="position:absolute;height:stretch" data-expected-height="{height}"
                data-offset-x="{x}" data-offset-y="{y}">span</span></span>{after}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn positioned_boxes_on_either_side_of_a_closing_inline_use_their_own_lines() {
    let page = format!(
        r#"{AHEM}<div id="t" style="position:relative;font:10px/1 Ahem;white-space:pre-wrap;width:40px"><span>12345 <span
            style="position:absolute;height:stretch" data-expected-height="30" data-offset-y="0">span</span></span><span
            style="position:absolute;height:stretch" data-expected-height="20" data-offset-y="10">span</span> 54321</div>"#
    );
    admit(&page, READY);
}

#[test]
fn a_positioned_box_stretches_only_over_inline_edges_on_its_line() {
    for (edge, after, height) in [
        ("", "", 0),
        ("border-top:2px solid", "", 0),
        ("padding-left:2px", "", 0),
        ("padding-right:2px", "", 10),
        ("margin-right:2px", "<span></span>", 10),
        ("padding-right:2px;margin-right:-2px", "<span></span>", 10),
        ("padding:2px", "<span></span>", 10),
        ("", "<span style='display:inline-block'></span>", 10),
    ] {
        let parent = height + 10;
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;width:40px;font:10px/1 Ahem"
                data-expected-height="{parent}"><span style="{edge}">12345<span
                style="position:absolute;height:stretch" data-expected-height="{height}"
                data-offset-y="10">span</span></span>{after}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn an_inline_around_a_positioned_child_needs_content_to_add_a_line() {
    for (word, top) in [("", 0), ("12345 ", 10)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;width:40px;font:10px/1 Ahem"
                data-expected-height="{top}">{word}<span><span style="position:absolute;height:stretch"
                data-expected-height="0" data-offset-y="{top}">span</span></span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_negative_end_margin_cannot_pull_a_positioned_inline_back_over_a_wrap() {
    for (before, after, white_space, width, x, y, height) in [
        ("", "</span>", "pre-wrap", 60, 0, 10, 10),
        ("", "</span>", "pre-wrap", 62, 62, 0, 10),
        ("<span></span>", "</span>", "pre-wrap", 60, 0, 10, 10),
        ("<span></span>", "</span>", "normal", 60, 52, 0, 10),
        ("</span>", "", "pre-wrap", 60, 0, 10, 0),
        ("</span>", "", "break-spaces", 60, 0, 10, 0),
        ("</span>", "", "break-spaces", 62, 60, 0, 10),
        ("", "</span>Y", "normal", 60, 0, 10, 10),
        ("", "</span>Y", "normal", 62, 52, 0, 20),
        ("</span>", "Y", "normal", 62, 50, 0, 20),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;width:{width}px;font:10px/1 Ahem;white-space:{white_space}"><span
                style="margin-left:2px;margin-right:-2px">12345 {before}<span
                style="position:absolute;height:stretch" data-offset-x="{x}" data-offset-y="{y}"
                data-expected-height="{height}">span</span>{after}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_positioned_inline_keeps_its_place_inside_the_closing_padding() {
    for (tail, mode, x, y) in [
        ("</span>", "normal", 50, 0),
        ("</span>", "pre-wrap", 0, 10),
        ("<span></span></span>", "normal", 50, 0),
        ("<span></span></span>", "pre-wrap", 60, 0),
        ("</span><span></span>", "break-spaces", 0, 10),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;width:60px;font:10px/1 Ahem;white-space:{mode}"><span
                style="padding-right:2px">12345 <span style="position:absolute;height:stretch"
                data-expected-height="10" data-offset-x="{x}" data-offset-y="{y}">span</span>{tail}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_closing_edge_can_wrap_only_the_last_of_two_positioned_boxes() {
    for (edge, after, mode, width, first_x, first_y, first_height) in [
        ("padding-right:2px", "", "normal", 50, 50, 0, 20),
        ("padding-right:2px", "", "pre-wrap", 60, 60, 0, 20),
        ("padding-right:2px", "Y", "normal", 60, 50, 0, 20),
        ("margin-right:-5px", "", "pre-wrap", 58, 0, 10, 10),
        ("margin-right:-5px", "Y", "normal", 58, 0, 10, 10),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;width:{width}px;font:10px/1 Ahem;white-space:{mode}"><span
                style="{edge}">12345 <span style="position:absolute;height:stretch" data-offset-x="{first_x}"
                data-offset-y="{first_y}" data-expected-height="{first_height}">span</span><span
                style="position:absolute;height:stretch" data-offset-x="0" data-offset-y="10"
                data-expected-height="10">span</span></span>{after}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_closing_edge_on_a_removed_space_leaves_an_empty_line_without_height() {
    for direction in ["ltr", "rtl"] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;direction:{direction};overflow-wrap:anywhere;width:10px"
                data-expected-height="10"><span style="padding-right:2px">1 </span><span></span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn an_empty_inline_after_preserved_space_keeps_its_soft_wrap() {
    for (mode, width, height) in [
        ("pre-wrap", 20, 20),
        ("pre-wrap", 10, 20),
        ("pre-wrap", 32, 10),
        ("break-spaces", 19, 30),
        ("break-spaces", 20, 20),
        ("break-spaces", 32, 10),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;overflow-wrap:anywhere;white-space:{mode};width:{width}px"
                data-expected-height="{height}">1 <span style="padding-right:2px"></span>Y</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_bidi_separator_can_fit_before_its_empty_inline_overflows() {
    for (direction, width, height) in [
        ("rtl", 39, 20),
        ("rtl", 40, 30),
        ("rtl", 42, 20),
        ("ltr", 40, 20),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;direction:{direction};white-space:pre-wrap;
                overflow-wrap:anywhere;width:{width}px" data-expected-height="{height}">1 2 <span
                style="padding-right:2px"></span> YYY</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn max_content_includes_preserved_space_before_an_empty_inline() {
    for (parent, child, mode, width) in [
        (
            "display:flow-root;width:100px",
            "width:stretch;max-width:max-content",
            "pre-wrap",
            32,
        ),
        (
            "display:flow-root;width:25px",
            "width:stretch;max-width:max-content",
            "pre-wrap",
            25,
        ),
        ("display:flow-root", "float:left", "pre-wrap", 32),
        ("display:flow-root;width:25px", "float:left", "pre-wrap", 25),
        ("display:flow-root", "display:inline-block", "pre-wrap", 32),
        ("display:flex", "", "pre-wrap", 32),
        (
            "display:grid;grid-template-columns:max-content",
            "",
            "pre-wrap",
            32,
        ),
        ("display:flow-root", "width:min-content", "pre-wrap", 22),
        ("display:flow-root", "width:max-content", "normal", 22),
        ("display:flow-root", "width:max-content", "break-spaces", 32),
    ] {
        for edge in ["", ";white-space:normal", ";white-space:pre-wrap"] {
            let page = format!(
                r#"{AHEM}<div style="font:10px/1 Ahem;{parent}"><div id="t" style="white-space:{mode};{child}"
                    data-expected-width="{width}" data-expected-height="10">XX <span style="padding-right:2px{edge}"></span></div></div>"#
            );
            admit(&page, READY);
        }
    }
}

#[test]
fn a_preserved_newline_keeps_the_preceding_space_in_max_content() {
    for (before, after, sizing, width) in [
        ("pre-line", "pre-wrap", "max-content", 32),
        ("normal", "pre-wrap", "max-content", 32),
        ("normal", "pre", "max-content", 32),
        ("nowrap", "break-spaces", "max-content", 32),
        ("normal", "pre-line", "max-content", 22),
        ("normal", "pre-wrap", "min-content", 22),
        ("pre-wrap", "pre-line", "max-content", 32),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;width:{sizing}" data-expected-width="{width}"
                data-expected-height="20"><span style="white-space:{before}">XX </span><span
                style="padding-right:2px"></span><span style="white-space:{after}">&#10;Y</span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn an_empty_inline_leaves_following_spaces_at_the_start_of_the_line() {
    for (edge, width) in [("", 10), ("padding-right:2px", 12)] {
        for sizing in ["min-content", "max-content"] {
            let page = format!(
                r#"{AHEM}<div id="t" style="font:10px/1 Ahem;width:{sizing}"
                    data-expected-width="{width}" data-expected-height="10"><span style="{edge}"></span>  Y</div>"#
            );
            admit(&page, READY);
        }
    }
}

#[test]
fn a_nowrap_separator_preceding_hanging_space_stays_in_the_minimum() {
    for (mode, width) in [("nowrap", 32), ("normal", 22), ("pre-wrap", 22)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;width:min-content" data-expected-width="{width}"
                data-expected-height="20"><span style="white-space:{mode}">XX </span><span
                style="padding-right:2px"></span><span style="white-space:pre-wrap"> Y</span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn the_separator_inside_a_nowrap_inline_fits_with_its_word() {
    for (outer, inner, width, tail, height) in [
        ("pre-wrap", "nowrap", 40, " XX", 30),
        ("pre-wrap", "nowrap", 50, " XX", 20),
        ("pre-wrap", "normal", 40, " XX", 20),
        ("pre-wrap", "nowrap", 40, "&#10;X", 30),
        ("break-spaces", "nowrap", 40, "&#10;X", 30),
        ("nowrap", "pre-wrap", 10, " XX", 20),
    ] {
        let page = format!(
            r#"{AHEM}<div style="width:{width}px"><div id="t" style="font:10px/1 Ahem;width:stretch;white-space:{outer}"
                data-expected-height="{height}">XX <span style="white-space:{inner}">X </span>{tail}</div></div>"#
        );
        admit(&page, READY);
    }
    let opens = format!(
        r#"{AHEM}<div id="t" style="font:10px/1 Ahem;width:10px;white-space:pre-wrap"
            data-expected-height="20">XX <span style="white-space:nowrap"> X </span> XX</div>"#
    );
    admit(&opens, READY);
}

#[test]
fn a_positioned_child_at_an_inline_start_wraps_with_the_closing_padding() {
    for (mode, width, inner, x, y) in [
        ("normal", 10, 0, 0, 10),
        ("normal", 15, 0, 10, 0),
        ("normal", 15, 5, 0, 10),
        ("normal", 20, 5, 10, 0),
        ("pre-wrap", 20, 0, 0, 10),
        ("pre-wrap", 25, 0, 20, 0),
        ("break-spaces", 25, 5, 0, 10),
        ("break-spaces", 30, 5, 20, 0),
    ] {
        let height = y + 10;
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;position:relative;white-space:{mode};width:{width}px"
                data-expected-height="{height}">A <span style="padding-right:5px"><span
                style="position:absolute;height:stretch" data-offset-x="{x}" data-offset-y="{y}"
                data-expected-height="10"></span><span style="padding-right:{inner}px"></span></span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_negative_inline_margin_cannot_make_a_preserved_space_fit() {
    for (mode, wrap, text, width, height) in [
        ("break-spaces", "anywhere", "A ", 15, 20),
        ("break-spaces", "break-word", "A ", 19, 20),
        ("break-spaces", "anywhere", "A ", 20, 10),
        ("break-spaces", "anywhere", "A<span> </span>", 15, 10),
        ("break-spaces", "anywhere", "A <span> </span>", 25, 20),
        ("break-spaces", "normal", "A <span> </span>", 25, 10),
        ("break-spaces", "normal", "A ", 15, 10),
        ("break-spaces", "normal", "A  ", 25, 20),
        ("break-spaces", "normal", "A  ", 30, 10),
        ("pre-wrap", "anywhere", "A ", 15, 10),
        ("normal", "anywhere", "A ", 15, 10),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;width:{width}px;white-space:{mode};overflow-wrap:{wrap}"
                data-expected-height="{height}">{text}<span style="margin-right:-5px"></span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_kept_separator_can_wrap_before_a_separate_newline() {
    for (text, edge, width, wrap, height) in [
        ("A ", 5, 20, "normal", 30),
        ("A ", 5, 19, "normal", 20),
        (
            r#"<span style="padding-right:5px">A </span>"#,
            0,
            20,
            "normal",
            30,
        ),
        ("A ", 5, 25, "normal", 20),
        ("A ", 5, 10, "anywhere", 40),
        (" ", 5, 8, "normal", 30),
        ("A  ", 5, 10, "normal", 40),
        ("A<span> </span>", 0, 10, "normal", 30),
        ("A&#9;", 0, 15, "normal", 30),
        ("A&#9;", 0, 15, "anywhere", 40),
        ("A&#9;", 0, 80, "normal", 20),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;white-space:break-spaces;overflow-wrap:{wrap};width:{width}px"
                data-expected-height="{height}">{text}<span style="padding-right:{edge}px"></span>&#10;Y</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_hanging_run_can_fit_before_its_empty_box_overflows() {
    for (text, edge, width, wrap, height) in [
        (" ", "padding-right:5px", 10, "normal", 30),
        (" ", "padding-right:5px", 8, "normal", 20),
        (" ", "padding-right:5px", 15, "normal", 20),
        ("A ", "padding-right:5px", 20, "anywhere", 20),
        ("A ", "padding-right:5px", 8, "anywhere", 20),
        ("A<span> </span>", "padding-right:5px", 20, "anywhere", 30),
        ("A<span> </span>", "padding-right:5px", 20, "normal", 20),
        ("A<span></span> ", "padding-right:5px", 20, "anywhere", 30),
        ("A<span> </span> ", "padding-right:5px", 30, "normal", 30),
        ("A <span></span> ", "padding-right:5px", 30, "normal", 30),
        (
            "A<span> </span><span> </span>",
            "padding-right:5px",
            30,
            "normal",
            20,
        ),
        ("<span></span> ", "padding-right:5px", 10, "normal", 30),
        (
            r#"A<span> </span><span style="padding-left:2px"> </span>"#,
            "margin-right:-5px",
            20,
            "anywhere",
            30,
        ),
        (
            r#"A <span style="padding-left:2px"> </span>"#,
            "margin-right:-5px",
            20,
            "anywhere",
            20,
        ),
        ("B A&#9;", "padding-right:5px", 80, "anywhere", 40),
        ("A&#9;&#9;", "padding-right:5px", 160, "anywhere", 30),
        (
            r#"A<span style="padding-left:2px"> </span>"#,
            "margin-right:-5px",
            10,
            "normal",
            30,
        ),
        (
            r#"A<span style="padding-left:2px"> </span>"#,
            "margin-right:-15px",
            10,
            "normal",
            20,
        ),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;white-space:pre-wrap;overflow-wrap:{wrap};width:{width}px"
                data-expected-height="{height}">{text}<span style="{edge}"></span>&#10;Y</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn an_overflowing_leading_space_can_leave_an_empty_inline_on_the_next_line() {
    for (before, after, width, edge, height) in [
        (" ", " ", "8px", "padding-right:2px", 30),
        ("  ", " ", "8px", "padding-right:2px", 40),
        (" ", "Y", "8px", "padding-right:2px", 30),
        (" ", "", "8px", "padding-right:2px", 20),
        (" ", "&#10;Y", "8px", "padding-right:2px", 30),
        (" ", "&#10;Y", "8px", "padding-right:12px", 40),
        (" ", "&#10;Y", "10px", "padding-right:12px", 30),
        (" ", " ", "8px", "margin-right:-2px", 20),
        (" ", " ", "5px", "margin-right:-2px", 30),
        ("X ", " ", "8px", "padding-right:2px", 20),
        (" ", " ", "10px", "padding-right:2px", 20),
        (" ", " ", "22px", "padding-right:2px", 10),
        ("<span> </span>", " ", "8px", "border-left:1px solid", 30),
        (
            r#"<span style="padding-left:2px"> </span>"#,
            " ",
            "11px",
            "padding-right:2px",
            30,
        ),
        (" ", " ", "min-content", "padding-right:2px", 20),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;white-space:break-spaces;width:{width}"
                data-expected-height="{height}">{before}<span style="{edge}"></span>{after}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn wrapping_resumes_at_the_first_preserved_space_outside_an_inline() {
    let padded = r#"<span style="padding-right:2px"></span>"#;
    for (outer, inner, word, between, tail, width, height) in [
        ("pre", "normal", "XX ", padded, " ", 32, 20),
        ("pre", "pre-wrap", "XX  ", padded, " Y", 42, 20),
        ("pre", "normal", "XX ", "", "<span> Y</span>", 40, 20),
        (
            "break-spaces",
            "normal",
            "XX ",
            padded,
            "<span> Y</span>",
            32,
            20,
        ),
        ("pre", "normal", "XX ", "", " ", 20, 20),
        ("pre", "pre-wrap", "XX ", "", " Y", 20, 20),
        ("pre", "normal", "XX", "", " Y", 20, 20),
        ("pre", "nowrap", "XX ", "", " Y", 50, 10),
        ("pre", "pre", "XX ", "", " ", 40, 10),
        ("break-spaces", "normal", "XX ", "", " ", 20, 20),
        ("break-spaces", "pre-wrap", "XX ", padded, " ", 22, 20),
        ("break-spaces", "normal", "XX", "", " ", 30, 10),
        ("break-spaces", "pre", "XX ", padded, " ", 32, 20),
        ("break-spaces", "nowrap", "XX ", "", " ", 40, 10),
        ("break-spaces", "nowrap", "XX ", padded, " ", 22, 20),
        (
            "break-spaces",
            "pre",
            "XX ",
            padded,
            "<span> </span>",
            42,
            10,
        ),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;white-space:{outer};width:min-content"
                 data-expected-width="{width}" data-expected-height="{height}"><span style="white-space:{inner}">{word}</span>{between}{tail}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn the_last_wrapping_space_wins_before_a_preformatted_span() {
    let page = format!(
        r#"{AHEM}<div id="t" style="font:10px/1 Ahem;white-space:pre;width:32px"
            data-expected-height="20"><span style="white-space:normal">X X </span><span> Y</span></div>"#
    );
    admit(&page, READY);
    for (wrap, width, height) in [("anywhere", 10, 30), ("break-word", 20, 20)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;white-space:break-spaces;width:min-content;overflow-wrap:{wrap}"
                data-expected-width="{width}" data-expected-height="{height}"><span style="white-space:pre">X</span> Y</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_position_before_an_empty_box_keeps_the_last_fitting_space() {
    for (size, edge, width, height, x, y) in [
        ("10px", 2, 10, 30, 10, 0),
        ("8px", 2, 8, 30, 0, 10),
        ("12px", 2, 12, 20, 10, 0),
        ("min-content", 2, 10, 30, 10, 0),
        ("min-content", 12, 12, 30, 10, 0),
        ("max-content", 12, 22, 20, 10, 0),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;position:relative;white-space:break-spaces;width:{size}"
                 data-expected-width="{width}" data-expected-height="{height}"> <span style="position:absolute" data-offset-x="{x}" data-offset-y="{y}"></span><span style="padding-right:{edge}px"></span>&#10;Y</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_wrap_before_an_inline_takes_its_empty_child_and_position_together() {
    let padded = r#"<span style="padding:0 5px">"#;
    for (mode, text, open, tail, height, x) in [
        ("normal", "abc ", "<span>", " ", 20, 6),
        ("normal", "abc ", "", " ", 10, 0),
        ("normal", "ab ", "<span>", " cd", 20, 6),
        ("normal", "abc ", "<span>", " cd", 20, 0),
        ("normal", "ab", padded, " cd", 20, 0),
        ("normal", "ab", padded, " ", 20, 11),
        ("break-spaces", "ab ", "<span>", " cd", 30, 6),
        ("break-spaces", "ab ", "", " cd", 20, 0),
        ("break-spaces", "ab ", padded, "cd", 20, 11),
        ("pre-wrap", "ab ", "<span>", "cd", 20, 6),
        ("pre-wrap", "ab ", "<span>", " cd", 20, 0),
    ] {
        let empty = r#"<span style="padding:0 3px"></span>"#;
        let close = if open.is_empty() { "" } else { "</span>" };
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;font:10px/1 Ahem;white-space:{mode};width:30px"
                data-expected-height="{height}">{text}{open}{empty}<span style="position:absolute;width:10px;height:10px"
                data-offset-x="{x}" data-offset-y="10"></span>{tail}{close}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_position_after_an_empty_inline_can_move_to_the_next_line() {
    let leading = r#"<span style="padding-left:2px"> </span>"#;
    let pre = r#"<span style="white-space:pre"> </span>"#;
    for (text, edge, tail, width, height, x, y) in [
        (" ", 12, " ", 8, 30, 0, 20),
        (" ", 2, " ", 8, 30, 0, 20),
        (" ", 12, "&#10;Y", 8, 40, 0, 20),
        (" ", 2, "&#10;Y", 8, 30, 2, 10),
        (" ", 2, " ", 12, 20, 0, 10),
        (" ", 2, " ", 22, 10, 12, 0),
        (leading, 2, " ", 15, 20, 0, 10),
        (pre, 2, " ", 8, 20, 0, 10),
        (pre, 2, " ", 12, 20, 12, 0),
        (pre, 2, "Y", 8, 10, 12, 0),
        ("X ", 2, " ", 22, 20, 22, 0),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;position:relative;white-space:break-spaces;width:{width}px"
                 data-expected-height="{height}">{text}<span style="padding-right:{edge}px"></span><span style="position:absolute" data-offset-x="{x}" data-offset-y="{y}"></span>{tail}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_leading_space_can_wrap_before_its_closing_padding() {
    for (width, after, height) in [
        (8, r#"<span style="margin-right:-2px"></span> "#, 30),
        (
            9,
            r#"<span style="border-right:9px solid"><span></span></span>&#10;Y"#,
            40,
        ),
        (
            8,
            r#"<span style="position:absolute" data-offset-x="2" data-offset-y="10"></span><span style="margin-right:-2px"></span> "#,
            30,
        ),
        (
            8,
            r#"<span style="margin-right:-2px"></span><span style="position:absolute" data-offset-x="0" data-offset-y="10"></span>&#10;Y"#,
            30,
        ),
        (
            10,
            r#"<span style="margin-right:-2px"></span><span style="position:absolute" data-offset-x="10" data-offset-y="0"></span>&#10;Y"#,
            20,
        ),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;position:relative;white-space:break-spaces;overflow-wrap:anywhere;width:{width}px"
                 data-expected-height="{height}"><span style="padding-right:2px"> </span>{after}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_place_cannot_supply_the_wrapping_style_of_a_kept_space() {
    for style in ["pre", "normal", "break-spaces"] {
        let page = format!(
            r#"{AHEM}<div style="width:500px;height:400px"><div id="t" style="position:relative;white-space:break-spaces;font:10px/1 Ahem;width:stretch;max-width:min-content"
                 data-expected-width="10" data-expected-height="30"> <span style="position:absolute;height:stretch;white-space:{style}" data-offset-x="10" data-offset-y="0"></span><span style="padding-right:5px"></span>&#10;Y</div></div>"#
        );
        admit(&page, READY);
        let pair = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;position:relative;white-space:break-spaces;width:12px" data-expected-height="20"><span style="white-space:pre"> </span><span style="padding-right:2px"></span><span style="position:absolute;white-space:{style}" data-offset-x="12" data-offset-y="0"></span><span style="position:absolute;white-space:pre" data-offset-x="12" data-offset-y="0"></span> </div>"#
        );
        admit(&pair, READY);
    }
}

#[test]
fn min_content_keeps_the_empty_inline_with_the_word_on_its_side_of_a_place() {
    let place = r#"<span style="position:absolute;height:stretch"></span>"#;
    let empty = r#"<span style="padding-left:12px"></span>"#;
    for (run, width) in [
        (format!("XX {place}{empty}Y"), 22),
        (format!("XX {place}{empty} Y"), 22),
        (format!("XX {empty}{place}Y"), 32),
    ] {
        let page = format!(
            r#"{AHEM}<div style="font:10px/1 Ahem;width:500px;height:400px"><div id="t" style="position:relative;width:stretch;max-width:min-content"
                 data-expected-width="{width}" data-expected-height="20">{run}</div></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn an_emergency_break_before_a_place_keeps_the_following_inline_edges() {
    let group = r#"<span style="padding-right:2px"><span style="position:absolute;height:stretch"></span><span style="padding-right:5px"></span></span>"#;
    for (mode, after, width, height) in [
        ("normal", " Y", 10, 40),
        ("normal", "Y", 17, 30),
        ("pre-line", "&#10;Y", 10, 40),
        ("break-spaces", " ", 17, 30),
        ("break-spaces", "&#10;Y", 10, 40),
    ] {
        let page = format!(
            r#"{AHEM}<div style="font:10px/1 Ahem;width:500px;height:400px"><div id="t" style="position:relative;white-space:{mode};overflow-wrap:anywhere;width:stretch;max-width:min-content"
                 data-expected-width="{width}" data-expected-height="{height}">XX{group}{after}</div></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn max_content_counts_the_signed_edge_but_a_word_must_fit_before_it() {
    let group = r#"<span style="margin-right:-5px"></span><span style="position:absolute;height:stretch" data-offset-x="5" data-offset-y="10"></span>"#;
    for (mode, tail, height) in [("normal", "", 20), ("pre-wrap", "&#10;Y", 30)] {
        let page = format!(
            r#"{AHEM}<div style="font:10px/1 Ahem;width:500px;height:400px"><div id="t" style="position:relative;white-space:{mode};overflow-wrap:anywhere;width:stretch;max-width:max-content"
                 data-expected-width="15" data-expected-height="{height}">XX{group}{tail}</div></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_negative_margin_can_bring_a_separate_hanging_space_inside_the_line() {
    let place = r#"<span style="position:absolute;height:stretch"></span>"#;
    let empty = r#"<span style="margin-right:-5px"></span>"#;
    for (run, wrap, tail) in [
        (format!("{place}{empty}"), "", " Y"),
        (format!("{empty}{place}"), "", " Y"),
        (format!("{place}{empty}"), "overflow-wrap:anywhere", " Y"),
        (
            format!("{empty}{place}"),
            "overflow-wrap:anywhere",
            "&#10;Y",
        ),
    ] {
        let page = format!(
            r#"{AHEM}<div style="font:10px/1 Ahem;width:500px;height:400px"><div id="t" style="position:relative;white-space:pre-wrap;{wrap};width:stretch;max-width:min-content"
                 data-expected-width="10" data-expected-height="20"><span style="padding-right:2px"> </span>{run}{tail}</div></div>"#
        );
        admit(&page, READY);
    }
    let page = format!(
        r#"{AHEM}<div id="t" style="font:10px/1 Ahem;white-space:pre-wrap;overflow-wrap:anywhere;width:10px"
              data-expected-height="20">A<span style="padding-left:2px"> </span><span style="margin-right:-15px"></span> Y</div>"#
    );
    admit(&page, READY);
}

#[test]
fn the_margin_after_a_kept_space_can_absorb_its_own_box_padding() {
    let page = format!(
        r#"{AHEM}<div style="font:10px/1 Ahem;width:500px;height:400px"><div id="t" style="position:relative;white-space:break-spaces;overflow-wrap:anywhere;width:stretch;max-width:min-content"
              data-expected-width="10" data-expected-height="50">XX <span style="padding-right:2px"><span style="margin-right:-5px"></span><span style="position:absolute;height:stretch" data-offset-x="5" data-offset-y="20"></span></span> Y</div></div>"#
    );
    admit(&page, READY);
}

#[test]
fn a_hanging_space_after_an_empty_inline_keeps_the_rtl_static_position() {
    for (display, x, y) in [("inline", 3, 0), ("block", 48, 10)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;position:relative;direction:rtl;white-space:pre-wrap;width:73px"
                data-expected-height="20">XXX XX <span style="display:{display};position:absolute;width:25px;height:stretch"
                data-offset-x="{x}" data-offset-y="{y}"></span><span></span><span> XXX</span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn an_empty_inline_can_wrap_before_a_space_on_a_continuation() {
    let plain = "<span></span> XX";
    let padded = r#"<span style="padding-left:2px"></span> XX"#;
    for (mode, width, tail, x, height) in [
        ("normal", 5, plain, 5, 20),
        ("normal", 10, plain, 10, 20),
        ("normal", 20, plain, 0, 20),
        ("normal", 10, " XX", -10, 20),
        ("normal", 10, "<span></span><span> XX</span>", -10, 20),
        ("normal", 20, padded, 20, 30),
        ("normal", 25, padded, 3, 20),
        ("nowrap", 10, plain, -10, 20),
        ("break-spaces", 5, plain, 5, 30),
        ("break-spaces", 10, plain, 0, 30),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;position:relative;direction:rtl;white-space:{mode};width:{width}px"
                 data-expected-height="{height}"><span style="white-space:pre-wrap">XX </span><span
                 style="position:absolute" data-offset-x="{x}" data-offset-y="10"></span>{tail}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_space_opening_an_inline_can_wrap_after_the_empty_box() {
    for (previous, mode, padding, width, x, y, height) in [
        ("normal", "break-spaces", 0, 30, 30, 0, 20),
        ("normal", "pre-wrap", 2, 30, 30, 0, 20),
        ("normal", "pre-wrap", 2, 35, 5, 0, 20),
        ("break-spaces", "pre-wrap", 2, 25, 25, 10, 30),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;position:relative;direction:rtl;white-space:{mode};width:{width}px"
                data-expected-height="{height}"><span style="white-space:{previous}">XX </span><span
                style="position:absolute" data-offset-x="{x}" data-offset-y="{y}"></span><span
                style="padding-left:{padding}px"></span><span> XX</span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_leading_empty_box_stays_with_the_next_text_run() {
    for (previous, mode, width, edge, tail, height) in [
        (
            "pre-wrap",
            "break-spaces",
            5,
            "padding-left:2px",
            "<span> XX</span>",
            30,
        ),
        ("normal", "nowrap", 25, "margin-right:-5px", " XX XX", 20),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;position:relative;white-space:{mode};width:{width}px"
                data-expected-height="{height}"><span style="white-space:{previous}">XX </span><span
                style="position:absolute" data-offset-x="0" data-offset-y="10"></span><span style="{edge}"></span>{tail}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_hanging_space_before_a_position_does_not_widen_the_minimum() {
    for lead in ["XX ", "XX  "] {
        let page = format!(
            r#"{AHEM}<div style="font:10px/1 Ahem;width:500px;height:400px"><div id="t" style="position:relative;white-space:pre-wrap;width:stretch;max-width:min-content"
                 data-expected-width="20" data-expected-height="20">{lead}<span style="position:absolute;height:stretch" data-offset-x="0" data-offset-y="10"></span><span></span> Y</div></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_preformatted_word_keeps_the_edges_up_to_the_next_wrapping_space() {
    for (lead, width, height, x, y) in [
        (r#"<span style="white-space:pre">XX </span>"#, 37, 20, 30, 0),
        ("XX  ", 10, 70, 0, 40),
    ] {
        let page = format!(
            r#"{AHEM}<div style="font:10px/1 Ahem;width:500px;height:400px"><div id="t" style="position:relative;white-space:break-spaces;overflow-wrap:anywhere;width:stretch;max-width:min-content"
                 data-expected-width="{width}" data-expected-height="{height}">{lead}<span style="padding-right:2px"><span style="position:absolute;height:stretch" data-offset-x="{x}" data-offset-y="{y}"></span><span style="padding-right:5px"></span></span> Y</div></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_position_and_padding_before_hanging_space_wrap_together() {
    for (direction, width, height, x, y) in [
        ("ltr", 30, 30, 0, 10),
        ("rtl", 33, 30, 33, 10),
        ("ltr", 40, 20, 30, 0),
        ("rtl", 40, 20, 10, 0),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;position:relative;direction:{direction};white-space:pre-wrap;width:{width}px"
                 data-expected-height="{height}">XX <span style="position:absolute;width:25px;height:stretch"
                 data-offset-x="{x}" data-offset-y="{y}"></span><span style="padding-right:5px"></span> XXX</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_position_before_a_padded_word_does_not_split_the_word() {
    let page = format!(
        r#"{AHEM}<div id="t" style="font:10px/1 Ahem;position:relative;white-space:pre-wrap;width:10px"
             data-expected-height="20">XX <span style="position:absolute;width:25px;height:stretch"
             data-offset-x="0" data-offset-y="10"></span><span style="padding-right:5px"></span>X</div>"#
    );
    admit(&page, READY);
}

#[test]
fn opening_padding_fits_before_the_first_space_can_hang() {
    for (edge, width, height) in [
        ("padding-left:2px", 10, 30),
        ("margin-left:2px", 11, 30),
        ("border-left:2px solid", 10, 30),
        ("padding-left:2px", 12, 20),
        ("padding-right:2px", 10, 20),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="width:{width}px;font:10px/1 Ahem;white-space:pre-wrap;overflow-wrap:anywhere"
                data-expected-height="{height}">X<span style="{edge}"> X</span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn removed_space_keeps_the_opening_edge_for_an_earlier_wrap() {
    for (width, height) in [(30, 30), (32, 20)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="width:{width}px;font:10px/1 Ahem"
                data-expected-height="{height}">X X<span style="padding-left:2px"> <span></span>X</span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_collapsed_space_keeps_the_wrap_opportunity_from_either_side() {
    for (outer, inner, tail, minimum, height) in [
        ("nowrap", "normal", " X", 10, 20),
        ("normal", "nowrap", " X", 10, 20),
        ("nowrap", "normal", "X", 30, 10),
        ("nowrap", "nowrap", " X", 30, 10),
    ] {
        for (limit, width, lines) in [("max-content", 30, 10), ("min-content", minimum, height)] {
            let page = format!(
                r#"{AHEM}<div id="t" style="font:10px/1 Ahem;white-space:{outer};width:stretch;max-width:{limit}"
                     data-expected-width="{width}" data-expected-height="{lines}">X <span style="white-space:{inner}">{tail}</span></div>"#
            );
            admit(&page, READY);
        }
    }
}

#[test]
fn only_the_wrap_supplied_by_a_collapsed_space_needs_its_line_metrics() {
    for (outer, inner, height) in [("nowrap", "normal", 40), ("normal", "nowrap", 30)] {
        for separator in ["", r#"<span style="position:absolute"></span>"#] {
            for (limit, width, lines) in [("max-content", 40, 20), ("min-content", 20, height)] {
                let page = format!(
                    r#"{AHEM}<div id="t" style="font:10px/1 Ahem;white-space:{outer};width:stretch;max-width:{limit}"
                         data-expected-width="{width}" data-expected-height="{lines}">X {separator}<span style="font-size:20px;white-space:{inner}"> X</span></div>"#
                );
                admit(&page, READY);
            }
        }
    }
}

#[test]
fn a_hanging_space_can_break_before_a_nonwrapping_separator() {
    for (mode, text, minimum) in [
        (
            "pre-wrap",
            r#"X <span style="white-space:nowrap"> X</span>"#,
            30,
        ),
        (
            "nowrap",
            r#"<span style="white-space:pre-wrap">X </span> X"#,
            10,
        ),
    ] {
        for (limit, width, height) in [
            ("max-content", 40, 10),
            ("min-content", minimum, 20),
            ("20px", 20, 20),
        ] {
            let page = format!(
                r#"{AHEM}<div id="t" style="font:10px/1 Ahem;white-space:{mode};width:stretch;max-width:{limit}"
                      data-expected-width="{width}" data-expected-height="{height}">{text}</div>"#
            );
            admit(&page, READY);
        }
    }
}

#[test]
fn a_collapsible_space_can_wrap_before_a_position_and_a_preserved_space() {
    for (limit, width, height, x, y) in [
        ("min-content", 10, 30, 0, 10),
        ("9px", 9, 20, 20, 0),
        ("20px", 20, 20, 20, 0),
        ("max-content", 40, 10, 20, 0),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;font:10px/1 Ahem;width:stretch;max-width:{limit}"
                 data-expected-width="{width}" data-expected-height="{height}">X <span style="position:absolute"
                 data-offset-x="{x}" data-offset-y="{y}"></span><span style="white-space:pre-wrap"> X</span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn the_wrapping_space_before_a_position_depends_on_the_next_segment_break() {
    for (outer, inner, limit, width, height, x, y) in [
        ("normal", "pre-wrap", "10px", 10, 30, 0, 10),
        ("normal", "pre-wrap", "20px", 20, 20, 10, 0),
        ("pre-line", "normal", "10px", 10, 20, 0, 10),
        ("pre-line", "normal", "20px", 20, 20, 10, 0),
        ("pre-line", "normal", "max-content", 30, 10, 20, 0),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;font:10px/1 Ahem;white-space:{outer};width:stretch;max-width:{limit}"
                 data-expected-width="{width}" data-expected-height="{height}">X <span style="position:absolute"
                 data-offset-x="{x}" data-offset-y="{y}"></span><span style="white-space:{inner}">&#10;X</span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_position_before_preserved_text_wraps_on_the_side_that_supplies_the_break() {
    for (before, x, y) in [("X ", 0, 10), ("<span>X </span>", 10, 0)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;font:10px/1 Ahem;width:20px"
                 data-expected-height="20">{before}<span style="position:absolute"
                 data-offset-x="{x}" data-offset-y="{y}"></span><span style="white-space:pre"> X</span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_larger_inline_after_hanging_spaces_starts_on_the_next_line() {
    for (lead, height) in [("X  ", 30), ("X ", 40), ("X&#9;", 30)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;white-space:pre-wrap;width:stretch;max-width:min-content"
                 data-expected-width="20" data-expected-height="{height}">{lead}<span></span><span style="font-size:20px;white-space:normal"> X</span></div>"#
        );
        admit(&page, READY);
    }
    let page = format!(
        r#"{AHEM}<div id="t" style="font:10px/1 Ahem;width:20px" data-expected-height="10"><span style="white-space:pre-wrap">XX </span><span style="padding-right:2px"></span><span> </span></div>"#
    );
    admit(&page, READY);
}

#[test]
fn a_decorated_hanging_space_can_end_before_the_next_inline() {
    for (width, height) in [(9, 20), (10, 30), (11, 30), (12, 20)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;white-space:pre-wrap;overflow-wrap:anywhere;width:stretch;max-width:{width}px"
                 data-expected-height="{height}">X<span style="padding-left:2px"> </span><span> X</span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_space_at_a_text_boundary_splits_the_inline_padding_between_words() {
    for (mode, content, width, height) in [
        ("normal", r#"<span style="padding:0 2px"> X</span>"#, 14, 20),
        (
            "normal",
            r#"<span style="padding:0 2px"> <span>X</span></span>"#,
            12,
            20,
        ),
        (
            "normal",
            r#"<span style="padding:0 2px"> <span style="padding-left:5px">X</span></span>"#,
            17,
            20,
        ),
        (
            "normal",
            r#"<span style="padding:0 2px"> <span style="margin-right:-15px"></span> X</span>"#,
            12,
            20,
        ),
        (
            "pre-wrap",
            r#"<span style="padding-left:14px"> <span style="margin-right:-8px"></span> X</span>"#,
            16,
            30,
        ),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="font:10px/1 Ahem;white-space:{mode};overflow-wrap:anywhere;width:stretch;max-width:min-content"
                 data-expected-width="{width}" data-expected-height="{height}">X{content}</div>"#
        );
        admit(&page, READY);
    }
}
