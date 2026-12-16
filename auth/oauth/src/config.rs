use crate::AuthError;
use std::collections::BTreeSet;
use url::Url;

const ACCESS_NAME_HELP: &str =
    "Use an access secret name matching [a-z0-9._-]{1,64} without a leading period.";

const AUTHORIZE_FIELDS: &[&str] = &[
    "response_type",
    "client_id",
    "redirect_uri",
    "scope",
    "state",
    "code_challenge",
    "code_challenge_method",
];
const TOKEN_FIELDS: &[&str] = &[
    "grant_type",
    "code",
    "client_id",
    "redirect_uri",
    "code_verifier",
    "refresh_token",
];
const CALLBACK_FIELDS: &[&str] = &[
    "code",
    "state",
    "iss",
    "error",
    "error_description",
    "error_uri",
];

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthConfig {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub client_id: String,
    pub scopes: Vec<String>,
    pub callback_uri: String,
    pub access_secret: String,
}

pub(crate) struct Endpoints {
    pub(crate) authorization: Url,
    pub(crate) token: Url,
    pub(crate) callback: Url,
}

impl AuthConfig {
    pub fn validate(&self) -> Result<(), AuthError> {
        self.endpoints().map(|_| ())
    }

    pub(crate) fn endpoints(&self) -> Result<Endpoints, AuthError> {
        let endpoint_help = "Use an HTTPS or loopback HTTP URL without credentials or fragments.";
        if parse_endpoint(&self.issuer).is_none() {
            return Err(AuthError::InvalidConfig(endpoint_help));
        }
        let authorization = parse_endpoint(&self.authorization_endpoint)
            .filter(|url| clean_query(url, AUTHORIZE_FIELDS))
            .ok_or(AuthError::InvalidConfig(
                "Use a valid authorization URL and omit OAuth parameters from its query.",
            ))?;
        let token = parse_endpoint(&self.token_endpoint)
            .filter(|url| clean_query(url, TOKEN_FIELDS))
            .ok_or(AuthError::InvalidConfig(
                "Use a valid token URL and omit OAuth parameters from its query.",
            ))?;
        let callback = callback_url(&self.callback_uri)?;
        if self.client_id.trim().is_empty() || self.client_id.chars().any(char::is_control) {
            return Err(AuthError::InvalidConfig(
                "Configure a valid OAuth client ID without control characters.",
            ));
        }
        if self
            .scopes
            .iter()
            .any(|s| s.is_empty() || s.chars().any(|c| c.is_whitespace() || c.is_control()))
        {
            return Err(AuthError::InvalidConfig(
                "Configure OAuth scopes without whitespace or control characters.",
            ));
        }
        if exact_secrets::check_app_name(&self.access_secret).is_err() {
            return Err(AuthError::InvalidConfig(ACCESS_NAME_HELP));
        }
        Ok(Endpoints {
            authorization,
            token,
            callback,
        })
    }
}

/// The scheme a system sign-in sheet waits on for `callback_uri`, by the rule
/// [`AuthConfig::validate`] applies to the callback.
pub fn callback_scheme(callback_uri: &str) -> Result<String, AuthError> {
    callback_url(callback_uri).map(|url| url.scheme().to_owned())
}

fn callback_url(raw: &str) -> Result<Url, AuthError> {
    parse_callback(raw)
        .filter(|url| clean_query(url, CALLBACK_FIELDS))
        .ok_or(AuthError::InvalidConfig(
            "Use a custom callback scheme and omit OAuth parameters from its query.",
        ))
}

fn clean_query(url: &Url, reserved: &[&str]) -> bool {
    let mut keys = BTreeSet::new();
    url.query_pairs()
        .all(|(name, _)| !reserved.contains(&name.as_ref()) && keys.insert(name))
}

pub(crate) fn parse_endpoint(raw: &str) -> Option<Url> {
    let (_, address) = raw.split_once(':')?;
    let authority = address.strip_prefix("//")?.split(['/', '?', '#']).next()?;
    let url = parse_url(raw)?;
    if authority.is_empty() || url.host().is_none() || url.port() == Some(0) {
        return None;
    }
    let raw_host = authority.split(':').next()?;
    match url.scheme() {
        "https" => Some(url),
        "http" if raw_host == "127.0.0.1" || raw_host.eq_ignore_ascii_case("localhost") => {
            Some(url)
        }
        _ => None,
    }
}

pub(crate) fn parse_callback(raw: &str) -> Option<Url> {
    let url = parse_url(raw)?;
    (!url.cannot_be_a_base()
        && !matches!(
            url.scheme(),
            "http"
                | "https"
                | "ws"
                | "wss"
                | "javascript"
                | "data"
                | "file"
                | "ftp"
                | "about"
                | "blob"
                | "mailto"
                | "tel"
                | "sms"
        )
        && (url.host().is_some() || !url.path().is_empty()))
    .then_some(url)
}

fn parse_url(raw: &str) -> Option<Url> {
    if raw.trim() != raw || raw.contains('\\') || raw.bytes().any(|byte| byte.is_ascii_control()) {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    let (_, after_scheme) = raw.split_once(':')?;
    let authority = after_scheme
        .strip_prefix("//")
        .and_then(|part| part.split(['/', '?', '#']).next());
    (url.fragment().is_none() && authority.is_none_or(|part| !part.contains('@'))).then_some(url)
}
