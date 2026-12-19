use super::*;

#[test]
fn seeded_anonymous_body_lines_preserve_local_item_geometry() {
    let page = r#"First line.
        <div style="display:grid;position:relative;grid-template-columns:30px 20px">
          <div class="item" style="grid-column:2" data-offset-x="30"></div>
        </div>
        Next line.
        <div style="display:flex;position:relative;width:100px;border:2px solid">
          <div style="display:flex;flex-direction:column;height:50px;justify-content:flex-end">
            <div class="item" style="height:30px" data-offset-y="20" data-expected-height="30"></div>
          </div>
        </div>"#;
    let check = "<script>checkLayout('.item')</script>";
    let run = fixture(page, check, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.elements, run.reading.expectations), (2, 3));
    let html = run.html.unwrap();
    assert!(html.contains("First line.") && html.contains("Next line."));
    assert!(html.contains(">checkLayout('.item')</script>"), "{html}");
    let changed = page.replace(r#"data-offset-y="20""#, r#"data-offset-y="21""#);
    assert!(matches!(
        fixture(&changed, check, crate::seeds::HARNESS).outcome,
        Outcome::Differs(diff) if diff.attribute == "data-offset-y" && diff.got == "20"
    ));
}

#[test]
fn seeded_anonymous_body_lines_require_independent_geometry() {
    let page = r#"Label<div id="t" style="display:flex;position:relative">
        <div data-offset-y="0"></div></div>"#;
    admit(&page.replace("Label", "<p>Label</p>"), CHECK);
    for unsafe_page in [
        page.replace("position:relative", "position:static"),
        page.replace("position:relative", "position:static")
            .replace("data-offset-y", "data-expected-height"),
        page.replace(r#"id="t""#, r#"id="t" data-offset-y="0""#),
        page.replace("data-offset-y", "data-expected-client-height"),
        page.replace("data-offset-y", "data-expected-scroll-height"),
        page.replace("display:flex", "display:inline-flex"),
        page.replace("></div>", ">Text</div>"),
        page.replace("Label", "<p>Label</p>more text"),
        page.replace("Label", r#"<div style="float:left"></div>Label"#),
        page.replace("Label", r#"<div style="position:absolute"></div>Label"#),
        page.replace("Label", r#"<body data-expected-height="0">Label"#),
        page.replace("Label", r#"<body style="height:100px">Label"#),
        page.replace(
            "Label",
            "<style>#t::before { content:''; display:block }</style>Label",
        ),
    ] {
        refuse(&unsafe_page, CHECK, "font");
    }
    refuse(
        page,
        r#"<script>document.getElementById('t').style.height = '50px'; checkLayout('#t');</script>"#,
        "font",
    );
}

#[test]
fn atomic_vertical_align_uses_the_line_edges() {
    let page = format!(
        r#"{AHEM}<div id="t" style="position:relative;font:10px/1 Ahem" data-expected-height="30"><div
        style="display:inline-block;width:10px;height:30px;vertical-align:top"></div><div
        style="display:inline-grid;width:10px;height:10px;vertical-align:bottom" data-offset-y="20"></div></div>"#
    );
    admit(&page, READY);
    let top = page.replace("bottom", "top");
    let stale = fixture(&top, READY, crate::seeds::HARNESS);
    assert!(matches!(stale.outcome, Outcome::Differs(d)
        if d.attribute == "data-offset-y" && d.got == "0"));
    admit(
        &top.replace(r#"data-offset-y="20""#, r#"data-offset-y="0""#),
        READY,
    );
    admit(
        r#"<div id="t" style="display:inline-flex;vertical-align:baseline;width:10px" data-expected-width="10"></div>"#,
        CHECK,
    );
    refuse(
        &page.replace("bottom", "middle"),
        READY,
        "value vertical-align",
    );
    refuse(
        &page.replace("inline-grid", "grid"),
        READY,
        "vertical-align context",
    );
}

#[test]
fn atomic_vertical_align_does_not_shift_anonymous_text() {
    use exact_layout::{LayoutTree, VerticalAlign};
    let source = format!(
        r#"<!doctype html>{}{AHEM}<body style="font:10px/1 Ahem"><div id="t" style="display:inline-block;vertical-align:bottom"
        data-expected-width="20">X<span>Y</span></div>{READY}"#,
        crate::seeds::HARNESS
    );
    let html = crate::Html::parse_document(&source);
    let files = crate::seeds::fixture_files();
    let doc = crate::Document::parse(&html, &source, "seed.html", &files).unwrap();
    let case = crate::model::convert(&doc, "seed.html", &files, &crate::Font::read(None).unwrap())
        .unwrap();
    let index = doc.elements.iter().position(|e| e.name == "div").unwrap();
    let container = case.nodes[index];
    let tree = case.tree();
    assert_eq!(
        tree.text_style(container).vertical_align,
        VerticalAlign::Bottom
    );
    assert_eq!(tree.children(container).len(), 2);
    for &child in tree.children(container) {
        assert_eq!(
            tree.text_style(child).vertical_align,
            VerticalAlign::Baseline
        );
    }
}

#[test]
fn aligned_body_offsets_require_measured_spaces() {
    let page = format!(
        r#"{AHEM}<body style="margin:0;font:10px/1 Ahem;position:relative"><div
        style="display:inline-block;vertical-align:top;width:20px;height:10px"></div> <div
        id="t" style="display:inline-block;vertical-align:top;width:20px;height:10px"
        data-offset-x="30"></div>"#
    );
    admit(&page, READY);
    refuse(&page, CHECK, "font");
}

#[test]
fn atomic_group_spaces_require_local_sizes() {
    let page = r#"<div id="t" style="width:40px;margin-bottom:10px">
        <div style="display:inline-grid;vertical-align:top;width:20px;height:10px">
            <div style="height:100%" data-expected-height="10"></div>
        </div> <div style="display:inline-grid;vertical-align:bottom;width:20px;height:10px"
            data-expected-width="20"></div></div>"#;
    admit(page, CHECK);
    for unsafe_page in [
        page.replace("id=", r#"data-expected-height="20" id="#),
        page.replace("data-expected-width", "data-expected-client-width"),
        page.replace("data-expected-width", "data-offset-x"),
        page.replace("width:20px", "width:auto"),
        page.replace("</div> <div", "</div>X<div"),
        page.replace("width:40px", "width:40px;white-space:pre"),
        format!(r#"<div style="float:left"></div>{page}"#),
    ] {
        refuse(&unsafe_page, CHECK, "font");
    }
}

#[test]
fn aligned_inline_containers_recheck_every_box_sizing_write() {
    let script = r#"<script>function measure() {
        checkLayout('.box');
        // The stretched border box should keep its size.
        for (let item of document.querySelectorAll(".box")) {
            item.style.boxSizing = "border-box";
        }
        checkLayout('.box');
    }</script><body onload="measure()">"#;
    let group = r#"<div style="display:inline-block;vertical-align:top;position:relative;width:50px;height:40px">
        <div class="box" style="position:absolute;inset:0;width:stretch;height:20px;border:2px solid"
            data-expected-width="50"></div></div>"#;
    let page = format!("{script}{group}{group}");
    let run = fixture(&page, "", crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!(
        (
            run.reading.calls,
            run.reading.harness_tests,
            run.reading.expectations
        ),
        (2, 4, 4)
    );
    let changed = group.replace(
        r#"data-expected-width="50""#,
        r#"data-expected-height="24""#,
    );
    for source in [
        format!("{script}{changed}{group}"),
        format!("{script}{group}{changed}"),
    ] {
        let stale = fixture(&source, "", crate::seeds::HARNESS);
        assert!(
            matches!(&stale.outcome, Outcome::Differs(d)
            if d.attribute == "data-expected-height" && d.got == "20"),
            "{:?}",
            stale.outcome
        );
    }
    for bad in [
        page.replace("item.style", "other.style"),
        page.replace("item", "document"),
        page.replace(".box\"", ".other\""),
        page.replace("border-box", "inherit"),
        page.replace("item.style", "extra(); item.style"),
        page.replace("class=\"box\"", "class=\"other\""),
        page.replace(
            "width:stretch",
            "box-sizing:content-box!important;width:stretch",
        ),
        format!("<style>[style] {{width:20px}}</style>{page}"),
        format!("{script}{}", group.repeat(255)),
    ] {
        refuse(&bad, "", "script");
    }
    let atom = r#"<div class="box" style="display:inline-block;vertical-align:top" data-offset-x="0"></div>"#;
    refuse(&format!("{script}{atom} {atom}"), "", "font");
}

#[test]
fn fixed_grid_tracks_place_labels_without_font_metrics() {
    let page = r#"<div id="t" style="display:grid;position:relative;width:max-content;
        grid-template:40px / 50px;grid-auto-columns:30px 10px;grid-auto-rows:20px;gap:5px"
        data-expected-width="150" data-expected-height="65">
        <div style="grid-column:-4;grid-row:1" data-offset-x="0" data-expected-width="30">First</div>
        <div style="grid-column:1;grid-row:1" data-offset-x="50" data-expected-width="50">Middle</div>
        <div style="grid-column:3;grid-row:2" data-offset-x="140" data-expected-width="10"
            data-offset-y="45" data-expected-height="20">Last</div></div>"#;
    let run = fixture(page, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.elements, run.reading.expectations), (4, 10));
    assert!(run.html.unwrap().contains(">Middle</div>"));
    let moved = page
        .replace("grid-column:1;", "grid-column:2;")
        .replace(r#"data-expected-width="50""#, r#"data-expected-width="30""#);
    assert!(
        matches!(fixture(&moved, CHECK, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-offset-x" && d.got == "105")
    );
    for dependent in [
        page.replace("40px / 50px", "auto / 50px"),
        page.replace("40px / 50px", "40px / min-content"),
        page.replace("30px 10px", "30px auto"),
        page.replace("grid-auto-rows:20px", "grid-auto-rows:auto"),
        page.replace("display:grid", "display:grid;white-space:pre"),
        page.replace("grid-column:1;", "justify-self:start;grid-column:1;"),
        page.replace("grid-column:1;", "margin:auto;grid-column:1;"),
        page.replace("grid-column:1;", "min-width:min-content;grid-column:1;"),
        page.replace("grid-column:1;", "overflow:auto;grid-column:1;"),
        page.replace("grid-row:1", "align-self:baseline;grid-row:1"),
        page.replace(
            "position:relative",
            "position:relative;align-items:baseline",
        ),
        page.replace("data-expected-width", "data-expected-client-width"),
        page.replace("Middle", "<span>Middle</span>"),
        format!("<style>#t::before {{ content:''; display:block }}</style>{page}"),
    ] {
        refuse(&dependent, CHECK, "font");
    }
    refuse(
        page,
        r#"<script>document.getElementById('t').style.width = '100px'; checkLayout('#t');</script>"#,
        "font",
    );
    let ahem = page.replace("Middle", "&#x2603;");
    refuse(
        &format!("{AHEM}<style>#t {{ font:10px/1 Ahem }}</style>{ahem}"),
        READY,
        "font missing glyph",
    );
}

#[test]
fn fixed_grid_rows_protect_only_independent_columns() {
    let page = r#"<div id="t" style="display:grid;position:relative;width:max-content;
        grid-template:20px / 40px;grid-auto-columns:auto" data-expected-width="65">
        <div style="grid-row:1" data-expected-width="40">Single</div>
        <div style="grid-row:1;width:25px" data-expected-width="25" data-offset-x="40">Overflow</div></div>"#;
    admit(page, CHECK);
    for dependent in [
        page.replace("width:25px", "width:auto"),
        page.replace("width:25px", "width:25px;order:-1"),
        page.replace("width:25px", "width:25px;grid-column:1"),
        page.replace("grid-row:1", "grid-row:2"),
        page.replace("grid-row:1", "grid-row:auto"),
        page.replace(">Single", ">Single<span>item</span>"),
    ] {
        refuse(&dependent, CHECK, "font");
    }
}

#[test]
fn single_axis_scrolling_keeps_the_clipped_axis_ratio_minimum() {
    for (overflow, width, height) in [("clip hidden", 80, 40), ("hidden clip", 40, 80)] {
        let page = format!(
            r#"<style>.box {{ aspect-ratio:1; overflow:{overflow} }}
            .content {{ width:80px; height:80px }}</style>
            <div id="t">
              <div class="box" style="display:inline-block;height:40px" data-expected-width="{width}">
                <div class="content"></div></div>
              <div class="box" style="width:40px" data-expected-height="{height}">
                <div class="content"></div></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn single_axis_scrolling_checks_only_geometry_local_to_the_scroll_boxes() {
    let page = r#"<p>Intro</p><div id="t" style="display:grid;position:relative;
        overflow:hidden clip;width:100px;height:100px;justify-content:center;
        grid-template:100px / 160px">
        <div data-offset-x="-30" data-expected-width="160"></div></div><p>After</p>"#;
    let run = fixture(page, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.elements, run.reading.expectations), (1, 2));
    let html = run.html.unwrap();
    assert!(html.contains(">Intro</p>") && html.contains(">After</p>"));
    let moved = page.replace("width:100px", "width:80px");
    assert!(
        matches!(fixture(&moved, CHECK, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-offset-x" && d.got == "-40")
    );
    admit(
        &page.replace("overflow:hidden clip", "overflow:visible"),
        CHECK,
    );
    for dependent in [
        page.replace("position:relative", "position:static"),
        page.replace("data-expected-width", "data-expected-client-width"),
        page.replace(
            "overflow:hidden clip",
            "overflow:visible;position:sticky;top:100px",
        ),
        page.replace("Intro", "<span>Intro</span>"),
        page.replace("display:grid", "display:grid;float:left"),
        page.replace("id=\"t\"", "id=\"t\" data-offset-y=\"10\""),
        format!("<style>body {{ padding:1px }}</style>{page}"),
        format!("<style>#t::before {{ content:'';display:block }}</style>{page}"),
    ] {
        refuse(&dependent, CHECK, "font");
    }
    let checked_text = page
        .replace(
            "<p>Intro",
            r#"<p class="check" data-expected-height="20">Intro"#,
        )
        .replace(r#"id="t""#, r#"class="check""#);
    refuse(
        &checked_text,
        "<script>checkLayout('.check')</script>",
        "font",
    );
    let resize =
        "<script>document.getElementById('t').style.width='20px';checkLayout('#t')</script>";
    assert!(
        matches!(fixture(page, resize, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-offset-x" && d.got == "-70")
    );
    admit(&page.replace("-30", "-70"), resize);
}

#[test]
fn overlay_scrollbars_leave_the_padding_box_available() {
    let page = r#"<div id="t" style="overflow:scroll;width:200px;height:50px;border:3px solid"
        data-expected-width="206" data-expected-client-width="200"
        data-expected-height="56" data-expected-client-height="50"></div>"#;
    admit(page, CHECK);
    let thin = page.replace("overflow:scroll", "overflow:scroll;scrollbar-width:thin");
    admit(&thin, CHECK);
    refuse(
        &thin.replace("thin", "stable"),
        CHECK,
        "value scrollbar-width",
    );
    refuse(
        &page.replace(
            "overflow:scroll",
            "overflow:scroll;scrollbar-gutter:both-edges",
        ),
        CHECK,
        "value scrollbar-gutter",
    );
    refuse(
        &page.replace("overflow:scroll", "overflow:scroll;scrollbar-gutter:stable"),
        CHECK,
        "scrollbar geometry",
    );
}

#[test]
fn fractional_offsets_do_not_change_the_client_size() {
    let page = r#"<div style="padding:1px">
        <div id="t" style="overflow:scroll;margin:0.25px 0.5px;width:200.5px;height:50.25px;border:1px solid"
          data-expected-client-width="201" data-expected-client-height="50"></div>
        </div>"#;
    admit(page, CHECK);
    for (metric, expected, stale) in [("width", "201", "200"), ("height", "50", "51")] {
        let attr = format!("data-expected-client-{metric}");
        let changed = page.replace(&format!("=\"{expected}\""), &format!("=\"{stale}\""));
        assert!(matches!(
            fixture(&changed, CHECK, crate::seeds::HARNESS).outcome,
            Outcome::Differs(d) if d.attribute == attr && d.got == expected
        ));
    }
}

#[test]
fn forced_overlay_scrollbars_leave_viewport_units_unchanged() {
    let page = r#"<style>html{overflow-y:scroll;scrollbar-gutter:stable both-edges}
        body{margin:0}</style><div id="t" style="width:100vw;height:100vh"
        data-expected-width="800" data-expected-height="600"></div>"#;
    for axis in ["x", "y"] {
        let source = page.replace("overflow-y", &format!("overflow-{axis}"));
        let run = fixture(&source, CHECK, crate::seeds::HARNESS);
        assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
        let reading = run.html.unwrap();
        assert!(reading.contains(&format!("overflow-{axis}:scroll;")));
        assert!(reading.contains("scrollbar-gutter:stable both-edges;"));
        for (unit, larger) in [("100vw", "801px"), ("100vh", "601px")] {
            refuse(&source.replace(unit, larger), CHECK, "scrollbar geometry");
        }
    }
    let narrower = page.replace("800", "785");
    assert!(matches!(
        fixture(&narrower, CHECK, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "800"
    ));
}

#[test]
fn viewport_queries_use_both_physical_dimensions_before_scrollbar_deductions() {
    let page = |query: &str, height| {
        format!(
            r#"<style>
                html {{ overflow-y:scroll; scrollbar-gutter:stable both-edges }}
                #t {{ height:12px; width:40px }}
                @media ({query}) {{
                    #t {{ height:34px; width:50px }}
                    div {{ height:56px }}
                }}
                #t {{ width:60px }}
            </style>
            <p>Viewport size</p>
            <div id="t" data-expected-width="60" data-expected-height="{height}"></div>"#
        )
    };
    for query in [
        "width = 100vw",
        "HEIGHT=100VH",
        "width = 100vmax",
        "height = 100vmin",
        "width/**/=800px",
    ] {
        admit(&page(query, 34), CHECK);
    }
    for query in [
        "width = 100vh",
        "height = 100vw",
        "width = 799px",
        "height = 601px",
    ] {
        admit(&page(query, 12), CHECK);
    }
    let smaller = page("width = 99vw", 34);
    assert!(matches!(
        fixture(&smaller, CHECK, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-height" && d.got == "12"
    ));
    let important = page("height = 600px", 12).replace("12px", "12px !important");
    admit(&important, CHECK);
    for query in [
        "width > 799px",
        "width = 100%",
        "width = 50em",
        "width = 799.99999px",
        "width = 100 vw",
        "width = 100vw extra",
        "width = 100vw) and (height = 600px",
        "orientation = landscape",
    ] {
        refuse(&page(query, 12), CHECK, "stylesheet rule @media");
    }
    for nested in [
        "@import '/fonts/ahem.css';",
        "@media (width = 100vw) { div { height:1px } }",
    ] {
        let source = page("width = 799px", 12).replace("div { height:56px }", nested);
        refuse(&source, CHECK, "stylesheet rule @media");
    }
}

#[test]
fn viewport_expectations_use_the_measured_client_box() {
    let page = r#"<style>html{overflow:auto;scrollbar-gutter:stable both-edges}body{margin:0}</style>
        <div id="t" style="width:calc(100vw - 6px);height:10px"></div>
        <div id="probe" style="overflow:scroll;width:200px;border-left:3px solid"></div>"#;
    let script = r#"<script>
        const gap = probe.offsetWidth - probe.clientWidth;
        let box = document.getElementById('t');
        box.setAttribute("data-expected-width", window.innerWidth - 2*gap);
        checkLayout('#t');
    </script>"#;
    let run = fixture(page, script, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.expectations), (1, 1));
    let html = run.html.unwrap();
    assert!(html.contains("scrollbar-gutter:stable both-edges;"));
    assert!(html.contains("overflow:scroll;"));
    assert!(html.contains("window.innerWidth - 2*gap"));
    admit(
        r#"<style>html{scrollbar-gutter:stable;scrollbar-width:none}body{margin:0}</style>
            <div id="t" style="width:100vw"></div>"#,
        r#"<script>let box = document.getElementById("t");
            box.setAttribute('data-expected-width', window.innerWidth); checkLayout('#t');</script>"#,
    );
    let single = fixture(page, &script.replace("2*gap", "gap"), crate::seeds::HARNESS);
    assert!(matches!(single.outcome, Outcome::Differs(d)
        if d.expected == "797" && d.got == "794"));
    let vertical = page
        .replace("overflow:auto", "writing-mode:vertical-rl;overflow:auto")
        .replace(
            "width:calc(100vw - 6px);height:10px",
            "height:594px;width:10px",
        );
    admit(
        &vertical,
        &script
            .replace("innerWidth", "innerHeight")
            .replace("expected-width", "expected-height"),
    );
    for invalid in [
        script.replace("probe.clientWidth", "t.clientWidth"),
        script.replace("probe.clientWidth", "probe.clientHeight"),
        script.replace("2*gap", "unknown"),
        script.replace("2*gap", "2 * gap + 1"),
        script.replace("let box", "probe.style.width = '10px'; let box"),
        script.replace("let box", "let gap"),
        script.replace("checkLayout", "box.style.width = '10px'; checkLayout"),
        script.replace("checkLayout", "gap = 0; checkLayout"),
        script.replace("2*gap", "2*gap;"),
    ] {
        refuse(page, &invalid, "script");
    }
    refuse(page, &script.replace("#t", "#probe"), "unchecked target");
    refuse(
        &format!("<style>[data-expected-width] {{ width:1px !important }}</style>{page}"),
        script,
        "script",
    );
    refuse(
        &page.replace("id=\"t\"", "id=\"t\" data-expected-width=\"1\""),
        &script.replace("#t", r#"#t[data-expected-width="1"]"#),
        "script",
    );
    refuse(&format!("<div id='log'>{page}</div>"), script, "script");
    refuse(
        &page.replace("overflow:scroll", "overflow:hidden"),
        script,
        "script",
    );
    refuse(&format!("{page}<div id='probe'></div>"), script, "script");
    refuse(
        &page.replace("height:10px", "height:601px"),
        script,
        "scrollbar geometry",
    );
    refuse(
        &page.replace("solid\"></div>", "solid\">text</div>"),
        script,
        "font",
    );
}

#[test]
fn viewport_gutter_measurement_does_not_need_text_metrics() {
    let page = r#"<style>html{overflow-y:scroll;scrollbar-gutter:stable both-edges}
        body{margin:0;padding:0}</style>
        <div id="t" style="width:100vw;box-sizing:border-box;border:3px solid"></div>
        <div id="probe" style="overflow:scroll;width:200px">
            <div style="min-height:100px">Scrolling text</div>
        </div>"#;
    let script = r#"<script>
        const gap = probe.offsetWidth - probe.clientWidth;
        let box = document.getElementById('t');
        box.setAttribute("data-expected-width", window.innerWidth - 2 * gap);
        checkLayout('#t');
    </script>"#;
    let run = fixture(page, script, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.expectations), (1, 1));
    let html = run.html.unwrap();
    assert!(html.contains(">Scrolling text</div>"));
    assert!(html.contains("probe.offsetWidth - probe.clientWidth"));
    admit(
        &page.replace("width:200px", "width:200.5px;margin-left:0.5px"),
        script,
    );
    let bordered = page.replace("width:200px", "width:200px;border-right:3px solid");
    assert!(matches!(
        fixture(&bordered, script, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.expected == "794" && d.got == "800"
    ));
    admit(&bordered.replace("100vw", "794px"), script);
    for dependent in [
        page.replace("width:200px", "width:max-content"),
        page.replace("width:200px", "width:200px;min-width:min-content"),
        page.replace("width:200px", "width:200px;aspect-ratio:2"),
        page.replace("width:200px", "width:200px;writing-mode:vertical-rl"),
        page.replace("min-height:100px", "float:right"),
        page.replace("min-height:100px", "overflow:auto"),
        page.replace("Scrolling text", "<span>More text</span>"),
        page.replace("<div id=\"t\"", "<div id=\"t\" data-offset-y=\"0\""),
        page.replace("id=\"probe\"", "id=\"probe\" data-expected-height=\"100\""),
        page.replace("body{", "body{width:max-content;"),
        format!("<style>#probe::before {{ content:''; display:block }}</style>{page}"),
    ] {
        refuse(&dependent, script, "font");
    }
    let self_check = script.replace("'t'", "'probe'").replace("#t", "#probe");
    refuse(page, &self_check, "font");
}

#[test]
fn preformatted_labels_do_not_move_items_within_their_offset_parent() {
    let page = format!(
        r#"{AHEM}<style>body {{ overflow:scroll }}</style>
        <pre>First  label</pre>
        <div id="t" style="position:relative;display:grid;grid:20px / 30px 40px;font:10px/1 Ahem">
          <div style="grid-column:2;width:max-content"
            data-offset-x="30" data-offset-y="0" data-expected-width="20">XX</div>
        </div><pre>Second label</pre>"#
    );
    let run = fixture(&page, READY, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.elements, run.reading.expectations), (1, 3));
    let html = run.html.unwrap();
    assert!(html.contains(">First  label</pre>") && html.contains(">Second label</pre>"));
    assert!(html.contains("font-family:monospace;") && html.contains("white-space:pre;"));
    admit(
        &page.replace("body { overflow:scroll", "html { overflow-y:scroll"),
        READY,
    );
    let moved = page.replace("30px", "45px");
    assert!(
        matches!(fixture(&moved, READY, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-offset-x" && d.got == "45")
    );
    let wider = page.replace(">XX<", ">XXX<");
    assert!(
        matches!(fixture(&wider, READY, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "30")
    );
    for unsupported in [
        page.replace("position:relative", "position:static"),
        page.replace("position:relative", "position:sticky"),
        page.replace("30px 40px", "30px 40px;float:left"),
        page.replace("id=\"t\"", "id=\"t\" data-offset-y=\"0\""),
        page.replace("<pre>", "<pre data-expected-height='20'>"),
        page.replace("<pre>", "<pre style='width:50%'>"),
        page.replace("First  label", "<span>Label</span>"),
        page.replace("data-expected-width", "data-expected-client-width"),
        page.replace("overflow:scroll", "overflow:hidden"),
        page.replace("overflow:scroll", "overflow:clip"),
        page.replace("body {", "html { overflow:auto } body {"),
    ] {
        refuse(&unsupported, READY, "font");
    }
}

#[test]
fn floated_grid_sizes_are_independent_of_the_preceding_paragraph() {
    let page = r#"<div></div><p>Introduction</p>
        <div id="t" style="float:left;display:grid;grid:20px / minmax(10px,1fr) minmax(10px,4fr);column-gap:33px;max-width:70px"
            data-expected-width="70">
            <div data-expected-width="10"></div><div data-expected-width="27"></div>
        </div>"#;
    let run = fixture(page, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.elements, run.reading.expectations), (3, 3));
    assert!(run.html.unwrap().contains(">Introduction</p>"));
    admit(
        r#"<p>Introduction</p><div style="float:left;height:20px"></div>
        <br clear="all"><div style="float:right">
            <div id="t" style="display:grid;grid:10px / 40px" data-expected-bounding-client-rect-width="40"></div>
        </div>"#,
        CHECK,
    );
    let changed = page.replace("max-width:70px", "min-width:108px");
    assert!(matches!(
        fixture(&changed, CHECK, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.expected == "70" && d.got == "108"));
    admit(&page.replace("float:left;", ""), CHECK);
    for dependent in [
        page.replace("float:left;", "position:absolute;"),
        page.replace("data-expected-width", "data-expected-client-width"),
        page.replace("data-expected-width", "data-offset-y"),
        page.replace("Introduction", "<span>Introduction</span>"),
        page.replace("<p>", "<p style='float:right'>"),
        page.replace("<p>", "<pre>").replace("</p>", "</pre>"),
        page.replace("<div></div>", "<div style='float:left'></div>"),
        page.replace("display:grid", "display:none"),
        page.replace("<div data-", "text<div data-"),
        format!("<style>#t > div {{ position:absolute }}</style>{page}"),
        format!(r#"<body data-expected-height="20">{page}"#),
        format!("<style>#t::before {{ content:''; display:block }}</style>{page}"),
    ] {
        refuse(&dependent, CHECK, "font");
    }
    refuse(
        page,
        "<script>t.style.width='70px'; checkLayout('#t')</script>",
        "font",
    );
}

#[test]
fn invalid_writing_modes_preserve_logical_sizes() {
    let page = |value: &str| {
        format!(
            r#"<style>#t {{ writing-mode: vertical-lr; inline-size: 40px; block-size: 20px }}</style>
            <div id="t" style="writing-mode:{value} !important" data-expected-width="20" data-expected-height="40"></div>"#
        )
    };
    admit(&page("diagonal-RL"), CHECK);
    admit(
        r#"<style>div { writing-mode: nowhere }</style>
        <div style="writing-mode:vertical-rl">
            <div id="t" style="inline-size:40px;block-size:20px" data-expected-width="20" data-expected-height="40"></div>
        </div>"#,
        CHECK,
    );
    for value in [
        "sideways-lr",
        "tb-rl",
        "initial",
        "revert-layer",
        "revert-rule",
        "var(--mode)",
        "bad mode",
    ] {
        refuse(&page(value), CHECK, "writing mode");
    }
    refuse(
        &page("vertical-lr"),
        "<script>t.style.writingMode = 'diagonal'; checkLayout('#t')</script>",
        "writing mode",
    );
}

#[test]
fn labels_can_set_the_intrinsic_width_of_the_body() {
    refuse(
        r#"<body style="width:max-content">A long introductory label<br>
            <div id="t" style="display:inline-block;position:relative;width:40px;height:40px;min-width:100%"
              data-expected-width="40"></div>"#,
        CHECK,
        "font",
    );
}

#[test]
fn block_justify_self_keeps_offsets_local_across_labelled_lines() {
    let page = r#"<style>
        body { margin:0 }
        .row { position:relative; display:inline-block; width:40px; height:40px }
        .item { width:50px; height:50px; justify-self:safe end }
        </style>
        First row<br><div class="row"><div class="item" data-offset-x="0"></div></div>
        <br>Second row<br><div class="row" style="writing-mode:vertical-rl">
          <div class="item" style="justify-self:unsafe end;writing-mode:horizontal-tb" data-offset-y="-10"></div>
        </div>"#;
    let check = "<script>checkLayout('.item')</script>";
    let run = fixture(page, check, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.elements, run.reading.expectations), (2, 2));
    assert!(run.html.unwrap().contains("Second row<br"));
    let rtl = page
        .replace("position:relative", "position:relative;direction:rtl")
        .replace(r#"data-offset-x="0""#, r#"data-offset-x="-10""#)
        .replace(r#"data-offset-y="-10""#, r#"data-offset-y="0""#);
    admit(&rtl, check);
    let changed = page.replace("unsafe end", "safe end");
    assert!(matches!(
        fixture(&changed, check, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-offset-y" && d.got == "0"
    ));
    for dependent in [
        page.replace("position:relative", "position:static"),
        page.replace("width:40px", "width:auto"),
        page.replace("data-offset-x", "data-expected-client-width"),
        page.replace("margin:0", "white-space:nowrap"),
        page.replace("First row<br>", "First row"),
        page.replace("Second row", "<span>Second row</span>"),
        page.replace("justify-self:safe end", "position:absolute"),
        page.replace("justify-self:safe end", "float:left"),
        page.replace("First row", "<div></div>First row"),
        page.replace(
            "data-offset-x=\"0\"></div>",
            "data-offset-x=\"0\">text</div>",
        ),
        page.replace(
            "</style>",
            ".row::before { content:''; display:block }</style>",
        ),
    ] {
        refuse(&dependent, check, "font");
    }
    refuse(
        page,
        "<script>document.body.style.width='200px';checkLayout('.item')</script>",
        "font",
    );
}
