//! Bind one installed login route to the primary application (LLP 1231.000 D24).
use super::*;
use gtk4::gio::{self, AppInfo, AppLaunchContext, Application, ApplicationFlags};
use std::sync::Mutex;
use url::Url;

struct Pending {
    state: String,
    send: Sender<Result<String, AuthError>>,
}

#[derive(Clone)]
pub(super) struct Browser {
    pub(super) route: Route,
    pub(super) window: Rc<glib::WeakRef<Window>>,
}

#[derive(Clone)]
pub(super) struct Route {
    id: String,
    auth: api::account::AuthConfig,
    pending: Arc<Mutex<Option<Pending>>>,
}

fn state(uri: &str) -> Option<String> {
    let url = Url::parse(uri).ok()?;
    let mut values = url.query_pairs().filter(|(key, _)| key == "state");
    let value = values.next()?.1.into_owned();
    (!value.is_empty() && values.next().is_none()).then_some(value)
}

pub(super) enum Notice {
    Waiting(gio::Cancellable, Sender<Result<String, AuthError>>),
    Problem(String),
}

pub(super) fn listen(
    window: Rc<glib::WeakRef<Window>>,
    mut notices: futures_channel::mpsc::UnboundedReceiver<Notice>,
) -> glib::JoinHandle<()> {
    glib::MainContext::default().spawn_local(async move {
        while let Some(notice) = notices.next().await {
            let Some(window) = window.upgrade() else {
                break;
            };
            match notice {
                Notice::Problem(reason) => gtk4::AlertDialog::builder()
                    .message("Sign-in unavailable")
                    .modal(false)
                    .detail(reason)
                    .buttons(["Close"])
                    .build()
                    .show(Some(&window)),
                Notice::Waiting(cancel, send) => {
                    if cancel.is_cancelled() {
                        continue;
                    }
                    gtk4::AlertDialog::builder()
                        .message("Complete sign-in in your browser")
                        .modal(false)
                        .buttons(["Cancel"])
                        .cancel_button(0)
                        .build()
                        .choose(Some(&window), Some(&cancel), move |selected| {
                            if selected.is_ok() {
                                let _ = send.send(Err(AuthError::AuthorizationRefused));
                            }
                        });
                }
            }
        }
    })
}

impl Route {
    fn installed(&self) -> Result<(), String> {
        product::verify_install(&self.id, &self.auth)?;
        let remedy = || {
            format!(
                "Set {}.desktop as the handler for {} links in your desktop settings.",
                self.id, self.id
            )
        };
        let entry = AppInfo::default_for_uri_scheme(&self.id)
            .and_then(|info| info.downcast::<gio::DesktopAppInfo>().ok())
            .ok_or_else(remedy)?;
        let args = entry
            .commandline()
            .and_then(|cmd| glib::shell_parse_argv(cmd).ok())
            .ok_or_else(remedy)?;
        let expected = [product::installed(&self.id).into_os_string(), "%u".into()];
        if entry.boolean("DBusActivatable")
            || entry.id().as_deref() != Some(&format!("{}.desktop", self.id))
            || args != expected
        {
            return Err(remedy());
        }
        Ok(())
    }

    pub(super) fn authorize(
        &self,
        url: &str,
        notices: &UnboundedSender<Notice>,
    ) -> Result<String, AuthError> {
        let problem = |reason| {
            let _ = notices.unbounded_send(Notice::Problem(reason));
            AuthError::AuthorizationRefused
        };
        self.installed().map_err(problem)?;
        let state = state(url).ok_or(AuthError::InvalidCallback)?;
        let (send, receive) = mpsc::channel();
        *self.pending.lock().unwrap() = Some(Pending {
            state: state.clone(),
            send: send.clone(),
        });
        let cancel = gio::Cancellable::new();
        let _ = notices.unbounded_send(Notice::Waiting(cancel.clone(), send));
        let result = AppInfo::launch_default_for_uri(url, AppLaunchContext::NONE)
            .map_err(|_| problem("Choose a default web browser and try again.".into()))
            .and_then(|_| {
                receive
                    .recv_timeout(Duration::from_secs(180))
                    .map_err(|_| problem("Sign-in timed out. Try again.".into()))?
            });
        self.pending.lock().unwrap().take_if(|p| p.state == state);
        cancel.cancel();
        if result.is_ok() {
            self.installed().map_err(problem)?;
        }
        result
    }

    fn deliver(&self, uri: &str) -> bool {
        let Some((route, _)) = uri.split_once('?') else {
            return false;
        };
        if route != self.auth.callback_uri || uri.contains('#') {
            return false;
        }
        // Route before consuming the slot. The door validates the complete reply.
        let Some(state) = state(uri) else {
            return false;
        };
        self.pending
            .lock()
            .unwrap()
            .take_if(|p| p.state == state)
            .is_some_and(|pending| pending.send.send(Ok(uri.to_owned())).is_ok())
    }
}

/// A callback launch only forwards the URI. Open app data on primary activation.
pub(super) fn launch(
    id: &str,
    auth: api::account::AuthConfig,
    callback: Option<&str>,
    start: impl FnOnce(Browser) -> Result<(), String> + 'static,
) -> Result<(), String> {
    let bus_id = format!("org.exact3.Login.{id}");
    if !Application::id_is_valid(&bus_id) {
        return Err("Invalid Linux account application identity".into());
    }
    let mut argv = vec![id];
    if let Some(uri) = callback {
        if !uri.starts_with(&format!("{id}:/")) {
            return Err("Unexpected application argument".into());
        }
        argv.push(uri);
    }
    let app = Application::new(Some(&bus_id), ApplicationFlags::HANDLES_OPEN);
    let browser = Browser {
        route: Route {
            id: id.to_owned(),
            auth,
            pending: Default::default(),
        },
        window: Rc::default(),
    };
    let primary = browser.clone();
    app.connect_open(move |_, files, _| {
        if matches!(files, [file] if primary.route.deliver(&file.uri())) {
            if let Some(window) = primary.window.upgrade() {
                window.present();
            }
        }
    });
    let result = Rc::new(RefCell::new(Ok(())));
    let answer = result.clone();
    let on_start = RefCell::new(Some(start));
    app.connect_activate(move |application| {
        let start = on_start.borrow_mut().take();
        if let Some(start) = start {
            *answer.borrow_mut() = if application.dbus_connection().is_some() {
                start(browser.clone())
            } else {
                Err("A desktop session bus is required".into())
            };
        } else if let Some(window) = browser.window.upgrade() {
            window.present();
        }
    });
    app.register(gio::Cancellable::NONE)
        .map_err(|_| "Cannot register the desktop sign-in receiver")?;
    if callback.is_none() && app.is_remote() {
        return Err(format!(
            "Close the running copy of {id} before starting another build."
        ));
    }
    if app.run_with_args(&argv) != glib::ExitCode::SUCCESS {
        return Err("Cannot start the desktop application".into());
    }
    result.replace(Ok(()))
}
