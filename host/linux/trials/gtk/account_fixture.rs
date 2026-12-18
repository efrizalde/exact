//! Exercise the account presenter with a private provider and disposable data.
use exact_auth_door::DoorConfig;
use exact_auth_oauth::AuthConfig;
use exact_auth_test_idp::{IdpConfig, TestIdp};
use exact_plan::collection::CollectionPlan;

use std::time::Duration;

pub struct Notebook {
    pub config: DoorConfig,
    pub provider: TestIdp,
    pub data: tempfile::TempDir,
}

pub const NOTES: &str = include_str!("../../../../apps/notes/release/app.contract");

pub fn notebook(source: &str) -> Result<Notebook, String> {
    let project = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = project.path();
    let provider = TestIdp::spawn(IdpConfig {
        accounts: vec!["north".into(), "south".into()],
        allowed_callback_schemes: vec!["com.exact.notebookauth".into()],
        ..Default::default()
    })
    .map_err(|e| e.to_string())?;
    let issuer = provider.issuer();
    for (name, source) in [
        (
            "app.json",
            include_str!("../../../../apps/notes/release/app.json"),
        ),
        ("app.contract", source),
    ] {
        std::fs::write(
            root.join(name),
            source.replace("http://127.0.0.1:8787", issuer),
        )
        .map_err(|e| e.to_string())?;
    }
    let c = contract::compile_path_collection_mapped(&root.join("app.contract"))
        .map_err(|e| format!("{e:?}"))?;
    let manifest = contract::Manifest::read(root)?;
    let auth = manifest.auth()?.ok_or("missing account configuration")?;
    let config = DoorConfig {
        grants: vec![auth.secret.clone()],
        auth: AuthConfig {
            issuer: auth.issuer,
            authorization_endpoint: auth.authorization_endpoint,
            token_endpoint: auth.token_endpoint,
            client_id: auth.client_id,
            scopes: auth.scopes,
            callback_uri: auth.callback,
            access_secret: auth.secret,
        },
        envelope: c.envelope,
        read: CollectionPlan::decode_extended,
        base: root.to_owned(),
        url: "/".into(),
        silent: Duration::from_secs(10),
    };
    Ok(Notebook {
        config,
        provider,
        data: project,
    })
}
