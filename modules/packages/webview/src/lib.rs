//! `@exact/webview`: Partitioned embedded browser hosting enforcing
//! `1172.008.000/webview-partition-identity` (LLP 1172.008.000 §3.1, LLP 1172.017 E11).
//!
//! Persistent partitions carry stable `(app_id, partition_id)` identity checked by
//! exact app-handle equality plus `webview.partition.attach` / `webview.partition.admin`
//! grants. Live WebView handles stay `(session_id, generation, view_id)`-scoped;
//! ephemeral partitions are session-owned and refuse all disk administration.
//! Embedded painted views on Windows and Linux remain declared refusals gated on
//! LLP 1185.003 E1.
#![forbid(unsafe_code)]

pub mod artifact_jail;

#[cfg(test)]
mod adapter_tests;
pub mod native;
#[cfg(test)]
mod tests;

use exact_module_door::SessionGrants;
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const PACKAGE_ID: &str = "@exact/webview";

/// Implementation files of each native slice, relative to the package directory and
/// declared in the slice's `AdapterSources`. Both slices of a target share its profile
/// helpers, so a standalone build of either slice compiles them.
pub const ANDROID_EMBED_SOURCES: [&str; 2] = [
    "android/ExactWebView.kt",
    "android/ExactWebViewProfileHelpers.kt",
];
pub const ANDROID_PARTITIONED_SOURCES: [&str; 2] = [
    "android/ExactWebViewPartitioned.kt",
    "android/ExactWebViewProfileHelpers.kt",
];
pub const IOS_EMBED_SOURCES: [&str; 3] = [
    "swift/ExactWebView.swift",
    "swift/ExactWebViewEmbed.swift",
    "swift/ExactWebViewProfileHelpers.swift",
];
pub const IOS_PARTITIONED_SOURCES: [&str; 2] = [
    "swift/ExactWebViewPartitioned.swift",
    "swift/ExactWebViewProfileHelpers.swift",
];

fn adapter_sources(target: Target, paths: &[&str]) -> BundleContribution {
    BundleContribution::AdapterSources {
        target,
        paths: paths.iter().map(|p| (*p).into()).collect(),
    }
}
pub const GRANT_ATTACH: &str = "webview.partition.attach";
pub const GRANT_ADMIN: &str = "webview.partition.admin";

/// Declared refusal of the `partitioned` slice on Web (LLP 1209.003 D1 row 8,
/// LLP 1172.008.000 §3.1). The `embed` slice stays supported there.
pub const WEB_PARTITIONED_REFUSAL: &str = "Web sandboxed iframes expose no persistent storage partitions or partition administration (LLP 1209.003 D1).";

/// Stable persistent partition identity surviving relaunch (LLP 1172.008.000 §3.1).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PartitionKey {
    pub app_id: String,
    pub partition_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartitionKind {
    Persistent(PartitionKey),
    Ephemeral { session_id: u64, ephemeral_id: u64 },
}

/// Session- and generation-scoped live WebView handle (prevents multi-window ID collisions).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WebViewHandle {
    pub session_id: u64,
    pub generation: u64,
    pub view_id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DelegatedPermission {
    Camera,
    Microphone,
    Geolocation,
    ProtectedMediaId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolatedMessage {
    pub origin: String,
    pub channel: String,
    pub payload: Json,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebViewError {
    CrossAppPartitionRefused {
        caller_app: String,
        target_app: String,
    },
    GrantDenied(&'static str),
    EphemeralAdminRefused,
    InvalidIdentifier(String),
    UnknownHandle(WebViewHandle),
    MessageOriginRefused {
        expected: String,
        actual: String,
    },
    NavigationBlocked(String),
    DeclaredRefusal(String),
    Destroyed,
    Io(String),
}

fn validate_segment(label: &str, value: &str) -> Result<(), WebViewError> {
    if value.is_empty()
        || value.len() > 128
        || value.starts_with('.')
        || value.ends_with('.')
        || value.contains("..")
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(WebViewError::InvalidIdentifier(format!(
            "invalid {label}: {value:?}"
        )));
    }
    Ok(())
}

/// On-disk persistent partition store scoped strictly by `(app_id, partition_id)`.
/// Cross-session administration works across launches without any mounted WebView.
pub struct PartitionStore {
    root: PathBuf,
}

impl PartitionStore {
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
        }
    }

    fn check_app_equality(caller_app: &str, target_app: &str) -> Result<(), WebViewError> {
        if caller_app != target_app {
            return Err(WebViewError::CrossAppPartitionRefused {
                caller_app: caller_app.into(),
                target_app: target_app.into(),
            });
        }
        Ok(())
    }

    fn partition_dir(&self, key: &PartitionKey) -> Result<PathBuf, WebViewError> {
        validate_segment("app_id", &key.app_id)?;
        validate_segment("partition_id", &key.partition_id)?;
        Ok(self.root.join(&key.app_id).join(&key.partition_id))
    }

    /// Ensures the persistent partition directory exists for `(app_id, partition_id)`.
    /// Requires exact app-handle equality AND `webview.partition.attach`.
    pub fn ensure_persistent_for_attach(
        &self,
        caller_app: &str,
        grants: &SessionGrants,
        key: &PartitionKey,
    ) -> Result<PathBuf, WebViewError> {
        Self::check_app_equality(caller_app, &key.app_id)?;
        if !grants.capabilities.contains(GRANT_ATTACH) {
            return Err(WebViewError::GrantDenied(GRANT_ATTACH));
        }
        let dir = self.partition_dir(key)?;
        fs::create_dir_all(&dir).map_err(|e| WebViewError::Io(e.to_string()))?;
        Ok(dir)
    }

    /// Lists persistent partition IDs on disk for `target_app`.
    /// Requires exact app-handle equality AND `webview.partition.admin`.
    pub fn list_partitions(
        &self,
        caller_app: &str,
        grants: &SessionGrants,
        target_app: &str,
    ) -> Result<Vec<String>, WebViewError> {
        Self::check_app_equality(caller_app, target_app)?;
        if !grants.capabilities.contains(GRANT_ADMIN) {
            return Err(WebViewError::GrantDenied(GRANT_ADMIN));
        }
        validate_segment("app_id", target_app)?;
        let app_dir = self.root.join(target_app);
        if !app_dir.exists() {
            return Ok(vec![]);
        }
        let mut names = Vec::new();
        for entry in fs::read_dir(&app_dir).map_err(|e| WebViewError::Io(e.to_string()))? {
            let entry = entry.map_err(|e| WebViewError::Io(e.to_string()))?;
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if let Some(name) = entry.file_name().to_str() {
                    names.push(name.to_string());
                }
            }
        }
        names.sort();
        Ok(names)
    }

    /// Clears stored site data inside a persistent partition (keeping the partition itself).
    /// Refuses ephemeral partitions, cross-app callers, and missing `webview.partition.admin`.
    pub fn clear_partition_data(
        &self,
        caller_app: &str,
        grants: &SessionGrants,
        partition: &PartitionKind,
    ) -> Result<(), WebViewError> {
        let key = match partition {
            PartitionKind::Persistent(k) => k,
            PartitionKind::Ephemeral { .. } => return Err(WebViewError::EphemeralAdminRefused),
        };
        Self::check_app_equality(caller_app, &key.app_id)?;
        if !grants.capabilities.contains(GRANT_ADMIN) {
            return Err(WebViewError::GrantDenied(GRANT_ADMIN));
        }
        let dir = self.partition_dir(key)?;
        if dir.exists() {
            for entry in fs::read_dir(&dir).map_err(|e| WebViewError::Io(e.to_string()))? {
                let entry = entry.map_err(|e| WebViewError::Io(e.to_string()))?;
                let p = entry.path();
                let file_type = entry
                    .file_type()
                    .map_err(|e| WebViewError::Io(e.to_string()))?;
                if file_type.is_dir() {
                    fs::remove_dir_all(&p).map_err(|e| WebViewError::Io(e.to_string()))?;
                } else {
                    fs::remove_file(&p).map_err(|e| WebViewError::Io(e.to_string()))?;
                }
            }
        }
        Ok(())
    }

    /// Deletes a persistent partition directory on disk.
    /// Refuses ephemeral partitions, cross-app callers, and missing `webview.partition.admin`.
    pub fn delete_partition(
        &self,
        caller_app: &str,
        grants: &SessionGrants,
        partition: &PartitionKind,
    ) -> Result<(), WebViewError> {
        let key = match partition {
            PartitionKind::Persistent(k) => k,
            PartitionKind::Ephemeral { .. } => return Err(WebViewError::EphemeralAdminRefused),
        };
        Self::check_app_equality(caller_app, &key.app_id)?;
        if !grants.capabilities.contains(GRANT_ADMIN) {
            return Err(WebViewError::GrantDenied(GRANT_ADMIN));
        }
        let dir = self.partition_dir(key)?;
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| WebViewError::Io(e.to_string()))?;
        }
        Ok(())
    }
}

struct LiveWebView {
    partition: PartitionKind,
    current_origin: String,
    zoom: u32,
    allowed_permissions: BTreeSet<DelegatedPermission>,
    inbox: Vec<IsolatedMessage>,
}

/// Session-scoped WebView host owning live `(session_id, generation, view_id)` instances
/// and ephemeral partitions destroyed cleanly on `destroy()`.
pub struct WebViewSession {
    app_id: String,
    session_id: u64,
    generation: u64,
    destroyed: bool,
    next_view_id: u64,
    next_ephemeral_id: u64,
    views: BTreeMap<WebViewHandle, LiveWebView>,
}

impl WebViewSession {
    pub fn new(app_id: impl Into<String>, session_id: u64, generation: u64) -> Self {
        Self {
            app_id: app_id.into(),
            session_id,
            generation,
            destroyed: false,
            next_view_id: 0,
            next_ephemeral_id: 0,
            views: BTreeMap::new(),
        }
    }

    /// Creates a live WebView attached to a persistent `(app_id, partition_id)` partition.
    pub fn attach_persistent(
        &mut self,
        store: &PartitionStore,
        grants: &SessionGrants,
        key: PartitionKey,
        initial_origin: &str,
    ) -> Result<WebViewHandle, WebViewError> {
        if self.destroyed {
            return Err(WebViewError::Destroyed);
        }
        store.ensure_persistent_for_attach(&self.app_id, grants, &key)?;
        self.next_view_id += 1;
        let handle = WebViewHandle {
            session_id: self.session_id,
            generation: self.generation,
            view_id: self.next_view_id,
        };
        self.views.insert(
            handle,
            LiveWebView {
                partition: PartitionKind::Persistent(key),
                current_origin: initial_origin.into(),
                zoom: 100,
                allowed_permissions: BTreeSet::new(),
                inbox: Vec::new(),
            },
        );
        Ok(handle)
    }

    /// Creates a live WebView with a session-owned ephemeral partition.
    pub fn create_ephemeral(
        &mut self,
        initial_origin: &str,
    ) -> Result<(WebViewHandle, PartitionKind), WebViewError> {
        if self.destroyed {
            return Err(WebViewError::Destroyed);
        }
        self.next_view_id += 1;
        self.next_ephemeral_id += 1;
        let handle = WebViewHandle {
            session_id: self.session_id,
            generation: self.generation,
            view_id: self.next_view_id,
        };
        let partition = PartitionKind::Ephemeral {
            session_id: self.session_id,
            ephemeral_id: self.next_ephemeral_id,
        };
        self.views.insert(
            handle,
            LiveWebView {
                partition: partition.clone(),
                current_origin: initial_origin.into(),
                zoom: 100,
                allowed_permissions: BTreeSet::new(),
                inbox: Vec::new(),
            },
        );
        Ok((handle, partition))
    }

    /// Updates the current frame origin after an allowed navigation commits.
    pub fn set_current_origin(
        &mut self,
        handle: WebViewHandle,
        origin: &str,
    ) -> Result<(), WebViewError> {
        let view = self
            .views
            .get_mut(&handle)
            .ok_or(WebViewError::UnknownHandle(handle))?;
        view.current_origin = origin.into();
        Ok(())
    }

    /// Delivers an isolated-world `postMessage` only when the frame origin matches `expected_origin`.
    pub fn post_isolated_message(
        &mut self,
        handle: WebViewHandle,
        expected_origin: &str,
        channel: &str,
        payload: Json,
    ) -> Result<(), WebViewError> {
        let view = self
            .views
            .get_mut(&handle)
            .ok_or(WebViewError::UnknownHandle(handle))?;
        if view.current_origin != expected_origin {
            return Err(WebViewError::MessageOriginRefused {
                expected: expected_origin.into(),
                actual: view.current_origin.clone(),
            });
        }
        view.inbox.push(IsolatedMessage {
            origin: expected_origin.into(),
            channel: channel.into(),
            payload,
        });
        Ok(())
    }

    pub fn set_zoom(&mut self, handle: WebViewHandle, percent: u32) -> Result<(), WebViewError> {
        let view = self
            .views
            .get_mut(&handle)
            .ok_or(WebViewError::UnknownHandle(handle))?;
        view.zoom = percent.clamp(25, 500);
        Ok(())
    }

    pub fn delegate_permission(
        &mut self,
        handle: WebViewHandle,
        perm: DelegatedPermission,
    ) -> Result<(), WebViewError> {
        let view = self
            .views
            .get_mut(&handle)
            .ok_or(WebViewError::UnknownHandle(handle))?;
        view.allowed_permissions.insert(perm);
        Ok(())
    }

    pub fn live_count(&self) -> usize {
        self.views.len()
    }

    pub fn partition_of(&self, handle: WebViewHandle) -> Option<&PartitionKind> {
        self.views.get(&handle).map(|v| &v.partition)
    }

    pub fn messages(&self, handle: WebViewHandle) -> Option<&[IsolatedMessage]> {
        self.views.get(&handle).map(|v| v.inbox.as_slice())
    }

    /// Destroys all live WebView instances and their ephemeral partitions cleanly.
    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.views.clear();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Partitioned embedded WebView with stable (appId, partitionId) persistence and isolated messaging.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![ShapeDecl {
            name: "PartitionSummary".into(),
            fields: vec![FieldDecl {
                name: "partitionId".into(),
                ty: TypeRef::String {
                    max_bytes: Some(128),
                },
                optional: false,
                doc: "Stable partition identifier scoped to calling appId.".into(),
            }],
            doc: "Persistent WebView partition summary.".into(),
        }],
        enums: vec![],
        slices: vec![
            SliceDecl {
                name: "embed".into(),
                link_unit: "exact_pkg_webview_embed".into(),
                shared_rust_core: Some("exact-pkg-webview".into()),
                host_services: vec![],
                grants: vec![],
                contributions: vec![
                    BundleContribution::AndroidPermission {
                        name: "android.permission.INTERNET".into(),
                    },
                    adapter_sources(Target::Android, &ANDROID_EMBED_SOURCES),
                    adapter_sources(Target::Ios, &IOS_EMBED_SOURCES),
                ],
                required_config_keys: vec![],
                doc: "Basic embedded WebView surface.".into(),
            },
            SliceDecl {
                name: "partitioned".into(),
                link_unit: "exact_pkg_webview_partitioned".into(),
                shared_rust_core: Some("exact-pkg-webview".into()),
                host_services: vec![],
                grants: vec![
                    GrantSpec::Capability {
                        name: GRANT_ATTACH.into(),
                    },
                    GrantSpec::Capability {
                        name: GRANT_ADMIN.into(),
                    },
                ],
                contributions: vec![
                    adapter_sources(Target::Android, &ANDROID_PARTITIONED_SOURCES),
                    adapter_sources(Target::Ios, &IOS_PARTITIONED_SOURCES),
                ],
                required_config_keys: vec![],
                doc: "Persistent (appId, partitionId) storage and cross-session partition admin."
                    .into(),
            },
        ],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android, Target::Web],
            targets: vec![
                TargetSupport {
                    target: Target::Ios,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("WKWebView".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Macos,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("WKWebView".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Android,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("AndroidXWebViewProfileStore".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Web,
                    supported: true,
                    min_os: None,
                    refusal_reason: Some(WEB_PARTITIONED_REFUSAL.into()),
                    binding: Some("SandboxedIframe".into()),
                    predicates: vec![SupportPredicate {
                        field: SLICE_PREDICATE.into(),
                        allowed_values: vec!["embed".into()],
                    }],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Windows,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some(
                        "Embedded WebView2 cell is gated on LLP 1185.003 E1 DirectComposition settlement."
                            .into(),
                    ),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Linux,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some(
                        "Embedded WebKitGTK cell is gated on LLP 1185.003 E1 GTK 4 Ink composition settlement."
                            .into(),
                    ),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Tvos,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("WKWebView is unavailable on tvOS.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            OperationDecl {
                name: "listPartitions".into(),
                slice: "partitioned".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::List {
                    item: Box::new(TypeRef::Named {
                        name: "PartitionSummary".into(),
                    }),
                    max_len: Some(1024),
                },
                errors: vec!["GrantDenied".into()],
                resources: vec![],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: GRANT_ADMIN.into(),
                }],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "List persistent partitions owned by calling appId on disk.".into(),
            },
            OperationDecl {
                name: "deletePartition".into(),
                slice: "partitioned".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![FieldDecl {
                    name: "partitionId".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(128),
                    },
                    optional: false,
                    doc: "Persistent partition ID to remove.".into(),
                }],
                result: TypeRef::Unit,
                errors: vec![
                    "GrantDenied".into(),
                    "EphemeralAdminRefused".into(),
                    "PartitionDeleteRefused".into(),
                ],
                resources: vec![ResourceKey::new(PACKAGE_ID, "partition-store")],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: GRANT_ADMIN.into(),
                }],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Delete a persistent partition owned by calling appId.".into(),
            },
        ],
        published_values: vec![],
        streams: vec![],
        views: vec![ViewDecl {
            name: "WebView".into(),
            slice: "embed".into(),
            props: vec![
                FieldDecl {
                    name: "src".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(4096),
                    },
                    optional: false,
                    doc: "Initial URL to navigate to.".into(),
                },
                FieldDecl {
                    name: "partition".into(),
                    ty: TypeRef::Option {
                        inner: Box::new(TypeRef::String {
                            max_bytes: Some(128),
                        }),
                    },
                    optional: true,
                    doc: "Optional persistent partition ID (ephemeral when omitted).".into(),
                },
            ],
            commands: vec![
                ViewCommandDecl {
                    name: "navigate".into(),
                    args: vec![FieldDecl {
                        name: "url".into(),
                        ty: TypeRef::String {
                            max_bytes: Some(4096),
                        },
                        optional: false,
                        doc: "Destination URL.".into(),
                    }],
                    replay: ViewReplayPolicy::CoalesceLatest,
                    doc: "Navigate WebView to a URL.".into(),
                },
                ViewCommandDecl {
                    name: "postMessage".into(),
                    args: vec![FieldDecl {
                        name: "channel".into(),
                        ty: TypeRef::String {
                            max_bytes: Some(128),
                        },
                        optional: false,
                        doc: "Isolated-world message channel.".into(),
                    }],
                    replay: ViewReplayPolicy::Once,
                    doc: "Send an isolated-world message to the guest frame.".into(),
                },
            ],
            events: vec![ViewEventDecl {
                name: "load".into(),
                payload: TypeRef::String {
                    max_bytes: Some(4096),
                },
                doc: "Fired when navigation commits or finishes loading.".into(),
            }],
            grants: vec![],
            doc: "Embedded native WebView element.".into(),
        }],
        activation_roots: vec![],
    }
}

#[derive(Clone, Default)]
pub struct WebViewReducer;

impl L1Reducer for WebViewReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "ephemeral": [] }),
            durable: json!({ "partitions": [] }),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let mut next = state.clone();
        match input {
            ReducerInput::Call { request_id, .. } if env.target == Target::Web => (
                next,
                vec![ReducerEffect::Reply {
                    request_id: *request_id,
                    result: Err(WEB_PARTITIONED_REFUSAL.into()),
                }],
            ),
            ReducerInput::Call {
                request_id,
                operation,
                ..
            } if operation == "listPartitions" => {
                let list: Vec<Json> = next.durable["partitions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|p| json!({ "partitionId": p }))
                    .collect();
                (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!(list)),
                    }],
                )
            }
            ReducerInput::Call {
                request_id,
                operation,
                args,
            } if operation == "deletePartition" => {
                let id = args
                    .get("partitionId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if let Some(arr) = next.durable["partitions"].as_array_mut() {
                    arr.retain(|v| v.as_str() != Some(id));
                }
                (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(Json::Null),
                    }],
                )
            }
            _ => (next, vec![]),
        }
    }
}
