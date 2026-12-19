#[cfg(any(unix, test))]
fn rust_archive_args(target: &str, catalogue: &str, package: &str) -> Vec<String> {
    rust_archive_in(target, &format!("target/skelios/{catalogue}"), package)
}

fn rust_archive_in(target: &str, directory: &str, package: &str) -> Vec<String> {
    strings(&[
        "rustc",
        "--locked",
        "-p",
        package,
        "--release",
        "--lib",
        "--target",
        target,
        "--crate-type",
        "staticlib",
        "--target-dir",
        directory,
        "--config",
        catalogue::RELEASE_CONFIG,
    ])
}

fn catalogue_flags(flags: &mut Vec<&str>, catalogue: &str, images: bool) {
    let base_catalogue = catalogue.strip_suffix("-images").unwrap_or(catalogue);
    let is_vectors = base_catalogue.starts_with("rust-vectors");
    if is_vectors {
        flags.extend(["--cfg", "exact_vectors"]);
    }
    match base_catalogue {
        "rust-admission" | "rust-vectors-admission" => flags.extend([
            "--cfg",
            "exact_typography",
            "--cfg",
            "exact_native",
            "--cfg",
            "exact_scene_admission",
        ]),
        "rust-native" | "rust-vectors-native" => {
            flags.extend(["--cfg", "exact_typography", "--cfg", "exact_native"])
        }
        "rust-typography" | "rust-vectors-typography" => {
            flags.extend(["--cfg", "exact_typography"])
        }
        _ if images => flags.extend(["--cfg", "exact_typography"]),
        _ => {}
    }
    if images {
        flags.extend(["--cfg", "exact_canvas_images"]);
        if is_vectors {
            flags.extend(["--cfg", "exact_vector_images"]);
        }
    }
}

fn push_rustflags(args: &mut Vec<String>, flags: &[&str]) {
    if !flags.is_empty() {
        args.push("--config".into());
        args.push(format!("build.rustflags=['{}']", flags.join("','")));
    }
}

#[cfg(test)]
#[test]
fn both_sdk_catalogues_declare_fifty_archives() {
    assert_eq!(archive_recipes(true).len(), 50, "simulator");
    assert_eq!(archive_recipes(false).len(), 50, "device");
}

#[cfg(any(unix, test))]
fn archive_recipes(simulator: bool) -> Vec<Vec<String>> {
    let mut recipes = vectors::archive_recipes(simulator);
    let target = catalogue::target(simulator);
    for catalogue in ["rust-native", "rust-admission", "rust-typography", "rust"] {
        for package in [
            "transport",
            "session",
            "images",
            "inputs",
            "image-reports",
            "shown",
            "images-shown",
        ] {
            if catalogue == "rust-typography" && matches!(package, "transport" | "inputs") {
                continue;
            }
            let mut args = rust_archive_args(target, catalogue, &format!("exact-apple-{package}"));
            let mut flags = Vec::new();
            catalogue_flags(&mut flags, catalogue, false);
            if catalogue == "rust" && package == "session" {
                flags.extend([
                    "--cfg",
                    "exact_core_product",
                    "--cfg",
                    "exact_core_no_std",
                    "--cfg",
                    "exact_text_root",
                ]);
            }
            push_rustflags(&mut args, &flags);
            recipes.push(args);
        }
    }
    recipes
}
