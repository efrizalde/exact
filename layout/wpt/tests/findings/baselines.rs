use super::*;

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
