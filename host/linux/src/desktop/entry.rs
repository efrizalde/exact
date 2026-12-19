use super::{api, Action, Cell, Rc, Sender};
use gtk4::prelude::*;
use std::ffi::OsString;

/// Immutable launch input. The running engine owns the current URL.
#[derive(Clone, Default)]
pub struct LaunchUrl(Option<String>);

impl LaunchUrl {
    pub fn split(args: &[OsString]) -> Result<(Self, &[OsString]), String> {
        if !args.iter().any(|arg| arg == "--url") {
            return Ok((Self::default(), args));
        }
        let usage = "Use --url /path?query by itself with a local application path.";
        let [flag, raw] = args else {
            return Err(usage.into());
        };
        let path = raw.to_str().ok_or(usage)?;
        if flag != "--url" || !api::origin::local_path(path) {
            return Err(usage.into());
        }
        Ok((Self(Some(path.into())), &[]))
    }

    #[cfg(feature = "signed-updates")]
    pub fn explicit(&self) -> bool {
        self.0.is_some()
    }

    pub fn url(&self) -> &str {
        self.0.as_deref().unwrap_or("/")
    }

    pub fn check(&self, plan: &exact_plan::Plan) -> Result<(), String> {
        let Some(path) = self.0.as_deref() else {
            return Ok(());
        };
        if plan.router.is_none() {
            return if path == "/" {
                Ok(())
            } else {
                Err("Use / for an application without routes.".into())
            };
        }
        let (routes, _) = (exact_core_plan::ROUTES.launch)(plan, path)?;
        // The launch table records some refusals alongside a fallback root.
        if routes.launch_refusal().is_some() || routes.canonical_url(path).is_err() {
            return Err("Use a path and query declared by this application.".into());
        }
        Ok(())
    }
}

pub(super) struct Package<B = Vec<u8>>(B);

impl<B: AsRef<[u8]>> Package<B> {
    pub(super) fn decode<T>(
        self,
        read: impl FnOnce(&[u8]) -> Result<T, String>,
    ) -> Result<T, String> {
        read(self.0.as_ref())
    }
}

impl Package {
    // Keep one decoder for verification and launch, including threaded preparation.
    #[inline(never)]
    fn read<const MOTION: bool>(
        bytes: &[u8],
        provider: api::Provider,
        dev: bool,
        entry: &LaunchUrl,
    ) -> Result<(api::App, exact_plan::Plan), String> {
        const DATA: bool = cfg!(any(feature = "reads", feature = "local"));
        let (app, plan) = api::open_window::<MOTION, DATA>(bytes)?;
        if provider != app.provider(&plan) || (dev && !app.dev) {
            return Err("wrong Linux host or launch mode".into());
        }
        entry.check(&plan)?;
        Ok((app, plan))
    }

    pub(super) fn open<const MOTION: bool>(
        self,
        provider: api::Provider,
        dev: bool,
        entry: &LaunchUrl,
    ) -> Result<(api::App, exact_plan::Plan), String> {
        self.prepare(
            |bytes| Self::read::<MOTION>(bytes, provider, dev, entry),
            || {
                gtk4::init().map_err(|e| e.to_string())?;
                // The first widget would otherwise wait for GTK to load the theme.
                let _ = gtk4::Settings::default();
                Ok(())
            },
        )
    }

    // Only the caller touches GTK. Leave small packages on the ordinary
    // path where the first window initializes the display.
    fn prepare<T: Send>(
        self,
        read: impl Fn(&[u8]) -> Result<T, String> + Sync,
        init: impl FnOnce() -> Result<(), String>,
    ) -> Result<T, String> {
        // Compressed galleries can be small on disk. PNG signatures only
        // guide scheduling. A stray match cannot bypass package validation.
        let mut images = self.0.windows(8).filter(|w| *w == b"\x89PNG\r\n\x1a\n");
        let size = self.0.len();
        if size < 128 * 1024 || (size < 1024 * 1024 && images.nth(1).is_none()) {
            return self.decode(read);
        }
        std::thread::scope(|scope| {
            let builder = std::thread::Builder::new().stack_size(8 * 1024 * 1024);
            let Ok(check) = builder.spawn_scoped(scope, || read(&self.0)) else {
                return read(&self.0);
            };
            let display = init();
            let app = check.join().unwrap()?;
            display.map(|()| app)
        })
    }
}

pub(super) fn package_for<const MOTION: bool>(
    provider: api::Provider,
) -> Result<Option<(Package, bool, LaunchUrl)>, String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (entry, args) = LaunchUrl::split(&args)?;
    if args.len() == 1 && args[0] == "--protocol" {
        println!("{}", provider.protocol());
        return Ok(None);
    }
    let dev = args.len() == 1 && args[0] == "--dev";
    let path = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("app.exact");
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(feature = "origin")]
    if provider.base() == api::Provider::Origin && args.len() == 1 && args[0] == "--verify" {
        super::origin::decode(&bytes, provider)?;
        return Ok(None);
    }
    #[cfg(feature = "activities")]
    if provider == api::Provider::Activities && args.len() == 1 && args[0] == "--verify" {
        api::activity::decode(&bytes)?;
        return Ok(None);
    }
    #[cfg(feature = "activity-queries")]
    if provider == api::Provider::ActivityQueries && args.len() == 1 && args[0] == "--verify" {
        api::activity::decode_queries(&bytes, &path.with_file_name(api::live::FILE))?;
        return Ok(None);
    }
    #[cfg(feature = "facts")]
    if provider.is_facts() && args.len() == 1 && args[0] == "--verify" {
        api::delivery::decode_for(&bytes, provider)?;
        return Ok(None);
    }
    #[cfg(feature = "queries")]
    let queries = match provider {
        api::Provider::Queries => true,
        #[cfg(feature = "query-clock")]
        api::Provider::TimedQueries => true,
        _ => false,
    };
    #[cfg(feature = "queries")]
    if queries && args.len() == 1 && args[0] == "--verify" {
        api::live::decode(&bytes, &path.with_file_name(api::live::FILE), provider)?;
        return Ok(None);
    }
    #[cfg(feature = "script")]
    if matches!(
        provider.base(),
        api::Provider::Script | api::Provider::Documents
    ) && args.len() == 1
        && args[0] == "--verify"
    {
        api::script::decode_window::<MOTION>(&bytes, provider)?;
        return Ok(None);
    }
    #[cfg(feature = "providers")]
    if provider == api::Provider::Providers && args.len() == 1 && args[0] == "--verify" {
        return Ok(Some((Package(bytes), false, entry)));
    }
    if args.len() == 1 && args[0] == "--verify" {
        Package::read::<MOTION>(&bytes, provider, false, &entry)?;
        return Ok(None);
    }
    if !args.is_empty() && !dev {
        return Err("unexpected Linux host arguments".into());
    }
    Ok(Some((Package(bytes), dev, entry)))
}

#[cfg(test)]
#[path = "../../tests/desktop/entry.rs"]
mod tests;

pub(super) fn new_window(name: &str) -> gtk4::Window {
    gtk4::Window::builder()
        .title(name)
        .default_width(540)
        .default_height(480)
        .build()
}

// GTK needs the title bar before the window is realized. A later route
// or dialog can need Back even if the first frame does not.
pub(super) fn system_titlebar(plan: &exact_plan::Plan) -> bool {
    plan.router.is_none()
        && !plan.bindings.iter().any(|binding| {
            binding.kind == exact_plan::BindingKind::Prop
                && binding.id == exact_core_plan::vocab::PropId::SemanticTag as u16
                && exact_core_plan::literal_value(plan, &binding)
                    .as_ref()
                    .and_then(|value| value.as_str())
                    .is_none_or(|tag| tag == "dialog")
        })
}

pub(super) fn back_button(
    window: &gtk4::Window,
    system_titlebar: bool,
    input: Sender<Action>,
    visit: Rc<Cell<Option<u64>>>,
) -> Option<gtk4::Button> {
    if system_titlebar {
        return None;
    }
    let header = gtk4::HeaderBar::new();
    let back = gtk4::Button::with_label("Back");
    back.set_visible(false);
    header.pack_start(&back);
    window.set_titlebar(Some(&header));
    back.connect_clicked(move |_| {
        if let Some(v) = visit.get() {
            let _ = input.send(Action::Back(v));
        }
    });
    Some(back)
}

pub(super) fn launch(url: &str, parent: Option<&gtk4::Window>) {
    gtk4::UriLauncher::new(url).launch(parent, None::<&gtk4::gio::Cancellable>, |result| {
        if let Err(error) = result {
            eprintln!("Could not open link: {error}");
        }
    });
}
