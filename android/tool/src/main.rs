use exact_android_tool::{
    build, build_game, generate_world_table, parse_verify_hybrid_args, preflight,
    stage_android_native_views, verify_hybrid_apk, Baker, Product, Result,
};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "use exact-android-tool preflight, exact-android-tool build <hello|reference> <build-directory>, exact-android-tool game <build-directory>, exact-android-tool gen-world-table <app-dir> <out-dir>, exact-android-tool gen-launch-exls <plan-file> <out-file>, exact-android-tool bake-vectors <plan-file> <out-file>, exact-android-tool stage-native-views <plan-file> <app-dir> <out-dir>, or exact-android-tool verify-hybrid <apk> [--app-dir <dir>] [--package <pkg>] [--expect-world <name> | --no-world] [--expect-native-views | --no-native-views] [--unstripped-android <so>] [--unstripped-surface <so>] [--allow-cleartext] [--expect-dynamic-colours]";

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [command] if command == "preflight" => {
            preflight()?;
            println!("Android preflight passed");
        }
        [command, directory] if command == "game" => {
            let sizes = build_game(Path::new(directory))?;
            println!(
                "{} {sizes:?}",
                Path::new(directory).join("game.apk").display()
            );
        }
        [command, product, directory] if command == "build" => {
            let product = match product.to_str() {
                Some("hello") => Product::Hello,
                Some("reference") => Product::Reference,
                _ => return Err(format!("unsupported Android product {product:?}; {USAGE}")),
            };
            let directory = Path::new(directory);
            let sizes = build(product, directory, &[])?;
            println!("{} {sizes:?}", directory.join(product.apk_name()).display());
        }
        [command, app_dir, out_dir] if command == "gen-world-table" => {
            // The generator resolves the checkout only after it finds a world.
            let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            match generate_world_table(&workspace, Path::new(app_dir), Path::new(out_dir))? {
                Some(gen) => {
                    let mode = match gen.baker {
                        Baker::Shaders => "shaders",
                        Baker::Assets => "assets",
                        Baker::Standalone => "standalone",
                    };
                    println!("world_baker={mode}");
                    println!(
                        "world_manifest={}",
                        gen.package_dir.join("Cargo.toml").display()
                    );
                    println!("world_package={}", gen.spec.package);
                    println!("world_stem={}", gen.spec.stem);
                    println!("manifest={}", gen.manifest.display());
                }
                None => {
                    println!("world_none=1");
                }
            }
        }
        [command, plan_file, out_file] if command == "gen-launch-exls" => {
            let plan = std::fs::read(plan_file)
                .map_err(|e| format!("read plan {}: {e}", Path::new(plan_file).display()))?;
            if let Some(exls) = exact_loader::exls::encode_for_plan(&plan) {
                std::fs::write(out_file, &exls)
                    .map_err(|e| format!("write exls {}: {e}", Path::new(out_file).display()))?;
                println!("exls_bytes={}", exls.len());
            } else {
                println!("exls_none=1");
            }
        }
        [command, plan_file, out_file] if command == "bake-vectors" => {
            let bytes = std::fs::read(plan_file)
                .map_err(|e| format!("read plan {}: {e}", Path::new(plan_file).display()))?;
            let plan = exact_plan::Plan::decode(&bytes)
                .map_err(|e| format!("decode plan {}: {e}", Path::new(plan_file).display()))?;
            let baked = exact_vector::bake_android(&plan)
                .map_err(|e| format!("bake vectors {}: {e}", Path::new(plan_file).display()))?;
            std::fs::write(out_file, &baked)
                .map_err(|e| format!("write vectors {}: {e}", Path::new(out_file).display()))?;
            println!("vectors_bytes={}", baked.len());
        }
        [command, plan_file, app_dir, out_dir] if command == "stage-native-views" => {
            let bytes = std::fs::read(plan_file)
                .map_err(|e| format!("read plan {}: {e}", Path::new(plan_file).display()))?;
            let plan = exact_plan::Plan::decode(&bytes)
                .map_err(|e| format!("decode plan {}: {e}", Path::new(plan_file).display()))?;
            let count = stage_android_native_views(&plan, Path::new(app_dir), Path::new(out_dir))?;
            println!("staged_native_views={count}");
        }
        [command, rest @ ..] if command == "verify-hybrid" => {
            let opts = parse_verify_hybrid_args(rest, USAGE)?;
            let sizes = verify_hybrid_apk(&opts)?;
            println!("{} {sizes:?}", opts.apk.display());
        }
        _ => return Err(format!("unsupported Android arguments {args:?}; {USAGE}")),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("exact-android-tool: {error}");
            ExitCode::FAILURE
        }
    }
}
