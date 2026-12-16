//! Ordinary app calls are owned by one per-session worker (LLP 1252).
use crate::MacosAppConfig;
use exact_js_ts_build::calls;
pub use exact_js_ts_build::calls::watch_inputs;
use exact_plan::Plan;
use std::{fs, path::Path};

fn module_name(dir: &Path) -> Result<Option<String>, String> {
    let path = dir.join("app.json");
    if !path.is_file() {
        return Ok(None);
    }
    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    Ok(json
        .pointer("/rust/module/package")
        .and_then(|v| v.as_str())
        .map(str::to_owned))
}

pub(super) fn store_package(
    dir: &Path,
    use_pack: bool,
) -> Result<Option<exact_apple_tool::build::mac_store::Package>, String> {
    let Some(package) = module_name(dir)? else {
        return Ok(None);
    };
    if use_pack {
        return Err("Build this app locally without a host pack. The pack does not track the store's Cargo dependencies.".into());
    }
    Ok(Some(exact_apple_tool::build::mac_store::Package::resolve(
        dir, &package,
    )?))
}

/// Resolve the providers for this plan and compile any TypeScript provider to Ibex bytecode.
/// Admission and the native build check the same source graph and Contract signatures.
pub fn compile(
    plan: &Plan,
    dir: &Path,
    config: &MacosAppConfig,
    origin: bool,
    release: bool,
) -> Result<Option<Vec<u8>>, String> {
    let has_ts = dir.join("app.ts").is_file();
    if origin && exact_apple_tool::build::native_views::local::has_calls(plan) {
        return Err("macOS Origin collections cannot run app-owned Swift calls yet".into());
    }
    if origin && (has_ts || config.store) {
        return Err("macOS Origin collections cannot run an app.ts or store.rs worker. Use an ordinary plan for app calls.".into());
    }
    let mut sources = exact_core_plan::app_sources(plan);
    if config.store {
        if sources.is_empty() || !dir.join("store.rs").is_file() {
            return Err("host.macos.store requires store.rs and a declared app source.".into());
        }
        if config.store_sources.is_empty() {
            return if has_ts {
                Err("List the calls handled by store.rs in host.macos.storeSources when app.ts is present.".into())
            } else {
                Ok(None)
            };
        }
        sources = calls::partition(sources, &config.store_sources)
            .map_err(|e| format!("host.macos.storeSources {e}"))?;
    }
    if !has_ts {
        if sources.is_empty() {
            return Ok(None);
        }
        if let Some(package) = module_name(dir)? {
            return Err(format!("Use host.macos.store with store.rs to call {package} on the Mac, or supply app.ts."));
        }
        return Err(format!(
            "Missing app.ts for {}. Provide an exported function for each app source.",
            sources.join(", ")
        ));
    }
    let declarations = contract::typescript_exporting(plan, None, &config.store_sources)?;
    let bytes = calls::compile(dir, &declarations, &sources, release)?;
    Ok((!sources.is_empty()).then_some(bytes))
}

pub(crate) fn emit(
    selected: &crate::select::SelectedPlan,
    header: &mut String,
    swift: &mut String,
) {
    let discard = selected
        .archive_plan
        .mac_store_sources
        .iter()
        .any(|name| name == "discardDraft");
    if selected.worker_engine {
        header.push_str("bool exact_worker_settled(void *, bool);\n");
        swift.push_str(
            r#"@MainActor func macEditsSettled(_ host: SessionView, includingModules: Bool = true) -> Bool {
  guard let session = host.session else { return false }
  return exact_worker_settled(session, includingModules)
}
"#,
        );
    } else {
        swift.push_str(
            "@inline(__always) func macEditsSettled(_ host: SessionView) -> Bool { true }\n",
        );
    }
    let store = selected.archive_plan.mac_store.is_some();
    swift.push_str(&format!("let macOpensStore = {store}\n"));
    let calls = selected.archive_plan.ibex_carrier || store;
    if calls {
        header.push_str("bool exact_mac_calls_idle(void *);\n");
        swift.push_str(
            r#"@MainActor func macLocalTurnsSettled(_ host: SessionView) -> Bool {
  guard let worker = host.callsStorage as? MacCalls else { return false }
  return macEditsSettled(host) && exact_mac_calls_idle(worker.raw)
}
"#,
        );
    } else {
        swift.push_str(
            "@MainActor @inline(__always) func macLocalTurnsSettled(_ host: SessionView) -> Bool { macEditsSettled(host) }\n",
        );
    }
    if discard {
        header.push_str("void exact_mac_calls_discard(void *, void *, void (*)(void *, bool), void (*)(void *));\n");
        swift.push_str(r#"private final class MacDiscardReply: @unchecked Sendable {
  let completion: @MainActor (Bool) -> Void
  var ok = false
  init(_ completion: @escaping @MainActor (Bool) -> Void) { self.completion = completion }
  deinit {
    // Release is guaranteed even on worker shutdown. A missing answer is a failure.
    DispatchQueue.main.async { [completion, ok] in completion(ok) }
  }
}
@MainActor func macDraftReady(_ host: SessionView) -> Bool {
  guard let worker = host.callsStorage as? MacCalls else { return false }
  return !worker.reviewing && !macWorkspaceComposing(host) && macLocalTurnsSettled(host)
}
@MainActor func pauseMacDraft(_ host: SessionView, _ paused: Bool) {
  (host.callsStorage as? MacCalls)?.reviewing = paused
  if !paused { host.take() }
}
@MainActor func discardMacDraft(_ host: SessionView, _ completion: @escaping @MainActor (Bool) -> Void) {
  guard let worker = host.callsStorage as? MacCalls else { completion(false); return }
  let reply = MacDiscardReply(completion)
  exact_mac_calls_discard(worker.raw, Unmanaged.passRetained(reply).toOpaque(),
    { context, failed in
      if let context { Unmanaged<MacDiscardReply>.fromOpaque(context).takeUnretainedValue().ok = !failed }
    },
    { context in
      if let context { Unmanaged<MacDiscardReply>.fromOpaque(context).release() }
    })
}
"#);
    } else {
        if selected.workspace {
            swift.push_str("@MainActor func macDraftReady(_ host: SessionView) -> Bool { macEditsSettled(host) && !macWorkspaceComposing(host) }\n");
        }
        swift.push_str(r#"@inline(__always) func pauseMacDraft(_ host: SessionView, _ paused: Bool) {}
@MainActor func discardMacDraft(_ host: SessionView, _ completion: @escaping @MainActor (Bool) -> Void) { completion(true) }
"#);
    }
    if !calls {
        swift.push_str("@inline(__always) func startMacCalls(_ host: SessionView, _ plan: Data) -> Bool { true }\n");
        swift.push_str(if selected.archive_plan.app_modules {
            "@MainActor func pumpMacCalls(_ host: SessionView) { host.pumpAppModules() }\n"
        } else {
            "@inline(__always) func pumpMacCalls(_ host: SessionView) {}\n"
        });
        return;
    }
    header.push_str(
        "void *exact_mac_calls_start(const uint8_t *, size_t, const uint8_t *, size_t, const char *, void *, void (*)(void *, bool), void (*)(void *));\n\
         void exact_mac_calls_close(void *);\n",
    );
    let pump = if selected.worker_engine {
        "exact_worker_mac_calls_pump"
    } else {
        "exact_mac_calls_pump"
    };
    header.push_str(&format!("bool {pump}(void *, void *);\n"));
    swift.push_str(&format!("let pumpMacSessionCalls = {pump}\n"));
    swift.push_str(
        r#"func startMacCalls(_ host: SessionView, _ plan: Data) -> Bool {
  if host.callsStorage is MacCalls { return true }
"#,
    );
    if selected.archive_plan.ibex_carrier {
        swift.push_str(
            r#"  guard let bytes = (NSApp.delegate as? ExactMacAppDelegate)?.macDeliveryIbc else {
    host.presentRefusal("Missing app.ibc. Rebuild the app with app.ts.")
    return false
  }
"#,
        );
    } else {
        swift.push_str("  let bytes = Data()\n");
    }
    if store {
        swift.push_str(
            r#"  guard let id = Bundle.main.bundleIdentifier,
    let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
  else { host.presentRefusal("Cannot locate the app's Application Support folder."); return false }
  let library = base.appendingPathComponent(id).appendingPathComponent("library").path
"#,
        );
    } else {
        swift.push_str("  let library: String? = nil\n");
    }
    swift.push_str(
        r#"  return MacCalls.start(host, plan: plan, bytes: bytes, library: library)
}
"#,
    );
    if selected.archive_plan.app_modules {
        swift.push_str(
            r#"@MainActor func pumpMacCalls(_ host: SessionView) {
  for _ in 0..<2 {
    host.pumpAppModules()
    (host.callsStorage as? MacCalls)?.pump(host)
  }
}
"#,
        );
    } else {
        swift.push_str("func pumpMacCalls(_ host: SessionView) { (host.callsStorage as? MacCalls)?.pump(host) }\n");
    }
}
