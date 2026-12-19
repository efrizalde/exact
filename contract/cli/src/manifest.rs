//! The app manifest (`app.json`, LLP 1030 D2; 1030.000 D7): the identity and
//! policy every platform derives from, read and validated here because the
//! compiler checks a plan's app identity against it. The compatibility id
//! and the embedded receipt that also read it are the bake's (`exact-bake`).

use std::path::Path;

pub(crate) mod auth;
pub use auth::{web_auth, AuthManifest, WebAuth, WEB_FIX, WEB_PATHS};
mod schema;
mod web_routes;
mod widgets;
pub use web_routes::reserved_literals_refusal;
pub use widgets::{Configuration, Parameter, Widget};
mod activities;
pub use activities::Activity;
mod watch;
pub use watch::{WatchEntry, WATCH_KIND};

/// The app manifest (`app.json`, LLP 1030 D2; 1030.000 D7) as the bake
/// reads it — the JSON, and the identity every platform derives from it.
/// An app without one gets the defaults `scripts/app.mjs` gives it.
#[derive(Debug, Clone, Default)]
pub struct Manifest {
    /// The manifest's JSON (an object; empty when the app declares none).
    pub json: serde_json::Value,
    /// The app identity, reverse-DNS (`app.id`).
    pub id: String,
    /// The name people see (`app.name`).
    pub name: String,
    /// Whether the app has an `app.json` at all.
    pub declared: bool,
}

/// Callbacks and the idle deadline for a declared web event stream (LLP 1016.000 D1).
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventStream {
    /// Root action to run for each decoded event.
    pub on_event: String,
    /// Root action to run when the connection opens.
    pub on_open: Option<String>,
    /// Root action to run when the current connection ends.
    pub on_end: Option<String>,
    /// Maximum interval between incoming bytes.
    pub idle_ms: Option<u64>,
}

/// The selected manifest bytes previously captured by a publication driver.
#[derive(Clone, Copy)]
pub struct CapturedManifest<'a> {
    /// The selected file's exact bytes, or absence for an app without a manifest.
    pub bytes: Option<&'a [u8]>,
    /// Whether the selected file is the generated app manifest.
    pub generated: bool,
}

pub(crate) type Inspected = (
    Manifest,
    std::path::PathBuf,
    Vec<crate::PreflightDiagnostic>,
    Vec<u8>,
);

fn read_manifest(
    policy: Option<&mut crate::workspace_policy::ActivePolicy>,
    root: &Path,
    path: &Path,
) -> Result<Option<Vec<u8>>, String> {
    match crate::workspace_policy::read_app_bytes(policy, root, path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Read or repair the manifest: {error}")),
    }
}

impl Manifest {
    /// App-owned packages linked ahead of use in the primary executable.
    pub(crate) fn linked_locals(&self) -> impl Iterator<Item = &str> {
        self.json["link"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .filter(|id| id.starts_with("local/"))
    }

    pub(crate) fn event_streams(
        &self,
        root: Option<&contract_syntax::Component>,
    ) -> Result<Vec<(String, EventStream)>, String> {
        let Some(streams) = self.json.get("event_streams") else {
            return Ok(Vec::new());
        };
        let streams = streams
            .as_object()
            .filter(|rows| !rows.is_empty())
            .ok_or("event_streams must name at least one root resource")?;
        let root = root.ok_or("event_streams requires a root component")?;
        streams
            .iter()
            .map(|(name, options)| {
                let stream: EventStream = serde::Deserialize::deserialize(options)
                    .map_err(|error| format!("event_streams.{name}: {error}"))?;
                if !root.resources.iter().any(|resource| resource.name == *name) {
                    return Err(format!(
                        "event_streams.{name} must select one declared root resource"
                    ));
                }
                for action in [
                    Some(&stream.on_event),
                    stream.on_open.as_ref(),
                    stream.on_end.as_ref(),
                ]
                .into_iter()
                .flatten()
                {
                    if !root.actions.iter().any(|declared| declared.name == *action) {
                        return Err(format!(
                            "Missing stream action {action} on the root component"
                        ));
                    }
                }
                Ok((name.clone(), stream))
            })
            .collect()
    }

    /// Resolve the replacement executor baked into a platform/environment.
    /// Matches `scripts/app.mjs::rustPolicy` (LLP 1029.000 §2): global,
    /// environment, platform, then platform environment; true means auto.
    pub fn rust_mode(&self, platform: &str, development: bool) -> Result<&'static str, String> {
        if !matches!(
            platform,
            "web" | "ios" | "macos" | "linux" | "android" | "windows"
        ) {
            return Err(format!("unknown Rust replacement platform: {platform}"));
        }
        let policy = self.json.get("rust");
        if let Some(value) = policy {
            validate_rust_policy(value, 2)?;
        }
        let environment = if development { "dev" } else { "prod" };
        let surface = policy
            .and_then(|p| p.get("platforms"))
            .and_then(|p| p.get(platform));
        let mut mode = "auto";
        for value in [
            policy,
            policy.and_then(|p| p.get(environment)),
            surface,
            surface.and_then(|p| p.get(environment)),
        ]
        .into_iter()
        .flatten()
        {
            mode = match value {
                serde_json::Value::Bool(true) => "auto",
                serde_json::Value::Bool(false) => "off",
                serde_json::Value::String(s) => s,
                serde_json::Value::Object(o) => {
                    o.get("mode").and_then(|v| v.as_str()).unwrap_or(mode)
                }
                _ => unreachable!("policy validated above"),
            };
        }
        match (mode, platform) {
            ("off", _) => Ok("off"),
            ("native" | "tiered", "web" | "ios") => Err(format!(
                "rust: {mode} replacement is unavailable on {platform}; use wasm or off"
            )),
            (_, "web") => Ok("browser"),
            ("tiered", _) => Ok("tiered"),
            ("wasm", _) | ("auto", "ios") => Ok("wasm"),
            ("auto", "android") if !development => Ok("wasm"),
            _ => Ok("native"),
        }
    }

    /// Where a language's module runs on `platform` (LLP 1027.002 D1, §6):
    /// `typescript.placement` or `rust.placement`, overridden by
    /// `platforms.<platform>.placement`; `main` unless declared. The
    /// environment (`EXACT_TYPESCRIPT_PLACEMENT`, `EXACT_RUST_PLACEMENT`)
    /// overrides a bake for a measurement. The compatibility id carries the
    /// result, so a changed placement is a rebuild, never an update.
    pub fn placement(&self, language: &str, platform: &str) -> Result<&'static str, String> {
        let variable = match language {
            "typescript" => "EXACT_TYPESCRIPT_PLACEMENT",
            "rust" => "EXACT_RUST_PLACEMENT",
            other => return Err(format!("unknown placement language: {other}")),
        };
        let name = |value: &serde_json::Value, at: &str| -> Result<&'static str, String> {
            match value.as_str() {
                Some("main") => Ok("main"),
                Some("worker") => Ok("worker"),
                _ => Err(format!("{at} must be \"main\" or \"worker\"")),
            }
        };
        let section = self.json.get(language);
        if language == "typescript" {
            if let Some(section) = section {
                validate_placement_policy(section)?;
            }
        }
        let mut placement = "main";
        if let Some(value) = section.and_then(|s| s.get("placement")) {
            placement = name(value, &format!("{language}.placement"))?;
        }
        if let Some(value) = section
            .and_then(|s| s.get("platforms"))
            .and_then(|p| p.get(platform))
            .and_then(|p| p.get("placement"))
        {
            placement = name(value, &format!("{language}.platforms.{platform}.placement"))?;
        }
        match std::env::var(variable) {
            Ok(value) => placement = name(&serde_json::Value::String(value), variable)?,
            Err(std::env::VarError::NotPresent) => {}
            Err(_) => return Err(format!("{variable} is not UTF-8")),
        }
        Ok(placement)
    }

    /// `app.json` in `app_dir`, or the derived defaults: `com.exact.<name>`
    /// and the directory's name capitalized.
    pub fn read(app_dir: &Path) -> Result<Self, String> {
        Self::read_with_source(app_dir).map(|(manifest, _)| manifest)
    }

    pub(crate) fn read_with_source(app_dir: &Path) -> Result<(Self, Vec<u8>), String> {
        Self::read_with_source_in(app_dir, None)
    }

    pub(crate) fn read_with_source_in(
        app_dir: &Path,
        policy: Option<&mut crate::workspace_policy::ActivePolicy>,
    ) -> Result<(Self, Vec<u8>), String> {
        let (manifest, _, errors, bytes) = Self::inspect_in(app_dir, policy);
        if errors.is_empty() {
            Ok((manifest, bytes))
        } else {
            Err(errors
                .iter()
                .map(|error| {
                    format!(
                        "{}{}: {}",
                        error.file.display(),
                        error.pointer,
                        error.remedy
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
    }

    /// The manifest and the structured refusals from its publication reader.
    pub fn read_diagnostics(app_dir: &Path) -> Result<Self, Vec<crate::PreflightDiagnostic>> {
        let (manifest, _, errors, _) = Self::inspect(app_dir);
        if errors.is_empty() {
            Ok(manifest)
        } else {
            Err(errors)
        }
    }

    /// Checks the workspace's authored app.json, even when a generated shell is current.
    pub fn authored_diagnostics(
        policy: &crate::WorkspacePolicy,
    ) -> Vec<crate::PreflightDiagnostic> {
        let root = policy.root();
        let path = root.join("app.json");
        let mut active = crate::workspace_policy::ActivePolicy::from_policy(policy);
        let input = read_manifest(Some(&mut active), root, &path);
        Self::inspect_bytes(root, path, input).2
    }

    pub(crate) fn inspect(app_dir: &Path) -> Inspected {
        Self::inspect_in(app_dir, None)
    }

    fn inspect_in(
        app_dir: &Path,
        mut policy: Option<&mut crate::workspace_policy::ActivePolicy>,
    ) -> Inspected {
        let authored = app_dir.join("app.json");
        let generated = app_dir.join(".shells/app.json");
        let mut read = |path: &Path| read_manifest(policy.as_deref_mut(), app_dir, path);
        let mut input = read(&authored);
        let current = generated.is_file()
            && input.as_ref().is_ok_and(|bytes| {
                let record = read(&app_dir.join(".shells/app-source.sha256"))
                    .ok()
                    .flatten();
                Self::generated_matches(bytes.as_deref(), record.as_deref())
            });
        let path = if current {
            input = read(&generated);
            generated
        } else {
            authored
        };
        Self::inspect_bytes(app_dir, path, input)
    }

    pub(crate) fn inspect_captured(
        app_dir: &Path,
        captured: Option<CapturedManifest<'_>>,
    ) -> Inspected {
        let Some(captured) = captured else {
            return Self::inspect(app_dir);
        };
        let name = if captured.generated {
            ".shells/app.json"
        } else {
            "app.json"
        };
        Self::inspect_bytes(
            app_dir,
            app_dir.join(name),
            Ok(captured.bytes.map(<[u8]>::to_vec)),
        )
    }

    fn inspect_bytes(
        app_dir: &Path,
        path: std::path::PathBuf,
        input: Result<Option<Vec<u8>>, String>,
    ) -> Inspected {
        let mut diagnostics = Vec::new();
        let mut issues = crate::preflight::Issues::new(&path, &mut diagnostics);
        let mut declared = false;
        let json = match &input {
            Ok(Some(bytes)) => {
                declared = true;
                serde_json::from_slice::<serde_json::Value>(bytes).unwrap_or_else(|error| {
                    issues.add(
                        "manifest-unreadable",
                        "",
                        format!("Repair the manifest JSON: {error}"),
                    );
                    serde_json::Value::Null
                })
            }
            Ok(None) => serde_json::json!({}),
            Err(remedy) => {
                issues.add("manifest-unreadable", "", remedy.as_str());
                serde_json::Value::Null
            }
        };
        if declared && issues.diagnostics.is_empty() {
            schema::check(&json, &mut issues);
        }
        let directory = app_dir
            .canonicalize()
            .unwrap_or_else(|_| app_dir.to_path_buf());
        let name = directory
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("app");
        let mut letters = name.chars();
        let display = letters
            .next()
            .map(|first| format!("{}{}", first.to_uppercase(), letters.as_str()))
            .unwrap_or_default();
        let manifest = Manifest {
            id: json
                .pointer("/app/id")
                .and_then(|id| id.as_str())
                .map_or_else(|| format!("com.exact.{name}"), str::to_owned),
            name: json
                .pointer("/app/name")
                .and_then(|name| name.as_str())
                .map_or(display, str::to_owned),
            json,
            declared,
        };
        for (at, result) in [
            ("/widgets", manifest.widgets().map(|_| ())),
            ("/live_activities", manifest.live_activities().map(|_| ())),
            ("/watch", manifest.watch().map(|_| ())),
        ] {
            if let Err(message) = result {
                if !issues
                    .diagnostics
                    .iter()
                    .any(|error| error.pointer.starts_with(at))
                {
                    issues.add("manifest-value", at, message);
                }
            }
        }
        if let Err(message) = manifest.auth() {
            issues.add("manifest-value", "/auth", message);
        }
        (
            manifest,
            path,
            diagnostics,
            input.ok().flatten().unwrap_or_default(),
        )
    }

    /// Whether a generated manifest was resolved from another authored manifest.
    pub fn generated_stale(app_dir: &Path) -> bool {
        app_dir.join(".shells/app.json").is_file()
            && !Self::generated_matches(
                std::fs::read(app_dir.join("app.json")).ok().as_deref(),
                std::fs::read(app_dir.join(".shells/app-source.sha256"))
                    .ok()
                    .as_deref(),
            )
    }

    fn generated_matches(authored: Option<&[u8]>, record: Option<&[u8]>) -> bool {
        use sha2::{Digest, Sha256};
        let digest = authored.map_or_else(
            || "none".into(),
            |bytes| format!("{:x}", Sha256::digest(bytes)),
        );
        record
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .is_some_and(|record| record.trim() == digest)
    }

    /// `host.<platform>` as an object (empty when absent).
    pub fn host(&self, platform: &str) -> serde_json::Map<String, serde_json::Value> {
        self.json
            .get("host")
            .and_then(|h| h.get(platform))
            .and_then(|p| p.as_object())
            .cloned()
            .unwrap_or_default()
    }

    /// Optional marketing version (`app.version`, defaults to `"1.0.0"` at build/stamp time).
    pub fn version(&self) -> Option<&str> {
        self.json
            .get("app")
            .and_then(|a| a.get("version"))
            .and_then(|v| v.as_str())
    }

    /// Optional monotonic build number (`host.<platform>.buildNumber`, else `app.buildNumber`).
    pub fn build_number(&self, platform: &str) -> Option<&str> {
        self.json
            .get("host")
            .and_then(|h| h.get(platform))
            .and_then(|p| p.get("buildNumber"))
            .and_then(|v| v.as_str())
            .or_else(|| {
                self.json
                    .get("app")
                    .and_then(|a| a.get("buildNumber"))
                    .and_then(|v| v.as_str())
            })
    }

    /// The painter explicitly selected for this platform (LLP 1149 D12).
    pub fn painter(&self, platform: &str) -> Result<Option<&'static str>, String> {
        match self.host(platform).get("painter") {
            None => Ok(None),
            Some(value) if platform == "windows" && value.as_str() == Some("cpu") => {
                Ok(Some("cpu"))
            }
            Some(value)
                if matches!(platform, "windows" | "linux" | "android")
                    && value.as_str() == Some("ink") =>
            {
                Ok(Some("ink"))
            }
            Some(_) => Err(format!(
                "host.{platform}.painter must be \"ink\" on Windows, Linux or Android, or \"cpu\" on Windows"
            )),
        }
    }

    /// `host.windows.window` as the Rust expression of the
    /// `exact_windows::Window` the app opens in: the fields it names, the
    /// host's defaults for the rest (no `..` when it names all five, which
    /// Clippy's `needless_update` would flag in the generated entry).
    pub fn windows_window(&self) -> Result<String, String> {
        let window = self.host("windows");
        let Some(window) = window.get("window") else {
            return Ok("exact_windows::Window::default()".into());
        };
        let mut fields = String::new();
        let mut named = 0;
        for (key, field) in [
            ("width", "width"),
            ("height", "height"),
            ("minWidth", "min_width"),
            ("minHeight", "min_height"),
        ] {
            if let Some(value) = window.get(key) {
                let n = value
                    .as_f64()
                    .filter(|n| (1.0..=16384.0).contains(n))
                    .ok_or_else(|| {
                        format!("host.windows.window.{key} is a number from 1 to 16384")
                    })?;
                fields.push_str(&format!("{field}: {n:?}_f32, "));
                named += 1;
            }
        }
        if let Some(value) = window.get("keepRunning") {
            let keep = value
                .as_bool()
                .ok_or("host.windows.window.keepRunning is true or false")?;
            fields.push_str(&format!("keep_running: {keep}, "));
            named += 1;
        }
        let rest = if named < 5 {
            "..exact_windows::Window::default() "
        } else {
            ""
        };
        Ok(format!("exact_windows::Window {{ {fields}{rest}}}"))
    }

    /// `deploy.signing.keys`: canonical base64 of 32 raw Ed25519 bytes.
    /// Missing keys remain absent; malformed configured keys are refused.
    pub fn keys(&self) -> Result<serde_json::Value, String> {
        let value = self.json.pointer("/deploy/signing/keys");
        let keys = match value {
            Some(serde_json::Value::Object(keys)) => keys,
            None | Some(serde_json::Value::Null) => return Ok(serde_json::Value::Null),
            _ => return Err("deploy.signing.keys must be an object".into()),
        };
        const ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        for (id, value) in keys {
            let valid = value.as_str().is_some_and(|key| {
                key.len() == 44
                    && key.ends_with('=')
                    && key
                        .bytes()
                        .take(43)
                        .all(|b| ALPHABET.as_bytes().contains(&b))
                    && ALPHABET
                        .find(key.as_bytes()[42] as char)
                        .is_some_and(|n| n % 4 == 0)
            });
            if id.is_empty() || !valid {
                return Err(format!(
                    "deploy.signing.keys[{id:?}] must name a base64 Ed25519 public key (32 bytes)"
                ));
            }
        }
        Ok(serde_json::Value::Object(keys.clone()))
    }

    /// The channel this build bakes in (`deploy.channel`; else the only key
    /// of `deploy.channels`; else `prod`) and its origin (`deploy.channels.
    /// <channel>`, else `app.origin`): where the binary's update store checks
    /// (LLP 1030.000 D4). A stream is `(channel, compatibility id)`; the
    /// channel is not part of the id. The origin `"appdrop"` is AppDrop's
    /// origin for the signing key (`appdrop_origin`).
    pub fn channel(&self) -> Result<(String, Option<String>), String> {
        let deploy = self.json.get("deploy");
        let channels = deploy
            .and_then(|d| d.get("channels"))
            .and_then(|c| c.as_object());
        let channel = deploy
            .and_then(|d| d.get("channel"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| match channels {
                Some(c) if c.len() == 1 => c.keys().next().cloned(),
                _ => None,
            })
            .unwrap_or_else(|| "prod".to_string());
        let origin = channels
            .and_then(|c| c.get(&channel))
            .and_then(|v| v.as_str())
            .or_else(|| {
                self.json
                    .get("app")
                    .and_then(|a| a.get("origin"))
                    .and_then(|v| v.as_str())
            })
            .map(str::to_string);
        let origin = match origin.as_deref() {
            Some("appdrop") => Some(self.appdrop_origin()?),
            _ => origin,
        };
        Ok((channel, origin))
    }

    /// AppDrop's update origin for this app: `<base>/u/<key id>`, the key id
    /// being the first 32 hex digits of the sha256 of the raw public key
    /// `deploy.signing.key` names (or the only one in `deploy.signing.keys`).
    /// Only that key's holder can publish there, and no account is needed.
    /// The base is `https://appdrop.app` unless `EXACT_APPDROP_ORIGIN` names
    /// another (a local AppDrop, for testing). Matches `scripts/origin.mjs`.
    pub fn appdrop_origin(&self) -> Result<String, String> {
        use sha2::{Digest, Sha256};
        let keys = self.keys()?;
        let keys = keys.as_object().filter(|keys| !keys.is_empty()).ok_or(
            "the origin \"appdrop\" is named after the update key: add deploy.signing.keys",
        )?;
        let named = self
            .json
            .pointer("/deploy/signing/key")
            .and_then(|v| v.as_str());
        let key = match named {
            Some(id) => keys.get(id).ok_or_else(|| {
                format!("deploy.signing.key names {id:?}, which deploy.signing.keys lacks")
            })?,
            None if keys.len() == 1 => keys.values().next().unwrap(),
            None => {
                return Err(
                    "the origin \"appdrop\" needs deploy.signing.key to pick one of deploy.signing.keys"
                        .into(),
                )
            }
        };
        let raw = base64_decode(key.as_str().unwrap_or_default())
            .ok_or("deploy.signing.keys must be base64")?;
        let digest = Sha256::digest(&raw);
        let id: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
        let base =
            std::env::var("EXACT_APPDROP_ORIGIN").unwrap_or_else(|_| "https://appdrop.app".into());
        Ok(format!("{}/u/{id}", base.trim_end_matches('/')))
    }

    /// `deploy.activate` (LLP 1030.000 D4): when a staged bundle applies —
    /// `next-launch` (the default; `deliveryActivate` applies it sooner),
    /// `app-decides` (only `deliveryActivate` does) or `immediate` (as soon
    /// as a check stages it). Policy, not identity:
    /// it rides beside the id, never in it.
    pub fn activate(&self) -> String {
        self.json
            .get("deploy")
            .and_then(|d| d.get("activate"))
            .and_then(|v| v.as_str())
            .unwrap_or("next-launch")
            .to_string()
    }

    /// `deploy.store.<platform>`: `"A"` (an update store) or `"0"` (none);
    /// Native defaults to `"A"`; the web host links no updater (LLP 1030 D4).
    pub fn store(&self, platform: &str) -> String {
        self.json
            .get("deploy")
            .and_then(|d| d.get("store"))
            .and_then(|s| s.get(platform))
            .and_then(|v| v.as_str())
            .unwrap_or(if platform == "web" { "0" } else { "A" })
            .to_string()
    }
}

/// Standard base64 with padding, as `keys` validated it.
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bits = 0u32;
    let mut count = 0;
    let mut out = Vec::new();
    for byte in text.trim_end_matches('=').bytes() {
        bits = bits << 6 | ALPHABET.iter().position(|&c| c == byte)? as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

// Depth 2 is global (platform overrides and the module declaration), depth
// 1 is a platform (environment overrides), depth 0 is an environment choice.
fn validate_rust_policy(value: &serde_json::Value, depth: u8) -> Result<(), String> {
    use serde_json::Value;
    let valid_mode = |v: &Value| {
        v.as_str()
            .is_some_and(|m| matches!(m, "auto" | "native" | "tiered" | "wasm" | "off"))
    };
    match value {
        Value::Bool(_) => Ok(()),
        Value::String(_) if valid_mode(value) => Ok(()),
        Value::Object(object) => {
            for (key, value) in object {
                match key.as_str() {
                    "mode" if valid_mode(value) => {}
                    "dev" | "prod" if depth > 0 => validate_rust_policy(value, 0)?,
                    "platforms" if depth == 2 => {
                        let platforms = value
                            .as_object()
                            .ok_or("rust.platforms must be an object")?;
                        for (platform, policy) in platforms {
                            if !matches!(
                                platform.as_str(),
                                "web" | "ios" | "macos" | "linux" | "android" | "windows"
                            ) {
                                return Err(format!(
                                    "unknown Rust replacement platform: {platform}"
                                ));
                            }
                            validate_rust_policy(policy, 1)?;
                        }
                    }
                    "placement" if depth >= 1 => {
                        if !value
                            .as_str()
                            .is_some_and(|p| matches!(p, "main" | "worker"))
                        {
                            return Err("rust.placement must be \"main\" or \"worker\"".into());
                        }
                    }
                    "module" if depth == 2 => {
                        let module = value.as_object().ok_or("rust.module must be an object")?;
                        if module.len() != 1
                            || !module
                                .get("package")
                                .and_then(Value::as_str)
                                .is_some_and(|s| {
                                    !s.is_empty()
                                        && s.bytes().all(|c| {
                                            c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')
                                        })
                                })
                        {
                            return Err(
                                "rust.module requires a Cargo package name in `package`".into()
                            );
                        }
                    }
                    _ => return Err(format!("invalid rust policy key or value: {key}")),
                }
            }
            Ok(())
        }
        _ => Err(
            "rust policy must be boolean, auto/native/tiered/wasm/off, or an override object"
                .into(),
        ),
    }
}

/// TypeScript placement (LLP 1027.002 §6) and source mounts; no other keys.
fn validate_placement_policy(value: &serde_json::Value) -> Result<(), String> {
    let object = value.as_object().ok_or("typescript must be an object")?;
    let placement = |v: &serde_json::Value, at: &str| -> Result<(), String> {
        if v.as_str().is_some_and(|p| matches!(p, "main" | "worker")) {
            Ok(())
        } else {
            Err(format!("{at} must be \"main\" or \"worker\""))
        }
    };
    for (key, value) in object {
        match key.as_str() {
            "placement" => placement(value, "typescript.placement")?,
            "platforms" => {
                let platforms = value
                    .as_object()
                    .ok_or("typescript.platforms must be an object")?;
                for (platform, policy) in platforms {
                    if !matches!(
                        platform.as_str(),
                        "web" | "ios" | "macos" | "linux" | "android" | "windows"
                    ) {
                        return Err(format!("unknown placement platform: {platform}"));
                    }
                    let policy = policy.as_object().ok_or_else(|| {
                        format!("typescript.platforms.{platform} must be an object")
                    })?;
                    for (key, value) in policy {
                        match key.as_str() {
                            "placement" => placement(
                                value,
                                &format!("typescript.platforms.{platform}.placement"),
                            )?,
                            other => return Err(format!("invalid typescript policy key: {other}")),
                        }
                    }
                }
            }
            // Mounted directories: the bake resolves and checks them (`js/bake`).
            "sources" => {
                value
                    .as_object()
                    .ok_or("typescript.sources must be an object of name to directory")?;
            }
            other => return Err(format!("invalid typescript policy key: {other}")),
        }
    }
    Ok(())
}

#[cfg(test)]
mod placement_tests {
    use super::Manifest;

    fn manifest(json: serde_json::Value) -> Manifest {
        Manifest {
            json,
            id: "test.app".into(),
            name: "Test".into(),
            declared: true,
        }
    }

    /// A mounted source directory is the bake's to check, not a placement key.
    #[test]
    fn typescript_sources_sit_beside_the_placement() {
        let m = manifest(
            serde_json::json!({"typescript": {"placement": "worker", "sources": {"core": "../core"}}}),
        );
        assert_eq!(m.placement("typescript", "ios").unwrap(), "worker");
        let bad = manifest(serde_json::json!({"typescript": {"sources": ["../core"]}}));
        assert!(bad
            .placement("typescript", "ios")
            .unwrap_err()
            .contains("typescript.sources"));
        let unknown = manifest(serde_json::json!({"typescript": {"elsewhere": 1}}));
        assert!(unknown.placement("typescript", "ios").is_err());
    }

    #[test]
    fn typescript_aliases_are_refused() {
        let m = manifest(serde_json::json!({"typescript": {"aliases": {"@core": "../core"}}}));
        assert_eq!(
            m.placement("typescript", "ios"),
            Err("invalid typescript policy key: aliases".into())
        );
    }
}

#[cfg(test)]
mod appdrop_tests {
    use super::Manifest;

    fn manifest(json: serde_json::Value) -> Manifest {
        Manifest {
            json,
            id: "test.app".into(),
            name: "Test".into(),
            declared: true,
        }
    }

    /// "appdrop" names AppDrop's origin for the signing key; the build and
    /// `scripts/origin.mjs` must agree on the key id.
    #[test]
    fn appdrop_is_named_after_the_signing_key() {
        let m = manifest(serde_json::json!({"deploy": {
            "channels": {"dogfood": "appdrop"},
            "signing": {"key": "shelf", "keys": {"shelf": "/dF36/m50wjVH0iDogmQB4FTDF6bx+qwAyD0seHMV70="}},
        }}));
        let (channel, origin) = m.channel().unwrap();
        assert_eq!(channel, "dogfood");
        assert!(origin
            .unwrap()
            .ends_with("/u/832cad2da443ed7c9e8948f16e5b137d"));
        let unsigned =
            manifest(serde_json::json!({"deploy": {"channels": {"dogfood": "appdrop"}}}));
        assert!(unsigned
            .channel()
            .unwrap_err()
            .contains("deploy.signing.keys"));
    }
}

#[cfg(test)]
mod windows_tests {
    use super::Manifest;

    fn manifest(json: serde_json::Value) -> Manifest {
        Manifest {
            json,
            id: "test.app".into(),
            name: "Test".into(),
            declared: true,
        }
    }

    #[test]
    fn the_painter_is_opted_into_on_one_platform() {
        let mut named = manifest(serde_json::json!({"host": {"windows": {"painter": "ink"}}}));
        assert_eq!(named.painter("windows").unwrap(), Some("ink"));
        assert_eq!(named.painter("linux").unwrap(), None);
        assert_eq!(named.painter("android").unwrap(), None);
        for value in [
            serde_json::json!("gpu"),
            serde_json::json!(true),
            serde_json::Value::Null,
        ] {
            named.json["host"]["windows"]["painter"] = value;
            assert!(named
                .painter("windows")
                .unwrap_err()
                .contains("host.windows.painter"));
        }
    }

    #[test]
    fn the_window_names_what_app_json_gives_and_defaults_the_rest() {
        let named = manifest(serde_json::json!({"host": {"windows": {"window": {
            "width": 1100, "height": 760, "minWidth": 360,
        }}}}));
        assert_eq!(
            named.windows_window().unwrap(),
            "exact_windows::Window { width: 1100.0_f32, height: 760.0_f32, min_width: 360.0_f32, \
             ..exact_windows::Window::default() }"
        );
        let all = manifest(serde_json::json!({"host": {"windows": {"window": {
            "width": 1100, "height": 760, "minWidth": 360, "minHeight": 500, "keepRunning": true,
        }}}}));
        assert_eq!(
            all.windows_window().unwrap(),
            "exact_windows::Window { width: 1100.0_f32, height: 760.0_f32, min_width: 360.0_f32, \
             min_height: 500.0_f32, keep_running: true, }"
        );
        let kept =
            manifest(serde_json::json!({"host": {"windows": {"window": {"keepRunning": true}}}}));
        assert_eq!(
            kept.windows_window().unwrap(),
            "exact_windows::Window { keep_running: true, ..exact_windows::Window::default() }"
        );
        let unsaid = manifest(serde_json::json!({"host": {"windows": {}}}));
        assert_eq!(
            unsaid.windows_window().unwrap(),
            "exact_windows::Window::default()"
        );
        let wrong = manifest(serde_json::json!({"host": {"windows": {"window": {"width": 0}}}}));
        assert!(wrong.windows_window().unwrap_err().contains("window.width"));
        let wrong =
            manifest(serde_json::json!({"host": {"windows": {"window": {"keepRunning": 1}}}}));
        assert!(wrong.windows_window().unwrap_err().contains("keepRunning"));
    }
}
