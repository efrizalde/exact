use super::*;

#[test]
fn sideways_lines_size_the_shared_column_from_the_alphabetic_baseline() {
    for mode in ["vertical-lr", "vertical-rl"] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;display:grid;height:120px;
            justify-items:baseline;align-items:baseline;place-content:start;
            text-orientation:sideways;width:max-content" data-expected-width="40">
            <div style="writing-mode:{mode};font:20px/1 Ahem" data-offset-x="4">X</div>
            <div style="writing-mode:{mode};font:40px/1 Ahem" data-offset-x="0">X</div></div>"#
        );
        admit(&page, READY);
        let central = page.replace("sideways", "mixed");
        let run = fixture(&central, READY, crate::seeds::HARNESS);
        assert!(matches!(run.outcome, Outcome::Differs(d)
            if d.attribute == "data-offset-x" && d.got == "10"));
        refuse(
            &page.replace("sideways", "upright"),
            READY,
            "value text-orientation",
        );
        refuse(&page, CHECK, "font");
    }
}

#[test]
fn anonymous_items_supply_the_sideways_baseline_in_grid_and_flex() {
    for display in ["grid", "flex"] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;display:{display};writing-mode:vertical-lr;
            text-orientation:sideways;align-items:baseline;place-content:start;
            grid-auto-flow:column;width:120px;height:100px;font:40px/1 Ahem">A<div
            style="font:20px/1 Ahem" data-offset-x="4">B</div></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn sideways_alignment_rounds_the_face_before_adding_leading() {
    for (mode, a, b) in [("vertical-lr", 1, 0), ("vertical-rl", 101, 100)] {
        for display in ["grid", "flex"] {
            let page = format!(
                r#"{AHEM}<div id="t" style="position:relative;display:{display};writing-mode:{mode};
                text-orientation:sideways;align-items:baseline;place-content:start;
                grid-auto-flow:column;width:120px;height:100px">
                <div style="font:17px/19px Ahem" data-offset-x="{a}">A</div>
                <div style="font:18px/20px Ahem" data-offset-x="{b}">B</div></div>"#
            );
            admit(&page, READY);
        }
    }
}

#[test]
fn a_sideways_line_includes_the_inline_containers_outer_size() {
    for display in ["inline-block", "inline-flex", "inline-grid"] {
        for size in [
            "height:13px",
            "height:6px;min-height:13px",
            "height:20px;max-height:8px;margin-bottom:5px",
        ] {
            let page = format!(
                r#"{AHEM}<div id="t" style="display:grid;position:relative;writing-mode:vertical-rl;
                text-orientation:sideways;align-items:baseline;place-content:start;
                grid-auto-flow:column;width:220px;height:max-content" data-expected-height="100">
                <div style="font:17px/19px Ahem" data-expected-width="28" data-offset-x="185">A<span
                    style="display:{display};width:24px;{size}" data-offset-y="17"></span></div>
                <div style="font:35px/41px Ahem" data-offset-y="30">AB</div></div>"#
            );
            admit(&page, READY);
        }
    }
}

#[test]
fn a_sideways_grid_synthesizes_the_perpendicular_baseline_at_the_bottom() {
    for mode in ["vertical-lr", "vertical-rl"] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;display:grid;width:120px;
            writing-mode:{mode};justify-items:baseline;align-items:baseline;place-content:start;
            text-orientation:sideways;height:max-content" data-expected-height="44">
            <div style="writing-mode:horizontal-tb;font:20px/1 Ahem" data-offset-y="24">X</div>
            <div style="font:40px/1 Ahem" data-offset-y="0">X</div></div>"#
        );
        admit(&page, READY);
        let central = page.replace("sideways", "mixed");
        let run = fixture(&central, READY, crate::seeds::HARNESS);
        assert!(matches!(run.outcome, Outcome::Differs(d)
            if d.attribute == "data-expected-height" && d.got == "40"));
    }
}

#[test]
fn sideways_baselines_share_only_the_matching_edge_of_a_grid_line() {
    for (rows, offsets) in [
        (["1", "1", "2", "2"], [34, 30, 73, 67]),
        (["1 / 3", "2", "1 / 3", "1"], [101, 97, 6, 0]),
    ] {
        let mut page = format!(
            r#"{AHEM}<div id="t" style="position:relative;display:grid;writing-mode:vertical-lr;
            text-orientation:sideways;width:190px;height:190px;gap:7px;place-content:start;
            grid-template-rows:60px 60px;grid-template-columns:repeat(4,40px)">"#
        );
        for (i, font) in [10, 30, 10, 40].into_iter().enumerate() {
            let align = if i < 2 { "last baseline" } else { "baseline" };
            page.push_str(&format!(
                r#"<div data-offset-x="{}" style="grid-row:{};grid-column:{};
                align-self:{align};font:{font}px/1 Ahem">X</div>"#,
                offsets[i],
                rows[i],
                i + 1
            ));
        }
        page.push_str("</div>");
        admit(&page, READY);
    }
}

#[test]
fn changing_the_inherited_orientation_realigns_the_column() {
    let page = format!(
        r#"{AHEM}<div id="t" style="position:relative;display:grid;justify-items:baseline;
        grid-template-rows:50px 50px;width:max-content" data-expected-width="40">
        <div id="small" style="writing-mode:vertical-lr;font:20px/1 Ahem" data-offset-x="10">X</div>
        <div style="writing-mode:vertical-lr;font:40px/1 Ahem" data-offset-x="0">X</div></div>"#
    );
    let script = r#"<script>setup({explicit_done:true});
        document.fonts.ready.then(() => {
            checkLayout('#t', false);
            t.style.textOrientation = 'sideways';
            small.setAttribute('data-offset-x', '4');
            checkLayout('#t', true);
        });</script>"#;
    let run = fixture(&page, script, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.expectations), (2, 6));
}

#[test]
fn fieldsets_align_the_content_lines_even_when_the_legend_comes_last() {
    for layout in ["flex", "grid;grid-auto-flow:column;width:min-content"] {
        for (mode, axis, first, last, start, legend) in [
            ("horizontal-tb", "y", 20, 40, 30, 0),
            ("vertical-rl", "x", 35, 15, 40, 70),
            ("vertical-lr", "x", 25, 45, 30, 0),
        ] {
            for (edge, offset) in [("first", first), ("last", last)] {
                let page = format!(
                    r#"<style>
                    #t {{ display:{layout};writing-mode:{mode};align-items:{edge} baseline;
                          position:relative;line-height:0 }}
                    fieldset {{ margin:0;padding:10px;border:10px solid;font-size:20px }}
                    span {{ display:inline-block;width:1em;height:1em }}
                    </style><div id="t">
                    <div style="font-size:30px" data-offset-{axis}="{offset}"><span></span></div>
                    <fieldset data-offset-{axis}="0">
                        <span data-offset-{axis}="{start}"></span><br><span></span>
                        <legend data-offset-{axis}="{legend}"><span></span></legend>
                    </fieldset></div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn a_short_legend_is_centered_in_the_border_without_adding_a_line() {
    let page = r#"<style>
        #t {display:flex;align-items:baseline;position:relative;line-height:0}
        fieldset {margin:0;padding:4px;border:24px solid;font-size:20px}
        span {display:inline-block;width:1em;height:1em}
        </style><div id="t">
        <div style="font-size:30px" data-offset-y="18"><span></span></div>
        <fieldset data-expected-width="76" data-expected-height="96">
            <legend style="font-size:12px" data-expected-width="16" data-offset-y="6"><span></span></legend>
            <span data-offset-y="28"></span><br><span data-offset-y="48"></span>
        </fieldset></div>"#;
    admit(page, CHECK);
    let wrong = page.replace("data-offset-y=\"18\"", "data-offset-y=\"6\"");
    assert!(matches!(
        fixture(&wrong, CHECK, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-offset-y" && d.got == "18"
    ));
}

#[test]
fn stretched_fieldsets_reserve_the_legend_before_sizing_the_content() {
    for layout in ["flex", "grid"] {
        for (mode, size, axis, room, outer, offset, inner) in [
            ("horizontal-tb", "height", "y", 10, 50, 0, 16),
            ("horizontal-tb", "height", "y", 82, 82, 0, 32),
            ("vertical-rl", "width", "x", 10, 50, -40, 16),
            ("vertical-rl", "width", "x", 82, 82, 0, 32),
        ] {
            let page = format!(
                r#"<style>
                #t {{position:relative;display:{layout};line-height:0;align-items:stretch;
                     writing-mode:{mode};inline-size:200px;block-size:{room}px;grid-template-rows:{room}px}}
                fieldset {{font-size:16px;margin:0;padding:5px;border:8px solid}}
                legend {{font-size:32px}}
                span {{display:inline-block;width:1em;height:1em}}
                fieldset > span {{min-block-size:100%}}
                </style><div id="t">
                <fieldset data-expected-{size}="{outer}" data-offset-{axis}="{offset}">
                    <legend><span></span></legend><span data-expected-{size}="{inner}"></span>
                </fieldset></div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn fieldset_intrinsic_size_compares_the_padded_legend_with_the_content() {
    for layout in ["flex", "grid;justify-items:start"] {
        for (mode, axis) in [("horizontal-tb", "width"), ("vertical-rl", "height")] {
            for (padding, line, expected) in [
                ("10%", 20, 66),
                ("10%", 80, 90),
                ("calc(10% + 4px)", 20, 74),
                ("calc(10% + 4px)", 80, 98),
            ] {
                let page = format!(
                    r#"<style>
                    #t {{display:{layout};writing-mode:{mode};inline-size:200px;line-height:0}}
                    fieldset {{font-size:16px;margin:0;padding-inline:{padding};border:5px solid}}
                    legend {{padding:0}}
                    span {{display:inline-block;inline-size:16px;block-size:20px}}
                    fieldset > span {{inline-size:{line}px}}
                    </style><div id="t"><fieldset data-expected-{axis}="{expected}">
                    <legend><span></span></legend><span></span></fieldset></div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn a_legend_keeps_its_selector_position_and_logical_padding() {
    let page = r#"<style>
        #t {display:flex;align-items:baseline;position:relative;line-height:0;writing-mode:vertical-rl}
        fieldset {font-size:20px}
        legend:first-child {padding-inline:9px}
        span {display:inline-block;width:1em;height:1em}
        </style><div id="t">
        <div style="font-size:30px"><span></span></div>
        <fieldset data-expected-width="82" data-offset-y="32">CHILDREN</fieldset></div>"#;
    let lines = "<span></span><br><span></span>";
    for (first, height, padding) in [(true, 38, 9), (false, 24, 2)] {
        let legend = format!(
            r#"<legend data-expected-height="{height}" data-offset-x="62" data-offset-y="49"
                data-expected-padding-top="{padding}"><span></span></legend>"#
        );
        let children = if first {
            format!("{legend}{lines}")
        } else {
            format!("{lines}{legend}")
        };
        admit(&page.replace("CHILDREN", &children), CHECK);
    }
}

#[test]
fn rendered_legend_alignment_uses_its_text_alignment() {
    for (align, x) in [("start", 50), ("center", 60), ("right", 70), ("end", 50)] {
        let page = format!(
            r#"<style>
            #t {{display:flex;align-items:baseline;position:relative;line-height:0}}
            fieldset {{margin:0;padding:10px;border:10px solid;font-size:44px;text-align:{align}}}
            span {{display:inline-block;width:1em;height:1em}}
            </style><div id="t">
            <div style="font-size:30px"><span></span></div>
            <fieldset><legend data-offset-x="{x}" style="font-size:20px;justify-self:end">
                <span></span></legend><span></span></fieldset></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_legend_wider_than_the_fieldset_content_keeps_its_inline_start_edge() {
    for (direction, align, x) in [
        ("ltr", "center", 0),
        ("ltr", "right", 0),
        ("rtl", "center", -24),
        ("rtl", "left", -24),
    ] {
        let page = format!(
            r#"<style>
            #t {{display:flex;position:relative;width:40px;direction:{direction};
                 align-items:baseline;line-height:0}}
            fieldset {{margin:0;padding:0;border:0;min-inline-size:0;flex:auto}}
            legend {{font-size:60px;text-align:{align}}}
            span {{display:inline-block;width:1em;height:1em}}
            </style><div id="t"><fieldset data-expected-width="40">
            <legend data-expected-width="64" data-offset-x="{x}"><span></span></legend>
            <span data-offset-y="60"></span></fieldset></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn fieldset_admission_requires_a_single_in_flow_legend_and_independent_lines() {
    let page = r#"<style>
        #t {display:flex;align-items:baseline;line-height:0}
        fieldset {font-size:20px}
        span {display:inline-block;width:1em;height:1em}
        </style><div id="t"><fieldset data-expected-width="58">
        <legend><span></span></legend><span></span></fieldset></div>"#;
    admit(page, CHECK);
    admit(
        &page.replace("<style>", "<style>html {font-size:1px}"),
        CHECK,
    );
    refuse(
        r#"<div id="t" style="display:flex" data-expected-height="20">
        <fieldset style="display:table"></fieldset></div>"#,
        CHECK,
        "fieldset box",
    );
    for (from, to, reason) in [
        (
            "<fieldset ",
            "<fieldset style='width:min-content' ",
            "fieldset context",
        ),
        ("<legend><span></span></legend>", "", "fieldset legend"),
        ("<legend>", "<legend></legend><legend>", "multiple legends"),
        ("<legend>", "<legend style='float:left'>", "fieldset box"),
        (
            "<legend>",
            "<legend style='position:absolute'>",
            "fieldset box",
        ),
        (
            "<legend>",
            "<legend style='font-size:1px'>",
            "rendered legend",
        ),
        ("<legend>", "<legend style='margin:2px'>", "rendered legend"),
        ("</legend>", "</legend>text", "fieldset content"),
        (
            "</legend><span>",
            "</legend><span style='vertical-align:top'>",
            "fieldset content",
        ),
        (
            "<legend><span>",
            "<legend><span style='vertical-align:bottom'>",
            "rendered legend",
        ),
        ("</legend>", "<br></legend>", "rendered legend"),
    ] {
        refuse(&page.replace(from, to), CHECK, reason);
    }
    refuse(
        page,
        r#"<script>document.body.offsetTop;
        document.getElementById('t').style.display='grid';checkLayout('#t');</script>"#,
        "fieldset context",
    );
}

#[test]
fn seeded_revealed_atomic_lines_keep_the_forced_break() {
    let page = r#"<style>
        #t {display:none;position:relative;font-size:20px;line-height:0}
        span {display:inline-block;width:20px;height:20px}
        </style><div id="t" data-expected-height="40">
        <span data-offset-y="0"></span><br><span data-offset-y="20"></span>
        </div>"#;
    let script = r#"<script>document.body.offsetTop;
        document.getElementById('t').style.display = 'block';
        checkLayout('#t');</script>"#;
    admit(page, script);
}

#[test]
fn scripted_display_changes_require_stable_text_owners_and_child_order() {
    for (from, to) in [("block", "flex"), ("flex", "block")] {
        let page = format!(
            r#"{AHEM}<div id="t" style="display:{from};font:20px/1 Ahem" data-expected-height="20">X</div>"#
        );
        let script = format!(
            r#"<script>document.fonts.ready.then(() => {{
            document.body.offsetTop;
            document.getElementById('t').style.display = '{to}';
            checkLayout('#t');
        }});</script>"#
        );
        admit(&page.replace(from, to), READY);
        refuse(&page, &script, "script dynamic structure");
    }
    let page = r#"<style>
        #t {position:relative}
        #s {display:none;font-size:20px;line-height:0}
        span {display:inline-block;width:20px;height:20px}
        </style><div id="t" data-expected-height="50">
        <div style="height:10px"></div>
        <div id="s"><span data-offset-y="10"></span><br><span data-offset-y="30"></span></div>
        </div>"#;
    let script = r#"<script>document.body.offsetTop;
        document.getElementById('s').style.display = 'block';checkLayout('#t');</script>"#;
    admit(&page.replace("display:none", "display:block"), CHECK);
    admit(page, script);
}

#[test]
fn seeded_forced_breaks_between_atomic_inlines_preserve_lines() {
    let page = r#"<style>
        #t {position:relative; font-size:20px; line-height:0}
        span {display:inline-block; width:20px; height:20px}
        </style><div id="t" data-expected-height="40">
        <span data-offset-y="0"></span><br><span data-offset-y="20"></span>
        </div>"#;
    admit(page, CHECK);
    for alignment in ["top", "bottom"] {
        admit(
            &page.replace(
                "width:20px",
                &format!("width:20px;vertical-align:{alignment}"),
            ),
            CHECK,
        );
    }
    for replacement in ["<br><br>", "<br clear=both>", "X<br>"] {
        refuse(&page.replace("<br>", replacement), CHECK, "br context");
    }
    refuse(
        &page.replace("font-size:20px", "font-size:0.5px"),
        CHECK,
        "br context",
    );
    refuse(
        &page.replace("line-height:0", "line-height:1"),
        CHECK,
        "br context",
    );
    refuse(
        &page.replace("height:20px", "height:5px"),
        CHECK,
        "br context",
    );
}

#[test]
fn seeded_horizontal_baseline_groups_use_parallel_lines_or_border_boxes() {
    for (layout, axis, vertical) in [
        ("display:flex", "align-items", false),
        (
            "display:grid;grid-auto-flow:column;grid-template-rows:100px",
            "align-items",
            false,
        ),
        ("display:flex;flex-direction:column", "align-items", true),
        (
            "display:grid;grid-template-columns:100px",
            "justify-items",
            true,
        ),
    ] {
        let (parent, child, synthesized) = if vertical {
            ("vertical-lr", "vertical-lr", 8)
        } else {
            ("horizontal-tb", "vertical-rl", 16)
        };
        for (preference, top, shared) in [("first", 0, 20), ("last", 40, 80)] {
            let other = shared - synthesized;
            let page = format!(
                r#"<style>
                #t {{{layout};{axis}:{preference} baseline;position:relative;writing-mode:{parent};height:100px;width:200px;line-height:0}}
                span {{display:inline-block;width:1em;height:1em}}
                </style><div id="t">
                <div style="writing-mode:horizontal-tb;font-size:20px;padding-bottom:10px;margin-bottom:10px" data-offset-y="{top}"><span></span><br><span></span></div>
                <div style="writing-mode:{child};font-size:16px" data-offset-y="{other}"><span></span><br><span></span></div>
                </div>"#
            );
            admit(&page, CHECK);
            admit(
                &page.replace("position:relative", "position:relative;direction:rtl"),
                CHECK,
            );
        }
    }
}

#[test]
fn seeded_grid_horizontal_baseline_sizes_auto_rows_and_excludes_cycles() {
    for (height, align, second, row, top, other) in [
        ("60px", "first", "first", 100, 40, 0),
        ("auto", "last", "last", 80, 20, 0),
        ("50%", "first", "first", 60, 0, 0),
        ("50%", "last", "last", 60, 0, 30),
        ("200%", "last", "last", 60, 0, 0),
        ("0;min-height:100%", "first", "first", 60, 0, 0),
        ("stretch", "first", "first", 60, 0, 0),
        ("0;min-height:stretch", "first", "first", 60, 0, 0),
        ("100px;max-height:stretch", "first", "first", 100, 0, 0),
        ("100px;max-height:100%", "first", "first", 100, 0, 0),
        ("50%;direction:rtl", "last", "last", 60, 0, 30),
        ("60px", "first", "last", 60, 0, 0),
    ] {
        let page = format!(
            r#"<style>
            #t {{display:grid;position:relative;align-items:{align} baseline;grid-template-columns:150px 150px;line-height:0}}
            span {{display:inline-block;width:1em;height:1em}}
            </style><div id="t" data-expected-height="{row}">
            <div style="font-size:20px;padding-bottom:10px;margin-bottom:10px" data-offset-y="{top}"><span></span><br><span></span></div>
            <div style="writing-mode:vertical-lr;font-size:60px;height:{height};align-self:{second} baseline" data-offset-y="{other}"><span></span><br><span></span></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn synthesized_grid_baselines_depend_on_the_physical_height() {
    for (align, height, row, top) in [
        ("first", "50%", "auto", 0),
        ("first", "0;min-height:50%", "auto", 0),
        ("first", "50%;max-height:50%", "auto", 0),
        ("last", "200%", "auto", 0),
        ("first", "50%", "100px", 50),
    ] {
        let page = format!(
            r#"<div id="t" data-expected-height="100"
            style="display:grid;position:relative;grid-template-columns:150px 150px;grid-template-rows:{row};align-items:{align} baseline">
            <div style="writing-mode:vertical-rl;height:100px"></div>
            <div style="height:{height}" data-offset-y="{top}"></div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn seeded_orthogonal_baselines_preserve_min_content_and_track_limits() {
    for align in ["first baseline", "last baseline"] {
        for (track, height) in [
            ("min-content", 20),
            (
                "max-content",
                if align == "first baseline" { 20 } else { 60 },
            ),
            ("minmax(auto, 20px)", 20),
            ("fit-content(20px)", 20),
            ("minmax(auto, 10px)", 10),
        ] {
            let page = format!(
                r#"{AHEM}<div id="t" data-expected-height="{height}"
                style="display:grid;grid-template-columns:100px;grid-template-rows:{track};align-items:{align};font:20px/1 Ahem">
                <div style="writing-mode:vertical-lr">A B</div></div>"#
            );
            admit(&page, READY);
        }
    }
}

#[test]
fn horizontal_baseline_groups_size_auto_columns_in_vertical_grids() {
    for (align, height, size, first, second) in [
        ("first", "60px", 70, 10, 0),
        ("last", "60px", 70, 0, 10),
        ("first", "50%", 60, 0, 0),
        ("last", "200%", 60, 0, 0),
    ] {
        let page = format!(
            r#"<style>
            #t {{display:grid;position:relative;writing-mode:vertical-lr;grid-template-rows:150px 150px;justify-items:{align} baseline;line-height:0}}
            span {{display:inline-block;width:1em;height:1em}}
            </style><div id="t" data-expected-height="{size}">
            <div style="writing-mode:horizontal-tb;font-size:20px;padding-bottom:10px;margin-bottom:10px" data-offset-y="{first}"><span></span><br><span></span></div>
            <div style="height:{height}" data-offset-y="{second}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn hidden_children_precede_anonymous_text_in_flex() {
    let page = format!(
        r#"{AHEM}<div id="t" style="display:flex;position:relative;font:20px/1 Ahem" data-expected-height="20"><div id="s" style="display:none;width:10px;height:10px" data-offset-x="0"></div>X</div>"#
    );
    let script = r#"<script>document.fonts.ready.then(() => {
        document.body.offsetTop; document.getElementById('s').style.display = 'block';checkLayout('#t');
        });</script>"#;
    admit(&page, script);
}

#[test]
fn text_owner_style_must_match_before_a_scripted_relayout() {
    let page = format!(
        r#"{AHEM}<div id="t" style="display:flex;font:20px/1 Ahem" data-expected-height="20">X<span>Y</span></div>"#
    );
    let script = r#"<script>document.fonts.ready.then(() => {
        document.body.offsetTop; document.getElementById('t').style.display = 'block';checkLayout('#t');
        });</script>"#;
    admit(&page.replace("display:flex", "display:block"), READY);
    refuse(&page, script, "script dynamic structure");
}

#[test]
fn cyclic_baseline_fallback_uses_the_physical_edge() {
    for (align, offset) in [("first", 0), ("last", 50)] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;height:100px;writing-mode:vertical-lr;direction:rtl;
            grid-template-columns:auto;justify-items:{align} baseline">
            <div style="writing-mode:horizontal-tb;height:50%" data-offset-y="{offset}"></div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn flexible_tracks_exclude_cyclic_baselines_at_a_definite_height() {
    for (track, offset) in [("minmax(0px,1fr)", 0), ("100px", 10)] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;height:100px;
            grid-template-columns:100px 100px;grid-template-rows:{track};align-items:baseline">
            <div style="writing-mode:vertical-lr;height:60px"></div>
            <div style="height:50%" data-offset-y="{offset}"></div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn revised_ratio_columns_update_synthesized_baselines() {
    for align in ["first", "last"] {
        for (margin, height, offset) in [("0", 100, 40), ("3px 0 7px", 110, 43)] {
            let page = format!(
                r#"<div id="t" data-expected-height="{height}" style="display:grid;position:relative;
                writing-mode:vertical-lr;grid-template-rows:100px 100px;justify-items:{align} baseline">
                <div style="aspect-ratio:1/1;width:100%;margin:{margin}"></div>
                <div style="height:20px" data-offset-y="{offset}"></div></div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn baseline_shims_preserve_each_intrinsic_contribution() {
    for align in ["first", "last"] {
        for (sibling, column) in [(0, 40), (40, 50), (80, 80)] {
            let page = format!(
                r#"<div id="t" style="display:grid;position:relative;height:160px;writing-mode:vertical-lr;
                justify-items:{align} baseline;grid-template-columns:max-content 1fr;grid-template-rows:100px 100px">
                <div style="display:grid;grid-template-columns:minmax(20px,60px)"></div>
                <div style="grid-column:1;grid-row:2;height:{sibling}px"></div>
                <div style="grid-column:2;grid-row:1;justify-self:start" data-offset-y="{column}"></div></div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn baseline_shims_preserve_authored_and_scroll_minima() {
    for (grid, second) in [
        (
            "grid-template-columns:100px 100px;grid-template-rows:1fr 0px;align-items:first baseline",
            "grid-row:2",
        ),
        (
            "writing-mode:vertical-lr;grid-auto-flow:column;grid-template-rows:100px 100px;
            grid-template-columns:1fr 0px;justify-items:first baseline",
            "grid-column:2;justify-self:start",
        ),
    ] {
        for (rule, expected) in [
            ("min-height:0", 10),
            ("min-height:25px", 25),
            ("overflow:hidden", 10),
            ("height:20px;min-height:0", 60),
            ("height:20px;min-height:min-content", 60),
            ("height:20px;min-height:min-content;overflow:hidden", 60),
            ("height:20px;max-height:max-content", 60),
            ("min-height:min-content", 10),
            ("", 60),
        ] {
            let page = format!(
                r#"{AHEM}<div id="t" style="position:relative;display:grid;height:10px;font:20px/1 Ahem;{grid}">
                <div style="writing-mode:horizontal-tb;min-height:0;line-height:100px">X</div>
                <div style="writing-mode:horizontal-tb;{rule}">X</div>
                <div style="{second}" data-offset-y="{expected}"></div></div>"#
            );
            admit(&page, READY);
        }
    }
}

#[test]
fn specified_grid_minimum_limits_a_baseline_item_in_a_flexible_row() {
    let page = r#"<div id="t" style="display:grid;position:relative;height:100px;
        grid-template-rows:1fr 1fr;align-items:baseline">
        <div style="height:10px;min-height:80px"></div>
        <div data-offset-y="80"></div></div>"#;
    admit(page, CHECK);
}

#[test]
fn ratio_column_baselines_resolve_percentage_margins_only_at_placement() {
    for (margin, column) in [("30%", 160), ("48px", 178)] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;writing-mode:vertical-lr;
            height:300px;grid-template-rows:100px 100px;grid-template-columns:max-content 1fr;justify-items:baseline">
            <div style="width:100px;aspect-ratio:1/1;margin-top:{margin}"></div>
            <div style="grid-row:2;grid-column:1;height:160px"></div>
            <div style="grid-column:2;justify-self:start" data-offset-y="{column}"></div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn baseline_adjusts_the_measured_preference_with_intrinsic_bounds() {
    for minimum in ["auto", "min-content", "max-content"] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;height:10px;
            grid-template-columns:100px 100px;grid-template-rows:1fr 0px;align-items:baseline">
            <div style="height:40px"></div>
            <div style="display:flex;height:20px;min-height:{minimum}"><div style="height:10px"></div></div>
            <div style="grid-row:2" data-offset-y="50"></div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn intrinsic_minima_distinguish_inline_and_block_grid_tracks() {
    for (track, dimension, attr, offset) in
        [("columns", "width", "x", 60), ("rows", "height", "y", 10)]
    {
        for limit in ["min-content", "max-content", "fit-content"] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:grid;width:10px;height:10px;
                grid-template-{track}:1fr 0px">
                <div style="min-{dimension}:{limit}"><div style="width:60px;height:60px"></div></div>
                <div data-offset-{attr}="{offset}"></div></div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_flex_row_exports_the_shared_line_before_the_edge_item() {
    let item = |align, margin| {
        format!(
            r#"<div style="align-self:{align};margin-top:{margin}px;line-height:0;width:20px;flex:none"><span
                style="display:inline-block;width:20px;height:20px"></span><br><span
                style="display:inline-block;width:20px;height:20px"></span></div>"#
        )
    };
    for (first, second, flow, width, offsets) in [
        ("baseline", "start", "row", 80, [10, 10]),
        ("last baseline", "start", "row", 80, [90, 90]),
        ("baseline", "last baseline", "row", 80, [10, 90]),
        ("last baseline", "baseline", "row", 80, [20, 90]),
        (
            "baseline",
            "last baseline",
            "row wrap-reverse",
            80,
            [40, 70],
        ),
        (
            "last baseline",
            "baseline",
            "row wrap-reverse",
            80,
            [30, 70],
        ),
        (
            "baseline",
            "last baseline",
            "row wrap-reverse",
            20,
            [40, 70],
        ),
        ("start", "start", "row-reverse", 80, [20, 30]),
    ] {
        let children = item(first, 0) + &item(second, 10);
        for (outer, y) in ["baseline", "last baseline"].into_iter().zip(offsets) {
            let page = format!(
                r#"<div id="t" style="position:relative;display:flex;align-items:{outer};width:200px">
                    <div style="display:flex;flex-flow:{flow};height:100px;width:{width}px">{children}</div>
                    <div style="height:10px;width:10px" data-offset-y="{y}"></div></div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn alphanumeric_ahem_lines_share_their_first_baseline_with_an_orthogonal_item() {
    let page = format!(
        r#"{AHEM}<div id="t" style="position:relative;display:flex;align-items:baseline;width:min-content">
        <div style="font:30px/1 Ahem" data-offset-y="16" data-expected-width="90" data-expected-height="60">A12<br>2B</div>
        <div style="font:20px/1 Ahem" data-offset-y="24" data-expected-width="40" data-expected-height="40">21<br>B</div>
        <div style="writing-mode:vertical-rl;width:40px;height:40px" data-offset-y="0"></div></div>"#
    );
    admit(&page, READY);
    refuse(&page, CHECK, "font");
    refuse(&page.replace("A12", "A-2"), READY, "br context");
}

#[test]
fn vertical_atomic_inlines_use_the_line_or_the_middle_of_the_margin_box() {
    for (parent, child, text, width, x) in [
        ("vertical-lr", "vertical-lr", "", 20, 4),
        ("vertical-rl", "horizontal-tb", "X", 20, 4),
        ("vertical-lr", "vertical-rl", "X", 20, 4),
        ("vertical-lr", "vertical-lr", "X", 20, 5),
        ("vertical-rl", "vertical-rl", "X", 21, 7),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;writing-mode:{parent};font:20px/1 Ahem;height:150px"
            data-expected-width="{width}">X<span style="display:inline-block;writing-mode:{child};font:10px/1 Ahem;
            width:8px;height:32px;margin-left:2px;margin-right:6px" data-offset-x="{x}">{text}</span>Y</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn vertical_text_rounds_face_metrics_before_splitting_the_leading() {
    for (font, width, x) in [
        ("13px/1", 26, 12),
        ("12.5px/normal", 24, 12),
        ("13.2px/normal", 28, 11),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="display:grid;justify-items:baseline;position:relative;width:200px;height:160px">
            <div style="writing-mode:vertical-lr;font:{font} Ahem" data-expected-width="{width}" data-offset-x="{x}">AA<br>BB</div>
            <div style="writing-mode:vertical-lr;font:36px/1 Ahem" data-offset-x="0">X</div></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn reversing_a_vertical_row_preserves_its_last_baseline_participant() {
    admit(
        r#"<div id="t" style="display:flex;position:relative;writing-mode:vertical-rl;align-items:last baseline">
            <div style="display:flex;flex-direction:row-reverse;width:100px">
                <div style="align-self:start;width:20px;height:20px"></div>
                <div style="align-self:last baseline;width:20px;height:20px"></div>
            </div>
            <div style="width:20px;height:20px" data-offset-x="0"></div></div>"#,
        CHECK,
    );
}

#[test]
fn vertical_text_shares_the_center_of_its_first_or_last_line() {
    for (mode, align, x, other) in [
        ("vertical-lr", "baseline", 10, 35),
        ("vertical-rl", "baseline", 145, 180),
        ("vertical-lr", "last baseline", 145, 180),
        ("vertical-rl", "last baseline", 10, 35),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="display:grid;position:relative;justify-items:{align};width:200px;height:160px">
            <div style="writing-mode:{mode};font:10px/1 Ahem;padding-left:30px;margin-left:10px"
                data-offset-x="{x}" data-expected-width="50">AA<br>BB</div>
            <div style="writing-mode:{mode};font:20px/1 Ahem" data-offset-x="{other}">X</div></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_cyclic_vertical_baseline_falls_back_to_its_sharing_edge() {
    for (align, first, second) in [("baseline", 160, 130), ("last baseline", 10, 0)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;display:grid;justify-items:{align};width:200px;height:160px">
            <div style="writing-mode:vertical-rl;font:10px/1 Ahem;width:40px;margin-left:10px" data-offset-x="{first}">X</div>
            <div style="writing-mode:vertical-rl;width:25%;margin-right:20px" data-offset-x="{second}"></div></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn vertical_offsets_use_fixed_lines_without_measuring_glyphs() {
    for (layout, second) in [
        (
            "display:flex;flex-direction:column;align-items:baseline",
            35,
        ),
        ("display:grid;justify-items:baseline", 35),
        ("display:grid;justify-items:last baseline", 180),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;{layout};width:200px">
            <div style="writing-mode:vertical-lr;font:10px/10px monospace;margin-left:10px;padding-left:30px">One<br>Two</div>
            <div style="writing-mode:vertical-lr;font:20px/20px serif" data-offset-x="{second}">Next</div></div>"#
        );
        admit(&page, CHECK);
        let wrong = page.replace(
            &format!("data-offset-x=\"{second}\""),
            "data-offset-x=\"0\"",
        );
        let result = fixture(&wrong, CHECK, crate::seeds::HARNESS);
        assert!(matches!(result.outcome, Outcome::Differs(_)));
    }
}

#[test]
fn right_to_left_lines_take_one_block_extent_per_word() {
    for (display, first, second) in [("block", 150, 190), ("flex", 135, 180), ("grid", 135, 180)] {
        let (edges, words) = if display == "block" {
            ("", "One<br>Two")
        } else {
            ("border:5px solid;padding:5px;", "<div>One<br>Two</div>")
        };
        let page = format!(
            r#"<div id="t" style="position:relative;display:flex;flex-direction:column;
            align-items:baseline;width:200px;font:10px/10px monospace">
            <div style="writing-mode:vertical-rl;display:{display};{edges}padding-left:30px;margin-left:10px"
                 data-offset-x="{first}">{words}</div>
            <div style="writing-mode:vertical-rl" data-offset-x="{second}">Next</div></div>"#
        );
        admit(&page, CHECK);
        if display != "block" {
            refuse(
                &page.replace("<div>One", "<div style=\"padding:1px\">One"),
                CHECK,
                "font",
            );
            refuse(
                &page.replace("Two</div>", "Two</div><div>A</div>"),
                CHECK,
                "font",
            );
        }
    }
}

#[test]
fn unmeasured_vertical_text_requires_independent_offsets() {
    let page = r#"<div id="t" style="display:flex;flex-direction:column;align-items:baseline;width:200px">
        <div style="writing-mode:vertical-lr;font:10px/10px monospace" data-offset-x="8">One<br>Two</div></div>"#;
    admit(page, CHECK);
    for unsafe_page in [
        page.replace("One", "One more"),
        page.replace("One<br>Two", "One&#x2028;Two"),
        page.replace("10px/10px", "10px/11px"),
        page.replace("10px/10px", "10px/normal"),
        page.replace("monospace", "Ahem"),
        page.replace("monospace", "serif, monospace"),
        page.replace("monospace", "sans-serif"),
        page.replace("monospace", "monospace;font-weight:bold"),
        page.replace("monospace", "monospace;text-orientation:sideways"),
        page.replace("monospace", "monospace;flex-basis:0"),
        page.replace("monospace", "monospace;overflow-wrap:anywhere"),
        page.replace("monospace", "monospace;aspect-ratio:1"),
        page.replace("monospace", "monospace;margin-left:10%"),
        page.replace("monospace", "monospace;position:absolute"),
        page.replace("width:200px", "height:20px;flex-wrap:wrap"),
        page.replace("data-offset-x", "data-offset-y"),
        page.replace("data-offset-x", "data-expected-height"),
        page.replace("data-offset-x", "data-expected-width"),
        page.replace("data-offset-x", "data-expected-scroll-height"),
        page.replace("data-offset-x", "data-total-x"),
        page.replace("id=\"t\"", "id=\"t\" data-offset-x=\"8\""),
        format!("<style>#t::before {{content:'';display:block}}</style>{page}"),
    ] {
        refuse(&unsafe_page, CHECK, "font");
    }
}

#[test]
fn wrapping_columns_size_with_border_boxes_and_place_with_text_baselines() {
    for (parent, item, main, cross, start, end, axis) in [
        (
            "horizontal-tb",
            "vertical-lr",
            "height",
            "width",
            "left",
            "right",
            "x",
        ),
        (
            "vertical-lr",
            "horizontal-tb",
            "width",
            "height",
            "top",
            "bottom",
            "y",
        ),
    ] {
        // The three intrinsic contributions are 20, 50 and 25 px. The
        // padded words need 30 px to share a baseline during placement.
        let page = format!(
            r#"{AHEM}<style>
            #t {{position:relative;display:flex;writing-mode:{parent};flex-flow:column wrap;
                align-items:baseline;{cross}:max-content;{main}:60px;font:10px/1 Ahem;gap:3px}}
            #t > div {{flex:0 0 25px;writing-mode:{item}}}
            </style><div id="t" data-expected-{cross}="101">
            <div style="padding-{start}:10px" data-offset-{axis}="0">X</div>
            <div style="padding-{end}:10px" data-offset-{axis}="10">X</div>
            <div style="margin-{start}:20px" data-offset-{axis}="53">X</div>
            <div style="margin-{end}:20px" data-offset-{axis}="53">X</div>
            <div style="margin-{start}:15px" data-offset-{axis}="101">X</div></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_single_column_can_overflow_its_intrinsic_cross_size_for_baseline_alignment() {
    for mode in ["vertical-lr", "vertical-rl"] {
        for (align, empty, word) in [("baseline", 3, 0), ("last baseline", 0, -3)] {
            let page = format!(
                r#"{AHEM}<div id="t" style="position:relative;display:flex;flex-direction:column;
                    align-items:{align};writing-mode:{mode};font:10px/1 Ahem"
                    data-expected-width="20" data-expected-height="10">
                <div style="display:grid;writing-mode:horizontal-tb;padding:5px" data-offset-y="{empty}"></div>
                <div style="writing-mode:horizontal-tb" data-offset-y="{word}">X</div></div>"#
            );
            admit(&page, READY);
        }
        for (wrap, height) in [("nowrap", 30), ("wrap", 50), ("wrap-reverse", 50)] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:flex;flex-flow:column {wrap};
                    align-items:baseline;writing-mode:{mode}" data-expected-height="{height}">
                <div style="flex:0 0 40px;height:10px;margin-top:20px" data-offset-y="20"></div>
                <div style="flex:0 0 40px;height:10px;margin-bottom:20px" data-offset-y="20"></div></div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn grid_row_baselines_resolve_orthogonal_padding_against_the_column() {
    for (alignment, x) in [("baseline", 180), ("last baseline", 0)] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;grid-template-columns:50px 50px;grid-template-rows:200px;
                 writing-mode:vertical-rl;align-items:{alignment};width:200px;height:100px">
                <div style="writing-mode:horizontal-tb;height:25px;padding:10%"
                     data-expected-width="20" data-expected-height="35" data-offset-x="{x}">
                    <div style="width:10px;height:10px" data-offset-x="{}" data-offset-y="5"></div>
                </div>
                <div style="width:20px;height:20px" data-offset-x="{x}" data-offset-y="50"></div></div>"#,
            x + 5,
        );
        admit(&page, CHECK);
    }
}

#[test]
fn grid_column_baselines_retain_the_padding_from_the_orthogonal_measurement() {
    for (justify, align, width, outer, x, inner) in [
        ("baseline", "normal", "65px", 65, 135, 190),
        ("last baseline", "normal", "65px", 65, 0, 55),
        ("baseline", "normal", "50%", 140, 60, 170),
        ("baseline", "start", "65px", 105, 95, 170),
        ("start", "normal", "65px", 105, 0, 75),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;grid-template-columns:200px;grid-template-rows:50px 50px;
                 justify-items:{justify};align-items:{align};width:200px;height:100px">
                <div style="writing-mode:vertical-rl;width:{width};height:25px;padding:10%"
                     data-expected-width="{outer}" data-offset-x="{x}">
                    <div style="width:10px;height:10px" data-offset-x="{inner}"></div>
                </div>
                <div style="width:20px;height:20px" data-offset-y="50"></div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_grid_column_fit_defers_percentage_edges_but_places_with_the_final_margins() {
    for (column, justify, margin, width, height, x, y) in [
        ("200px", "baseline", "5%", 65, 50, 125, 10),
        ("200px", "baseline", "3px 5%", 65, 44, 125, 3),
        ("200px", "baseline", "auto 0", 105, 50, 95, 0),
        ("auto", "start", "0", 65, 50, 0, 0),
        ("200px", "start", "0", 105, 50, 0, 0),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;grid-template-columns:{column};grid-template-rows:50px 50px;
                 justify-items:{justify};width:200px;height:100px">
                <div style="writing-mode:vertical-rl;width:65px;padding:10%;margin:{margin}"
                     data-expected-width="{width}" data-expected-height="{height}" data-offset-x="{x}" data-offset-y="{y}">
                    <div style="width:10px;height:10px"></div>
                </div>
                <div style="width:20px;height:20px" data-offset-y="50"></div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_column_baseline_keeps_the_fixed_terms_of_cyclic_margins() {
    admit(
        r#"<div id="t" style="position:relative;display:grid;grid-template-columns:max-content;
             grid-template-rows:120px 50px;justify-items:baseline;width:200px;height:170px">
            <div style="writing-mode:vertical-rl;width:65px;margin:calc(5% - 4px);padding:5%"
                 data-expected-width="65" data-expected-height="128" data-offset-x="-7" data-offset-y="-1">
                <div style="width:20px;height:20px" data-offset-x="38"></div>
            </div>
            <div style="width:20px;height:20px" data-offset-x="0" data-offset-y="120"></div></div>"#,
        CHECK,
    );
}

#[test]
fn a_grid_baseline_keeps_only_the_column_fits_that_determine_placement() {
    for (row, column, limit, width, height) in [
        ("auto", "200px", "min-height:70px", 30, 100),
        ("120px", "200px", "min-height:70px", 10, 120),
        ("auto", "auto", "min-height:70px", 10, 120),
        ("auto", "auto", "height:25px", 30, 45),
        ("120px", "200px", "min-height:min-content", 30, 100),
        ("120px", "200px", "max-height:max-content", 30, 40),
        ("auto", "200px", "max-height:30px", 30, 50),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;grid-template-columns:{column};grid-template-rows:{row};
                 justify-items:baseline;width:200px;height:120px">
                <div style="writing-mode:vertical-rl;width:10px;padding:5%;margin:5%;{limit}"
                     data-expected-width="{width}" data-expected-height="{height}">
                    <div style="width:20px;height:20px"></div>
                </div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn orthogonal_baseline_items_resolve_percentage_edges_against_the_flex_container() {
    for display in ["block", "flex", "grid"] {
        for (bound, width, x) in [("min", 10, 150), ("max", 190, -30)] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:flex;flex-direction:column;align-items:baseline;width:200px;height:100px">
                <div style="display:{display};writing-mode:vertical-rl;height:40px;margin:10%;padding:0 10%;{bound}-width:stretch"
                     data-offset-x="20" data-expected-width="160">
                    <div style="width:{width}px;height:10px;flex:none" data-offset-x="{x}"></div>
                </div>
                <div style="width:20px;height:20px" data-offset-x="0" data-offset-y="80"></div></div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_vertical_row_counts_stretched_lines_and_tracks_in_an_orthogonal_item() {
    for (display, child, height, y) in [
        ("flex", "", 100, 120),
        ("flex;flex-wrap:wrap", "", 73, 93),
        ("flex", "display:none", 73, 93),
        ("grid", "", 100, 120),
        ("grid;grid-template-rows:10px", "", 73, 93),
        ("grid;align-content:start", "", 73, 93),
        ("block", "", 73, 93),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:flex;writing-mode:vertical-rl;width:200px;height:100px;align-items:baseline">
                <div style="display:{display};writing-mode:horizontal-tb;height:40px;margin:10%;min-width:stretch;padding:30%"
                     data-expected-width="180" data-expected-height="{height}" data-offset-x="10" data-offset-y="10">
                    <div style="width:10px;height:10px;{child}"></div>
                </div>
                <div style="width:20px;height:20px" data-offset-x="90" data-offset-y="{y}"></div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_line_takes_its_minimum_from_content_or_the_preferred_ratio() {
    for (display, constraints, height) in [
        ("flex", "min-height:min-content", 75),
        ("flex", "aspect-ratio:1", 80),
        ("grid", "aspect-ratio:1", 100),
        ("grid", "aspect-ratio:1;min-height:min-content", 80),
        ("grid", "aspect-ratio:1;max-height:max-content", 80),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:flex;writing-mode:vertical-rl;width:200px;height:100px;align-items:baseline">
                <div style="display:{display};writing-mode:horizontal-tb;width:80px;height:100px;margin:5%;{constraints}"
                     data-expected-height="{height}">
                    <div style="width:10px;height:10px;flex:none"></div>
                </div>
                <div style="width:20px;height:20px" data-offset-y="{}"></div></div>"#,
            height + 10,
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_vertical_row_keeps_the_percentage_basis_inside_an_orthogonal_item() {
    for display in ["block", "flex;flex-wrap:wrap", "flex;flex-direction:column"] {
        for (height, item, child, y) in [("50%", 80, 10, 100), ("100%", 100, 40, 120)] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:flex;writing-mode:vertical-rl;width:200px;height:100px;align-items:baseline">
                    <div style="display:{display};writing-mode:horizontal-tb;width:160px;height:40px;margin:10%;padding:30%"
                         data-expected-height="{item}">
                        <div style="width:10px;height:{height};flex:none" data-expected-height="{child}"></div>
                    </div>
                    <div style="width:20px;height:20px" data-offset-y="{y}"></div></div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_vertical_row_stretches_the_orthogonal_item_to_the_line_width() {
    for mode in ["vertical-lr", "vertical-rl"] {
        for display in ["block", "flex", "grid"] {
            for width in [39, 40, 41] {
                let page = format!(
                    r#"{AHEM}<div id="t" style="position:relative;display:flex;align-items:baseline;
                         writing-mode:{mode};font:10px/1 Ahem;height:160px" data-expected-width="{width}">
                       <div style="writing-mode:horizontal-tb;display:{display};align-self:stretch"
                            data-expected-width="{width}" data-expected-height="40" data-offset-x="0">
                         <div style="width:10px;height:40px" data-expected-width="10"></div>
                       </div>
                       <div style="width:{width}px;height:20px" data-offset-y="40">X</div></div>"#
                );
                admit(&page, READY);
            }
        }
    }
}

#[test]
fn a_shared_ascent_cancels_in_vertical_flex_columns() {
    for mode in ["vertical-lr", "vertical-rl"] {
        for (display, second) in [("block", 11), ("flex", 21), ("grid", 21)] {
            let (edges, words) = if display == "block" {
                ("", "One<br>Two")
            } else {
                ("border:5px solid;padding:5px;", "<div>One<br>Two</div>")
            };
            let page = format!(
                r#"<div id="t" style="display:flex;flex-direction:column;align-items:baseline;
                     writing-mode:{mode};font:10px/10px monospace;border:3px solid">
                   <div style="writing-mode:horizontal-tb;display:{display};{edges}padding-left:30px;margin-left:10px"
                        data-offset-y="11">{words}</div>
                   <div style="writing-mode:horizontal-tb" data-offset-y="{second}">Next</div></div>"#
            );
            admit(&page, CHECK);
            admit(&page.replace("10px/10px", "20px/20px"), CHECK);
            let wrong = page.replace("data-offset-y=\"11\"", "data-offset-y=\"0\"");
            let result = fixture(&wrong, CHECK, crate::seeds::HARNESS);
            assert!(matches!(result.outcome, Outcome::Differs(_)));
        }
    }
}

#[test]
fn a_common_ascent_requires_one_group_and_one_face() {
    let page = r#"<div id="t" style="position:relative;display:flex;flex-direction:column;
        align-items:baseline;writing-mode:vertical-lr;width:200px;font:10px/10px monospace">
        <div style="writing-mode:horizontal-tb;padding-top:10px;margin-top:5px" data-offset-y="5">One<br>Two</div>
        <div style="writing-mode:horizontal-tb;border:2px solid" data-offset-y="13">Next</div></div>"#;
    admit(page, CHECK);
    for alteration in [
        "font-size:12px",
        "font-weight:bold",
        "font-family:serif",
        "line-height:12px",
        "align-self:last baseline",
        "align-self:center",
        "margin-top:auto",
        "height:20px",
        "writing-mode:vertical-rl",
        "font-family:Ahem",
    ] {
        refuse(&page.replace("border:2px solid", alteration), CHECK, "font");
    }
    for unsafe_page in [
        page.replace("Next", ""),
        page.replace("Next", "Two words"),
        page.replace("width:200px", "width:200px;flex-wrap:wrap"),
        page.replace("data-offset-y", "data-offset-x"),
        page.replace("data-offset-y", "data-expected-height"),
    ] {
        refuse(&unsafe_page, CHECK, "font");
    }
}

#[test]
fn vertical_rows_export_the_shared_baseline_before_the_edge_item() {
    for (layout, x) in [
        ("display:flex", 36),
        ("display:flex;flex-wrap:wrap-reverse", 16),
        ("display:grid;grid-auto-flow:column", 36),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;display:flex;flex-direction:column;align-items:baseline;width:200px;height:160px">
            <div style="writing-mode:vertical-lr;{layout};align-items:last baseline;padding:5px;border:3px solid;width:80px">
              <div style="font:10px/1 Ahem;width:38px;height:40px;margin-left:3px">A<br>B</div>
              <div style="font:20px/1 Ahem;width:45px;height:40px;margin-right:7px">X</div>
            </div>
            <div style="writing-mode:vertical-lr;font:20px/1 Ahem" data-offset-x="{x}">X</div></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn opposite_block_progressions_do_not_forward_a_child_line() {
    for (display, first, second) in [("block", 10, 0), ("flex", 0, 26), ("grid", 0, 26)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;display:flex;flex-direction:column;align-items:baseline;width:200px;height:160px">
            <div style="writing-mode:vertical-lr;font:10px/1 Ahem;display:{display};padding:5px;border:3px solid" data-offset-x="{first}">
              <div style="writing-mode:vertical-rl;width:50px;height:40px;margin-left:3px">AA<br>BB</div>
            </div>
            <div style="writing-mode:vertical-lr;font:20px/1 Ahem" data-offset-x="{second}">X</div></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn vertical_baseline_distances_size_intrinsic_columns_and_rows() {
    let page = format!(
        r#"{AHEM}<div id="t" style="position:relative;display:grid;justify-items:baseline;width:max-content;height:160px" data-expected-width="65">
        <div style="writing-mode:vertical-rl;font:10px/1 Ahem;padding-left:30px;margin-left:10px" data-offset-x="10">A<br>B</div>
        <div style="writing-mode:vertical-rl;font:20px/1 Ahem" data-offset-x="45">XX</div></div>"#
    );
    admit(&page, READY);
    admit(
        r#"<div id="t" style="position:relative;display:grid;grid-auto-flow:column;writing-mode:vertical-lr;align-items:baseline;width:max-content;height:160px" data-expected-width="65">
        <div style="writing-mode:horizontal-tb;width:40px;margin-left:20px" data-offset-x="20"></div>
        <div style="writing-mode:horizontal-tb;width:50px" data-offset-x="15"></div></div>"#,
        CHECK,
    );
}

#[test]
fn a_vertical_scroller_clamps_line_baselines_to_its_width() {
    for (mode, align, width, height, first, second) in [
        ("vertical-rl", "baseline", 40, 5, 160, 185),
        ("vertical-lr", "last baseline", 10, 60, 185, 190),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;display:flex;flex-direction:column;align-items:{align};width:200px;height:160px">
            <div style="writing-mode:{mode};font:20px/1 Ahem;overflow:hidden;width:{width}px;height:{height}px;flex:none" data-offset-x="{first}">A<br>B</div>
            <div style="writing-mode:{mode};font:10px/1 Ahem" data-offset-x="{second}">X</div></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn vertical_flex_baselines_share_an_edge_across_opposite_line_directions() {
    for flow in [
        "flex-direction:column",
        "writing-mode:vertical-rl",
        "writing-mode:vertical-lr",
    ] {
        for (wrap, align, x, other) in [
            ("nowrap", "last baseline", 10, 35),
            ("nowrap", "baseline", 10, 180),
            ("wrap-reverse", "last baseline", 150, 175),
            ("wrap-reverse", "baseline", 150, 0),
        ] {
            let page = format!(
                r#"{AHEM}<div id="t" style="display:flex;position:relative;{flow};flex-wrap:{wrap};align-items:baseline;width:200px;height:160px">
                <div style="writing-mode:vertical-lr;font:10px/1 Ahem;padding-left:30px;margin-left:10px"
                    data-offset-x="{x}">AA<br>BB</div>
                <div style="writing-mode:vertical-rl;align-self:{align};font:20px/1 Ahem"
                    data-offset-x="{other}">X</div></div>"#
            );
            admit(&page, READY);
        }
    }
}

#[test]
fn vertical_baselines_use_the_containers_dominant_baseline_for_empty_items() {
    for (flow, mode, x, other) in [
        (
            "display:grid;grid-auto-flow:column;writing-mode:vertical-lr;align-items:baseline",
            "horizontal-tb",
            10,
            25,
        ),
        (
            "display:flex;writing-mode:vertical-rl;align-items:baseline",
            "vertical-rl",
            150,
            165,
        ),
        (
            "display:grid;justify-items:baseline",
            "vertical-rl",
            150,
            150,
        ),
        (
            "display:flex;flex-direction:column;align-items:baseline",
            "vertical-rl",
            150,
            150,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;{flow};width:200px;height:160px">
            <div style="writing-mode:{mode};width:50px;height:40px;margin-left:10px" data-offset-x="{x}"></div>
            <div style="writing-mode:{mode};width:20px;height:30px" data-offset-x="{other}"></div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_forced_text_break_cannot_replace_float_clearance() {
    let page = format!(
        r#"{AHEM}<div style="float:left;height:100px;width:10px"></div>
        <div id="t" style="font:20px/1 Ahem" data-expected-height="40">1<br>2</div>"#
    );
    admit(&page, READY);
    for clearing in [r#"<br clear="all">"#, r#"<br style="clear:both">"#] {
        refuse(&page.replace("<br>", clearing), READY, "br context");
    }
}
