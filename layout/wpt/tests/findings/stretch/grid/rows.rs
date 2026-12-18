use super::*;

fn check_capped_rows(item: &str, height: i32) {
    let page = format!(
        r#"<div id="t" style="position:relative;display:grid;width:200px;max-height:100px;
                grid-template:auto 20px / 1fr" data-expected-height="100">
            {item}
            <div style="grid-area:1/1;width:10px;height:stretch;min-height:0" data-expected-height="{height}">
                <div style="height:150px;width:10px"></div>
            </div>
            <div style="grid-area:2/1;width:20px;height:20px" data-offset-y="{height}"></div>
        </div>"#,
    );
    admit(&page, CHECK);
}

#[test]
fn a_stretched_canvas_can_widen_the_column_without_growing_the_grid_again() {
    for (align, margin, column) in [("normal", 6, 60), ("stretch", 8, 78)] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;width:180px;
                    grid-template:auto / max-content 12px" data-expected-height="52">
                <canvas width="60" height="40" style="align-self:{align};margin:10%"
                    data-expected-width="60" data-expected-height="40"
                    data-offset-x="{margin}" data-offset-y="{margin}"></canvas>
                <div style="width:12px;height:16px" data-offset-x="{column}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
    admit(
        r#"<div id="t" style="display:grid;position:relative;width:180px;
                grid-template-rows:min-content" data-expected-height="138">
            <canvas width="60" height="40" style="display:block;align-self:stretch;
                width:stretch;min-height:min-content;margin:5%;padding:3px;box-sizing:border-box"
                data-expected-width="170" data-expected-height="115"
                data-offset-x="9" data-offset-y="9"></canvas>
            <div style="width:5px;height:10px" data-offset-y="134"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn stretch_alignment_can_supply_the_row_size_for_a_replaced_item() {
    for (style, width, height, row) in [
        ("min-width:auto", 270, 50, 80),
        ("margin-top:auto", 180, 90, 150),
        ("min-width:0", 180, 130, 150),
        ("min-width:min-content", 260, 130, 150),
    ] {
        let item = format!(
            r#"<canvas width="200" height="30" style="grid-area:1/1;display:block;
                aspect-ratio:2;width:stretch;min-height:0;align-self:stretch;
                margin:5%;{style}" data-expected-width="{width}"
                data-expected-height="{height}"></canvas>"#
        );
        check_capped_rows(&item, row);
    }
}

#[test]
fn a_limit_can_make_the_ratio_depend_on_the_row_despite_a_fixed_height() {
    for (limit, height) in [
        ("max-height:120px", 150),
        ("max-height:stretch", 80),
        ("min-height:50%", 80),
    ] {
        let item = format!(
            r#"<div style="grid-area:1/1;aspect-ratio:2;width:stretch;height:40px;min-height:0;{limit}">
                <div style="width:200px;height:30px"></div>
            </div>"#
        );
        check_capped_rows(&item, height);
    }
}

#[test]
fn a_column_can_change_width_without_constraining_the_intrinsic_row() {
    for (minimum, width, height) in [
        ("0px", 200, 150),
        ("min-content", 300, 150),
        ("auto", 300, 80),
    ] {
        let sizing = format!(
            "grid-area:1/1;aspect-ratio:2;width:stretch;height:100%;min-width:{minimum};min-height:0"
        );
        let checks = format!(r#"data-expected-width="{width}" data-expected-height="{height}""#);
        for item in [
            format!(
                r#"<canvas width="200" height="30" style="display:block;{sizing}" {checks}></canvas>"#
            ),
            format!(
                r#"<div style="writing-mode:vertical-rl;{sizing}" {checks}>
                    <div style="width:200px;height:30px"></div>
                </div>"#
            ),
        ] {
            check_capped_rows(&item, height);
        }
    }
}

#[test]
fn a_ratio_items_intrinsic_minimum_sizes_the_row_before_alignment() {
    for (row, width, height, limit, grid, item, y) in [
        ("auto", "stretch", "70px", "min-content", 180, 180, 0),
        ("auto", "50%", "70px", "max-content", 90, 90, 0),
        ("auto", "stretch", "stretch", "fit-content", 180, 180, 0),
        (
            "auto",
            "stretch",
            "70px;max-height:40px",
            "min-content",
            180,
            180,
            0,
        ),
        ("100px", "stretch", "70px", "min-content", 100, 180, -40),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:180px;grid-template-rows:{row}"
                data-expected-height="{grid}">
                <div style="align-self:center;aspect-ratio:1;width:{width};height:{height};min-height:{limit}"
                    data-expected-height="{item}" data-offset-y="{y}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_ratio_items_intrinsic_height_maximum_limits_its_track_contribution() {
    admit(
        r#"<div id="t" style="display:grid;position:relative;width:180px;
            grid-template-rows:minmax(auto, 80px) auto" data-expected-height="90">
            <div style="aspect-ratio:1;width:stretch;max-width:min-content;
                height:min-content;max-height:min-content;margin:5px" data-expected-height="45">
                <div style="width:45px;height:90px"></div>
            </div>
            <div style="width:5px;height:10px" data-offset-y="80"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn an_orthogonal_stretch_fit_keeps_the_margins_used_to_review_its_column() {
    for (track, width, height, margin, align, w, h, x, y) in [
        (
            "auto",
            "50px",
            "stretch;max-height:90px",
            "10%",
            "normal",
            50,
            90,
            20,
            20,
        ),
        (
            "1fr",
            "50px",
            "stretch;padding:5%",
            "10%",
            "stretch",
            50,
            100,
            20,
            20,
        ),
        (
            "auto",
            "50px",
            "30px;min-height:stretch",
            "calc(10% + 5px) 3px",
            "stretch",
            50,
            90,
            3,
            25,
        ),
        (
            "200px",
            "50px",
            "stretch;max-height:90px",
            "10%",
            "normal",
            50,
            60,
            20,
            20,
        ),
        (
            "auto",
            "50px",
            "stretch;max-height:90px",
            "10%",
            "start",
            50,
            60,
            20,
            20,
        ),
        (
            "auto",
            "50px",
            "stretch;max-height:90px",
            "20px",
            "normal",
            50,
            60,
            20,
            20,
        ),
        (
            "auto",
            "50%",
            "stretch;padding:5%",
            "10%",
            "stretch",
            120,
            60,
            20,
            20,
        ),
        (
            "auto",
            "50px",
            "stretch;min-height:min-content",
            "10%",
            "normal",
            50,
            60,
            20,
            20,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:200px;height:100px;grid-template-columns:{track}">
                <div style="writing-mode:vertical-lr;justify-self:start;align-self:{align};
                    width:{width};height:{height};margin:{margin}" data-expected-width="{w}"
                    data-expected-height="{h}" data-offset-x="{x}" data-offset-y="{y}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_stretch_fit_preserves_the_row_basis_for_percentage_limits() {
    admit(
        r#"<div id="t" style="display:grid;width:200px" data-expected-height="40">
            <div style="writing-mode:vertical-lr;justify-self:start;width:50px;
                margin:10%;height:stretch;max-height:50%" data-expected-height="20"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn only_a_changed_orthogonal_fit_uses_the_reviewed_rows_sizing_edges() {
    for (row, sizing, content, width, height, track) in [
        ("minmax(0,1fr)", "stretch;max-height:90px", 89, 50, 90, 100),
        ("minmax(0,1fr)", "stretch;max-height:90px", 90, 60, 60, 100),
        (
            "minmax(auto,100px)",
            "65px;max-height:stretch",
            30,
            60,
            65,
            105,
        ),
        (
            "minmax(auto,100px)",
            "140px;max-height:stretch",
            30,
            50,
            140,
            180,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;width:200px;height:100px;
                grid-template:{row} / auto">
                <div style="grid-area:1/1;writing-mode:vertical-lr;align-self:stretch;
                    justify-self:start;width:50px;height:{sizing};margin:10%;padding-left:5%"
                    data-expected-width="{width}" data-expected-height="{height}" data-offset-y="20">
                    <div style="width:15px;height:{content}px"></div>
                </div>
                <div style="grid-area:1/1" data-expected-height="{track}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_ratio_uses_the_block_preference_until_the_row_sets_a_minimum() {
    for (limit, width, height, row) in [
        ("min-height:stretch", 50, 100, 100),
        ("max-height:stretch", 70, 70, 110),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;width:200px;height:100px">
                <div style="grid-area:1/1;writing-mode:vertical-rl;justify-self:start;
                    aspect-ratio:1;width:50px;{limit};padding:5%;margin:10%"
                    data-expected-width="{width}" data-expected-height="{height}"
                    data-offset-x="20" data-offset-y="20">
                    <div style="width:30px;height:28px"></div>
                </div>
                <div style="grid-area:1/1" data-expected-height="{row}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_fixed_column_before_the_orthogonal_item_has_no_review_entry() {
    admit(
        r#"<div id="t" style="position:relative;display:grid;width:200px;height:100px;
            grid-template-columns:40px auto">
            <div style="grid-area:1/1;min-height:30px" data-expected-width="40"></div>
            <div style="grid-area:1/2;writing-mode:vertical-rl;align-self:stretch;
                justify-self:start;block-size:50px;inline-size:stretch;margin:10%;
                padding:5%;border:2px solid;box-sizing:border-box"
                data-expected-width="50" data-expected-height="100" data-offset-x="56" data-offset-y="16">
                <div style="width:32px;height:32px"></div>
            </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn a_vertical_grid_places_the_reviewed_item_from_block_start() {
    admit(
        r#"<div id="t" style="position:relative;display:grid;writing-mode:vertical-rl;
            inline-size:200px;block-size:100px">
            <div style="writing-mode:horizontal-tb;align-self:stretch;justify-self:start;
                block-size:50px;inline-size:stretch;margin:10%;padding:5%;border:2px solid;
                box-sizing:border-box" data-expected-width="100" data-expected-height="50"
                data-offset-x="-20" data-offset-y="20">
                <div style="width:32px;height:32px"></div>
            </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn an_unaligned_item_only_keeps_a_review_fit_that_matches_its_final_limits() {
    for (bound, padding, width, height) in [
        ("min-height", "0 5%", 50, 88),
        ("min-height", "5%", 70, 100),
        ("max-height", "0 5%", 50, 80),
        ("max-height", "5%", 70, 88),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:200px;height:100px;
                grid-template:100px / auto">
                <div style="writing-mode:vertical-rl;align-self:start;justify-self:start;
                    width:50px;height:80px;{bound}:stretch;margin:8px 12px 4px;padding:{padding}"
                    data-expected-width="{width}" data-expected-height="{height}"
                    data-offset-x="12" data-offset-y="8">
                    <div style="width:30px;height:60px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_column_that_outgrows_its_initial_offer_can_change_the_row_fit() {
    for (grid, column, row, width, height, offset) in
        [(240, 240, 212, 210, 140, 24), (200, 210, 203, 231, 161, 21)]
    {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:{grid}px;height:100px;
                grid-template:minmax(auto,100px) / auto">
                <canvas width="60" height="40" style="grid-area:1/1;display:block;
                    writing-mode:vertical-rl;align-self:stretch;justify-self:start;
                    height:140px;max-height:stretch;padding:5%;margin:10%"
                    data-expected-width="{width}" data-expected-height="{height}"
                    data-offset-x="{offset}" data-offset-y="{offset}"></canvas>
                <div style="grid-area:1/1" data-expected-width="{column}" data-expected-height="{row}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_item_refits_percentage_margins_when_the_column_sets_its_size() {
    for (sizing, width, height) in [
        ("max-width:min-content", 30, 62),
        ("min-width:min-content", 162, 62),
        ("width:40px;max-width:max-content", 30, 62),
        ("width:40px;min-width:min-content", 40, 80),
        ("width:40px;min-width:0", 40, 80),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;width:180px;grid-template:80px / auto">
                <div style="writing-mode:vertical-rl;margin:5%;max-height:stretch;{sizing}"
                    data-expected-width="{width}" data-expected-height="{height}"
                    data-offset-x="9" data-offset-y="9">
                    <div style="width:30px;height:20px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_ratio_uses_the_capped_column_to_resolve_its_margins() {
    admit(
        r#"<div id="t" style="position:relative;width:180px;height:100px;display:grid;
            grid-template-columns:fit-content(60px) 1fr">
            <div style="display:flex;margin:5% 10%;aspect-ratio:2;writing-mode:vertical-rl;
                min-width:fit-content" data-expected-width="188" data-expected-height="94"
                data-offset-x="6" data-offset-y="3">
                <div style="width:70px;height:35px"></div>
            </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn an_authored_track_minimum_does_not_supply_a_content_fit() {
    for (column, width, height) in [
        ("1fr", "fit-content", 82),
        ("1fr", "min-content", 100),
        ("auto", "fit-content", 100),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:180px;height:100px;
                grid-template:auto / {column}">
                <div style="writing-mode:vertical-rl;width:{width};min-width:min-content;
                    margin:5%;height:stretch" data-expected-width="30" data-expected-height="{height}"
                    data-offset-x="9" data-offset-y="9">
                    <div style="width:30px;height:20px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_item_refits_the_row_already_measured_for_the_grids_intrinsic_width() {
    for (grid, row, width, height) in [
        ("inline-grid", "auto", 84, 56),
        ("inline-grid", "80px", 120, 80),
        ("grid;width:fit-content", "auto", 84, 56),
        ("grid;width:180px", "auto", 120, 80),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:{grid};grid-template:{row} / max-content auto">
                <canvas width="60" height="40" style="writing-mode:vertical-rl;
                    align-self:stretch;margin:10%" data-expected-width="{width}"
                    data-expected-height="{height}" data-offset-x="12" data-offset-y="12"></canvas>
                <div style="width:130px;height:80px"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_ratio_sibling_can_change_the_row_after_fitting_the_grid_width() {
    for (columns, height, width, item_height) in [
        ("max-content auto", "auto", 73, 49),
        ("minmax(auto,70px) 20px", "min-content", 64, 44),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:fit-content;
                height:{height};grid-template-columns:{columns}">
                <canvas width="60" height="40" style="writing-mode:vertical-rl;
                    height:stretch;padding:3%" data-expected-width="{width}"
                    data-expected-height="{item_height}"></canvas>
                <div style="width:stretch;aspect-ratio:1"><div style="width:12px;height:16px"></div></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_intrinsic_flexible_column_can_use_the_row_before_getting_a_definite_width() {
    for (grid, column, row, height, margin) in [
        ("width:fit-content", "minmax(0,1fr)", "80px", 80, 5),
        ("width:fit-content", "minmax(0,1fr)", "auto", 70, 5),
        ("display:inline-grid", "auto", "auto", 70, 5),
        ("width:180px", "minmax(0,1fr)", "80px", 44, 18),
        ("min-width:min-content", "auto", "auto", 140, 50),
        ("min-width:min-content", "minmax(0,1fr)", "auto", 40, 50),
    ] {
        let page = format!(
            r#"<div style="width:500px"><div id="t" style="position:relative;display:grid;
                    {grid};height:80px;grid-template:{row} / {column}">
                <div style="writing-mode:vertical-rl;justify-self:start;width:50px;
                    margin:10%;height:stretch" data-expected-width="50" data-expected-height="{height}"
                    data-offset-x="{margin}" data-offset-y="{margin}">
                    <div style="width:60px;height:40px"></div>
                </div>
            </div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_flexible_maximum_needs_the_orthogonal_content_even_with_a_zero_minimum() {
    for (width, column, w, h, margin) in [
        ("fit-content", "1fr", 120, 80, 12),
        ("fit-content", "minmax(0,1fr)", 120, 80, 12),
        ("fit-content", "minmax(auto,150px)", 75, 50, 15),
        ("fit-content", "minmax(auto,70px)", 99, 66, 7),
        ("180px", "1fr", 66, 44, 18),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;width:{width};
                height:80px;grid-template:80px / {column}">
                <canvas width="60" height="40" style="writing-mode:vertical-lr;
                    align-self:stretch;margin:10%;min-width:0" data-expected-width="{w}"
                    data-expected-height="{h}" data-offset-x="{margin}" data-offset-y="{margin}"></canvas>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_grid_fitted_by_its_parent_can_refit_an_orthogonal_stretch_item() {
    for (sizing, w, h, margin) in [
        ("justify-self:center", 84, 56, 12),
        ("float:left", 84, 56, 12),
        ("position:absolute", 84, 56, 12),
        ("position:absolute;left:0;right:0", 210, 140, 50),
        ("width:stretch", 210, 140, 50),
    ] {
        let page = format!(
            r#"<div style="position:relative;display:flow-root;width:500px;height:400px">
                <div id="t" style="display:grid;position:relative;height:80px;{sizing}">
                    <canvas width="60" height="40" style="writing-mode:vertical-lr;
                        align-self:stretch;margin:10%" data-expected-width="{w}"
                        data-expected-height="{h}" data-offset-x="{margin}" data-offset-y="{margin}"></canvas>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_cyclic_column_maximum_uses_the_orthogonal_fit_from_intrinsic_sizing() {
    for (width, columns, row, w, h, margin) in [
        ("max-content", "30% auto", "80px", 120, 80, 4),
        ("max-content", "minmax(auto,30%) auto", "80px", 120, 80, 4),
        ("max-content", "30% auto", "auto", 107, 72, 4),
        ("180px", "30% auto", "80px", 104, 69, 5),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;width:{width};
                height:80px;grid-template:{row} / {columns}">
                <canvas width="60" height="40" style="writing-mode:vertical-rl;
                    align-self:stretch;margin:10%;min-width:0" data-expected-width="{w}"
                    data-expected-height="{h}" data-offset-x="{margin}" data-offset-y="{margin}"></canvas>
                <div style="width:20px;height:16px"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn changing_the_grid_fit_and_margin_remeasures_the_item_at_the_same_grid_width() {
    for (before, after, w, h) in [
        ("140px", "max-content", 120, 80),
        ("max-content", "140px", 107, 72),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;width:{before};height:80px;
                    grid-template:80px / 30% auto" data-expected-width="140">
                <canvas id="box" width="60" height="40" style="writing-mode:vertical-rl;
                    align-self:stretch;margin:5%;min-width:0" data-expected-width="{w}"
                    data-expected-height="{h}"></canvas>
                <div style="width:20px;height:16px"></div>
            </div>"#
        );
        let change = format!(
            r#"<script>document.body.offsetTop;
                document.getElementById('t').style.width = '{after}';
                document.getElementById('box').style.margin = '10%';
                checkLayout('#t');</script>"#
        );
        admit(&page, &change);
    }
}

#[test]
fn an_orthogonal_ratio_items_intrinsic_maximum_caps_its_column_and_row() {
    for display in ["block", "flex", "grid"] {
        for (ratio, limit, w, h, peer) in [
            (1, "max-width:max-content", 100, 100, 100),
            (1, "max-width:min-content", 100, 100, 100),
            (1, "max-width:100px", 100, 100, 100),
            (1, "", 150, 150, 50),
            (2, "max-width:max-content", 200, 100, 0),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:grid;grid-template-columns:1fr 1fr;
                    width:200px;height:100px">
                    <div style="display:{display};writing-mode:vertical-rl;aspect-ratio:{ratio};
                        {limit};height:stretch" data-expected-height="{h}" data-expected-width="{w}">
                        <div style="width:150px;height:50px"></div>
                    </div>
                    <div data-offset-x="{w}" data-expected-width="{peer}" data-expected-height="{h}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn automatic_inline_margins_disable_ratio_stretch_while_sizing_rows() {
    for (margin, align, content, size, x, y) in [
        ("margin-left:auto", "normal", "", 0, 160, 80),
        ("margin-right:auto", "stretch", "", 0, 0, 80),
        (
            "margin-left:auto",
            "normal",
            "<div style='width:45px;height:25px'></div>",
            45,
            115,
            80,
        ),
        ("", "normal", "", 160, 0, 160),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:160px;height:100px;grid-template-rows:auto 20px">
                <div style="aspect-ratio:1;{margin};justify-self:{align};height:max-content;
                    min-height:min-content;max-height:stretch" data-expected-width="{size}"
                    data-expected-height="{size}" data-offset-x="{x}">{content}</div>
                <div style="width:20px;height:20px" data-offset-y="{y}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_fixed_row_maximum_supplies_the_first_ratio_contribution() {
    for (row, height, minimum, extent) in [
        ("minmax(auto,90px)", "stretch", "auto", 90),
        ("minmax(auto,85px)", "100%", "auto", 85),
        ("minmax(auto,90%)", "stretch", "auto", 90),
        ("minmax(auto,90px)", "stretch", "0", 80),
        ("minmax(0,90px)", "stretch", "auto", 80),
        ("minmax(min-content,90px)", "stretch", "0", 90),
        ("auto", "stretch", "auto", 80),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:fit-content;height:100px;
                    grid-template-rows:{row} 20px" data-expected-width="{extent}">
                <div style="aspect-ratio:1;height:{height};min-height:{minimum}"
                    data-expected-width="{extent}" data-expected-height="{extent}"></div>
                <div style="width:0;height:20px" data-offset-y="{extent}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_review_stretches_within_the_inline_limits() {
    for (columns, sizing, width, height, track, x, y) in [
        ("auto", "width:10px;max-height:30px", 10, 30, 200, 95, 20),
        ("auto", "width:10px", 10, 120, 200, 95, 20),
        (
            "min-content auto",
            "width:10px;max-height:50%",
            10,
            60,
            10,
            0,
            1,
        ),
        (
            "min-content auto",
            "aspect-ratio:2;max-height:30px",
            60,
            30,
            60,
            0,
            6,
        ),
        (
            "min-content auto",
            "width:10px;max-height:30px;min-height:60px",
            10,
            60,
            10,
            0,
            1,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:200px;height:120px;grid-template-columns:{columns}">
                <div style="grid-area:1/1;writing-mode:vertical-rl;justify-self:center;margin:10%;{sizing}"
                    data-expected-width="{width}" data-expected-height="{height}" data-offset-x="{x}" data-offset-y="{y}"></div>
                <div style="grid-area:1/1" data-expected-width="{track}" data-expected-height="120"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn orthogonal_ratio_content_uses_the_column_for_percentage_padding() {
    for display in ["block", "flex", "grid"] {
        for (columns, track, width, height, row) in [
            ("auto", 300, 230, 130, 190),
            ("min-content auto", 200, 220, 120, 160),
        ] {
            let page = format!(
                r#"<div id="t" style="display:grid;width:300px;height:100px;grid-template-columns:{columns}">
                    <div style="grid-area:1/1;display:{display};writing-mode:vertical-rl;justify-self:start;
                            aspect-ratio:2;width:50px;min-width:min-content;padding:5%;margin:10%"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:30px;height:100px"></div>
                    </div>
                    <div style="grid-area:1/1" data-expected-width="{track}" data-expected-height="{row}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_row_percentage_limit_still_applies_while_column_padding_is_cyclic() {
    for (edges, width, height, column, row) in [
        ("", 125, 63, 140, 125),
        ("padding:5%;margin:10%", 205, 113, 200, 185),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;width:140px;height:100px">
                <div style="grid-area:1/1;writing-mode:vertical-rl;justify-self:start;aspect-ratio:2;
                        width:50px;min-width:min-content;max-height:50%;{edges}"
                    data-expected-width="{width}" data-expected-height="{height}">
                    <div style="width:45px;height:125px"></div>
                </div>
                <div style="grid-area:1/1" data-expected-width="{column}" data-expected-height="{row}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}
