//! The engine's HTTP work as the door hands it out (LLP 1172.009 E5). Queued work stays
//! sealed: every declared header's credential is a handle only the door fills, and it fills
//! it in [`AccountDoor::dispatch`], under the live login and the app's grant, in the moment
//! the host's carrier sends it. Work held across a sign-out is refused there, unsent, and a
//! sign-out through any handle over the store, in any process, while its credentials are read
//! is seen as it is handed to the carrier. Nothing in it waits for the store's lease: while
//! another holder has it, the work is kept for a later pump. A failed credentialed request
//! reaches the engine
//! with a fixed sentence, never the carrier's text, which may quote the header it sent.
use crate::refresh::Resend;
use crate::{headers, AccountDoor, DoorCapability, Unheld};
use exact_auth_oauth::AuthError;
use exact_engine_api::{Engine as _, FailureKind, Reply, Verdict, Work};
use exact_engine_origin::Capability;
use exact_secrets::{LeasedBackend, TypedBackend};
use exact_store_api::StoreDirectory;
use std::{cell::Cell, fmt};

/// One HTTP request the engine asked for, its credentials still sealed. Its `Debug` names
/// the request and its header names, never a header's value.
#[derive(Clone)]
pub struct DoorWork {
    pub(crate) capability: DoorCapability,
    pub(crate) work: Work<Capability>,
}

impl DoorWork {
    pub fn capability(&self) -> &DoorCapability {
        &self.capability
    }
    pub fn method(&self) -> &str {
        &self.work.method
    }
    pub fn url(&self) -> &str {
        &self.work.url
    }
    /// The resource the request answers.
    pub fn target(&self) -> &str {
        &self.work.target
    }
    pub fn body(&self) -> &[u8] {
        &self.work.body
    }
    pub fn forced(&self) -> bool {
        self.work.forced
    }
    pub fn header_names(&self) -> impl Iterator<Item = &str> {
        self.work.headers.iter().map(|(name, _)| name.as_str())
    }
}

impl fmt::Debug for DoorWork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DoorWork")
            .field("capability", &self.capability)
            .field("method", &self.work.method)
            .field("url", &self.work.url)
            .field("target", &self.work.target)
            .field("headers", &self.header_names().collect::<Vec<_>>())
            .field("body", &self.work.body.len())
            .finish()
    }
}

/// A request as it leaves, its credentials filled, lent to the carrier for the call that
/// sends it. Its `Debug` prints no header value.
pub struct Outgoing<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: &'a [(String, String)],
    pub body: &'a [u8],
}

impl fmt::Debug for Outgoing<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<_> = self.headers.iter().map(|(name, _)| name).collect();
        f.debug_struct("Outgoing")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &names)
            .finish()
    }
}

/// Whether a request carries a credential: the plan's classification of a credentialed fetch
/// (an `Authorization` or `Cookie` header, or a `{secret:…}` substitution, which leaves the
/// engine as a sealed handle), applied to the request's own headers.
pub(crate) fn credentialed(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("authorization")
            || name.eq_ignore_ascii_case("cookie")
            || value.contains('\u{1}')
    })
}

/// What a credentialed request's failure says to the engine: its kind, in words that carry
/// nothing the carrier said.
pub(crate) fn scrubbed(kind: FailureKind) -> String {
    match kind {
        FailureKind::Network => "the request did not reach its server",
        FailureKind::Timeout => "the request timed out",
        FailureKind::Refused => "the request was refused before it was sent",
        FailureKind::Status => "the server answered the request with an error",
        FailureKind::Decode => "the server's answer could not be read",
    }
    .into()
}

impl<B: LeasedBackend + 'static, D: StoreDirectory + 'static> AccountDoor<'_, B, D> {
    /// The engine's HTTP work, sealed. A retired engine's work is never handed out, and none
    /// is while another holder has the store's lease.
    pub fn take_work(&mut self) -> Vec<DoorWork> {
        self.pump();
        self.drain_work()
    }

    pub(crate) fn drain_work(&mut self) -> Vec<DoorWork> {
        if self.contended {
            return Vec::new();
        }
        let generation = self.generation();
        let mut work = std::mem::take(&mut self.work);
        work.retain(|work| work.capability.generation == generation);
        work
    }

    /// Take the shown engine's work, which also releases its calls. A request whose header
    /// carries the login's OAuth credential may be sent again once, after a refresh.
    pub(crate) fn collect_work(&mut self) {
        let Some(engine) = crate::door::current(&mut self.stage) else {
            return;
        };
        let oauth = engine.sealed_handle(&self.config.auth.access_secret);
        for work in engine.take_work() {
            let credentialed = credentialed(&work.headers);
            let mut capability = self.capability(work.capability.clone(), credentialed);
            let bearer = oauth.as_ref().is_some_and(|handle| {
                let mut values = work.headers.iter().map(|(_, value)| value);
                values.any(|value| value.contains(handle.as_str()))
            });
            capability.resend = bearer.then(|| Resend::new(work.clone()));
            self.work.push(DoorWork { capability, work });
        }
    }

    /// Send `work` through `send`, its credentials filled now: the OAuth credential the
    /// login commits, read through the login, and any other granted name from the app's
    /// typed store. Nothing is sent, and the work is refused, when its login generation has
    /// passed (whoever signed out), or when a handle is not granted, absent, unreadable or
    /// not this engine's: then the engine hears why, with no value. The hand-off is checked
    /// again once every credential is read, against the login record the backing store
    /// persists, under its lease: a session that wrote it meanwhile, through any handle or
    /// process, stops it. The lease is held while `send` runs and let go as it returns, so a
    /// write of the record waits for a hand-off already passed and for nothing else.
    ///
    /// `send` only hands the request off: it gives the filled request to its carrier (a
    /// thread, a queue, a session's task) and returns what collects the answer, without
    /// waiting for any of it or touching the credential store. The host waits on that
    /// afterwards, outside the lease, and passes the answer to [`Self::deliver`].
    ///
    /// `Err` means nothing was sent: the verdict of the refusal the engine heard,
    /// `StaleGeneration` when the work's login has passed, or a request that carries the
    /// login's OAuth credential was cancelled or is no longer admitted by its engine, or
    /// `Delayed` when another holder has the store's lease, at the first read or any after
    /// it, or either credential reader finds the store busy: the door keeps the work, asks to be pumped again soon and hands
    /// it out again once the store is free. `Queued` when the OAuth credential expired before
    /// the request left: it waits on a refresh, as a request answered 401 does.
    pub fn dispatch<R>(
        &mut self,
        work: &DoorWork,
        send: impl FnOnce(&Outgoing<'_>) -> R,
    ) -> Result<R, Verdict> {
        self.follow();
        if self.contended {
            return Err(self.delay(work));
        }
        if !self.is_live(&work.capability) {
            return Err(Verdict::StaleGeneration);
        }
        if let Some(resend) = &work.capability.resend {
            if resend.cancelled() || !self.admitted(&work.capability) {
                return Err(Verdict::StaleGeneration);
            }
        }
        let oauth = self.config.auth.access_secret.as_str();
        let (grants, controller, backend) = (&self.config.grants, &self.controller, self.backend);
        let (opened, committed) = (self.opened, &self.committed);
        let Some(engine) = crate::door::current(&mut self.stage) else {
            return Err(Verdict::StaleGeneration);
        };
        let seal = engine.account_seal().unwrap_or_default().to_string();
        let granted = |name: &str| grants.iter().any(|g| g == name);
        // A busy store, at either reader, or a login another session refreshed since this
        // door read it, keeps the work for a later pump. An expired OAuth credential waits on
        // a refresh.
        let (busy, expired) = (Cell::new(false), Cell::new(false));
        let refreshable = controller.refresh().is_some();
        let read = |name: &str| {
            match name == oauth {
                true => controller.try_read_secret_for_header(name),
                false => backend.read_typed(name).map_err(AuthError::from),
            }
            .inspect_err(|error| {
                let moved = *error == AuthError::StaleGeneration && refreshable;
                busy.set(*error == AuthError::StorageBusy || moved);
                expired.set(*error == AuthError::ExpiredToken);
            })
        };
        let (turn, resend) = (controller.turn(), work.capability.resend.as_ref());
        match headers::fill(work.work.headers.clone(), &seal, granted, read) {
            Ok(headers) => {
                let (mut send, mut sent) = (Some(send), None);
                let out = Outgoing {
                    method: &work.work.method,
                    url: &work.work.url,
                    headers: &headers,
                    body: &work.work.body,
                };
                if let Some(resend) = resend {
                    resend.sent_at(turn);
                }
                let held = committed.holding(opened, false, &mut || {
                    sent = send.take().map(|send| send(&out));
                });
                match (held, sent) {
                    (Ok(()), Some(sent)) => Ok(sent),
                    (Err(Unheld::Busy), _) => Err(self.delay(work)),
                    _ => Err(Verdict::StaleGeneration),
                }
            }
            Err(_) if busy.get() => Err(self.delay(work)),
            Err(message) if expired.get() && resend.is_some_and(|resend| !resend.retry()) => {
                let kind = FailureKind::Refused;
                Err(self.park(&work.capability, Reply::Failed { kind, message }, turn))
            }
            Err(message) => {
                let kind = FailureKind::Refused;
                let verdict =
                    engine.deliver(&work.capability.inner, Reply::Failed { kind, message });
                self.pump();
                Err(verdict)
            }
        }
    }

    /// Keep `work`, unsent, while another holder has the store's lease: the door hands it out
    /// again, and the host pumps again at [`Self::deadline`].
    fn delay(&mut self, work: &DoorWork) -> Verdict {
        self.contended = true;
        self.work.push(work.clone());
        Verdict::Delayed
    }
}
