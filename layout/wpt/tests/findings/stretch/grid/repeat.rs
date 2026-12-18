use super::*;

#[test]
fn a_definite_bound_counts_tracks_before_the_grid_fits_its_content() {
    for (repeat, bound, width, x, y) in [
        ("auto-fill", "max-width:200px", 200, 80, 0),
        ("auto-fill", "max-width:100%", 200, 80, 0),
        ("auto-fill", "max-width:stretch", 200, 80, 0),
        ("auto-fill", "min-width:190px", 200, 80, 0),
        ("auto-fill", "min-width:stretch", 240, 80, 0),
        ("auto-fill", "max-width:95px;min-width:125px", 125, 80, 0),
        ("auto-fit", "max-width:200px", 120, 80, 0),
        ("auto-fit", "min-width:stretch", 220, 80, 0),
        ("auto-fill", "", 40, 0, 10),
    ] {
        let page = format!(
            r#"<div style="width:220px"><div id="t" style="position:relative;display:grid;
                grid-template-columns:repeat({repeat},40px);width:fit-content;{bound}"
                data-expected-width="{width}">
                <div style="height:5px"></div><div style="height:5px"></div>
                <div style="height:5px" data-offset-x="{x}" data-offset-y="{y}"></div>
            </div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn the_auto_fill_ceiling_leaves_room_for_complete_tracks_and_gaps() {
    for (sizing, width) in [
        ("width:fit-content;max-width:784px", 760),
        ("width:max-content;max-width:200px;column-gap:10px", 190),
        ("width:fit-content;max-width:200px;padding:0 10px", 220),
    ] {
        let page = format!(
            r#"<div id="t" style="display:grid;grid-template-columns:repeat(auto-fill,40px);{sizing}"
                data-expected-width="{width}"><div style="height:5px"></div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn an_intrinsic_track_maximum_preserves_the_repeat_count() {
    let page = format!(
        r#"{AHEM}<div style="font:10px/1 Ahem;width:300px">
            <div id="t" style="display:grid;grid-template-columns:repeat(auto-fill,minmax(40px,max-content));
                width:fit-content;max-width:200px" data-expected-width="200">
                <div>XXXXXX</div><div>X</div>
            </div>
        </div>"#
    );
    admit(&page, READY);
}

#[test]
fn a_positioned_grid_counts_complete_tracks_in_the_inset_adjusted_space() {
    for (limit, edges, width, x, y) in [
        ("max-width:stretch", "", 120, 80, 0),
        ("max-width:140px", "", 120, 80, 0),
        ("min-width:stretch", "", 160, 80, 0),
        (
            "max-width:stretch",
            "margin:0 4px;column-gap:4px",
            128,
            88,
            0,
        ),
        ("max-width:stretch", "padding:0 5%;margin:0 5%", 100, 10, 10),
        ("max-width:70%", "padding:0 5%;margin:0 5%", 140, 90, 0),
    ] {
        let page = format!(
            r#"<div id="t" style="position:relative;width:200px">
                <div style="position:absolute;left:30px;right:30px;display:grid;
                    grid-template-columns:repeat(auto-fill,40px);width:fit-content;{limit};{edges}"
                    data-expected-width="{width}">
                    <div style="height:10px"></div><div style="height:10px"></div>
                    <div style="height:10px" data-offset-x="{x}" data-offset-y="{y}"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_ratio_limit_fits_the_rows_before_column_flow_places_the_children() {
    for (width, height, limit, used, x, y) in [
        ("100px", "stretch", "max-height:max-content", 50, 50, 0),
        ("100px", "stretch", "max-height:80px", 80, 0, 30),
        ("60%", "30px", "min-height:min-content", 72, 0, 30),
        ("stretch", "stretch", "max-height:fit-content", 120, 0, 30),
    ] {
        for repeat in ["auto-fill", "auto-fit"] {
            let page = format!(
                r#"<div style="height:180px;width:240px"><div id="t" data-expected-height="{used}"
                    style="position:relative;display:grid;grid-auto-flow:column;
                        grid-template-rows:repeat({repeat},30px);aspect-ratio:2;
                        width:{width};height:{height};{limit}">
                    <div></div><div data-offset-x="{x}" data-offset-y="{y}"></div>
                </div></div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_column_that_grows_to_its_content_can_admit_another_repeated_row() {
    admit(
        r#"<div style="height:180px;width:240px"><div id="t"
            style="position:relative;display:grid;grid-auto-flow:column;
                grid-template-rows:repeat(auto-fill,30px);aspect-ratio:2;
                height:30px;min-height:min-content"
            data-expected-width="120" data-expected-height="60">
            <div style="width:120px"></div>
            <div data-expected-width="120" data-offset-x="0" data-offset-y="30"></div>
        </div></div>"#,
        CHECK,
    );
}
