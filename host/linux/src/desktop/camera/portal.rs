//! Bind both steps to the portal process that answered the user.
use futures_util::StreamExt;
use gtk4::{
    gio::{self, prelude::*, DBusCallFlags, DBusConnection},
    glib::{
        self,
        variant::{Handle, ObjectPath},
        Variant,
    },
};
use std::{collections::BTreeMap, os::fd::OwnedFd, time::Duration};

const DESKTOP: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const CAMERA: &str = "org.freedesktop.portal.Camera";
const REQUEST: &str = "org.freedesktop.portal.Request";
type Options = BTreeMap<String, Variant>;

pub(super) struct Permission {
    bus: DBusConnection,
    owner: glib::GString,
}

struct Prompt<'a> {
    portal: &'a Permission,
    path: String,
    pending: bool,
}

impl Drop for Prompt<'_> {
    fn drop(&mut self) {
        if self.pending {
            self.portal.bus.call(
                Some(&self.portal.owner),
                &self.path,
                REQUEST,
                "Close",
                None,
                None,
                DBusCallFlags::NONE,
                5000,
                gio::Cancellable::NONE,
                |_| {},
            );
        }
    }
}

impl Permission {
    pub(super) async fn request(eligible: impl Fn() -> bool) -> Option<Self> {
        let proxy = gio::DBusProxy::for_bus_future(
            gio::BusType::Session,
            gio::DBusProxyFlags::DO_NOT_CONNECT_SIGNALS,
            None,
            DESKTOP,
            PATH,
            CAMERA,
        )
        .await
        .ok()?;
        let portal = Self {
            bus: proxy.connection(),
            owner: proxy.name_owner()?,
        };
        if !eligible() {
            return None;
        }
        let granted = glib::future_with_timeout(Duration::from_secs(120), portal.ask())
            .await
            .ok()??;
        granted.then_some(portal)
    }

    async fn ask(&self) -> Option<bool> {
        let sender = self.bus.unique_name()?.strip_prefix(':')?.replace('.', "_");
        let token = format!("exact_{}", glib::uuid_string_random().replace('-', ""));
        let mut prompt = Prompt {
            portal: self,
            path: format!("{PATH}/request/{sender}/{token}"),
            pending: true,
        };
        // A portal may reply before the method call has returned its handle.
        let mut responses = self.bus.receive_signal(
            Some(&self.owner),
            Some(REQUEST),
            Some("Response"),
            Some(&prompt.path),
            None,
            gio::DBusSignalFlags::NONE,
            |signal| {
                signal
                    .parameters
                    .get::<(u32, Options)>()
                    .map(|(status, _)| status == 0)
            },
        );
        let options = Options::from([("handle_token".into(), token.to_variant())]);
        let reply = self
            .bus
            .call_future(
                Some(&self.owner),
                PATH,
                CAMERA,
                "AccessCamera",
                Some(&(options,).to_variant()),
                None,
                DBusCallFlags::NONE,
                10000,
            )
            .await
            .ok()?;
        let (path,) = reply.get::<(ObjectPath,)>()?;
        if path.as_str() != prompt.path {
            return None;
        }
        let granted = responses.next().await??;
        prompt.pending = false;
        Some(granted)
    }

    pub(super) async fn open(self) -> Option<OwnedFd> {
        let (reply, descriptors) = self
            .bus
            .call_with_unix_fd_list_future(
                Some(&self.owner),
                PATH,
                CAMERA,
                "OpenPipeWireRemote",
                Some(&(Options::new(),).to_variant()),
                None,
                DBusCallFlags::NONE,
                10000,
                None::<&gio::UnixFDList>,
            )
            .await
            .ok()?;
        let (Handle(index),) = reply.get::<(Handle,)>()?;
        let list = descriptors?;
        if index < 0 || index >= list.length() {
            return None;
        }
        list.get(index).ok()
    }
}
