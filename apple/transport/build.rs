use super::*;
pub fn select(
    plan: &exact_plan::Plan,
    out: &Path,
    sdk: &str,
    triple: &str,
    development: bool,
    selected: Option<&str>,
    force: bool,
    sources: &mut Vec<PathBuf>,
) -> Result<()> {
    if !force && plan.fetches.is_empty() {
        return Ok(());
    }
    sources.extend([
        archive_with(out, sdk, triple, development, selected)?,
        root().join("apple/transport/TransportHost.swift"),
    ]);
    Ok(())
}
pub fn archive(out: &Path, sdk: &str, triple: &str, development: bool) -> Result<PathBuf> {
    archive_with(out, sdk, triple, development, None)
}
/// Bind session calls and request accessors to the same engine owner.
/// A worker request carries a ticket in place of the loader exchange.
pub fn carrier_bindings(prefix: &str) -> (String, String) {
    let mut declarations = format!(
            "void {prefix}carrier_poll(void *, void *, void (*)(void *, void *), void (*)(void *, uint64_t));\n\
             const uint8_t *{prefix}carrier_deliver(void *, const void *, void *, size_t *);\n\
             bool {prefix}carrier_open_kept(void *, const uint8_t *, size_t, const uint8_t *, size_t);\n\
             const uint8_t *{prefix}carrier_take_kept(void *, size_t *);\n"
        );
    if prefix == "exact_worker_" {
        declarations.push_str(
                "void exact_worker_carrier_release(void *);\n\
                 uint64_t exact_worker_carrier_ticket(const void *);\n\
                 const uint8_t *exact_worker_carrier_url(const void *, size_t *);\n\
                 const uint8_t *exact_worker_carrier_method(const void *, size_t *);\n\
                 const uint8_t *exact_worker_carrier_request_body(const void *, size_t *);\n\
                 size_t exact_worker_carrier_header_count(const void *);\n\
                 const uint8_t *exact_worker_carrier_header_name(const void *, size_t, size_t *);\n\
                 const uint8_t *exact_worker_carrier_header_value(const void *, size_t, size_t *);\n\
                 const uint8_t *exact_worker_carrier_request_debug(const void *, size_t *);\n",
            );
    }
    let mut body = format!(
        "let exact_carrier_poll = {prefix}carrier_poll\n\
             let exact_carrier_deliver = {prefix}carrier_deliver\n\
             let exact_carrier_open_kept = {prefix}carrier_open_kept\n\
             let exact_carrier_take_kept = {prefix}carrier_take_kept\n"
    );
    if prefix == "exact_worker_" {
        body.push_str(
            "let exact_carrier_release = exact_worker_carrier_release\n\
                 let exact_carrier_ticket = exact_worker_carrier_ticket\n\
                 let exact_carrier_url = exact_worker_carrier_url\n\
                 let exact_carrier_method = exact_worker_carrier_method\n\
                 let exact_carrier_request_body = exact_worker_carrier_request_body\n\
                 let exact_carrier_header_count = exact_worker_carrier_header_count\n\
                 let exact_carrier_header_name = exact_worker_carrier_header_name\n\
                 let exact_carrier_header_value = exact_worker_carrier_header_value\n\
                 let exact_carrier_request_debug = exact_worker_carrier_request_debug\n",
        );
    }
    (declarations, body)
}
fn archive_with(
    out: &Path,
    sdk: &str,
    triple: &str,
    development: bool,
    selected: Option<&str>,
) -> Result<PathBuf> {
    let source = root().join("apple/transport/Carrier.swift");
    let header = source.with_extension("h");
    let bindings = selected.map(carrier_bindings);
    let header = if let Some((declarations, _)) = &bindings {
        let out_header = out.join("Carrier.h");
        let contents = fs::read_to_string(header).map_err(|e| e.to_string())?;
        let contents = contents + declarations;
        // Swift records the bridging header's timestamp in the imported module.
        if fs::read(&out_header).as_deref().ok() != Some(contents.as_bytes()) {
            fs::write(&out_header, contents).map_err(|e| e.to_string())?;
        }
        out_header
    } else {
        fs::copy(&header, out.join("Carrier.h")).map_err(|e| e.to_string())?;
        header
    };
    let archive = out.join("libExactTransport.a");
    let mut args = strings(&[
        "swiftc",
        "-Osize",
        "-whole-module-optimization",
        "-swift-version",
        "5",
        "-parse-as-library",
        "-emit-library",
        "-static",
        "-emit-module",
        "-module-name",
        "ExactTransport",
        "-sdk",
        sdk,
        "-target",
        triple,
        "-import-objc-header",
    ]);
    args.push(header.display().to_string());
    args.extend(strings(&[
        "-I",
        out.to_str().unwrap(),
        "-I",
        root().join("apple/include").to_str().unwrap(),
    ]));
    source_paths(&mut args, out, sdk);
    if development {
        args.extend(strings(&["-D", "DEVELOPMENT"]));
    }
    if let Some((_, body)) = bindings {
        let aliases = out.join("CarrierSelection.swift");
        fs::write(&aliases, body).map_err(|e| e.to_string())?;
        args.push(aliases.display().to_string());
    }
    args.extend([
        source.display().to_string(),
        "-emit-module-path".into(),
        out.join("ExactTransport.swiftmodule").display().to_string(),
        "-o".into(),
        archive.display().to_string(),
    ]);
    run_swift(&args, out)?;
    Ok(archive)
}
pub fn byte_specimens(options: Options) -> Result<(Product, Product, Product, Product)> {
    Ok((
        app_product(options, "hello", false, false)?,
        app_product(options, "hello", true, true)?,
        app_product(options, "notes", false, false)?,
        app_product(options, "notes", true, false)?,
    ))
}
