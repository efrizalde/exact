//! One application service, one engine and input queue per window (LLP 1231.000 D15).
use super::*;
use exact_plan::Plan;

fn launch<const MOTION: bool, const TRANSFER: bool>(
    window: api::DataWindow,
) -> Result<Option<(api::App, Plan, LaunchUrl, bool)>, String> {
    let provider = window.presenter(MOTION, TRANSFER);
    let Some((bundle, dev, entry)) = package_for::<MOTION>(provider)? else {
        return Ok(None);
    };
    let (app, plan) = bundle.decode(api::decode_for::<MOTION>)?;
    entry.check(&plan)?;
    if provider != app.provider(&plan) || (dev && !app.dev) {
        return Err("wrong Linux host or launch mode".into());
    }
    Ok(Some((app, plan, entry, dev)))
}

#[cfg(feature = "local")]
pub fn local<const MOTION: bool, const TRANSFER: bool>() -> Result<(), String> {
    use std::sync::{Arc, Mutex};
    let Some((app, plan, entry, dev)) = launch::<MOTION, TRANSFER>(api::DataWindow::Local)? else {
        return Ok(());
    };
    let store = Arc::new(Mutex::new(crate::local::Local::launch(&app)?));
    windows::sessions::<MOTION, _, _, _>(app, plan, entry, dev, move |options, _, _, _| {
        options.drain_on_close = true;
        let store = store.clone();
        move |_: &Plan| Ok(((), store))
    })
}

#[cfg(feature = "local")]
impl Http for std::sync::Arc<std::sync::Mutex<crate::local::Local>> {
    fn fetch(&mut self, method: &str, url: &str, body: &[u8]) -> exact_engine_api::Reply {
        match self.lock() {
            Ok(mut store) => store.fetch(method, url, body),
            Err(_) => exact_engine_api::Reply::Failed {
                kind: exact_engine_api::FailureKind::Refused,
                message: "local store unavailable".into(),
            },
        }
    }
}

#[cfg(feature = "reads")]
pub fn reads<const MOTION: bool, const TRANSFER: bool>() -> Result<(), String> {
    let Some((app, plan, entry, dev)) = launch::<MOTION, TRANSFER>(api::DataWindow::Reads)? else {
        return Ok(());
    };
    let pool = crate::reads::Reads::open()?;
    windows::sessions::<MOTION, _, _, _>(app, plan, entry, dev, move |_, _, _, _| {
        let pool = pool.clone();
        move |_: &Plan| Ok(((), pool))
    })
}

#[cfg(feature = "sends")]
pub fn sends<const MOTION: bool, const TRANSFER: bool>() -> Result<(), String> {
    let Some((app, plan, entry, dev)) = launch::<MOTION, TRANSFER>(api::DataWindow::Sends)? else {
        return Ok(());
    };
    let path = data_dir(&app)?.join("submissions");
    let service = crate::sends::Service::open(&path, &plan)?;
    windows::sessions::<MOTION, _, _, _>(
        app,
        plan,
        entry,
        dev,
        move |options, id, input, closing| {
            let (sender, notices) = unbounded();
            options.drain_on_close = true;
            options.notices = Some(notices);
            let service = service.clone();
            move |_: &Plan| {
                let window = service.window(id, sender, closing, move || {
                    let _ = input.send(Action::Wake);
                })?;
                Ok(((), window))
            }
        },
    )
}
