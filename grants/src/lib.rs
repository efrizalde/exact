//! The authority model: carried, not inferred.
//!
//! Ibex's design record 0067 R2 binds a capability grant to the identity of the binding a
//! module was handed at instantiation. Nothing here inspects a call stack,
//! because nothing in Ibex 2 is permitted to.
//!
//! Under D1 and D2 the binary question — *may this module reach the network at
//! all?* — is answered structurally: a module that was not injected `fetch`
//! has no expression that evaluates to one. So what lives here is only the
//! **parameterized** half of Ibex's design record 0059.000 §4: the per-family questions asked
//! against a grant the caller already provably holds (Ibex's design record 0067 §2 keeps the
//! current list).
//!
//! This is pure Rust and needs no engine, which is why it is the first thing
//! built.
//!
//! @ref Ibex's design record 0067 — the parameterized questions the boundary asks
//! @ref Ibex's design record 0059.000 — the six capabilities and their granularity

use std::collections::BTreeSet;
mod local;
pub mod policy;
mod presence;
pub mod process;
pub mod sha256;
pub mod subsumes;
mod windows_path;
pub use local::{is_cloud_metadata, is_local_network, is_service_type, DEVELOPMENT, LOCAL_NETWORK};
pub use presence::{
    line_presence, presence_words, Policy, Presence, PLATFORM_WORDS, PRESENCE_PREFIX,
};
pub use windows_path::WindowsPath;

/// An origin, for the two network capabilities.
///
/// Compared by exact tuple equality. Two patterns are their own grant
/// kinds, so an exact grant never matches as a pattern: either network family
/// may name every host under one domain, such as `https://*.host.example` or
/// `wss://*.host.example`, or every origin of one scheme, such as `https:`
/// (a CSP scheme source; `FetchScheme`, `WebSocketScheme`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Origin {
    pub scheme: String,
    pub host: String,
    pub port: u16,
}

impl Origin {
    pub fn new(scheme: &str, host: &str, port: u16) -> Self {
        // Scheme and host are case-insensitive per RFC 3986; normalize once at
        // construction so comparison is a plain equality test everywhere else.
        Self {
            scheme: scheme.to_ascii_lowercase(),
            host: host.to_ascii_lowercase(),
            port,
        }
    }
}

/// A filesystem subtree, for `fs.read` and `fs.write`.
///
/// Paths are compared by **whole components**. A prefix grant on `/sandbox/root`
/// must not admit `/sandbox/root2`, which a naive string `starts_with` would —
/// that is the standard way a per-prefix grant turns into a wider one than
/// anybody wrote down.
///
/// Paths reaching here are expected to be already resolved through the virtual
/// filesystem namespace (Ibex's design record 0059.000 §3.11), so `..` has no meaning at this
/// layer and is rejected rather than interpreted.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PathPrefix(Vec<String>);

impl PathPrefix {
    /// Build a prefix from an absolute, already-resolved path.
    ///
    /// Returns `None` for a relative path or one still carrying `.`/`..`,
    /// because admitting either would mean deciding traversal semantics here,
    /// where the answer cannot be checked against the real filesystem.
    pub fn new(path: &str) -> Option<Self> {
        if let Ok(native) = WindowsPath::parse(path, false) {
            return Some(Self(native.grant_components()));
        }
        // `doc:/` names the documents a person chose (Exact patch: LLP
        // 1069.010 D1), a namespace beside `app:/` resolved by the host.
        // `home:/` and `bundle:/` name the person's home directory and the
        // app's installed bundle (LLP 1133.007 D6), resolved by the host.
        let namespace = ["app:", "doc:", "home:", "bundle:"]
            .into_iter()
            .find_map(|ns| Some((ns, path.strip_prefix(ns)?.strip_prefix('/')?)));
        // A chosen document's path is the host's own, never normalized: an
        // empty segment, a backslash or a NUL refuses it (LLP 1069.010 D1).
        if namespace.is_some_and(|(ns, rest)| {
            ns == "doc:" && (rest.contains(['\\', '\0']) || rest.contains("//"))
        }) {
            return None;
        }
        let (namespace, path) = if let Some(found) = namespace {
            found
        } else if path.starts_with('/') {
            ("", path)
        } else {
            return None;
        };
        let mut components = vec![namespace.to_string()];
        for component in path.split('/') {
            match component {
                "" => continue,
                "." | ".." => return None,
                other => components.push(other.to_string()),
            }
        }
        Some(Self(components))
    }

    /// Does this prefix cover `path`?
    ///
    /// A prefix covers itself and everything beneath it. An unresolvable path
    /// is covered by nothing — refusing is the only safe reading of a path
    /// this layer cannot interpret.
    pub fn covers(&self, path: &str) -> bool {
        match Self::new(path) {
            Some(target) => target.0.starts_with(&self.0),
            None => false,
        }
    }

    /// The canonical namespace and whole path components. Browser hosts use
    /// this parsed form directly; they never re-read the source grammar.
    pub fn components(&self) -> &[String] {
        &self.0
    }
}

// @ref LLP 1027.001 — one printable target.
impl std::fmt::Display for PathPrefix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let namespace = self.0[0].strip_prefix("win:").unwrap_or(&self.0[0]);
        let separator = if self.0[0].starts_with("win:") {
            ":/"
        } else {
            "/"
        };
        let path = format!("{namespace}{separator}{}", self.0[1..].join("/"));
        if path
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\\'))
        {
            f.write_str(&serde_json::to_string(&path).map_err(|_| std::fmt::Error)?)
        } else {
            f.write_str(&path)
        }
    }
}

/// HTTP methods supported as an optional `net.fetch` request conjunct (`Ibex design record 0013` §3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HttpMethod {
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
    Options,
}

impl HttpMethod {
    /// All supported HTTP methods in canonical order.
    pub const ALL: [HttpMethod; 7] = [
        HttpMethod::Get,
        HttpMethod::Head,
        HttpMethod::Post,
        HttpMethod::Put,
        HttpMethod::Patch,
        HttpMethod::Delete,
        HttpMethod::Options,
    ];

    /// Parse an HTTP method token (exact uppercase or ASCII case-insensitive).
    pub fn parse(token: &str) -> Option<Self> {
        match token.to_ascii_uppercase().as_str() {
            "GET" => Some(Self::Get),
            "HEAD" => Some(Self::Head),
            "POST" => Some(Self::Post),
            "PUT" => Some(Self::Put),
            "PATCH" => Some(Self::Patch),
            "DELETE" => Some(Self::Delete),
            "OPTIONS" => Some(Self::Options),
            _ => None,
        }
    }

    /// Canonical uppercase token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Head => "HEAD",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
            Self::Options => "OPTIONS",
        }
    }
}

impl std::fmt::Display for HttpMethod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Target predicate for a `net.fetch` grant (`Ibex design record 0013` §3.1).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FetchTarget {
    Origin(Origin),
    Subdomains(Origin),
    Scheme(String),
    LocalNetwork { loopback: bool },
}

impl FetchTarget {
    /// True when `origin` matches this `net.fetch` target predicate.
    pub fn admits_origin(&self, origin: &Origin) -> bool {
        match self {
            Self::Origin(granted) => granted == origin,
            Self::Subdomains(suffix) => {
                origin.scheme == suffix.scheme
                    && origin.port == suffix.port
                    && subsumes::host_strictly_under(&origin.host, &suffix.host)
            }
            Self::Scheme(scheme) => origin.scheme == *scheme,
            Self::LocalNetwork { loopback } => {
                matches!(origin.scheme.as_str(), "http" | "https")
                    && is_local_network(&origin.host, *loopback)
            }
        }
    }
}

/// One operation the boundary is asked to admit.
///
/// Every variant carries the parameter its grant is scoped by. There is no
/// unparameterized variant, and adding one would be the moment per-origin and
/// per-prefix stopped meaning anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operation {
    /// `fetch` to an origin (method-agnostic legacy path). Capability `net.fetch`.
    Fetch { origin: Origin },
    /// `fetch` to an origin with an explicit HTTP method (`Ibex design record 0013` §3.1).
    FetchMethod { origin: Origin, method: HttpMethod },
    /// A WebSocket to an origin. Capability `net.websocket`.
    WebSocket { origin: Origin },
    /// Read a path. Capability `fs.read`.
    FsRead { path: String },
    /// Write a path. Capability `fs.write`.
    FsWrite { path: String },
    /// Read one environment variable by name. Capability `env.read`.
    EnvRead { name: String },
    /// Open a database by path. Capability `sqlite.open`.
    SqliteOpen { path: String },
    /// Keep — read, replace, forget — one secret by name. Capability
    /// `secret.keep` (Ibex's design record 0069 §1).
    SecretKeep { name: String },
    /// Read, write, delete, and list durable state under one scope.
    /// Capability `storage.kv` (Ibex's design record 0070 §1): keys are free within the
    /// scope, and the scope is the grant.
    StorageKv { scope: String },
    /// Invoke a named operation on a native module (`exact:mod/<name>`).
    NativeModule { module: String, op: String },
}

/// One grant. The parameter is the scope, and there is always a scope.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Grant {
    Fetch(Origin),
    /// `net.fetch https://*.<suffix>`: every host strictly under `suffix`, at
    /// the origin's scheme and port (Exact patch 1). The suffix is at least
    /// two labels and not an address.
    FetchSubdomains(Origin),
    /// `net.fetch http:` or `net.fetch https:`: every origin of the scheme,
    /// any host and any port, as a CSP scheme source admits it.
    FetchScheme(String),
    WebSocket(Origin),
    /// `net.websocket wss://*.<suffix>` or `ws://*.<suffix>`, with the same
    /// suffix and port rules as `FetchSubdomains`.
    WebSocketSubdomains(Origin),
    /// `net.websocket ws:` or `net.websocket wss:`: every origin of the scheme.
    WebSocketScheme(String),
    /// `net.fetch local-network` (LLP 1133.036 D5): an `http:` or `https:`
    /// origin whose host, as written, is on the local network
    /// ([`is_local_network`]), at any port; `loopback` in a development
    /// build (`net.fetch local-network development`, which the bake writes).
    FetchLocalNetwork {
        loopback: bool,
    },
    /// `net.websocket local-network`: the same hosts, for `ws:` and `wss:`.
    WebSocketLocalNetwork {
        loopback: bool,
    },
    /// `net.fetch` restricted to a non-empty allowlist of HTTP methods (`Ibex design record 0013` §3.1).
    FetchMethods {
        target: FetchTarget,
        methods: BTreeSet<HttpMethod>,
    },
    FsRead(PathPrefix),
    FsWrite(PathPrefix),
    EnvRead(String),
    SqliteOpen(PathPrefix),
    SecretKeep(String),
    StorageKv(String),
    /// `native.module` grant targeting `exact:mod/<module>` with optional allowlisted `ops`.
    NativeModule {
        module: String,
        ops: Option<BTreeSet<String>>,
    },
}

impl Grant {
    fn admits(&self, operation: &Operation) -> bool {
        match (self, operation) {
            (Grant::Fetch(granted), Operation::Fetch { origin })
            | (Grant::Fetch(granted), Operation::FetchMethod { origin, .. }) => granted == origin,
            (Grant::FetchSubdomains(suffix), Operation::Fetch { origin })
            | (Grant::FetchSubdomains(suffix), Operation::FetchMethod { origin, .. })
            | (Grant::WebSocketSubdomains(suffix), Operation::WebSocket { origin }) => {
                origin.scheme == suffix.scheme
                    && origin.port == suffix.port
                    && subsumes::host_strictly_under(&origin.host, &suffix.host)
            }
            (Grant::FetchScheme(scheme), Operation::Fetch { origin })
            | (Grant::FetchScheme(scheme), Operation::FetchMethod { origin, .. }) => {
                origin.scheme == *scheme
            }
            (Grant::WebSocket(granted), Operation::WebSocket { origin }) => granted == origin,
            (Grant::WebSocketScheme(scheme), Operation::WebSocket { origin }) => {
                origin.scheme == *scheme
            }
            (Grant::FetchLocalNetwork { loopback }, Operation::Fetch { origin })
            | (Grant::FetchLocalNetwork { loopback }, Operation::FetchMethod { origin, .. }) => {
                matches!(origin.scheme.as_str(), "http" | "https")
                    && is_local_network(&origin.host, *loopback)
            }
            // Method-restricted fetch grants fail closed for methodless `Operation::Fetch`.
            (
                Grant::FetchMethods { target, methods },
                Operation::FetchMethod { origin, method },
            ) => target.admits_origin(origin) && methods.contains(method),
            (Grant::WebSocketLocalNetwork { loopback }, Operation::WebSocket { origin }) => {
                matches!(origin.scheme.as_str(), "ws" | "wss")
                    && is_local_network(&origin.host, *loopback)
            }
            (Grant::FsRead(prefix), Operation::FsRead { path }) => prefix.covers(path),
            (Grant::FsWrite(prefix), Operation::FsWrite { path }) => prefix.covers(path),
            (Grant::EnvRead(granted), Operation::EnvRead { name }) => granted == name,
            (Grant::SqliteOpen(prefix), Operation::SqliteOpen { path }) => prefix.covers(path),
            (Grant::SecretKeep(granted), Operation::SecretKeep { name }) => granted == name,
            (Grant::StorageKv(granted), Operation::StorageKv { scope }) => granted == scope,
            (
                Grant::NativeModule { module, ops },
                Operation::NativeModule {
                    module: req_mod,
                    op,
                },
            ) => {
                module == req_mod
                    && ops
                        .as_ref()
                        .is_none_or(|allowed| allowed.contains(op.as_str()))
            }
            // Cross-kind pairs are not merely false, they are the whole point:
            // an `fs.read` grant admits no network operation, and the match
            // above is exhaustive over kinds so a new capability cannot be
            // added without deciding what admits it.
            _ => false,
        }
    }

    /// Capability family string (`net.fetch`, `fs.read`, `native.module:<name>`, etc.).
    pub fn family_name(&self) -> &'static str {
        match self {
            Grant::Fetch(_)
            | Grant::FetchSubdomains(_)
            | Grant::FetchScheme(_)
            | Grant::FetchLocalNetwork { .. }
            | Grant::FetchMethods { .. } => "net.fetch",
            Grant::WebSocket(_)
            | Grant::WebSocketSubdomains(_)
            | Grant::WebSocketScheme(_)
            | Grant::WebSocketLocalNetwork { .. } => "net.websocket",
            Grant::FsRead(_) => "fs.read",
            Grant::FsWrite(_) => "fs.write",
            Grant::EnvRead(_) => "env.read",
            Grant::SqliteOpen(_) => "sqlite.open",
            Grant::SecretKeep(_) => "secret.keep",
            Grant::StorageKv(_) => "storage.kv",
            Grant::NativeModule { .. } => "native.module",
        }
    }
}

/// The authority a single binding carries.
///
/// This is the value Ibex's design record 0060 D1 is about. It is handed to a binding at module
/// instantiation and consulted at the boundary. It is never derived from a
/// frame, a `Domain`, or a job queue, and there is deliberately no constructor
/// that reads ambient state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct GrantSet {
    grants: BTreeSet<Grant>,
}

impl GrantSet {
    /// The empty set: holds nothing, admits nothing.
    pub fn none() -> Self {
        Self::default()
    }

    pub fn with(mut self, grant: Grant) -> Self {
        self.grants.insert(grant);
        self
    }

    /// The environment variables this set may read, in a stable order.
    ///
    /// `process.env` is a **snapshot**, not a live proxy (Ibex's design record 0059.000 §3.8),
    /// and the snapshot is built from exactly this list — so a module cannot
    /// see a variable it was not granted, with no check at read time. The
    /// capability is the object's contents.
    /// This set with every filesystem prefix realized — symlinks followed,
    /// case settled — for checking a realized request path against
    /// (`stdlib::fs::realize`). Other families are unchanged.
    pub fn map_fs(&self, resolve: impl Fn(&str) -> String) -> GrantSet {
        let realize = |prefix: &PathPrefix| {
            if prefix
                .0
                .first()
                .is_some_and(|p| p.ends_with(':') || p.starts_with("win:"))
            {
                return prefix.clone();
            }
            let spelt = format!("/{}", prefix.0[1..].join("/"));
            let real = resolve(&spelt);
            PathPrefix::new(&real).unwrap_or_else(|| prefix.clone())
        };
        GrantSet {
            grants: self
                .grants
                .iter()
                .map(|grant| match grant {
                    Grant::FsRead(prefix) => Grant::FsRead(realize(prefix)),
                    Grant::FsWrite(prefix) => Grant::FsWrite(realize(prefix)),
                    Grant::SqliteOpen(prefix) => Grant::SqliteOpen(realize(prefix)),
                    other => other.clone(),
                })
                .collect(),
        }
    }

    /// The kv scopes this set may use, in a stable order (Ibex's design record 0070 §1).
    pub fn kv_scopes(&self) -> Vec<&str> {
        self.grants
            .iter()
            .filter_map(|grant| match grant {
                Grant::StorageKv(scope) => Some(scope.as_str()),
                _ => None,
            })
            .collect()
    }

    /// The secrets this set may keep, in a stable order: the load list a
    /// host reads into a snapshot before its consumer boots (Ibex's design record 0069 §1).
    pub fn kept_secrets(&self) -> Vec<&str> {
        self.grants
            .iter()
            .filter_map(|grant| match grant {
                Grant::SecretKeep(name) => Some(name.as_str()),
                _ => None,
            })
            .collect()
    }

    pub fn readable_env(&self) -> Vec<&str> {
        self.grants
            .iter()
            .filter_map(|grant| match grant {
                Grant::EnvRead(name) => Some(name.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Is `operation` admitted by any grant in this set?
    ///
    /// Fails closed: an empty set admits nothing, and no operation has a
    /// default-allow path.
    pub fn permits(&self, operation: &Operation) -> bool {
        self.grants.iter().any(|grant| grant.admits(operation))
    }

    pub fn is_empty(&self) -> bool {
        self.grants.is_empty()
    }

    /// The parsed grants in stable order. Hosts that serialize authority for
    /// another runtime match these typed values instead of parsing source text.
    pub fn iter(&self) -> impl Iterator<Item = &Grant> {
        self.grants.iter()
    }

    /// True when every operation admitted by `narrower` is also admitted by `self`.
    pub fn subsumes(&self, narrower: &GrantSet) -> bool {
        subsumes::grant_set_subsumes(self, narrower)
    }

    /// Canonical virtual capability specifiers (`exact:http`, `exact:ws`, `exact:fs`,
    /// `exact:sqlite`, `exact:kv`, `exact:secret`, `exact:env`, `exact:mod/<name>`)
    /// enabled by this grant set.
    pub fn capability_specifiers(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for grant in &self.grants {
            match grant {
                Grant::Fetch(_)
                | Grant::FetchSubdomains(_)
                | Grant::FetchScheme(_)
                | Grant::FetchLocalNetwork { .. }
                | Grant::FetchMethods { .. } => {
                    out.insert("exact:http".into());
                }
                Grant::WebSocket(_)
                | Grant::WebSocketSubdomains(_)
                | Grant::WebSocketScheme(_)
                | Grant::WebSocketLocalNetwork { .. } => {
                    out.insert("exact:ws".into());
                }
                Grant::FsRead(_) | Grant::FsWrite(_) => {
                    out.insert("exact:fs".into());
                }
                Grant::SqliteOpen(_) => {
                    out.insert("exact:sqlite".into());
                }
                Grant::StorageKv(_) => {
                    out.insert("exact:kv".into());
                }
                Grant::SecretKeep(_) => {
                    out.insert("exact:secret".into());
                }
                Grant::EnvRead(_) => {
                    out.insert("exact:env".into());
                }
                Grant::NativeModule { module, .. } => {
                    out.insert(format!("exact:mod/{module}"));
                }
            }
        }
        out
    }
}

impl GrantSet {
    /// Parse a grant spec: one grant per line, `capability target`.
    ///
    /// Fixed at creation, because a grant set that can be added to after the
    /// fact is ambient authority wearing a struct (Ibex's design record 0067 §2). Blank lines
    /// and `#` comments are ignored.
    ///
    /// ```text
    /// net.fetch http://127.0.0.1:8080
    /// fs.read   /data
    /// env.read  NODE_ENV
    /// ```
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut set = GrantSet::none();
        for (index, line) in spec.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.split_whitespace();
            let capability = parts.next().unwrap_or_default();
            let first = parts
                .next()
                .ok_or_else(|| format!("line {}: `{capability}` needs a target", index + 1))?;
            // Decode one complete target; never reinterpret decoded content as
            // grant lines. Legacy unquoted tokenization stays unchanged.
            let quoted = if matches!(capability, "fs.read" | "fs.write") && first.starts_with('"') {
                let value: String = serde_json::from_str(line[capability.len()..].trim_start())
                    .map_err(|e| {
                        format!("line {}: bad quoted filesystem target: {e}", index + 1)
                    })?;
                if value.chars().any(char::is_control) {
                    return Err(format!(
                        "line {}: quoted filesystem target contains a control character",
                        index + 1
                    ));
                }
                Some(value)
            } else {
                None
            };
            let target = quoted.as_deref().unwrap_or(first);
            if matches!(capability, "net.fetch" | "net.websocket") && target.contains('@') {
                // `https://api.example.com@evil.com` is the origin `evil.com`:
                // a line that reads as one host and admits another is refused
                // here, before either parser (native or the browser's) sees it.
                return Err(format!(
                    "line {}: `{target}`: an origin has no user or password",
                    index + 1
                ));
            }
            let grant = match capability {
                // The local network, decided from a URL's host as written
                // (LLP 1133.036 D5). Only a development build's bake writes
                // the word after it.
                "net.fetch" | "net.websocket" if target == LOCAL_NETWORK => {
                    let loopback = match parts.next() {
                        None => false,
                        Some(DEVELOPMENT) => true,
                        Some(extra) => {
                            return Err(format!(
                                "line {}: unexpected `{extra}` after the target",
                                index + 1
                            ))
                        }
                    };
                    if capability == "net.fetch" {
                        Grant::FetchLocalNetwork { loopback }
                    } else {
                        Grant::WebSocketLocalNetwork { loopback }
                    }
                }
                // A scheme source, as CSP writes one (`https:`): every origin
                // of the scheme. The platform's own refusals still apply (App
                // Transport Security, a browser's mixed-content blocking).
                "net.fetch" | "net.websocket" if is_scheme_source(target) => {
                    let scheme = target[..target.len() - 1].to_ascii_lowercase();
                    match (capability, scheme.as_str()) {
                        ("net.fetch", "http" | "https") => Grant::FetchScheme(scheme),
                        ("net.websocket", "ws" | "wss") => Grant::WebSocketScheme(scheme),
                        _ => {
                            let schemes = if capability == "net.fetch" {
                                "`http:` or `https:`"
                            } else {
                                "`ws:` or `wss:`"
                            };
                            return Err(format!(
                                "line {}: `{target}`: a scheme-wide `{capability}` line is {schemes}",
                                index + 1
                            ));
                        }
                    }
                }
                "net.fetch" | "net.websocket" if target.contains("://*.") => {
                    let suffix = subdomains(target).map_err(|e| {
                        format!("line {}: bad origin pattern `{target}`: {e}", index + 1)
                    })?;
                    if capability == "net.fetch" {
                        if !matches!(suffix.scheme.as_str(), "http" | "https") {
                            return Err(format!(
                                "line {}: `{target}`: a subdomain `net.fetch` line needs `http` or `https`",
                                index + 1
                            ));
                        }
                        Grant::FetchSubdomains(suffix)
                    } else if matches!(suffix.scheme.as_str(), "ws" | "wss") {
                        Grant::WebSocketSubdomains(suffix)
                    } else {
                        return Err(format!(
                            "line {}: `{target}`: a subdomain `net.websocket` line needs `ws` or `wss`",
                            index + 1
                        ));
                    }
                }
                "net.fetch" | "net.websocket" => {
                    if target.contains('*') {
                        return Err(format!(
                            "line {}: `{target}`: `*` is allowed only as `{capability} scheme://*.domain`",
                            index + 1
                        ));
                    }
                    let origin = origin_grant(target, false)
                        .map_err(|e| format!("line {}: bad origin `{target}`: {e}", index + 1))?;
                    if capability == "net.fetch"
                        && !matches!(origin.scheme.as_str(), "http" | "https")
                    {
                        return Err(format!(
                            "line {}: `{target}`: a `net.fetch` line needs `http` or `https`",
                            index + 1
                        ));
                    }
                    // A socket's origin is `ws` or `wss`: a line with another scheme would admit none.
                    if capability == "net.websocket"
                        && !matches!(origin.scheme.as_str(), "ws" | "wss")
                    {
                        return Err(format!(
                            "line {}: `{target}`: a `net.websocket` line needs `ws` or `wss`",
                            index + 1
                        ));
                    }
                    if capability == "net.fetch" {
                        Grant::Fetch(origin)
                    } else {
                        Grant::WebSocket(origin)
                    }
                }
                "fs.read" | "fs.write" | "sqlite.open" => {
                    let prefix = PathPrefix::new(target).ok_or_else(|| {
                        format!(
                            "line {}: `{target}` must be an absolute, resolved path",
                            index + 1
                        )
                    })?;
                    namespace_refusal(capability, &prefix)
                        .map_err(|e| format!("line {}: `{target}`: {e}", index + 1))?;
                    match capability {
                        "fs.read" => Grant::FsRead(prefix),
                        "fs.write" => Grant::FsWrite(prefix),
                        _ => Grant::SqliteOpen(prefix),
                    }
                }
                "env.read" => Grant::EnvRead(target.to_string()),
                "secret.keep" => {
                    if !valid_name(target) {
                        return Err(format!(
                            "line {}: `{target}` is not a secret name ([a-z0-9._-]{{1,64}})",
                            index + 1
                        ));
                    }
                    if target.starts_with(PRESENCE_PREFIX) {
                        return Err(format!(
                            "line {}: `{target}`: `{PRESENCE_PREFIX}` names are the runner's own",
                            index + 1
                        ));
                    }
                    // The words after the name are its presence policy
                    // (LLP 1133.010 D4), which this grammar checks and the
                    // runner reads; the grant is the name's either way.
                    let rest: Vec<&str> = parts.by_ref().collect();
                    presence_words(&rest).map_err(|e| format!("line {}: {e}", index + 1))?;
                    Grant::SecretKeep(target.to_string())
                }
                "storage.kv" => {
                    if !valid_name(target) {
                        return Err(format!(
                            "line {}: `{target}` is not a kv scope ([a-z0-9._-]{{1,64}})",
                            index + 1
                        ));
                    }
                    Grant::StorageKv(target.to_string())
                }
                other => return Err(format!("line {}: unknown capability `{other}`", index + 1)),
            };
            // One capability and one target per line. Anything after the
            // target refuses the line: a manifest typo that split a target
            // must stop a deployment, not silently grant its first word.
            if let Some(extra) = parts.next().filter(|_| quoted.is_none()) {
                return Err(format!(
                    "line {}: unexpected `{extra}` after the target",
                    index + 1
                ));
            }
            set = set.with(grant);
        }
        Ok(set)
    }
}

#[cfg(test)]
mod quoted_tests;

/// Why a path line's namespace refuses it (LLP 1133.007 D6): a line naming
/// the whole home directory would stop meaning anything
/// (`home-grant-whole`), and the bundle is read only.
pub fn namespace_refusal(capability: &str, prefix: &PathPrefix) -> Result<(), String> {
    match prefix.components() {
        [home] if home == "home:" => Err(
            "home-grant-whole: a line names a subtree of the home directory, such as `home:/.ssh`"
                .into(),
        ),
        [bundle, ..] if bundle == "bundle:" && capability != "fs.read" => Err(format!(
            "the bundle is read only: `{capability}` cannot name it"
        )),
        _ => Ok(()),
    }
}

/// A CSP scheme source ([CSP3 `scheme-source`](https://www.w3.org/TR/CSP3/#grammardef-scheme-source)):
/// a scheme and its colon, nothing else.
pub(crate) fn is_scheme_source(target: &str) -> bool {
    target.strip_suffix(':').is_some_and(|scheme| {
        let mut chars = scheme.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

/// The origin of a request's `url`, as a grant compares it: its scheme and
/// host lowercased, its port or the scheme's default.
pub fn origin_of(url: &str) -> Result<Origin, String> {
    origin(url, false)
}

/// The suffix origin of `scheme://*.suffix[:port]` (Exact patch 1): `*` is
/// the whole leftmost label and appears nowhere else, the suffix is a domain
/// of two labels or more (`*.com` would be every site), and nothing follows
/// the origin.
pub(crate) fn subdomains(target: &str) -> Result<Origin, String> {
    let (scheme, rest) = target
        .split_once("://*.")
        .ok_or("expected `scheme://*.domain`")?;
    if rest.contains('*') || scheme.contains('*') {
        return Err("`*` is allowed only as the whole leftmost label".into());
    }
    origin_grant(&format!("{scheme}://{rest}"), true)
}

/// An origin grant may end in a single slash. Check the written target before
/// WHATWG normalization removes dot segments.
pub(crate) fn origin_grant(target: &str, wildcard: bool) -> Result<Origin, String> {
    let (scheme, rest) = target.split_once("://").ok_or("expected scheme://host")?;
    let authority = rest.strip_suffix('/').unwrap_or(rest);
    if scheme.contains(':') || authority.contains(['/', '\\', '?', '#']) {
        return Err("an origin has no path, query or fragment".into());
    }
    origin(target, wildcard)
}

// Native uses url's WHATWG parser; wasm asks its browser executor for the
// same normalization. ICU tables belong to that executor, not each app.
#[cfg(not(target_arch = "wasm32"))]
fn origin(target: &str, wildcard: bool) -> Result<Origin, String> {
    let url = url::Url::parse(target).map_err(|e| e.to_string())?;
    let host = url.host_str().ok_or("origin has no host")?;
    if matches!(url.host(), Some(url::Host::Domain(_))) && subsumes::host_has_empty_label(host) {
        return Err("host contains an empty DNS label".into());
    }
    if wildcard {
        if !matches!(url.host(), Some(url::Host::Domain(_))) {
            return Err("the suffix must be a domain, not an address".into());
        }
        if host.split('.').filter(|label| !label.is_empty()).count() < 2 || host.ends_with('.') {
            return Err(
                "the suffix needs at least two labels (`*.example.com`, not `*.com`)".into(),
            );
        }
    }
    let port = url
        .port_or_known_default()
        .ok_or_else(|| format!("no default port for `{}`", url.scheme()))?;
    Ok(Origin::new(url.scheme(), host, port))
}

#[cfg(target_arch = "wasm32")]
fn origin(target: &str, wildcard: bool) -> Result<Origin, String> {
    #[link(wasm_import_module = "exact_grants")]
    unsafe extern "C" {
        fn origin(
            input: *const u8,
            len: usize,
            wildcard: u32,
            output: *mut u8,
            capacity: usize,
        ) -> i32;
    }
    // The executor writes scheme, host and port separated by NUL. A negative
    // length refuses; a length-only call never borrows memory across growth.
    let size = unsafe {
        origin(
            target.as_ptr(),
            target.len(),
            wildcard.into(),
            std::ptr::null_mut(),
            0,
        )
    };
    if size < 1 {
        return Err("invalid URL origin".into());
    }
    let mut output = vec![0; size as usize];
    let copied = unsafe {
        origin(
            target.as_ptr(),
            target.len(),
            wildcard.into(),
            output.as_mut_ptr(),
            output.len(),
        )
    };
    if copied != size {
        return Err("invalid URL origin".into());
    }
    let text = std::str::from_utf8(&output).map_err(|_| "invalid URL origin")?;
    let mut parts = text.split('\0');
    let scheme = parts.next().ok_or("invalid URL origin")?;
    let host = parts.next().ok_or("invalid URL origin")?;
    if !host.starts_with('[') && subsumes::host_has_empty_label(host) {
        return Err("host contains an empty DNS label".into());
    }
    let port = parts
        .next()
        .ok_or("invalid URL origin")?
        .parse()
        .map_err(|_| "invalid URL port")?;
    Ok(Origin::new(scheme, host, port))
}

/// Secret and storage scope names (Ibex's design record 0069 and 0070).
pub fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
        && !name.bytes().all(|b| b == b'.')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(host: &str) -> Origin {
        Origin::new("https", host, 443)
    }

    #[test]
    fn empty_set_admits_nothing() {
        let set = GrantSet::none();
        assert!(!set.permits(&Operation::Fetch {
            origin: origin("example.com")
        }));
        assert!(!set.permits(&Operation::EnvRead {
            name: "PATH".into()
        }));
        assert!(!set.permits(&Operation::FsRead {
            path: "/tmp/x".into()
        }));
    }

    #[test]
    fn fetch_grant_is_per_origin() {
        let set = GrantSet::none().with(Grant::Fetch(origin("api.example.com")));
        assert!(set.permits(&Operation::Fetch {
            origin: origin("api.example.com")
        }));
        assert!(!set.permits(&Operation::Fetch {
            origin: origin("evil.example.com")
        }));
        // A different port is a different origin.
        assert!(!set.permits(&Operation::Fetch {
            origin: Origin::new("https", "api.example.com", 8443)
        }));
        //...and a different scheme is too.
        assert!(!set.permits(&Operation::Fetch {
            origin: Origin::new("http", "api.example.com", 443)
        }));
    }

    #[test]
    fn origin_comparison_is_case_insensitive_on_scheme_and_host() {
        let set = GrantSet::none().with(Grant::Fetch(Origin::new("HTTPS", "API.Example.COM", 443)));
        assert!(set.permits(&Operation::Fetch {
            origin: origin("api.example.com")
        }));
    }

    #[test]
    fn a_subdomain_grant_admits_hosts_strictly_under_its_domain() {
        let set = GrantSet::parse("net.fetch https://*.host.bsky.network").unwrap();
        let fetch = |origin: Origin| set.permits(&Operation::Fetch { origin });
        assert!(fetch(origin("morel.us-east.host.bsky.network")));
        assert!(fetch(origin("a.host.bsky.network")));
        assert!(fetch(origin("A.Host.Bsky.Network")));
        // Not the domain itself, not a lookalike, not another scheme or port.
        assert!(!fetch(origin("host.bsky.network")));
        assert!(!fetch(origin("evilhost.bsky.network")));
        assert!(!fetch(origin("a.host.bsky.network.evil.com")));
        assert!(!fetch(Origin::new("http", "a.host.bsky.network", 443)));
        assert!(!fetch(Origin::new("https", "a.host.bsky.network", 8443)));
        // Fetch only.
        assert!(!set.permits(&Operation::WebSocket {
            origin: origin("a.host.bsky.network")
        }));
    }

    #[test]
    fn websocket_subdomains_keep_the_suffix_scheme_port_and_family() {
        for (scheme, port) in [("ws", 80), ("wss", 443), ("ws", 8080), ("wss", 8443)] {
            let set =
                GrantSet::parse(&format!("net.websocket {scheme}://*.example.com:{port}")).unwrap();
            let socket = |scheme, host, port| {
                set.permits(&Operation::WebSocket {
                    origin: Origin::new(scheme, host, port),
                })
            };
            assert!(socket(scheme, "a.example.com", port));
            assert!(socket(scheme, "A.B.Example.COM", port));
            for host in ["example.com", "evilexample.com", "a.example.com.evil.com"] {
                assert!(!socket(scheme, host, port), "{host}");
            }
            assert!(!socket(
                if scheme == "ws" { "wss" } else { "ws" },
                "a.example.com",
                port
            ));
            assert!(!socket(scheme, "a.example.com", port + 1));
            assert!(!set.permits(&Operation::Fetch {
                origin: Origin::new(scheme, "a.example.com", port),
            }));
        }
    }

    #[test]
    fn a_subdomain_pattern_is_refused_unless_it_names_one_domain() {
        for bad in [
            "net.fetch https://*.com",
            "net.fetch https://a.*.example.com",
            "net.fetch https://*.*.example.com",
            "net.fetch https://*.127.0.0.1",
            "net.fetch https://*.example.com/path",
            "net.fetch https://*example.com",
            "net.fetch https://*.example.com@evil.com",
            "net.fetch https://*.example.com:pw@evil.com",
        ] {
            assert!(GrantSet::parse(bad).is_err(), "{bad} parsed");
        }
        assert!(GrantSet::parse("net.fetch https://*.example.com:8443").is_ok());
    }

    #[test]
    fn a_scheme_line_admits_every_origin_of_its_scheme_and_family() {
        let set = GrantSet::parse("net.fetch HTTP:\nnet.websocket ws:").unwrap();
        let fetch = |origin: Origin| set.permits(&Operation::Fetch { origin });
        let socket = |origin: Origin| set.permits(&Operation::WebSocket { origin });
        assert!(fetch(Origin::new("http", "127.0.0.1", 49152)));
        assert!(fetch(Origin::new("http", "laptop.tailnet.ts.net", 80)));
        assert!(socket(Origin::new("ws", "[::1]", 3773)));
        // Not the secure scheme, not the other family.
        assert!(!fetch(Origin::new("https", "127.0.0.1", 49152)));
        assert!(!socket(Origin::new("wss", "127.0.0.1", 3773)));
        assert!(!fetch(Origin::new("ws", "127.0.0.1", 3773)));
        assert!(!GrantSet::parse("net.fetch https:")
            .unwrap()
            .permits(&Operation::WebSocket {
                origin: Origin::new("https", "example.com", 443)
            }));
        assert!(GrantSet::parse("net.websocket wss:")
            .unwrap()
            .permits(&Operation::WebSocket {
                origin: Origin::new("wss", "example.com", 8443)
            }));
        for bad in [
            "net.fetch ws:",
            "net.fetch file:",
            "net.fetch app:",
            "net.websocket https:",
            "net.websocket http:",
            "net.fetch *:",
            "net.fetch 1http:",
            "net.fetch https::",
            "net.fetch :",
        ] {
            assert!(GrantSet::parse(bad).is_err(), "{bad} parsed");
        }
    }

    #[test]
    fn a_local_network_line_admits_the_local_network_of_its_family() {
        let set = GrantSet::parse("net.fetch local-network\nnet.websocket local-network").unwrap();
        let fetch = |origin: Origin| set.permits(&Operation::Fetch { origin });
        let socket = |origin: Origin| set.permits(&Operation::WebSocket { origin });
        assert!(fetch(Origin::new("http", "192.168.1.40", 80)));
        assert!(fetch(Origin::new("http", "169.254.3.4", 80)));
        for host in [
            "169.254.169.254",
            "[::ffff:169.254.169.254]",
            "[::ffff:a9fe:a9fe]",
            "[fd00:ec2::254]",
            "[fd20:ce::254]",
            "[fd00:ec2::23]",
            "169.254.170.23",
            "169.254.170.2",
            "[::ffff:a9fe:aa02]",
        ] {
            assert!(!fetch(Origin::new("http", host, 80)));
            assert!(!socket(Origin::new("ws", host, 80)));
        }
        assert!(fetch(Origin::new("https", "wled-a1b2c3.local", 8443)));
        assert!(socket(Origin::new("ws", "[fd00::5]", 81)));
        assert!(!fetch(Origin::new("http", "example.com", 80)));
        assert!(!fetch(Origin::new("http", "127.0.0.1", 4790)));
        assert!(!fetch(Origin::new("ws", "192.168.1.40", 80)));
        assert!(!socket(Origin::new("http", "192.168.1.40", 80)));
        let development = GrantSet::parse("net.fetch local-network development").unwrap();
        assert!(development.permits(&Operation::Fetch {
            origin: Origin::new("http", "127.0.0.1", 4790)
        }));
        for bad in [
            "net.fetch local-network production",
            "net.fetch local-network development extra",
            "net.fetch local-network:",
        ] {
            assert!(GrantSet::parse(bad).is_err(), "{bad} parsed");
        }
    }

    #[test]
    fn an_origin_spelt_with_userinfo_is_refused() {
        for bad in [
            "net.fetch https://api.example.com@evil.com",
            "net.fetch https://user:pw@api.example.com",
            "net.websocket wss://api.example.com@evil.com",
        ] {
            assert!(GrantSet::parse(bad).is_err(), "{bad} parsed");
        }
    }

    #[test]
    fn a_fetch_grant_does_not_admit_a_websocket() {
        let set = GrantSet::none().with(Grant::Fetch(origin("api.example.com")));
        assert!(!set.permits(&Operation::WebSocket {
            origin: origin("api.example.com")
        }));
    }

    #[test]
    fn path_prefix_matches_whole_components_only() {
        let prefix = PathPrefix::new("/sandbox/root").expect("absolute");
        assert!(prefix.covers("/sandbox/root"));
        assert!(prefix.covers("/sandbox/root/notes.txt"));
        assert!(prefix.covers("/sandbox/root/deep/nested/file"));
        // The bug this test exists for: a string prefix would admit these.
        assert!(!prefix.covers("/sandbox/root2"));
        assert!(!prefix.covers("/sandbox/rootname/secrets"));
        assert!(!prefix.covers("/home"));
        assert!(!prefix.covers("/etc/passwd"));
    }

    #[test]
    fn unresolved_and_relative_paths_are_admitted_by_nothing() {
        let prefix = PathPrefix::new("/sandbox/root").expect("absolute");
        assert!(!prefix.covers("/sandbox/root/../../etc/passwd"));
        assert!(!prefix.covers("/sandbox/root/./notes.txt"));
        assert!(!prefix.covers("home/user/notes.txt"));
        assert_eq!(PathPrefix::new("relative/path"), None);
        assert_eq!(PathPrefix::new("/sandbox/../etc"), None);
    }

    #[test]
    fn redundant_separators_do_not_change_coverage() {
        let prefix = PathPrefix::new("/sandbox//root/").expect("absolute");
        assert!(prefix.covers("/sandbox/root/notes.txt"));
        assert!(!prefix.covers("/sandbox/root2"));
    }

    #[test]
    fn read_and_write_are_separate_grants() {
        let set = GrantSet::none().with(Grant::FsRead(PathPrefix::new("/data").unwrap()));
        assert!(set.permits(&Operation::FsRead {
            path: "/data/x".into()
        }));
        assert!(!set.permits(&Operation::FsWrite {
            path: "/data/x".into()
        }));
    }

    #[test]
    fn env_read_is_per_variable_name() {
        let set = GrantSet::none().with(Grant::EnvRead("NODE_ENV".into()));
        assert!(set.permits(&Operation::EnvRead {
            name: "NODE_ENV".into()
        }));
        // The canonical supply-chain case from Ibex's design record 0059.000 §3.8.
        assert!(!set.permits(&Operation::EnvRead {
            name: "AWS_SECRET_ACCESS_KEY".into()
        }));
        // Names are compared exactly; no prefix or case folding.
        assert!(!set.permits(&Operation::EnvRead {
            name: "node_env".into()
        }));
        assert!(!set.permits(&Operation::EnvRead {
            name: "NODE_ENV_EXTRA".into()
        }));
    }

    #[test]
    fn secret_keep_is_per_name_and_crosses_no_kind() {
        let set = GrantSet::parse("secret.keep castle.session\nenv.read HOME\n").unwrap();
        assert!(set.permits(&Operation::SecretKeep {
            name: "castle.session".into()
        }));
        assert!(!set.permits(&Operation::SecretKeep {
            name: "castle.session.old".into()
        }));
        assert!(!set.permits(&Operation::SecretKeep {
            name: "HOME".into()
        }));
        assert!(!set.permits(&Operation::EnvRead {
            name: "castle.session".into()
        }));
        assert_eq!(set.kept_secrets(), vec!["castle.session"]);
        assert!(GrantSet::parse("secret.keep ../x").is_err());
        assert!(GrantSet::parse("secret.keep").is_err());
    }

    #[test]
    fn per_origin_session_secret_names_parse_and_authorize_only_that_origin_key() {
        let keys = [
            "snapback-http-127.0.0.1-4400",
            "snapback-https-api.example.com",
        ];
        let spec = keys.map(|key| format!("secret.keep {key}\n")).join("");
        let grants = GrantSet::parse(&spec).unwrap();
        assert_eq!(grants.kept_secrets(), keys);
        for key in keys {
            assert!(grants.permits(&Operation::SecretKeep { name: key.into() }));
            assert!(!grants.permits(&Operation::SecretKeep {
                name: format!("{key}-other"),
            }));
        }
        for url in ["http://127.0.0.1:4400", "https://api.example.com"] {
            let error = GrantSet::parse(&format!("secret.keep snapback-{url}")).unwrap_err();
            assert!(error.contains("not a secret name"), "{error}");
        }
    }

    #[test]
    fn storage_kv_is_per_scope() {
        let set = GrantSet::parse("storage.kv castle.state\n").unwrap();
        assert_eq!(set.kv_scopes(), vec!["castle.state"]);
        assert!(set.permits(&Operation::StorageKv {
            scope: "castle.state".into()
        }));
        // Neither direction of a prefix admits the other.
        assert!(!set.permits(&Operation::StorageKv {
            scope: "castle.state.old".into()
        }));
        assert!(!GrantSet::parse("storage.kv castle\n")
            .unwrap()
            .permits(&Operation::StorageKv {
                scope: "castle.state".into()
            }));
        for bad in [
            "storage.kv ../x",
            "storage.kv .",
            "storage.kv ..",
            "storage.kv ...",
            "storage.kv Castle.state",
            "storage.kv",
        ] {
            assert!(GrantSet::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn storage_kv_crosses_no_kind_in_either_direction() {
        // Single-family sets, so each assertion can actually witness the
        // isolation: a combined set would admit both operations and prove
        // nothing.
        let kv_only = GrantSet::parse("storage.kv castle.state\n").unwrap();
        assert!(!kv_only.permits(&Operation::SecretKeep {
            name: "castle.state".into()
        }));
        assert!(!kv_only.permits(&Operation::EnvRead {
            name: "castle.state".into()
        }));
        let secret_only = GrantSet::parse("secret.keep castle.state\n").unwrap();
        assert!(!secret_only.permits(&Operation::StorageKv {
            scope: "castle.state".into()
        }));
        let fs_only = GrantSet::parse("fs.write /tmp\n").unwrap();
        assert!(!fs_only.permits(&Operation::StorageKv {
            scope: "tmp".into()
        }));
    }

    #[test]
    fn a_spec_parses_into_the_grants_it_names() {
        let set = GrantSet::parse(
            "# a comment\n\nnet.fetch http://127.0.0.1:8080\nfs.read /data\nenv.read NODE_ENV\n",
        )
        .unwrap();
        assert!(set.permits(&Operation::Fetch {
            origin: Origin::new("http", "127.0.0.1", 8080)
        }));
        assert!(set.permits(&Operation::FsRead {
            path: "/data/x".into()
        }));
        assert!(set.permits(&Operation::EnvRead {
            name: "NODE_ENV".into()
        }));
        // And nothing beyond them.
        assert!(!set.permits(&Operation::Fetch {
            origin: Origin::new("http", "127.0.0.1", 9090)
        }));
        assert!(!set.permits(&Operation::FsWrite {
            path: "/data/x".into()
        }));
    }

    #[test]
    fn an_empty_spec_grants_nothing_and_a_bad_one_is_refused() {
        assert!(GrantSet::parse("").unwrap().is_empty());
        assert!(GrantSet::parse("net.fetch").is_err());
        assert!(GrantSet::parse("nonsense.cap x").is_err());
        assert!(GrantSet::parse("fs.read relative/path").is_err());
        assert!(GrantSet::parse("net.fetch not-a-url").is_err());
    }

    #[test]
    fn a_line_with_anything_after_the_target_is_refused_not_truncated() {
        // The typo class this refuses: a split target silently granting its
        // first word.
        assert!(GrantSet::parse("storage.kv payments cache").is_err());
        assert!(GrantSet::parse("secret.keep castle.session old").is_err());
        // A presence policy is the one thing a `secret.keep` line may add.
        assert!(GrantSet::parse("secret.keep castle.session user-presence").is_ok());
        assert!(GrantSet::parse("fs.read /data /backup").is_err());
        assert!(GrantSet::parse("net.fetch http://a.example # prod").is_err());
        assert!(GrantSet::parse("env.read HOME PATH").is_err());
        // A full-line comment is still a comment.
        assert!(GrantSet::parse("# net.fetch http://a.example extra")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn several_grants_compose_without_widening_each_other() {
        let set = GrantSet::none()
            .with(Grant::Fetch(origin("api.example.com")))
            .with(Grant::FsRead(PathPrefix::new("/data").unwrap()))
            .with(Grant::EnvRead("NODE_ENV".into()));
        assert!(set.permits(&Operation::Fetch {
            origin: origin("api.example.com")
        }));
        assert!(set.permits(&Operation::FsRead {
            path: "/data/x".into()
        }));
        assert!(set.permits(&Operation::EnvRead {
            name: "NODE_ENV".into()
        }));
        assert!(!set.permits(&Operation::FsWrite {
            path: "/data/x".into()
        }));
        assert!(!set.permits(&Operation::Fetch {
            origin: origin("other.example.com")
        }));
        assert!(!set.permits(&Operation::EnvRead {
            name: "AWS_SECRET_ACCESS_KEY".into()
        }));
    }

    #[test]
    fn origin_grants_refuse_paths_queries_fragments_non_http_schemes_and_empty_labels() {
        for bad in [
            "net.fetch https://api.example/only-v1",
            "net.fetch https://api.example/./",
            "net.websocket wss://*.api.example/stream/..",
            "net.fetch https://api.example?a=1",
            "net.fetch https://api.example#frag",
            "net.fetch ftp://files.example",
            "net.fetch ws://socket.example",
            "net.fetch wss://socket.example",
            "net.fetch ftp://*.files.example",
            "net.fetch ws://*.socket.example",
            "net.fetch https://..site.example",
            "net.fetch https://a..site.example",
            "net.websocket wss://api.example/stream",
            "net.websocket wss://api.example?token=1",
            "net.websocket wss://..site.example",
        ] {
            assert!(GrantSet::parse(bad).is_err(), "{bad} unexpectedly parsed");
        }
        // Trailing slash on bare origin remains accepted; request URLs with paths still parse via origin_of.
        assert!(GrantSet::parse("net.fetch https://api.example/").is_ok());
        assert_eq!(
            origin_of("https://api.example/only-v1?x=1").unwrap(),
            Origin::new("https", "api.example", 443)
        );
        assert!(origin_of("https://..site.example").is_err());
    }
}
