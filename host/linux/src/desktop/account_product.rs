//! Load a signed-in origin without opening storage during verification or callback forwarding.
use super::*;
use api::account as package_api;
use exact_auth_door::{DoorConfig, SharedStore};
use exact_secrets::LinuxStore;
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

pub(super) fn installed(id: &str) -> PathBuf {
    Path::new("/usr/lib").join(id).join("app")
}

fn package(path: &Path) -> Result<(api::App, exact_plan::Plan), String> {
    let bytes =
        fs::read(path.with_file_name("app.exact")).map_err(|_| "Missing Linux account package")?;
    package_api::decode_with_plan(&bytes)
}

fn owned(path: &Path) -> bool {
    path.canonicalize().is_ok_and(|real| real == path)
        && path
            .metadata()
            .is_ok_and(|m| m.uid() == 0 && m.mode() & 0o022 == 0)
}

pub(super) fn verify_install(id: &str, login: &package_api::AuthConfig) -> Result<(), String> {
    let path = installed(id);
    if !owned(path.parent().unwrap()) || !owned(&path) || !owned(&path.with_file_name("app.exact"))
    {
        return Err(format!(
            "Install the {id} Debian package to enable browser sign-in."
        ));
    }
    let (app, _) = package(&path)?;
    if app.id != id || app.dev || &package_api::get(&app)?.auth != login {
        return Err(format!(
            "Rebuild and reinstall {id} with the matching sign-in settings."
        ));
    }
    Ok(())
}

pub fn run(commands: bool) -> Result<(), String> {
    let provider = api::Provider::account(commands && cfg!(feature = "commands"));
    run_with(provider, commands)
}

#[cfg(feature = "script")]
pub fn run_script() -> Result<(), String> {
    run_with(api::Provider::AccountScript, true)
}

fn run_with(provider: api::Provider, commands: bool) -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (entry, args) = super::LaunchUrl::split(&args)?;
    let arg = match args {
        [] => None,
        [one] => Some(one.to_str().ok_or("Invalid Linux account argument")?),
        _ => return Err("Unexpected Linux account arguments".into()),
    };
    if arg == Some("--protocol") {
        println!("{}", provider.protocol());
        return Ok(());
    }
    let path = std::env::current_exe().map_err(|e| e.to_string())?;
    let (app, plan) = package(&path)?;
    if app.provider(&plan) != provider {
        return Err("wrong Linux account presenter".into());
    }
    entry.check(&plan)?;
    if arg == Some("--verify") {
        return Ok(());
    }
    let dev = arg == Some("--dev");
    if dev && !app.dev {
        return Err("Use a development build for --dev".into());
    }
    let options = Options::collection(commands, &plan, dev);
    let callback = arg.filter(|_| !dev);
    let system = installed(&app.id) == path;
    if !system && callback.is_some() {
        return Err("Only the installed app receives browser links".into());
    }
    let record = package_api::get(&app)?;
    if system {
        verify_install(&app.id, &record.auth)?;
    }
    let transport = package_api::Transport::for_issuer(&record.auth.issuer)?;
    let namespace = record.namespace(&app.id, system, &path)?;
    let Some(api::Payload::Account(record)) = app.payload else {
        unreachable!()
    };
    #[cfg(feature = "script")]
    let script = record.module.map(|module| (plan, module));
    let package_api::Account { auth, envelope, .. } = *record;
    browser::launch(&app.id, auth.clone(), callback, move |browser| {
        let root = data_root()?.join("accounts");
        let config = DoorConfig {
            grants: vec![auth.access_secret.clone()],
            auth,
            envelope,
            read: exact_plan::collection::CollectionPlan::decode_extended,
            base: root.join(&namespace),
            url: entry.url().into(),
            silent: Duration::from_secs(10),
        };
        let open = move || {
            let store = match transport {
                package_api::Transport::Https => LinuxStore::open_service(&root, &namespace),
                package_api::Transport::Loopback => {
                    let journal = Arc::new(Mutex::new(Vec::new()));
                    let store = LinuxStore::open(&root, &namespace, journal.clone());
                    if !journal.lock().unwrap().is_empty() {
                        eprintln!(
                            "Using private 0600 credential files for this account application."
                        );
                    }
                    store
                }
            };
            store.map(SharedStore::new).map_err(|error| match error {
                exact_secrets::SecretError::Unavailable(_) => {
                    "Start your desktop keyring service, then reopen this app.".into()
                }
                other => other.to_string(),
            })
        };
        present(
            config,
            open,
            browser,
            app.name,
            options,
            #[cfg(feature = "script")]
            script,
        )
    })
}
