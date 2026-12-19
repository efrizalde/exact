//! Opt-in pre-scene `AppDelegate` background task host wiring (`LLP 1266.003`).
//!
//! Apps declaring `background_tasks` in `app.json` link `ExactBackgroundAdapter` +
//! `apple/background/BackgroundHost.swift` and get one typed `AppDelegate` launch hook
//! that attaches an app-owned `ExactBackgroundCoordinator`, registers every deduplicated
//! physical iOS `BGTaskScheduler` slot once before scenes connect, reconciles pending
//! slots, and dispatches wakes into the declared bundled JS handler. Plain apps emit
//! nothing and retain zero `BackgroundTasks` or `ExactBackgroundAdapter` symbols (`P9`).

use super::super::{clipboard, root, Result};
use super::{DeliveryHooks, SwiftHooks};
use exact_apple_stamp::plist::{background_tasks_from_manifest, BackgroundTaskSpec};
use exact_plan::TypeKind;
use std::collections::BTreeSet;
use std::fmt::Write;
use std::fs;
use std::path::Path;

impl SwiftHooks {
    pub(in crate::build) fn prepare_background(
        &mut self,
        bundle_id: &str,
        manifest: &contract::Manifest,
        plan: &exact_plan::Plan,
        ibex_bytes: Option<&[u8]>,
    ) -> Result<()> {
        self.background_tasks = prepare(
            bundle_id,
            manifest,
            plan,
            ibex_bytes,
            !matches!(self.delivery, DeliveryHooks::None),
        )?;
        Ok(())
    }
}

/// Validate `background_tasks` in `manifest` against `plan`, bundled bytecode (`ibex_bytes`),
/// and delivery state, returning the sorted logical task table.
pub(in crate::build) fn prepare(
    bundle_id: &str,
    manifest: &contract::Manifest,
    plan: &exact_plan::Plan,
    ibex_bytes: Option<&[u8]>,
    has_delivery: bool,
) -> Result<Vec<BackgroundTaskSpec>> {
    let tasks = background_tasks_from_manifest(bundle_id, manifest).map_err(|e| e.to_string())?;
    if tasks.is_empty() {
        return Ok(tasks);
    }
    if has_delivery {
        return Err(
            "background_tasks cannot be combined with over-the-air delivery; background handlers execute bundled bytecode only".into(),
        );
    }
    let Some(bytes) = ibex_bytes else {
        return Err(
            "background_tasks require bundled app bytecode (`app.ts` exporting each declared handler as a zero-argument Contract app source)".into(),
        );
    };
    let app_sources: BTreeSet<&str> = exact_core_plan::app_source_names(plan).collect();
    for task in &tasks {
        if !app_sources.contains(task.handler.as_str()) {
            return Err(format!(
                "background_tasks[{:?}] handler {:?} is not a declared Contract app source; declare a zero-argument app source returning unit, bool, or string",
                task.id, task.handler
            )
            .into());
        }
        let source = plan
            .sources
            .iter()
            .find(|s| plan.str(s.name) == task.handler)
            .expect("app_source_names yields only plan.sources entries");
        if source.params.len != 0 {
            return Err(format!(
                "background_tasks[{:?}] handler {:?} takes {} parameter(s); background handlers must take 0 parameters",
                task.id, task.handler, source.params.len
            )
            .into());
        }
        let kind = plan.type_(source.ty).kind;
        if !matches!(kind, TypeKind::Unit | TypeKind::Bool | TypeKind::String) {
            return Err(format!(
                "background_tasks[{:?}] handler {:?} returns {kind:?}; background handlers must return unit, bool, or string",
                task.id, task.handler
            )
            .into());
        }
    }
    let handler_names: BTreeSet<&str> = tasks.iter().map(|t| t.handler.as_str()).collect();
    let other_sources: Vec<String> = app_sources
        .iter()
        .filter(|name| !handler_names.contains(*name))
        .map(|name| (*name).to_owned())
        .collect();
    exact_js_ibex::IbexAppCarrier::verify_partition(plan, bytes, &other_sources).map_err(|e| {
        format!("background_tasks bundled `app.ibc` failed export verification: {e}")
    })?;
    Ok(tasks)
}

/// Compile and link `ExactBackgroundAdapter` (plus `ExactModules` when not already built by
/// clipboard) into `out` for an app declaring `background_tasks` (`LLP 1266.003`).
pub(in crate::build) fn attach(
    out: &Path,
    sdk: &str,
    triple: &str,
    swift_cache_root: &Path,
    has_exact_modules: bool,
    args: &mut Vec<String>,
    link: Option<&mut Vec<String>>,
) -> Result<()> {
    let generated = out.join("ExactBackgroundSync.swift");
    let schema = exact_module_schema::codegen::generate_swift6(
        &exact_pkg_background::schema(),
        "sync",
        "ExactModules",
    )
    .map_err(|e| e.to_string())?;
    fs::write(&generated, schema.content).map_err(|e| format!("{}: {e}", generated.display()))?;
    clipboard::attach_swift_adapter(
        out,
        sdk,
        triple,
        swift_cache_root,
        has_exact_modules,
        "ExactBackgroundAdapter",
        None,
        vec![
            generated,
            root().join("modules/packages/background/swift/ExactBackgroundStore.swift"),
            root().join("modules/packages/background/swift/ExactBackground.swift"),
        ],
        args,
        link,
    )
}

/// Emit an opt-in `AppDelegate` `didFinishLaunchingWithOptions` extension attaching the
/// app-owned `ExactBackgroundCoordinator`, registering every installed physical slot via
/// `BGTaskScheduler.shared.register`, and wiring bundled JS handler dispatch.
/// Emits nothing when `tasks` is empty (`P9`).
pub(super) fn emit_hooks(out: &mut String, tasks: &[BackgroundTaskSpec]) {
    if tasks.is_empty() {
        return;
    }
    let task_entries = tasks
        .iter()
        .map(|t| {
            format!(
                "(id: {:?}, handler: {:?}, slotIdentifier: {:?}, processing: {}, requiresNetwork: {}, requiresExternalPower: {})",
                t.id,
                t.handler,
                t.slot_identifier,
                t.processing,
                t.requires_network,
                t.requires_external_power
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let _ = write!(
        out,
        "import BackgroundTasks\n\
         import ExactBackgroundAdapter\n\
         let exactDeclaredBackgroundTasks: [(id: String, handler: String, slotIdentifier: String, processing: Bool, requiresNetwork: Bool, requiresExternalPower: Bool)] = [{task_entries}]\n\
         private func exactInvokeBundledBackgroundHandler(\n\
         \x20 _ handlerName: String\n\
         ) -> ExactBackgroundHandlerOutcome {{\n\
         \x20 guard let plan = try? loadBundledPlan(),\n\
         \x20   let ibcURL = Bundle.main.url(forResource: \"app\", withExtension: \"ibc\"),\n\
         \x20   let ibc = try? Data(contentsOf: ibcURL)\n\
         \x20 else {{ return .retry }}\n\
         \x20 let handle = plan.withUnsafeBytes {{ p in\n\
         \x20   ibc.withUnsafeBytes {{ b in\n\
         \x20     exact_ibex_carrier_create(\n\
         \x20       p.bindMemory(to: UInt8.self).baseAddress, p.count,\n\
         \x20       b.bindMemory(to: UInt8.self).baseAddress, b.count\n\
         \x20     )\n\
         \x20   }}\n\
         \x20 }}\n\
         \x20 guard let handle else {{ return .retry }}\n\
         \x20 defer {{ exact_ibex_carrier_free(handle) }}\n\
         \x20 let emptyArgs = Data([6, 0, 0, 0, 0])\n\
         \x20 var outPtr: UnsafePointer<UInt8>?\n\
         \x20 var outLen = 0\n\
         \x20 var nameCopy = handlerName\n\
         \x20 let ok = nameCopy.withUTF8 {{ src in\n\
         \x20   emptyArgs.withUnsafeBytes {{ argBuf in\n\
         \x20     exact_ibex_carrier_call(\n\
         \x20       handle, src.baseAddress, src.count,\n\
         \x20       argBuf.bindMemory(to: UInt8.self).baseAddress, argBuf.count,\n\
         \x20       &outPtr, &outLen\n\
         \x20     )\n\
         \x20   }}\n\
         \x20 }}\n\
         \x20 guard ok else {{\n\
         \x20   var errLen = 0\n\
         \x20   if let errPtr = exact_ibex_carrier_error(handle, &errLen), errLen > 0 {{\n\
         \x20     let msg = String(decoding: UnsafeBufferPointer(start: errPtr, count: errLen), as: UTF8.self)\n\
         \x20     NSLog(\"Exact background handler %@ failed: %@\", handlerName, msg)\n\
         \x20   }}\n\
         \x20   return .retry\n\
         \x20 }}\n\
         \x20 let reply = (outPtr != nil && outLen > 0) ? Data(bytes: outPtr!, count: outLen) : Data()\n\
         \x20 return exactDecodeBackgroundReply(reply)\n\
         }}\n\
         extension AppDelegate {{\n\
         \x20 func application(\n\
         \x20   _ application: UIApplication,\n\
         \x20   didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil\n\
         \x20 ) -> Bool {{\n\
         \x20   _ = exactStartBackgroundHost(\n\
         \x20     self,\n\
         \x20     tasks: exactDeclaredBackgroundTasks,\n\
         \x20     invokeHandler: {{ name, _ in exactInvokeBundledBackgroundHandler(name) }}\n\
         \x20   )\n\
         \x20   return true\n\
         \x20 }}\n\
         }}\n"
    );
}

#[cfg(test)]
#[path = "background_tests.rs"]
mod tests;
