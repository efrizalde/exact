//! What the core admits of the measured plans: the E18 Rows plan, Hello and Notes whole,
//! the widened Rows fixture with its app call, and its keyed window.
//! The products' plans are the measured ones. When a key is admitted this fails.
use exact_core_cost::*;

fn keys(bytes: &[u8]) -> Vec<String> {
    missing(&decode(bytes))
        .into_iter()
        .map(|(k, _)| k)
        .collect()
}

/// `engine/cost`'s window exchange: its widened Rows fixture in a virtualized list, as
/// that crate's own source rewrite makes it, the row loop matched exactly once.
fn window_plan() -> Vec<u8> {
    let src = include_str!("../../cost/fixtures/rows.contract");
    let column = "      column:\n        for";
    assert_eq!(src.matches(column).count(), 1);
    let list = "      list testId=\"window\" virtualized=true height=96 estimated-item-height=32 scrollTop=offset:\n        for";
    contract::compile(&src.replace(column, list))
        .unwrap()
        .encode()
}

#[test]
fn the_measured_plans_are_admitted_as_the_readings_say() {
    for (name, bytes) in [
        ("hello", hello_plan()),
        ("rows", exact_engine_cost::rows_plan()),
        (
            "rows in a scroll container",
            product::scroll::BYTES.to_vec(),
        ),
        ("notes", notes_plan()),
        ("the widened rows fixture", drive::rows_fixture()),
        ("the window exchange's virtualized list", window_plan()),
    ] {
        let missing = keys(&bytes);
        assert!(missing.is_empty(), "{name}: {missing:?}");
    }
}

/// The plans the products link are byte for byte the plans the readings compile.
#[test]
fn the_products_plans_are_the_measured_plans() {
    assert_eq!(product::rows::BYTES, exact_engine_cost::rows_plan());
    assert_eq!(product::notes::BYTES, notes_plan());
    let rows = include_str!("../../cost/src/rows.contract");
    let scroll = contract::compile(&scroll_source(rows)).unwrap().encode();
    assert_eq!(product::scroll::BYTES, scroll);
    assert!(product::rows::LINKS.theme.is_none(), "Rows has no theme");
    assert!(product::notes::LINKS.theme.is_some(), "Notes has its theme");
}

#[test]
fn plain_text_root_matches_block_layout_and_refuses_a_container() {
    use exact_core::layout_seam::Constraints;
    use exact_core::style_ir::BodyFont;
    use exact_core_plan::{boot_linked, Links, StyleColumn};
    const LINKS: Links = product::hello::LINKS.in_column(StyleColumn::Web);
    let boot = |plan: &exact_plan::Plan, links| {
        boot_linked::<false, { LINKS.selection() }>(
            plan,
            7,
            Constraints::new(320 * 64, 640 * 64),
            "/",
            0.,
            links,
        )
    };
    let frames = |plan: &exact_plan::Plan, links| {
        let mut session = boot(plan, links).unwrap();
        let root = session.reader().node_at(0).unwrap().id;
        let mut revisions = Vec::new();
        for (width, font) in [
            (320 * 64, 16.),
            (799, 16.),
            (799, 18.25),
            (0, 17.),
            (6400, 12.),
        ] {
            session
                .resize_session(
                    &[root],
                    Constraints::new(width, 640 * 64),
                    BodyFont::from_points(font).unwrap(),
                )
                .unwrap();
            let revision = session.take_revision().unwrap();
            revisions.push(revision.delta.encode().unwrap());
            session.acknowledge(revision.epoch).unwrap();
        }
        revisions
    };
    let block = Links {
        layout: Some(exact_core_layout::driver_block_without_inline),
        ..LINKS
    };
    for text in ["Hello world", "", "a\nb", &"あ β ".repeat(1200)] {
        let source = format!("component App:\n  view:\n    text {text:?}\n");
        let plan = contract::compile(&source).unwrap();
        assert_eq!(frames(&plan, LINKS), frames(&plan, block));
    }
    let mut replacement = exact_plan::Plan::decode(product::hello::BYTES).unwrap();
    replacement.code_mut().resize(64 * 1024, 0);
    let paged = exact_plan::Plan::decode_admitted::<{ LINKS.admitted_tables_mask() }>(
        &replacement.encode(),
    )
    .unwrap();
    assert!(paged.is_code_paged());
    assert_eq!(frames(&paged, LINKS), frames(&replacement, LINKS));
    assert!(!paged.is_code_materialized());
    let container =
        contract::compile("component App:\n  view:\n    view:\n      text \"x\"\n").unwrap();
    assert!(boot(&container, LINKS)
        .err()
        .is_some_and(|e| e.contains("layout.text-root")));
}
