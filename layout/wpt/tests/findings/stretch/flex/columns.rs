use super::*;

#[test]
fn a_column_clamps_the_cross_size_to_the_items_intrinsic_width() {
    for display in ["block", "grid", "flex"] {
        for wrap in ["nowrap", "wrap"] {
            for (width, limit, content, expected) in [
                ("stretch", "max-width:min-content", 40, 60),
                ("stretch", "min-width:max-content", 250, 270),
                ("100px", "max-width:max-content", 40, 60),
                ("auto", "max-width:min-content", 40, 60),
                (
                    "auto",
                    "max-width:min-content",
                    250,
                    if wrap == "wrap" { 270 } else { 180 },
                ),
            ] {
                let page = format!(
                    r#"<div id="t" style="display:flex;flex-flow:column {wrap};width:200px;height:120px">
                        <div style="display:{display};width:{width};{limit};margin:5%;padding:5%;box-sizing:border-box"
                            data-expected-width="{expected}" data-expected-height="40">
                            <div style="width:{content}px;height:20px"></div>
                        </div>
                    </div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn a_column_transfers_the_fitted_width_to_its_intrinsic_height_maximum() {
    for display in ["block", "flex", "grid"] {
        for (rule, w, h) in [
            ("max-height:max-content", 200, 100),
            ("max-height:min-content;width:150px", 150, 75),
            ("max-height:max-content;align-self:start", 0, 0),
            ("max-height:stretch", 220, 110),
        ] {
            let page = format!(
                r#"<div id="t" style="display:flex;position:relative;flex-direction:column;width:200px;height:120px">
                    <div style="display:{display};aspect-ratio:2;height:stretch;min-width:min-content;{rule}"
                        data-expected-width="{w}" data-expected-height="{h}"></div>
                    <div style="width:10px;height:10px;flex:none" data-offset-y="{h}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_column_transfers_a_definite_width_with_an_intrinsic_limit_before_flexing() {
    for display in ["block", "flex", "grid"] {
        for (ratio, bounds, w, h) in [
            (1, "max-width:max-content;min-height:min-content", 150, 150),
            (2, "max-width:max-content;max-height:max-content", 150, 75),
            (2, "min-width:min-content;max-height:max-content", 240, 120),
        ] {
            let page = format!(
                r#"<div id="t" style="display:flex;position:relative;flex-direction:column;width:200px;height:120px">
                    <div style="display:{display};aspect-ratio:{ratio};height:stretch;width:150px;{bounds}"
                        data-expected-width="{w}" data-expected-height="{h}">
                        <div style="width:260px;height:140px"></div>
                    </div>
                    <div style="width:10px;height:10px;flex:none" data-offset-y="{h}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_known_flex_minimum_still_needs_the_intrinsic_maximum() {
    for minimum in ["min-height:0", "min-height:90px", "overflow:hidden"] {
        for width in ["min-width:min-content", "", "width:stretch"] {
            let page = format!(
                r#"<div id="t" style="display:flex;flex-direction:column;width:200px;height:120px">
                    <div style="aspect-ratio:2;height:stretch;max-height:max-content;{minimum};{width}"
                        data-expected-width="200" data-expected-height="100"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn an_intrinsic_column_minimum_precedes_a_dependent_maximum() {
    for (width, bounds, w, h) in [
        ("max-content", "max-height:stretch", 260, 520),
        ("min-content", "max-height:50%", 260, 520),
        ("max-content", "max-height:70px", 35, 70),
        ("150px", "max-height:70px;max-width:min-content", 35, 70),
        ("150px", "max-height:70px", 150, 300),
    ] {
        let page = format!(
            r#"<div id="t" style="display:flex;flex-direction:column;width:200px;height:120px">
                <div style="display:grid;aspect-ratio:1/2;align-self:start;width:{width};
                    min-height:fit-content;{bounds}" data-expected-width="{w}" data-expected-height="{h}">
                    <div style="width:260px;height:20px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_column_with_a_shrink_to_fit_item_uses_content_for_its_intrinsic_maximum() {
    for width in ["auto", "max-content"] {
        let page = format!(
            r#"<div id="t" style="display:flex;flex-direction:column;width:200px;height:120px">
                <div style="aspect-ratio:2;align-self:start;width:{width};height:stretch;max-height:max-content"
                    data-expected-width="50" data-expected-height="25">
                    <div style="width:50px;height:20px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn the_parent_measures_column_content_before_transferring_the_stretched_height() {
    for display in ["block", "flex", "grid"] {
        let page = format!(
            r#"<div id="t" style="display:flex;flex-direction:column;width:200px;height:120px">
                <div style="display:{display};aspect-ratio:1;align-self:start;min-width:0;
                    min-height:min-content;height:stretch" data-expected-width="110" data-expected-height="110"></div>
                <div style="flex:none;width:1px;height:10px"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_wrapped_column_uses_the_main_size_after_the_intrinsic_minimum() {
    for display in ["block", "grid", "flex"] {
        for (wrap, height, maximum, w, h) in [
            ("nowrap", "stretch", "stretch", 200, 133),
            ("wrap", "stretch", "stretch", 260, 173),
            ("wrap", "stretch", "50%", 260, 173),
            ("wrap", "auto", "50%", 200, 173),
        ] {
            let page = format!(
                r#"<div id="t" style="display:flex;flex-flow:column {wrap};width:200px;height:120px">
                    <div style="display:{display};aspect-ratio:3/2;max-width:min-content;
                        height:{height};min-height:min-content;max-height:{maximum}"
                        data-expected-width="{w}" data-expected-height="{h}">
                        <div style="width:260px;height:20px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn an_automatic_width_observes_the_main_limits_after_flexing() {
    for (rule, content, w, h) in [
        ("height:stretch;max-height:stretch", 50, 120, 100),
        ("height:stretch;max-height:stretch", 260, 150, 100),
        (
            "height:stretch;max-height:stretch;min-height:fit-content",
            260,
            260,
            173,
        ),
        (
            "height:fit-content;min-height:stretch;max-height:min-content",
            50,
            150,
            100,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="display:flex;flex-direction:column;width:200px;height:120px">
                <div style="align-self:start;aspect-ratio:3/2;max-width:min-content;margin:5%;{rule}"
                    data-expected-width="{w}" data-expected-height="{h}">
                    <div style="width:{content}px;height:20px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_definite_width_meets_its_intrinsic_maximum_before_supplying_the_column_basis() {
    for display in ["block", "flex", "grid"] {
        for (width, content, flex, size) in [
            ("150px", 50, "none", 50),
            ("75%", 50, "1", 110),
            ("150px", 260, "none", 120),
        ] {
            let page = format!(
                r#"<div id="t" style="display:flex;position:relative;flex-direction:column;width:200px;height:120px">
                    <div style="display:{display};flex:{flex};width:{width};aspect-ratio:1;
                        max-height:stretch;max-width:max-content"
                        data-expected-width="{size}" data-expected-height="{size}">
                        <div style="width:{content}px;height:20px"></div>
                    </div>
                    <div style="flex:none;width:10px;height:10px" data-offset-y="{size}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_wrapped_column_uses_the_fitted_width_for_an_intrinsic_height() {
    for (flow, style, w, h, x) in [
        (
            "column wrap",
            "display:flex;width:150px;aspect-ratio:1;max-width:min-content",
            150,
            150,
            164,
        ),
        (
            "column-reverse wrap-reverse",
            "display:grid;align-self:center;width:75%;aspect-ratio:1/2;max-width:fit-content",
            143,
            285,
            17,
        ),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:flex;width:190px;height:126px;flex-flow:{flow}">
                <div style="{style};height:min-content;flex:none;min-height:stretch"
                    data-expected-width="{w}" data-expected-height="{h}">
                    <div style="width:250px;height:44px"></div>
                </div>
                <div style="width:13px;height:14px;flex:none" data-offset-x="{x}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_grid_flex_item_transfers_its_block_size_for_an_intrinsic_width() {
    for (ratio, width, height, edge, parent, w, h) in [
        ("1/2", "min-content", "stretch", "", 60, 60, 120),
        ("1/2", "fit-content", "stretch", "margin:5px", 65, 55, 110),
        (
            "2",
            "max-content",
            "stretch",
            "border:3px solid",
            234,
            234,
            120,
        ),
        ("1", "fit-content", "80px", "", 80, 80, 80),
    ] {
        let page = format!(
            r#"<div id="t" style="display:flex;flex-direction:column;height:120px;width:fit-content"
                    data-expected-width="{parent}">
                <div style="display:grid;aspect-ratio:{ratio};width:{width};height:{height};
                        min-width:stretch;max-height:max-content;{edge}"
                    data-expected-width="{w}" data-expected-height="{h}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_intrinsic_ratio_width_accounts_for_the_block_edges_before_inline_limits() {
    for display in ["block", "flex", "grid"] {
        for (ratio, height, limits, sizing, width) in [
            (2, "fit-content", "min-height:min-content", "border-box", 12),
            (3, "min-content", "min-height:stretch", "border-box", 18),
            (4, "stretch", "max-height:max-content", "border-box", 24),
            (
                2,
                "max-content",
                "min-height:min-content;max-width:8px",
                "border-box",
                8,
            ),
            (2, "fit-content", "min-height:min-content", "content-box", 6),
        ] {
            let page = format!(
                r#"<div id="t" style="display:flex;flex-direction:column;width:180px">
                    <div style="display:{display};aspect-ratio:{ratio};border:3px solid;box-sizing:{sizing};
                        width:min-content;height:{height};{limits}"
                        data-expected-width="{width}" data-expected-height="6"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_wrapped_cross_maximum_reads_the_flexed_height_even_with_an_indefinite_basis() {
    for display in ["block", "flex", "grid"] {
        for height in [20, 60, 120] {
            let page = format!(
                r#"<div id="t" style="display:flex;flex-flow:column wrap;align-content:start">
                    <div style="display:{display};aspect-ratio:1/2;flex:1;height:{height}px;
                        max-width:max-content;max-height:stretch"
                        data-expected-width="220" data-expected-height="440">
                        <div style="width:220px;height:35px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}
