use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rustc-check-cfg=cfg(exact_mac_selection)");
    println!("cargo:rustc-check-cfg=cfg(exact_geometry_observers)");
    println!("cargo:rustc-check-cfg=cfg(exact_mac_markdown)");
    println!("cargo:rustc-check-cfg=cfg(exact_sdui)");
    println!("cargo:rustc-check-cfg=cfg(exact_back_fence_active)");
    let no_std = env::var_os("CARGO_CFG_EXACT_CORE_NO_STD").is_some();
    // The general AppKit engine accepts every plan. Release archives select their handlers.
    if !no_std
        && env::var_os("CARGO_CFG_EXACT_CORE_PRODUCT").is_none()
        && env::var_os("CARGO_CFG_EXACT_HOST_APPKIT").is_some()
        && env::var_os("CARGO_CFG_EXACT_NATIVE").is_some()
    {
        println!("cargo:rustc-cfg=exact_mac_selection");
    }
    let explicit = env::var_os("CARGO_CFG_EXACT_BACK_FENCE").is_some()
        || env::var_os("CARGO_CFG_EXACT_DIALOGS").is_some();
    if !no_std && explicit {
        println!("cargo:rustc-cfg=exact_back_fence_active");
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    fs::write(output.join("sides_visit.rs"), sides_visit()).unwrap();
}

fn sides_visit() -> String {
    let catalogue = "../../scene/tables/scene.json";
    println!("cargo:rerun-if-changed={catalogue}");
    let table: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(catalogue).unwrap()).unwrap();
    let (mut fields, mut visits) = (String::new(), String::new());
    for t in table["tables"].as_array().unwrap() {
        let (Some(rows), Some(name)) = (t["rows"].as_str(), t["name"].as_str()) else {
            continue;
        };
        if rows == "nodes" {
            continue;
        }
        let cfg = if t["sparse_extension"] == true {
            match t["feature"].as_str() {
                None => "#[cfg(not(any(target_os = \"ios\", exact_no_scene_colours)))] ".into(),
                Some("sdui") => {
                    "#[cfg(all(not(any(target_os = \"ios\", exact_no_scene_colours)), any(not(target_os = \"android\"), exact_sdui)))] ".into()
                }
                Some(other) => panic!("map the sparse scene feature {other} to its selection"),
            }
        } else {
            match t["feature"].as_str() {
                None => String::new(),
                Some("images") => "#[cfg(exact_canvas_images)] ".into(),
                Some("native") => "#[cfg(exact_native)] ".into(),
                Some("admission") => "#[cfg(exact_scene_admission)] ".into(),
                Some("vectors") => "#[cfg(exact_vectors)] ".into(),
                Some("sdui") => "#[cfg(any(not(target_os = \"android\"), exact_sdui))] ".into(),
                Some("tier2_text") => "#[cfg(exact_tier2_text)] ".into(),
                Some("audio") => "#[cfg(exact_audio)] ".into(),
                Some(other) => panic!("map the scene feature {other} to its selection"),
            }
        };
        fields += &format!("{cfg}{rows},\n");
        visits += &format!("{cfg}add::<exact_scene::{name}>(scene, identities, {rows});\n");
    }
    let destructure = format!("let exact_scene::Sides {{\n{fields}}} = sides;\n");
    format!("{{\n{destructure}{visits}}}\n")
}
