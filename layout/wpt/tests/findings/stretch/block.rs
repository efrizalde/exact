use super::*;

#[test]
fn a_ratio_limits_a_definite_stretch_after_margin_collapse() {
    for display in ["block", "flow-root", "flex", "grid"] {
        for (limits, height) in [
            ("max-height:max-content", 100),
            ("max-height:fit-content", 100),
            ("min-height:max-content;max-height:30px", 100),
            ("max-height:min-content;min-height:130px", 130),
            ("", 120),
        ] {
            let page = format!(
                r#"<div id="t" style="width:200px;height:120px">
                    <div style="display:{display};width:stretch;height:stretch;aspect-ratio:2;margin:10px 0;{limits}"
                        data-expected-width="200" data-expected-height="{height}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn an_orthogonal_ratio_minimum_can_reject_a_float_band() {
    for display in ["block", "flow-root", "flex", "grid"] {
        for (height, width, y) in [(60, 200, 30), (55, 110, 0)] {
            let page = format!(
                r#"<div id="t" style="position:relative;width:200px">
                    <div style="float:right;width:90px;height:30px"></div>
                    <div style="display:{display};writing-mode:vertical-rl;aspect-ratio:2;
                         width:stretch;min-width:min-content;height:{height}px"
                         data-expected-width="{width}" data-expected-height="{height}" data-offset-y="{y}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn an_intrinsic_maximum_keeps_a_stretched_ratio_box_from_growing_to_taller_content() {
    for display in ["block", "flex", "grid"] {
        for (limit, height) in [("max-content", 100), ("none", 140)] {
            let page = format!(
                r#"<div id="t" style="width:200px;height:120px">
                    <div style="display:{display};width:stretch;aspect-ratio:2;max-height:{limit}"
                        data-expected-width="200" data-expected-height="{height}">
                        <div style="width:160px;height:140px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn fit_the_intrinsic_inline_bound_before_transferring_the_block_limit() {
    for display in ["block", "flex", "grid"] {
        for (inline, height, limits, width, used) in [
            (
                "max-width:max-content",
                "stretch",
                "max-height:max-content",
                200,
                100,
            ),
            (
                "min-width:min-content",
                "stretch",
                "max-height:max-content",
                240,
                120,
            ),
            (
                "max-width:max-content",
                "stretch",
                "min-height:max-content;max-height:30px",
                60,
                30,
            ),
            (
                "min-width:min-content",
                "stretch",
                "min-height:max-content;max-height:30px",
                200,
                100,
            ),
            (
                "max-width:max-content",
                "auto",
                "max-height:max-content",
                0,
                0,
            ),
        ] {
            let page = format!(
                r#"<div id="t" style="width:200px;height:120px">
                    <div style="display:{display};aspect-ratio:2;width:stretch;{inline};height:{height};{limits}"
                        data-expected-width="{width}" data-expected-height="{used}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn the_automatic_inline_floor_supplies_the_intrinsic_block_minimum() {
    for display in ["block", "flex", "grid"] {
        for (width, height) in [(70, 35), (160, 80)] {
            let page = format!(
                r#"<div id="t" style="width:200px;height:120px">
                    <div style="display:{display};aspect-ratio:2;height:stretch;min-height:max-content;max-height:30px"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:{width}px;height:140px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}
