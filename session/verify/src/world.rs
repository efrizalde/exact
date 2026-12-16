//! The world the walk runs in. HTTP requests stay outstanding. Each app call (LLP 1172.005
//! E20) is answered by the app's carrier the first time its source and arguments are asked,
//! and that answer is reused for every later ask: one fixed world.
use crate::key;
use exact_engine_api::{Call, CallFailure, CallFailureKind, Engine, Reply, Work};
use exact_engine_carrier::{Asked, Carrier, Heard};
use exact_session::Carries;
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

/// What answers an app call.
pub trait Answers {
    fn answer(&mut self, source: &str, args: &[u8]) -> Reply;
    /// Whether `source` carries provider state whose replies depend on prior calls or
    /// external transitions (LLP 1172.008 E12). Stateful sources bypass argument-only
    /// caching in [`World`].
    fn stateful(&self, _source: &str) -> bool {
        false
    }
    /// Future-relevant provider state folded into the verifier's state key so equal
    /// visible UI with distinct provider state does not merge (LLP 1172.008 E12).
    fn state_key(&self) -> Option<Vec<u8>> {
        None
    }
    /// Reset stateful provider state before replaying a fresh fork from launch.
    fn reset(&mut self) {}
}

impl<F: FnMut(&str, &[u8]) -> Reply> Answers for F {
    fn answer(&mut self, source: &str, args: &[u8]) -> Reply {
        self(source, args)
    }
}

/// The app's carrier process, asked one call at a time.
pub struct Process {
    carrier: Carrier,
    heard: mpsc::Receiver<Heard>,
    key: u64,
}

/// The longest a call is waited for.
const CALL: Duration = Duration::from_secs(30);

impl Process {
    pub fn start(command: Command) -> Result<Process, String> {
        let (tell, heard) = mpsc::channel();
        let carrier = Carrier::start(command, move |h| drop(tell.send(h)))?;
        Ok(Process { carrier, heard, key: 0 })
    }
}

impl Answers for Process {
    fn answer(&mut self, source: &str, args: &[u8]) -> Reply {
        self.key += 1;
        let (key, source, args) = (self.key, source.to_string(), args.to_vec());
        let failed = |why: String| {
            let (kind, message) = (CallFailureKind::Unavailable, format!("{source}: {why}"));
            Reply::Called(Err(CallFailure::new(kind, message)))
        };
        let asked = Asked { key, source: source.clone(), args };
        if let Err(why) = self.carrier.ask(&asked) {
            return failed(why);
        }
        loop {
            match self.heard.recv_timeout(CALL) {
                Ok(Heard::Answered(a)) if a.key == key => return a.reply,
                Ok(Heard::Answered(_)) => continue,
                Ok(Heard::Ended(e) | Heard::WriteFailed(e)) => return failed(e),
                Err(_) => return failed(format!("no answer within {} s", CALL.as_secs())),
            }
        }
    }
}

#[derive(Default)]
pub struct World {
    pub(crate) unanswered: Option<String>,
    answers: Option<Box<dyn Answers>>,
    kept: BTreeMap<(String, Vec<u8>), Reply>,
    #[cfg(test)]
    pub(crate) seed_cache_stateful: bool,
    #[cfg(test)]
    pub(crate) seed_omit_state_key: bool,
}

/// Released work carried in one fork. Tickets of the last input are in release order.
pub struct Released<C> {
    pub pending: BTreeMap<u64, Work<C>>,
    pub latest: Vec<u64>,
    pub retired: BTreeMap<u64, Work<C>>,
    pub earlier: BTreeMap<u64, u64>,
    pub calls: CallReleases<C>,
    last_by_target: BTreeMap<String, u64>,
    last: Option<u64>,
}

pub struct CallReleases<C> {
    pub latest: Vec<u64>,
    pub all: BTreeMap<u64, Call<C>>,
    pub cancelled: BTreeSet<u64>,
    pub cancelled_at_release: BTreeSet<u64>,
    pub held: BTreeSet<u64>,
    pub earlier: BTreeMap<u64, u64>,
    last_by_target: BTreeMap<String, u64>,
    stop_at: Option<u64>,
    stopped: bool,
    hold: Option<u64>,
    #[cfg(test)]
    pub answered: u64,
}

impl<C> Default for CallReleases<C> {
    fn default() -> Self {
        Self {
            latest: vec![],
            all: BTreeMap::new(),
            cancelled: BTreeSet::new(),
            cancelled_at_release: BTreeSet::new(),
            held: BTreeSet::new(),
            earlier: BTreeMap::new(),
            last_by_target: BTreeMap::new(),
            stop_at: None,
            stopped: false,
            hold: None,
            #[cfg(test)]
            answered: 0,
        }
    }
}

impl<C> CallReleases<C> {
    /// Replay with carrier answers up to the batch that releases this call.
    pub fn stop_at(ticket: u64) -> Self {
        Self { stop_at: Some(ticket), ..Self::default() }
    }

    pub fn holding(ticket: u64, earlier: Option<u64>) -> Self {
        Self { hold: earlier, ..Self::stop_at(ticket) }
    }

    fn record(&mut self, ticket: u64, call: Call<C>, sibling: Option<u64>) {
        if let Some(earlier) = self.last_by_target.insert(call.target.clone(), ticket).or(sibling) {
            self.earlier.insert(ticket, earlier);
        }
        if self.cancelled.contains(&ticket) {
            self.cancelled_at_release.insert(ticket);
        }
        self.latest.push(ticket);
        self.all.insert(ticket, call);
    }
}

pub fn same_call<A, B>(a: &Call<A>, b: &Call<B>) -> bool {
    a.target == b.target && a.source == b.source && a.args == b.args
}

impl<C> Default for Released<C> {
    fn default() -> Self {
        Self {
            pending: BTreeMap::new(),
            latest: vec![],
            retired: BTreeMap::new(),
            earlier: BTreeMap::new(),
            calls: CallReleases::default(),
            last_by_target: BTreeMap::new(),
            last: None,
        }
    }
}

impl<C> Released<C> {
    fn release(&mut self, ticket: u64, work: Work<C>) {
        if let Some(earlier) = self.last_by_target.insert(work.target.clone(), ticket).or(self.last)
        {
            self.earlier.insert(ticket, earlier);
        }
        self.last = Some(ticket);
        self.latest.push(ticket);
        self.pending.insert(ticket, work);
    }

    fn cancel(&mut self, ticket: u64) {
        if let Some(work) = self.pending.remove(&ticket) {
            self.retired.insert(ticket, work);
        }
    }

    pub fn get(&self, ticket: u64) -> Option<&Work<C>> {
        self.pending.get(&ticket).or_else(|| self.retired.get(&ticket))
    }

    pub fn key(&self) -> key::Work {
        self.pending
            .iter()
            .map(|(&ticket, w)| {
                (ticket, (w.method.clone(), w.url.clone(), w.target.clone(), w.body.clone()))
            })
            .collect()
    }
}

/// Rounds of calls one input may cause before the walk calls them unsettled.
const ROUNDS: usize = 64;

impl World {
    /// A world whose calls `answers` answers; with none, a call is an error.
    pub fn new(answers: Option<Box<dyn Answers>>) -> World {
        World {
            answers,
            unanswered: None,
            kept: BTreeMap::new(),
            #[cfg(test)]
            seed_cache_stateful: false,
            #[cfg(test)]
            seed_omit_state_key: false,
        }
    }

    pub fn reset(&mut self) {
        if let Some(answers) = self.answers.as_mut() {
            answers.reset();
        }
    }

    pub fn state_key(&self) -> Option<Vec<u8>> {
        #[cfg(test)]
        if self.seed_omit_state_key {
            return None;
        }
        self.answers.as_deref().and_then(Answers::state_key)
    }

    /// Answer every call the engine released, and the calls those answers release, then
    /// take its HTTP work and cancellations.
    pub fn settle<E: Engine + Carries>(
        &mut self,
        engine: &mut E,
        work: &mut Released<E::Capability>,
    ) -> Result<(), String> {
        for _ in 0..ROUNDS {
            for w in engine.take_work() {
                let info = E::info(&w.capability);
                work.release(info.ticket, w);
            }
            let cancelled = engine.take_cancelled();
            for &ticket in &cancelled {
                work.cancel(ticket);
                work.calls.held.remove(&ticket);
            }
            if self.answers.is_some() {
                work.calls.cancelled.extend(cancelled);
            }
            let calls = engine.take_calls();
            if calls.is_empty() {
                return Ok(());
            }
            work.calls.stopped |= work.calls.stop_at.is_some_and(|ticket| {
                calls.iter().any(|call| E::info(&call.capability).ticket == ticket)
            });
            let mut sibling = None;
            for call in calls {
                let ticket = E::info(&call.capability).ticket;
                if !work.calls.cancelled.contains(&ticket) {
                    if work.calls.stopped || work.calls.hold == Some(ticket) {
                        work.calls.held.insert(ticket);
                    } else {
                        let reply = self.answer(&call)?;
                        engine.deliver(&call.capability, reply);
                        #[cfg(test)]
                        {
                            work.calls.answered += 1;
                        }
                    }
                }
                work.calls.record(ticket, call, sibling);
                sibling = Some(ticket);
            }
        }
        Err(format!("the app's calls did not settle within {ROUNDS} rounds"))
    }

    pub fn answer<C>(&mut self, call: &Call<C>) -> Result<Reply, String> {
        #[cfg(test)]
        let cache_stateful = self.seed_cache_stateful;
        #[cfg(not(test))]
        let cache_stateful = false;
        if !cache_stateful && self.answers.as_deref().is_some_and(|a| a.stateful(&call.source)) {
            return Ok(self.answers.as_mut().unwrap().answer(&call.source, &call.args));
        }
        let asked = (call.source.clone(), call.args.clone());
        if let Some(kept) = self.kept.get(&asked) {
            return Ok(kept.clone());
        }
        let answers = self.answers.as_mut().ok_or_else(|| {
            self.unanswered = Some(call.source.clone());
            format!("the app called `{}`, and this world answers no call", call.source)
        })?;
        let reply = answers.answer(&call.source, &call.args);
        self.kept.insert(asked, reply.clone());
        Ok(reply)
    }

    /// What the walk does not vary, as its evidence names it.
    pub fn fixed(&self) -> Vec<String> {
        let mut fixed = vec![
            "typed text".to_string(),
            "scroll positions short of an end".into(),
            "time".into(),
            "HTTP answers (none arrives)".into(),
        ];
        if self.answers.is_some() {
            fixed.push(format!(
                "app call answers ({} asked once of the carrier and reused)",
                self.kept.len()
            ));
        }
        fixed
    }
}
