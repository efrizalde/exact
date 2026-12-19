use super::*;

#[test]
fn a_column_limits_stretched_text_to_its_percentage_maximum() {
    let page = r#"<p>Column widths</p>
        <div id="t" style="display:flex;flex-direction:column;width:240px">
          <div style="width:50%;margin-left:10%" data-expected-width="120">First</div>
          <div style="max-width:60%;margin-left:10%" data-expected-width="144">Second</div>
        </div>"#;
    let run = fixture(page, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.elements, run.reading.expectations), (2, 2));
    let html = run.html.unwrap();
    assert!(html.contains(">First</div>") && html.contains(">Second</div>"));
    let smaller = page.replace("60%", "40%");
    assert!(
        matches!(fixture(&smaller, CHECK, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "96")
    );
    for dependent in [
        page.replace("column", "row"),
        page.replace("column", "column;flex-wrap:wrap"),
        page.replace("column", "column;align-items:start"),
        page.replace("max-width:60%", "max-width:60%;align-self:center"),
        page.replace("max-width:60%", "max-width:60%;margin-right:auto"),
        page.replace("max-width:60%", "max-width:min-content"),
        page.replace("max-width:60%", "width:fit-content"),
        page.replace("max-width:60%", "aspect-ratio:2"),
        page.replace("240px", "max-content"),
        page.replace("width:50%", "writing-mode:vertical-rl;width:50%"),
        page.replace("max-width:60%", "max-width:60%;overflow:auto"),
        page.replace("Second", "<span>Second</span>"),
        page.replace("144\">", "144\" data-expected-height=\"18\">"),
        format!("<style>html {{ overflow:auto }}</style>{page}"),
        format!("<style>#t:last-child {{ width:100px }}</style>{page}"),
        format!("<div id='log'>{page}</div>"),
    ] {
        refuse(&dependent, CHECK, "font");
    }
    refuse(
        r#"<div style="display:flex;flex-direction:column;width:140px">
            <fieldset id="t" style="margin:0;min-width:0" data-expected-width="140">Text</fieldset>
        </div>"#,
        CHECK,
        "fieldset legend",
    );
}

#[test]
fn a_column_resize_rechecks_the_width_of_nested_text() {
    let page = r#"<div id="log"></div><div id="t" style="width:120px" data-expected-width="260">
        <div style="display:flex;flex-direction:column" data-expected-width="260">
          <div style="width:75%;height:3em" data-expected-width="195">
            <div data-expected-width="195">A nested label</div>
          </div>
        </div></div>"#;
    let edit = r#"<script>t.offsetWidth; t.style.width = "260px"; checkLayout('#t');</script>"#;
    let run = fixture(page, edit, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!(run.reading.expectations, 4);
    refuse(page, &edit.replace("260px", "fit-content"), "font");
    let interim = edit.replace(
        "t.offsetWidth;",
        "t.style.width = 'max-content'; t.offsetWidth;",
    );
    refuse(page, &interim, "font");
    refuse(&page.replace("75%", "min-content"), edit, "font");
}

#[test]
fn a_script_cannot_add_a_height_check_to_an_unmeasured_label() {
    refuse(
        r#"<div id="t" style="width:120px" data-expected-width="120">Label</div>"#,
        r#"<script>t.setAttribute('data-expected-height','0'); checkLayout('#t');</script>"#,
        "font",
    );
}

#[test]
fn stretch_sizes_text_before_distributing_auto_margins() {
    let page = r#"<div id="t" style="width:180px;position:relative;border:3px solid">
        <div style="margin:0 auto;width:stretch" data-expected-width="180" data-offset-x="0">One</div>
        <div style="margin:0 auto;width:60px;min-width:stretch" data-expected-width="180" data-offset-x="0">Two</div>
        </div>"#;
    admit(page, CHECK);
    let narrower = page.replace("min-width:stretch", "min-width:80px").replace(
        "180\" data-offset-x=\"0\">Two",
        "80\" data-offset-x=\"50\">Two",
    );
    admit(&narrower, CHECK);
    for dependent in [
        page.replace("data-offset-x", "data-offset-y"),
        page.replace("width:180px", "width:fit-content"),
        page.replace("width:stretch", "width:max-content"),
        page.replace("position:relative", "float:left"),
    ] {
        refuse(&dependent, CHECK, "font");
    }
}

#[test]
fn a_definite_text_height_obeys_stretch_limits() {
    let block = r#"<div id="t" style="width:140px;height:0;min-height:stretch;border:2px solid"
        data-expected-client-height="0">A line can overflow</div>"#;
    admit(block, CHECK);
    let forced = block.replace("min-height:stretch", "min-height:32px");
    assert!(
        matches!(fixture(&forced, CHECK, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-client-height" && d.got == "32")
    );
    let row = r#"<div style="display:inline-flex;vertical-align:top;width:140px;height:120px">
        <div id="t" style="height:210px;max-height:stretch;min-height:155px"
             data-expected-height="155">A line of text</div></div>"#;
    admit(row, CHECK);
    let clamped = row.replace("155px", "25px");
    assert!(
        matches!(fixture(&clamped, CHECK, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-height" && d.got == "120")
    );
    for dependent in [
        block.replace("height:0", "height:auto"),
        block.replace("min-height:stretch", "min-height:min-content"),
        block.replace("height:0", "height:0.25px"),
        block.replace("height:0", "height:0;padding-top:0.5px"),
        row.replace("210px", "fit-content"),
        row.replace("155px", "min-content"),
        row.replace("120px", "auto"),
        row.replace("inline-flex", "inline-flex;flex-wrap:wrap"),
        row.replace("inline-flex", "inline-flex;flex-direction:column"),
        row.replace("vertical-align:top", "vertical-align:baseline"),
        row.replace("data-expected-height", "data-expected-width"),
        row.replace("data-expected-height", "data-expected-client-height"),
        row.replace("data-expected-height", "data-offset-y"),
        row.replace("210px", "210px;aspect-ratio:2"),
    ] {
        refuse(&dependent, CHECK, "font");
    }
    let edit = r#"<script>t.style.height = "120px"; checkLayout('#t');</script>"#;
    refuse(row, edit, "font");
}

#[test]
fn percentage_block_margins_can_read_a_rows_intrinsic_width() {
    let row = r#"<div style="display:flex;width:120px;height:180px">
        <div id="t" style="height:250px;max-height:stretch;margin-block:10%"
            data-expected-height="156">AnUnbrokenWordWiderThanTheRow</div></div>"#;
    admit(row, CHECK);
    for bound in ["min-width:min-content", "max-width:max-content"] {
        let intrinsic = row.replace("width:120px", &format!("width:120px;{bound}"));
        refuse(&intrinsic, CHECK, "font");
    }
}

#[test]
fn text_blocks_between_containers_preserve_local_offsets() {
    let page = r#"<div id="log"></div>
        <p>Flex items</p>
        <div class="box" style="display:flex;position:relative;width:90px;justify-content:end">
          <div style="width:20px" data-offset-x="70"></div>
        </div>
        <p style="margin-bottom:4px">Grid items</p>
        <div class="box" style="position:relative;border:2px solid;padding-top:3px">
          <div style="display:grid;grid-template-rows:10px 30px">
            <div style="grid-row:2" data-offset-y="13" data-expected-height="30"></div>
          </div>
        </div>"#;
    let check = "<script>checkLayout('.box')</script>";
    let run = fixture(page, check, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.elements, run.reading.expectations), (2, 3));
    let html = run.html.unwrap();
    assert!(html.contains(">Flex items</p>") && html.contains(">Grid items</p>"));
    let moved = page.replace("10px 30px", "12px 30px");
    assert!(
        matches!(fixture(&moved, check, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-offset-y" && d.got == "15")
    );
}

#[test]
fn local_offsets_can_still_depend_on_the_parent_font() {
    let row = r#"<p>Row</p><div id="t" style="position:relative;width:80px">
        <div style="display:inline-block;width:40px;height:50px"></div><div
            style="display:inline-flex;width:40px;height:50px" data-offset-y="0"></div>
        </div>"#;
    admit(row, CHECK);
    admit(&row.replace("50px", "16px"), CHECK);
    let sizes = row
        .replace("80px", "79px")
        .replace("data-offset-y=\"0\"", "data-expected-height=\"50\"");
    admit(&sizes, CHECK);
    // The default line strut sets the ascent beside a short image, and
    // its descent moves the next line even beside a tall inline block.
    for dependent in [
        r#"<p>Row</p><div id="t" style="position:relative"><img width="12" height="1"
            data-offset-y="13"></div>"#
            .to_owned(),
        row.replace("50px", "1px"),
        row.replace("80px", "79px"),
        row.replace("80px", "80px;line-height:160px"),
        row.replace("id=\"t\"", "id=\"t\" data-expected-height=\"54\""),
    ] {
        refuse(&dependent, CHECK, "font");
    }
    let resize =
        "<script>document.body.offsetTop; t.style.width = '79px'; checkLayout('#t')</script>";
    refuse(row, resize, "font");
    admit(row, &resize.replace("79px", "81px"));
}

#[test]
fn a_text_block_cannot_hide_a_position_dependency() {
    let page = r#"<p>Introduction</p>
        <div id="t" style="position:relative;display:grid;height:60px">
          <div data-offset-y="0"></div>
        </div>"#;
    admit(page, CHECK);
    for dependent in [
        page.replace("position:relative", "position:static"),
        page.replace("data-offset-y", "data-total-y"),
        page.replace("data-offset-y", "data-expected-client-height"),
        page.replace("<div data-", "<div style='position:sticky;top:100px' data-"),
        page.replace("<p>", "<p style='float:left'>"),
        page.replace(
            "</p>",
            "</p><div style='float:right;width:30px;height:40px'></div>",
        ),
        page.replace("Introduction", "<span>Introduction</span>"),
        format!("<body style='width:max-content'>{page}"),
        format!("<style>p::before {{content:''; display:block}}</style>{page}"),
    ] {
        refuse(&dependent, CHECK, "font");
    }
}

#[test]
fn a_column_resize_keeps_floats_in_their_own_formatting_context() {
    let page = r#"<p>Two floats</p><div id="t" style="width:500px">
        <div id="column" style="display:flex;flex-direction:column;width:70px;position:relative"
            data-expected-height="100">
          <div>
            <div style="float:left;width:50px;height:100px"></div>
            <div style="float:left;width:50px;height:100px" data-offset-x="50" data-offset-y="0"></div>
          </div>
        </div>
    </div>"#;
    let resize = r#"<script>document.body.offsetTop;
        document.getElementById('column').style.width = '100px'; checkLayout('#t')</script>"#;
    admit(page, resize);
    let narrow = resize.replace("100px", "99px");
    assert!(
        matches!(fixture(page, &narrow, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-height" && d.got == "200")
    );
    for display in [
        "grid",
        "flow-root",
        "block;overflow:hidden",
        "block;align-content:start",
    ] {
        admit(
            &page.replace("display:flex", &format!("display:{display}")),
            resize,
        );
    }
    for display in ["block", "block;overflow:clip"] {
        refuse(
            &page.replace("display:flex", &format!("display:{display}")),
            resize,
            "font",
        );
    }
}

#[test]
fn intrinsic_column_wrapping_uses_the_contained_floats() {
    let page = r#"<p>Wrapped columns</p>
      <div id="t" style="display:flex;flex-flow:column wrap;position:relative;width:max-content;height:100px"
        data-expected-width="100">
        <div style="width:10%;aspect-ratio:1/5;min-height:0;flex:none" data-expected-height="50">
          <div style="float:left;width:10px;height:200px"></div>
          <div style="float:left;width:10px;height:200px" data-offset-y="200"></div>
        </div>
        <div style="width:80px;flex:0 0 1px;min-height:0" data-offset-x="0"></div>
      </div>"#;
    admit(page, CHECK);
    let shorter = page.replace("1/5", "1/4");
    assert!(
        matches!(fixture(&shorter, CHECK, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "80")
    );
}

#[test]
fn nested_text_blocks_can_move_a_grid_but_cannot_size_its_tracks() {
    let page = format!(
        r#"{AHEM}<body style="margin:0"><p>Overview</p>
        <div><p>Column</p>
          <div id="t" style="display:grid;position:relative;width:300px;height:80px;
              grid-template: minmax(min-content,max-content) / minmax(min-content,max-content);
              font:10px/1 Ahem">
            <div style="writing-mode:vertical-rl" data-offset-x="0" data-offset-y="0"
                data-expected-width="20" data-expected-height="80">X X X X X X</div>
          </div>
        </div>"#
    );
    admit(&page, READY);
    let wider = page.replace("height:80px", "height:120px");
    assert!(
        matches!(fixture(&wider, READY, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "10")
    );
    for dependent in [
        page.replace("<div><p>", "<div data-expected-height='120'><p>"),
        page.replace("<div><p>", "<div style='width:min-content'><p>"),
        page.replace("<div><p>", "<div style='display:flex'><p>"),
        page.replace("<div><p>", "<div style='position:relative'><p>")
            .replace("display:grid;position:relative", "display:grid"),
        page.replace("<div><p>", "<div style='margin-trim:block'><p>"),
    ] {
        refuse(&dependent, READY, "font");
    }
}

#[test]
fn relayout_rechecks_the_width_of_the_text_containing_block() {
    let page = r#"<body style="margin:0"><p>Widths</p>
        <div style="display:grid;width:25%" data-expected-width="200"></div>
        <br><div id="t" style="display:grid;width:50%" data-expected-width="400"></div>"#;
    let change = r#"<script>document.body.offsetTop;
        document.body.style.width = '75%'; document.body.offsetTop;
        document.body.style.width = '100%'; checkLayout('body > div')</script>"#;
    admit(page, change);
    assert!(
        matches!(fixture(page, &change.replace("100%", "50%"), crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "100")
    );
    for width in ["min-content", "max-content", "fit-content"] {
        refuse(page, &change.replace("75%", width), "font");
    }
}

#[test]
fn fixed_grid_tracks_keep_their_size_when_text_moves_the_static_position() {
    let page = r#"<p>Grid size</p>
        <div id="t" style="position:absolute;display:grid;grid-template-columns:32px 10px;
            column-gap:6px;grid-template-rows:20px;padding:2px 3px;border:1px solid"
            data-expected-width="56" data-expected-height="26"></div>"#;
    admit(page, CHECK);
    let vertical = page.replace("display:grid", "display:grid;writing-mode:vertical-rl");
    assert!(
        matches!(fixture(&vertical, CHECK, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "28")
    );
    admit(&vertical.replace("56", "28").replace("26", "54"), CHECK);
    admit(
        &page
            .replace("grid-template-rows:20px;", "")
            .replace("26", "6"),
        CHECK,
    );
    admit(
        &page
            .replace("grid-template-columns:32px 10px;", "")
            .replace("56", "8"),
        CHECK,
    );
    for dependent in [
        page.replace("data-expected-height", "data-offset-y"),
        page.replace("32px 10px", "repeat(auto-fill,10px)"),
        page.replace("32px 10px", "30% 10px"),
        page.replace("32px 10px", "1fr"),
        page.replace("absolute", "fixed"),
        page.replace("absolute", "absolute;max-height:stretch"),
        page.replace("absolute", "absolute;top:0;bottom:0"),
        page.replace("absolute", "absolute;align-self:stretch"),
        page.replace("</div>", "<div></div></div>"),
    ] {
        refuse(&dependent, CHECK, "font");
    }
}

#[test]
fn a_paragraph_before_an_inline_block_does_not_set_its_intrinsic_width() {
    let page = r#"<p>Intrinsic width</p>
        <div id="t" style="display:inline-block" data-expected-width="200">
          <img width="50" height="30" style="min-width:200px;max-width:100px"
            data-expected-width="200" data-expected-height="30">
        </div>"#;
    for display in ["inline-block", "inline-grid", "inline-flex"] {
        admit(&page.replace("inline-block", display), CHECK);
    }
    let smaller = page.replace("min-width:200px", "min-width:60px");
    assert!(
        matches!(fixture(&smaller, CHECK, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "60")
    );
    for dependent in [
        page.replace("id=\"t\"", "id=\"t\" data-offset-y=\"0\""),
        page.replace("id=\"t\"", "id=\"t\" data-expected-height=\"34\""),
        page.replace(
            "id=\"t\"",
            "id=\"t\" data-expected-bounding-client-rect-height=\"34\"",
        ),
        page.replace("min-width:200px", "height:50%;min-width:200px"),
        page.replace("data-expected-height", "data-total-y"),
        page.replace("<img", "unknown<img"),
        format!("<body data-expected-height='60'>{page}"),
        format!("<body style='width:fit-content'>{page}"),
    ] {
        refuse(&dependent, CHECK, "font");
    }
}

#[test]
fn seeded_normal_flow_sibling_sizes_do_not_need_the_preceding_line_metrics() {
    let page = r#"<p>Leading text</p><div id="t" style="width:80px"><div style="padding-top:25%" data-expected-height="20"></div></div>"#;
    admit(page, CHECK);
    let resize = r#"<script>document.body.offsetTop; document.getElementById('t').style.width = '120px'; checkLayout('#t');</script>"#;
    let changed = fixture(page, resize, crate::seeds::HARNESS);
    assert!(matches!(changed.outcome, Outcome::Differs(d) if d.got == "30"));
    assert!(changed.html.unwrap().contains(">Leading text</p>"));
    admit(&page.replace("\"20\"", "\"30\""), resize);

    // A float also has an independent size. Its position still depends on the text.
    let floated = page.replace("width:80px", "float:left;width:80px");
    admit(&floated, CHECK);
    for unsafe_page in [
        page.replace("<p>", "<pre>").replace("</p>", "</pre>"),
        page.replace("<p>", "<p data-expected-height=\"12\">"),
        page.replace("<p>", "<p dir=\"rtl\">"),
        format!(r#"<body data-expected-height="40">{page}"#),
        format!("<style>body {{ width: max-content }}</style>{page}"),
        format!("<style>p {{ float: left }}</style>{page}"),
        format!("<style>body::before {{ content:''; display:block }}</style>{page}"),
        page.replace("Leading text", "<span>Leading text</span>"),
        page.replace("</p>", "</p>more text"),
        page.replace("</p>", "</p><span></span>"),
        floated.replace("data-expected-height", "data-offset-y"),
        format!("{floated}<div></div>"),
        page.replace("width:80px", "position:absolute;width:80px"),
        page.replace("data-expected-height", "data-offset-y"),
        page.replace("data-expected-height", "data-expected-client-height"),
    ] {
        refuse(&unsafe_page, CHECK, "font");
    }
    admit(
        page,
        "<script>document.body.style.width = '120px'; checkLayout('#t');</script>",
    );
    for change in [
        "document.getElementById('t').setAttribute('data-total-y','20')",
        "document.getElementById('t').style.position = 'absolute'",
        "document.body.style.width = 'max-content'",
    ] {
        let script = format!("<script>{change}; checkLayout('#t');</script>");
        refuse(page, &script, "font");
    }
}

#[test]
fn seeded_block_margin_trim_follows_adjoining_edges() {
    let page = r#"<div id="t" style="margin-trim:block; border:1px solid; position:relative"
        data-expected-height="39">
      <div style="margin-block:19px 7px; height:10px" data-offset-y="0"></div>
      <div style="margin-block:5px 24px; border:1px solid" data-offset-y="17">
        <div style="height:10px; margin-bottom:8px"></div>
      </div>
      <div style="margin-block:9px -12px; height:0" data-offset-y="37">
        <div style="margin-block:-30px 41px" data-offset-y="37"></div>
      </div>
    </div>"#;
    admit(page, CHECK);
    let untrimmed = fixture(
        &page.replace("margin-trim:block", "margin-trim:none"),
        CHECK,
        crate::seeds::HARNESS,
    );
    assert!(matches!(untrimmed.outcome, Outcome::Differs(_)));
}

#[test]
fn seeded_trim_preserves_computed_margins_across_relayout() {
    let page = r#"<div id="t" style="border:1px solid;margin-trim:block-end" data-expected-height="32">
      <div style="margin-block:20px 8px;height:10px"
           data-expected-margin-top="20" data-expected-margin-bottom="8"></div>
    </div>"#;
    admit(
        page,
        r#"<script>
          checkLayout('#t', false);
          t.style.marginTrim = 'block-start';
          t.setAttribute('data-expected-height', '20');
          checkLayout('#t', false);
          t.style.marginTrim = 'none';
          t.setAttribute('data-expected-height', '40');
          checkLayout('#t');
        </script>"#,
    );
}

#[test]
fn seeded_trim_refuses_unmodelled_edges() {
    refuse(
        r#"<body style="margin-trim:block-start"><br><div id="t" style="height:5px;margin-top:30px" data-expected-margin-top="30"></div>"#,
        CHECK,
        "margin-trim forced break",
    );
    refuse(
        r#"<style>#t::before {content:'';display:block;height:10px;margin-top:20px}</style>
        <div id="t" style="border:1px solid;margin-trim:block-start" data-expected-height="12"></div>"#,
        r#"<script>checkLayout('#t',false); t.style.marginTrim='none'; t.setAttribute('data-expected-height','32'); checkLayout('#t');</script>"#,
        "margin-trim generated box",
    );
    refuse(
        r#"<div id="t" style="margin-trim:block" data-expected-height="0"><div style="height:20%"></div></div>"#,
        CHECK,
        "margin-trim requires layout",
    );
}

#[test]
fn seeded_stretch_fallbacks_follow_the_size_cascade() {
    let page = |style: &str| {
        format!(
            r#"<div style="display:flex;align-items:start"><div id="t" style="{style}" data-expected-height="60"></div><div style="height:60px"></div></div>"#
        )
    };
    admit(
        &page("height:-moz-available!important;height:-webkit-fill-available;height:stretch"),
        CHECK,
    );
    admit(&page("block-size:-webkit-fill-available"), CHECK);
    admit(
        r#"<div style="height:90px"><div id="t" style="height:60px;height:-moz-available!important" data-expected-height="60"></div></div>"#,
        CHECK,
    );
    refuse(
        &page("height:60px"),
        r#"<script>document.body.offsetTop; document.getElementById('t').style.height = '-moz-available'; checkLayout('#t');</script>"#,
        "value height",
    );
    refuse(&page("height:-unknown-available"), CHECK, "value height");
    refuse(
        &page("flex-basis:-webkit-fill-available"),
        CHECK,
        "value flex-basis",
    );
}

#[test]
fn seeded_replaced_client_sizes_between_anonymous_blocks() {
    let page = r#"Before<div style="width:240px" data-expected-client-width="240"><svg id="t" viewBox="0 0 4 1" data-expected-client-width="240" data-expected-client-height="60"></svg></div>After"#;
    admit(page, CHECK);
    for changed in [
        page.replace("id=\"t\"", "id=\"t\" data-offset-y=\"8\""),
        page.replace("div style", "div data-expected-client-height=\"60\" style"),
        page.replace("width:240px", "float:left;width:240px"),
        page.replace("width:240px", "display:inline-block;width:240px"),
        page.replace("width:240px", "position:relative;width:240px"),
        page.replace("width:240px", "height:70px;overflow:auto;width:240px"),
        page.replace("<svg", "Text<svg"),
        format!("<body style='width:340px'>{page}"),
        format!("<body data-expected-client-height='60'>{page}"),
    ] {
        refuse(&changed, CHECK, "font");
    }
}

#[test]
fn seeded_svg_dimensions_precede_viewbox_ratio() {
    for style in ["width:max-content", "height:auto"] {
        admit(
            &format!(
                r#"<div style="width:max-content"><svg id="t" width="60" height="30" viewBox="0 0 4 1" style="display:block;{style}" data-expected-client-width="60" data-expected-client-height="30"></svg></div>"#
            ),
            CHECK,
        );
    }
    admit(
        r#"<div><svg id="t" height="30" viewBox="0 0 4 1" style="display:block;width:max-content" data-expected-client-width="120" data-expected-client-height="30"></svg></div>"#,
        CHECK,
    );
}

#[test]
fn seeded_svg_flex_base_uses_the_inner_offer() {
    for (style, width, height) in [
        ("flex:none", 224, 59),
        ("flex:0 1 auto", 144, 39),
        ("flex:0 1 auto;overflow:visible", 224, 59),
    ] {
        admit(
            &format!(
                r#"<div style="width:240px;display:flex;align-items:flex-start"><svg id="t" viewBox="0 0 4 1" style="margin:5px;border:3px solid;padding:2px;{style}" data-expected-client-width="{width}" data-expected-client-height="{height}"></svg><div style="flex:none;width:80px"></div></div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn seeded_inline_replaced_offer_excludes_margins() {
    admit(
        r#"<div style="width:240px;line-height:0"><svg id="t" viewBox="0 0 4 1" style="margin:5px;border:3px solid;padding:2px" data-expected-client-width="224" data-expected-client-height="59"></svg></div>"#,
        CHECK,
    );
}

#[test]
fn seeded_ratio_only_svg_contribution_and_used_size() {
    for keyword in ["min-content", "max-content", "fit-content"] {
        let page = |style: &str, width: i32| {
            format!(
                r#"<div style="width:240px;line-height:0"><svg id="t" viewBox="0 0 4 1" style="{style}" data-expected-client-width="{width}" data-expected-client-height="{}"></svg></div>"#,
                width / 4
            )
        };
        admit(&page(&format!("width:{keyword}"), 240), CHECK);
        admit(&page(&format!("height:{keyword}"), 240), CHECK);
        admit(
            &page(&format!("height:80px;max-height:{keyword}"), 240),
            CHECK,
        );
        admit(
            &page(
                &format!("height:20px;min-height:{keyword};max-width:100px"),
                100,
            ),
            CHECK,
        );
        admit(
            &page(&format!("width:400px;max-width:{keyword}"), 400),
            CHECK,
        );
        admit(
            &page(&format!("width:400px;height:30px;max-width:{keyword}"), 120),
            CHECK,
        );
    }
    admit(
        r#"<div style="width:max-content;line-height:0"><svg id="t" viewBox="0 0 4 1" data-expected-client-width="0" data-expected-client-height="0"></svg></div>"#,
        CHECK,
    );
}

#[test]
fn seeded_flex_width_updates_inside_an_unchanged_parent() {
    let page = r#"<div id="t" style="display:flex;width:max-content" data-expected-width="30">
        <div id="child" style="width:10px" data-expected-width="25"></div>
        <div style="width:5px"></div></div>"#;
    let script = r#"<script>
        child.style.width = "15px";
        child.offsetWidth;
        child.style.width = "25px";
        checkLayout('#t');
    </script>"#;
    admit(page, script);
}

#[test]
fn seeded_flex_intrinsic_widths_follow_grouped_size_changes() {
    let page = r#"<style>.box { display:flex; width:300px }</style>
        <div class="box" data-expected-width="60"><div style="width:60px"></div></div>
        <div class="box" data-expected-width="90"><div style="width:90px"></div></div>"#;
    let script = r#"<script>
        document.body.offsetHeight;
        for (const box of document.querySelectorAll(".box"))
            box.style.width = "max-content";
        checkLayout(".box");
    </script>"#;
    admit(page, script);
    for invalid in [
        script.replace("box.style", "other.style"),
        script.replace("document.body", "missing"),
        script.replace(".box", "[style]"),
        script.replace("width =", "padding ="),
        script.replace("max-content", "invalid"),
        script.replace("box", "document"),
        script.replace("box", "while"),
        script.replace("checkLayout", "box.style.height = '1px'; checkLayout"),
        script.replace("checkLayout", "for (;;) {} checkLayout"),
        script.replace("checkLayout(\".box\")", "checkLayout(\".other\")"),
    ] {
        refuse(page, &invalid, "script");
    }
    refuse(
        &format!("<style>[style] {{ height:10px }}</style>{page}"),
        script,
        "script",
    );
    refuse(
        &page.replace("class=", r#"style="width:5px!important" class="#),
        script,
        "script",
    );
}

#[test]
fn seeded_flex_line_sizes_follow_each_forced_layout_in_a_group() {
    let page = r#"<div class="box" style="display:flex;width:max-content" data-expected-width="30">
        <div style="width:10px"></div><div style="width:5px"></div></div>"#;
    let script = r#"<script>
        for (const box of document.querySelectorAll(".box")) {
            box.offsetWidth;
            box.firstElementChild.style.width = "15px";
            box.offsetWidth;
            box.firstElementChild.style.width = "25px";
        }
        checkLayout(".box");
    </script>"#;
    admit(page, script);
    refuse(r#"<div class="box"></div>"#, script, "script");
    refuse(
        page,
        &script.replace("box.offsetWidth;", "box.remove();"),
        "script",
    );
}

#[test]
fn seeded_flex_size_loop_keeps_document_order_and_bounds_work() {
    use crate::{
        document::Document,
        mutations::{ElementRef, ScriptAction},
        seeds::{fixture_files, HARNESS},
    };
    let item = |id| format!(r#"<div class="box"> <div id="{id}"></div></div>"#);
    let page = item("b") + &item("a");
    let script = r#"<script>
        for (const box of document.querySelectorAll(".box")) {
            box.offsetWidth;
            box.firstElementChild.style.height = "101px";
            box.offsetWidth;
            box.firstElementChild.style.height = "100px";
        }
        checkLayout(".box");
    </script>"#;
    let source = format!("<!doctype html>{HARNESS}{page}{script}");
    let html = scraper::Html::parse_document(&source);
    let doc = Document::parse(&html, &source, "seed.html", &fixture_files()).unwrap();
    let (check, changes) = doc.actions.split_last().unwrap();
    assert!(matches!(check, ScriptAction::Check { done: true, .. }));
    assert_eq!(changes.len(), 8);
    for (pair, (id, size)) in changes.chunks_exact(2).zip([
        ("b", "101px"),
        ("b", "100px"),
        ("a", "101px"),
        ("a", "100px"),
    ]) {
        let [ScriptAction::ForceLayout, ScriptAction::SetStyle {
            target: ElementRef::Index(idx),
            prop,
            value,
        }] = pair
        else {
            panic!("each size change follows a layout read")
        };
        assert_eq!(doc.elements[*idx].attrs["id"], id);
        assert_eq!((prop.as_str(), value.as_str()), ("height", size));
    }
    refuse(
        &r#"<div class="box"><div></div></div>"#.repeat(64),
        script,
        "script",
    );
}
