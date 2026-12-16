//! A signed-in collection needs the same authority when read back from disk.
use super::*;
use exact_linux_api::{account as package, origin, Payload};

#[test]
fn seeded_account_packages_bind_the_declared_login() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/release");
    let compiled = contract::compile_path_collection_mapped(&root.join("app.contract")).unwrap();
    let auth = contract::Manifest::read(&root)
        .unwrap()
        .auth()
        .unwrap()
        .unwrap();
    let login = package::AuthConfig {
        issuer: auth.issuer,
        authorization_endpoint: auth.authorization_endpoint,
        token_endpoint: auth.token_endpoint,
        client_id: auth.client_id,
        scopes: auth.scopes,
        callback_uri: auth.callback,
        access_secret: auth.secret,
    };
    let (app, p) = package::describe(&root, compiled.envelope, login.clone(), false).unwrap();
    let bytes = encode(&app, &p).unwrap();
    assert!(decode(&bytes).is_err());
    assert!(origin::decode(&bytes).is_err());
    let saved = package::decode(&bytes).unwrap();
    assert_eq!(package::get(&saved).unwrap().auth, login);
    assert_eq!(encode(&saved, &p).unwrap(), bytes);

    let scope = |a: &package::Account, system: bool, path: &str| {
        a.namespace(&saved.id, system, Path::new(path)).unwrap()
    };
    let record = package::get(&saved).unwrap();
    let installed = scope(record, true, "/usr/lib/app");
    let portable = scope(record, false, "/a");
    assert_ne!(portable, installed);
    assert_ne!(portable, scope(record, false, "/b"));
    let mut dev = record.clone();
    dev.project = Some("a".repeat(64));
    let first = scope(&dev, false, "/a");
    assert_ne!(first, portable);
    assert_ne!(first, installed);
    assert_eq!(first, scope(&dev, false, "/rebuild"));
    dev.project = Some("b".repeat(64));
    assert_ne!(first, scope(&dev, false, "/a"));
    let mut changed = record.clone();
    changed.auth.client_id.push_str("-new");
    assert_ne!(installed, scope(&changed, true, "/usr/lib/app"));

    let rejected = |edit: fn(&mut package::Account)| {
        let mut changed = saved.clone();
        let Some(Payload::Account(record)) = &mut changed.payload else {
            unreachable!()
        };
        edit(record);
        assert!(package::decode(&encode(&changed, &p).unwrap()).is_err());
    };
    rejected(|a| a.auth.token_endpoint.push_str("/other"));
    rejected(|a| a.auth.access_secret = "wrong.key".into());
    rejected(|a| a.auth.callback_uri = "com.exact.other:/oauth".into());
    rejected(|a| a.project = Some("a".repeat(64)));
    rejected(|a| a.envelope.clear());
    let mut wrong = saved;
    wrong.id = "com.exact.other".into();
    assert!(package::decode(&encode(&wrong, &p).unwrap()).is_err());
}
