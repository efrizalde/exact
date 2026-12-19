//! `@exact/background`: Unified scheduled sync work and background transfers built
//! on exact3's shared Rust `Durable` capability engine (LLP 1172.008.000 §3.7,
//! LLP 1172.005 E11, LLP 1172.016 E8).
//!
//! Enforces platform-neutral scheduling constraints, `unregisterSync`, crash-safe
//! idempotent `Durable` transfers, and per-hop redirect `net.fetch` grant validation.
#![forbid(unsafe_code)]

pub mod desktop;
pub mod native;
pub mod scheduler;
#[cfg(test)]
mod scheduler_tests;
#[cfg(all(test, target_os = "macos"))]
mod swift_tests;
#[cfg(test)]
mod tests;

use exact_grants::Origin;
use exact_module_door::SessionGrants;
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/background";
pub const MIN_SYNC_INTERVAL_MS: i64 = 15_000;
pub const MAX_SYNC_DURATION_MS: i64 = 365 * 24 * 60 * 60 * 1_000;
pub const ANDROID_MIN_RECURRING_INTERVAL_MS: u64 = 900_000;
pub const DESKTOP_MIN_RECURRING_INTERVAL_MS: u64 = 60_000;

/// Host scheduling lifetime semantics exposed by `queryAvailability()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BackgroundLifetime {
    SystemRelaunch,
    WhileRunning,
    None,
}

impl BackgroundLifetime {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SystemRelaunch => "system-relaunch",
            Self::WhileRunning => "while-running",
            Self::None => "none",
        }
    }
}

/// Host background scheduling capability report returned by `queryAvailability()`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundAvailability {
    pub supported: bool,
    pub lifetime: BackgroundLifetime,
    pub min_recurring_interval_ms: Option<u64>,
    pub reason: Option<String>,
}

impl BackgroundAvailability {
    pub fn to_json(&self) -> Json {
        let mut map = serde_json::Map::new();
        map.insert("supported".into(), json!(self.supported));
        map.insert("lifetime".into(), json!(self.lifetime.as_str()));
        if let Some(ms) = self.min_recurring_interval_ms {
            map.insert("minRecurringIntervalMs".into(), json!(ms));
        }
        if let Some(reason) = &self.reason {
            map.insert("reason".into(), json!(reason));
        }
        Json::Object(map)
    }
}

/// Returns the honest host-specific background scheduling capability for `target`.
/// Recurring floors stay host-specific rather than inventing a fake cross-platform floor.
pub fn availability_for_target(target: Target) -> BackgroundAvailability {
    match target {
        Target::Ios => BackgroundAvailability {
            supported: true,
            lifetime: BackgroundLifetime::SystemRelaunch,
            min_recurring_interval_ms: None,
            reason: None,
        },
        Target::Android => BackgroundAvailability {
            supported: true,
            lifetime: BackgroundLifetime::SystemRelaunch,
            min_recurring_interval_ms: Some(ANDROID_MIN_RECURRING_INTERVAL_MS),
            reason: None,
        },
        Target::Macos | Target::Windows | Target::Linux => BackgroundAvailability {
            supported: true,
            lifetime: BackgroundLifetime::WhileRunning,
            min_recurring_interval_ms: Some(DESKTOP_MIN_RECURRING_INTERVAL_MS),
            reason: None,
        },
        Target::Tvos => BackgroundAvailability {
            supported: false,
            lifetime: BackgroundLifetime::None,
            min_recurring_interval_ms: None,
            reason: Some("tvOS does not support persistent background sync/transfers".into()),
        },
        Target::Web => BackgroundAvailability {
            supported: false,
            lifetime: BackgroundLifetime::None,
            min_recurring_interval_ms: None,
            reason: Some(native::WEB_DECLARED_REFUSAL.into()),
        },
    }
}

/// Declared OS task class matching `background_tasks[*].kind` in `app.json` (`LLP 1266.003`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundTaskKind {
    Refresh,
    Processing,
}

/// Network constraint declared statically on `background_tasks[*].constraints.network`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NetworkConstraint {
    Any,
    #[default]
    Connected,
    Unmetered,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IosTaskConstraints {
    #[serde(default, rename = "requiresExternalPower")]
    pub requires_external_power: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AndroidTaskConstraints {
    #[serde(default)]
    pub charging: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskConstraints {
    #[serde(default)]
    pub network: NetworkConstraint,
    #[serde(default)]
    pub ios: IosTaskConstraints,
    #[serde(default)]
    pub android: AndroidTaskConstraints,
}

impl TaskConstraints {
    /// True when any platform external-power constraint is requested.
    pub fn requires_external_power(&self) -> bool {
        self.ios.requires_external_power || self.android.charging
    }
}

/// Physical iOS `BGTaskScheduler` slot suffix for a task's kind and constraints.
pub fn ios_physical_slot_suffix(
    processing: bool,
    requires_network: bool,
    requires_external_power: bool,
) -> &'static str {
    if !processing {
        "refresh"
    } else {
        match (requires_network, requires_external_power) {
            (false, false) => "processing",
            (true, false) => "processing.network",
            (false, true) => "processing.power",
            (true, true) => "processing.network-power",
        }
    }
}

/// Physical iOS `BGTaskScheduler` slot derived from a declared task's kind and constraints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IosPhysicalSlot {
    pub identifier: String,
    pub processing: bool,
    pub requires_network: bool,
    pub requires_external_power: bool,
}

/// Manifest-level background task declaration (`app.json` `background_tasks[*]`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackgroundTaskDeclaration {
    pub id: String,
    pub kind: BackgroundTaskKind,
    pub handler: String,
    #[serde(default)]
    pub constraints: TaskConstraints,
}

impl BackgroundTaskDeclaration {
    /// Validates declaration id bounds and platform constraint combinations.
    pub fn validate(&self) -> Result<(), BackgroundError> {
        if self.id.trim().is_empty() || self.id.len() > 128 {
            return Err(BackgroundError::InvalidConstraint(
                "task id must be 1..=128 bytes".into(),
            ));
        }
        if self.constraints.ios.requires_external_power
            && self.kind != BackgroundTaskKind::Processing
        {
            return Err(BackgroundError::InvalidConstraint(
                "ios.requiresExternalPower requires kind \"processing\"".into(),
            ));
        }
        Ok(())
    }

    /// Maps this logical task to its deduplicated physical iOS `BGTaskScheduler` slot.
    /// Uses `constraints.ios.requiresExternalPower` strictly (matching `exact-apple-stamp`).
    pub fn ios_physical_slot(&self, bundle_id: &str) -> IosPhysicalSlot {
        let processing = self.kind == BackgroundTaskKind::Processing;
        let requires_network = !matches!(self.constraints.network, NetworkConstraint::Any);
        let requires_external_power = processing && self.constraints.ios.requires_external_power;
        let suffix =
            ios_physical_slot_suffix(processing, requires_network, requires_external_power);
        IosPhysicalSlot {
            identifier: format!("{bundle_id}.{suffix}"),
            processing,
            requires_network,
            requires_external_power,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRegistration {
    pub task_id: String,
    pub min_interval_ms: u64,
    #[serde(default)]
    pub constraints: TaskConstraints,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OneShotSyncRequest {
    pub task_id: String,
    pub min_delay_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackgroundError {
    Destroyed,
    RedirectGrantDenied { hop: usize, url: String },
    InvalidRedirectUrl { hop: usize, url: String },
    InvalidConstraint(String),
    UnknownTask(String),
}

/// Validates EVERY redirect hop URL against the session's `net.fetch` origin grants
/// (closing exact2's Apple background transfer redirect grant bypass, LLP 1172.008.000 §3.7).
pub fn validate_redirect_chain(
    grants: &SessionGrants,
    urls: &[&str],
) -> Result<(), BackgroundError> {
    let allowed = grants.url_origins.get("net.fetch");
    for (hop, raw) in urls.iter().enumerate() {
        let origin = parse_http_origin(raw).ok_or_else(|| BackgroundError::InvalidRedirectUrl {
            hop,
            url: (*raw).to_string(),
        })?;
        let permitted = allowed.is_some_and(|origins| origins.contains(&origin));
        if !permitted {
            return Err(BackgroundError::RedirectGrantDenied {
                hop,
                url: (*raw).to_string(),
            });
        }
    }
    Ok(())
}

fn parse_http_origin(url: &str) -> Option<Origin> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme_lc = scheme.to_ascii_lowercase();
    if scheme_lc != "https" && scheme_lc != "http" {
        return None;
    }
    let default_port = if scheme_lc == "https" { 443 } else { 80 };
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty()
        || authority.contains('@')
        || authority
            .bytes()
            .any(|b| b < 0x20 || b == 0x7f || b == b'\\' || b.is_ascii_whitespace())
    {
        return None;
    }
    let (host, port) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let (ipv6, tail) = after_bracket.split_once(']')?;
        if ipv6.is_empty() {
            return None;
        }
        let port = if tail.is_empty() {
            default_port
        } else {
            let digits = tail.strip_prefix(':')?;
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            digits.parse::<u16>().ok()?
        };
        (format!("[{ipv6}]"), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if h.is_empty() || h.contains(':') || p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        (h.to_string(), p.parse::<u16>().ok()?)
    } else {
        (authority.to_string(), default_port)
    };
    Some(Origin::new(&scheme_lc, &host, port))
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Scheduled background sync and durable background transfers.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![
            ShapeDecl {
                name: "BackgroundAvailability".into(),
                fields: vec![
                    FieldDecl {
                        name: "supported".into(),
                        ty: TypeRef::Bool,
                        optional: false,
                        doc: "Whether this target supports scheduled background tasks.".into(),
                    },
                    FieldDecl {
                        name: "lifetime".into(),
                        ty: TypeRef::Named {
                            name: "BackgroundLifetime".into(),
                        },
                        optional: false,
                        doc: "Whether tasks can relaunch a terminated app or run only while running.".into(),
                    },
                    FieldDecl {
                        name: "minRecurringIntervalMs".into(),
                        ty: TypeRef::Int {
                            min: Some(0),
                            max: None,
                        },
                        optional: true,
                        doc: "Host-enforced minimum recurring interval in ms, or omitted when OS-discretionary.".into(),
                    },
                    FieldDecl {
                        name: "reason".into(),
                        ty: TypeRef::String {
                            max_bytes: Some(256),
                        },
                        optional: true,
                        doc: "Human-readable refusal reason when unsupported.".into(),
                    },
                ],
                doc: "Host background task scheduling capabilities.".into(),
            },
            ShapeDecl {
                name: "TransferReceipt".into(),
                fields: vec![
                    FieldDecl {
                        name: "transferId".into(),
                        ty: TypeRef::String {
                            max_bytes: Some(128),
                        },
                        optional: false,
                        doc: "Stable durable transfer id.".into(),
                    },
                    FieldDecl {
                        name: "bytesTransferred".into(),
                        ty: TypeRef::Int {
                            min: Some(0),
                            max: None,
                        },
                        optional: false,
                        doc: "Total bytes transferred.".into(),
                    },
                ],
                doc: "Durable background transfer outcome.".into(),
            },
        ],
        enums: vec![EnumDecl {
            name: "BackgroundLifetime".into(),
            members: vec![
                "system-relaunch".into(),
                "while-running".into(),
                "none".into(),
            ],
            doc: "Background execution lifetime supported by the current host.".into(),
        }],
        slices: vec![
            SliceDecl {
                name: "sync".into(),
                link_unit: "exact_background_sync".into(),
                shared_rust_core: Some("exact_pkg_background".into()),
                host_services: vec!["durable-store".into()],
                grants: vec![GrantSpec::Capability {
                    name: "background.sync".into(),
                }],
                contributions: vec![
                    BundleContribution::AndroidPermission {
                        name: "android.permission.ACCESS_NETWORK_STATE".into(),
                    },
                    BundleContribution::AndroidPermission {
                        name: "android.permission.RECEIVE_BOOT_COMPLETED".into(),
                    },
                ],
                required_config_keys: vec![],
                doc: "Scheduled background sync registration (iOS Info.plist keys derive solely from app.json background_tasks).".into(),
            },
            SliceDecl {
                name: "transfer".into(),
                link_unit: "exact_background_transfer".into(),
                shared_rust_core: Some("exact_pkg_background".into()),
                host_services: vec!["durable-store".into()],
                grants: vec![GrantSpec::Capability {
                    name: "background.transfer".into(),
                }],
                contributions: vec![],
                required_config_keys: vec![],
                doc: "Crash-safe background upload/download transfers.".into(),
            },
        ],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: Target::ALL.to_vec(),
            targets: Target::ALL
                .into_iter()
                .map(|t| TargetSupport {
                    target: t,
                    supported: !matches!(t, Target::Tvos | Target::Web),
                    min_os: None,
                    refusal_reason: match t {
                        Target::Tvos => Some(
                            "tvOS does not support persistent background sync/transfers".into(),
                        ),
                        Target::Web => Some(
                            "Web does not provide OS-scheduled headless background sync wakes (LLP 1209.003 D1)".into(),
                        ),
                        Target::Android => Some(
                            "Android serves scheduled sync only; background transfers have no Android adapter.".into(),
                        ),
                        _ => None,
                    },
                    binding: (!matches!(t, Target::Tvos | Target::Web))
                        .then(|| format!("background_{}", t.as_str())),
                    predicates: android_only(t, "sync"),
                    receipt_class: ReceiptClass::Unattended,
                })
                .collect(),
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            OperationDecl {
                name: "queryAvailability".into(),
                slice: "sync".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::Named {
                    name: "BackgroundAvailability".into(),
                },
                errors: vec![],
                resources: vec![],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Query this host's background scheduling lifetime and minimum recurring interval.".into(),
            },
            OperationDecl {
                name: "requestSync".into(),
                slice: "sync".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![
                    FieldDecl {
                        name: "taskId".into(),
                        ty: TypeRef::String {
                            max_bytes: Some(128),
                        },
                        optional: false,
                        doc: "Declared logical background task id.".into(),
                    },
                    FieldDecl {
                        name: "minDelayMs".into(),
                        ty: TypeRef::Int {
                            min: Some(0),
                            max: Some(MAX_SYNC_DURATION_MS),
                        },
                        optional: true,
                        doc: "Optional minimum delay in milliseconds before earliest execution.".into(),
                    },
                ],
                result: TypeRef::Bool,
                errors: vec!["INVALID_CONSTRAINT".into(), "UNKNOWN_TASK".into()],
                resources: vec![ResourceKey::new(PACKAGE_ID, "scheduler")],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Request coalesced one-shot background execution for a declared task.".into(),
            },
            OperationDecl {
                name: "registerSync".into(),
                slice: "sync".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![
                    FieldDecl {
                        name: "taskId".into(),
                        ty: TypeRef::String {
                            max_bytes: Some(128),
                        },
                        optional: false,
                        doc: "Declared logical background task id.".into(),
                    },
                    FieldDecl {
                        name: "minIntervalMs".into(),
                        ty: TypeRef::Int {
                            min: Some(MIN_SYNC_INTERVAL_MS),
                            max: Some(MAX_SYNC_DURATION_MS),
                        },
                        optional: false,
                        doc: "Minimum recurring interval in milliseconds.".into(),
                    },
                ],
                result: TypeRef::Bool,
                errors: vec!["INVALID_CONSTRAINT".into(), "UNKNOWN_TASK".into()],
                resources: vec![ResourceKey::new(PACKAGE_ID, "scheduler")],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Idempotently register or update a recurring background task.".into(),
            },
            OperationDecl {
                name: "unregisterSync".into(),
                slice: "sync".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![FieldDecl {
                    name: "taskId".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(128),
                    },
                    optional: false,
                    doc: "Sync task id to cancel.".into(),
                }],
                result: TypeRef::Bool,
                errors: vec![],
                resources: vec![ResourceKey::new(PACKAGE_ID, "scheduler")],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Remove a scheduled background sync task.".into(),
            },
            OperationDecl {
                name: "enqueueTransfer".into(),
                slice: "transfer".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![
                    FieldDecl {
                        name: "transferId".into(),
                        ty: TypeRef::String {
                            max_bytes: Some(128),
                        },
                        optional: false,
                        doc: "Idempotent transfer key.".into(),
                    },
                    FieldDecl {
                        name: "url".into(),
                        ty: TypeRef::String {
                            max_bytes: Some(2048),
                        },
                        optional: false,
                        doc: "Target HTTP(S) URL checked against net.fetch grants.".into(),
                    },
                ],
                result: TypeRef::Named {
                    name: "TransferReceipt".into(),
                },
                errors: vec!["REDIRECT_DENIED".into(), "TRANSFER_FAILED".into()],
                resources: vec![ResourceKey::new(PACKAGE_ID, "transfers")],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: Some(RecoveryKind::Idempotent),
                grants: vec![GrantSpec::UrlOrigin {
                    capability: "net.fetch".into(),
                    arg: "url".into(),
                }],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Enqueue a crash-safe durable background transfer.".into(),
            },
        ],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "transferProgress".into(),
            slice: "transfer".into(),
            item: TypeRef::Float {
                min: Some(0.0),
                max: Some(1.0),
            },
            contract: StreamContract::LatestValue { window_ms: 16 },
            grants: vec![],
            doc: "Coalesced background transfer progress fraction.".into(),
        }],
        views: vec![],
        activation_roots: vec![ActivationRoot {
            id: "background-wake".into(),
            slice: "sync".into(),
            kind: ActivationKind::BackgroundWake,
            prewarm_safe: true,
            delegate_hook: Some("BGTaskScheduler".into()),
        }],
    }
}

/// Pure package-owned L1 reducer for `@exact/background` (`Binding::Double`, E12).
/// Persists registered tasks and completed transfers in `durable` state across crash/relaunch!
pub struct BackgroundReducer;

impl L1Reducer for BackgroundReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({"inFlightTransfers": {}}),
            durable: json!({"syncTasks": {}, "oneShotTasks": {}, "completedTransfers": {}}),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let mut next = state.clone();
        let mut effects = Vec::new();
        match input {
            ReducerInput::Call {
                request_id,
                operation,
                args,
            } => match operation.as_str() {
                "queryAvailability" => {
                    effects.push(ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(availability_for_target(env.target).to_json()),
                    });
                }
                "requestSync" => {
                    let task_id = args
                        .get("taskId")
                        .and_then(Json::as_str)
                        .unwrap_or("")
                        .to_string();
                    let min_delay_ms = args.get("minDelayMs").and_then(Json::as_u64).unwrap_or(0);
                    let desired_due = env.now_ms.saturating_add(min_delay_ms);
                    let coalesced_due = next.durable["oneShotTasks"][&task_id]["dueAtMs"]
                        .as_u64()
                        .map_or(desired_due, |prev| prev.min(desired_due));
                    next.durable["oneShotTasks"][&task_id] = json!({
                        "dueAtMs": coalesced_due,
                    });
                    effects.push(ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!(true)),
                    });
                }
                "registerSync" => {
                    let task_id = args
                        .get("taskId")
                        .and_then(Json::as_str)
                        .unwrap_or("")
                        .to_string();
                    let min_interval = args
                        .get("minIntervalMs")
                        .and_then(Json::as_i64)
                        .unwrap_or(MIN_SYNC_INTERVAL_MS);
                    next.durable["syncTasks"][&task_id] = json!({
                        "minIntervalMs": min_interval,
                    });
                    effects.push(ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!(true)),
                    });
                }
                "unregisterSync" => {
                    let task_id = args.get("taskId").and_then(Json::as_str).unwrap_or("");
                    let had_sync = next.durable["syncTasks"]
                        .as_object_mut()
                        .and_then(|m| m.remove(task_id))
                        .is_some();
                    let had_one_shot = next.durable["oneShotTasks"]
                        .as_object_mut()
                        .and_then(|m| m.remove(task_id))
                        .is_some();
                    effects.push(ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!(had_sync || had_one_shot)),
                    });
                }
                "enqueueTransfer" => {
                    let transfer_id = args
                        .get("transferId")
                        .and_then(Json::as_str)
                        .unwrap_or("")
                        .to_string();
                    let url = args
                        .get("url")
                        .and_then(Json::as_str)
                        .unwrap_or("")
                        .to_string();
                    next.session["inFlightTransfers"][transfer_id.clone()] = json!(request_id);
                    effects.push(ReducerEffect::DurableIntent {
                        durable_op_id: *request_id,
                        idempotency_key: format!("transfer:{transfer_id}"),
                        recovery: RecoveryKind::Idempotent,
                        payload: json!({"transferId": transfer_id, "url": url}),
                    });
                }
                _ => {}
            },
            ReducerInput::DurableResult {
                durable_op_id,
                idempotency_key,
                ok,
                payload,
            } => {
                let transfer_id = idempotency_key
                    .strip_prefix("transfer:")
                    .unwrap_or(idempotency_key)
                    .to_string();
                if let Some(map) = next.session["inFlightTransfers"].as_object_mut() {
                    map.remove(&transfer_id);
                }
                if *ok {
                    let bytes = payload["bytesTransferred"].as_u64().unwrap_or(0);
                    let receipt = json!({"transferId": transfer_id, "bytesTransferred": bytes});
                    next.durable["completedTransfers"][idempotency_key] = receipt.clone();
                    effects.push(ReducerEffect::Reply {
                        request_id: *durable_op_id,
                        result: Ok(receipt),
                    });
                } else {
                    effects.push(ReducerEffect::Reply {
                        request_id: *durable_op_id,
                        result: Err("TRANSFER_FAILED".into()),
                    });
                }
            }
            _ => {}
        }
        (next, effects)
    }
}

/// Validates that a one-shot request has a valid task id and delay.
pub fn validate_one_shot_request(req: &OneShotSyncRequest) -> Result<(), BackgroundError> {
    if req.task_id.trim().is_empty() || req.task_id.len() > 128 {
        return Err(BackgroundError::InvalidConstraint(
            "task_id must be 1..=128 bytes".into(),
        ));
    }
    if req.min_delay_ms > MAX_SYNC_DURATION_MS as u64 {
        return Err(BackgroundError::InvalidConstraint(format!(
            "min_delay_ms ({}) exceeds maximum {MAX_SYNC_DURATION_MS}",
            req.min_delay_ms,
        )));
    }
    Ok(())
}

/// Validates that a batch of registered constraints honors minimum and maximum bounds.
pub fn validate_sync_registration(reg: &SyncRegistration) -> Result<(), BackgroundError> {
    if reg.task_id.trim().is_empty() || reg.task_id.len() > 128 {
        return Err(BackgroundError::InvalidConstraint(
            "task_id must be 1..=128 bytes".into(),
        ));
    }
    if reg.min_interval_ms < MIN_SYNC_INTERVAL_MS as u64
        || reg.min_interval_ms > MAX_SYNC_DURATION_MS as u64
    {
        return Err(BackgroundError::InvalidConstraint(format!(
            "min_interval_ms ({}) outside valid range {MIN_SYNC_INTERVAL_MS}..={MAX_SYNC_DURATION_MS}",
            reg.min_interval_ms,
        )));
    }
    Ok(())
}

/// Helper summarizing active sync registrations from durable state.
pub fn registered_sync_ids(durable: &Json) -> BTreeMap<String, u64> {
    durable["syncTasks"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(k, v)| (k.clone(), v["minIntervalMs"].as_u64().unwrap_or(0)))
                .collect()
        })
        .unwrap_or_default()
}

/// On Android, a predicate serving only `slice`; elsewhere none.
fn android_only(target: Target, slice: &str) -> Vec<SupportPredicate> {
    if target != Target::Android {
        return vec![];
    }
    vec![SupportPredicate {
        field: SLICE_PREDICATE.into(),
        allowed_values: vec![slice.into()],
    }]
}
