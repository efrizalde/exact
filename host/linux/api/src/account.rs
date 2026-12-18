//! Account packages bind one application, login configuration and origin (LLP 1231.000 D24).
use super::*;
pub use exact_auth_oauth::AuthConfig;
use exact_auth_oauth::{
    AuthError, HttpsTokenTransport, LoopbackHttpTransport, TokenResponse, TokenTransport,
};
use exact_plan::collection::{Admission, CollectionPlan, ORIGIN};
use url::Url;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Transport {
    Loopback,
    Https,
}

impl Transport {
    pub fn for_issuer(issuer: &str) -> Result<Self, String> {
        if issuer.strip_prefix("http://127.0.0.1:").is_some_and(|p| {
            p.parse::<u16>()
                .is_ok_and(|port| port > 0 && port.to_string() == p)
        }) {
            return Ok(Self::Loopback);
        }
        if Url::parse(issuer).is_ok_and(|u| {
            u.scheme() == "https"
                && u.port() != Some(0)
                && u.origin().ascii_serialization() == issuer
        }) {
            return Ok(Self::Https);
        }
        Err(
            "Set auth.issuer to a canonical HTTPS origin or http://127.0.0.1 with a fixed port."
                .into(),
        )
    }
}

impl TokenTransport for Transport {
    fn exchange(&self, endpoint: &Url, form: &str) -> Result<TokenResponse, AuthError> {
        match self {
            Self::Loopback => LoopbackHttpTransport.exchange(endpoint, form),
            Self::Https => HttpsTokenTransport.exchange(endpoint, form),
        }
    }
}

pub fn profile_matches(body: &[u8], expected: &str) -> bool {
    #[derive(Deserialize)]
    struct Profile {
        subject: String,
    }
    !expected.is_empty()
        && serde_json::from_slice::<Profile>(body).is_ok_and(|profile| profile.subject == expected)
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Account {
    pub auth: AuthConfig,
    pub project: Option<String>,
    #[serde(skip)]
    pub envelope: Vec<u8>,
    #[cfg(feature = "script")]
    #[serde(skip)]
    pub module: Option<Vec<u8>>,
}

pub fn links(plan: &Plan) -> exact_core_plan::Links {
    exact_core_plan::Links {
        data: exact_core_link::development(plan, exact_core_plan::StyleColumn::Neutral, true).data,
        ..desktop_links()
    }
}

impl Account {
    pub(super) fn encode(&self, bytes: &mut Vec<u8>) -> Result<(), String> {
        serde_json::to_writer(&mut *bytes, self).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        #[cfg(feature = "script")]
        if let Some(module) = &self.module {
            script::pack(bytes, &self.envelope, module);
            return Ok(());
        }
        bytes.extend_from_slice(&self.envelope);
        Ok(())
    }

    /// Only the host knows where its executable is installed. Keep project,
    /// portable and installed records disjoint even when the app IDs match.
    pub fn namespace(&self, id: &str, installed: bool, path: &Path) -> Result<String, String> {
        let mut scope = Sha256::new();
        scope.update(serde_json::to_vec(&self.auth).map_err(|e| e.to_string())?);
        let role = if installed {
            "installed"
        } else if let Some(project) = &self.project {
            scope.update(project.as_bytes());
            "developer"
        } else {
            scope.update(path.as_os_str().as_encoded_bytes());
            "portable"
        };
        Ok(format!("org.exact3.{role}.p{:x}.{id}", scope.finalize()))
    }

    fn plan(&self) -> Result<Plan, String> {
        let envelope = CollectionPlan::decode_with_account(
            &self.envelope,
            Admission::Open,
            CollectionPlan::decode_extended,
        )
        .map_err(|e| format!("Unsupported Linux account collection: {e}"))?;
        let plan = envelope.plan();
        if envelope.account_partition().is_none()
            || envelope.declaration().authority != ORIGIN
            || plan.app_id.is_empty()
        {
            return Err(
                "Linux sign-in requires an account partition with its own application ID".into(),
            );
        }
        origin::presentation(&envelope)?;
        let auth = &self.auth;
        auth.validate()
            .map_err(|_| "Invalid sign-in configuration")?;
        if auth.callback_uri != format!("{}:/oauth", plan.app_id) {
            return Err("Set auth.callback to the app ID followed by :/oauth".into());
        }
        let issuer = &auth.issuer;
        Transport::for_issuer(issuer)?;
        if auth.authorization_endpoint != format!("{issuer}/oauth/authorize")
            || auth.token_endpoint != format!("{issuer}/oauth/token")
            || auth.scopes.is_empty()
        {
            return Err("Set auth endpoints to /oauth/authorize and /oauth/token at the issuer and declare scopes.".into());
        }
        let profile = format!("{issuer}/api/me");
        let bearer = format!("Bearer {{secret:{}}}", auth.access_secret);
        for request in &plan.fetches {
            if plan.str(request.method) != "GET"
                || plan.str(request.url) != profile
                || !plan.str(request.body).is_empty()
                || !request.params.is_empty()
                || !plan
                    .fetch_parts(request.headers)
                    .eq([("Authorization", bearer.as_str())])
            {
                return Err("Linux account requests must read /api/me at the declared issuer with auth.secret".into());
            }
        }
        #[cfg(feature = "script")]
        if let Some(module) = &self.module {
            if !exact_core_plan::has_app_sources(plan) || !plan.modules.is_empty() {
                return Err("Use declared application calls without native modules for Linux account scripts.".into());
            }
            script::IbexAppCarrier::verify_plan_exports(plan, module)?;
        }
        for (i, source) in plan.sources.iter().enumerate() {
            let name = plan.str(source.name);
            #[cfg(feature = "script")]
            if self.module.is_some()
                && !exact_plan::host_owned_source(name)
                && plan.fetch_named(name).is_none()
            {
                continue;
            }
            let native = exact_plan::is_account_source(name) || name == "exactTime";
            let requests = plan
                .fetches
                .iter()
                .filter(|r| r.source.0 as usize == i)
                .count();
            if (!native && exact_plan::host_owned_source(name)) || requests != usize::from(!native)
            {
                return Err(format!("Unsupported Linux account source {name}"));
            }
        }
        Ok(envelope.into_plan())
    }
}

fn check(app: &App, project: Option<&str>) -> Result<(), String> {
    if app.dev != project.is_some()
        || project
            .is_some_and(|value| value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()))
        || app.world.is_some()
        || app.regions.is_some()
        || !app.images.empty()
        || !app.vectors.is_empty()
    {
        return Err(
            "Linux account apps require an isolated origin without game, image or region providers"
                .into(),
        );
    }
    Ok(())
}

pub fn describe(
    root: &Path,
    envelope: Vec<u8>,
    auth: AuthConfig,
    dev: bool,
) -> Result<(App, Plan), String> {
    prepare(
        root,
        envelope,
        auth,
        dev,
        #[cfg(feature = "script")]
        None,
    )
}

pub fn prepare(
    root: &Path,
    envelope: Vec<u8>,
    auth: AuthConfig,
    dev: bool,
    #[cfg(feature = "script")] module: Option<Vec<u8>>,
) -> Result<(App, Plan), String> {
    let project = if dev {
        let path = root.canonicalize().map_err(|e| e.to_string())?;
        Some(format!(
            "{:x}",
            Sha256::digest(path.as_os_str().as_encoded_bytes())
        ))
    } else {
        None
    };
    let account = Account {
        auth,
        project,
        envelope,
        #[cfg(feature = "script")]
        module,
    };
    let plan = account.plan()?;
    let app = describe_inner(root, &plan, dev, Some(Payload::Account(Box::new(account))))?;
    check(&app, get(&app)?.project.as_deref())?;
    Ok((app, plan))
}

pub fn get(app: &App) -> Result<&Account, String> {
    match &app.payload {
        Some(Payload::Account(account)) => Ok(account),
        _ => Err("Expected a Linux account application".into()),
    }
}

pub fn decode(bytes: &[u8]) -> Result<App, String> {
    decode_with_plan(bytes).map(|v| v.0)
}

pub fn decode_with_plan(bytes: &[u8]) -> Result<(App, Plan), String> {
    let (mut header, payload) = unpack(bytes)?;
    let split = payload
        .iter()
        .position(|&b| b == b'\n')
        .ok_or("Missing Linux account record")?;
    let mut account: Account =
        serde_json::from_slice(&payload[..split]).map_err(|_| "Invalid Linux account record")?;
    let bytes = &payload[split + 1..];
    #[cfg(feature = "script")]
    let bytes = if header
        .protocol
        .starts_with(&Provider::AccountScript.protocol())
    {
        let (envelope, module) = script::split_module(bytes)?;
        account.module = Some(module.to_vec());
        envelope
    } else {
        bytes
    };
    account.envelope = bytes.to_vec();
    let plan = account.plan()?;
    check(&header.app, account.project.as_deref())?;
    header.app.payload = Some(Payload::Account(Box::new(account)));
    let app = validate_header::<false, false>(header, &plan)?;
    Ok((app, plan))
}
