//! A bearer request the server refused, sent again once after one refresh (LLP 1146 D2, LLP
//! 1172.009 E5, E15). A request whose `Authorization` header carries the login's OAuth
//! credential and is answered 401, or whose credential has expired before it leaves, does not
//! reach the engine: the door parks it, and every request parked under the same token waits
//! on one refresh. The refresh is the host's step, run on any thread with
//! [`RefreshWork::refresh_with`]: it is prepared and committed under the store's lease and
//! sent with none held, so a sign-out never waits for it, and its answer is committed by the
//! step itself, whatever became of the door or the requests that asked; an answer the store
//! did not take stays with the shared store until the next refresh over it commits it. A step
//! and its completion carry one ticket, for this door, its attempt and the login it
//! refreshes, so no door takes another's completion.
//!
//! Each request has one second chance, shared by every copy of its capability: a second
//! answer to it is refused, and a request cancelled, retired or no longer admitted by its
//! engine while it waits is never sent; one cancelled after it was handed out again is not
//! sent either. A 401 the engine would no longer admit goes to the engine, which refuses it,
//! and asks for no refresh. Once a newer token is committed, by this refresh or by any
//! session's over the store, each parked request still live is handed out again, once, as
//! work with no second chance: a second 401 is the engine's. A completion that lands while
//! another holder has the store's lease waits until the record reads again. A refresh that
//! failed otherwise than by the provider's refusal of the grant hands each request parked
//! under its login and turn a retryable failure in the door's own words, and the stored
//! refresh token stays; one the provider refused signs the account out, and the engine that
//! asked retires with the login.
use crate::shared::Rotation;
use crate::{AccountDoor, DoorCapability, DoorWork};
use exact_auth_oauth::{AuthError, AuthOutcome, Refresh, Refreshed, TokenTransport};
use exact_engine_api::{FailureKind, Reply, Verdict, Work};
use exact_engine_origin::Capability;
use exact_secrets::LeasedBackend;
use exact_store_api::StoreDirectory;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering::SeqCst};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use std::{fmt, mem};

/// How long a door whose refresh joined another handle's flight, or found the store busy,
/// waits before it asks again.
const JOINED: Duration = Duration::from_millis(200);

/// A request sent for the first time and not yet answered.
const FRESH: u8 = 0;
/// A request waiting on a refresh.
const PARKED: u8 = 1;
/// A request answered, sent again or failed: it has no second chance left.
const SPENT: u8 = 2;
/// Set beside any of the above once the host's carrier stopped carrying the request: it is
/// never sent again, and an answer to it is refused.
const CANCELLED: u8 = 4;

/// What a refresh step is for: one door's attempt, at one login revision and turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefreshTicket {
    door: u128,
    attempt: u64,
    revision: u64,
    turn: u64,
}

/// A refresh step and its ticket, neither of which a host can change.
pub struct RefreshWork {
    ticket: RefreshTicket,
    refresh: Refresh,
    rotation: Arc<dyn Rotation>,
    alive: Arc<()>,
}

/// A refresh step's completion, bound to its ticket. Only [`RefreshWork::refresh_with`]
/// makes one.
pub struct Refreshing {
    ticket: RefreshTicket,
    result: Result<Refreshed, AuthError>,
    _alive: Arc<()>,
}

/// The request a parked request is sent again as, the login turn whose token it carried, and
/// its one second chance and whether it was cancelled, which every copy of its capability
/// shares, the copy it is sent again under too.
#[derive(Clone)]
pub(crate) struct Resend {
    work: Box<Work<Capability>>,
    turn: Arc<AtomicU64>,
    state: Arc<AtomicU8>,
    /// This copy is the request sent again: its answer is the engine's.
    retry: bool,
}

/// A request waiting on a refresh: the work it is sent again as, the answer the engine hears
/// if no newer token comes, the login revision and turn whose token was refused, and its
/// second chance.
struct Parked {
    work: DoorWork,
    reply: Reply,
    revision: u64,
    turn: u64,
    state: Arc<AtomicU8>,
}

/// The door's refreshes.
#[derive(Default)]
pub(crate) struct Refreshes {
    parked: Vec<Parked>,
    /// The login turn and door generation the parked requests were last sorted under: a
    /// request parks without a scan, and they are scanned again only when either moves.
    sorted: (u64, u64),
    steps: Vec<RefreshWork>,
    /// The step out, and whether it or its completion still exists.
    out: Option<(RefreshTicket, Weak<()>)>,
    attempts: u64,
    /// Another handle's flight is out, or the store was busy: ask again then.
    joined: Option<Instant>,
    /// The completion of the step out, which landed while another holder had the store's
    /// lease: applied once the record reads again.
    landed: Option<Refreshing>,
    /// Parked requests visited, for the cost law's check.
    #[cfg(debug_assertions)]
    visits: u64,
}

impl Refreshes {
    /// Whether requests or a landed completion wait on a refresh.
    pub(crate) fn waiting(&self) -> bool {
        !self.parked.is_empty() || self.landed.is_some()
    }

    /// When the host pumps again for a refresh: soon while a step waits, or when a flight
    /// another handle has out is asked about again.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        match self.waiting() {
            false => None,
            true => Some(self.joined.unwrap_or_else(|| Instant::now() + JOINED)),
        }
    }

    /// Let go of everything the retired engine asked for: its parked requests have no one to
    /// answer, and the step out, which commits by itself, is no longer this door's.
    pub(crate) fn detach(&mut self) {
        self.parked.clear();
        self.steps.clear();
        self.out = None;
        self.joined = None;
        self.landed = None;
    }

    fn visit(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.visits += 1;
        }
    }
}

impl fmt::Debug for Resend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Resend")
    }
}

impl Resend {
    pub(crate) fn new(work: Work<Capability>) -> Self {
        Self {
            work: Box::new(work),
            turn: Arc::new(AtomicU64::new(0)),
            state: Arc::new(AtomicU8::new(FRESH)),
            retry: false,
        }
    }

    /// The request leaves carrying the token of `turn`.
    pub(crate) fn sent_at(&self, turn: u64) {
        self.turn.store(turn, SeqCst);
    }

    /// Whether the request is unanswered, and so may still be answered once.
    pub(crate) fn fresh(&self) -> bool {
        self.state.load(SeqCst) == FRESH
    }

    /// The request's answer reached the engine: it has no second chance left.
    pub(crate) fn answered(&self) {
        spend(&self.state);
    }

    /// Whether the host's carrier stopped carrying the request.
    pub(crate) fn cancelled(&self) -> bool {
        self.state.load(SeqCst) & CANCELLED != 0
    }

    /// Whether this copy is the request sent again.
    pub(crate) fn retry(&self) -> bool {
        self.retry
    }

    /// Move the request from unanswered to parked: false when it was not unanswered, or this
    /// copy is the request sent again.
    fn park(&self) -> bool {
        let parked = self.state.compare_exchange(FRESH, PARKED, SeqCst, SeqCst);
        !self.retry && parked.is_ok()
    }
}

/// Spend a request's second chance, keeping whether it was cancelled: its state before.
fn spend(state: &AtomicU8) -> u8 {
    let spent = state.try_update(SeqCst, SeqCst, |was| Some(was & CANCELLED | SPENT));
    spent.unwrap_or_else(|was| was)
}

/// Whether a refresh that failed with `error` may be mended by a retry: any refusal of the
/// token request but the provider's refusal of the grant, which signs out and is no error.
fn retryable(error: AuthError) -> bool {
    matches!(error, AuthError::TokenHttp(_)) || AuthOutcome::from(error).retryable
}

impl RefreshWork {
    pub fn ticket(&self) -> &RefreshTicket {
        &self.ticket
    }

    /// Run the refresh through `transport`, on whatever thread holds the step: the record is
    /// checked under the store's lease, the token request sent with no lease held, and its
    /// answer committed under the lease, by this call, whether or not the door that issued
    /// it is still there. Nothing is sent when another refresh moved the login on, another
    /// handle's refresh of the same token is out, or the login was signed out; an answer the
    /// store did not take earlier is committed instead.
    pub fn refresh_with(&self, transport: &impl TokenTransport) -> Refreshing {
        let result = self.rotation.run(&self.refresh, transport);
        Refreshing {
            ticket: self.ticket.clone(),
            result,
            _alive: self.alive.clone(),
        }
    }
}

impl fmt::Debug for RefreshWork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RefreshWork")
            .field("ticket", &self.ticket)
            .field("refresh", &self.refresh)
            .finish()
    }
}

impl Refreshing {
    pub fn result(&self) -> Result<Refreshed, AuthError> {
        self.result
    }
}

impl<B: LeasedBackend + 'static, D: StoreDirectory + 'static> AccountDoor<'_, B, D> {
    /// The refresh steps waiting for the host. None is handed out while another holder has
    /// the store's lease.
    pub fn take_refresh(&mut self) -> Vec<RefreshWork> {
        self.pump();
        self.drain_refresh()
    }

    pub(crate) fn drain_refresh(&mut self) -> Vec<RefreshWork> {
        if self.contended {
            return Vec::new();
        }
        mem::take(&mut self.refresh.steps)
    }

    /// The completion of the refresh step `ticket` names, which must be the ticket the
    /// completion carries and the step this door has out, not yet landed; any other is
    /// refused before anything is touched. The door then reads the record again and hands
    /// each parked request out once more under a newer token, whoever committed it, or hands
    /// it a failure. While another holder has the store's lease, the door cannot see a
    /// newer token: it keeps the completion (`Delayed`) and applies it at a later pump, once
    /// the record reads again.
    pub fn refreshed(&mut self, ticket: &RefreshTicket, done: Refreshing) -> Verdict {
        let out = self.refresh.out.as_ref().map(|(out, _)| out);
        let landed = self.refresh.landed.is_some();
        if done.ticket != *ticket || out != Some(ticket) || landed {
            return Verdict::StaleGeneration;
        }
        self.follow();
        if self.contended {
            self.refresh.landed = Some(done);
            return Verdict::Delayed;
        }
        self.land(done);
        self.pump();
        Verdict::Accepted
    }

    /// Apply the completion that landed while another holder had the store's lease, once
    /// the record reads again: a pump calls this before it takes the engine's work, so work
    /// a failure released is handed out in the same pump.
    pub(crate) fn land_held(&mut self) {
        if self.refresh.landed.is_some() && !self.contended {
            self.follow();
            if let Some(done) = self.refresh.landed.take_if(|_| !self.contended) {
                self.land(done);
            }
        }
    }

    /// Apply the completion `done` of the step out, the record read since it landed.
    fn land(&mut self, done: Refreshing) {
        self.refresh.out = None;
        self.sort_parked();
        match done.result {
            Ok(Refreshed::Joined) | Err(AuthError::StorageBusy) => {
                self.refresh.joined = Some(Instant::now() + JOINED);
            }
            Ok(_) => {}
            Err(error) => self.fail_parked(Some((&done.ticket, error))),
        }
    }

    /// The host's carrier stopped carrying `capability`'s request: it is not sent again,
    /// whether it waits on a refresh or was handed out again already, and a later answer to
    /// it is refused. A capability another door handed out cancels nothing here.
    pub fn cancel(&mut self, capability: &DoorCapability) {
        let (Some(resend), true) = (&capability.resend, capability.door == self.id) else {
            return;
        };
        if resend.state.fetch_or(CANCELLED, SeqCst) == PARKED {
            let parked = mem::take(&mut self.refresh.parked);
            for parked in parked {
                self.refresh.visit();
                if !Arc::ptr_eq(&parked.state, &resend.state) {
                    self.refresh.parked.push(parked);
                }
            }
        }
    }

    /// What becomes of `capability`'s `reply` before the engine: `None` when it goes to the
    /// engine. A 401 to a request that carried the login's OAuth credential, while the login
    /// keeps a refresh token and the engine still admits an answer to it, parks it to be
    /// sent again after a refresh (`Queued`); a second answer to a request already answered,
    /// parked or sent again, or to one cancelled, is refused (`StaleGeneration`). The answer
    /// to a request sent again is the engine's. The caller has checked the capability is
    /// live.
    pub(crate) fn intercept(
        &mut self,
        capability: &DoorCapability,
        reply: &Reply,
    ) -> Option<Verdict> {
        let resend = capability.resend.as_ref()?;
        if resend.retry {
            return resend.cancelled().then_some(Verdict::StaleGeneration);
        }
        if !resend.fresh() {
            return Some(Verdict::StaleGeneration);
        }
        let refused = matches!(reply, Reply::Response { status: 401, .. });
        if !refused || self.controller.refresh().is_none() || !self.admitted(capability) {
            return None;
        }
        let turn = resend.turn.load(SeqCst);
        Some(self.park(capability, reply.clone(), turn))
    }

    /// Park `capability`'s request, refused under the token of `turn`, until a refresh; a
    /// token newer than `turn` already committed sends it again at once. `StaleGeneration`
    /// when it has no second chance left. A request parks without a scan of the others. The
    /// request is sent again under a copy of its capability that shares its cancellation.
    pub(crate) fn park(&mut self, capability: &DoorCapability, reply: Reply, turn: u64) -> Verdict {
        let Some(resend) = capability.resend.as_ref().filter(|resend| resend.park()) else {
            return Verdict::StaleGeneration;
        };
        let state = resend.state.clone();
        let retry = Resend {
            retry: true,
            ..resend.clone()
        };
        let capability = DoorCapability {
            resend: Some(retry),
            ..capability.clone()
        };
        let work = DoorWork {
            capability,
            work: (*resend.work).clone(),
        };
        if self.refresh.parked.is_empty() {
            // Nothing is parked to sort: the parked requests are sorted as of now.
            self.refresh.sorted = (self.controller.turn(), self.generation());
        }
        match turn < self.controller.turn() {
            true => {
                spend(&state);
                self.work.push(work);
            }
            false => {
                let parked = Parked {
                    work,
                    reply,
                    revision: self.controller.committed(),
                    turn,
                    state,
                };
                self.refresh.parked.push(parked);
            }
        }
        self.advance_refresh();
        Verdict::Queued
    }

    /// Hand out again each parked request a newer token is committed for, once the login's
    /// turn or the door's generation moved, and ask for one refresh for the rest when none
    /// is out.
    pub(crate) fn advance_refresh(&mut self) {
        if self.refresh.parked.is_empty() || self.contended {
            return;
        }
        self.sort_parked();
        if let Some((_, alive)) = &self.refresh.out {
            if alive.strong_count() > 0 {
                return;
            }
            // The step was dropped unrun: it refreshes nothing.
            self.refresh.out = None;
        }
        if self.refresh.parked.is_empty()
            || self.refresh.joined.is_some_and(|at| Instant::now() < at)
        {
            return;
        }
        self.refresh.joined = None;
        let turn = self.controller.turn();
        let refresh = self.controller.refresh();
        let Some(refresh) = refresh.filter(|refresh| refresh.turn() == turn) else {
            return self.fail_parked(None);
        };
        self.refresh.attempts += 1;
        let ticket = RefreshTicket {
            door: self.id,
            attempt: self.refresh.attempts,
            revision: refresh.revision(),
            turn,
        };
        let alive = Arc::new(());
        self.refresh.out = Some((ticket.clone(), Arc::downgrade(&alive)));
        let rotation = self.backend.rotation();
        self.refresh.steps.push(RefreshWork {
            ticket,
            refresh,
            rotation,
            alive,
        });
    }

    /// When the login's turn or the door's generation moved since the parked requests were
    /// last sorted, hand out each one still live whose token a newer one replaced, and let go
    /// of each the engine no longer waits for: retired with its engine, cancelled, or no
    /// longer admitted by the engine.
    fn sort_parked(&mut self) {
        let now = (self.controller.turn(), self.generation());
        if self.refresh.sorted == now {
            return;
        }
        self.refresh.sorted = now;
        for parked in mem::take(&mut self.refresh.parked) {
            self.refresh.visit();
            let capability = &parked.work.capability;
            let live = parked.state.load(SeqCst) == PARKED
                && self.is_live(capability)
                && self.admitted(capability);
            match (live, parked.turn < now.0) {
                (false, _) => {
                    spend(&parked.state);
                }
                (true, true) => {
                    parked.state.store(SPENT, SeqCst);
                    self.work.push(parked.work);
                }
                (true, false) => self.refresh.parked.push(parked),
            }
        }
    }

    /// No newer token comes for the parked requests: each hears a failure, or after a failed
    /// refresh step, each parked under the login revision and turn of its ticket. After a
    /// refresh that failed in a way a retry may mend, a retryable failure in the door's own
    /// words; otherwise the answer it was refused with.
    fn fail_parked(&mut self, failed: Option<(&RefreshTicket, AuthError)>) {
        let retryable = failed.is_some_and(|(_, error)| retryable(error));
        let under = failed.map(|(ticket, _)| (ticket.revision, ticket.turn));
        for parked in mem::take(&mut self.refresh.parked) {
            self.refresh.visit();
            if under.is_some_and(|under| under != (parked.revision, parked.turn)) {
                self.refresh.parked.push(parked);
                continue;
            }
            if spend(&parked.state) != PARKED {
                continue;
            }
            let reply = match retryable {
                true => Reply::Failed {
                    kind: FailureKind::Network,
                    message: crate::work::scrubbed(FailureKind::Network),
                },
                false => parked.reply,
            };
            self.hand_reply(&parked.work.capability, reply);
        }
    }

    /// How many times the door visited a parked request, for the cost law's check.
    #[cfg(debug_assertions)]
    pub fn parked_visits(&self) -> u64 {
        self.refresh.visits
    }
}
