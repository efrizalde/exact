//! Per-app Secret Service storage with a durable provider choice (LLP 1231.000 D23).
use super::{
    check_name, CredentialLease, Flight, LeasedBackend, LoggedFileBackend, OAuthFileStore,
    SecretError, TypedBackend,
};
use crate::file::{KeyringGuard, KeyringLocks};
use gio::{glib, prelude::*, Cancellable};
use libsecret::{
    prelude::*, Collection, CollectionFlags, Item, ItemCreateFlags, Schema, SchemaAttributeType,
    SchemaFlags, SearchFlags, Service, ServiceFlags, Value,
};
use std::time::Instant;
use std::{
    cell::Cell,
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex},
};

type Result<T> = std::result::Result<T, SecretError>;
const SERVICE: &str = "org.freedesktop.secrets";

fn unavailable() -> SecretError {
    SecretError::Unavailable("Desktop credential service unavailable".into())
}

fn available() -> Result<bool> {
    let bus =
        gio::bus_get_sync(gio::BusType::Session, Cancellable::NONE).map_err(|_| unavailable())?;
    for method in ["ListActivatableNames", "ListNames"] {
        let (names,) = bus
            .call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                method,
                None,
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                2000,
                Cancellable::NONE,
            )
            .map_err(|_| unavailable())?
            .get::<(Vec<String>,)>()
            .ok_or_else(unavailable)?;
        if names.iter().any(|s| s == SERVICE) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The root holds the per-application lease, choice and any journaled fallback.
pub struct LinuxStore(Provider);

enum Provider {
    Service { id: String, locks: KeyringLocks },
    Files(OAuthFileStore),
}

impl LinuxStore {
    /// Require Secret Service without ever selecting a file backend.
    pub fn open_service(root: &Path, id: &str) -> Result<Self> {
        Self::choose(root, id, None)
    }

    pub fn open(root: &Path, id: &str, journal: Arc<Mutex<Vec<String>>>) -> Result<Self> {
        Self::choose(root, id, Some(journal))
    }

    fn choose(root: &Path, id: &str, fallback: Option<Arc<Mutex<Vec<String>>>>) -> Result<Self> {
        if id.contains('\0') || !gio::Application::id_is_valid(id) {
            return Err(SecretError::InvalidName(
                "Invalid desktop application ID".into(),
            ));
        }
        let directory = root.join(id);
        let choice = OAuthFileStore::coordination(directory.join("provider"))?;
        let marker = choice.lease()?;
        let service = match marker.read_credential("backend")?.as_deref() {
            Some("service") => true,
            Some("file") => false,
            Some(_) => {
                return Err(SecretError::InvalidData(
                    "Unknown credential provider".into(),
                ))
            }
            None => {
                let present = available()?;
                if !present && fallback.is_none() {
                    return Err(unavailable());
                }
                marker
                    .write_credential("backend", Some(if present { "service" } else { "file" }))?;
                present
            }
        };
        Ok(Self(if service {
            Provider::Service {
                id: id.to_owned(),
                locks: KeyringLocks::new(&directory)?,
            }
        } else {
            Provider::Files(
                LoggedFileBackend::new(directory.join("files"), fallback.ok_or_else(unavailable)?)
                    .oauth_store()?,
            )
        }))
    }

    /// Wake the account door on a lock or service restart, even when the view
    /// is idle. Only the door's next read decides what can be displayed.
    pub fn watch(
        &self,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Vec<gio::SignalSubscription>> {
        if matches!(self.0, Provider::Files(_)) {
            return Ok(Vec::new());
        }
        let bus = gio::bus_get_sync(gio::BusType::Session, Cancellable::NONE)
            .map_err(|_| unavailable())?;
        let wake = Arc::new(wake);
        let lock = wake.clone();
        let collection = bus.subscribe_to_signal(
            Some(SERVICE),
            Some("org.freedesktop.DBus.Properties"),
            Some("PropertiesChanged"),
            None,
            Some("org.freedesktop.Secret.Collection"),
            gio::DBusSignalFlags::NONE,
            move |signal| {
                type Changes = (String, HashMap<String, glib::Variant>, Vec<String>);
                if let Some((_, properties, invalid)) = signal.parameters.get::<Changes>() {
                    if properties.contains_key("Locked")
                        || invalid.iter().any(|key| key == "Locked")
                    {
                        lock();
                    }
                }
            },
        );
        let service = bus.subscribe_to_signal(
            Some("org.freedesktop.DBus"),
            Some("org.freedesktop.DBus"),
            Some("NameOwnerChanged"),
            Some("/org/freedesktop/DBus"),
            Some(SERVICE),
            gio::DBusSignalFlags::NONE,
            move |_| wake(),
        );
        Ok(vec![collection, service])
    }

    fn acquire<'a, L: CredentialLease + 'a>(
        &'a self,
        deadline: Instant,
        file: impl FnOnce(&'a OAuthFileStore) -> Result<L>,
    ) -> Result<Lease<'a, L>> {
        match &self.0 {
            Provider::Service { id, locks } => {
                let guard = locks.hold(deadline)?;
                Ok(Lease::Service(Keyring::open(id)?, guard))
            }
            Provider::Files(files) => file(files).map(Lease::Files),
        }
    }
}

impl TypedBackend for LinuxStore {
    fn read_typed(&self, name: &str) -> Result<Option<String>> {
        match &self.0 {
            Provider::Service { id, locks } => {
                let _guard = locks.hold(Instant::now() + crate::LEASE_WAIT)?;
                Keyring::open(id)?.read("typed", name)
            }
            Provider::Files(files) => files.read_typed(name),
        }
    }

    fn write_typed(&self, name: &str, value: Option<&str>) -> Result<()> {
        match &self.0 {
            Provider::Service { id, locks } => {
                let _guard = locks.hold(Instant::now() + crate::LEASE_WAIT)?;
                Keyring::open(id)?
                    .write("typed", name, value, &mut || true)
                    .map(|_| ())
            }
            Provider::Files(files) => files.write_typed(name, value),
        }
    }
}

impl LeasedBackend for LinuxStore {
    fn lease(&self) -> Result<impl CredentialLease + '_> {
        self.acquire(Instant::now() + crate::LEASE_WAIT, LeasedBackend::lease)
    }

    fn try_lease(&self) -> Result<impl CredentialLease + '_> {
        self.acquire(Instant::now(), LeasedBackend::try_lease)
    }

    fn try_flight(&self, name: &str) -> Result<Flight> {
        match &self.0 {
            Provider::Service { locks, .. } => locks.try_flight(name),
            Provider::Files(files) => files.try_flight(name),
        }
    }
}

enum Lease<'a, L> {
    Service(Keyring<'a>, KeyringGuard<'a>),
    Files(L),
}

impl<L: CredentialLease> CredentialLease for Lease<'_, L> {
    fn read_credential(&self, name: &str) -> Result<Option<String>> {
        match self {
            Self::Service(k, _) => k.read("oauth", name),
            Self::Files(guard) => guard.read_credential(name),
        }
    }

    fn write_credential(&self, name: &str, value: Option<&str>) -> Result<()> {
        self.write_credential_if(name, value, &mut || true)
            .map(|_| ())
    }

    fn write_credential_if(
        &self,
        name: &str,
        value: Option<&str>,
        permit: &mut dyn FnMut() -> bool,
    ) -> Result<bool> {
        match self {
            Self::Service(k, _) => k.write("oauth", name, value, permit),
            Self::Files(guard) => guard.write_credential_if(name, value, permit),
        }
    }

    fn confirm_durability(&self) -> Result<()> {
        match self {
            Self::Service(k, _) if k.uncertain.get() => Err(unavailable()),
            Self::Service(_, guard) => guard.confirm_durability(),
            Self::Files(guard) => guard.confirm_durability(),
        }
    }
}

struct Keyring<'a> {
    id: &'a str,
    collection: Collection,
    _service: Service,
    schema: Schema,
    uncertain: Cell<bool>,
}

fn locked() -> SecretError {
    SecretError::UnavailableBeforeFirstUnlock("Desktop keyring locked".into())
}

impl<'a> Keyring<'a> {
    fn open(id: &'a str) -> Result<Self> {
        // A fresh session per lease observes a lock or a service restart.
        let service = Service::open_sync(
            Service::static_type(),
            None,
            ServiceFlags::OPEN_SESSION,
            Cancellable::NONE,
        )
        .map_err(|_| unavailable())?;
        let collection = Collection::for_alias_sync(
            Some(&service),
            "default",
            CollectionFlags::NONE,
            Cancellable::NONE,
        )
        .map_err(|_| unavailable())?
        .ok_or_else(unavailable)?;
        if collection.is_locked() {
            return Err(locked());
        }
        let schema = Schema::new(
            "org.exact3.Credential",
            SchemaFlags::NONE,
            HashMap::from(
                ["application", "namespace", "record"].map(|k| (k, SchemaAttributeType::String)),
            ),
        );
        Ok(Self {
            id,
            collection,
            _service: service,
            schema,
            uncertain: Cell::new(false),
        })
    }

    fn attributes<'b>(&'b self, space: &'b str, name: &'b str) -> HashMap<&'b str, &'b str> {
        HashMap::from([
            ("application", self.id),
            ("namespace", space),
            ("record", name),
        ])
    }

    fn item(&self, space: &str, name: &str) -> Result<Option<Item>> {
        check_name(name)?;
        let mut items = self
            .collection
            .search_sync(
                Some(&self.schema),
                self.attributes(space, name),
                SearchFlags::ALL,
                Cancellable::NONE,
            )
            .map_err(|_| unavailable())?;
        if items.len() > 1 {
            return Err(SecretError::InvalidData(
                "Ambiguous desktop credential".into(),
            ));
        }
        let item = items.pop();
        if self.collection.is_locked() || item.as_ref().is_some_and(|item| item.is_locked()) {
            return Err(locked());
        }
        Ok(item)
    }

    fn read(&self, space: &str, name: &str) -> Result<Option<String>> {
        let Some(item) = self.item(space, name)? else {
            return Ok(None);
        };
        item.load_secret_sync(Cancellable::NONE)
            .map_err(|_| unavailable())?;
        String::from_utf8(item.secret().ok_or_else(unavailable)?.get())
            .map(Some)
            .map_err(|_| SecretError::InvalidData("Invalid desktop credential".into()))
    }

    fn write(
        &self,
        space: &str,
        name: &str,
        value: Option<&str>,
        permit: &mut dyn FnMut() -> bool,
    ) -> Result<bool> {
        let item = self.item(space, name)?;
        if value.is_some_and(|s| s.contains('\0')) {
            return Err(SecretError::InvalidData("Invalid desktop value".into()));
        }
        let value = value.map(|v| Value::new(v, "text/plain"));
        if !permit() {
            return Ok(false);
        }
        let write: std::result::Result<(), glib::Error> = match (item, value) {
            (Some(item), Some(value)) => item.set_secret_sync(&value, Cancellable::NONE),
            (Some(item), None) => item.delete_sync(Cancellable::NONE),
            (None, None) => Ok(()),
            (None, Some(value)) => Item::create_sync(
                &self.collection,
                Some(&self.schema),
                self.attributes(space, name),
                self.id,
                &value,
                ItemCreateFlags::NONE,
                Cancellable::NONE,
            )
            .map(|_| ()),
        };
        write.map_err(|_| {
            self.uncertain.set(true);
            SecretError::DurabilityUnknown("Desktop credential change unconfirmed".into())
        })?;
        Ok(true)
    }
}
