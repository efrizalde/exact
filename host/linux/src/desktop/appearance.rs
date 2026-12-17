//! Desktop input stays live while the app has a pinned preference.
use super::{worker::Action, Sender};
use crate::paint::Palette;
use gtk4::{gio, glib, prelude::*, Settings};

pub(super) fn resolve(preference: u8, system_dark: bool) -> Palette {
    let dark = match preference {
        1 => false,
        2 => true,
        _ => system_dark,
    };
    Palette {
        dark,
        styled: dark || preference == 1,
    }
}

fn desktop() -> Option<gio::Settings> {
    let schema =
        gio::SettingsSchemaSource::default()?.lookup("org.gnome.desktop.interface", true)?;
    schema
        .has_key("color-scheme")
        .then(|| gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None))
}

fn read(gtk: &Settings, desktop: Option<&gio::Settings>) -> bool {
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

pub(super) fn current(gtk: &Settings) -> bool {
    read(gtk, desktop().as_ref())
}

impl Watch {
    pub fn start(gtk: Settings, send: &Sender<Action>, initial: bool) -> Self {
        let desktop = desktop();
        let update = {
            let tx = send.clone();
            let os = desktop.clone();
            move |gtk: &Settings| {
                let _ = tx.send(Action::SystemDark(read(gtk, os.as_ref())));
            }
        };
        let theme = gtk.connect_gtk_theme_name_notify(update.clone());
        let prefer = gtk.connect_gtk_application_prefer_dark_theme_notify(update);
        let desktop = desktop.map(|os| {
            let gtk = gtk.clone();
            let tx = send.clone();
            let id = os.connect_changed(Some("color-scheme"), move |os, _| {
                let _ = tx.send(Action::SystemDark(read(&gtk, Some(os))));
            });
            (os, id)
        });
        let dark = read(&gtk, desktop.as_ref().map(|(os, _)| os));
        if dark != initial {
            let _ = send.send(Action::SystemDark(dark));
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
