use super::Manifest;
use crate::CompileError;
use contract_syntax::{File, Span};
use exact_data_seam::grants;
use std::collections::BTreeSet;
use std::path::Path;

/// OAuth configuration selected by the app manifest. Values here identify
/// endpoints and grants, never credentials.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub struct AuthManifest {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub client_id: String,
    pub scopes: Vec<String>,
    pub callback: String,
    pub secret: String,
}

impl Manifest {
    /// The common web-target refusal for a manifest selecting native PKCE
    /// without a valid web cookie session (`auth.web`, LLP 1172.009 E5).
    pub fn web_account_refusal(json: &serde_json::Value) -> Option<(String, &'static str)> {
        if json
            .pointer("/auth/kind")
            .and_then(serde_json::Value::as_str)
            != Some("oauth2-pkce")
        {
            return None;
        }
        match web_auth(json) {
            Ok(Some(_)) => None,
            Ok(None) => Some((
                "`auth`: account sign-in is not yet supported on the web target".into(),
                WEB_FIX,
            )),
            Err(why) => Some((why, WEB_PATHS)),
        }
    }

    /// The web target's refusal of `plan`, built from `input`: the manifest
    /// beside it selecting native PKCE, or an account source the plan
    /// reaches. The web target does not answer account sign-in.
    pub(crate) fn web_account(plan: &exact_plan::Plan, input: &Path) -> Option<CompileError> {
        let manifest = input.parent().map(|dir| dir.join("app.json"));
        let json: Option<serde_json::Value> = manifest
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        Self::web_account_of(plan, json.as_ref(), input)
    }

    /// [`Self::web_account`] with the app's manifest `json` given: what an
    /// entry built from `input` is refused by, whose source need not sit
    /// beside `app.json`.
    pub(crate) fn web_account_of(
        plan: &exact_plan::Plan,
        json: Option<&serde_json::Value>,
        input: &Path,
    ) -> Option<CompileError> {
        if json.is_some_and(|json| matches!(web_auth(json), Ok(Some(_)))) {
            return None;
        }
        let (message, fix) = match json.and_then(Self::web_account_refusal) {
            Some(refusal) => refusal,
            None => (
                format!(
                    "`{}`: account sign-in is not yet supported on the web target",
                    plan.account_call()?
                ),
                WEB_FIX,
            ),
        };
        Some(CompileError {
            pass: "target",
            id: "target-account-unsupported".into(),
            message: format!("{message}. {fix}"),
            span: Span::default(),
            file: Some(input.into()),
            related: Box::new([]),
        })
    }

    /// Read and validate PKCE configuration when the manifest selects that auth kind.
    pub fn auth(&self) -> Result<Option<AuthManifest>, String> {
        let Some(value) = self.json.get("auth") else {
            return Ok(None);
        };
        let mut auth = value
            .as_object()
            .ok_or("app.json auth must be an object")?
            .clone();
        if auth.is_empty()
            || (auth.len() == 1 && auth.get("scope").is_some_and(serde_json::Value::is_string))
        {
            return Ok(None);
        }
        if auth.remove("web").is_some() {
            web_auth(&self.json)?;
        }
        let scopes = auth.remove("scopes");
        let mut string = |key: &str| match auth.remove(key) {
            Some(serde_json::Value::String(text)) if !text.is_empty() => Ok(text),
            _ => Err(format!("app.json auth.{key} needs a nonempty string")),
        };
        if string("kind")? != "oauth2-pkce" {
            return Err("app.json auth.kind must be `oauth2-pkce`".into());
        }
        let client_id = string("clientId")?;
        if client_id.trim().is_empty() || client_id.chars().any(char::is_control) {
            return Err(
                "app.json auth.clientId must be a nonempty string without control characters"
                    .into(),
            );
        }
        let callback = string("callback")?;
        if !callback_ok(&callback) {
            return Err("app.json auth.callback needs a private-use reverse-DNS URI scheme with a path or a DNS host, such as `com.example.app:/oauth` or `com.example.app://oauth`, without a fragment".into());
        }
        callback_query(&callback)?;
        let secret = string("secret")?;
        if !valid_secret(&secret) {
            return Err("app.json auth.secret needs a valid `secret.keep` name".into());
        }
        let mut endpoint = |key| {
            let url = string(key)?;
            if !endpoint_ok(&url) {
                return Err(format!("app.json auth.{key} needs an absolute HTTPS URL without userinfo or a fragment; HTTP is allowed only for localhost, 127.0.0.1 or [::1]"));
            }
            Ok(url)
        };
        let issuer = endpoint("issuer")?;
        let authorization_endpoint = endpoint("authorizationEndpoint")?;
        let token_endpoint = endpoint("tokenEndpoint")?;
        if let Some(key) = auth.keys().next() {
            return Err(format!("app.json auth has unknown key `{key}`; remove it"));
        }
        let scopes = scopes.and_then(|scopes| serde_json::from_value::<Vec<String>>(scopes).ok())
            .filter(|scopes| {
                !scopes.is_empty()
                    && scopes
                        .iter()
                        .all(|s| !s.is_empty() && !s.contains(|c: char| auth_whitespace(c) || c.is_control()))
            })
            .ok_or("app.json auth.scopes needs a nonempty array of nonempty strings without whitespace or control characters")?;
        Ok(Some(AuthManifest {
            issuer,
            authorization_endpoint,
            token_endpoint,
            client_id,
            scopes,
            callback,
            secret,
        }))
    }
}

/// The web target's account sign-in, from `auth.web`: a same-origin cookie
/// session a backend for the page sets `HttpOnly`, so no script on the page
/// reads a token (LLP 1172.009 E5). Each path is on the page's own origin;
/// `issuer` is the configured `auth.issuer`, which keys each account's
/// partition and is the one other origin a sign-in may continue to.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub struct WebAuth {
    pub issuer: String,
    pub session: String,
    pub sign_in: String,
    pub sign_out: String,
}

/// The fix for a web build of an account app without `auth.web`.
pub const WEB_FIX: &str = "Add `auth.web` with kind `cookie-session` and same-origin `session`, `signIn` and `signOut` paths, remove the account declaration, or build for a native host";
/// The fix for an `auth.web` path the web target refuses.
pub const WEB_PATHS: &str =
    "Give `auth.web` paths on the page's own origin, such as `/auth/session`";

/// `auth.web` read from the manifest `json`: none when absent, or why it is
/// refused. An endpoint on another origin, or under any scheme, is refused
/// at build (P13): the session cookie is sent only to the page's origin.
pub fn web_auth(json: &serde_json::Value) -> Result<Option<WebAuth>, String> {
    let Some(web) = json.pointer("/auth/web") else {
        return Ok(None);
    };
    let mut web = web
        .as_object()
        .ok_or("app.json auth.web must be an object")?
        .clone();
    let mut string = |key: &str| match web.remove(key) {
        Some(serde_json::Value::String(text)) if !text.is_empty() => Ok(text),
        _ => Err(format!("app.json auth.web.{key} needs a nonempty string")),
    };
    if string("kind")? != "cookie-session" {
        return Err("app.json auth.web.kind must be `cookie-session`".into());
    }
    let mut path = |key: &str| {
        let url = string(key)?;
        if !same_origin_path(&url) {
            return Err(format!("app.json auth.web.{key} needs a path on the page's own origin, such as `/auth/session`, without a scheme, host, `//`, `\\`, percent escape, `.` or `..` segment, or fragment"));
        }
        Ok(url)
    };
    let issuer = json
        .pointer("/auth/issuer")
        .and_then(serde_json::Value::as_str)
        .filter(|issuer| endpoint_ok(issuer))
        .ok_or("app.json auth.web needs auth.issuer, an absolute HTTPS URL (HTTP only for localhost, 127.0.0.1 or [::1])")?;
    let auth = WebAuth {
        issuer: issuer.into(),
        session: path("session")?,
        sign_in: path("signIn")?,
        sign_out: path("signOut")?,
    };
    if let Some(key) = web.keys().next() {
        return Err(format!(
            "app.json auth.web has unknown key `{key}`; remove it"
        ));
    }
    Ok(Some(auth))
}

/// A path the browser resolves against the page's own origin and no other.
fn same_origin_path(url: &str) -> bool {
    let path = url.split('?').next().unwrap_or_default();
    url.starts_with('/')
        && !url.starts_with("//")
        && url_text_ok(url)
        && !url.contains('%')
        && path.split('/').skip(1).all(|s| !matches!(s, "." | ".."))
}

impl AuthManifest {
    /// The kept-secret grant derived from the manifest.
    pub fn secret_grant(&self) -> String {
        format!("secret.keep {}", self.secret)
    }
}

pub(crate) fn valid_secret(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(char::is_whitespace)
        && grants::validate(&format!("secret.keep {name}")).is_ok()
}

fn auth_whitespace(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

fn url_text_ok(url: &str) -> bool {
    !url.contains(['#', '\\']) && !url.contains(|c: char| auth_whitespace(c) || c.is_control())
}

fn endpoint_ok(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?']).next().unwrap_or_default();
    let host_end = authority
        .find(']')
        .map(|i| i + 1)
        .or_else(|| authority.find(':'))
        .unwrap_or(authority.len());
    let host = &authority[..host_end];
    url_text_ok(url)
        && !authority.is_empty()
        && !authority.contains(['@', '*', '"', '\''])
        && exact_grants::origin_of(url).is_ok_and(|origin| {
            origin.scheme == "https"
                || (origin.scheme == "http"
                    && (matches!(host, "127.0.0.1" | "[::1]")
                        || host.eq_ignore_ascii_case("localhost")))
        })
}

/// A private-use callback (RFC 8252 §7.1): a reverse-DNS scheme, then `:/` and
/// a nonempty path, or `://` and a DNS host, which some providers require of a
/// redirect URI. The host is DNS labels alone, so it carries no userinfo, port
/// or percent escape. An empty host is refused: `scheme:///path` names no
/// host, and the account link reads it as `scheme:/path`.
pub(super) fn callback_ok(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once(":/") else {
        return false;
    };
    let Some((first, labels)) = scheme.split_once('.') else {
        return false;
    };
    let located = match rest.strip_prefix('/') {
        Some(authority) => authority
            .split(['/', '?'])
            .next()
            .is_some_and(|host| host.split('.').all(dns_label)),
        None => !rest.is_empty(),
    };
    first.starts_with(|c: char| c.is_ascii_alphabetic())
        && dns_label(first)
        && labels.split('.').all(dns_label)
        && located
        && url_text_ok(url)
}

/// The names a provider's answer carries in the callback's query (RFC 6749
/// §4.1.2, RFC 9207 §2), as the account link lists them.
const ANSWER_FIELDS: [&str; 6] = [
    "code",
    "state",
    "iss",
    "error",
    "error_description",
    "error_uri",
];

/// What the account link refuses of a callback's own query: a name the
/// provider's answer carries, or a name twice. A name is read as the link's
/// URL parser reads it, form-decoded, so an escaped spelling is the same name.
pub(super) fn callback_query(url: &str) -> Result<(), String> {
    let query = url.split_once('?').map_or("", |(_, query)| query);
    let mut names = BTreeSet::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let name = form_decoded(pair.split('=').next().unwrap_or_default());
        if ANSWER_FIELDS.contains(&name.as_str()) {
            return Err(format!("app.json auth.callback's query names {name:?}, which the provider's answer carries; remove it"));
        }
        if let Some(name) = names.replace(name) {
            return Err(format!(
                "app.json auth.callback's query names {name:?} twice; keep one"
            ));
        }
    }
    Ok(())
}

/// `text` decoded as `application/x-www-form-urlencoded`: `+` is a space and
/// `%` with two hexadecimal digits is a byte, read as UTF-8 with U+FFFD for
/// each sequence that is not.
fn form_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let digit = |at: usize| {
        bytes
            .get(at)
            .and_then(|&byte| char::from(byte).to_digit(16))
    };
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match (byte, digit(at + 1), digit(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                decoded.push((high * 16 + low) as u8);
                at += 2;
            }
            (b'+', ..) => decoded.push(b' '),
            _ => decoded.push(byte),
        }
        at += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn dns_label(label: &str) -> bool {
    !label.is_empty()
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

impl CompileError {
    /// The construct an `app-auth-required` refusal names, for a target that
    /// refuses account sign-in with its own remedy rather than this one's.
    pub fn auth_required_construct(&self) -> Option<&str> {
        (self.id == "app-auth-required")
            .then(|| self.message.rsplit_once(" for ").map(|(_, name)| name))
            .flatten()
    }
}

fn auth_required(name: &str, span: Span) -> CompileError {
    CompileError {
        pass: "app",
        id: "app-auth-required".into(),
        message: format!("Add an `auth` block to app.json with `kind: oauth2-pkce` for `{name}`"),
        span,
        file: None,
        related: Box::new([]),
    }
}

// Child resources can be refused before a plan exists. Report the missing
// manifest at the imported account declaration alongside the type refusal.
pub(crate) fn missing_imported_account(root: &Path, file: &File) -> Option<CompileError> {
    let resource = file
        .components
        .iter()
        .skip(1)
        .flat_map(|c| &c.resources)
        .find(|r| r.source == "exactAccount" && r.span.source_id != 0)?;
    Manifest::read(root)
        .ok()?
        .auth()
        .ok()?
        .is_none()
        .then(|| auth_required(&resource.source, resource.span))
}

pub(crate) fn check_build(
    input: &Path,
    root: &Path,
    file: &File,
    plan: &exact_plan::Plan,
    manifest: Option<&Manifest>,
    sources: &crate::sources::Sources,
) -> Result<(), Vec<CompileError>> {
    let refusal = |id: &str, message: String, span| CompileError {
        pass: "app",
        id: id.into(),
        message,
        span,
        file: Some(
            if id == "app-manifest" {
                input
            } else {
                sources.path(span)
            }
            .into(),
        ),
        related: Box::new([]),
    };
    let auth = manifest
        .map(Manifest::auth)
        .transpose()
        .map_err(|why| vec![refusal("app-manifest", why, Span::point(1, 1))])?;
    let Some(auth) = auth.flatten() else {
        let used = file
            .collections()
            .iter()
            .find_map(|decl| Some(("partition account keep-sealed", decl.partition?.span)))
            .or_else(|| {
                let name = plan.account_call()?;
                let span = crate::grants::source_use(file, name, false);
                Some((name, span.unwrap_or(file.components[0].span)))
            });
        return used.map_or(Ok(()), |(name, span)| {
            Err(vec![sources.resolve(auth_required(name, span))])
        });
    };
    let implicit = auth.secret_grant();
    let implicit = grants::parse(&implicit).expect("the manifest validates the secret grant");
    let explicit = std::cell::LazyCell::new(|| crate::grants::kept_names(root));
    let errors: Vec<_> = file.sources.iter().flat_map(contract_lower::header_secrets).filter_map(|(name, span)| {
        let granted = valid_secret(name) && (implicit.secrets().any(|secret| secret == name)
            || explicit.iter().any(|secret| secret == name));
        (!granted).then(|| refusal("app-auth-source-secret", format!("Source secret `{name}` needs a valid `secret.keep {name}` grant or the name in app.json auth.secret"), span))
    }).collect();
    errors.is_empty().then_some(()).ok_or(errors)
}
