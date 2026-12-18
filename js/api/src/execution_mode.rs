//! Single authoritative E14 execution-mode globals table shared across Web and `ibex3`
//! (`LLP 1209.001` D1, `LLP 1172.005` E14, `P11`/`P15`).

/// The four Exact 3 JavaScript execution modes (`LLP 1209.001` D1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExecutionMode {
    /// Mode 1: Stateless v1 call (`LLP 1198` D3) — fresh/reset realm per call, no network/timers.
    StatelessCall,
    /// Mode 2: Stateful data actor (`LLP 1192` D1) — isolated runtime per session/account epoch.
    StatefulActor,
    /// Mode 3: Build / SSR bake (`render=build`) — pure deterministic subset; clock/entropy taints.
    BuildBake,
    /// Mode 4: Driven verification (`exact verify --seed`) — deterministic seekable clock/entropy/timers.
    DrivenVerify,
}

/// Access policy for one global identifier in a given [`ExecutionMode`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GlobalAccess {
    /// The mode allows access without a grant. Builds must still check that
    /// the target supplies the built-in (LLP 1172.005 E14).
    Allowed,
    /// Available through a marked host door; any read taints `BuildBake` (`render=build` refuses).
    MarkedTaintsBuild,
    /// Available only when explicitly declared in `app.json` (zero unused cost, P9).
    OptInManifest,
    /// Available only when the corresponding network/capability grant is declared.
    GrantChecked,
    /// Strictly absent or fail-closed (`typeof name === "undefined"` or refusal).
    Forbidden,
}

/// Optional `crypto.subtle` algorithm groups (`LLP 1209.001` D1, P9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SubtleCryptoGroup {
    HashMac,
    SymmetricAead,
    AsymmetricSign,
}

/// One row of the authoritative E14 execution-mode globals table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlobalRule {
    pub name: &'static str,
    pub stateless: GlobalAccess,
    pub actor: GlobalAccess,
    pub build_bake: GlobalAccess,
    pub driven_verify_stateless: GlobalAccess,
    pub driven_verify_actor: GlobalAccess,
}

impl GlobalRule {
    pub const fn access(self, mode: ExecutionMode, actor_context: bool) -> GlobalAccess {
        match mode {
            ExecutionMode::StatelessCall => self.stateless,
            ExecutionMode::StatefulActor => self.actor,
            ExecutionMode::BuildBake => self.build_bake,
            ExecutionMode::DrivenVerify => {
                if actor_context {
                    self.driven_verify_actor
                } else {
                    self.driven_verify_stateless
                }
            }
        }
    }
}

use GlobalAccess::{Allowed, Forbidden, GrantChecked, MarkedTaintsBuild, OptInManifest};

/// Authoritative E14 globals matrix (`LLP 1209.001` D1).
pub const EXECUTION_MODE_GLOBALS: &[GlobalRule] = &[
    // Core WinterTC stateless utilities
    GlobalRule {
        name: "URL",
        stateless: Allowed,
        actor: Allowed,
        build_bake: Allowed,
        driven_verify_stateless: Allowed,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "URLSearchParams",
        stateless: Allowed,
        actor: Allowed,
        build_bake: Allowed,
        driven_verify_stateless: Allowed,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "TextEncoder",
        stateless: Allowed,
        actor: Allowed,
        build_bake: Allowed,
        driven_verify_stateless: Allowed,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "TextDecoder",
        stateless: Allowed,
        actor: Allowed,
        build_bake: Allowed,
        driven_verify_stateless: Allowed,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "structuredClone",
        stateless: Allowed,
        actor: Allowed,
        build_bake: Allowed,
        driven_verify_stateless: Allowed,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "queueMicrotask",
        stateless: Allowed,
        actor: Allowed,
        build_bake: Allowed,
        driven_verify_stateless: Allowed,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "AbortSignal",
        stateless: Allowed,
        actor: Allowed,
        build_bake: Allowed,
        driven_verify_stateless: Allowed,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "EventTarget",
        stateless: Allowed,
        actor: Allowed,
        build_bake: Allowed,
        driven_verify_stateless: Allowed,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "console",
        stateless: Allowed,
        actor: Allowed,
        build_bake: Allowed,
        driven_verify_stateless: Allowed,
        driven_verify_actor: Allowed,
    },
    // Native app bytecode needs an Intl provider for more than a feature probe.
    GlobalRule {
        name: "Intl",
        stateless: Allowed,
        actor: Allowed,
        build_bake: Allowed,
        driven_verify_stateless: Allowed,
        driven_verify_actor: Allowed,
    },
    // Marked clock & entropy doors (deterministic under DrivenVerify, taint BuildBake)
    GlobalRule {
        name: "Date",
        stateless: MarkedTaintsBuild,
        actor: MarkedTaintsBuild,
        build_bake: MarkedTaintsBuild,
        driven_verify_stateless: Allowed,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "performance",
        stateless: MarkedTaintsBuild,
        actor: MarkedTaintsBuild,
        build_bake: MarkedTaintsBuild,
        driven_verify_stateless: Allowed,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "crypto",
        stateless: MarkedTaintsBuild,
        actor: MarkedTaintsBuild,
        build_bake: MarkedTaintsBuild,
        driven_verify_stateless: Allowed,
        driven_verify_actor: Allowed,
    },
    // Opt-in manifest utilities (P9)
    GlobalRule {
        name: "Buffer",
        stateless: OptInManifest,
        actor: OptInManifest,
        build_bake: OptInManifest,
        driven_verify_stateless: OptInManifest,
        driven_verify_actor: OptInManifest,
    },
    // Mode 2 actor-only I/O & timers
    GlobalRule {
        name: "fetch",
        stateless: Forbidden,
        actor: GrantChecked,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: GrantChecked,
    },
    GlobalRule {
        name: "Headers",
        stateless: Forbidden,
        actor: Allowed,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "Request",
        stateless: Forbidden,
        actor: Allowed,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "Response",
        stateless: Forbidden,
        actor: Allowed,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "ReadableStream",
        stateless: Forbidden,
        actor: Allowed,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "Blob",
        stateless: Forbidden,
        actor: Allowed,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "File",
        stateless: Forbidden,
        actor: Allowed,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "FormData",
        stateless: Forbidden,
        actor: Allowed,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "WebSocket",
        stateless: Forbidden,
        actor: GrantChecked,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: GrantChecked,
    },
    GlobalRule {
        name: "EventSource",
        stateless: Forbidden,
        actor: GrantChecked,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: GrantChecked,
    },
    GlobalRule {
        name: "setTimeout",
        stateless: Forbidden,
        actor: Allowed,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "clearTimeout",
        stateless: Forbidden,
        actor: Allowed,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "setInterval",
        stateless: Forbidden,
        actor: Allowed,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Allowed,
    },
    GlobalRule {
        name: "clearInterval",
        stateless: Forbidden,
        actor: Allowed,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Allowed,
    },
    // Permanently forbidden across all modes (no global process shim, no eval/Function, no raw ambient web APIs)
    GlobalRule {
        name: "process",
        stateless: Forbidden,
        actor: Forbidden,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Forbidden,
    },
    GlobalRule {
        name: "eval",
        stateless: Forbidden,
        actor: Forbidden,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Forbidden,
    },
    GlobalRule {
        name: "Function",
        stateless: Forbidden,
        actor: Forbidden,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Forbidden,
    },
    GlobalRule {
        name: "XMLHttpRequest",
        stateless: Forbidden,
        actor: Forbidden,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Forbidden,
    },
    GlobalRule {
        name: "indexedDB",
        stateless: Forbidden,
        actor: Forbidden,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Forbidden,
    },
    GlobalRule {
        name: "caches",
        stateless: Forbidden,
        actor: Forbidden,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Forbidden,
    },
    GlobalRule {
        name: "importScripts",
        stateless: Forbidden,
        actor: Forbidden,
        build_bake: Forbidden,
        driven_verify_stateless: Forbidden,
        driven_verify_actor: Forbidden,
    },
];

/// Ambient browser Worker globals that MUST be scrubbed before executing app JS
/// (`LLP 1209.001` D2).
pub const SCRUBBED_WEB_WORKER_GLOBALS: &[&str] = &[
    "fetch",
    "WebSocket",
    "EventSource",
    "XMLHttpRequest",
    "indexedDB",
    "caches",
    "importScripts",
    "process",
];

/// Looks up the authoritative E14 access policy for `global_name`.
pub fn global_access(global_name: &str, mode: ExecutionMode, actor_context: bool) -> GlobalAccess {
    EXECUTION_MODE_GLOBALS
        .iter()
        .find(|row| row.name == global_name)
        .map_or(GlobalAccess::Forbidden, |row| {
            row.access(mode, actor_context)
        })
}

#[cfg(test)]
#[path = "execution_mode_tests.rs"]
mod tests;
