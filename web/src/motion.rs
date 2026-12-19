//! Pay-for-use composable gesture, `motion.wasm`, and drag-to-reorder admission (`LLP 1241` D4, `LLP 1215.001`–`1215.004`).
//! Emits zero bytes and zero files on plans that declare no gestures, gesture events, or reorder props.
use crate::plan::Plan;
use exact_kernel_style::PropId;
use exact_plan::{BindingKind, EventKind};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Default)]
pub(crate) struct Motion {
    pub(crate) enabled: bool,
    wasm: bool,
    reorder: bool,
    photo_geometry: bool,
}

impl Motion {
    pub(crate) fn detect(plan: &exact_plan::Plan) -> Self {
        let handles = |event| plan.handlers.iter().any(|h| h.event == event);
        let has_event = plan.handlers.iter().any(|h| is_motion_event(h.event));
        let has_prop = plan.bindings.iter().any(|b| {
            b.kind == BindingKind::Prop
                && (matches!(b.id, x if x == PropId::ReorderFor as u16 || x == PropId::ReorderGroup as u16)
                    || crate::events::dataset_mentions(plan, &b, "exact-gesture"))
        });
        let wasm = has_event || has_prop;
        Self {
            enabled: wasm || handles(EventKind::Pan) || handles(EventKind::Panrelease),
            wasm,
            reorder: handles(EventKind::Reorderdrop),
            photo_geometry: handles(EventKind::Transformgeometry),
        }
    }

    pub(crate) fn init(
        app: &Path,
        plan: &mut Plan,
        census: &mut crate::census::Census,
        assets: &mut BTreeMap<String, Vec<u8>>,
        inputs: &mut BTreeMap<String, Vec<u8>>,
    ) -> Result<(), String> {
        plan.facts.motion = Self::detect(plan);
        let motion = &plan.facts.motion;
        census.motion = motion.clone();
        if !motion.wasm {
            return Ok(());
        }
        use sha2::Digest;
        let wasm = locate_motion_wasm(app, motion)?;
        inputs.insert("\0motion.wasm".into(), sha2::Sha256::digest(&wasm).to_vec());
        let module = crate::routes::select_template(
            include_str!("motion-runtime.js"),
            "photo",
            motion.photo_geometry,
        );
        let module = crate::routes::select_template(&module, "order", motion.reorder);
        assets.insert("exact-motion.mjs".into(), module.into_bytes());
        assets.insert("motion.wasm".into(), wasm);
        Ok(())
    }

    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }
}

pub(crate) fn is_motion_event(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Detentrelease
            | EventKind::Swiperight
            | EventKind::Swipeleft
            | EventKind::Transformrelease
            | EventKind::Transformgeometry
            | EventKind::Dblclick
            | EventKind::Longpress
            | EventKind::Reorderdrop
    )
}

pub(crate) const WASM_FIX: &str = "Pin a release that includes the web-motion part, or set EXACT_WEB_MOTION_WASM to a compatible prebuilt exact_web_motion.wasm. In a checkout, install the wasm32-unknown-unknown Rust target and rebuild.";

fn read_module(path: &Path, motion: &Motion) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("Cannot read motion.wasm from {}: {error}", path.display()))?;
    wasmparser::Validator::new()
        .validate_all(&bytes)
        .map_err(|error| format!("Invalid motion.wasm at {}: {error}", path.display()))?;
    use wasmparser::{ExternalKind, Parser, Payload};
    let mut required = BTreeMap::from([
        ("memory", ExternalKind::Memory),
        ("m_in", ExternalKind::Func),
        ("m_out", ExternalKind::Func),
        ("m_lower", ExternalKind::Func),
        ("m_gp_register_dsl", ExternalKind::Func),
        ("m_gp_pointer", ExternalKind::Func),
    ]);
    if motion.reorder {
        for name in [
            "m_order_reset",
            "m_order_list",
            "m_order_row",
            "m_order_sample",
            "m_order_scroll",
        ] {
            required.insert(name, ExternalKind::Func);
        }
    }
    if motion.photo_geometry {
        required.insert("m_gp_register_photo_drag", ExternalKind::Func);
        required.insert("m_gp_cancel_pointer", ExternalKind::Func);
    }
    for section in Parser::new(0).parse_all(&bytes) {
        if let Payload::ExportSection(exports) = section.map_err(|error| error.to_string())? {
            for export in exports {
                let export = export.map_err(|error| error.to_string())?;
                if required.get(export.name) == Some(&export.kind) {
                    required.remove(export.name);
                }
            }
        }
    }
    if let Some((name, _)) = required.first_key_value() {
        return Err(format!(
            "{} is missing the motion runtime export {name}",
            path.display()
        ));
    }
    Ok(bytes)
}

// Cargo can treat an older checkout as fresh in a shared target. The exports
// alone do not identify the recognizer code linked into a module.
fn motion_build(root: &Path, target: &Path) -> std::io::Result<(PathBuf, Command)> {
    let mut files = BTreeMap::new();
    let mut paths =
        Vec::from(["Cargo.lock", "Cargo.toml", "rust-toolchain.toml"].map(PathBuf::from));
    for package in ["web/motion", "motion", "color", "num"] {
        paths.extend(["src", "Cargo.toml"].map(|p| Path::new(package).join(p)));
    }
    while let Some(path) = paths.pop() {
        let input = root.join(&path);
        let ty = input.symlink_metadata()?.file_type();
        if ty.is_dir() {
            for entry in std::fs::read_dir(input)? {
                paths.push(path.join(entry?.file_name()));
            }
        } else if ty.is_file() {
            files.insert(path.to_string_lossy().into_owned(), std::fs::read(input)?);
        } else {
            return Err(std::io::Error::other("unexpected motion source type"));
        }
    }
    let digest = crate::witness::canonical_artifact_digest(&files);
    let target = target.join("web-motion").join(digest);
    let mut cargo = Command::new("cargo");
    cargo
        .current_dir(root)
        .args(["rustc", "--locked", "--offline", "--release"])
        .args(["--target", "wasm32-unknown-unknown"])
        .args(["-p", "exact-web-motion", "--lib", "--crate-type", "cdylib"])
        // Cargo can store dependency fingerprints separately from final artifacts.
        .env("CARGO_TARGET_DIR", &target)
        .env("CARGO_BUILD_BUILD_DIR", &target);
    Ok((target, cargo))
}

fn locate_motion_wasm(_app: &Path, motion: &Motion) -> Result<Vec<u8>, String> {
    if let Some(path) = std::env::var_os("EXACT_WEB_MOTION_WASM") {
        return read_module(Path::new(&path), motion);
    }
    #[cfg(feature = "packed-toolchain")]
    if let Some(root) = std::env::var_os("EXACT_TOOLCHAIN_ROOT") {
        use exact_toolchain::{component_entry, install_core_parts, manifest, Component, Use};
        let root = Path::new(&root);
        let core = manifest(root).map_err(|error| error.to_string())?;
        let parts = install_core_parts(root, &core, Use::WebMotion, _app)
            .map_err(|error| error.to_string())?;
        let file = parts["web-motion"]
            .directory
            .join(component_entry(Component::WebMotion, "any"));
        return read_module(&file, motion);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("web crate has a workspace");
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    let target = std::path::absolute(target)
        .map_err(|error| format!("Cannot locate the motion.wasm target directory: {error}"))?;
    let wasm = "wasm32-unknown-unknown/release/exact_web_motion.wasm";
    if !root.join("web/motion/Cargo.toml").is_file() {
        return read_module(&target.join(wasm), motion);
    }
    let (target, mut cargo) =
        motion_build(root, &target).map_err(|e| format!("Cannot read motion sources: {e}"))?;
    let module = target.join(wasm);
    if let Ok(bytes) = read_module(&module, motion) {
        return Ok(bytes);
    }
    let build = cargo
        .output()
        .map_err(|error| format!("Cannot build the required motion.wasm: {error}"))?;
    if !build.status.success() {
        return Err(format!(
            "Cannot build the required motion.wasm: {}",
            String::from_utf8_lossy(&build.stderr).trim()
        ));
    }
    read_module(&module, motion)
}

/// Runtime helper guarding dynamic motion CSS values against declaration/URL/escape injection
/// (`LLP 1191` D2.4, `LLP 1241` D4).
pub(crate) const DYNAMIC_STYLE_HELPER_JS: &str = "function $mcss(p,v,u){if(v==null||v==='')return '';const s=u&&typeof v==='number'?v+u:String(v);if(s.length>256||/[\\\\;{}<>]|[\\x00-\\x1f\\x7f]|url\\s*\\(|image-set\\s*\\(|@import|expression\\s*\\(|javascript:|data:|\\/\\*/i.test(s))return '';return p+':'+s+';';}";

/// Load the program engine only for documents that run a gesture program.
pub(crate) fn runtime(plan: &Plan) -> String {
    if !plan.facts.motion.wasm {
        return String::new();
    }
    if plan.facts.motion.photo_geometry {
        plan.facts
            .part_rules
            .borrow_mut()
            .insert(":where([data-transformdragfor]){touch-action:none}".into());
    }
    "let $motion,$motionClosed=false;function retireMotion(){$motionClosed=true;$motion?.close();$motion=null;r.removeEventListener('exact-retire',retireMotion);removeEventListener('pagehide',motionHide);}function motionHide(e){if(!e.persisted)retireMotion();}\
    r.addEventListener('exact-retire',retireMotion);addEventListener('pagehide',motionHide);\
    import('/exact-motion.mjs').then(m=>m.mountMotion(r)).then(h=>{if($motionClosed||hidden||!r.isConnected)h.close();else $motion=h;}).catch(e=>{if(!$motionClosed)console.error('Exact motion startup failed',e);});"
        .into()
}

pub(crate) fn dynamic_style(
    plan: &Plan,
    id: exact_plan::BindingsId,
    b: &exact_plan::BindingsRow,
    scope: &crate::expr::Scope,
    shaped: bool,
    census: &mut crate::census::Census,
    site: &str,
) -> Result<Option<String>, String> {
    use exact_kernel_style::StyleId;
    let (prop, unit) = match StyleId::from_bit(b.id.into()) {
        Some(StyleId::Translate) => ("translate", ""),
        Some(StyleId::TranslatePercent | StyleId::TranslateZ) => {
            return Ok(Some("''".into()));
        }
        Some(StyleId::Rotate) => ("rotate", "deg"),
        Some(StyleId::Scale) => ("scale", ""),
        Some(StyleId::Opacity) => ("opacity", ""),
        Some(StyleId::Height) => ("height", "px"),
        _ => return Ok(None),
    };
    let value = census.expression(plan, b.expr, scope, site);
    let expr = if unit.is_empty() {
        format!("$mcss('{prop}',{value})")
    } else {
        format!("$mcss('{prop}',{value},'{unit}')")
    };
    let expr = if shaped {
        expr
    } else {
        crate::bindings::value(plan, b.expr, scope, id, expr, census)?
    };
    Ok(Some(expr))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recognizer_edit_gets_a_new_wasm_target() -> std::io::Result<()> {
        use std::{ffi::OsStr, fs};

        let dir = tempfile::tempdir()?;
        let root = dir.path();
        for package in ["web/motion", "motion", "color", "num"] {
            fs::create_dir_all(root.join(package).join("src"))?;
            fs::write(root.join(package).join("Cargo.toml"), "")?;
        }
        for file in ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"] {
            fs::write(root.join(file), "")?;
        }
        fs::create_dir(root.join("motion/src/gesture"))?;
        let file = root.join("motion/src/gesture/runtime.rs");
        fs::write(&file, "old")?;
        let (first, _) = motion_build(root, root)?;
        fs::write(&file, "new")?;
        let (second, cargo) = motion_build(root, root)?;
        assert_ne!(second, first);
        let env: BTreeMap<_, _> = cargo.get_envs().collect();
        for key in ["CARGO_TARGET_DIR", "CARGO_BUILD_BUILD_DIR"] {
            assert_eq!(env[OsStr::new(key)], Some(second.as_os_str()), "{key}");
        }
        fs::write(file, "old")?;
        assert_eq!(motion_build(root, root)?.0, first);
        fs::write(root.join("rust-toolchain.toml"), "new pin")?;
        assert_ne!(motion_build(root, root)?.0, first);
        Ok(())
    }

    fn publish(name: &str, motion: bool) -> String {
        let temp = tempfile::tempdir().unwrap();
        let output = temp.path().join(name);
        let result = crate::build_unmeasured(&crate::Build {
            app: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../apps")
                .join(name),
            out: output.clone(),
            development: false,
            fragment: None,
        });
        let verdict = result.verdict;
        assert_eq!(verdict, exact_op::Verdict::Pass, "{:?}", result.findings);
        for asset in ["motion.wasm", "exact-motion.mjs"] {
            let path = output.join(asset);
            assert_eq!(path.exists(), motion, "{asset}");
            assert!(!motion || path.is_file(), "{asset}");
        }
        std::fs::read_to_string(output.join("index.html")).unwrap()
    }

    #[test]
    fn hello_emits_zero_motion_assets_or_script() {
        assert!(!publish("hello", false).contains("exact-motion.mjs"));
    }

    #[test]
    fn apple_gestures_builds_on_static_web_with_motion_runtime() {
        let html = publish("apple-gestures", true);
        assert!(html.contains("/exact-motion.mjs"), "{html}");
        for gesture in [
            "swipe(both, knee=64, commit=110, resistance=0.2)",
            "detents(translate, -220, -110, 0, resistance=0.2, scroll=handoff)",
        ] {
            assert!(html.contains(gesture), "{html}");
        }
        assert!(
            html.contains("data-reorderfor") || html.contains("single-list"),
            "{html}"
        );
    }
}
