use super::*;

mod columns;

#[test]
fn an_orthogonal_content_basis_transfers_the_cross_limits_only_once() {
    for display in ["block", "grid", "flex"] {
        for (sizing, content, width, height) in [
            ("max-width:stretch", 140, 180, 90),
            ("max-width:50%", 140, 90, 45),
            ("min-width:stretch", 30, 180, 90),
            ("height:stretch;flex-basis:max-content", 30, 60, 30),
            (
                "height:stretch;flex-basis:max-content;width:stretch",
                140,
                180,
                140,
            ),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:flex;flex-direction:column;width:180px">
                    <div style="display:{display};align-self:start;writing-mode:vertical-rl;
                        aspect-ratio:2;{sizing}" data-expected-width="{width}" data-expected-height="{height}">
                        <div style="height:{content}px;flex:none"></div>
                    </div>
                    <div style="width:1px;height:1px" data-offset-y="{height}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_flex_containers_intrinsic_limits_use_a_definite_ratio_transfer() {
    for (size, width) in [
        ("min-width:min-content", 80),
        ("width:40px;min-width:min-content", 80),
        ("width:stretch;min-width:min-content", 140),
        ("width:stretch;max-width:min-content", 80),
    ] {
        for child in ["", r#"<div style="width:170px;height:12px"></div>"#] {
            let page = format!(
                r#"<div id="t" style="width:150px">
                    <div style="display:flex;flex-wrap:wrap;height:40px;aspect-ratio:2;margin:5px;{size}"
                        data-expected-width="{width}" data-expected-height="40">{child}</div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_column_items_intrinsic_width_uses_its_stretched_minimum_height() {
    admit(
        r#"<div id="t" style="display:flex;flex-direction:column;align-items:start;width:180px;height:120px">
            <div style="display:flex;aspect-ratio:2;min-height:stretch;width:max-content;max-width:min-content;margin:5px"
                data-expected-width="220" data-expected-height="110">
                <div style="width:70px;height:40px"></div>
            </div>
            <div style="width:20px;height:20px"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn a_column_ratio_items_intrinsic_height_minimum_can_exceed_its_stretch_maximum() {
    for (minimum, maximum, basis, width, height, x, y) in [
        ("min-content", "stretch", "auto", 140, 280, 150, 0),
        ("min-content", "stretch", "30px", 140, 280, 150, 0),
        ("min-content", "100%", "30px", 140, 280, 150, 0),
        ("min-content", "100px", "30px", 50, 100, 0, 100),
        ("auto", "stretch", "30px", 60, 120, 110, 0),
        ("0", "stretch", "30px", 15, 30, 0, 30),
    ] {
        for display in ["flex", "grid", "block"] {
            for preferred in ["auto", "stretch"] {
                let page = format!(
                    r#"<div id="t" style="position:relative;display:flex;align-items:start;
                        flex-flow:column wrap;width:180px;height:120px">
                        <div style="display:{display};aspect-ratio:1/2;min-width:min-content;
                            height:{preferred};min-height:{minimum};max-height:{maximum};flex-basis:{basis}"
                            data-expected-width="{width}" data-expected-height="{height}">
                            <div style="width:140px;height:30px"></div>
                        </div>
                        <div style="width:20px;height:20px" data-offset-x="{x}" data-offset-y="{y}"></div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn a_column_items_transferred_minimum_can_exceed_its_stretch_fit() {
    for display in ["flex", "grid", "block"] {
        for (rule, width, height) in [
            ("height:stretch;max-width:stretch", 186, 93),
            ("height:stretch;width:40px", 186, 93),
            ("height:stretch;width:260px", 260, 110),
            ("height:80px;max-width:stretch", 170, 80),
        ] {
            let page = format!(
                r#"<div id="t" style="display:flex;flex-direction:column;width:180px;height:120px">
                    <div style="display:{display};aspect-ratio:2;{rule};min-width:min-content;margin:5px"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:70px;height:20px"></div>
                    </div>
                    <div style="width:20px;height:20px"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_column_items_definite_width_can_raise_its_intrinsic_height_above_a_fixed_limit() {
    for (alignment, width, maximum, size) in [
        ("start", "auto", "40px", 40),
        ("start", "80px", "40px", 80),
        ("start", "stretch", "40px", 100),
        ("normal", "auto", "40px", 100),
        ("start", "80px", "50%", 150),
    ] {
        let page = format!(
            r#"<div id="t" style="display:flex;flex-direction:column;align-items:{alignment};
                width:100px;height:100px">
                <div style="aspect-ratio:1;width:{width};min-width:min-content;
                    min-height:min-content;max-height:{maximum}"
                    data-expected-width="{size}" data-expected-height="{size}">
                    <div style="width:150px;height:10px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn intrinsic_preferences_on_both_axes_preserve_the_automatic_cross_minimum() {
    for display in ["grid", "flex", "block"] {
        for (height, bounds, width) in [
            ("min-content", "", 140),
            ("min-content", "min-width:0", 100),
            ("min-content", "overflow:hidden", 100),
            ("max-content", "overflow:clip", 140),
            ("fit-content", "max-width:120px", 120),
            ("min-content", "max-width:max-content", 100),
            ("auto", "", 100),
        ] {
            let page = format!(
                r#"<div id="t" style="display:flex;flex-direction:column;height:100px">
                    <div style="display:{display};aspect-ratio:1;width:max-content;
                            height:{height};max-height:stretch;{bounds}"
                        data-expected-width="{width}" data-expected-height="100">
                        <div style="width:140px;height:120px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn an_unresolved_column_height_preserves_the_intrinsic_widths_content_floor() {
    for (container, height, bounds, width) in [
        ("", "stretch", "", 140),
        ("", "stretch", "min-width:0", 60),
        ("", "stretch", "overflow:hidden", 60),
        ("", "stretch", "max-width:min-content", 60),
        ("", "stretch", "max-width:90px", 90),
        ("max-height:100px", "100%", "", 140),
        ("", "auto", "", 60),
    ] {
        let page = format!(
            r#"<div id="t" style="display:flex;flex-direction:column;{container}">
                <div style="display:grid;aspect-ratio:1;width:max-content;
                    height:{height};max-height:60px;{bounds}"
                    data-expected-width="{width}" data-expected-height="60">
                    <div style="width:140px;height:120px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_column_items_intrinsic_width_maximum_contributes_before_flexing() {
    for display in ["flex", "grid", "block"] {
        for (style, content, width, height, peer) in [
            ("flex-basis:70px", 130, 130, 260, 0),
            ("", 130, 130, 260, 0),
            ("flex-basis:70px", 30, 35, 70, 20),
            ("height:70px", 130, 35, 70, 20),
            ("height:stretch", 130, 55, 110, 0),
            ("max-height:stretch", 130, 50, 110, 0),
            ("max-height:stretch", 30, 25, 60, 20),
            ("width:max-content;max-height:stretch", 130, 55, 110, 0),
            ("max-height:stretch;flex:1", 30, 40, 90, 20),
        ] {
            let y = height + 10;
            let page = format!(
                r#"<div id="t" style="position:relative;display:flex;align-items:start;
                        flex-direction:column;width:180px;height:120px">
                    <div style="display:{display};aspect-ratio:1/2;max-width:max-content;margin:5px;{style}"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:{content}px;height:40px"></div>
                    </div>
                    <div style="width:20px;height:20px" data-expected-height="{peer}" data-offset-y="{y}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_column_items_intrinsic_width_can_raise_its_stretch_minimum_before_wrapping() {
    for display in ["flex", "grid", "block"] {
        let page = format!(
            r#"<div id="t" style="display:flex;position:relative;flex-flow:column wrap;
                    width:180px;height:120px">
                <div style="display:{display};width:max-content;aspect-ratio:3/2;max-width:max-content;
                        min-height:stretch;border:2px solid;margin:5px;flex:0 0 auto"
                    data-expected-width="234" data-expected-height="157">
                    <div style="width:230px;height:5px"></div>
                </div>
                <div style="width:20px;height:20px" data-offset-x="244" data-offset-y="0"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn column_stretch_fits_an_intrinsic_maximum_before_the_ratio_sets_the_height() {
    for display in ["flex", "block", "grid"] {
        for (wrap, content, basis, height, size, x, y) in [
            ("wrap", 30, "70px", "stretch", 70, 0, 80),
            ("wrap", 30, "auto", "auto", 30, 0, 40),
            ("wrap", 210, "auto", "auto", 210, 220, 0),
            ("wrap", 30, "70px", "auto", 70, 0, 80),
            ("wrap", 210, "70px", "auto", 210, 220, 0),
            ("nowrap", 30, "auto", "auto", 30, 0, 40),
            ("nowrap", 210, "auto", "auto", 170, 0, 180),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:flex;align-items:stretch;
                    flex-flow:column {wrap};width:180px;height:120px">
                    <div style="display:{display};aspect-ratio:1;margin:5px;
                        max-width:max-content;flex-basis:{basis};height:{height}"
                        data-expected-width="{size}" data-expected-height="{size}">
                        <div style="width:{content}px;height:10px"></div>
                    </div>
                    <div style="width:20px;height:20px" data-offset-x="{x}" data-offset-y="{y}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_column_items_intrinsic_maximum_can_limit_its_stretched_width() {
    for display in ["flex", "grid", "block"] {
        for (height, min, width, used) in [
            ("40px", "min-content", 80, 40),
            ("stretch", "auto", 170, 93),
            ("stretch", "min-content", 186, 93),
        ] {
            for content in ["", r#"<div style="width:70px;height:20px"></div>"#] {
                let page = format!(
                    r#"<div id="t" style="display:flex;flex-direction:column;width:180px;height:120px">
                        <div style="display:{display};aspect-ratio:2;height:{height};min-width:{min};
                            max-width:max-content;margin:5px"
                            data-expected-width="{width}" data-expected-height="{used}">{content}</div>
                        <div style="width:20px;height:20px"></div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn a_column_items_intrinsic_minimum_can_raise_a_definite_width_before_shrink() {
    for display in ["flex", "grid", "block"] {
        for (alignment, rule, width, height) in [
            ("normal", "height:stretch", 210, 105),
            ("start", "height:stretch;width:40px", 210, 105),
            ("start", "height:min-content;max-width:stretch", 210, 105),
            ("normal", "min-height:0", 185, 92),
            ("start", "width:40px;min-height:0", 185, 92),
            ("start", "width:260px", 260, 130),
        ] {
            let page = format!(
                r#"<div id="t" style="display:flex;flex-direction:column;align-items:{alignment};
                    width:180px;height:120px">
                    <div style="display:{display};aspect-ratio:2;{rule};min-width:min-content;margin:5px"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:210px;height:40px"></div>
                    </div>
                    <div style="width:20px;height:20px"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn the_wrapped_column_uses_the_transferred_fit_before_aligning_its_neighbor() {
    let page = r#"<div style="overflow:hidden;width:480px;height:400px">
        <div id="t" style="display:flex;position:relative;align-items:stretch;
            flex-flow:column wrap-reverse;width:180px;height:120px">
            <div style="display:flex;aspect-ratio:2;flex:0 0 auto;min-width:max-content;min-height:stretch"
                data-expected-width="313" data-expected-height="157" data-offset-x="-133">
                <div style="width:140px;height:113px"></div>
                <div style="width:33px;height:113px"></div>
                <div style="width:140px;height:16px"></div>
            </div>
            <div style="width:20px;height:20px" data-offset-x="-153" data-offset-y="0"></div>
        </div>
    </div>"#;
    admit(page, CHECK);
}

#[test]
fn a_column_flex_item_transfers_its_intrinsic_minimum_before_shrink() {
    for (rule, child, width, height) in [
        ("height:stretch", 70, 186, 93),
        ("height:80px;flex-basis:70px", 70, 140, 70),
        (
            "height:min-content;max-width:stretch;flex-basis:70px",
            70,
            140,
            70,
        ),
        ("height:stretch;flex-basis:fit-content", 70, 70, 35),
        (
            "height:stretch;min-height:0;flex-basis:min-content",
            70,
            70,
            35,
        ),
        (
            "height:stretch;min-height:0;flex-basis:min-content",
            210,
            185,
            92,
        ),
        ("height:stretch", 210, 210, 105),
        ("height:stretch", 280, 220, 110),
        ("height:stretch;min-height:0", 210, 186, 93),
        ("height:stretch;max-width:stretch", 210, 210, 105),
        ("height:stretch;max-width:40px", 70, 186, 93),
        (
            "max-height:stretch;max-width:stretch;min-height:0",
            280,
            193,
            96,
        ),
        ("height:stretch;flex-basis:70px", 210, 210, 105),
        ("max-height:stretch", 70, 70, 35),
        ("max-height:stretch", 210, 210, 105),
        ("max-height:stretch", 280, 220, 110),
        ("max-height:stretch;min-height:0", 280, 193, 96),
    ] {
        let content = if child == 70 { 20 } else { 40 };
        let page = format!(
            r#"<div id="t" style="display:flex;flex-direction:column;align-items:start;width:180px;height:120px">
                <div style="display:flex;aspect-ratio:2;{rule};min-width:min-content;margin:5px"
                    data-expected-width="{width}" data-expected-height="{height}">
                    <div style="width:{child}px;height:{content}px"></div>
                </div>
                <div style="width:20px;height:20px"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_definite_flex_minimum_still_requires_the_intrinsic_main_maximum() {
    for display in ["block", "flex", "grid"] {
        for (direction, size, offset) in [("column", "height", "y"), ("row", "width", "x")] {
            for basis in ["auto", "60px", "0;flex-grow:1"] {
                for (minimum, expected) in [(0, 40), (90, 90)] {
                    let page = format!(
                        r#"<div id="t" style="position:relative;display:flex;flex-direction:{direction};
                            width:120px;height:120px">
                            <div style="display:{display};flex-basis:{basis};{size}:stretch;
                                min-{size}:{minimum}px;max-{size}:max-content" data-expected-{size}="{expected}">
                                <div style="width:40px;height:40px"></div>
                            </div>
                            <div style="width:10px;height:10px;flex-shrink:0" data-offset-{offset}="{expected}"></div>
                        </div>"#
                    );
                    admit(&page, CHECK);
                }
            }
        }
    }
}

#[test]
fn an_intrinsic_maximum_cannot_expand_a_fixed_flex_item() {
    for direction in ["row", "column"] {
        for (style, content) in [
            ("height:80px", "width:210px;height:40px"),
            ("height:stretch;aspect-ratio:2", "width:70px;height:20px"),
        ] {
            let page = format!(
                r#"<div id="t" style="display:flex;flex-direction:{direction};align-items:start;width:180px;height:120px">
                    <div style="display:flex;{style};width:stretch;max-width:min-content;margin:5px"
                        data-expected-width="170"><div style="{content}"></div></div>
                    <div style="width:20px;height:20px"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn an_in_flow_flex_item_keeps_its_transferred_intrinsic_minimum() {
    for (height, width) in [("80px", 160), ("stretch", 220)] {
        let page = format!(
            r#"<div id="t" style="display:flex;align-items:start;width:180px;height:120px">
                <div style="display:flex;aspect-ratio:2;height:{height};max-width:max-content;margin:5px"
                    data-expected-width="{width}"><div style="width:70px;height:20px"></div></div>
                <div style="width:20px;height:20px"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn orthogonal_flex_items_use_the_containers_inline_size_for_stretch_margins_and_padding() {
    for (direction, align, wrap, rule, content, w, h) in [
        (
            "column",
            "baseline",
            "nowrap",
            "height:40px;max-width:stretch",
            190,
            160,
            40,
        ),
        (
            "column",
            "baseline",
            "nowrap",
            "height:40px;min-width:stretch",
            10,
            160,
            40,
        ),
        (
            "column",
            "stretch",
            "wrap",
            "height:40px;max-width:stretch",
            190,
            160,
            40,
        ),
        (
            "row",
            "start",
            "nowrap",
            "width:40px;min-height:stretch",
            10,
            40,
            60,
        ),
        (
            "row",
            "start",
            "nowrap",
            "width:40px;max-height:stretch;padding:10%",
            10,
            80,
            50,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:flex;flex-flow:{direction} {wrap};
                align-items:{align};width:200px;height:100px">
                <div style="writing-mode:vertical-rl;margin:10%;{rule}"
                    data-expected-width="{w}" data-expected-height="{h}" data-offset-x="20" data-offset-y="20">
                    <div style="width:{content}px;height:{content}px"></div>
                </div>
                <div style="width:20px;height:20px"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
    admit(
        r#"<div id="t" style="position:relative;display:flex;writing-mode:vertical-rl;
            align-items:start;width:200px;height:100px">
            <div style="writing-mode:horizontal-tb;height:40px;margin:10%;max-width:stretch"
                data-expected-width="180" data-expected-height="40" data-offset-x="10" data-offset-y="10">
                <div style="width:190px;height:10px"></div>
            </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn an_orthogonal_items_automatic_minimum_counts_only_stretched_lines_or_tracks() {
    for (rule, child, height) in [
        ("display:flex", "", 100),
        ("display:flex;flex-wrap:wrap", "", 80),
        ("display:flex", "display:none", 80),
        ("display:grid", "", 100),
        ("display:grid;grid-template-rows:10px", "", 80),
        ("display:grid;align-content:start", "", 80),
        ("display:block", "", 80),
    ] {
        let page = format!(
            r#"<div id="t" style="display:flex;writing-mode:vertical-rl;width:200px;height:100px;align-items:start">
                <div style="{rule};writing-mode:horizontal-tb;height:40px;min-width:stretch;margin:10%;padding:30%"
                    data-expected-width="180" data-expected-height="{height}">
                    <div style="width:10px;height:10px;{child}"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn wrapped_stretch_bounds_use_the_final_size_for_baselines_and_content_fits() {
    let row = r#"<div id="t" style="position:relative;display:flex;flex-flow:row wrap;
        width:100px;height:100px;align-items:baseline;align-content:start">
        <div style="width:20px;min-height:stretch;margin:3px" data-expected-height="147"
            data-offset-y="3"><div style="height:12px"></div></div>
        <div style="width:25px;height:150px"></div></div>"#;
    admit(row, CHECK);
    let column = r#"<div id="t" style="position:relative;display:flex;flex-flow:column wrap;
        width:100px;height:100px;align-items:start;align-content:start">
        <div style="height:20px;max-width:stretch;margin:3px" data-expected-width="144"
            data-offset-x="3"><div style="width:160px"></div></div>
        <div style="height:25px;width:150px"></div></div>"#;
    admit(column, CHECK);
    admit(
        &column.replace("max-width:stretch", "max-width:stretch;aspect-ratio:1/2"),
        CHECK,
    );
}

#[test]
fn orthogonal_flex_bounds_use_the_child_axis_while_padding_uses_the_container_axis() {
    for display in ["block", "flex", "grid"] {
        for wrap in ["wrap", "nowrap"] {
            for (width, height, rule, content, used) in [
                (400, 100, "min-height:50%", 10, 50),
                (400, 100, "min-height:50%;padding-top:10%", 10, 90),
                (100, 400, "max-height:50%", 150, 150),
            ] {
                let page = format!(
                    r#"<div id="t" style="display:flex;width:{width}px;height:{height}px;align-items:start;flex-wrap:{wrap}">
                        <div style="display:{display};writing-mode:vertical-rl;width:30px;{rule}"
                            data-expected-width="30" data-expected-height="{used}">
                            <div style="width:10px;height:{content}px"></div>
                        </div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
    admit(
        r#"<div id="t" style="display:flex;writing-mode:vertical-rl;width:100px;height:400px;align-items:start">
            <div style="writing-mode:horizontal-tb;height:30px;min-width:50%" data-expected-width="50">
                <div style="width:10px;height:10px"></div>
            </div>
        </div>"#,
        CHECK,
    );
    admit(
        r#"<div id="t" style="display:flex;flex-direction:column;width:100px;height:400px;align-items:start">
            <div style="writing-mode:vertical-rl;width:30px;flex-basis:300px;max-height:50%"
                data-expected-height="150">
                <div style="width:10px;height:150px"></div>
            </div>
            <div style="flex:none;width:15px;height:350px"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn an_orthogonal_replaced_flex_item_uses_its_containers_margin_basis_for_stretch() {
    for (width, height, rule, used) in [
        (400, 100, "width:100px;min-width:stretch", 360),
        (100, 400, "width:95px;max-width:stretch", 90),
    ] {
        let page = format!(
            r#"<div id="t" style="display:flex;width:{width}px;height:{height}px">
                <canvas width="20" height="20" style="writing-mode:vertical-rl;
                    height:50px;margin-left:10%;{rule}" data-expected-width="{used}"
                    data-expected-height="50"></canvas>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_stretch_preference_changes_the_percentage_basis_only_when_the_line_grows() {
    for (peer, expected) in [(220, 300), (320, 480)] {
        let page = format!(
            r#"<div id="t" style="display:flex;flex-wrap:wrap;width:200px;height:200px">
                <div style="width:50px;height:stretch;min-height:min-content;max-height:stretch"
                    data-expected-height="{expected}">
                    <div style="height:150%" data-expected-height="{expected}"></div>
                </div>
                <div style="width:30px;height:{peer}px"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_flex_items_intrinsic_maximum_uses_its_definite_cross_size() {
    for display in ["block", "flex", "grid"] {
        for (rule, width) in [("height:auto", 180), ("height:40px", 80)] {
            let page = format!(
                r#"<div id="t" style="display:flex;width:180px;height:120px">
                    <div style="display:{display};width:stretch;min-width:0;max-width:max-content;
                        aspect-ratio:2;{rule}" data-expected-width="{width}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_flex_container_keeps_the_main_size_after_applying_its_ratio_maximum() {
    for (rule, width) in [("height:stretch", 180), ("height:40px", 80)] {
        let page = format!(
            r#"<div id="t" style="display:flex;width:180px;height:120px">
                <div style="display:flex;min-width:0;max-width:max-content;aspect-ratio:2;{rule}"
                    data-expected-width="{width}"><div style="width:220px;flex:none"></div></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_flex_item_transfers_the_cross_limits_when_its_cross_size_is_automatic() {
    for display in ["block", "grid", "flex"] {
        for (bound, content, expected) in [
            ("min-height:stretch", 25, 180),
            ("max-height:40px", 220, 80),
        ] {
            let page = format!(
                r#"<div id="t" style="display:flex;width:180px;height:120px;align-items:start">
                    <div style="display:{display};aspect-ratio:2;min-width:0;max-width:max-content;
                        width:stretch;{bound}" data-expected-width="{expected}">
                        <div style="flex:none;width:{content}px;height:30px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_ratio_items_intrinsic_preference_and_flex_basis_use_the_same_cross_size() {
    for preferred in ["width:max-content", "flex-basis:min-content"] {
        let page = format!(
            r#"<div id="t" style="display:flex;width:180px;height:120px">
                <div style="display:grid;aspect-ratio:2;height:stretch;min-width:0;max-width:min-content;
                    flex-shrink:0;{preferred}" data-expected-width="240"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_replaced_flex_item_keeps_a_preferred_size_within_its_intrinsic_limits() {
    for (direction, sizing, [width, height]) in [
        (
            "row",
            "width:stretch;height:30%;max-height:min-content",
            [170, 30],
        ),
        (
            "row",
            "width:stretch;height:30%;min-height:min-content",
            [170, 85],
        ),
        (
            "row",
            "width:50%;height:50%;max-width:max-content",
            [90, 50],
        ),
        (
            "column",
            "width:100px;height:80px;min-height:min-content",
            [100, 80],
        ),
        (
            "column",
            "width:100px;height:80px;max-height:min-content",
            [100, 50],
        ),
    ] {
        let (x, y) = if direction == "row" {
            (width, 0)
        } else {
            (0, height)
        };
        let page = format!(
            r#"<div id="t" style="position:relative;display:flex;flex-direction:{direction};
                width:180px;height:100px">
                <canvas width="60" height="30" style="aspect-ratio:2;{sizing}"
                    data-expected-width="{width}" data-expected-height="{height}"></canvas>
                <div style="width:10px;height:10px;flex:none" data-offset-x="{x}" data-offset-y="{y}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_replaced_flex_item_fits_orthogonal_limits_once_per_axis() {
    admit(
        r#"<div id="t" style="position:relative;display:flex;flex-direction:column;width:180px;height:200px">
            <canvas width="150" height="60" style="writing-mode:vertical-rl;width:30px;
                min-width:max-content;max-height:fit-content;padding:4px;border:2px solid"
                data-expected-width="162" data-expected-height="72"></canvas>
            <div style="width:10px;height:10px;flex:none" data-offset-y="72"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn a_replaced_flex_cross_size_keeps_its_intrinsic_bound_with_orthogonal_padding() {
    for (sizing, width, height) in [
        (
            "max-width:stretch;height:220px;max-height:min-content",
            60,
            120,
        ),
        ("min-width:60px;height:20px;min-height:fit-content", 60, 120),
        (
            "max-width:stretch;height:220px;max-height:fit-content;
            padding:6px;border:3px solid;box-sizing:border-box",
            69,
            138,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="display:flex;width:180px;height:100px">
                <canvas width="40" height="120" style="writing-mode:vertical-rl;
                    aspect-ratio:1/2;{sizing}" data-expected-width="{width}"
                    data-expected-height="{height}"></canvas>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_replaced_item_fits_its_cross_bounds_before_transferring_the_flex_basis() {
    let vertical = "writing-mode:vertical-rl;height:50%;max-height:max-content;max-width:stretch";
    for (direction, sizing, natural, width, height) in [
        (
            "column",
            "width:stretch;max-width:min-content;margin:5%;padding:4px",
            [40, 15],
            48,
            28,
        ),
        ("row", vertical, [40, 15], 30, 15),
        ("row", vertical, [150, 60], 100, 50),
    ] {
        let [w, h] = natural;
        let page = format!(
            r#"<div id="t" style="display:flex;flex-direction:{direction};width:180px;height:100px">
                <canvas width="{w}" height="{h}" style="aspect-ratio:2;{sizing}"
                    data-expected-width="{width}" data-expected-height="{height}"></canvas>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_replaced_items_intrinsic_minimum_can_exceed_the_distributed_main_size() {
    admit(
        r#"<div id="t" style="position:relative;display:flex;flex-direction:column;width:180px;height:100px">
            <canvas width="40" height="15" style="writing-mode:vertical-rl;
                flex:1 1 25px;aspect-ratio:2;height:20px;width:stretch;
                min-height:fit-content;max-height:stretch;margin:5%;padding:4px"
                data-expected-width="162" data-expected-height="85"></canvas>
            <div style="height:10px;width:10px;flex:none" data-offset-y="103"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn an_intrinsic_cross_preference_uses_the_transferred_main_limits() {
    for (sizing, [w, h], [width, height]) in [
        (
            "aspect-ratio:1/2;height:max-content;min-width:stretch;min-height:max-content",
            [150, 60],
            [180, 360],
        ),
        (
            "aspect-ratio:2;height:fit-content;min-width:stretch;max-height:fit-content",
            [150, 60],
            [180, 90],
        ),
        (
            "aspect-ratio:2;height:max-content;max-width:60%;max-height:max-content;min-height:stretch",
            [230, 120],
            [108, 100],
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="display:flex;width:180px;height:100px;align-items:stretch">
                <div style="writing-mode:vertical-rl;{sizing}"
                    data-expected-width="{width}" data-expected-height="{height}">
                    <div style="width:{w}px;height:{h}px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_nested_flex_item_fits_its_intrinsic_minimum_again_after_distribution() {
    for (align, sizing, width, height) in [
        (
            "normal",
            "aspect-ratio:2;min-width:stretch;max-height:stretch;margin:5%;padding:4px",
            162,
            85,
        ),
        ("start", "aspect-ratio:1/2;max-width:stretch", 40, 80),
    ] {
        let page = format!(
            r#"<div id="t" style="display:flex;width:180px;height:100px;align-items:{align}">
                <div style="display:flex;writing-mode:vertical-rl;height:fit-content;
                    min-height:fit-content;{sizing}" data-expected-width="{width}"
                    data-expected-height="{height}">
                    <div style="width:40px;height:15px;flex:none"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_column_items_intrinsic_width_respects_the_transferred_stretch_maximum() {
    admit(
        r#"<div id="t" style="display:flex;flex-direction:column;align-items:start;
            width:180px;height:100px">
            <div style="display:grid;aspect-ratio:2;width:max-content;max-height:stretch;
                min-width:max-content;max-width:stretch;margin:5%;padding:4px"
                data-expected-width="156" data-expected-height="82">
                <div style="width:230px;height:120px"></div>
            </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn a_definite_column_item_uses_the_flexed_height_for_its_intrinsic_width() {
    for display in ["block", "grid", "flex"] {
        for (preference, height) in [("stretch", 120), ("60px", 70), ("50%", 70)] {
            let width = height / 2;
            let page = format!(
                r#"<div id="t" style="position:relative;display:flex;flex-direction:column;
                    width:180px;height:120px">
                    <div style="display:{display};width:max-content;min-width:min-content;
                        aspect-ratio:1/2;height:{preference};flex-basis:70px"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:230px;height:70px;flex:none"></div>
                    </div>
                    <div style="width:20px;height:20px;flex:none" data-offset-y="{height}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_wrapping_flex_line_keeps_the_replaced_items_main_size_after_stretch() {
    admit(
        r#"<div id="t" style="position:relative;display:flex;flex-flow:row wrap;width:180px;height:100px">
            <canvas width="60" height="30" style="writing-mode:vertical-rl;flex:1;
                min-width:fit-content;min-height:fit-content;max-height:stretch"
                data-expected-width="170" data-expected-height="100"></canvas>
            <div style="width:10px;height:10px;flex:none" data-offset-x="170"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn a_replaced_items_intrinsic_minimum_can_force_a_second_flex_column() {
    for (sizing, width, height, next) in [
        ("min-width:min-content", 190, 180, 190),
        (
            "max-width:max-content;aspect-ratio:1/2;padding:5px",
            118,
            226,
            144,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:flex;flex-flow:column wrap;width:180px;height:100px">
                <canvas width="190" height="180" style="flex:1;min-height:min-content;
                    width:60%;max-height:stretch;{sizing}"
                    data-expected-width="{width}" data-expected-height="{height}"></canvas>
                <div style="width:10px;height:10px;flex:none" data-offset-x="{next}" data-offset-y="0"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_replaced_items_cross_preference_sizes_the_line_before_stretch_alignment() {
    for (flow, [w, h], sizing, x, y) in [
        ("row wrap", [60, 30], "min-height:min-content;max-width:max-content", 0, 100),
        ("column wrap-reverse", [40, 120],
            "writing-mode:vertical-rl;min-width:fit-content;max-height:fit-content;aspect-ratio:1/2",
            -10, 0),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:flex;flex-flow:{flow};width:180px;height:100px">
                <canvas width="{w}" height="{h}" style="flex:none;width:stretch;height:stretch;{sizing}"
                    data-expected-width="180" data-expected-height="100"></canvas>
                <div style="width:10px;height:10px;flex:none" data-offset-x="{x}" data-offset-y="{y}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_wrapped_orthogonal_leaf_keeps_its_cross_basis_separate_from_padding() {
    admit(
        r#"<div id="t" style="position:relative;display:flex;flex-wrap:wrap;width:180px;height:100px">
            <canvas width="60" height="30" style="writing-mode:vertical-rl;flex:1;
                height:stretch;min-height:fit-content;width:60%;max-width:stretch;
                aspect-ratio:2;margin:4px;padding:5%;box-sizing:border-box"
                data-expected-width="162" data-expected-height="92" data-offset-x="4" data-offset-y="4"></canvas>
            <div style="width:10px;height:10px;flex:none" data-offset-x="170"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn an_orthogonal_flex_line_cannot_override_ratio_or_intrinsic_main_limits() {
    for (rule, width, sibling) in [
        ("aspect-ratio:1/2", 165, 15),
        ("aspect-ratio:2", 180, 0),
        ("", 180, 0),
        ("min-width:min-content", 165, 15),
        ("max-width:min-content", 78, 15),
        ("aspect-ratio:1/2;min-width:min-content", 165, 15),
        ("aspect-ratio:1/2;max-width:min-content", 84, 15),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:flex;width:180px;height:150px">
                <div style="display:flex;flex:1;width:stretch;min-height:stretch;
                        writing-mode:vertical-rl;padding:5%;{rule}"
                    data-expected-width="{width}" data-expected-height="150">
                    <div style="width:60px;height:40px"></div>
                </div>
                <div style="width:15px;height:20px" data-expected-width="{sibling}" data-offset-x="{width}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_grid_measures_its_intrinsic_maximum_with_room_for_stretched_tracks() {
    for (rule, width, peer) in [
        ("display:grid;min-width:0", 165, 15),
        ("display:grid;min-width:0;grid-template-rows:60px", 78, 15),
        ("display:grid", 180, 0),
        ("display:flex;min-width:0", 78, 15),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:flex;width:180px;height:150px">
                <div style="flex:1;writing-mode:vertical-rl;padding:5%;width:stretch;
                        max-width:min-content;height:40px;{rule}"
                    data-expected-width="{width}" data-expected-height="58">
                    <div style="width:60px;height:40px"></div>
                </div>
                <div style="width:15px;height:20px" data-expected-width="{peer}" data-offset-x="{width}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_ratio_uses_the_preferred_block_size_to_fit_a_definite_cross_size() {
    for (ratio, extra, child, width, height, peer) in [
        ("2", "", 40, 180, 99, 0),
        ("1/2", "height:stretch;flex:0 1 90px", 190, 108, 150, 15),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:flex;width:180px;height:150px">
                <div style="flex:1;writing-mode:vertical-rl;padding:5%;width:stretch;
                        max-height:min-content;aspect-ratio:{ratio};{extra}"
                    data-expected-width="{width}" data-expected-height="{height}">
                    <div style="width:60px;height:{child}px"></div>
                </div>
                <div style="width:15px;height:20px" data-expected-width="{peer}" data-offset-x="{width}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_intrinsic_main_limit_includes_the_auto_cross_size_content_floor() {
    for (limit, content, width, height, peer) in [
        ("max-width:min-content", 40, 162, 114, 15),
        ("max-width:min-content", 190, 165, 150, 15),
        ("min-width:0;max-width:min-content", 40, 162, 114, 15),
        ("min-width:0;max-width:min-content", 190, 165, 150, 15),
        ("min-width:min-content", 190, 216, 150, 0),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:flex;width:180px;height:150px">
                <div style="display:flex;flex:1;writing-mode:vertical-rl;padding:5%;width:80%;
                        align-self:center;aspect-ratio:3/2;max-height:stretch;{limit}"
                    data-expected-width="{width}" data-expected-height="{height}">
                    <div style="width:60px;height:{content}px"></div>
                </div>
                <div style="width:15px;height:20px" data-expected-width="{peer}" data-offset-x="{width}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_intrinsic_main_size_transfers_its_stretched_minimum() {
    for display in ["block", "flex", "grid"] {
        for (width, bounds, expected) in [
            ("min-content", "min-width:stretch", [90, 90, 140]),
            ("max-content", "min-width:stretch;max-height:70px", [70; 3]),
            (
                "fit-content",
                "min-width:stretch;max-width:140px",
                [90, 90, 140],
            ),
            (
                "min-content",
                "min-width:stretch;max-height:min-content",
                [90; 3],
            ),
            (
                "max-content",
                "min-width:stretch;min-height:stretch",
                [100; 3],
            ),
            ("fit-content", "min-width:stretch;overflow:hidden", [90; 3]),
            (
                "min-content",
                "min-width:stretch;height:min-content",
                [90, 90, 140],
            ),
        ] {
            for (height, result) in [0, 40, 140].into_iter().zip(expected) {
                let content = if height == 0 {
                    String::new()
                } else {
                    format!(r#"<div style="width:20px;height:{height}px"></div>"#)
                };
                let page = format!(
                    r#"<div id="t" style="display:flex;align-items:start;width:180px;height:100px">
                        <div style="display:{display};writing-mode:vertical-rl;aspect-ratio:2;width:{width};{bounds}"
                            data-expected-width="180" data-expected-height="{result}">{content}</div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn an_orthogonal_cross_fit_keeps_the_content_floor_until_after_distribution() {
    for display in ["flex", "grid", "block"] {
        for alignment in ["align-items:start", "flex-wrap:wrap;align-content:start"] {
            for (rule, heights) in [
                ("max-width:140px;max-height:min-content", [94, 98]),
                ("max-width:stretch", [94, 164]),
                ("max-width:stretch;height:min-content", [98, 164]),
                ("max-height:min-content", [98, 98]),
            ] {
                for (content, height) in [40, 140].into_iter().zip(heights) {
                    let page = format!(
                        r#"<div id="t" style="position:relative;display:flex;{alignment};width:180px;height:100px">
                            <div style="display:{display};writing-mode:vertical-rl;aspect-ratio:2;
                                    width:fit-content;min-width:stretch;{rule};flex-basis:200px;
                                    border:3px solid;padding:5%;margin:4px"
                                data-expected-width="172" data-expected-height="{height}" data-offset-x="4" data-offset-y="4">
                                <div style="width:220px;height:{content}px"></div>
                            </div>
                        </div>"#
                    );
                    admit(&page, CHECK);
                }
            }
        }
    }
}

#[test]
fn an_orthogonal_ratio_item_in_an_auto_height_row_measures_its_content_floor() {
    for display in ["block", "grid", "flex"] {
        for (flex, width, short) in [("1 1 20px", 180, 90), ("0 0 200px", 200, 100)] {
            for (content, height) in [(140, 140), (40, short)] {
                let page = format!(
                    r#"<div id="t" style="display:flex;align-items:start;width:180px">
                        <div style="display:{display};writing-mode:vertical-rl;aspect-ratio:2;
                                width:min-content;min-width:stretch;flex:{flex}"
                            data-expected-width="{width}" data-expected-height="{height}">
                            <div style="width:20px;height:{content}px"></div>
                        </div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn an_orthogonal_ratio_fits_the_preferred_main_size_before_transferring_it() {
    for (height, content, w, h) in [
        ("min-content", 0, 70, 35),
        ("min-content", 60, 120, 60),
        ("min-content;min-height:80px", 0, 160, 80),
        ("auto;align-self:start", 0, 70, 35),
        ("50px", 0, 100, 50),
        ("stretch", 0, 200, 100),
    ] {
        let child = if content == 0 {
            String::new()
        } else {
            format!(r#"<div style="width:30px;height:{content}px"></div>"#)
        };
        let page = format!(
            r#"<div id="t" style="display:flex;width:180px;height:100px">
                <div style="writing-mode:vertical-rl;aspect-ratio:2;width:stretch;height:{height};
                    min-width:min-content;max-width:70px" data-expected-width="{w}"
                    data-expected-height="{h}">{child}</div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_replaced_intrinsic_cross_preference_uses_the_flexed_height() {
    for (width, limits, w, h) in [
        ("min-content", "min-height:stretch", 50, 100),
        (
            "max-content",
            "min-height:stretch;height:max-content",
            50,
            100,
        ),
        (
            "fit-content",
            "min-height:stretch;margin:5%;padding:3px",
            44,
            82,
        ),
        ("min-content", "min-height:stretch;max-width:45px", 45, 100),
        ("min-content", "min-height:stretch;min-width:78px", 78, 100),
        ("min-content", "", 60, 120),
        ("75px", "min-height:stretch", 75, 100),
    ] {
        let page = format!(
            r#"<div id="t" style="display:flex;flex-direction:column;width:180px;height:100px">
                <canvas width="60" height="40" style="aspect-ratio:1/2;width:{width};
                    max-height:min-content;{limits}" data-expected-width="{w}"
                    data-expected-height="{h}"></canvas>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_grid_keeps_the_main_minimum_from_the_fitted_cross_size() {
    for (height, w, h) in [
        ("stretch", 200, 100),
        ("50px", 100, 50),
        ("min-content", 70, 35),
    ] {
        let page = format!(
            r#"<div id="t" style="display:flex;width:180px;height:100px">
                <div style="display:grid;writing-mode:vertical-rl;aspect-ratio:2;
                    width:stretch;height:{height};min-width:min-content;max-width:70px"
                    data-expected-width="{w}" data-expected-height="{h}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_wrapped_column_transfers_the_main_limits_before_fitting_the_line() {
    for display in ["block", "flex", "grid"] {
        for (limits, width) in [
            ("min-width:stretch;min-height:120px", 290),
            ("max-width:stretch;min-height:stretch", 240),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:flex;flex-flow:column wrap;width:max-content;height:120px"
                    data-expected-width="290">
                    <div style="width:50px;height:40px"></div>
                    <div style="display:{display};aspect-ratio:2;{limits}"
                        data-expected-width="{width}" data-expected-height="120"
                        data-offset-x="50" data-offset-y="0"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_wrapped_column_transfers_a_cap_only_for_an_indefinite_height() {
    for display in ["block", "flex", "grid"] {
        for (parent, height, width) in [
            ("height", "auto", 100),
            ("height", "stretch", 260),
            ("max-height", "stretch", 100),
            ("max-height", "75px", 260),
        ] {
            let page = format!(
                r#"<div id="t" style="position:relative;display:flex;flex-flow:column wrap;width:max-content;{parent}:120px"
                    data-expected-width="{width}">
                    <div style="width:50px;height:40px"></div>
                    <div style="display:{display};aspect-ratio:2;max-width:stretch;max-height:50px;height:{height}"
                        data-expected-width="{width}" data-expected-height="50" data-offset-y="40">
                        <div style="width:260px;height:120px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn an_orthogonal_items_content_reads_its_block_target_before_intrinsic_limits() {
    for (display, width, edges, child, outer, inner) in [
        ("block", "stretch", "", "stretch", 100, 100),
        ("block", "60px", "padding:5px", "100%", 70, 60),
        ("block", "stretch", "padding:5px", "50%", 55, 45),
        ("block", "60px", "", "auto", 0, 0),
        ("flex", "60px", "", "stretch", 60, 60),
        (
            "flex",
            "60px",
            "border:3px solid;box-sizing:border-box",
            "50%",
            33,
            27,
        ),
        ("flex", "stretch", "", "auto", 100, 100),
    ] {
        let page = format!(
            r#"<div id="t" style="display:flex;width:100px;height:100px">
                <div style="writing-mode:vertical-rl;display:{display};width:{width};
                        max-width:max-content;{edges}" data-expected-width="{outer}">
                    <div style="width:{child}" data-expected-width="{inner}"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_orthogonal_intrinsic_minimum_keeps_the_independent_maximum_as_its_basis() {
    for (display, limit, width) in [
        ("block", "stretch", 150),
        ("flex", "70px", 105),
        ("flex;flex-direction:column", "stretch", 150),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:flex;width:100px;height:100px">
                <div style="writing-mode:vertical-rl;display:{display};width:140px;
                        max-width:{limit};min-width:min-content" data-expected-width="{width}">
                    <div style="width:150%;height:5px" data-expected-width="{width}"></div>
                </div>
                <div style="flex:none;width:80px" data-offset-x="{width}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_row_items_intrinsic_block_limits_use_its_distributed_inline_size() {
    for (sizing, width, height) in [
        ("height:stretch;max-height:max-content", 200, 100),
        ("max-height:max-content", 200, 100),
        ("height:50px;min-height:min-content", 200, 100),
        ("height:50px;max-height:max-content", 200, 50),
        ("flex:1;height:stretch;max-height:max-content", 400, 200),
        (
            "flex:1;height:50px;min-height:max-content;max-height:120px",
            400,
            200,
        ),
        (
            "height:stretch;min-height:stretch;max-height:max-content",
            200,
            300,
        ),
    ] {
        for display in ["block", "flex", "grid"] {
            let page = format!(
                r#"<div id="t" style="display:flex;height:300px;width:400px">
                    <div style="display:{display};width:200px;aspect-ratio:2;{sizing}"
                        data-expected-width="{width}" data-expected-height="{height}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}
