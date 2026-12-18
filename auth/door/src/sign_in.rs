//! Sign-in as steps the host runs off the pumping thread (LLP 1172.009 E5). `exactSignIn`
//! begins an attempt, and [`AccountDoor::pump`] returns at once. The host takes the attempt's
//! steps with [`AccountDoor::take_sign_in`]: first the authorization URL for the system's
//! sign-in sheet, answered with [`AccountDoor::authorized`]; then the token request, which
//! it sends on any thread and answers with [`AccountDoor::exchanged`]. Each step carries a
//! ticket for its door, its attempt and its login generation; the door's identity is drawn at
//! random when it opens, so no other door's step is ever taken for its own. A step's ticket and
//! request cannot be changed once issued, and the whole completion an exchange step produces,
//! an answer or a failure, carries its ticket, so no door commits another's answer or ends its
//! attempt on another's failure. An exchange that finds the store's lease held sends nothing,
//! and its attempt stays open for the step to run again. One attempt
//! is open at a time over the shared store, whichever door opened it; a sign-out revokes it,
//! and the next sign-in replaces it. An exchange whose attempt has ended, or under which any
//! session wrote the login, never reaches the endpoint, and no lease is held while the
//! endpoint answers.
//!
//! The login commits through the controller's own exchange: the door's transport records
//! the token request on the first pass, which the controller keeps pending as a retryable
//! transport failure, and hands the host's answer back on the second, with the moment the
//! answer arrived, from which the token's lifetime counts. A retryable failure keeps the
//! callback, and the endpoint's answer when it answered, so the next `exactSignIn` sends the
//! exchange again, or commits the kept answer without redeeming the code twice.
use crate::shared::Logins;
use crate::{AccountDoor, Committed, DoorCapability, Unheld};
use exact_auth_oauth::{AuthError, AuthOutcome, TokenResponse, TokenTransport};
use exact_engine_api::Verdict;
use exact_engine_origin::Capability;
use exact_secrets::LeasedBackend;
use exact_store_api::StoreDirectory;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{cell::RefCell, fmt, rc::Rc, sync::Arc};

/// The shared state a step's exchange asks on the host's thread.
#[derive(Clone)]
pub(crate) struct Asks {
    logins: Arc<Logins>,
    committed: Arc<dyn Committed>,
}
use url::Url;

/// What a sign-in step is for: one door's attempt, under one login generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInTicket {
    door: u128,
    generation: u64,
    attempt: u64,
}

/// One step of a sign-in, for the host to run.
pub enum SignInStep {
    /// Show `url` in the system's sign-in sheet and answer the callback it ends at.
    Authorize { url: String },
    /// Send the token request: `form` to `endpoint`. The form holds the attempt's code and
    /// verifier, so it is never printed.
    Exchange { endpoint: Url, form: String },
}

/// A sign-in step and its ticket, neither of which a host can change.
pub struct SignInWork {
    ticket: SignInTicket,
    step: SignInStep,
    asks: Asks,
}

impl SignInWork {
    pub fn ticket(&self) -> &SignInTicket {
        &self.ticket
    }

    pub fn step(&self) -> &SignInStep {
        &self.step
    }

    /// Run an exchange step through `transport`, on whatever thread holds it. Its attempt
    /// must still be the store's open sign-in, with no login written since it began, as the
    /// backing store persists it; otherwise the endpoint is never asked and the answer is
    /// `StaleSignIn`. The check holds the store's lease and lets it go before the request
    /// leaves, so a sign-out never waits for the endpoint; the commit checks the login again.
    /// While another holder has the lease nothing is sent, and the completion says so. The
    /// completion carries this step's ticket and the moment the answer arrived.
    pub fn exchange_with(&self, transport: &impl TokenTransport) -> Option<Exchanged> {
        let SignInStep::Exchange { endpoint, form } = &self.step else {
            return None;
        };
        let Asks { logins, committed } = &self.asks;
        let open = logins.admits(self.ticket.door, self.ticket.attempt);
        let answer = match open.map(|revision| committed.holding(revision, true, &mut || {})) {
            Some(Ok(())) => {
                let tokens = transport.exchange(endpoint, form);
                let received = SystemTime::now().duration_since(UNIX_EPOCH).ok();
                Some(tokens.map(|tokens| Answer { tokens, received }))
            }
            Some(Err(Unheld::Busy)) => None,
            _ => Some(Err(AuthError::StaleSignIn)),
        };
        let ticket = self.ticket.clone();
        Some(Exchanged { ticket, answer })
    }
}

impl fmt::Debug for SignInWork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let step = match &self.step {
            SignInStep::Authorize { .. } => "authorize",
            SignInStep::Exchange { .. } => "exchange",
        };
        let mut out = f.debug_struct("SignInWork");
        out.field("ticket", &self.ticket).field("step", &step);
        if let SignInStep::Exchange { endpoint, .. } = &self.step {
            out.field("endpoint", &endpoint.as_str());
        }
        out.finish()
    }
}

/// An exchange step's completion, bound to the step's ticket: what the token endpoint
/// answered and when the answer arrived, why it did not answer, or that nothing was sent
/// because another holder had the store's lease. Only [`SignInWork::exchange_with`] makes one.
pub struct Exchanged {
    ticket: SignInTicket,
    /// `None` when nothing was sent.
    answer: Option<Result<Answer, AuthError>>,
}

impl Exchanged {
    /// `Ok` when the endpoint answered with tokens; otherwise why not, `StorageBusy` when
    /// nothing was sent.
    pub fn result(&self) -> Result<(), AuthError> {
        match &self.answer {
            Some(answer) => answer.as_ref().map(|_| ()).map_err(|error| *error),
            None => Err(AuthError::StorageBusy),
        }
    }
}

/// The token endpoint's answer and the moment it arrived.
pub(crate) struct Answer {
    tokens: TokenResponse,
    received: Option<Duration>,
}

/// The controller's transport: it records the token request, or returns the host's answer.
pub(crate) struct Deferred(pub(crate) Rc<RefCell<Slot>>);

pub(crate) enum Slot {
    Record(Option<(Url, String)>),
    Answer(Option<Result<Answer, AuthError>>),
}

impl TokenTransport for Deferred {
    fn exchange(&self, endpoint: &Url, form: &str) -> Result<TokenResponse, AuthError> {
        match &mut *self.0.borrow_mut() {
            Slot::Record(request) => {
                *request = Some((endpoint.clone(), form.into()));
                Err(AuthError::TokenTransport)
            }
            Slot::Answer(reply) => {
                let reply = reply.take().unwrap_or(Err(AuthError::TokenTransport));
                reply.map(|answer| answer.tokens.received_at(answer.received))
            }
        }
    }
}

/// An exchange to send again: its callback, its nonce and the endpoint's unread answer.
pub(crate) struct Kept {
    nonce: u64,
    callback: String,
    answer: Option<Answer>,
}

/// The open attempt.
pub(crate) struct Attempt {
    ticket: SignInTicket,
    /// The engine's `exactSignIn` call, answered when the attempt ends.
    pub(crate) call: Capability,
    nonce: u64,
    /// The callback, once the sheet answered.
    callback: Option<String>,
    /// The token request, once it is the attempt's step.
    request: Option<(Url, String)>,
}

impl<B: LeasedBackend + 'static, D: StoreDirectory + 'static> AccountDoor<'_, B, D> {
    /// The sign-in steps waiting for the host.
    /// None is handed out while another holder has the store's lease.
    pub fn take_sign_in(&mut self) -> Vec<SignInWork> {
        self.pump();
        self.drain_sign_in()
    }

    pub(crate) fn drain_sign_in(&mut self) -> Vec<SignInWork> {
        if self.contended {
            return Vec::new();
        }
        std::mem::take(&mut self.steps)
    }

    /// The sheet's answer for `ticket`: the callback URL, or why there is none
    /// (`AccessDenied` when the person closed it).
    pub fn authorized(
        &mut self,
        ticket: &SignInTicket,
        callback: Result<String, AuthError>,
    ) -> Verdict {
        let Some(nonce) = self.awaiting(ticket, false) else {
            return Verdict::StaleGeneration;
        };
        match callback {
            Ok(callback) => self.exchange(nonce, callback),
            Err(error) => {
                self.controller.cancel_sign_in(nonce);
                self.end_attempt(error.into());
            }
        }
        self.pump();
        Verdict::Accepted
    }

    /// The completion of the exchange step `ticket` names, which must be the ticket the
    /// completion carries: any other completion, an answer or a failure, is refused before
    /// anything is touched. A retryable failure keeps the callback for the next `exactSignIn`.
    /// A completion that sent nothing, the store's lease being held, leaves the attempt open
    /// and its step to be taken again (`Delayed`): the code was not redeemed.
    pub fn exchanged(&mut self, ticket: &SignInTicket, reply: Exchanged) -> Verdict {
        if reply.ticket != *ticket {
            return Verdict::StaleGeneration;
        }
        let Some(nonce) = self.awaiting(ticket, true) else {
            return Verdict::StaleGeneration;
        };
        let attempt = self.attempt.as_ref().expect("an awaited attempt");
        let callback = attempt.callback.clone().expect("an exchanged callback");
        let Some(answer) = reply.answer else {
            let (endpoint, form) = attempt.request.clone().expect("an exchange step's request");
            let ticket = attempt.ticket.clone();
            let step = SignInStep::Exchange { endpoint, form };
            let asks = self.asks();
            self.steps.push(SignInWork { ticket, step, asks });
            return Verdict::Delayed;
        };
        *self.slot.borrow_mut() = Slot::Answer(Some(answer));
        let result = match self.contended {
            // The store's lease is held: the answer waits for the next sign-in.
            true => Err(AuthError::StorageBusy),
            false => self.controller.complete_callback(nonce, &callback),
        };
        let unread = self.unread();
        self.settle_attempt(nonce, callback, unread, result);
        self.pump();
        Verdict::Accepted
    }

    /// The host's answer, when the controller did not read it.
    fn unread(&mut self) -> Option<Answer> {
        match std::mem::replace(&mut *self.slot.borrow_mut(), Slot::Record(None)) {
            Slot::Answer(Some(Ok(answer))) => Some(answer),
            _ => None,
        }
    }

    /// Begin `exactSignIn` for the engine's `call`: send a kept callback's exchange again,
    /// or open a fresh attempt. A second sign-in while one is open, here or in any door over
    /// the store, is told so at once.
    pub(crate) fn begin_sign_in(&mut self, call: Capability) {
        self.attempts += 1;
        let (logins, revision) = (self.backend.logins(), self.verified);
        if self.attempt.is_some() || !logins.reserve(self.id, self.attempts, revision) {
            return self.answer_sign_in(&call, AuthError::SignInInProgress.into());
        }
        let ticket = SignInTicket {
            door: self.id,
            generation: self.generation(),
            attempt: self.attempts,
        };
        if let Some(kept) = self.kept.take() {
            self.attempt = Some(Attempt {
                ticket: ticket.clone(),
                call: call.clone(),
                nonce: kept.nonce,
                callback: None,
                request: None,
            });
            if self.try_exchange(kept).is_ok() {
                return;
            }
            // The controller no longer holds that attempt: open a fresh one.
            self.attempt = None;
        }
        match self.controller.begin_sign_in() {
            Ok(request) => {
                let url = request.authorize_url;
                let step = SignInStep::Authorize { url };
                let asks = self.asks();
                self.steps.push(SignInWork {
                    ticket: ticket.clone(),
                    step,
                    asks,
                });
                self.attempt = Some(Attempt {
                    ticket,
                    call,
                    nonce: request.nonce_generation,
                    callback: None,
                    request: None,
                });
            }
            Err(error) => {
                self.backend.logins().release(self.id);
                self.answer_sign_in(&call, error.into())
            }
        }
    }

    fn asks(&self) -> Asks {
        let logins = self.backend.logins().clone();
        let committed = self.committed.clone();
        Asks { logins, committed }
    }

    /// The open attempt, which no longer holds the store's sign-in.
    fn take_attempt(&mut self) -> Option<Attempt> {
        self.backend.logins().release(self.id);
        self.attempt.take()
    }

    /// The open attempt's ticket, while one is open: a host stops a token exchange of any
    /// other.
    pub fn attempt(&self) -> Option<&SignInTicket> {
        self.attempt.as_ref().map(|attempt| &attempt.ticket)
    }

    /// Drop the open attempt: its engine retired. The controller releases it if it still
    /// awaits its callback.
    pub(crate) fn drop_sign_in(&mut self) {
        if let Some(attempt) = self.take_attempt() {
            self.controller.cancel_sign_in(attempt.nonce);
        }
        self.steps.clear();
    }

    /// End the open attempt after a sign-out, which the controller ended with it.
    pub(crate) fn end_sign_in(&mut self) {
        if let Some(attempt) = self.take_attempt() {
            let ended = AuthError::NoPendingSignIn.into();
            self.conclude("exactSignIn", &attempt.call, &ended);
        }
        self.steps.clear();
        self.kept = None;
    }

    /// The open attempt's nonce, when `ticket` is its ticket, it is live and it waits for
    /// the step `exchanging` names.
    fn awaiting(&mut self, ticket: &SignInTicket, exchanging: bool) -> Option<u64> {
        self.follow();
        let attempt = self.attempt.as_ref()?;
        let live = attempt.ticket == *ticket && ticket.generation == self.generation();
        (live && attempt.callback.is_some() == exchanging).then_some(attempt.nonce)
    }

    /// The callback arrived: record its token request for the host.
    fn exchange(&mut self, nonce: u64, callback: String) {
        let kept = Kept {
            nonce,
            callback,
            answer: None,
        };
        if let Err(error) = self.try_exchange(kept) {
            self.end_attempt(error.into());
        }
    }

    /// Ask the controller for the exchange of a callback: with the endpoint's kept answer,
    /// that answer commits; otherwise a recorded token request becomes the attempt's next
    /// step. A login it commits with no request (an exchange already answered) or its
    /// refusal ends the attempt.
    fn try_exchange(&mut self, kept: Kept) -> Result<(), AuthError> {
        let Kept {
            nonce,
            callback,
            answer,
        } = kept;
        *self.slot.borrow_mut() = match answer {
            Some(answer) => Slot::Answer(Some(Ok(answer))),
            None => Slot::Record(None),
        };
        let result = self.controller.complete_callback(nonce, &callback);
        let after = std::mem::replace(&mut *self.slot.borrow_mut(), Slot::Record(None));
        let unread = match after {
            Slot::Record(Some((endpoint, form)))
                if matches!(result, Err(AuthError::TokenTransport)) =>
            {
                let attempt = self.attempt.as_mut().expect("an exchanging attempt");
                attempt.callback = Some(callback);
                attempt.request = Some((endpoint.clone(), form.clone()));
                let ticket = attempt.ticket.clone();
                let step = SignInStep::Exchange { endpoint, form };
                let asks = self.asks();
                self.steps.push(SignInWork { ticket, step, asks });
                return Ok(());
            }
            Slot::Answer(Some(Ok(answer))) => Some(answer),
            _ => None,
        };
        match result {
            Err(error @ (AuthError::NoPendingSignIn | AuthError::StaleSignIn)) => Err(error),
            result => {
                self.settle_attempt(nonce, callback, unread, result);
                Ok(())
            }
        }
    }

    /// The attempt's end: its outcome; the callback and the endpoint's unread answer kept
    /// when trying again may succeed.
    fn settle_attempt(
        &mut self,
        nonce: u64,
        callback: String,
        answer: Option<Answer>,
        result: Result<AuthOutcome, AuthError>,
    ) {
        let outcome = result.unwrap_or_else(AuthOutcome::from);
        if !outcome.ok && outcome.retryable {
            self.kept = Some(Kept {
                nonce,
                callback,
                answer,
            });
        }
        self.end_attempt(outcome);
    }

    fn end_attempt(&mut self, outcome: AuthOutcome) {
        if let Some(attempt) = self.take_attempt() {
            self.answer_sign_in(&attempt.call, outcome);
        }
    }

    /// Answer `exactSignIn`: a changed login raises the generation before the asking engine
    /// hears its outcome, so nothing it posts from then on reaches the old partition.
    fn answer_sign_in(&mut self, call: &Capability, outcome: AuthOutcome) {
        self.conclude("exactSignIn", call, &outcome);
    }
}

impl DoorCapability {
    /// Whether this capability's work carried a sealed credential.
    pub fn credentialed(&self) -> bool {
        self.credentialed
    }
}
