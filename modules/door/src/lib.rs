//! One common runtime door for native modules (LLP 1172.008 E1, E2, E3, E4, E7, E9, E11, E12).
//!
//! All bindings (`double`, `fixture`, `real`) pass through this single door before reaching any
//! provider implementation. The door owns declared-support checks, closure-scoped grants,
//! path/URL argument scopes, origin & user activation, foreground gating, typed argument checks,
//! ordered resource & OS-coordinator leases, subset-bounded reentrancy, lease-free cancellation,
//! generation-stamped callback authority, busy accounting, two-gate view commands, and
//! deterministic `destroy()`.
#![forbid(unsafe_code)]

mod bytes;
pub mod handles;
pub mod lease;
mod reply;
pub mod streams;
pub mod views;

#[cfg(test)]
mod tests;

pub use bytes::ByteArgs;

use exact_engine_api::{DurableCompletion, Recovery};
use exact_grants::{Origin, PathPrefix};
use exact_module_schema::support::{DeclaredSupportStatus, HostSupportTable};
use exact_module_schema::{
    effective_resources, ActivationKind, ExecutionAffinity, GrantSpec, ModuleSchema, OperationDecl,
    RecoveryKind, ResponsePredicate, Target, TypeRef, ViewReplayPolicy,
};
use handles::{HandleId, HandleTable};
use lease::{Admission, HostCoordinatorRegistry, LeaseId, LeaseManager};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet};
use views::{
    DiscardedViewCommand, PublishedSnapshots, ViewCommandGate, ViewCommandIntent, ViewIncarnation,
};

/// Atomic per-package session binding resolved at session open (LLP 1172.008 E12).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Binding {
    Double,
    Fixture,
    Real,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CallOrigin {
    App,
    UserGesture,
    Tool,
    SystemWake,
    Internal,
}

impl CallOrigin {
    /// Whether this origin may carry genuine user activation for interactive prompts/auth UI.
    /// Non-interactive origins (`Tool`, `SystemWake`, `Internal`) are never permitted to open
    /// interactive sessions even if a caller passes `user_activation = true`.
    pub const fn allows_interactive_auth(self) -> bool {
        matches!(self, Self::App | Self::UserGesture)
    }
}

/// Complete OS permission state machine checked by the door (LLP 1172.008 E7, E12).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionState {
    Prompt,
    Granted,
    Denied,
    Restricted,
}

/// Four distinct states returned by capability queries (LLP 1172.008 E7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailabilityState {
    pub declared_support: DeclaredSupportStatus,
    pub linked: bool,
    pub granted: bool,
    pub runtime_ready: bool,
    pub permission: PermissionState,
}

impl AvailabilityState {
    pub fn is_callable(&self) -> bool {
        matches!(
            self.declared_support,
            DeclaredSupportStatus::Supported { .. }
        ) && self.linked
            && self.granted
            && self.runtime_ready
            && self.permission != PermissionState::Denied
            && self.permission != PermissionState::Restricted
    }
}

/// Immutable per-call context passed explicitly to every operation (LLP 1172.008 E3, E9).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallContext {
    pub session_id: u64,
    pub generation: u64,
    pub owner: u64,
    pub request_id: u64,
    pub origin: CallOrigin,
    pub user_activation: bool,
    pub foreground: bool,
    pub parent_lease: Option<LeaseId>,
    pub presentation_id: Option<u64>,
}

/// Mandatory `(session, generation, owner, lease_id)` stamp on outliving callbacks (E4, E9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CallbackAuthority {
    pub session_id: u64,
    pub generation: u64,
    pub owner: u64,
    pub request_id: u64,
    pub lease_id: Option<LeaseId>,
}

/// Closed refusal row code for failed admission `response_predicates` at `deliver` (`LLP 1196` D4).
pub const PROTOCOL_VIOLATION: &str = "protocol.violation";

/// Typed door refusal and runtime failure codes (P13, E2, E4, E7, E9, E11, E12, LLP 1196 D4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DoorError {
    DeclaredRefusal {
        package_id: String,
        reason: String,
    },
    Unlinked {
        package_id: String,
        slice: String,
    },
    GrantDenied {
        capability: String,
    },
    PathScopeDenied {
        capability: String,
        path: String,
    },
    UrlScopeDenied {
        capability: String,
        url: String,
    },
    UserActivationRequired {
        operation: String,
    },
    ForegroundRequired {
        operation: String,
    },
    InvalidArgument {
        field: String,
        reason: String,
    },
    Busy {
        resource: String,
    },
    LeasePending {
        request_id: u64,
    },
    StaleLease {
        lease_id: u64,
    },
    ReentrancyError {
        reason: String,
    },
    Cancelled {
        request_id: u64,
    },
    OverflowError {
        capacity: usize,
    },
    CommitRefused {
        cause: String,
    },
    HandleMismatch {
        reason: String,
    },
    SessionDestroyed {
        session_id: u64,
    },
    SyncMainCallRefused {
        operation: String,
    },
    ProviderFallbackRefused {
        package_id: String,
        reason: String,
    },
    CallbackStale {
        authority: CallbackAuthority,
    },
    DuplicateResolution {
        request_id: u64,
    },
    ProtocolViolation {
        code: String,
        package_id: String,
        operation: String,
        predicate: String,
        reason: String,
    },
    Custom {
        code: String,
        message: String,
    },
}

/// Closed door-alphabet trace event recorded across `double`, `fixture`, and `real` for parity (E12).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DoorTraceEvent {
    CallAdmitted {
        request_id: u64,
        package_id: String,
        operation: String,
        binding: Binding,
        inherited_lease: bool,
    },
    CallRefused {
        request_id: u64,
        package_id: String,
        operation: String,
        error: String,
    },
    CallCompleted {
        request_id: u64,
        package_id: String,
        operation: String,
    },
    CallCancelled {
        request_id: u64,
    },
    CallbackInvoked {
        authority: CallbackAuthority,
        callback_name: String,
    },
    CallbackDroppedStale {
        authority: CallbackAuthority,
        callback_name: String,
    },
    Published {
        package_id: String,
        name: String,
    },
    ViewCommandRecorded {
        command_seq: u64,
        command_name: String,
    },
    ViewCommandDelivered {
        command_seq: u64,
        command_name: String,
    },
    ViewCommandDiscarded {
        command_seq: u64,
        command_name: String,
    },
    DurableIssued {
        operation_id: u64,
        idempotency_key: String,
        recovery: Recovery,
    },
    DurableSettled {
        operation_id: u64,
        ok: bool,
    },
    ActivationDeferredPrewarm {
        package_id: String,
        root_id: String,
    },
    ActivationStarted {
        package_id: String,
        root_id: String,
    },
    BusyStarted {
        token: u64,
        label: String,
    },
    BusyEnded {
        token: u64,
    },
    SessionDestroyed {
        session_id: u64,
    },
}

/// Session-scoped grant table enforced by the door (LLP 1172.008 E11).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionGrants {
    pub capabilities: BTreeSet<String>,
    pub path_prefixes: BTreeMap<String, Vec<PathPrefix>>,
    pub url_origins: BTreeMap<String, Vec<Origin>>,
}

impl SessionGrants {
    pub fn allow_capability(&mut self, name: impl Into<String>) {
        self.capabilities.insert(name.into());
    }

    pub fn allow_path_prefix(&mut self, capability: impl Into<String>, prefix: PathPrefix) {
        self.path_prefixes
            .entry(capability.into())
            .or_default()
            .push(prefix);
    }

    pub fn allow_url_origin(&mut self, capability: impl Into<String>, origin: Origin) {
        self.url_origins
            .entry(capability.into())
            .or_default()
            .push(origin);
    }

    pub fn check_spec(
        &self,
        spec: &GrantSpec,
        args: &BTreeMap<String, Json>,
    ) -> Result<(), DoorError> {
        match spec {
            GrantSpec::Capability { name } => {
                if self.capabilities.contains(name) {
                    Ok(())
                } else {
                    Err(DoorError::GrantDenied {
                        capability: name.clone(),
                    })
                }
            }
            GrantSpec::PathPrefix { capability, arg } => {
                let path = args.get(arg).and_then(Json::as_str).ok_or_else(|| {
                    DoorError::InvalidArgument {
                        field: arg.clone(),
                        reason: "expected path string for granted scope check".into(),
                    }
                })?;
                let allowed = self
                    .path_prefixes
                    .get(capability)
                    .is_some_and(|prefixes| prefixes.iter().any(|p| p.covers(path)));
                if allowed {
                    Ok(())
                } else {
                    Err(DoorError::PathScopeDenied {
                        capability: capability.clone(),
                        path: path.into(),
                    })
                }
            }
            GrantSpec::UrlOrigin { capability, arg } => {
                let raw = args.get(arg).and_then(Json::as_str).ok_or_else(|| {
                    DoorError::InvalidArgument {
                        field: arg.clone(),
                        reason: "expected URL string for granted scope check".into(),
                    }
                })?;
                let parsed = parse_origin(raw).ok_or_else(|| DoorError::UrlScopeDenied {
                    capability: capability.clone(),
                    url: raw.into(),
                })?;
                let allowed = self
                    .url_origins
                    .get(capability)
                    .is_some_and(|origins| origins.contains(&parsed));
                if allowed {
                    Ok(())
                } else {
                    Err(DoorError::UrlScopeDenied {
                        capability: capability.clone(),
                        url: raw.into(),
                    })
                }
            }
        }
    }
}

/// Active call record tracked inside the door for single-resolution and cancellation enforcement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingCall {
    pub context: CallContext,
    pub package_id: String,
    pub provider: String,
    pub operation: String,
    pub args: BTreeMap<String, Json>,
    pub lease: Option<LeaseId>,
    pub durable_op_id: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageSessionBinding {
    pub provider: String,
    pub binding: Binding,
    pub linked_slices: BTreeSet<String>,
    pub runtime_ready: bool,
    pub permission: PermissionState,
}

/// Session-scoped runtime module door (LLP 1172.008 E1–E12, P12 zero global state).
pub struct ModuleDoor {
    pub session_id: u64,
    pub generation: u64,
    pub target: Target,
    pub active_prewarm: bool,
    destroyed: bool,
    next_request_id: u64,
    next_busy_token: u64,
    next_durable_op_id: u64,
    schemas: BTreeMap<String, ModuleSchema>,
    support_table: HostSupportTable,
    bindings: BTreeMap<String, PackageSessionBinding>,
    grants: SessionGrants,
    pub leases: LeaseManager,
    pub views: ViewCommandGate,
    pub snapshots: PublishedSnapshots,
    pub handles: HandleTable,
    pending_calls: BTreeMap<u64, PendingCall>,
    resolved_calls: BTreeSet<u64>,
    active_busy: BTreeMap<u64, String>,
    deferred_boot_roots: Vec<(String, String)>,
    started_roots: BTreeSet<(String, String)>,
    durable_results: BTreeMap<String, DurableCompletion>,
    response_predicates: BTreeMap<(String, String), Vec<ResponsePredicate>>,
    trace: Vec<DoorTraceEvent>,
    /// Optional seeded defect switch for tests (`#[cfg(test)]` only).
    #[cfg(test)]
    pub(crate) seed_allow_double_widen_support: bool,
}

impl ModuleDoor {
    pub fn new(
        session_id: u64,
        generation: u64,
        target: Target,
        schemas: Vec<ModuleSchema>,
        grants: SessionGrants,
        active_prewarm: bool,
    ) -> Result<Self, String> {
        let refs: Vec<&ModuleSchema> = schemas.iter().collect();
        let support_table = HostSupportTable::generate(&refs).map_err(|errs| {
            errs.into_iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("; ")
        })?;
        let schema_map = schemas
            .into_iter()
            .map(|s| (s.package_id.clone(), s))
            .collect();
        Ok(Self {
            session_id,
            generation,
            target,
            active_prewarm,
            destroyed: false,
            next_request_id: 0,
            next_busy_token: 0,
            next_durable_op_id: 0,
            schemas: schema_map,
            support_table,
            bindings: BTreeMap::new(),
            grants,
            leases: LeaseManager::default(),
            views: ViewCommandGate::default(),
            snapshots: PublishedSnapshots::default(),
            handles: HandleTable::default(),
            pending_calls: BTreeMap::new(),
            resolved_calls: BTreeSet::new(),
            active_busy: BTreeMap::new(),
            deferred_boot_roots: Vec::new(),
            started_roots: BTreeSet::new(),
            durable_results: BTreeMap::new(),
            response_predicates: BTreeMap::new(),
            trace: Vec::new(),
            #[cfg(test)]
            seed_allow_double_widen_support: false,
        })
    }

    /// Resolves one package's session binding atomically at session open (never changed mid-session).
    /// When `binding == Binding::Real`, refuses immediately if the target is unsupported rather
    /// than silently falling back to a double (LLP 1172.008 E12).
    pub fn bind_package(
        &mut self,
        package_id: &str,
        provider: &str,
        binding: Binding,
        linked_slices: BTreeSet<String>,
        runtime_ready: bool,
        permission: PermissionState,
    ) -> Result<(), DoorError> {
        if self.bindings.contains_key(package_id) {
            return Err(DoorError::ProviderFallbackRefused {
                package_id: package_id.into(),
                reason: "package binding is atomic per session and cannot change mid-session"
                    .into(),
            });
        }
        if binding == Binding::Real {
            for slice in &linked_slices {
                if let Some(row) =
                    self.support_table
                        .lookup(package_id, provider, slice, self.target)
                {
                    if matches!(row.status, DeclaredSupportStatus::DeclaredRefusal { .. }) {
                        return Err(DoorError::ProviderFallbackRefused {
                            package_id: package_id.into(),
                            reason: format!(
                                "--bind real refused for unsupported target {} without fallback",
                                self.target.as_str()
                            ),
                        });
                    }
                } else {
                    return Err(DoorError::ProviderFallbackRefused {
                        package_id: package_id.into(),
                        reason: format!("unknown slice {slice:?} on provider {provider:?}"),
                    });
                }
            }
        }
        self.bindings.insert(
            package_id.into(),
            PackageSessionBinding {
                provider: provider.into(),
                binding,
                linked_slices,
                runtime_ready,
                permission,
            },
        );
        Ok(())
    }

    pub fn binding_of(&self, package_id: &str) -> Option<&PackageSessionBinding> {
        self.bindings.get(package_id)
    }

    /// Unified availability check across `double`, `fixture`, and `real` (LLP 1172.008 E7, E11).
    /// Declared support in `HostSupportTable` is an immutable upper bound that neither doubles
    /// nor harness preferences can widen.
    pub fn availability(
        &self,
        package_id: &str,
        slice: &str,
        options: &BTreeMap<String, String>,
    ) -> AvailabilityState {
        let Some(pkg_bind) = self.bindings.get(package_id) else {
            return AvailabilityState {
                declared_support: DeclaredSupportStatus::DeclaredRefusal {
                    reason: "package not bound in session".into(),
                },
                linked: false,
                granted: false,
                runtime_ready: false,
                permission: PermissionState::Denied,
            };
        };
        let declared_support = match self.support_table.evaluate_declared_support(
            package_id,
            &pkg_bind.provider,
            slice,
            self.target,
            options,
        ) {
            Ok(()) => self
                .support_table
                .lookup(package_id, &pkg_bind.provider, slice, self.target)
                .map(|r| r.status.clone())
                .unwrap_or(DeclaredSupportStatus::DeclaredRefusal {
                    reason: "missing support row".into(),
                }),
            Err(reason) => DeclaredSupportStatus::DeclaredRefusal { reason },
        };
        #[cfg(test)]
        let declared_support =
            if self.seed_allow_double_widen_support && pkg_bind.binding == Binding::Double {
                DeclaredSupportStatus::Supported {
                    binding: "seeded-double-override".into(),
                }
            } else {
                declared_support
            };
        let linked = pkg_bind.linked_slices.contains(slice);
        let granted = self
            .schemas
            .get(package_id)
            .and_then(|s| s.slice(slice))
            .is_some_and(|sl| {
                sl.grants
                    .iter()
                    .all(|g| self.grants.check_spec(g, &BTreeMap::new()).is_ok())
            });
        AvailabilityState {
            declared_support,
            linked,
            granted,
            runtime_ready: pkg_bind.runtime_ready,
            permission: pkg_bind.permission,
        }
    }

    /// Evaluates opted-in activation roots at launch, deferring `Boot` roots past iOS
    /// `ActivePrewarm=1` unless declared `prewarm_safe: true` (LLP 1172.008 E1).
    pub fn run_opted_in_activations(&mut self, opted_in: &[(String, String)]) {
        for (pkg, root_id) in opted_in {
            let Some(schema) = self.schemas.get(pkg) else {
                continue;
            };
            let Some(root) = schema.activation_roots.iter().find(|r| r.id == *root_id) else {
                continue;
            };
            let defer = self.active_prewarm
                && self.target == Target::Ios
                && root.kind == ActivationKind::Boot
                && !root.prewarm_safe;
            if defer {
                self.deferred_boot_roots
                    .push((pkg.clone(), root_id.clone()));
                self.trace.push(DoorTraceEvent::ActivationDeferredPrewarm {
                    package_id: pkg.clone(),
                    root_id: root_id.clone(),
                });
            } else {
                self.started_roots.insert((pkg.clone(), root_id.clone()));
                self.trace.push(DoorTraceEvent::ActivationStarted {
                    package_id: pkg.clone(),
                    root_id: root_id.clone(),
                });
            }
        }
    }

    /// Ends `ActivePrewarm=1` (first scene, foreground, or wake) and starts deferred boot roots (E1).
    pub fn end_prewarm(&mut self) -> Vec<(String, String)> {
        self.active_prewarm = false;
        let to_start = std::mem::take(&mut self.deferred_boot_roots);
        for (pkg, root_id) in &to_start {
            self.started_roots.insert((pkg.clone(), root_id.clone()));
            self.trace.push(DoorTraceEvent::ActivationStarted {
                package_id: pkg.clone(),
                root_id: root_id.clone(),
            });
        }
        to_start
    }

    pub fn is_activation_started(&self, package_id: &str, root_id: &str) -> bool {
        self.started_roots
            .contains(&(package_id.into(), root_id.into()))
    }

    /// Admits an operation call through the single common door before any provider executes (E2, E3, E7, E11, E12).
    #[allow(clippy::too_many_arguments)]
    pub fn admit_call(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        package_id: &str,
        operation_name: &str,
        args: &BTreeMap<String, Json>,
        owner: u64,
        origin: CallOrigin,
        user_activation: bool,
        foreground: bool,
        from_owner_sync: bool,
        parent_lease: Option<LeaseId>,
        presentation_id: Option<u64>,
    ) -> Result<(CallContext, Admission), DoorError> {
        let call = (package_id, operation_name, args, &[] as &ByteArgs);
        let gates = (user_activation, foreground, from_owner_sync);
        self.admit_traced(
            coordinators,
            call,
            owner,
            origin,
            gates,
            parent_lease,
            presentation_id,
        )
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(crate) fn admit_traced(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        (package_id, operation_name, args, bytes): (&str, &str, &BTreeMap<String, Json>, &ByteArgs),
        owner: u64,
        origin: CallOrigin,
        (user_activation, foreground, from_owner_sync): (bool, bool, bool),
        parent_lease: Option<LeaseId>,
        presentation_id: Option<u64>,
    ) -> Result<(CallContext, Admission), DoorError> {
        if self.destroyed {
            return Err(DoorError::SessionDestroyed {
                session_id: self.session_id,
            });
        }
        self.next_request_id += 1;
        let request_id = self.next_request_id;

        let res = self.admit_call_inner(
            coordinators,
            request_id,
            package_id,
            operation_name,
            args,
            bytes,
            owner,
            origin,
            user_activation,
            foreground,
            from_owner_sync,
            parent_lease,
            presentation_id,
        );
        if let Err(ref err) = res {
            self.trace.push(DoorTraceEvent::CallRefused {
                request_id,
                package_id: package_id.into(),
                operation: operation_name.into(),
                error: format!("{err:?}"),
            });
        }
        res
    }

    #[allow(clippy::too_many_arguments)]
    fn admit_call_inner(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        request_id: u64,
        package_id: &str,
        operation_name: &str,
        args: &BTreeMap<String, Json>,
        bytes: &ByteArgs,
        owner: u64,
        origin: CallOrigin,
        user_activation: bool,
        foreground: bool,
        from_owner_sync: bool,
        parent_lease: Option<LeaseId>,
        presentation_id: Option<u64>,
    ) -> Result<(CallContext, Admission), DoorError> {
        let schema = self
            .schemas
            .get(package_id)
            .ok_or_else(|| DoorError::Unlinked {
                package_id: package_id.into(),
                slice: "*".into(),
            })?
            .clone();
        let op = schema
            .operations
            .iter()
            .find(|o| o.name == operation_name)
            .ok_or_else(|| DoorError::InvalidArgument {
                field: "operation".into(),
                reason: format!("unknown operation {operation_name:?} in {package_id}"),
            })?;

        if from_owner_sync && op.affinity == ExecutionAffinity::Main {
            return Err(DoorError::SyncMainCallRefused {
                operation: operation_name.into(),
            });
        }

        let pkg_bind = self
            .bindings
            .get(package_id)
            .ok_or_else(|| DoorError::Unlinked {
                package_id: package_id.into(),
                slice: op.slice.clone(),
            })?
            .clone();

        // 1. Declared support (immutable upper bound across double, fixture, real).
        let avail = self.availability(package_id, &op.slice, &BTreeMap::new());
        if let DeclaredSupportStatus::DeclaredRefusal { reason } = avail.declared_support {
            return Err(DoorError::DeclaredRefusal {
                package_id: package_id.into(),
                reason,
            });
        }
        if !avail.linked {
            return Err(DoorError::Unlinked {
                package_id: package_id.into(),
                slice: op.slice.clone(),
            });
        }

        // 2. Closure-scoped slice grants + operation parameter-scoped grants (E11).
        if let Some(slice_decl) = schema.slice(&op.slice) {
            for g in &slice_decl.grants {
                self.grants.check_spec(g, args)?;
            }
        }
        for g in &op.grants {
            self.grants.check_spec(g, args)?;
        }

        // 3. User activation, interactive origin, and foreground gating (E12).
        if op.requires_user_activation && (!user_activation || !origin.allows_interactive_auth()) {
            return Err(DoorError::UserActivationRequired {
                operation: operation_name.into(),
            });
        }
        if op.requires_foreground && !foreground {
            return Err(DoorError::ForegroundRequired {
                operation: operation_name.into(),
            });
        }

        // 4. Typed argument validation (range, finiteness, enum membership, max_bytes, E3).
        validate_operation_args(&schema, op, args, bytes)?;

        // 5. Globally ordered resource + OS-coordinator reservations & 4-way reentrancy (E2).
        let resources = effective_resources(&schema, op);
        let allowed_reentrant_ops: BTreeSet<String> = op
            .callbacks
            .iter()
            .flat_map(|cb| cb.allowed_reentrant_ops.iter().cloned())
            .collect();
        let admission = self.leases.admit(
            coordinators,
            self.session_id,
            request_id,
            operation_name,
            &resources,
            op.contention,
            op.retain_lease_across_callbacks,
            allowed_reentrant_ops,
            parent_lease,
        )?;

        let lease = match admission {
            Admission::Acquired(l) | Admission::Inherited(l) => Some(l),
            Admission::Queued(_) => None,
        };
        let context = CallContext {
            session_id: self.session_id,
            generation: self.generation,
            owner,
            request_id,
            origin,
            user_activation,
            foreground,
            parent_lease,
            presentation_id,
        };
        let durable_op_id = op.durable.map(|_| {
            self.next_durable_op_id += 1;
            self.next_durable_op_id
        });
        if let (Some(op_id), Some(recovery)) = (durable_op_id, op.durable) {
            let rec = match recovery {
                RecoveryKind::Idempotent => Recovery::Idempotent,
                RecoveryKind::Unknown => Recovery::Unknown,
            };
            self.trace.push(DoorTraceEvent::DurableIssued {
                operation_id: op_id,
                idempotency_key: format!("{package_id}:{operation_name}:{request_id}"),
                recovery: rec,
            });
        }

        self.pending_calls.insert(
            request_id,
            PendingCall {
                context: context.clone(),
                package_id: package_id.into(),
                provider: pkg_bind.provider.clone(),
                operation: operation_name.into(),
                args: args.clone(),
                lease,
                durable_op_id,
            },
        );
        self.trace.push(DoorTraceEvent::CallAdmitted {
            request_id,
            package_id: package_id.into(),
            operation: operation_name.into(),
            binding: pkg_bind.binding,
            inherited_lease: matches!(admission, Admission::Inherited(_)),
        });
        Ok((context, admission))
    }

    /// Cancels a call immediately without acquiring any held resource lease (LLP 1172.008 E2, E9).
    /// A queued call leaves the queue. A call that already holds a lease, including one granted
    /// from the queue that its host has not yet run, releases it here: a cancelled call is
    /// never completed, so nothing else would. Returns the queued calls that release wakes,
    /// as `complete_call` does; the caller runs them.
    pub fn cancel_call(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        request_id: u64,
    ) -> Vec<(u64, LeaseId)> {
        self.leases.cancel_without_lease(request_id);
        let held = self
            .pending_calls
            .remove(&request_id)
            .and_then(|call| call.lease);
        self.trace
            .push(DoorTraceEvent::CallCancelled { request_id });
        match held {
            Some(lease) => self.release_lease(coordinators, lease, false),
            None => Vec::new(),
        }
    }

    /// Releases `lease` and hands each lease it frees to the queued call it was granted to.
    fn release_lease(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        lease: LeaseId,
        mutated: bool,
    ) -> Vec<(u64, LeaseId)> {
        let mut woken = Vec::new();
        for (_, req_id, new_lease) in self.leases.release(coordinators, lease, mutated) {
            if let Some(pending) = self.pending_calls.get_mut(&req_id) {
                pending.lease = Some(new_lease);
            }
            woken.push((req_id, new_lease));
        }
        woken
    }

    /// Creates a stamped callback authority handle bound to `(session, generation, owner, lease_id)` (E4, E9).
    pub fn issue_callback_authority(&self, request_id: u64) -> Option<CallbackAuthority> {
        let call = self.pending_calls.get(&request_id)?;
        let retained_lease = call.lease.filter(|&l| {
            self.schemas
                .get(&call.package_id)
                .and_then(|s| s.operations.iter().find(|o| o.name == call.operation))
                .is_some_and(|o| o.retain_lease_across_callbacks)
                && self.leases.is_active(l)
        });
        Some(CallbackAuthority {
            session_id: call.context.session_id,
            generation: call.context.generation,
            owner: call.context.owner,
            request_id,
            lease_id: retained_lease,
        })
    }

    /// Validates an incoming outliving callback against `(session, generation, owner)` and active call.
    /// Stale callbacks are dropped and journaled (LLP 1172.008 E9).
    pub fn deliver_callback(
        &mut self,
        authority: CallbackAuthority,
        callback_name: &str,
    ) -> Result<(), DoorError> {
        let valid = !self.destroyed
            && authority.session_id == self.session_id
            && authority.generation == self.generation
            && !self.leases.is_cancelled(authority.request_id)
            && self.pending_calls.contains_key(&authority.request_id);
        if valid {
            self.trace.push(DoorTraceEvent::CallbackInvoked {
                authority,
                callback_name: callback_name.into(),
            });
            Ok(())
        } else {
            self.trace.push(DoorTraceEvent::CallbackDroppedStale {
                authority,
                callback_name: callback_name.into(),
            });
            Err(DoorError::CallbackStale { authority })
        }
    }

    /// Records a durable completion keyed by idempotency key so checkpoint/crash replay
    /// returns the recorded outcome without re-emitting (LLP 1172.008 E12, LLP 1172.009 E15).
    pub fn settle_durable(
        &mut self,
        operation_id: u64,
        idempotency_key: impl Into<String>,
        completion: DurableCompletion,
    ) {
        let ok = completion.outcome.is_ok();
        self.durable_results
            .insert(idempotency_key.into(), completion);
        self.trace
            .push(DoorTraceEvent::DurableSettled { operation_id, ok });
    }

    pub fn lookup_durable(&self, idempotency_key: &str) -> Option<&DurableCompletion> {
        self.durable_results.get(idempotency_key)
    }

    /// Busy accounting (`context.busy(label)`): `clock data` awaits active busy tokens without firing timers (E9).
    pub fn begin_busy(&mut self, label: impl Into<String>) -> u64 {
        self.next_busy_token += 1;
        let token = self.next_busy_token;
        let label = label.into();
        self.active_busy.insert(token, label.clone());
        self.trace
            .push(DoorTraceEvent::BusyStarted { token, label });
        token
    }

    pub fn end_busy(&mut self, token: u64) -> bool {
        let existed = self.active_busy.remove(&token).is_some();
        if existed {
            self.trace.push(DoorTraceEvent::BusyEnded { token });
        }
        existed
    }

    pub fn has_runnable_busy_work(&self) -> bool {
        !self.active_busy.is_empty()
    }

    /// Records a published value staged for the next turn snapshot (E2).
    pub fn publish_value(&mut self, package_id: &str, name: &str, value: Json) {
        self.snapshots.publish(package_id, name, value);
        self.trace.push(DoorTraceEvent::Published {
            package_id: package_id.into(),
            name: name.into(),
        });
    }

    /// Records and traces a Gate-1 `view.send(cmd)` intent at commit acceptance (E4, E12).
    pub fn record_view_command(
        &mut self,
        commit_accepted: bool,
        target: ViewIncarnation,
        required_mount_revision: u64,
        command_name: &str,
        payload: Json,
        replay: ViewReplayPolicy,
    ) -> Option<ViewCommandIntent> {
        let intent = self.views.record_on_commit(
            commit_accepted,
            target,
            required_mount_revision,
            command_name,
            payload,
            replay,
        )?;
        self.trace.push(DoorTraceEvent::ViewCommandRecorded {
            command_seq: intent.command_seq,
            command_name: intent.command_name.clone(),
        });
        Some(intent)
    }

    /// Releases Gate-2 view commands at mount-revision acknowledgement and logs delivery (E4).
    pub fn acknowledge_view_mount(
        &mut self,
        target: ViewIncarnation,
        acknowledged_revision: u64,
    ) -> Vec<ViewCommandIntent> {
        let delivered = self
            .views
            .acknowledge_mount_revision(target, acknowledged_revision);
        for cmd in &delivered {
            self.trace.push(DoorTraceEvent::ViewCommandDelivered {
                command_seq: cmd.command_seq,
                command_name: cmd.command_name.clone(),
            });
        }
        delivered
    }

    pub fn retire_view(&mut self, target: ViewIncarnation) -> Vec<DiscardedViewCommand> {
        let discarded = self.views.retire_incarnation(target);
        for d in &discarded {
            self.trace.push(DoorTraceEvent::ViewCommandDiscarded {
                command_seq: d.command_seq,
                command_name: d.command_name.clone(),
            });
        }
        discarded
    }

    /// Deterministic teardown (`destroy()`): releases all leases, coordinators, handles, and
    /// rejects any subsequent calls or stale callbacks on this session (LLP 1172.008 E9).
    pub fn destroy(&mut self, coordinators: &mut HostCoordinatorRegistry) -> Vec<HandleId> {
        self.destroyed = true;
        self.pending_calls.clear();
        self.active_busy.clear();
        self.leases.destroy_session(coordinators, self.session_id);
        let released_handles = self.handles.destroy_session(self.session_id);
        self.trace.push(DoorTraceEvent::SessionDestroyed {
            session_id: self.session_id,
        });
        released_handles
    }

    pub fn advance_generation(&mut self) {
        self.generation += 1;
    }

    /// Retires a call still pending from an earlier generation of this session: removes it and
    /// releases its lease, or takes it out of the lease queue if it is still waiting, so a caller whose generation has passed cannot strand later calls.
    /// Returns false, and changes nothing, for a call of the current generation or one that is
    /// no longer pending (LLP 1172.008 E9).
    pub fn retire_stale_call(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        request_id: u64,
    ) -> bool {
        let stale = self
            .pending_calls
            .get(&request_id)
            .is_some_and(|call| call.context.generation < self.generation);
        if !stale {
            return false;
        }
        let Some(call) = self.pending_calls.remove(&request_id) else {
            return false;
        };
        self.resolved_calls.insert(request_id);
        match call.lease {
            Some(lease) => {
                self.release_lease(coordinators, lease, false);
            }
            // A call still queued for its lease leaves the queue, so it is never granted one.
            None => {
                self.leases.cancel_without_lease(request_id);
            }
        }
        self.trace
            .push(DoorTraceEvent::CallCancelled { request_id });
        true
    }

    pub fn is_destroyed(&self) -> bool {
        self.destroyed
    }

    pub fn pending_call_count(&self) -> usize {
        self.pending_calls.len()
    }

    /// The admitted call until it completes, is cancelled, or its session is destroyed.
    pub fn pending_call(&self, request_id: u64) -> Option<&PendingCall> {
        self.pending_calls.get(&request_id)
    }

    /// Whether `request_id` is a live call holding `lease`: a woken waiter its host has
    /// neither run nor cancelled. A woken entry that fails this needs no runner.
    pub fn holds_grant(&self, request_id: u64, lease: LeaseId) -> bool {
        self.pending_calls
            .get(&request_id)
            .is_some_and(|call| call.lease == Some(lease))
    }

    /// Hosts that finish consuming a batch can release its trace without closing the session.
    pub fn clear_trace(&mut self) {
        self.trace.clear();
    }

    pub fn trace(&self) -> &[DoorTraceEvent] {
        &self.trace
    }
}

fn validate_operation_args(
    schema: &ModuleSchema,
    op: &OperationDecl,
    args: &BTreeMap<String, Json>,
    bytes: &ByteArgs,
) -> Result<(), DoorError> {
    bytes::validate_byte_args(op, args, bytes)?;
    for field in op
        .args
        .iter()
        .filter(|f| !bytes.iter().any(|(n, _)| *n == f.name))
    {
        let Some(val) = args.get(&field.name) else {
            if field.optional {
                continue;
            }
            return Err(DoorError::InvalidArgument {
                field: field.name.clone(),
                reason: "missing required argument".into(),
            });
        };
        if val.is_null() && field.optional {
            continue;
        }
        validate_json_value(schema, &field.name, &field.ty, val)?;
    }
    Ok(())
}

fn validate_json_value(
    schema: &ModuleSchema,
    field: &str,
    ty: &TypeRef,
    val: &Json,
) -> Result<(), DoorError> {
    match ty {
        TypeRef::Unit => Ok(()),
        TypeRef::Bool => val
            .as_bool()
            .map(|_| ())
            .ok_or_else(|| DoorError::InvalidArgument {
                field: field.into(),
                reason: "expected bool".into(),
            }),
        TypeRef::Int { min, max } => {
            let n = val.as_i64().ok_or_else(|| DoorError::InvalidArgument {
                field: field.into(),
                reason: "expected integer".into(),
            })?;
            if let Some(lo) = min {
                if n < *lo {
                    return Err(DoorError::InvalidArgument {
                        field: field.into(),
                        reason: format!("{n} is below minimum {lo}"),
                    });
                }
            }
            if let Some(hi) = max {
                if n > *hi {
                    return Err(DoorError::InvalidArgument {
                        field: field.into(),
                        reason: format!("{n} is above maximum {hi}"),
                    });
                }
            }
            Ok(())
        }
        TypeRef::Float { min, max } => {
            let n = val.as_f64().ok_or_else(|| DoorError::InvalidArgument {
                field: field.into(),
                reason: "expected finite number".into(),
            })?;
            if !n.is_finite() {
                return Err(DoorError::InvalidArgument {
                    field: field.into(),
                    reason: "must be finite".into(),
                });
            }
            if let Some(lo) = min {
                if n < *lo {
                    return Err(DoorError::InvalidArgument {
                        field: field.into(),
                        reason: format!("{n} is below minimum {lo}"),
                    });
                }
            }
            if let Some(hi) = max {
                if n > *hi {
                    return Err(DoorError::InvalidArgument {
                        field: field.into(),
                        reason: format!("{n} is above maximum {hi}"),
                    });
                }
            }
            Ok(())
        }
        TypeRef::String { max_bytes } => {
            let s = val.as_str().ok_or_else(|| DoorError::InvalidArgument {
                field: field.into(),
                reason: "expected string".into(),
            })?;
            if let Some(limit) = max_bytes {
                if s.len() > *limit as usize {
                    return Err(DoorError::InvalidArgument {
                        field: field.into(),
                        reason: format!("string length {} exceeds max_bytes {limit}", s.len()),
                    });
                }
            }
            Ok(())
        }
        TypeRef::Option { inner } => {
            if val.is_null() {
                Ok(())
            } else {
                validate_json_value(schema, field, inner, val)
            }
        }
        TypeRef::List { item, max_len } => {
            let arr = val.as_array().ok_or_else(|| DoorError::InvalidArgument {
                field: field.into(),
                reason: "expected list".into(),
            })?;
            if let Some(limit) = max_len {
                if arr.len() > *limit as usize {
                    return Err(DoorError::InvalidArgument {
                        field: field.into(),
                        reason: format!("list length {} exceeds max_len {limit}", arr.len()),
                    });
                }
            }
            for elem in arr {
                validate_json_value(schema, field, item, elem)?;
            }
            Ok(())
        }
        TypeRef::Named { name } => {
            if let Some(e) = schema.enums.iter().find(|e| e.name == *name) {
                let s = val.as_str().ok_or_else(|| DoorError::InvalidArgument {
                    field: field.into(),
                    reason: format!("expected enum {name} string"),
                })?;
                if !e.members.iter().any(|m| m == s) {
                    return Err(DoorError::InvalidArgument {
                        field: field.into(),
                        reason: format!("{s:?} is not a member of enum {name}"),
                    });
                }
                return Ok(());
            }
            if let Some(shape) = schema.shapes.iter().find(|s| s.name == *name) {
                let obj = val.as_object().ok_or_else(|| DoorError::InvalidArgument {
                    field: field.into(),
                    reason: format!("expected object for shape {name}"),
                })?;
                for f in &shape.fields {
                    match obj.get(&f.name) {
                        Some(v) if !(v.is_null() && f.optional) => {
                            validate_json_value(schema, &format!("{field}.{}", f.name), &f.ty, v)?;
                        }
                        None if !f.optional => {
                            return Err(DoorError::InvalidArgument {
                                field: format!("{field}.{}", f.name),
                                reason: "missing required field".into(),
                            });
                        }
                        _ => {}
                    }
                }
                return Ok(());
            }
            Ok(())
        }
        TypeRef::Bytes { max_bytes } => {
            let arr = val.as_array().ok_or_else(|| DoorError::InvalidArgument {
                field: field.into(),
                reason: "expected byte array".into(),
            })?;
            if let Some(limit) = max_bytes {
                if arr.len() > *limit as usize {
                    return Err(DoorError::InvalidArgument {
                        field: field.into(),
                        reason: format!("byte length {} exceeds max_bytes {limit}", arr.len()),
                    });
                }
            }
            Ok(())
        }
        TypeRef::Handle { .. } => {
            val.as_u64()
                .map(|_| ())
                .ok_or_else(|| DoorError::InvalidArgument {
                    field: field.into(),
                    reason: "expected handle id".into(),
                })
        }
    }
}

fn parse_origin(url: &str) -> Option<Origin> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() {
        return None;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()?),
        None => (
            authority,
            match scheme.to_ascii_lowercase().as_str() {
                "http" | "ws" => 80,
                "https" | "wss" => 443,
                _ => return None,
            },
        ),
    };
    Some(Origin::new(scheme, host, port))
}
