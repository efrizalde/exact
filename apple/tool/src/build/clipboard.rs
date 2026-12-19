use super::*;

pub use exact_apple_stamp::clipboard_writer;

pub(crate) fn select(
    plan: &exact_plan::Plan,
    manifest: &serde_json::Value,
    standalone: bool,
) -> std::result::Result<bool, String> {
    let selected = exact_apple_stamp::clipboard_writer(plan, manifest)?;
    if selected && !standalone {
        return Err(
            "copyText requires a standalone UIKit product with the clipboard writer linked".into(),
        );
    }
    Ok(selected)
}

pub(super) fn link(
    prefix: &str,
    header: &mut String,
    registry: &mut String,
    sources: &mut Vec<PathBuf>,
) {
    register(prefix, header, registry);
    sources.push(root().join("apple/clipboard/ClipboardCommands.swift"));
}

pub fn register(prefix: &str, header: &mut String, registry: &mut String) {
    *header += &format!(
        "void {prefix}take_clipboard(void *, void *, void (*)(void *, const uint8_t *, size_t));\n"
    );
    *registry += &format!("let takeClipboardWrites = {prefix}take_clipboard\n");
}

/// Compile and link a Swift 6 adapter static archive (plus `ExactModules` when not already
/// built by another attached package) into `out`.
#[allow(clippy::too_many_arguments)]
pub(in crate::build) fn attach_swift_adapter(
    out: &Path,
    sdk: &str,
    triple: &str,
    swift_cache_root: &Path,
    has_exact_modules: bool,
    adapter_module: &str,
    extra_include: Option<&Path>,
    adapter_sources: Vec<PathBuf>,
    args: &mut Vec<String>,
    link: Option<&mut Vec<String>>,
) -> Result<()> {
    let flags = if link.is_some() {
        native_views::reuse::cache_flags(swift_cache_root)?
    } else {
        vec![]
    };
    let mut modules: Vec<(&str, Vec<PathBuf>)> = Vec::new();
    if !has_exact_modules {
        modules.push((
            "ExactModules",
            vec![root().join("modules/apple-runtime/ExactModules.swift")],
        ));
    }
    modules.push((adapter_module, adapter_sources));
    for (module, sources) in modules {
        let archive = out.join(format!("lib{module}.a"));
        let module_dir = if link.is_some() && module == adapter_module {
            native_views::reuse::sdk_directory(out, module, args)?
        } else {
            out.to_path_buf()
        };
        let module_path = module_dir.join(format!("{module}.swiftmodule"));
        let mut command = strings(&[
            "swiftc",
            "-parse-as-library",
            "-Osize",
            "-whole-module-optimization",
            "-swift-version",
            "6",
            "-module-name",
            module,
            "-sdk",
            sdk,
            "-target",
            triple,
        ]);
        if let Some(include) = extra_include {
            command.extend(strings(&["-I", &include.display().to_string()]));
        }
        command.extend(strings(&[
            "-I",
            &out.display().to_string(),
            "-emit-library",
            "-static",
            "-emit-module",
            "-emit-module-path",
            &module_path.display().to_string(),
        ]));
        command.extend_from_slice(&flags);
        if link.is_some() && module == "ExactModules" {
            command.extend([
                "-enable-library-evolution".into(),
                "-emit-module-interface-path".into(),
                out.join("ExactModules.swiftinterface")
                    .display()
                    .to_string(),
            ]);
        }
        command.extend(sources.iter().map(|s| s.display().to_string()));
        command.extend(["-o".into(), archive.display().to_string()]);
        run_swift(&command, swift_cache_root)?;
    }
    if let Some(include) = extra_include {
        args.extend(strings(&["-I", &include.display().to_string()]));
    }
    let linker = link.unwrap_or(args);
    linker.extend(strings(&[
        "-L",
        &out.display().to_string(),
        &format!("-l{adapter_module}"),
    ]));
    if !has_exact_modules {
        linker.push("-lExactModules".into());
    }
    Ok(())
}

pub fn attach(
    out: &Path,
    sdk: &str,
    triple: &str,
    swift_cache_root: &Path,
    args: &mut Vec<String>,
    link: Option<&mut Vec<String>>,
) -> Result<()> {
    let package = root().join("modules/packages/clipboard/swift");
    let include = package.join("include");
    let generated = out.join("ExactClipboardCore.swift");
    let schema = exact_module_schema::codegen::generate_swift6(
        &exact_pkg_clipboard::schema(),
        "core",
        "ExactModules",
    )
    .map_err(|e| e.to_string())?;
    fs::write(&generated, schema.content).map_err(|e| format!("{}: {e}", generated.display()))?;
    attach_swift_adapter(
        out,
        sdk,
        triple,
        swift_cache_root,
        false,
        "ExactClipboardAdapter",
        Some(&include),
        vec![generated, package.join("ExactClipboard.swift")],
        args,
        link,
    )
}
