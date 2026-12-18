use super::*;

mod block;
mod flex;
mod grid;
mod replay;

#[test]
fn a_replaced_items_intrinsic_block_limits_use_its_assigned_inline_size() {
    for (parent, sizing, [w, h], [width, height]) in [
        (
            "flex;flex-direction:column",
            "width:stretch;max-height:min-content",
            [60, 30],
            [180, 90],
        ),
        (
            "flex;align-items:start",
            "flex:none;width:100px;max-height:min-content",
            [40, 120],
            [100, 300],
        ),
        (
            "flex;align-items:start",
            "flex:none;width:100px;aspect-ratio:2;min-height:fit-content",
            [40, 120],
            [100, 50],
        ),
        (
            "grid;grid-template:100px / 180px",
            "align-self:stretch;width:100px;aspect-ratio:2;max-height:min-content",
            [40, 120],
            [100, 50],
        ),
        (
            "grid;place-items:stretch;grid-template:100px / 180px",
            "writing-mode:vertical-rl;max-width:fit-content",
            [40, 120],
            [33, 100],
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="display:{parent};width:180px;height:100px">
                <canvas width="{w}" height="{h}" style="{sizing}"
                    data-expected-width="{width}" data-expected-height="{height}"></canvas>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_replaced_item_fits_its_inline_bounds_before_transferring_the_block_limit() {
    admit(
        r#"<div id="t" style="position:relative;display:flex;flex-direction:column;width:180px;height:200px">
            <canvas width="150" height="60" style="aspect-ratio:1/2;width:50%;
                min-width:min-content;max-width:fit-content;min-height:min-content;max-height:min-content"
                data-expected-width="150" data-expected-height="300"></canvas>
            <div style="width:10px;height:10px;flex:none" data-offset-y="300"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn an_authored_ratio_uses_the_natural_inline_size_for_an_indefinite_transfer() {
    for (limit, width, height) in [("max", 50, 100), ("min", 60, 120)] {
        let page = format!(
            r#"<div id="t" style="display:flex;width:180px;height:100px">
                <canvas width="60" height="30" style="aspect-ratio:1/2;flex:none;
                    height:stretch;{limit}-height:min-content"
                    data-expected-width="{width}" data-expected-height="{height}"></canvas>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn positioned_stretch_keeps_percentages_and_ratios_independent_of_insets() {
    for parent in ["block", "grid", "flex"] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:{parent};width:120px;height:100px">
            <div style="position:absolute;left:13px;top:15px;min-width:stretch;min-height:stretch;
                margin:3px 5px" data-expected-width="97" data-expected-height="79">
                <div style="width:11px;height:12px"></div></div>
            <div style="position:absolute;inset:10%;width:stretch;aspect-ratio:1;margin:3px 5px"
                data-expected-width="86" data-expected-height="86"></div>
            <div style="position:absolute;inset:10%;width:100%;max-width:stretch;
                height:50%;padding:5%;box-sizing:border-box"
                data-expected-width="96" data-expected-height="50">
                <div style="width:100%;height:100%" data-expected-width="84" data-expected-height="38"></div>
            </div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn intrinsic_limits_on_both_axes_start_from_the_natural_inline_size() {
    for (sizing, width, height) in [
        ("width:stretch;max-width:min-content;max-height:min-content", 60, 40),
        ("width:stretch;max-width:min-content;min-height:min-content", 150, 100),
        ("width:30px;min-width:min-content;max-height:min-content", 60, 40),
        ("width:stretch;max-width:min-content;max-height:min-content;writing-mode:vertical-rl;aspect-ratio:2", 80, 40),
    ] {
        let page = format!(
            r#"<div id="t" style="width:180px;height:100px">
                <canvas width="60" height="40" style="display:block;height:stretch;{sizing}"
                    data-expected-width="{width}" data-expected-height="{height}"></canvas>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_natural_ratio_transfers_the_constrained_inline_size_into_block_limits() {
    for host in [
        "block",
        "flex;flex-direction:column;align-items:start",
        "grid;grid-template:100px / 180px",
    ] {
        for (bound, width, height) in [("min-width:stretch", 180, 100), ("max-width:40px", 40, 27)]
        {
            let page = format!(
                r#"<div id="t" style="display:{host};width:180px;height:100px">
                    <canvas width="60" height="40" style="display:block;{bound};height:stretch;max-height:min-content"
                        data-expected-width="{width}" data-expected-height="{height}"></canvas>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn intrinsic_minima_win_over_smaller_maxima_during_ratio_transfer() {
    for (sizing, width, height) in [
        ("width:40px;height:max-content;max-width:fit-content;min-height:min-content;max-height:stretch", 40, 120),
        ("width:stretch;min-width:min-content;max-width:20px;height:stretch;max-height:max-content", 33, 100),
        ("width:stretch;max-width:fit-content;min-height:150px;max-height:min-content;height:stretch", 50, 150),
    ] {
        let page = format!(
            r#"<div id="t" style="width:180px;height:100px">
                <canvas width="40" height="120" style="display:block;{sizing}"
                    data-expected-width="{width}" data-expected-height="{height}"></canvas>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn intrinsic_limits_clamp_the_positioned_stretch_target() {
    for display in ["block", "flex", "grid"] {
        let short_row = if display == "grid" { 80 } else { 20 };
        for (property, limit, small, large) in [
            ("min", "min-content", [100, 80], [150, 120]),
            ("max", "max-content", [40, short_row], [100, 80]),
        ] {
            for (w, h, [width, height]) in [(40, 20, small), (150, 120, large)] {
                let page = format!(
                    r#"<div id="t" style="position:relative;display:grid;width:120px;height:100px">
                        <div style="position:absolute;display:{display};left:10px;top:10px;bottom:10px;
                            width:50px;{property}-height:{limit}" data-expected-height="{height}">
                            <div style="width:{w}px;height:{h}px"></div></div>
                        <div style="position:absolute;display:{display};left:10px;right:10px;top:10px;
                            justify-self:stretch;height:20px;{property}-width:{limit}" data-expected-width="{width}">
                            <div style="width:{w}px;height:15px"></div></div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn positioned_stretch_maxima_preserve_definite_sizes_and_intrinsic_minima() {
    for display in ["block", "flex", "grid"] {
        for (preferred, content, height) in
            [(105, 40, 80), (105, 95, 95), (105, 105, 105), (35, 40, 40)]
        {
            let page = format!(
                r#"<div id="t" style="position:relative;width:180px;height:120px">
                    <div style="position:absolute;display:{display};inset:20px;height:{preferred}px;
                        min-height:min-content;max-height:stretch" data-expected-height="{height}">
                        <div style="width:165px;height:{content}px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
        for (preferred, content, width) in [(105, 40, 105), (165, 105, 140), (165, 165, 165)] {
            let page = format!(
                r#"<div id="t" style="position:relative;width:180px;height:120px">
                    <div style="position:absolute;display:{display};inset:20px;width:{preferred}px;
                        min-width:min-content;max-width:stretch" data-expected-width="{width}">
                        <div style="width:{content}px;height:105px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn positioned_intrinsic_limits_fit_an_automatic_ratio_height_after_the_width() {
    for parent in ["block", "grid", "flex"] {
        for (size, width, height) in [
            ("width:100%", 180, 90),
            ("width:max-content;min-width:180px", 180, 90),
            ("width:100%;height:max-content", 180, 90),
            ("width:60px", 60, 30),
            ("width:60px;align-self:stretch", 60, 80),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:{parent};width:180px;height:100px">
                    <div style="position:absolute;inset:10px;aspect-ratio:2;{size};
                        min-height:min-content;max-height:stretch"
                        data-expected-width="{width}" data-expected-height="{height}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn positioned_intrinsic_block_bounds_transfer_the_used_inline_size() {
    for display in ["flex", "grid", "block"] {
        for (rule, width, height) in [
            ("max-height:max-content", 240, 120),
            ("width:80px;max-height:min-content", 80, 40),
            ("width:80px;max-height:fit-content;padding:10px", 100, 60),
            ("width:300px;min-height:min-content", 300, 150),
            ("width:80px;max-height:max-content;min-height:70px", 80, 70),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;width:180px;height:120px">
                    <div style="position:absolute;display:{display};aspect-ratio:2;height:stretch;{rule}"
                        data-expected-width="{width}" data-expected-height="{height}"></div>
                    <div style="position:absolute;display:{display};aspect-ratio:2;top:0;bottom:0;
                        align-self:stretch;max-height:max-content;max-width:100px"
                        data-expected-width="100" data-expected-height="50">
                        <div style="width:250px;height:180px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_positioned_ratio_uses_the_space_around_its_static_block_position() {
    for (before, alignment, width, height, x, y) in [
        (0, "center", 30, 0, 0, 0),
        (30, "center;justify-self:center", 60, 60, 60, 0),
        (75, "center", 70, 70, 0, 40),
        (75, "end", 75, 75, 0, 0),
        (30, "start", 80, 80, 0, 30),
        (30, "center;top:10px", 100, 100, 0, 10),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;width:180px;height:110px">
                <div style="height:{before}px"></div>
                <div style="position:absolute;align-self:{alignment};aspect-ratio:1;
                    width:min-content;height:stretch" data-expected-width="{width}"
                    data-expected-height="{height}" data-offset-x="{x}" data-offset-y="{y}">
                    <div style="width:30px;height:20px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn block_static_alignment_uses_the_containing_blocks_writing_direction_and_space() {
    for (mode, alignment, width, height, x, y) in [
        ("horizontal-tb", "safe center", "30px", "50px", 5, 5),
        ("horizontal-tb", "center", "30px", "50px", 5, -13),
        ("vertical-rl", "safe end", "30px", "50px", 115, 5),
        ("vertical-rl", "center", "30px", "50px", 123, 5),
        ("vertical-lr", "center", "stretch", "stretch", 5, 5),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;writing-mode:{mode};width:150px;height:110px">
                <div style="width:12px;height:12px"></div>
                <div style="position:absolute;align-self:{alignment};width:{width};height:{height};margin:5px"
                    data-offset-x="{x}" data-offset-y="{y}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn orthogonal_static_alignment_reads_overflow_safety_in_the_childs_axes() {
    for (align, justify, x, y) in [
        ("center", "safe center", -20, 0),
        ("safe center", "center", 0, -42),
        ("end", "safe end", -40, 0),
        ("safe end", "end", 0, -95),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;width:80px;height:70px">
                <div style="width:15px;height:10px"></div>
                <div style="position:absolute;writing-mode:vertical-rl;width:120px;height:105px;
                    align-self:{align};justify-self:{justify}" data-offset-x="{x}" data-offset-y="{y}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_grid_supplies_static_alignment_only_where_both_insets_are_auto() {
    for (rule, width, height, x, y) in [
        ("inset:10px", 180, 80, 10, 10),
        ("inset:10px;place-self:center", 30, 10, 85, 45),
        ("inset:auto 10px", 180, 10, 10, 45),
        ("inset:10px auto", 30, 80, 85, 10),
        ("inset:auto", 30, 10, 85, 45),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;place-items:center;width:200px;height:100px">
                <div style="position:absolute;{rule}" data-expected-width="{width}"
                    data-expected-height="{height}" data-offset-x="{x}" data-offset-y="{y}">
                    <div style="width:30px;height:10px"></div>
                </div>
                <canvas width="40" height="20" style="position:absolute;inset:10px"
                    data-offset-x="10" data-offset-y="10" data-expected-width="40" data-expected-height="20"></canvas>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn positioned_grid_block_limits_include_track_stretch() {
    for (row, align, height) in [
        ("auto", "normal", 80),
        ("auto", "start", 20),
        ("1fr", "start", 80),
        ("30px", "normal", 30),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:100px;height:100px">
                <div style="position:absolute;display:grid;top:10px;bottom:10px;left:10px;width:50px;
                    max-height:max-content;height:stretch;grid-template-rows:{row};align-content:{align}"
                    data-expected-height="{height}"><div style="width:40px;height:20px"></div></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn positioned_intrinsic_minima_win_over_smaller_maxima() {
    for display in ["grid", "block", "flex"] {
        for (maximum, content, expected) in
            [("35px", 20, 35), ("35px", 49, 49), ("stretch", 133, 133)]
        {
            let page = format!(
                r#"<div id="t" style="position:relative;display:grid;width:120px;height:100px">
                    <div style="position:absolute;display:{display};inset:10px;width:60px;height:stretch;
                        min-height:min-content;max-height:{maximum}" data-expected-height="{expected}">
                        <div style="width:10px;height:{content}px"></div></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn negative_inset_space_is_floored_before_applying_margins() {
    for parent in ["block", "flex", "grid"] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:{parent};width:120px;height:100px">
                <div style="position:absolute;inset:70px;margin:-15px;width:stretch;height:stretch"
                    data-expected-width="30" data-expected-height="30" data-offset-x="55" data-offset-y="55"></div>
                <div style="position:absolute;left:130px;top:110px;margin:-15px;
                    width:0;height:0;min-width:stretch;min-height:stretch"
                    data-expected-width="30" data-expected-height="30" data-offset-x="115" data-offset-y="95"></div>
                <canvas style="position:absolute;inset:70px;margin:-15px;place-self:center;
                    width:200px;height:200px;max-width:stretch;max-height:stretch"
                    data-expected-width="30" data-expected-height="30" data-offset-x="55" data-offset-y="55"></canvas>
            </div>"#
        );
        admit(&page, CHECK);
        let rtl = format!(
            r#"<div id="t" style="position:relative;display:{parent};width:120px;height:100px;direction:rtl">
                <div style="position:absolute;inset:70px 65px 60px 90px;margin:-15px;
                    place-self:center;width:stretch;height:stretch"
                    data-expected-width="30" data-expected-height="30" data-offset-x="40" data-offset-y="55"></div>
            </div>"#
        );
        admit(&rtl, CHECK);
    }
}

#[test]
fn positioned_orthogonal_stretch_separates_sizing_margins_from_offsets() {
    for parent in ["grid", "block", "flex"] {
        let images = format!(
            r#"<div id="t" style="position:relative;display:{parent};width:200px;height:300px">
                <img src="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 2 1'/%3E"
                    style="position:absolute;writing-mode:vertical-rl;left:0;top:0;bottom:0;margin:5%"
                    data-expected-width="540" data-expected-height="270" data-offset-x="10" data-offset-y="10">
                <img src="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='40' height='20'/%3E"
                    style="position:absolute;writing-mode:vertical-rl;left:0;top:0;right:0;margin:5%;justify-self:stretch"
                    data-expected-width="170" data-expected-height="85" data-offset-x="10" data-offset-y="10">
            </div>"#
        );
        admit(&images, CHECK);
        for size in [
            "width:stretch;height:stretch",
            "width:0;height:0;min-width:stretch;min-height:stretch",
            "width:200px;height:200px;max-width:stretch;max-height:stretch",
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:{parent};width:200px;height:100px">
                    <canvas style="position:absolute;writing-mode:vertical-rl;margin:10%;{size}"
                        data-expected-width="180" data-expected-height="80" data-offset-x="20" data-offset-y="20"></canvas>
                    <canvas style="position:absolute;writing-mode:vertical-rl;inset:5px;margin:10%;{size}"
                        data-expected-width="170" data-expected-height="70" data-offset-x="25" data-offset-y="25"></canvas>
                    <div style="position:absolute;writing-mode:vertical-rl;inset:5px;margin:10%;{size}"
                        data-expected-width="150" data-expected-height="50" data-offset-x="25" data-offset-y="25"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn orthogonal_intrinsic_sizes_use_the_child_axis_before_the_final_padding_floor() {
    for display in ["block", "grid", "flex"] {
        for keyword in ["min-content", "max-content", "fit-content"] {
            let page = format!(
                r#"<div id="t" style="position:relative;width:180px;height:120px">
                    <div style="position:absolute;display:{display};inset:0;writing-mode:vertical-rl;
                        padding:10%;inline-size:{keyword};block-size:stretch"
                        data-expected-width="180" data-expected-height="49">
                        <div style="width:40px;height:25px"></div>
                    </div>
                    <div style="position:absolute;display:{display};inset:0;writing-mode:vertical-rl;
                        padding:10%;inline-size:{keyword};block-size:stretch"
                        data-expected-width="180" data-expected-height="36"></div>
                    <div style="position:relative;writing-mode:vertical-lr;width:180px;height:120px">
                        <div style="position:absolute;display:{display};inset:0;writing-mode:horizontal-tb;
                            padding:10%;inline-size:{keyword};block-size:stretch"
                            data-expected-width="36" data-expected-height="120"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn orthogonal_positioned_padding_uses_the_containing_inline_size() {
    for display in ["block", "grid", "flex"] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:{display};width:200px;height:300px">
                <div style="position:absolute;display:{display};writing-mode:vertical-rl;
                    top:0;bottom:0;left:0;height:stretch;width:20px;padding:10% 0;max-height:150px"
                    data-expected-width="20" data-expected-height="190"></div>
                <div style="position:absolute;display:{display};writing-mode:vertical-rl;
                    width:20%;height:30%;padding:10%" data-expected-width="80" data-expected-height="130"></div>
                <div style="position:absolute;display:{display};writing-mode:vertical-rl;
                    width:stretch;aspect-ratio:2;padding:10%" data-expected-width="200"
                    data-expected-height="130"></div>
                <canvas style="position:absolute;writing-mode:vertical-rl;inset:5px;
                    height:stretch;aspect-ratio:2;padding:10%" data-expected-width="540"
                    data-expected-height="290" data-offset-x="5" data-offset-y="5"></canvas>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn transferred_stretch_limits_use_the_containing_inline_margin_basis() {
    for display in ["block", "flex", "grid"] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:{display};width:200px;height:300px">
                <div style="position:absolute;writing-mode:vertical-rl;top:10px;left:10px;
                    aspect-ratio:2;min-width:stretch;margin:5%" data-expected-width="180" data-expected-height="90"></div>
                <div style="position:absolute;writing-mode:vertical-rl;top:10px;left:10px;
                    aspect-ratio:2;width:stretch;margin:5%" data-expected-width="170" data-expected-height="80"></div>
                <div style="position:absolute;writing-mode:vertical-rl;top:10px;left:10px;
                    aspect-ratio:2;max-width:stretch;margin:5%" data-expected-width="170" data-expected-height="80">
                    <div style="width:200px;height:250px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
        let vertical = format!(
            r#"<div id="t" style="position:relative;display:{display};writing-mode:vertical-rl;width:200px;height:300px">
                <div style="position:absolute;writing-mode:horizontal-tb;top:10px;right:10px;
                    aspect-ratio:1/2;min-height:stretch;margin:5%" data-expected-width="135" data-expected-height="270"></div>
            </div>"#
        );
        admit(&vertical, CHECK);
    }
}

#[test]
fn positioned_ratio_transfer_distinguishes_stretch_bounds_from_preferred_size() {
    for display in ["grid", "flex", "block"] {
        for (sizing, width, height) in [
            ("min-height:stretch", 200, 100),
            ("height:stretch", 180, 90),
            ("inset:10px;width:stretch;min-width:min-content", 160, 80),
            ("inset:10px;width:stretch;max-width:max-content", 100, 50),
            ("inset:10px;min-width:stretch", 100, 50),
            ("min-height:stretch;height:50px", 200, 90),
            ("min-height:stretch;width:30px", 30, 90),
            (
                "inset:-10px;min-height:stretch;min-width:min-content",
                240,
                120,
            ),
            ("top:-10px;min-height:stretch;max-height:80px", 200, 110),
            ("min-height:stretch;max-width:90px", 90, 90),
            ("min-height:stretch;bottom:10px", 200, 100),
            ("min-height:stretch;left:10px;right:10px", 200, 100),
            ("max-height:stretch;height:130px;top:-10px", 200, 110),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:{display};width:120px;height:100px">
                    <div style="position:absolute;display:{display};top:10px;aspect-ratio:2;{sizing}"
                        data-expected-width="{width}" data-expected-height="{height}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn positioned_alignment_stretches_only_an_automatic_block_size() {
    for display in ["block", "flex", "grid"] {
        for (size, width, height) in [
            ("height:min-content", 162, 81),
            ("height:max-content;max-width:stretch", 162, 81),
            ("height:fit-content", 162, 81),
            ("height:auto", 216, 108),
            ("height:40px", 80, 40),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:{display};width:180px;height:120px">
                    <div style="position:absolute;display:{display};inset:5%;aspect-ratio:2;align-self:stretch;{size}"
                        data-expected-width="{width}" data-expected-height="{height}" data-offset-x="9" data-offset-y="6">
                        <div style="width:63px;height:24px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn positioned_ratio_minimum_keeps_the_border_and_padding() {
    for display in ["block", "grid", "flex"] {
        for minimum in ["min-content", "max-content", "fit-content"] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:{display};width:200px;height:120px">
                    <div style="position:absolute;display:{display};height:40px;max-height:stretch;
                        aspect-ratio:1/4;min-width:{minimum};padding:10px;box-sizing:border-box"
                        data-expected-width="20" data-expected-height="40"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn positioned_ratio_content_minimum_depends_on_the_axis_that_fits() {
    for display in ["block", "grid", "flex"] {
        for (style, width, height) in [
            ("inset:10px;height:min-content;min-height:stretch", 200, 100),
            (
                "inset:10px;min-height:stretch;min-width:min-content",
                200,
                100,
            ),
            (
                "top:10px;bottom:10px;min-height:stretch;width:30px",
                280,
                140,
            ),
            ("inset:10px;height:stretch;min-width:0", 160, 80),
            ("inset:10px;height:stretch", 280, 80),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:{display};width:120px;height:100px">
                    <div style="position:absolute;display:{display};aspect-ratio:2;{style}"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:280px;height:10px"></div></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn positioned_stretch_sets_the_height_for_intrinsic_width_measurement() {
    for display in ["block", "grid", "flex"] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:{display};width:120px;height:100px">
            <div style="display:{display};position:absolute;inset:15px 10px;height:stretch;
                aspect-ratio:2;margin:3px 5px;padding:2px" data-expected-width="124"
                data-expected-height="64"><div style="width:11px;height:12px"></div></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn intrinsic_inline_bounds_transfer_definite_limits_on_an_automatic_height() {
    for container in ["flex", "grid"] {
        for (size, bound, block, content, width, height) in [
            ("stretch", "max-width:max-content", "", 0, 0, 0),
            (
                "stretch",
                "max-width:max-content",
                "min-height:stretch",
                0,
                180,
                120,
            ),
            (
                "40px",
                "max-width:max-content",
                "min-height:40px",
                0,
                40,
                40,
            ),
            (
                "stretch",
                "max-width:min-content",
                "min-height:40px",
                0,
                80,
                40,
            ),
            (
                "stretch",
                "min-width:min-content",
                "max-height:40px",
                250,
                180,
                40,
            ),
            (
                "40px",
                "min-width:min-content",
                "min-height:40px",
                0,
                80,
                40,
            ),
        ] {
            let page = format!(
                r#"<div id="t" style="display:{container};align-items:start;width:180px;height:120px;
                grid-template-columns:180px;grid-template-rows:120px">
                <div style="display:flex;aspect-ratio:2;width:{size};{bound};{block}"
                    data-expected-width="{width}" data-expected-height="{height}">
                    <div style="width:{content}px;height:0"></div>
                </div>
            </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_content_based_block_minimum_can_exceed_a_stretch_maximum() {
    for display in ["block", "flex", "grid"] {
        for (container, item, small) in [
            ("", "", 35),
            ("display:flex;align-items:start", "", 35),
            ("display:flex", "", 200),
            ("display:flex;flex-direction:column", "", 35),
            (
                "display:grid;grid-template-rows:200px",
                "align-self:start",
                35,
            ),
            ("display:grid;grid-template-rows:200px", "", 200),
            ("", "position:absolute;top:0", 35),
            ("", "position:absolute;inset:0", 200),
        ] {
            for (content, expected) in [(35, small), (250, 250)] {
                let page = format!(
                    r#"<div id="t" style="position:relative;width:200px;height:200px;{container}">
                        <div style="display:{display};width:50px;min-height:min-content;max-height:stretch;{item}"
                            data-expected-height="{expected}">
                            <div style="width:10px;height:{content}px"></div>
                        </div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn an_intrinsic_minimum_keeps_the_original_percentage_basis_for_descendants() {
    for (container, item) in [
        ("display:flex", ""),
        ("display:grid;grid-template-rows:200px", ""),
        ("", "position:absolute;inset:0"),
    ] {
        for display in [
            "block",
            "flex",
            "flex;align-items:start",
            "flex;flex-direction:column",
        ] {
            let auto = if display == "flex" { 200 } else { 250 };
            for (child, height, inner) in
                [("50%", 200, 100), ("150%", 300, 300), ("auto", auto, auto)]
            {
                let page = format!(
                    r#"<div id="t" style="position:relative;width:200px;height:200px;{container}">
                        <div style="display:{display};width:50px;min-height:min-content;max-height:stretch;{item}"
                            data-expected-height="{height}">
                            <div style="width:10px;height:{child}" data-expected-height="{inner}">
                                <div style="width:5px;height:250px"></div>
                            </div>
                        </div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn intrinsic_block_limits_exclude_an_adjoining_end_margin() {
    for preferred in ["stretch", "120px"] {
        for (rule, minimum, maximum) in [
            ("", 120, 120),
            ("display:flow-root", 140, 100),
            ("padding-bottom:4px", 144, 104),
        ] {
            for (limit, margin, expected) in [
                ("min-height:min-content", 20, minimum),
                ("max-height:max-content", -20, maximum),
            ] {
                let page = format!(
                    r#"<div id="t" style="height:120px">
                        <div style="height:{preferred};{limit};{rule}" data-expected-height="{expected}">
                            <div style="height:120px;margin-bottom:{margin}px"></div>
                        </div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn intrinsic_block_limits_share_the_content_at_the_assigned_height() {
    for (container, item) in [
        ("display:flex", ""),
        ("display:grid;grid-template-rows:200px", ""),
        ("", "position:absolute;inset:0"),
        ("", "height:stretch"),
    ] {
        for display in ["block", "flex"] {
            for (min, child, height, inner) in [
                ("auto", "50%", 100, 100),
                ("min-content", "50%", 100, 100),
                ("min-content", "35px", 35, 35),
                ("120px", "35px", 120, 35),
                ("auto", "150%", 200, 300),
                ("min-content", "150%", 300, 300),
            ] {
                let page = format!(
                    r#"<div id="t" style="position:relative;width:200px;height:200px;{container}">
                        <div style="display:{display};width:50px;min-height:{min};max-height:max-content;{item}"
                            data-expected-height="{height}">
                            <div style="width:10px;height:{child}" data-expected-height="{inner}"></div>
                        </div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn orthogonal_blocks_keep_the_inline_offer_and_use_the_parent_width_for_edges() {
    for (limits, edges, width, height, x) in [
        (
            "height:stretch;min-height:min-content",
            "margin:4px",
            60,
            100,
            4,
        ),
        (
            "height:0;min-height:stretch",
            "margin:5%;padding:5%",
            78,
            100,
            9,
        ),
        (
            "height:stretch;max-height:max-content",
            "margin:4px;padding:5%",
            78,
            58,
            4,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;width:180px;height:100px">
                <div style="writing-mode:vertical-rl;{limits};{edges}"
                    data-expected-width="{width}" data-expected-height="{height}" data-offset-x="{x}">
                    <div style="height:40px;width:60px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn stretch_fits_between_float_edges_and_keeps_the_containing_percentage_basis() {
    for (side, rule, width, x, y) in [
        ("left", "width:stretch;min-width:min-content", 150, 50, 0),
        ("left", "width:0;min-width:stretch;margin:5%", 140, 50, 0),
        (
            "right",
            "width:100%;max-width:stretch;margin:4px",
            146,
            4,
            0,
        ),
        ("left", "width:stretch;min-width:80%", 200, 0, 25),
        (
            "left",
            "width:stretch;justify-self:start;min-width:min-content",
            150,
            50,
            0,
        ),
        (
            "left",
            "width:stretch;justify-self:center;margin:4px",
            192,
            4,
            25,
        ),
        (
            "right",
            "width:stretch;justify-self:center;margin:4px",
            146,
            2,
            0,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;width:200px">
                <div style="float:{side};width:50px;height:25px"></div>
                <div style="display:flow-root;height:30px;{rule}"
                    data-expected-width="{width}" data-offset-x="{x}" data-offset-y="{y}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn aligned_boxes_fit_their_content_to_each_float_band() {
    for display in ["flow-root", "flex", "grid"] {
        for (align, bounds, content, width, x, y) in [
            ("start", "max-width:stretch", 30, 30, 50, 0),
            ("center", "max-width:stretch", 30, 30, 100, 0),
            ("start", "max-width:stretch", 145, 130, 50, 0),
            ("start", "min-width:stretch;max-width:60px", 30, 130, 50, 0),
            (
                "start",
                "max-width:stretch;min-width:140px",
                145,
                145,
                0,
                60,
            ),
            ("start", "max-width:stretch;aspect-ratio:2", 30, 40, 50, 0),
            (
                "stretch",
                "max-width:stretch;aspect-ratio:2",
                30,
                130,
                50,
                0,
            ),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;width:180px">
                    <div style="float:left;width:50px;height:60px"></div>
                    <div style="display:{display};justify-self:{align};height:20px;{bounds}"
                        data-expected-width="{width}" data-expected-height="20" data-offset-x="{x}" data-offset-y="{y}">
                        <div style="width:{content}px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn the_aligned_border_box_determines_whether_to_try_the_next_float_band() {
    admit(
        r#"<div id="t" style="position:relative;width:180px">
            <div style="float:right;width:50px;height:60px"></div>
            <div style="display:grid;justify-self:center;min-width:stretch;
                    margin-left:40px;margin-right:20px;height:20px"
                data-expected-width="110" data-offset-x="20" data-offset-y="0">
                <div style="width:110px"></div>
            </div>
        </div>"#,
        CHECK,
    );
    admit(
        r#"<div id="t" style="position:relative;width:180px">
            <div style="float:left;width:50px;height:60px"></div>
            <div style="float:right;width:90px;height:30px"></div>
            <div style="display:flow-root;justify-self:start;min-width:110px;max-width:stretch;height:15px"
                data-expected-width="125" data-offset-x="50" data-offset-y="30">
                <div style="width:125px"></div>
            </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn floats_choose_their_band_and_side_after_applying_intrinsic_limits() {
    for (display, side, limit, width, x, y) in [
        ("grid", "left", "min-width:max-content", 174, 3, 28),
        (
            "grid",
            "right",
            "max-width:max-content;aspect-ratio:2",
            68,
            109,
            3,
        ),
        (
            "flex",
            "left",
            "max-width:min-content;aspect-ratio:2",
            68,
            43,
            3,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;width:180px">
                <div style="float:left;width:40px;height:25px"></div>
                <div style="display:{display};float:{side};width:stretch;{limit};
                        margin:3px;padding:2px;border:2px solid"
                    data-expected-width="{width}" data-offset-x="{x}" data-offset-y="{y}">
                    <div style="width:60px;height:20px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
    admit(
        r#"<div id="t" style="position:relative;width:180px">
            <div style="float:right;display:grid;width:stretch;min-width:max-content;margin:3px"
                data-expected-width="174" data-offset-x="3">
                <div style="width:60px;height:20px"></div>
            </div>
        </div>"#,
        CHECK,
    );
    admit(
        r#"<div id="t" style="position:relative;width:180px">
            <div style="float:left;width:40px;height:25px"></div>
            <div style="float:left;width:stretch;max-width:max-content;margin-left:-4px"
                data-expected-width="60" data-offset-x="36" data-offset-y="0">
                <div style="width:60px;height:20px"></div>
            </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn aligned_and_floating_boxes_fit_the_automatic_width_before_intrinsic_bounds() {
    for display in ["grid", "block", "flex"] {
        for (parent, rule, width, x) in [
            ("", "justify-self:center;min-width:min-content", 60, 60),
            (
                "justify-items:center",
                "min-width:min-content;max-width:stretch",
                60,
                60,
            ),
            (
                "",
                "float:right;min-width:min-content;max-width:stretch",
                60,
                120,
            ),
            (
                "",
                "justify-self:center;min-width:stretch;max-width:max-content",
                180,
                0,
            ),
            (
                "",
                "justify-self:center;width:stretch;min-width:min-content",
                180,
                0,
            ),
            ("", "min-width:min-content", 180, 0),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;width:180px;{parent}">
                    <div style="display:{display};{rule}" data-expected-width="{width}" data-offset-x="{x}">
                        <div style="width:60px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn orthogonal_automatic_inline_sizes_fit_content_before_ratio_transfer() {
    for display in ["flex", "grid", "block"] {
        for (content, width, height) in [
            ("", 0, 0),
            (r#"<div style="height:30px;width:20px"></div>"#, 60, 30),
            (r#"<div style="height:110px;width:20px"></div>"#, 220, 110),
        ] {
            let page = format!(
                r#"<div id="t" style="width:180px;height:100px">
                    <div style="writing-mode:vertical-rl;display:{display};aspect-ratio:2;min-height:min-content"
                        data-expected-width="{width}" data-expected-height="{height}">{content}</div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn an_intrinsic_limit_uses_the_transferred_minimum_without_replacing_stretch() {
    for display in ["flex", "block", "grid"] {
        for (rule, width, height) in [
            ("width:stretch;max-width:min-content;min-height:stretch;aspect-ratio:2", 180, 100),
            ("width:stretch;max-width:min-content;max-height:stretch;aspect-ratio:2", 60, 30),
            ("width:min-content;max-width:stretch;height:stretch;aspect-ratio:2;border:2px solid;padding:5%;margin:4px", 172, 100),
            ("writing-mode:vertical-rl;min-width:stretch;max-width:max-content;height:stretch;max-height:max-content;aspect-ratio:1", 180, 100),
        ] {
            let page = format!(
                r#"<div id="t" style="width:180px;height:100px">
                    <div style="display:{display};{rule}" data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:60px;height:20px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn intrinsic_parents_use_the_transferred_contribution_before_resolving_padding() {
    for block in ["height:40px", "min-height:40px;max-height:40px"] {
        let page = format!(
            r#"<div id="t" style="width:180px;height:100px">
                <div style="width:max-content" data-expected-width="80">
                    <div style="aspect-ratio:2;min-width:max-content;{block};padding:5%"
                        data-expected-width="88" data-expected-height="48"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
    for display in ["block", "flex", "grid"] {
        let page = format!(
            r#"<div id="t" style="width:180px;height:100px">
                <div style="width:max-content" data-expected-width="90">
                    <div style="display:{display};aspect-ratio:2;width:stretch;max-width:max-content;
                            min-height:40px;max-height:40px;padding:2px;border:3px solid"
                        data-expected-width="90" data-expected-height="50">
                        <div style="width:20px;height:20px"></div>
                    </div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_automatic_track_uses_the_replaced_item_minimum_for_min_content() {
    for (column, width, offset) in [
        ("auto", 12, 0),
        ("fit-content(20px)", 12, 0),
        ("minmax(auto,100px)", 12, 0),
        ("min-content", 132, 120),
        ("max-content", 132, 120),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:grid;width:min-content;height:80px;
                    grid-template:auto / {column} 12px" data-expected-width="{width}">
                <canvas width="60" height="40" style="writing-mode:vertical-rl;height:stretch;min-width:0"
                    data-expected-width="120" data-expected-height="80"></canvas>
                <div style="width:12px;height:16px" data-offset-x="{offset}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
    admit(
        r#"<div id="t" style="display:grid;position:relative;width:min-content;height:min-content;
                grid-template:60% / auto auto" data-expected-width="12" data-expected-height="40">
            <canvas width="60" height="40" style="writing-mode:vertical-rl;min-width:stretch;height:50%"
                data-expected-width="18" data-expected-height="12"></canvas>
            <div style="writing-mode:vertical-rl;height:stretch" data-offset-x="0">
                <div style="width:12px;height:16px"></div>
            </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn intrinsic_preferences_can_exceed_the_cap_on_a_grids_automatic_minimum() {
    for (preference, width, offset) in [
        ("auto", 112, 100),
        ("min-content", 132, 120),
        ("max-content", 132, 120),
        ("fit-content", 112, 100),
    ] {
        for writing in ["", "writing-mode:vertical-rl"] {
            let page = format!(
                r#"<div id="t" style="display:grid;position:relative;width:min-content;height:80px;
                        grid-template:auto / minmax(auto,100px) 12px" data-expected-width="{width}">
                    <div style="width:{preference};height:stretch;aspect-ratio:1.5;{writing}">
                        <div style="width:60px;height:40px"></div>
                    </div>
                    <div style="width:12px;height:16px" data-offset-x="{offset}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_grid_item_with_an_intrinsic_preference_keeps_its_baseline_adjustment() {
    for row in ["1fr", "auto", "minmax(auto,30px)"] {
        for preference in ["min-content", "max-content"] {
            for minimum in ["auto", "0"] {
                let page = format!(
                    r#"<div id="t" style="display:grid;position:relative;width:200px;height:10px;
                            grid-template:{row} 0px / 100px 100px;align-items:baseline">
                        <div style="min-height:0;display:flex"><div style="height:40px"></div></div>
                        <div style="width:stretch;height:{preference};min-height:{minimum}">
                            <div style="height:10px"></div>
                        </div>
                        <div style="grid-row:2" data-offset-y="40"></div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn explicit_inline_stretch_fills_the_offer_before_a_block_ratio_can_transfer() {
    for display in ["block", "flow-root", "grid", "flex"] {
        for (rule, width, height) in [
            ("height:stretch", 160, 110),
            ("height:stretch;max-width:65%", 117, 110),
            ("height:stretch;min-width:200px", 200, 110),
            ("height:stretch;width:60px", 60, 110),
            ("min-height:stretch;max-width:stretch", 160, 110),
            ("max-height:stretch", 160, 80),
            ("height:stretch;min-width:min-content", 220, 110),
            ("height:stretch;justify-self:normal", 220, 110),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;width:180px;height:110px;justify-items:stretch">
                    <div style="display:{display};margin:10px;aspect-ratio:2;{rule}"
                        data-expected-width="{width}" data-expected-height="{height}" data-offset-x="10">
                        <div style="width:70px;height:30px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn stretch_alignment_of_a_replaced_block_honors_its_inline_maximum() {
    admit(
        r#"<div id="t" style="width:180px;height:110px">
            <canvas width="60" height="40" style="display:block;justify-self:stretch;
                margin:10px;height:stretch;max-width:150px"
                data-expected-width="150" data-expected-height="110"></canvas>
        </div>"#,
        CHECK,
    );
}

#[test]
fn an_inline_stretch_offer_fits_the_float_band_before_applying_ratio_limits() {
    for (rule, width, x, y) in [
        ("height:stretch", 120, 50, 0),
        ("height:stretch;max-width:50%", 90, 50, 0),
        ("height:stretch;min-width:200px", 200, 10, 60),
        ("min-height:stretch;max-width:stretch", 120, 50, 0),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;width:180px;height:110px">
                <div style="float:left;width:50px;height:60px"></div>
                <div style="display:flow-root;margin:10px;justify-self:stretch;aspect-ratio:2;{rule}"
                    data-expected-width="{width}" data-expected-height="110" data-offset-x="{x}" data-offset-y="{y}">
                    <div style="width:70px;height:30px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_normal_inline_fit_uses_the_same_stretched_height_as_its_content_probe() {
    for display in ["block", "flow-root", "flex", "grid"] {
        for (margin, content, width) in [
            ("10px", 95, 110),
            ("-10px 10px", 95, 110),
            ("-10px 10px", 125, 125),
        ] {
            let page = format!(
                r#"<div id="t" style="width:180px;height:110px">
                    <div style="display:{display};aspect-ratio:1;margin:{margin};height:stretch"
                        data-expected-width="{width}" data-expected-height="110">
                        <div style="width:{content}px;height:10px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn intrinsic_bounds_clamp_the_stretch_offer_with_the_used_block_margins() {
    for (ratio, limit, width) in [
        (1, "max-width:min-content", 110),
        (2, "min-width:min-content", 220),
    ] {
        let page = format!(
            r#"<div id="t" style="width:180px;height:110px">
                <div style="display:flex;aspect-ratio:{ratio};justify-self:stretch;{limit};
                    min-height:stretch;margin:-10px 20px 0 5px" data-expected-width="{width}" data-expected-height="110">
                    <div style="width:70px;height:20px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_replaced_block_clamps_inline_stretch_to_the_intrinsic_maximum() {
    for (ratio, width) in [(1, 110), (2, 160)] {
        let page = format!(
            r#"<div id="t" style="width:180px;height:110px">
                <canvas width="60" height="40" style="display:block;justify-self:stretch;
                    aspect-ratio:{ratio};margin:10px;height:stretch;max-width:min-content"
                    data-expected-width="{width}" data-expected-height="110"></canvas>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_ratio_box_aligns_before_its_block_margins_adjoin() {
    for (style, margin, width, x) in [
        ("justify-self:center", "10px", 110, 45),
        ("justify-self:center", "20px 0 0", 110, 45),
        ("justify-self:end", "10px", 110, 80),
        ("justify-self:center;min-width:100px", "10px", 110, 40),
        ("justify-self:center;width:110px", "10px", 110, 35),
        ("justify-self:center;display:flow-root", "10px", 110, 35),
        ("justify-self:center;display:grid", "10px", 110, 35),
        ("justify-self:center;display:flex", "10px", 110, 35),
        ("justify-self:normal", "10px 4px 10px auto", 110, 86),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;width:180px;height:110px">
                <div style="{style};aspect-ratio:1;height:stretch;margin:{margin}"
                    data-expected-width="{width}" data-expected-height="110" data-offset-x="{x}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
    admit(
        r#"<div id="t" style="position:relative;width:180px;height:110px;direction:rtl">
            <div style="aspect-ratio:1;height:stretch;margin:10px"
                data-expected-width="110" data-expected-height="110" data-offset-x="80"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn block_alignment_and_layout_fit_the_same_content_to_their_own_stretch_limits() {
    for (rule, content, width, height, x) in [
        ("height:stretch", 95, 110, 110, 43),
        ("height:stretch", 150, 150, 110, 15),
        ("height:stretch;min-width:0", 95, 110, 110, 45),
        ("height:stretch;max-width:min-content", 95, 110, 110, 45),
        ("min-height:stretch", 95, 110, 110, 43),
        ("max-height:stretch", 95, 95, 95, 45),
        ("height:stretch;width:max-content", 95, 110, 110, 43),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;width:180px;height:110px">
                <div style="justify-self:center;aspect-ratio:1;margin:10px;{rule}"
                    data-expected-width="{width}" data-expected-height="{height}" data-offset-x="{x}">
                    <div style="width:{content}px;height:20px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn independent_ratio_boxes_apply_the_content_minimum_before_alignment() {
    for display in ["flow-root", "flex", "grid"] {
        for (rule, content, width, x) in [
            ("height:stretch", 95, 110, 35),
            ("height:stretch", 150, 150, 15),
            ("height:stretch;min-width:0", 150, 110, 35),
            ("max-height:stretch;height:130px", 150, 150, 15),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;width:180px;height:110px">
                    <div style="display:{display};margin:10px;aspect-ratio:1;justify-self:center;{rule}"
                        data-expected-width="{width}" data-expected-height="110" data-offset-x="{x}">
                        <div style="width:{content}px;height:20px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn orthogonal_floats_only_stretch_an_authored_size() {
    for (side, size, content, w, h, x, y) in [
        ("left", "", 140, 140, 120, 60, 0),
        ("left", "width:stretch", 140, 200, 120, 0, 40),
        ("right", "margin:5px", 60, 60, 110, 135, 5),
        ("none", "", 60, 140, 120, 60, 0),
        ("left", "", 160, 160, 120, 0, 40),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;width:200px;height:120px">
                <div style="float:left;width:60px;height:40px"></div>
                <div style="float:{side};writing-mode:vertical-rl;justify-self:stretch;height:stretch;{size}"
                    data-expected-width="{w}" data-expected-height="{h}" data-offset-x="{x}" data-offset-y="{y}">
                    <div style="width:{content}px;height:20px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_stretch_fit_keeps_the_margin_box_nonnegative_beside_floats() {
    for (float, size, margin, width, x, y) in [
        (100, "width:stretch", "margin-left:-10px", 110, -10, 20),
        (95, "min-width:stretch", "margin-right:-10px", 110, 0, 20),
        (
            95,
            "width:90px;max-width:stretch",
            "margin:0 -5px",
            90,
            -5,
            20,
        ),
        (
            90,
            "width:stretch",
            "margin-left:-20px;margin-right:10px",
            10,
            90,
            0,
        ),
        (100, "width:stretch", "", 0, 100, 0),
        (95, "width:5px", "margin-left:-10px", 5, 95, 0),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;width:100px">
                <div style="float:left;width:{float}px;height:20px"></div>
                <div style="display:flow-root;height:10px;{size};{margin}"
                    data-expected-width="{width}" data-offset-x="{x}" data-offset-y="{y}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_block_uses_the_unoccupied_part_of_a_float_band_for_auto_margins() {
    for (side, float, opposite, style, width, x, y) in [
        (
            "right",
            50,
            0,
            "margin-left:auto;margin-right:-10px",
            50,
            0,
            0,
        ),
        (
            "right",
            90,
            0,
            "margin-left:auto;margin-right:10px;width:5px",
            5,
            5,
            0,
        ),
        ("right", 110, 0, "", 0, 0, 0),
        ("left", 110, 0, "justify-self:center", 0, 110, 0),
        ("left", 110, 10, "", 90, 0, 20),
        ("left", 100, 10, "", 0, 100, 0),
    ] {
        let other = if side == "right" { "left" } else { "right" };
        let page = format!(
            r#"<div id="t" style="position:relative;width:100px">
                <div style="float:{side};width:{float}px;height:20px"></div>
                <div style="float:{other};width:{opposite}px;height:10px"></div>
                <div style="display:flow-root;width:stretch;height:10px;{style}"
                    data-expected-width="{width}" data-offset-x="{x}" data-offset-y="{y}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}
