use super::*;

mod repeat;
mod rows;

#[test]
fn a_grid_item_fits_its_stretch_preference_before_an_intrinsic_limit() {
    admit(
        r#"<div id="t" style="display:grid;justify-items:start;width:150px;height:120px">
            <div style="display:flex;flex-wrap:wrap;height:40px;margin:5px;width:stretch;min-width:min-content"
                data-expected-width="140">
                <div style="width:65px;height:10px"></div><div style="width:65px;height:10px"></div>
            </div>
            <div style="width:20px;height:10px"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn orthogonal_grid_items_fit_stretch_to_the_area_after_percentage_margins() {
    for (parent, child, width, height) in [
        ("horizontal-tb", "vertical-rl", 162, 102),
        ("vertical-rl", "horizontal-tb", 102, 162),
    ] {
        for display in ["block", "grid", "flex"] {
            for size in [
                "width:stretch;height:stretch",
                "width:300px;height:300px;max-width:stretch;max-height:stretch",
                "min-width:stretch;min-height:stretch",
            ] {
                let page = format!(
                    r#"<div id="t" style="display:grid;position:relative;place-items:start;
                        grid-template-columns:180px;grid-template-rows:120px;inline-size:180px;block-size:120px;
                        writing-mode:{parent}">
                        <div style="display:{display};writing-mode:{child};margin:5%;{size}"
                            data-expected-width="{width}" data-expected-height="{height}"
                            data-offset-x="9" data-offset-y="9"></div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn an_orthogonal_grid_item_waits_for_its_row_before_resolving_stretch() {
    for display in ["block", "flex", "grid"] {
        for (row, rule, content, height, next) in [
            (
                "auto",
                "height:stretch;max-height:max-content",
                150,
                150,
                150,
            ),
            ("auto", "height:stretch;max-height:max-content", 40, 40, 110),
            (
                "120px",
                "height:stretch;max-height:max-content",
                150,
                120,
                120,
            ),
            (
                "120px",
                "height:stretch;max-height:max-content",
                40,
                40,
                120,
            ),
            (
                "auto",
                "height:max-content;max-height:stretch;padding:5%",
                150,
                168,
                168,
            ),
            (
                "auto",
                "height:50%;max-height:stretch;padding:5%",
                150,
                102,
                168,
            ),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:grid;width:180px;height:120px;
                    grid-template-rows:{row} 10px">
                    <div style="display:{display};writing-mode:vertical-rl;width:30px;{rule}"
                        data-expected-height="{height}">
                        <div style="width:10px;height:{content}px"></div>
                    </div>
                    <div style="width:10px;height:10px" data-offset-y="{next}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn an_orthogonal_grid_ratio_item_measures_its_minimum_with_the_areas_inline_basis() {
    for display in ["flex", "grid", "block"] {
        for (parent, mode, ratio) in [
            ("horizontal-tb", "vertical-rl", "1/2"),
            ("vertical-rl", "horizontal-tb", "2"),
        ] {
            for (content, inline) in [(50, 324), (350, 368)] {
                let (width, height) = if mode == "vertical-rl" {
                    (162, inline)
                } else {
                    (inline, 162)
                };
                let page = format!(
                    r#"<div id="t" style="display:grid;writing-mode:{parent};
                        grid-template-columns:180px;grid-template-rows:120px;inline-size:180px;block-size:120px">
                        <div style="display:{display};writing-mode:{mode};aspect-ratio:{ratio};margin:5%;
                            padding:5%;box-sizing:border-box;inline-size:max-content;block-size:stretch"
                            data-expected-width="{width}" data-expected-height="{height}">
                            <div style="inline-size:{content}px;block-size:12px"></div>
                        </div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn an_orthogonal_grid_items_padding_and_inline_size_use_different_axes() {
    for display in ["flex", "block", "grid"] {
        for (content, height) in [(40, 58), (190, 60)] {
            let page = format!(
                r#"<div id="t" style="display:grid;place-items:start;
                    grid-template-columns:180px;grid-template-rows:120px;width:180px;height:120px">
                    <div style="display:{display};writing-mode:vertical-rl;margin:5%;padding:5%;
                        box-sizing:border-box;inline-size:50%;max-inline-size:max-content;min-block-size:stretch"
                        data-expected-width="162" data-expected-height="{height}">
                        <div style="inline-size:{content}px;block-size:12px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn grid_alignment_fits_the_area_before_applying_intrinsic_inline_limits() {
    for display in ["block", "flex", "grid"] {
        for (rule, width) in [
            ("min-width:min-content", 200),
            ("justify-self:stretch;min-width:max-content", 200),
            ("justify-self:start;min-width:min-content", 30),
            ("margin-left:auto;min-width:min-content", 30),
            ("justify-self:stretch;max-width:max-content", 30),
            (
                "justify-self:stretch;aspect-ratio:2;max-width:max-content;min-height:min-content",
                200,
            ),
        ] {
            let page = format!(
                r#"<div id="t" style="display:grid;grid-template-columns:200px;grid-template-rows:100px">
                    <div style="display:{display};{rule};height:100px" data-expected-width="{width}" data-expected-height="100">
                        <div style="width:30px;height:10px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn grid_block_stretch_measures_intrinsic_limits_at_the_used_width() {
    for display in ["block", "flex", "grid"] {
        let max = if display == "grid" { 200 } else { 40 };
        for (rule, content, height) in [
            ("min-height:min-content", 40, 200),
            ("align-self:stretch;min-height:min-content", 40, 200),
            ("align-self:start;min-height:min-content", 40, 40),
            ("height:stretch;min-height:min-content", 230, 230),
            ("height:stretch;max-height:max-content", 40, max),
            ("max-height:min-content", 240, 200),
            (
                "aspect-ratio:2;align-self:stretch;max-height:min-content",
                40,
                50,
            ),
        ] {
            let page = format!(
                r#"<div id="t" style="display:grid;grid-template-columns:100px;grid-template-rows:200px">
                    <div style="display:{display};width:100px;{rule}" data-expected-width="100" data-expected-height="{height}">
                        <div style="width:30px;height:{content}px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_grid_items_intrinsic_height_limit_uses_the_clamped_width() {
    for display in ["block", "flex", "grid"] {
        for (rule, width, height) in [
            ("width:stretch;max-width:60px;height:stretch", 60, 30),
            ("width:30px;min-width:stretch;height:stretch", 100, 50),
            ("max-width:60px;height:stretch", 60, 30),
            ("width:100px;max-width:60px;align-self:stretch", 60, 30),
        ] {
            let page = format!(
                r#"<div id="t" style="display:grid;grid-template-columns:100px;grid-template-rows:200px">
                    <div style="display:{display};aspect-ratio:2;max-height:min-content;{rule}" data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:20px;height:80px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_percentage_row_resolves_once_before_the_stretched_grids_intrinsic_limit() {
    for (limit, height) in [("", 200), ("max-height:min-content", 100)] {
        let page = format!(
            r#"<div id="t" style="display:grid;grid-template-columns:100px;grid-template-rows:200px">
                <div style="display:grid;height:stretch;grid-template-rows:50%;{limit}" data-expected-height="{height}">
                    <div style="min-height:20px" data-expected-height="100"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn grid_stretch_limits_clamp_alignment_and_the_width_transferred_from_the_row() {
    for (w, h, rule, width, height) in [
        (
            200,
            50,
            "min-width:stretch;max-width:50px;height:20px",
            200,
            20,
        ),
        (
            50,
            200,
            "min-height:stretch;max-height:50px;width:20px",
            20,
            200,
        ),
        (
            200,
            100,
            "writing-mode:vertical-rl;min-width:stretch;max-width:50px;margin:10%",
            160,
            60,
        ),
        (
            100,
            200,
            "justify-self:start;aspect-ratio:2;max-width:stretch",
            100,
            50,
        ),
        (
            200,
            20,
            "justify-self:start;aspect-ratio:2;min-width:stretch",
            200,
            100,
        ),
        (
            200,
            100,
            "justify-self:start;aspect-ratio:2;min-height:stretch;max-height:30px",
            200,
            100,
        ),
        (
            100,
            200,
            "justify-self:start;align-self:stretch;aspect-ratio:2;max-width:stretch",
            100,
            200,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;grid-template-columns:{w}px;grid-template-rows:{h}px">
                <div style="{rule}" data-expected-width="{width}" data-expected-height="{height}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn normal_grid_alignment_uses_the_area_for_intrinsic_bounds_without_forcing_the_height() {
    for display in ["flex", "grid", "block"] {
        for (align, rule, width, height) in [
            ("normal", "width:stretch;max-width:max-content", 180, 90),
            ("start", "width:stretch;max-width:max-content", 0, 0),
            ("stretch", "width:stretch;max-width:max-content", 180, 120),
            (
                "normal",
                "width:40px;max-width:max-content;max-height:40px",
                40,
                20,
            ),
            ("normal", "width:stretch;min-width:min-content", 240, 120),
            ("normal", "max-width:max-content", 180, 90),
        ] {
            let page = format!(
                r#"<div id="t" style="display:grid;grid-template-columns:180px;grid-template-rows:120px;
                width:180px;height:120px;align-items:{align}">
                <div style="display:{display};aspect-ratio:2;{rule}"
                    data-expected-width="{width}" data-expected-height="{height}"></div>
            </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_grid_ratio_item_keeps_its_automatic_minimum_under_a_stretch_limit() {
    for display in ["block", "flex", "grid"] {
        for (sizing, content, width) in [
            ("width:auto", 170, 170),
            ("width:auto;max-width:stretch", 170, 130),
            ("width:auto;min-width:0;max-width:stretch", 170, 80),
            ("width:auto;overflow:hidden", 170, 80),
            ("width:min-content", 170, 170),
            ("width:max-content;height:stretch;max-height:40px", 150, 150),
            ("width:fit-content;max-width:stretch", 170, 130),
            ("width:max-content;max-width:stretch", 60, 80),
            ("width:min-content;min-width:0", 170, 80),
            ("width:min-content;overflow:hidden", 170, 80),
            ("width:max-content;max-width:max-content", 170, 80),
        ] {
            let page = format!(
                r#"<div id="t" style="display:grid;place-items:start;grid-template-columns:140px;
                    width:150px;height:120px">
                    <div style="display:{display};aspect-ratio:2;height:40px;margin:5px;{sizing}"
                        data-expected-width="{width}" data-expected-height="40">
                        <div style="width:{content}px;height:12px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_grid_ratio_item_uses_the_row_before_fitting_its_maximum_to_the_column() {
    for display in ["flex", "block", "grid"] {
        for (alignment, sizing, content, width, next) in [
            ("stretch", "width:min-content", 0, 220, 230),
            ("stretch", "width:min-content", 250, 250, 260),
            ("normal", "width:min-content", 250, 220, 260),
            ("normal", "justify-self:start", 0, 220, 230),
            ("stretch", "justify-self:start", 85, 220, 230),
        ] {
            let page = format!(
                r#"<div id="t" style="display:grid;position:relative;place-items:{alignment};
                    grid-template-columns:max-content 20px;grid-template-rows:120px;width:150px;height:120px">
                    <div style="display:{display};aspect-ratio:2;{sizing};max-width:stretch;margin:5px"
                        data-expected-width="{width}" data-expected-height="110">
                        <div style="width:{content}px;height:12px"></div>
                    </div>
                    <div style="width:20px;height:10px" data-offset-x="{next}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_grid_items_resolved_ratio_limit_survives_flex_line_collection() {
    for (align, width, height) in [
        ("normal", 174, 93),
        ("start", 62, 37),
        ("stretch", 174, 114),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;grid-template-columns:180px;grid-template-rows:120px;
                width:180px;height:120px;align-items:{align}">
                <div style="display:flex;aspect-ratio:2;width:stretch;max-width:max-content;
                    margin:3px;padding:4px;border:2px solid" data-expected-width="{width}" data-expected-height="{height}">
                    <div style="width:50px;height:12px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn grid_ratio_items_clamp_the_content_range_when_block_alignment_does_not_stretch() {
    for display in ["block", "grid", "flex"] {
        for (style, content, width, height) in [
            (
                "width:stretch;min-height:40px;max-width:max-content",
                0,
                80,
                40,
            ),
            (
                "width:stretch;min-width:min-content;max-height:40px",
                250,
                180,
                40,
            ),
            ("min-width:min-content", 0, 180, 90),
            ("max-width:max-content", 250, 180, 90),
            (
                "justify-self:start;align-self:normal;max-width:max-content",
                250,
                240,
                120,
            ),
        ] {
            let page = format!(
                r#"<div id="t" style="display:grid;grid-template-columns:180px;grid-template-rows:120px;
                width:180px;height:120px;align-items:start">
                <div style="display:{display};aspect-ratio:2;{style}"
                    data-expected-width="{width}" data-expected-height="{height}">
                    <div style="width:{content}px;height:10px"></div>
                </div>
            </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_grid_ratio_item_and_the_following_track_share_the_final_column_width() {
    for display in ["block", "grid", "flex"] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;width:190px;height:120px;
                grid-template-columns:max-content 10px;grid-template-rows:120px">
                <div style="display:{display};aspect-ratio:2;min-height:stretch;min-width:min-content"
                    data-expected-width="240" data-expected-height="120">
                    <div style="width:250px;height:10px"></div>
                </div>
                <div style="width:10px;height:10px" data-offset-x="240"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn grid_intrinsic_minima_survive_a_smaller_stretch_maximum_on_either_axis() {
    for display in ["block", "flex", "grid"] {
        for (rule, [child_width, child_height], width, height) in [
            ("width:stretch;min-width:min-content;max-width:stretch", [200, 10], 200, 10),
            ("aspect-ratio:2;min-width:min-content;max-width:stretch;max-height:min-content", [200, 10], 200, 100),
            ("aspect-ratio:2;min-width:min-content;max-width:stretch;max-height:min-content;height:stretch", [200, 10], 240, 120),
            ("min-height:min-content;max-height:stretch", [20, 150], 20, 150),
            ("width:stretch;aspect-ratio:2;max-height:min-content", [20, 150], 100, 50),
            ("aspect-ratio:2;min-height:stretch", [20, 150], 240, 120),
            ("aspect-ratio:2;height:stretch", [20, 150], 240, 120),
        ] {
            let page = format!(
                r#"<div id="t" style="display:grid;place-items:start;grid-template-columns:100px;grid-template-rows:120px">
                    <div style="display:{display};{rule}" data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:{child_width}px;height:{child_height}px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_grid_in_a_flex_column_keeps_the_final_flex_height() {
    admit(
        r#"<div id="t" style="display:flex;flex-direction:column;width:180px;height:120px">
            <div style="display:grid;grid-template-rows:50%;height:stretch;max-height:min-content"
                data-expected-width="180" data-expected-height="120">
                <div style="min-height:145px"></div>
            </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn a_grid_ratio_item_fits_its_automatic_width_before_transferring_the_height() {
    for display in ["block", "flex", "grid"] {
        for (rule, size, x) in [
            ("justify-self:normal", 120, 0),
            ("justify-self:stretch", 180, 0),
            ("justify-self:start", 60, 0),
            ("margin-inline:auto", 60, 60),
            ("justify-self:stretch;margin-inline:auto", 60, 60),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:grid;grid-template-columns:180px;grid-template-rows:120px">
                    <div style="display:{display};aspect-ratio:1;align-self:start;min-height:min-content;max-height:stretch;{rule}"
                        data-expected-width="{size}" data-expected-height="{size}" data-offset-x="{x}">
                        <div style="width:60px;height:135px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn an_intrinsic_grid_item_height_keeps_normal_inline_alignment() {
    for display in ["block", "flex", "grid"] {
        for (limit, height) in [("max-height:stretch", 116), ("max-width:stretch", 145)] {
            let page = format!(
                r#"<div id="t" style="display:grid;grid-template-columns:180px;grid-template-rows:120px;width:180px;height:120px">
                    <div style="display:{display};aspect-ratio:2;height:min-content;{limit};margin:2px;padding:5px"
                        data-expected-width="176" data-expected-height="{height}">
                        <div style="width:35px;height:135px;flex:none"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn an_intrinsic_grid_row_supplies_its_own_stretch_basis() {
    for display in ["block", "flex", "grid"] {
        for rule in [
            "min-height:stretch",
            "height:stretch;justify-self:stretch",
            "min-height:auto",
        ] {
            for height in [60, 120] {
                let page = format!(
                    r#"<div id="t" style="display:grid;position:relative;width:180px;height:{height}px;
                        grid-template:min-content / min-content 10px">
                        <div style="display:{display};aspect-ratio:2;min-width:min-content;{rule}"
                            data-expected-width="70" data-expected-height="35">
                            <div style="width:70px;height:30px"></div>
                        </div>
                        <div style="width:10px;height:10px" data-offset-x="70"></div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn a_stretched_grid_item_uses_the_finished_row_for_its_intrinsic_width_limit() {
    for display in ["block", "flex", "grid"] {
        for (row, preferred, content, width, height, next) in [
            ("auto", "stretch", 350, 350, 175, 350),
            ("120px", "stretch", 350, 240, 120, 240),
            ("auto", "stretch", 80, 240, 120, 240),
            ("120px", "stretch", 80, 240, 120, 240),
            ("120px", "calc(70% + 1px)", 80, 169, 85, 240),
            ("120px", "calc(70px)", 80, 70, 35, 170),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:grid;width:180px;height:120px;
                    grid-template:{row} / auto 10px">
                    <div style="display:{display};aspect-ratio:2;width:{preferred};
                        max-width:max-content;max-height:stretch"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:{content}px"></div>
                    </div>
                    <div style="width:10px;height:10px" data-offset-x="{next}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_ratio_column_resolves_percentage_edges_only_after_track_sizing() {
    for (edges, width, height, x, next) in [
        ("margin:5%", 192, 96, 12, 240),
        ("padding:5%", 216, 120, 0, 240),
        ("margin:5% 10px", 188, 94, 10, 260),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:180px;height:120px;
                grid-template:120px / auto 10px">
                <div style="aspect-ratio:2;width:stretch;max-width:max-content;height:stretch;{edges}"
                    data-expected-width="{width}" data-expected-height="{height}" data-offset-x="{x}">
                    <div style="width:80px;height:30px"></div>
                </div>
                <div style="width:10px;height:10px" data-offset-x="{next}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_ratio_items_intrinsic_minimum_can_overflow_a_flexible_column() {
    let stretched = "width:stretch;min-width:min-content";
    let intrinsic = "width:max-content;min-width:min-content";
    for (row, column, sizing, content, width, next) in [
        ("auto", "1fr", stretched, 80, 240, 170),
        ("auto", "1fr", stretched, 350, 350, 350),
        ("120px", "1fr", stretched, 350, 240, 240),
        ("auto", "auto", stretched, 350, 240, 240),
        ("auto", "1fr", "width:stretch", 80, 240, 240),
        ("auto", "1fr", intrinsic, 80, 240, 240),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:180px;height:120px;
                grid-template:{row} / {column} 10px">
                <div style="aspect-ratio:2;min-height:stretch;{sizing}" data-expected-width="{width}">
                    <div style="width:{content}px;height:30px"></div>
                </div>
                <div style="width:10px;height:10px" data-offset-x="{next}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_grid_tracks_intrinsic_minimum_follows_the_revised_ratio_contribution() {
    for (row, limit, content, width) in [
        ("auto", "min-height:stretch;min-width:min-content", 70, 240),
        ("60px", "height:stretch;min-width:min-content", 240, 120),
        (
            "auto",
            "height:stretch;width:min-content;min-width:0",
            70,
            240,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;width:290px;height:120px;
                grid-template:{row} / fit-content(150px) 10px;justify-content:start">
                <div style="aspect-ratio:2;{limit}" data-expected-width="{width}">
                    <div style="width:{content}px;height:30px"></div>
                </div>
                <div style="width:10px;height:10px" data-offset-x="{width}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_grid_row_limits_both_ends_of_a_ratio_items_intrinsic_range() {
    for (align, limit, content, width) in [
        ("start", "min-height:stretch", 70, 160),
        ("start", "max-height:stretch", 210, 160),
        ("normal", "min-height:stretch;justify-self:stretch", 70, 160),
        (
            "normal",
            "max-height:stretch;justify-self:stretch",
            210,
            210,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;width:300px;height:120px;
                grid-template:80px / max-content 10px">
                <div style="aspect-ratio:2;align-self:{align};{limit}" data-expected-width="{width}">
                    <div style="width:{content}px;height:10px"></div>
                </div>
                <div style="width:10px;height:10px" data-offset-x="{width}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn resolving_a_percentage_row_keeps_the_intrinsic_minimum_above_a_stretch_maximum() {
    for (minimum, height) in [("min-content", 155), ("auto", 110)] {
        let page = format!(
            r#"<div id="t" style="display:flex;width:180px;height:120px;align-items:start">
                <div style="display:grid;grid-template-rows:50%;width:stretch;
                    min-height:{minimum};max-height:stretch;margin:5px;padding:3px;border:2px solid"
                    data-expected-height="{height}">
                    <div style="width:60px;min-height:145px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_ratio_item_fits_its_column_while_the_row_dependent_height_is_indefinite() {
    for (row, height, width) in [("auto", 120, 240), ("min-content", 85, 170)] {
        for preference in ["stretch", "100%"] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:grid;width:180px;height:120px;
                    grid-template:{row} 0px / minmax(0,1fr) 10px">
                    <div style="aspect-ratio:2;height:{preference};max-width:min-content"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:350px;height:30px"></div>
                    </div>
                    <div style="width:10px;height:10px" data-offset-x="170"></div>
                    <div style="width:1px;height:1px" data-offset-y="{height}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_row_dependent_height_uses_the_ratio_before_the_content_can_enlarge_the_row() {
    for display in ["block", "flex", "grid"] {
        for (preference, width, height, row) in [
            ("stretch", 56, 28, 28),
            ("100%", 56, 28, 28),
            ("50%", 28, 14, 28),
            ("auto", 300, 150, 150),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:grid;width:180px;height:120px;
                    grid-template:max-content 0px / max-content 10px">
                    <div style="display:{display};aspect-ratio:2;width:100%;height:{preference};
                        min-width:min-content;max-width:max-content"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:56px;height:150px;flex:none"></div>
                    </div>
                    <div style="width:10px;height:10px" data-offset-x="{width}"></div>
                    <div style="width:1px;height:1px" data-offset-y="{row}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_transferred_block_minimum_preserves_the_automatic_column_minimum() {
    for (row, column, width, height) in [
        ("min-content", "1fr", 350, 175),
        ("min-content", "auto", 350, 175),
        ("min-content", "170px", 170, 85),
        ("auto", "1fr", 240, 120),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:180px;height:120px;
                grid-template:{row} 0px / {column} 10px;justify-items:stretch">
                <div style="aspect-ratio:2;height:stretch;max-width:min-content;min-height:0"
                    data-expected-width="{width}" data-expected-height="{height}">
                    <div style="width:350px;height:30px"></div>
                </div>
                <div style="width:10px;height:10px" data-offset-x="{width}"></div>
                <div style="width:1px;height:1px" data-offset-y="{height}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_definite_block_maximum_caps_an_intrinsic_column_minimum_before_stretch() {
    for (rule, width, height) in [
        ("min-height:stretch", 240, 120),
        ("min-height:auto", 170, 50),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:180px;height:120px;
                grid-template:auto / 1fr 10px">
                <div style="aspect-ratio:2;width:stretch;min-width:min-content;max-height:50px;{rule}"
                    data-expected-width="{width}" data-expected-height="{height}">
                    <div style="width:350px;height:30px"></div>
                </div>
                <div style="width:10px;height:10px" data-offset-x="170"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn the_automatic_column_minimum_uses_content_before_transferring_block_bounds() {
    for display in ["block", "flex", "grid"] {
        for (preferred, minimum, height, next) in [
            ("stretch", "auto", "height:stretch;max-height:50px", 350),
            ("fit-content", "0", "height:stretch", 170),
            ("min-content", "0", "height:stretch", 240),
            ("stretch", "0", "height:stretch;min-height:90px", 170),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:grid;width:180px;height:120px;
                    grid-template:120px / 1fr 10px">
                    <div style="display:{display};aspect-ratio:2;width:{preferred};min-width:{minimum};
                        max-width:stretch;{height}" data-expected-width="{next}">
                        <div style="width:350px;height:30px;flex:none"></div>
                    </div>
                    <div style="width:10px;height:10px" data-offset-x="{next}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_fit_content_row_limits_the_ratio_transfer_but_keeps_the_minimum_contribution() {
    for (minimum, height) in [("0", 80), ("stretch", 80), ("auto", 100), ("100px", 100)] {
        let width = height * 2;
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:180px;
                grid-template:fit-content(80px) 10px / max-content 10px">
                <div style="aspect-ratio:2;height:stretch;min-height:{minimum};min-width:0"
                    data-expected-width="{width}" data-expected-height="{height}">
                    <div style="width:200px;height:30px"></div>
                </div>
                <div style="width:10px;height:10px" data-offset-x="{width}"></div>
                <div style="width:1px;height:1px" data-offset-y="{height}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_ratio_column_fits_the_preference_to_the_bounds_from_the_completed_row() {
    for display in ["block", "flex", "grid"] {
        for (rule, width, height) in [
            (
                "width:70px;min-width:min-content;height:40px;min-height:stretch",
                160,
                80,
            ),
            (
                "width:70px;max-width:min-content;height:40px;max-height:stretch",
                70,
                40,
            ),
            (
                "width:70px;max-width:max-content;height:80px;max-height:60px",
                70,
                60,
            ),
            (
                "width:max-content;height:max-content;max-height:stretch",
                160,
                80,
            ),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:grid;width:180px;
                    grid-template:80px / max-content 10px">
                    <div style="display:{display};aspect-ratio:2;{rule}"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:220px;height:20px;flex:none"></div>
                    </div>
                    <div style="width:10px;height:10px" data-offset-x="{width}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn percentage_edges_use_the_initial_column_before_the_automatic_minimum_grows_it() {
    for display in ["block", "flex", "grid"] {
        for (column, rule, grid, width, height, next) in [
            ("auto", "height:stretch;margin:5%", 78, 220, 60, 220),
            ("auto", "height:stretch;padding:5%", 78, 242, 82, 220),
            ("max-content", "height:stretch;margin:5%", 66, 220, 60, 220),
            (
                "max-content",
                "height:stretch;margin:5%;min-width:0",
                66,
                108,
                54,
                120,
            ),
            ("max-content", "height:80px;margin:5%", 82, 220, 60, 220),
            (
                "max-content",
                "height:80px;margin:5%;min-width:0",
                72,
                120,
                60,
                120,
            ),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:grid;width:180px;
                    grid-template-columns:{column} 0px" data-expected-height="{grid}">
                    <div style="display:{display};aspect-ratio:2;max-height:60px;{rule}"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:220px;flex:none"></div>
                    </div>
                    <div style="width:0;height:0" data-offset-x="{next}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn reviewing_a_ratio_column_keeps_the_first_grid_height_for_percentage_rows() {
    for (track, height) in [("auto", 100), ("50%", 55), ("100%", 110)] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:180px;
                grid-template:{track} 10px / max-content 10px" data-expected-height="110">
                <div style="width:stretch;height:stretch;aspect-ratio:2"
                    data-expected-width="200" data-expected-height="{height}">
                    <div style="width:200px;height:30px"></div>
                </div>
                <div style="width:10px;height:10px" data-offset-x="200"></div>
                <div style="width:1px;height:1px" data-offset-y="{height}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_revised_column_can_enlarge_the_row_without_growing_the_grid_again() {
    for (track, height) in [("auto", 140), ("minmax(0,auto)", 130), ("50%", 70)] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:180px;
                grid-template:{track} 10px / max-content 10px" data-expected-height="140">
                <div style="width:100%;padding:10px;height:stretch;aspect-ratio:2"
                    data-expected-width="260" data-expected-height="{height}">
                    <div style="width:200px;height:30px"></div>
                </div>
                <div style="width:10px;height:10px" data-offset-x="240"></div>
                <div style="width:1px;height:1px" data-offset-y="{height}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_grid_row_keeps_the_bound_that_does_not_depend_on_the_row() {
    for (sizing, height) in [
        ("height:20px;min-height:min-content;max-height:stretch", 160),
        (
            "height:220px;max-height:max-content;min-height:stretch",
            160,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;grid-template-rows:auto 10px">
                <div style="writing-mode:vertical-rl;{sizing}" data-expected-height="{height}">
                    <div style="height:160px"></div>
                </div>
                <div data-offset-y="{height}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_ratio_uses_the_column_for_the_independent_row_limit() {
    for (column, width, height) in [("180px", 180, 90), ("auto", 330, 165)] {
        for rule in [
            "height:20px;min-height:min-content;max-height:stretch",
            "height:220px;max-height:max-content;min-height:stretch",
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:grid;width:190px;
                    grid-template:auto 10px / {column} 10px">
                    <div style="writing-mode:vertical-rl;aspect-ratio:2;width:stretch;{rule}"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="height:165px"></div>
                    </div>
                    <div style="width:10px;height:10px" data-offset-x="{width}"></div>
                    <div style="width:1px;height:1px" data-offset-y="{height}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn an_orthogonal_ratio_column_keeps_the_automatic_block_minimum() {
    for display in ["block", "flex", "grid"] {
        for (rule, width, height) in [
            ("", 220, 110),
            ("max-width:100px", 100, 50),
            ("min-width:0", 20, 10),
            ("min-width:60px", 60, 30),
            ("overflow:hidden", 20, 10),
            ("width:stretch", 20, 10),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:grid;width:180px;
                    grid-template-columns:max-content 10px">
                    <div style="display:{display};writing-mode:vertical-rl;aspect-ratio:2;
                        height:stretch;{rule}" data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:220px"></div>
                    </div>
                    <div style="width:10px;height:10px" data-offset-x="{width}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_cyclic_percentage_can_lower_only_the_replaced_items_min_content_contribution() {
    for (row, sizing, height, next) in [
        ("auto", "height:50%", 50, 100),
        ("min-content", "height:50%", 0, 0),
        ("max-content", "height:50%", 75, 150),
        ("min-content", "height:50%;min-height:80px", 80, 80),
        ("auto", "height:50%;min-height:min-content", 150, 150),
        ("auto", "height:stretch;max-height:75%", 75, 100),
        ("auto", "height:stretch", 150, 150),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:180px;height:110px;
                grid-template:{row} 10px / 180px">
                <canvas width="60" height="150" style="writing-mode:vertical-rl;{sizing}"
                    data-expected-height="{height}"></canvas>
                <div style="width:10px;height:10px" data-offset-y="{next}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_replaced_orthogonal_item_keeps_its_intrinsic_minimum_while_sizing_rows() {
    admit(
        r#"<div id="t" style="position:relative;display:grid;width:190px;
            grid-template:auto 10px / 180px 10px">
            <canvas width="40" height="120" style="writing-mode:vertical-rl;height:20px;
                min-height:min-content;max-height:stretch"
                data-expected-width="40" data-expected-height="120"></canvas>
            <div style="height:10px;width:10px"></div>
            <div data-offset-y="120"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn an_orthogonal_max_content_preference_contributes_its_minimum_with_margins() {
    admit(
        r#"<div id="t" style="position:relative;display:grid;width:180px;
            grid-template-rows:auto 10px;align-items:stretch">
            <div style="display:grid;writing-mode:vertical-rl;aspect-ratio:2;
                width:stretch;height:max-content;min-height:stretch;max-height:100px;margin:5%"
                data-expected-width="178" data-expected-height="89">
                <div style="height:35px"></div>
            </div>
            <div style="height:10px" data-expected-width="198" data-offset-y="109"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn only_an_automatic_margin_disables_stretch_during_orthogonal_column_review() {
    for (edges, column, row) in [
        ("margin:5%", 198, 109),
        ("margin-bottom:auto;padding:8%", 180, 104),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:190px;
                grid-template:auto 10px / auto 10px">
                <div style="writing-mode:vertical-rl;aspect-ratio:2;
                    max-height:stretch;min-height:min-content;{edges}">
                    <div style="height:35px;width:20px"></div>
                </div>
                <div style="height:10px;width:10px" data-offset-x="{column}"></div>
                <div style="height:1px;width:1px" data-offset-y="{row}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_replaced_items_intrinsic_inline_sizes_follow_transferred_stretch_limits() {
    for (sizing, width, height) in [
        (
            "max-height:stretch;width:stretch;max-width:max-content",
            33,
            100,
        ),
        (
            "aspect-ratio:2;min-height:stretch;width:20px;min-width:min-content",
            200,
            100,
        ),
        (
            "writing-mode:vertical-rl;aspect-ratio:2;max-width:stretch;height:min-content",
            180,
            90,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;width:180px;height:100px;grid-template:100px / 180px">
                <canvas width="40" height="120" style="{sizing}"
                    data-expected-width="{width}" data-expected-height="{height}"></canvas>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_intrinsic_block_preference_keeps_its_content_minimum() {
    for display in ["block", "flex", "grid"] {
        for (preference, limit, row, width) in [
            ("max-content", "max-width:stretch", 40, 60),
            ("max-content", "", 40, 60),
            ("min-content", "max-width:stretch", 180, 90),
            ("fit-content", "min-height:stretch", 40, 60),
            ("max-content", "overflow:hidden", 40, 20),
        ] {
            let page = format!(
                r#"<div id="t" style="display:grid;position:relative;grid-template:{row}px / max-content 10px">
                    <div style="display:{display};writing-mode:vertical-rl;aspect-ratio:1/2;width:{preference};{limit}"
                        data-expected-width="{width}" data-expected-height="{row}">
                        <div style="width:60px;height:40px"></div>
                    </div>
                    <div data-offset-x="{width}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_replaced_grid_item_transfers_the_row_size_to_its_column() {
    for (row, sizing, width, height, column) in [
        ("40px", "min-height:stretch", 60, 40, 60),
        ("100px", "min-height:stretch", 150, 100, 150),
        ("60%", "min-height:stretch", 90, 60, 90),
        ("20px", "max-height:stretch", 30, 20, 30),
        ("130px", "height:stretch", 195, 130, 195),
        ("auto", "min-height:stretch", 150, 100, 60),
        ("1fr", "height:stretch", 150, 100, 60),
        ("auto", "min-height:100%", 150, 100, 150),
        ("40px", "min-height:100%", 60, 40, 60),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;height:100px;grid-template:{row} / max-content 10px">
                <canvas width="60" height="40" style="width:max-content;{sizing}"
                    data-expected-width="{width}" data-expected-height="{height}"></canvas>
                <div data-offset-x="{column}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_replaced_column_uses_fixed_row_maxima_and_the_gaps_between_them() {
    for (rows, height, sizing, width, column) in [
        ("minmax(auto,90px)", "100px", "min-height:stretch", 135, 135),
        (
            "minmax(60px,120px)",
            "100px",
            "min-height:stretch",
            150,
            180,
        ),
        (
            "30px 36px",
            "120px",
            "height:stretch;grid-row:span 2",
            105,
            105,
        ),
        ("minmax(60px,1fr)", "auto", "height:stretch", 90, 90),
        ("minmax(60px,auto)", "auto", "height:stretch", 90, 60),
        ("60%", "auto", "height:stretch;margin:5%", 31, 69),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;place-content:start;width:180px;
                    height:{height};grid-template:{rows} / max-content 15px;row-gap:4px">
                <canvas width="60" height="40" style="width:max-content;{sizing}" data-expected-width="{width}"></canvas>
                <div style="width:15px;height:20px" data-offset-x="{column}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_replaced_grid_item_fits_stretched_alignment_on_the_assigned_axis() {
    for (alignment, sizing, width, column) in [
        ("start stretch", "max-width:min-content", 60, 60),
        ("stretch start", "max-width:min-content", 150, 150),
        ("normal", "max-width:min-content", 150, 60),
        ("normal", "width:stretch;height:50%", 150, 150),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;place-content:start;width:180px;
                    height:100px;grid-template:1fr / max-content 15px">
                <canvas width="60" height="40" style="place-self:{alignment};min-height:stretch;{sizing}"
                    data-expected-width="{width}" data-expected-height="100"></canvas>
                <div style="width:15px;height:20px" data-offset-x="{column}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn normal_alignment_preserves_an_orthogonal_replaced_items_natural_size() {
    for (alignment, limit, width, height) in [
        ("normal", "max-height:stretch", 60, 40),
        ("normal", "min-height:50%", 68, 45),
        ("normal", "min-height:stretch", 135, 90),
        ("stretch start", "max-height:stretch", 135, 90),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;place-content:start;
                    width:180px;height:100px;grid-template:90px / max-content 15px">
                <canvas width="60" height="40" style="writing-mode:vertical-rl;place-self:{alignment};{limit}"
                    data-expected-width="{width}" data-expected-height="{height}"></canvas>
                <div style="width:15px;height:20px" data-offset-x="{width}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_grid_container_fits_its_stretched_width_to_the_float_band_and_intrinsic_bounds() {
    for (rule, content, width, height, x, y) in [
        ("height:40px;min-width:min-content", 30, 150, 40, 50, 0),
        ("height:40px;min-width:min-content", 220, 220, 40, 0, 35),
        ("height:40px;max-width:max-content", 30, 30, 40, 50, 0),
        ("height:40px;max-width:max-content", 220, 150, 40, 50, 0),
        (
            "height:40px;min-width:min-content;padding:5%;border:2px solid",
            30,
            150,
            64,
            50,
            0,
        ),
        (
            "height:40px;max-width:max-content;aspect-ratio:2",
            220,
            80,
            40,
            50,
            0,
        ),
        (
            "height:stretch;min-width:min-content;aspect-ratio:2",
            30,
            260,
            130,
            0,
            35,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;width:200px;height:130px">
                <div style="float:left;width:50px;height:35px"></div>
                <div style="display:grid;width:stretch;{rule}" data-expected-width="{width}"
                    data-expected-height="{height}" data-offset-x="{x}" data-offset-y="{y}">
                    <div style="width:{content}px;height:20px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_vertical_grid_fits_intrinsic_limits_with_the_containing_inline_padding_basis() {
    for (rule, content, width, height, x) in [
        ("min-height:min-content;margin:5%", 30, 60, 130, 10),
        ("min-height:min-content;margin:5%", 190, 60, 190, 10),
        (
            "max-height:max-content;padding:5%;border:2px solid",
            190,
            84,
            130,
            0,
        ),
        ("max-height:max-content;aspect-ratio:2", 190, 60, 30, 0),
    ] {
        for mode in ["vertical-rl", "vertical-lr"] {
            let page = format!(
                r#"<div id="t" style="position:relative;width:200px;height:130px">
                    <div style="display:grid;writing-mode:{mode};width:60px;height:stretch;{rule}"
                        data-expected-width="{width}" data-expected-height="{height}"
                        data-offset-x="{x}" data-offset-y="0">
                        <div style="height:{content}px;width:20px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_grids_stretch_maximum_caps_the_larger_of_its_ratio_and_content_minimum() {
    for (content, width) in [(30, 80), (140, 140), (220, 150)] {
        let page = format!(
            r#"<div id="t" style="position:relative;width:200px;height:130px">
                <div style="float:left;width:50px;height:35px"></div>
                <div style="display:grid;width:max-content;max-width:stretch;height:40px;aspect-ratio:2"
                    data-expected-width="{width}" data-expected-height="40" data-offset-x="50" data-offset-y="0">
                    <div style="width:{content}px;height:20px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_floating_grid_fits_an_automatic_width_before_applying_intrinsic_limits() {
    for (rule, width, x) in [
        ("float:left;min-width:max-content", 97, 3),
        (
            "float:right;min-width:min-content;max-width:stretch",
            97,
            80,
        ),
        ("float:left;width:stretch;min-width:max-content", 174, 3),
        ("min-width:max-content", 174, 3),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;width:180px">
                <div style="display:grid;{rule};margin:3px;grid:50px / minmax(10px,1fr) minmax(10px,4fr);
                        grid-column-gap:33px;border:5px dashed;padding:2px"
                    data-expected-width="{width}" data-expected-height="64" data-offset-x="{x}">
                    <div></div><div></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn orthogonal_grid_endpoints_set_the_column_before_stretch_resolves_its_margins() {
    for (natural_height, width, minimum, column, row, w, h, margin) in [
        (60, "min-content", "0", 160, 160, 128, 128, 16),
        (60, "max-content", "1px", 160, 160, 128, 128, 16),
        (60, "fit-content", "0", 100, 160, 140, 140, 10),
        (60, "fit-content", "min-content", 100, 160, 140, 140, 10),
        (40, "max-content", "0", 240, 160, 168, 112, 24),
        (40, "min-content", "stretch", 240, 176, 192, 128, 24),
        (40, "fit-content", "stretch", 100, 160, 210, 140, 10),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;width:100px;height:160px">
                <canvas width="60" height="{natural_height}" style="grid-row:1;grid-column:1;
                        writing-mode:vertical-rl;width:{width};min-width:{minimum};height:stretch;margin:10%"
                    data-expected-width="{w}" data-expected-height="{h}"
                    data-offset-x="{margin}" data-offset-y="{margin}"></canvas>
                <div style="grid-row:1;grid-column:1"
                    data-expected-width="{column}" data-expected-height="{row}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_fixed_row_maximum_caps_the_intrinsic_measurement_when_columns_stay_the_same() {
    for (canvas, grid, columns, width, offset) in [
        (
            "width:min-content;min-height:40%;margin:10%",
            "fit-content",
            "auto 10px",
            10,
            60,
        ),
        (
            "writing-mode:vertical-rl;width:max-content;min-height:40%;margin:4px",
            "180px",
            "max-content auto",
            112,
            68,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;width:{grid};grid-template:minmax(auto,40px) / {columns}">
                <canvas width="60" height="40" style="{canvas}"></canvas>
                <div style="height:stretch" data-expected-height="40" data-expected-width="{width}" data-offset-x="{offset}">
                    <div style="width:12px;height:16px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_grids_intrinsic_width_precedes_stretch_in_flexible_and_cyclic_rows() {
    for width in ["min-content", "max-content", "fit-content"] {
        for (sizing, rows, rule, grid, column) in [
            ("", "1fr", "margin:10%", 72, 78),
            ("", "100% auto", "padding:3%", 72, 65),
            ("min-height:100px", "50%", "margin:4px", 80, 146),
            ("height:80px", "50%", "margin:4px", 68, 56),
            ("height:80px", "auto", "margin:4px", 80, 68),
            ("", "100px", "", 162, 150),
        ] {
            let page = format!(
                r#"<div id="t" style="display:grid;position:relative;width:{width};{sizing};
                        grid-template:{rows} / max-content 12px" data-expected-width="{grid}">
                    <canvas width="60" height="40" style="height:stretch;{rule}"></canvas>
                    <div style="width:12px;height:16px" data-offset-x="{column}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn percentage_columns_use_the_grid_width_before_a_replaced_item_stretches() {
    admit(
        r#"<div id="t" style="display:grid;position:relative;width:min-content;grid-template:60% / 30% auto"
                data-expected-width="72" data-expected-height="16">
            <canvas width="60" height="40" style="max-width:stretch;align-self:stretch"
                data-expected-width="14" data-expected-height="10"></canvas>
            <div data-expected-width="50" data-expected-height="10" data-offset-x="22">
                <div style="width:12px;height:16px"></div>
            </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn a_row_dependent_grid_column_can_supply_stretch_to_its_neighbor() {
    for (columns, peer, width, offset) in [
        (
            "max-content auto",
            "writing-mode:vertical-rl;height:stretch",
            132,
            120,
        ),
        (
            "max-content 12px",
            "writing-mode:vertical-rl;height:stretch",
            72,
            60,
        ),
        ("max-content auto", "height:stretch", 72, 60),
        (
            "max-content auto",
            "aspect-ratio:2;min-height:stretch",
            280,
            120,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;position:relative;width:min-content;height:80px;
                    grid-template:auto / {columns}" data-expected-width="{width}">
                <canvas width="60" height="40" style="height:stretch"></canvas>
                <div style="{peer}" data-offset-x="{offset}">
                    <div style="width:12px;height:16px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}
