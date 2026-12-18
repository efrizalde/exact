//! Copy the kernel schema's named text styles, each at every body size the schema gives,
//! and its per-column font rows.
use exact_schema::metrics;
use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    println!("cargo:rustc-check-cfg=cfg(exact_button_metrics)");
    println!("cargo:rustc-check-cfg=cfg(exact_core_product)");
    println!("cargo:rustc-check-cfg=cfg(exact_mac_markdown)");
    println!("cargo:rustc-check-cfg=cfg(exact_native)");
    println!("cargo:rustc-check-cfg=cfg(exact_select_control)");
    println!("cargo:rustc-check-cfg=cfg(exact_switch_control)");
    println!("cargo:rustc-check-cfg=cfg(exact_host_appkit)");
    println!("cargo:rustc-check-cfg=cfg(exact_typography)");
    println!("cargo:rustc-check-cfg=cfg(exact_tier2_text)");
    // The names are apart from the rows: a product's literals are read by name, and only
    // a product whose plan names a style links the rows.
    println!("cargo:rustc-check-cfg=cfg(exact_material_type)");
    let bodies = exact_schema::TEXT_STYLE_BODIES;
    let mut out = String::from("const NAMES: &[(&str, &str)] = &[\n");
    for row in exact_schema::TEXT_STYLES {
        writeln!(out, "({:?}, {:?}),", row.name, row.alias).unwrap();
    }
    write!(
        out,
        "];\nconst BODY_COUNT: usize = {};\nstatic BODIES: [f32; BODY_COUNT] = {bodies:?};\nstatic ROWS: [Row; {}] = [\n",
        bodies.len(),
        exact_schema::TEXT_STYLES.len()
    )
    .unwrap();
    for row in exact_schema::TEXT_STYLES {
        let leading = row.leadings.map(|v| v.unwrap_or(0.).to_bits());
        writeln!(
            out,
            "Row {{ sizes: {:?}, ios_pitches: {:?}, weights: {:?}, leading: {:?} }},",
            row.sizes, row.ios_pitches, row.weights, leading
        )
        .unwrap();
    }
    out.push_str("];\nconst HEADING: [u16; 4] = ");
    use metrics::Column::*;
    let metric = metrics::named("-exact-heading-title-weight").unwrap();
    let weights = [Web, Ios, Mac, Neutral].map(|column| match metrics::value(metric, column) {
        exact_schema::MetricValue::Number(v) => v as u16,
        exact_schema::MetricValue::Text("unset") => 0,
        _ => panic!("heading weight must be numeric or unset"),
    });
    writeln!(out, "{weights:?};").unwrap();
    writeln!(
        out,
        "const IOS_COLUMN: usize = {};",
        metrics::column_index(Ios)
    )
    .unwrap();
    let (w, h) = metrics::BUTTON_DEFAULT_SIZE;
    writeln!(
        out,
        "pub(crate) const BUTTON_SIZE: [i32; 2] = [{}, {}];",
        (w * 64.) as i32,
        (h * 64.) as i32
    )
    .unwrap();
    let mark = metrics::length_in(exact_schema::metric::MARK_SIZE, Web, 16., 16.).unwrap_or(13.);
    let sw_w = metrics::length_in(exact_schema::metric::SWITCH_WIDTH, Web, 16., 16.).unwrap_or(38.);
    let sw_h =
        metrics::length_in(exact_schema::metric::SWITCH_HEIGHT, Web, 16., 16.).unwrap_or(22.);
    let range_h =
        metrics::length_in(exact_schema::metric::RANGE_HEIGHT, Web, 16., 16.).unwrap_or(16.);
    let to_u = |v: f32| (v * 64. + 0.5) as i32;
    writeln!(
        out,
        "pub(crate) const CONTROL_SIZES: [[i32; 2]; 8] = [\n\
         [{}, {}], // Checkbox/Radio\n\
         [{}, {}], // Switch\n\
         [{}, {}], // Select\n\
         [{}, {}], // Range\n\
         [{}, {}], // File\n\
         [{}, {}], // Date\n\
         [{}, {}], // Time\n\
         [{}, {}], // DateTimeLocal\n\
         ];",
        to_u(mark),
        to_u(mark),
        to_u(sw_w),
        to_u(sw_h),
        to_u(46.0),
        to_u(36.0),
        to_u(129.0),
        to_u(range_h),
        to_u(347.0),
        to_u(25.0),
        to_u(164.0),
        to_u(36.0),
        to_u(131.796_88),
        to_u(36.0),
        to_u(247.0),
        to_u(36.0),
    )
    .unwrap();
    // The light and dark colour of each inset side, top first, as the kernel paints it:
    // the core writes no border colour, so an inset side is shaded from the same grey.
    let shadowed = (
        metrics::INSET_DEFAULT_SHADOWED_RGBA,
        metrics::INSET_DEFAULT_SHADOWED_RGBA,
    );
    let lit = (metrics::INSET_CURRENT_RGBA, metrics::INSET_CURRENT_RGBA);
    let shades = [shadowed, lit, lit, shadowed];
    writeln!(
        out,
        "pub(crate) const INSET_SHADES: [(u32, u32); 4] = {shades:?};"
    )
    .unwrap();
    let ramps = exact_schema::LENGTH_RAMPS;
    assert!(ramps.len() <= 256);
    writeln!(out, "const LENGTHS: &[[f32; BODY_COUNT]] = &[").unwrap();
    for (_, sizes) in ramps {
        writeln!(out, "{sizes:?},").unwrap();
    }
    out.push_str("];\n");
    // Material font size and line height in sp. One Android conversion per distinct value.
    let mut sp = Vec::new();
    let mut roles = Vec::new();
    for row in exact_schema::TEXT_STYLES {
        let (size, pitch) = match row.name {
            "large-title" => (36, 44),
            "title1" => (28, 36),
            "title2" => (24, 32),
            "title3" => (22, 28),
            "headline" | "body" | "callout" => (16, 24),
            "subheadline" => (14, 20),
            "footnote" | "caption1" => (12, 16),
            "caption2" => (11, 16),
            name => panic!("missing Material type for {name}"),
        };
        roles.push((size, pitch));
        sp.extend([size, pitch]);
    }
    sp.sort_unstable();
    sp.dedup();
    let index = |n| sp.binary_search(&n).unwrap();
    let rows: Vec<_> = roles.iter().map(|&(s, h)| (index(s), index(h))).collect();
    writeln!(out, "pub const MATERIAL_SP: [u8; {}] = {sp:?};", sp.len()).unwrap();
    writeln!(
        out,
        "#[cfg(any(test, exact_material_type))] const MATERIAL: &[(usize, usize)] = &{rows:?};"
    )
    .unwrap();
    writeln!(
        out,
        "#[cfg(any(test, exact_material_type))] const BODY_SP: usize = {};",
        index(16)
    )
    .unwrap();
    let dest = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(dest.join("fonts.rs"), out).unwrap();
}
