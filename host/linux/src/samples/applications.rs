//! Compiled applications with separate, statically linked region registries.
use super::*;
use exact_core_plan::remote::{resolve, Site};
use exact_linux_api::{self as api, regions::Profile};
use exact_plan::Plan;

use futures_channel::oneshot;
use std::path::PathBuf;

#[derive(Clone)]
pub(super) struct Warning(std::sync::Arc<std::sync::Mutex<Option<oneshot::Sender<()>>>>);

impl Warning {
    pub fn channel() -> (Self, oneshot::Receiver<()>) {
        let (tx, rx) = oneshot::channel();
        (
            Self(std::sync::Arc::new(std::sync::Mutex::new(Some(tx)))),
            rx,
        )
    }
    pub fn show(&self) {
        if let Some(tx) = self.0.lock().unwrap().take() {
            let _ = tx.send(());
        }
    }
}

fn assistant(
    app: api::App,
    plan: Plan,
    entry: exact_linux::desktop::LaunchUrl,
    sites: Vec<Site>,
    dir: PathBuf,
) -> Result<(), String> {
    let (warning, signal) = Warning::channel();
    let (service, worker) = service::Service::start(sites, dir, warning);
    let result = exact_linux::desktop::regions::present(app, plan, entry, service, signal);
    let stopped = worker
        .join()
        .map_err(|_| "Notes Assistant service failed")?;
    result.and(stopped.map_err(error))
}

pub fn installed() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (entry, args) = exact_linux::desktop::LaunchUrl::split(&args)?;
    if args.len() > 1 {
        return Err("unexpected Linux sample arguments".into());
    }
    let arg = args
        .first()
        .map(|arg| arg.to_str().ok_or("Expected a UTF-8 launch mode"))
        .transpose()?;
    match arg {
        Some("--protocol") => {
            println!("{}", api::Provider::Regions.protocol());
            return Ok(());
        }
        Some("--frames") => return frames::serve().map_err(error),
        Some("--assistant-service") => return service::serve().map_err(error),
        Some("--verify" | "--dev") | None => (),
        _ => return Err("unknown Linux sample launch mode".into()),
    }
    let path = std::env::current_exe()
        .map_err(error)?
        .with_file_name("app.exact");
    let bytes = std::fs::read(path).map_err(error)?;
    let (mut app, plan) = api::regions::decode(&bytes)?;
    entry.check(&plan)?;
    let profile = app.regions.ok_or("no region profile")?;
    let manifest = match profile {
        Profile::Assistant => exact_sdui_server::assistant::manifest(),
        Profile::Showcase => exact_sdui_server::demo::demo_manifest(),
    };
    if profile.envelope() != manifest.envelope_digest() {
        return Err("region registry differs from the installed presenter".into());
    }
    let sites = resolve(&plan, profile.declarations())?;
    if arg == Some("--verify") {
        return Ok(());
    }
    if arg == Some("--dev") && !app.dev {
        return Err("this package has no development handshake".into());
    }
    app.dev = arg == Some("--dev");
    glib::set_prgname(Some(&app.id));
    let dir = glib::user_data_dir()
        .join("exact")
        .join(&app.id)
        .join(profile.name());
    std::fs::create_dir_all(&dir).map_err(error)?;
    let lock = std::fs::File::create(dir.join("session.lock")).map_err(error)?;
    lock.try_lock()
        .map_err(|_| format!("{} is already open", app.name))?;
    match profile {
        Profile::Assistant => assistant(app, plan, entry, sites, dir),
        Profile::Showcase => compiled::launch(app, plan, entry, sites, dir),
    }
}
