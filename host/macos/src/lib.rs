//! Native macOS AppKit host and `.app` bundle builder (`LLP 1252`).
//!
//! Host-neutral configuration, plist emission, and Core-product recipe selection run on any
//! platform; `swiftc` linking and `.app` assembly require macOS with the Xcode macOS SDK.

pub mod admit;
#[cfg(test)]
mod admit_tests;
pub mod build;
pub mod calls;
mod launch;
pub mod links;
mod links_desktop;
mod links_optional;
mod native_views;
pub mod package;
pub mod plist;
mod reader;
mod resources;
pub mod select;
mod workspace;
pub use workspace::WorkspaceConfig;

pub use admit::{admit_plan, format_refusal_guidance, MacosAdmissionRefusal};

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Minimum macOS deployment target when `app.json` omits `host.macos.minimumOS`.
pub const DEFAULT_MIN_OS: &str = "14.0";

/// Default window geometry when `app.json` omits `host.macos.window`.
pub const DEFAULT_WINDOW: WindowConfig = WindowConfig {
    width: 900.0,
    height: 640.0,
    min_width: 320.0,
    min_height: 240.0,
    keep_running: false,
    compact_toolbar: false,
};

/// Window options parsed from `app.json` (`host.macos.window`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowConfig {
    pub width: f64,
    pub height: f64,
    pub min_width: f64,
    pub min_height: f64,
    #[serde(default)]
    pub keep_running: bool,
    #[serde(default)]
    pub compact_toolbar: bool,
}

impl WindowConfig {
    fn dimensions(&self) -> [(&'static str, f64); 4] {
        [
            ("width", self.width),
            ("height", self.height),
            ("minWidth", self.min_width),
            ("minHeight", self.min_height),
        ]
    }

    /// Check the dimensions and minimum bounds (`P13`).
    pub fn validate(&self) -> Result<(), String> {
        for (name, value) in self.dimensions() {
            if !value.is_finite() || value <= 0.0 {
                return Err(format!(
                    "host.macos.window.{name} must be finite and positive, got {value}; fix app.json"
                ));
            }
        }
        if self.min_width > self.width || self.min_height > self.height {
            return Err(format!(
                "host.macos.window minWidth/minHeight ({}x{}) cannot exceed width/height ({}x{}); fix app.json",
                self.min_width, self.min_height, self.width, self.height
            ));
        }
        Ok(())
    }
}

/// Resolved macOS app metadata read from `app.json` (or synthesized cleanly when `app.json`
/// or its `host.macos` section is absent).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MacosAppConfig {
    pub name: String,
    pub bundle_id: String,
    pub version: String,
    pub build_number: String,
    pub minimum_os: String,
    pub start_url: String,
    pub window: WindowConfig,
    #[serde(default)]
    pub accessory: bool,
    #[serde(default)]
    pub store: bool,
    /// Allow the engine worker when the release plan supports it.
    #[serde(default = "default_worker_engine")]
    pub worker_engine: bool,
    /// Prepare one unused local document view after first presentation.
    #[serde(default)]
    pub prewarm_reader: bool,
    /// In a mixed app only these calls run in the native store.
    #[serde(default)]
    pub store_sources: Vec<String>,
    /// Ordered app-owned modules to start before opening a session.
    #[serde(default)]
    pub launch: Vec<String>,
    #[serde(default)]
    pub workspace: Option<WorkspaceConfig>,
    /// Suppress heuristic OTP AutoFill popup stalls on macOS fields unless an app opts out.
    pub explicit_otp_autofill: bool,
    /// Custom URL schemes declared via `protocol_handlers` in `app.json` (`CFBundleURLTypes`).
    #[serde(default)]
    pub url_schemes: Vec<String>,
}

// A client_mode list uses the first recognized preference.
fn launches_documents(manifest: &serde_json::Value) -> bool {
    let Some(mode) = manifest.pointer("/launch_handler/client_mode") else {
        return false;
    };
    mode.as_array()
        .map_or(std::slice::from_ref(mode), Vec::as_slice)
        .iter()
        .filter_map(serde_json::Value::as_str)
        .find(|s| {
            matches!(
                *s,
                "auto" | "navigate-new" | "navigate-existing" | "focus-existing"
            )
        })
        == Some("navigate-new")
}

fn default_worker_engine() -> bool {
    true
}

impl MacosAppConfig {
    /// Load and validate macOS app configuration from `app_dir/app.json`, falling back to
    /// deterministic defaults derived from the directory name when `app.json` is absent.
    pub fn load(app_dir: &Path) -> Result<Self, String> {
        let fallback_slug = app_dir
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("exact-app");
        let manifest_path = app_dir.join("app.json");
        if !manifest_path.is_file() {
            return Ok(Self::defaults_for(fallback_slug));
        }
        let text = std::fs::read_to_string(&manifest_path)
            .map_err(|e| format!("read {}: {e}", manifest_path.display()))?;
        Self::parse_json(&text, fallback_slug)
    }

    /// Parse `app.json` contents with deterministic defaults for omitted fields.
    pub fn parse_json(text: &str, fallback_slug: &str) -> Result<Self, String> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("parse app.json: {e}"))?;
        let mut config = Self::defaults_for(fallback_slug);
        if let Some(name) = value
            .pointer("/app/name")
            .or_else(|| value.get("name"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            config.name = name.to_owned();
        }
        if let Some(id) = value
            .pointer("/app/id")
            .or_else(|| value.get("id"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            config.bundle_id = id.to_owned();
        }
        if let Some(ver) = value
            .pointer("/app/version")
            .or_else(|| value.get("version"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            config.version = ver.to_owned();
        }
        if let Some(bn) = value
            .pointer("/app/buildNumber")
            .or_else(|| value.get("buildNumber"))
            .and_then(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
            })
            .filter(|s| !s.trim().is_empty())
        {
            config.build_number = bn;
        }
        if let Some(handlers) = value.get("protocol_handlers").and_then(|v| v.as_array()) {
            for h in handlers {
                if let Some(proto) = h
                    .get("protocol")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let scheme = proto.trim_end_matches(':').to_owned();
                    if !config.url_schemes.contains(&scheme) {
                        config.url_schemes.push(scheme);
                    }
                }
            }
        }
        if let Some(start) = value
            .get("start_url")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            config.start_url = start.to_owned();
        }
        if let Some(names) = value.get("launch") {
            config.launch = serde_json::from_value(names.clone())
                .map_err(|e| format!("invalid launch: {e}"))?;
        }
        if let Some(macos) = value.pointer("/host/macos") {
            if let Some(min_os) = macos
                .get("minimumOS")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                config.minimum_os = min_os.to_owned();
            }
            if let Some(policy) = macos.get("activationPolicy") {
                config.accessory = match policy.as_str() {
                    Some("regular") => false,
                    Some("accessory") => true,
                    _ => {
                        return Err(
                            "host.macos.activationPolicy must be regular or accessory".into()
                        )
                    }
                };
                if config.accessory && launches_documents(&value) {
                    return Err(
                        "manifest-accessory-documents: accessory apps cannot use navigate-new"
                            .into(),
                    );
                }
            }
            for (path, flag) in [
                ("/prewarmReader", &mut config.prewarm_reader),
                ("/workerEngine", &mut config.worker_engine),
                ("/store", &mut config.store),
                ("/window/keepRunning", &mut config.window.keep_running),
                ("/window/compactToolbar", &mut config.window.compact_toolbar),
            ] {
                if let Some(value) = macos.pointer(path) {
                    *flag = value.as_bool().ok_or_else(|| {
                        format!("host.macos{} must be a boolean", path.replace('/', "."))
                    })?;
                }
            }
            if let Some(names) = macos.get("storeSources") {
                config.store_sources = serde_json::from_value(names.clone())
                    .map_err(|e| format!("invalid host.macos.storeSources: {e}"))?;
                if config.store_sources.is_empty() {
                    return Err("List the native sources or omit host.macos.storeSources".into());
                }
            }
            if let Some(value) = macos.get("workspace") {
                config.workspace = Some(
                    serde_json::from_value(value.clone())
                        .map_err(|e| format!("invalid host.macos.workspace: {e}"))?,
                );
            }
            if let Some(win) = macos.get("window") {
                let w = &mut config.window;
                let size = |key: &str, fallback| win[key].as_f64().unwrap_or(fallback);
                w.width = size("width", w.width);
                w.height = size("height", w.height);
                w.min_width = size("minWidth", w.min_width);
                w.min_height = size("minHeight", w.min_height);
            }
        }
        config.validate()?;
        Ok(config)
    }

    pub fn defaults_for(slug: &str) -> Self {
        let clean: String = slug
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '.')
            .collect();
        let clean = if clean.is_empty() {
            "app".to_owned()
        } else {
            clean
        };
        Self {
            name: slug.to_owned(),
            bundle_id: format!("com.exact.{clean}"),
            version: "1.0.0".to_owned(),
            build_number: "1".to_owned(),
            minimum_os: DEFAULT_MIN_OS.to_owned(),
            start_url: "/".to_owned(),
            window: DEFAULT_WINDOW,
            accessory: false,
            store: false,
            store_sources: Vec::new(),
            launch: Vec::new(),
            workspace: None,
            worker_engine: default_worker_engine(),
            prewarm_reader: false,
            explicit_otp_autofill: true,
            url_schemes: Vec::new(),
        }
    }

    /// Executable filename inside `Contents/MacOS/` (ASCII alphanumeric/dash/underscore only).
    pub fn executable_name(&self) -> String {
        let sanitized: String = self
            .name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if sanitized.is_empty() {
            "ExactApp".to_owned()
        } else {
            sanitized
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("app name must be nonempty; set `name` in app.json".into());
        }
        if self.bundle_id.trim().is_empty()
            || !self
                .bundle_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        {
            return Err(format!(
                "invalid CFBundleIdentifier `{}`; use ASCII letters, digits, `.`, `-`, or `_`",
                self.bundle_id
            ));
        }
        launch::validate(&self.launch)?;
        let mut seen = std::collections::BTreeSet::new();
        for name in &self.store_sources {
            if !self.store
                || name.is_empty()
                || name.contains(char::is_whitespace)
                || !seen.insert(name)
            {
                return Err(
                    "host.macos.storeSources requires store=true and distinct, nonempty names"
                        .into(),
                );
            }
        }
        if let Some(workspace) = &self.workspace {
            workspace.validate()?;
        }
        self.window.validate()
    }
}

/// Options for building a native macOS `.app` bundle.
#[derive(Clone, Debug, Default)]
pub struct MacosBuildOptions {
    pub release: bool,
    pub unsigned: bool,
    pub out_dir: Option<PathBuf>,
    pub bundle_id_override: Option<String>,
    pub version_override: Option<String>,
    pub build_number_override: Option<String>,
    /// Optional code-signing identity for hardened-runtime `--release` signing (`LLP 1258.002` D3).
    pub signing_identity: Option<String>,
}

/// Output record of a completed macOS `.app` build.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MacosProduct {
    pub bundle: PathBuf,
    pub executable: PathBuf,
    pub identifier: String,
    pub catalogue: String,
    pub piece: String,
    pub no_std: bool,
    pub signed: bool,
    pub hardened_runtime: bool,
    pub dsym_archive: Option<PathBuf>,
    pub executable_bytes: u64,
    pub bundle_bytes: u64,
    pub plan_digest: String,
}

/// Build an atomic native macOS `.app` bundle for the Contract app at `app_dir`.
pub fn build_app(app_dir: &Path, options: &MacosBuildOptions) -> Result<MacosProduct, String> {
    build::build_app(app_dir, options)
}
