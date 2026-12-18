//! Desktop input stays live while the app has a pinned preference.
use super::{worker::Action, Sender};
use crate::paint::Palette;
use gtk4::{gio, glib, prelude::*, Settings, Window};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct System {
    pub dark: bool,
    pub accent: Option<u32>,
}

pub(super) fn resolve(preference: u8, system: System) -> Palette {
    let dark = match preference {
        1 => false,
        2 => true,
        _ => system.dark,
    };
    Palette {
        dark,
        styled: dark || preference == 1,
        system_accent: system.accent,
        ..Default::default()
    }
}

fn desktop() -> Option<gio::Settings> {
    let schema =
        gio::SettingsSchemaSource::default()?.lookup("org.gnome.desktop.interface", true)?;
    schema
        .has_key("color-scheme")
        .then(|| gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None))
}

fn dark(gtk: &Settings, desktop: Option<&gio::Settings>) -> bool {
    if let Some(settings) = desktop {
        match settings.string("color-scheme").as_str() {
            "prefer-dark" => return true,
            "prefer-light" => return false,
            _ => {}
        }
    }
    gtk.is_gtk_application_prefer_dark_theme()
        || gtk.gtk_theme_name().is_some_and(|name| {
            let theme = name.to_ascii_lowercase();
            theme.ends_with("-dark") || theme.ends_with(":dark")
        })
}

pub(super) struct Watch {
    gtk: Settings,
    signals: Option<[glib::SignalHandlerId; 2]>,
    desktop: Option<(gio::Settings, glib::SignalHandlerId)>,
}

#[allow(deprecated)]
fn read(window: &Window, desktop: Option<&gio::Settings>) -> System {
    let context = window.style_context();
    let accent = context
        .lookup_color("accent_bg_color")
        .or_else(|| context.lookup_color("theme_selected_bg_color"))
        .map(|c| {
            u32::from_be_bytes(
                [c.red(), c.green(), c.blue(), c.alpha()].map(|v| (v * 255.).round() as u8),
            )
        });
    System {
        dark: dark(&window.settings(), desktop),
        accent,
    }
}

pub(super) fn current(window: &Window) -> System {
    read(window, desktop().as_ref())
}

impl Watch {
    pub fn start(window: &Window, send: &Sender<Action>, initial: System) -> Self {
        let gtk = window.settings();
        let desktop = desktop();
        let changed = {
            let tx = send.clone();
            let weak = window.downgrade();
            move |os: Option<&gio::Settings>| {
                if let Some(window) = weak.upgrade() {
                    let _ = tx.send(Action::Appearance(read(&window, os)));
                }
            }
        };
        let update = {
            let changed = changed.clone();
            let os = desktop.clone();
            move |_: &Settings| changed(os.as_ref())
        };
        let theme = gtk.connect_gtk_theme_name_notify(update.clone());
        let prefer = gtk.connect_gtk_application_prefer_dark_theme_notify(update);
        let desktop = desktop.map(|os| {
            let id = os.connect_changed(Some("color-scheme"), move |os, _| changed(Some(os)));
            (os, id)
        });
        let now = read(window, desktop.as_ref().map(|(os, _)| os));
        if now != initial {
            let _ = send.send(Action::Appearance(now));
        }
        Self {
            gtk,
            signals: Some([theme, prefer]),
            desktop,
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(signals) = self.signals.take() {
            for id in signals {
                self.gtk.disconnect(id);
            }
        }
        if let Some((os, id)) = self.desktop.take() {
            os.disconnect(id);
        }
    }
}
