//! What a session holds, and how each request changes it.
//!
//! The journal has one entry per turn the engine recorded, in order: the external event
//! that caused it, with what the turn record leaves out (a delivery's reply). Between turns
//! come the host's presentation calls and the session's edits to the app. A checkpoint is
//! a prefix of both. Reopening one builds a fresh engine from the app as the session opened
//! it and replays the prefix; replay must give the same turn records.
use crate::api::{self, Answer, Code, Mount, Op, Refused, Revisions, Until};
use crate::Carries;
mod between;
mod layout;
mod reads;
mod replies;
#[path = "selection.rs"]
mod selection;
mod style;
use crate::abandoned::{Abandoned, AbandonedStore};
use between::{Between, SourceEdit};
use exact_engine_api::{
    Answered, Arrival, CallFailure, CapabilityInfo, Cause, Deadlines, Engine, Event, Question,
    Reply, Ticket, Turn, Verdict, Work,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
pub(crate) type Seen = Work<CapabilityInfo>;
pub(crate) const CALL: &str = "call";
/// The release's answer route survives verification of the same release on reopen.
pub(crate) struct Asked {
    pub epoch: u64,
    pub ticket: Ticket,
    pub source: String,
    pub args: Vec<u8>,
    pub saved: Option<Reply>,
}
#[derive(Clone, Debug)]
enum Entry {
    Open(String),
    Event(Event, Option<Arrival>),
    Clock(Box<exact_engine_api::ClockFiring>),
    /// `None`: the turn was a delivery the session did not make, so it cannot replay it.
    Deliver(Ticket, Option<Reply>),
    /// An edit the engine recorded as a turn; the session replays its own between turns.
    Edit,
}
impl Entry {
    fn digest(&self, prefix: u64) -> u64 {
        // Checkpoint identity depends on the replay input, independent of its ingress reading.
        let input = match self {
            Self::Event(event, _) => format!("Event({event:?})"),
            Self::Clock(firing) => {
                let (arm, now_ms, step, live) =
                    (&firing.arm, firing.now_ms, firing.step, &firing.live);
                format!("Clock(ClockFiring {{ arm: {arm:?}, now_ms: {now_ms:?}, step: {step:?}, live: {live:?} }})")
            }
            entry => format!("{entry:?}"),
        };
        crate::digest(prefix, input.as_bytes())
    }
}
/// Every capability the engine released, with its work, and the work not yet answered or
/// cancelled.
struct Books<C> {
    held: BTreeMap<Ticket, (C, Seen)>,
    outstanding: BTreeSet<Ticket>,
    retired: BTreeSet<Ticket>,
}
impl<C: Clone> Books<C> {
    fn new() -> Self {
        Self {
            held: BTreeMap::new(),
            outstanding: BTreeSet::new(),
            retired: BTreeSet::new(),
        }
    }
    /// Take what the engine released and cancelled since the last take: its HTTP work, its
    /// cancellations and the tickets of its calls.
    fn take<E: Carries<Capability = C>>(
        &mut self,
        engine: &mut E,
        generation: Option<u64>,
    ) -> (Vec<Seen>, Vec<Ticket>, Vec<Ticket>) {
        let info = |capability: &C| {
            let mut info = E::info(capability);
            if let Some(generation) = generation {
                info.generation = generation;
            }
            info
        };
        let mut released = vec![];
        for work in engine.take_work() {
            let info = info(&work.capability);
            let seen = Work {
                capability: info.clone(),
                target: work.target,
                method: work.method,
                url: work.url,
                headers: work.headers,
                body: work.body,
                forced: work.forced,
                cacheable: work.cacheable,
            };
            self.held
                .insert(info.ticket, (work.capability, seen.clone()));
            self.outstanding.insert(info.ticket);
            released.push(seen);
        }
        let mut calls = vec![];
        for call in engine.take_calls() {
            let info = info(&call.capability);
            let seen = Work {
                capability: info.clone(),
                target: call.target,
                method: CALL.into(),
                url: call.source,
                headers: vec![],
                body: call.args,
                forced: false,
                cacheable: false,
            };
            self.held.insert(info.ticket, (call.capability, seen));
            self.outstanding.insert(info.ticket);
            calls.push(info.ticket);
        }
        let cancelled = engine.take_cancelled();
        for &t in &cancelled {
            if self.outstanding.remove(&t) {
                self.retired.insert(t);
            }
        }
        (released, cancelled, calls)
    }
    fn is_call(&self, t: &Ticket) -> bool {
        self.held
            .get(t)
            .is_some_and(|(_, seen)| seen.method == CALL)
    }
    /// HTTP work not yet answered or cancelled; a call is the carrier's to answer.
    fn outstanding(&self) -> Vec<Seen> {
        let seen = |t| self.held[t].1.clone();
        let work = self.outstanding.iter().filter(|t| !self.is_call(t));
        work.map(seen).collect()
    }
}
/// A mount's plan node and optional shared use occupy one key. The low word is
/// zero for a plain node. The wire record is projected when a reader asks for it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct MountKey {
    address: u64,
    keys: Vec<String>,
}

/// What one journal entry mounted and unmounted, and whether it ended its request.
pub(super) type Mounts = (Vec<MountKey>, Vec<MountKey>, bool);

fn delta(before: &BTreeSet<MountKey>, now: &BTreeSet<MountKey>) -> Mounts {
    (
        now.difference(before).cloned().collect(),
        before.difference(now).cloned().collect(),
        true,
    )
}

impl MountKey {
    pub(super) fn new(site: u64, use_id: Option<u32>, keys: Vec<String>) -> Self {
        let site = u32::try_from(site).expect("a mounted plan node has a u32 ordinal");
        let use_id = use_id.map_or(0, |id| {
            id.checked_add(1).expect("a plan has fewer than 2^32 uses")
        });
        Self {
            address: (u64::from(site) << 32) | u64::from(use_id),
            keys,
        }
    }

    pub(super) fn record(self) -> Mount {
        Mount {
            site: self.address >> 32,
            use_id: (self.address as u32).checked_sub(1),
            keys: self.keys,
        }
    }
}

#[derive(Clone)]
enum TrackedFile {
    /// Bytes before the session's first edit and after its last edit.
    UnchangedOutside { opened: Vec<u8>, written: Vec<u8> },
    /// Modified outside the session after a session edit; rolling back to the
    /// opening bytes would erase external edits.
    ExternallyChanged,
}

pub(crate) struct State<E: Engine> {
    pub(super) board: Option<exact_studio::Board>,
    pub(super) board_generation: std::cell::Cell<u64>,
    pub(super) board_config: Option<(PathBuf, exact_session_host::Hosts)>,
    pub(super) engine: E,
    state_schema: Option<String>,
    make: Box<dyn Fn() -> Result<E, String>>,
    journal: Vec<Entry>,
    /// Entries between turns restore the presentation, viewport and edits that a turn saw.
    pub(super) between: Vec<(usize, Between)>,
    /// The app's design file, which edits write; `None` when the session acts for no app
    /// directory, and so cannot rebuild an app it edited.
    pub(super) design: Option<PathBuf>,
    /// The design file's bytes before the session's first edit and after its last.
    pub(super) kept: Option<(Vec<u8>, Vec<u8>)>,
    /// The app's directory, whose source typed edits write; and that source's tracked bytes
    /// across typed edits.
    pub(super) app: Option<PathBuf>,
    source: Option<TrackedFile>,
    selection: selection::History,
    pub(super) authored: Option<Result<crate::authored::Sources, String>>,
    source_shifts: Vec<(usize, crate::authored::Shift)>,
    edit_serial: u64,
    /// Hook invoked during replay just before compiling a fresh engine (used by tests to
    /// simulate an external file mutation racing replay).
    #[cfg(test)]
    pub(super) before_replay: Option<Box<dyn Fn()>>,
    #[cfg(test)]
    ignore_cursor: bool,
    #[cfg(test)]
    run_refused_input: bool,
    /// `digests[n]`: of the journal's first `n` entries, how many moved the session, and
    /// their digest. Replay sees refused commits too. A refused input that spent a
    /// timer advances the checkpoint with the firing (LLP 1172.005 E12).
    digests: Vec<(u64, u64)>,
    books: Books<E::Capability>,
    #[cfg(test)]
    restore_generation: Option<u64>,
    abandoned: AbandonedStore,
    legacy_reoffered: BTreeSet<Ticket>,
    legacy_offers: BTreeSet<Ticket>,
    #[cfg(test)]
    generation_seed: Option<tests::GenerationSeed>,
    #[cfg(test)]
    authorization_counts: std::cell::Cell<[usize; 4]>,
    #[cfg(test)]
    pub(super) selection_work: std::cell::Cell<[usize; 3]>,
    #[cfg(test)]
    pub(super) seed_selection_rescan: bool,
    /// Released and cancelled since an engine client's last take.
    work: Vec<Seen>,
    test_work: Option<Vec<Seen>>,
    /// Some until the first data wait in a test that opens with `before data`.
    deferred: Option<Vec<(CapabilityInfo, Reply)>>,
    pending_failures: Option<Result<Vec<api::TestFailure>, String>>,
    cancelled: Vec<Ticket>,
    /// The session's name, which qualifies its tickets for `why`.
    name: String,
    /// `revisions[n]`: the revisions when the journal's entry `n` was taken; `seen` now.
    revisions: Vec<Revisions>,
    /// `mounts[n]`: the nodes journal entry `n` mounted and unmounted, and whether it ended
    /// the request its scene change is cited to; `shown` the scene now.
    pub(super) mounts: Vec<Mounts>,
    shown: std::collections::BTreeSet<MountKey>,
    seen: Revisions,
    /// Calls released and not yet handed to the carrier.
    asked: Vec<Ticket>,
    dispatched_calls: BTreeSet<Ticket>,
    /// Outcomes received outside a restored prefix, kept for a call already dispatched.
    saved_calls: BTreeMap<Ticket, Reply>,
    #[cfg(test)]
    pub(super) seed: Option<crate::calls_tests::Seed>,
}
impl<E: Carries + crate::Resolved + crate::Provenance> State<E> {
    pub fn new(
        engine: E,
        make: Box<dyn Fn() -> Result<E, String>>,
        app: Option<&Path>,
        name: String,
    ) -> Self {
        let (journal, books) = (vec![], Books::new());
        let digests = vec![(0, crate::digest(0, b""))];
        let (work, cancelled) = (vec![], vec![]);
        Self {
            board: None,
            board_generation: std::cell::Cell::new(0),
            board_config: None,
            engine,
            state_schema: None,
            make,
            journal,
            between: vec![],
            design: app.and_then(|app| contract::design_path(&app.join("app.contract"))),
            kept: None,
            app: app.map(Path::to_path_buf),
            source: None,
            selection: Default::default(),
            authored: app.map(crate::authored::Sources::read),
            source_shifts: vec![],
            edit_serial: 0,
            #[cfg(test)]
            before_replay: None,
            #[cfg(test)]
            ignore_cursor: false,
            #[cfg(test)]
            run_refused_input: false,
            digests,
            books,
            #[cfg(test)]
            restore_generation: None,
            abandoned: AbandonedStore::default(),
            legacy_reoffered: BTreeSet::new(),
            legacy_offers: BTreeSet::new(),
            #[cfg(test)]
            generation_seed: None,
            #[cfg(test)]
            authorization_counts: std::cell::Cell::new([0; 4]),
            work,
            test_work: None,
            deferred: None,
            pending_failures: None,
            cancelled,
            name,
            revisions: vec![],
            #[cfg(test)]
            selection_work: std::cell::Cell::new([0; 3]),
            #[cfg(test)]
            seed_selection_rescan: false,
            mounts: vec![],
            shown: Default::default(),
            seen: Revisions::default(),
            asked: vec![],
            dispatched_calls: BTreeSet::new(),
            saved_calls: BTreeMap::new(),
            #[cfg(test)]
            seed: None,
        }
    }
    pub fn turns(&self) -> u64 {
        self.journal.len() as u64
    }
    pub fn checkpoint(&self) -> String {
        self.selection.checkpoint(
            self.checkpoint_parts(self.journal.len(), self.between.len()),
            self.selection.len(),
        )
    }

    fn checkpoint_at(&self, n: usize, cursor: usize) -> String {
        let count = self.selection.before((n, cursor));
        self.selection
            .checkpoint(self.checkpoint_parts(n, cursor), count)
    }

    fn checkpoint_parts(&self, n: usize, cursor: usize) -> (u64, u64) {
        let (moved, at) = self.digests[n];
        let digest = self.between[..cursor]
            .iter()
            // Reopening a checkpoint resets its presentation and preserves its identity.
            .filter_map(|(at, record)| record.call().map(|op| (at, op)))
            .fold(at, |d, op| crate::digest(d, format!("{op:?}").as_bytes()));
        (moved + self.boards(cursor), digest)
    }

    fn boards(&self, cursor: usize) -> u64 {
        self.between[..cursor]
            .iter()
            .filter(|(_, record)| matches!(record.call(), Some(Op::Studio { .. })))
            .count() as u64
    }

    pub fn handle(&mut self, op: Op) -> Result<Answer, Refused> {
        use Op::{Acknowledge, Refuse, TakeRevision};
        if let Op::Studio { op, bounds } = op {
            return self.studio(op, bounds);
        }
        match op {
            Op::SetStyle { .. } => {
                let result = self
                    .set_style(op, None, None)
                    .map(|edit| edit.diff)
                    .map_err(|diagnostic| api::EditRefused {
                        target: diagnostic.id == exact_diag::ids::SESSION_NO_TARGET.name,
                        message: diagnostic.message,
                    });
                return Ok(Answer::StyleSet(result));
            }
            Op::EditStyle {
                host: None,
                test_id,
                property,
                value,
                expect,
            } => {
                let (test_id, selected) = match test_id {
                    Some(test_id) => (test_id, None),
                    None => match self.style_selection() {
                        Ok((label, place)) => (label, Some(place)),
                        Err(diagnostic) => {
                            return Ok(Answer::StyleEdited(Err(Box::new(diagnostic))))
                        }
                    },
                };
                return Ok(Answer::StyleEdited(self.set_style(
                    Op::SetStyle {
                        test_id,
                        property,
                        value,
                    },
                    selected,
                    expect.as_deref(),
                )));
            }
            Op::EditToken { name, value } => return self.edit_token(name, value),
            _ => {}
        }
        let edit = matches!(&op, Op::Sync(Question::SetToken { .. }));
        let host =
            (edit || matches!(&op, Acknowledge(_) | Refuse(_) | TakeRevision)).then(|| op.clone());
        let file = if edit {
            if let Some(app) = &self.app {
                if contract::design_path(&app.join("app.contract")) != self.design {
                    return Err(Refused::new(
                        Code::EditRefused,
                        "The selected design changed since launch. Reopen the app before editing.",
                    ));
                }
            }
            self.check_saved_design()
                .map_err(|error| Refused::new(Code::EditRefused, error))?;
            self.design
                .as_ref()
                .map(|path| {
                    std::fs::read(path).map_err(|error| {
                        Refused::new(
                            Code::EditRefused,
                            format!(
                                "Read {}: {error}. Restore the selected design.",
                                path.display()
                            ),
                        )
                    })
                })
                .transpose()?
        } else {
            None
        };
        if let (Op::Sync(Question::SetToken { name, value }), Some(bytes)) = (&op, &file) {
            let text = std::str::from_utf8(bytes).map_err(|error| {
                Refused::new(
                    Code::EditRefused,
                    format!("Read the selected design as UTF-8: {error}"),
                )
            })?;
            exact_forma::EditNames::parse(text, &contract_lower::forma_vocab())
                .and_then(|names| names.resolve(name).and_then(|target| target.set(value)))
                .map_err(|errors| {
                    Refused::new(
                        Code::EditRefused,
                        errors
                            .into_iter()
                            .map(|error| error.message)
                            .collect::<Vec<_>>()
                            .join("\n"),
                    )
                })?;
        }

        let answer = match op {
            Op::Selection { query, .. } => return Ok(Answer::Selection(self.select(query))),
            Op::Selected { expected, property } => {
                return Ok(Answer::Selected(
                    self.read_selected(&expected, property.as_deref()),
                ));
            }
            Op::PublishedSite(target) => {
                return Ok(Answer::PublishedSite(self.published_site(target)));
            }
            Op::State(read) => Answer::State(self.read_state(&read)),
            Op::TestValue(path) => return Ok(Answer::TestValue(self.read_test_value(&path))),
            Op::TestPreference { .. } | Op::TestViewport(..) => return Ok(self.configure_test(op)),
            Op::TestDeadline => {
                let engine = self.require_test().map(|()| self.engine.read_engine());
                return Ok(Answer::TestDeadline(engine.map(Deadlines::deadline)));
            }
            Op::TestClock(step) => Answer::TestClock(
                self.require_test()
                    .and_then(|()| self.engine.test_clock(step)),
            ),
            Op::TestMatches { path, comparison } => {
                return Ok(Answer::TestMatches(
                    self.require_test()
                        .and_then(|()| self.engine.test_matches(&path, &comparison)),
                ));
            }
            Op::TestFailures => return Ok(Answer::TestFailures(self.test_failures())),
            Op::Screen => Answer::Screen(self.engine.screen()),
            Op::ImageNodes => {
                return Ok(Answer::ImageNodes(self.engine.read_engine().image_nodes()))
            }
            Op::Layout(measures) => Answer::Layout(self.layout(&measures)),
            Op::Named(name) => Answer::Named(self.engine.named(&name)),
            Op::TestName(target) => return Ok(Answer::TestName(self.test_name(&target))),
            Op::TestFocus(target) => return Ok(Answer::TestFocus(self.test_focus(&target))),
            Op::DragOffer(target) => return Ok(Answer::DragOffer(self.drag_formats(&target))),
            Op::Show(target) => return Ok(Answer::Shown(self.show(target))),
            Op::Post(event) => Answer::Verdict(self.engine.post(event)),
            Op::Input(event) => {
                let posted = self.engine.post(event);
                let queued = posted == Verdict::Queued;
                #[cfg(test)]
                let queued = queued || self.run_refused_input;
                Answer::Verdict(if queued { self.engine.run() } else { posted })
            }
            Op::Type { test_id, text } => match self.engine.dispatch_type(&test_id, text) {
                Ok(secure) => Answer::Typed(secure),
                Err(verdict) => Answer::Verdict(verdict),
            },
            Op::Resize(_) => return Ok(self.resize(op)),
            Op::Refuse(shown) => Answer::Verdict(self.engine.refuse(shown)),
            Op::Acknowledge(shown) => Answer::Verdict(self.engine.acknowledge(shown)),
            Op::Run => Answer::Verdict(self.engine.run()),
            Op::Sync(question) => match self.engine.sync(question) {
                Ok(answered) => Answer::Answered(answered),
                Err(verdict) => Answer::Verdict(verdict),
            },
            Op::Answer { capability, reply } => {
                return Ok(Answer::Verdict(self.answer(capability, reply)));
            }
            Op::AnswerReport { capability, reply } => {
                return Ok(Answer::DeliveryReport(
                    self.answer_report(capability, reply),
                ));
            }
            Op::TakeWork => Answer::Work(self.take_work()),
            Op::TakeCancelled => Answer::Tickets(std::mem::take(&mut self.cancelled)),
            Op::TakeRevision => {
                Answer::Revision(self.engine.take_revision().map(|r| r.map(Box::new)))
            }
            Op::Open(url) => Answer::Opened(self.engine.open(&url).map_err(Into::into)),
            Op::Url => Answer::Url(self.engine.url()),
            Op::StyleTrace { target, property } => {
                return Ok(Answer::StyleTrace(self.style_trace(&target, &property)));
            }
            Op::Design => {
                let app = self
                    .app
                    .as_deref()
                    .ok_or(Refused::new(Code::Malformed, "the session has no app"))?;
                Answer::Design(
                    exact_session_host::revision(app)
                        .map_err(|e| Refused::new(Code::Malformed, e))?,
                )
            }
            Op::Turns(from) => Answer::Turns(self.engine.turns(from)),
            Op::Outstanding => Answer::Work(self.books.outstanding()),
            Op::Reopen(id) => return self.reopen(&id),
            Op::Record(range) => return self.record(&range).map(Answer::Record),
            Op::Why(subject) => return Ok(Answer::Why(self.why(&subject).map(Box::new))),
            Op::Calls => Answer::Calls(self.calls()),
            Op::Mounted(sites) => Answer::Mounted(self.engine.mounted(&sites)),
            Op::MountedAt(at) => self.locate_mounted(at, "")?,
            Op::MountedAtRevision {
                place,
                source_revision,
            } => self.locate_mounted(place, &source_revision)?,
            Op::Style { test_id, property } => return self.style(&test_id, &property),
            Op::Studio { .. }
            | Op::Wait { .. }
            | Op::StartOpen { .. }
            | Op::WaitHandle { .. }
            | Op::Handles
            | Op::StartVerify(_)
            | Op::Close
            | Op::Host { .. }
            | Op::ReopenHost { .. }
            | Op::SetStyle { .. }
            | Op::EditStyle { .. }
            | Op::UndoHost { .. }
            | Op::EditToken { .. }
            | Op::EditHostToken { .. } => {
                unreachable!("the session's loop answers these")
            }
        };
        match &answer {
            Answer::Revision(Ok(Some(r))) => self.seen.engine = r.header.revision,
            Answer::Verdict(Verdict::Accepted) => {
                if let Some(Acknowledge(shown)) = &host {
                    self.seen.presented = shown.revision;
                }
            }
            _ => {}
        }
        self.absorb(None);
        let edited = edit && matches!(answer, Answer::Answered(_));
        if let (true, Some(file), Some(path)) = (edited, file, &self.design) {
            self.kept = Some((
                self.kept.take().map_or(file, |k| k.0),
                std::fs::read(path).unwrap_or_default(),
            ));
            self.authored = self.app.as_deref().map(crate::authored::Sources::read);
        }
        // The replay maps accepted presentation records to the candidate's stamps.
        let retain = |op: &Op| match op {
            Acknowledge(_) | Refuse(_) => matches!(answer, Answer::Verdict(Verdict::Accepted)),
            _ => edited || !edit,
        };
        if let Some(op) = host.filter(retain) {
            self.journal_call(op);
        }
        Ok(answer)
    }

    pub(super) fn journal_call(&mut self, op: Op) {
        self.journal_call_at(op, None);
    }

    fn journal_call_at(&mut self, op: Op, source: Option<SourceEdit>) {
        let edit = matches!(
            op,
            Op::SetStyle { .. } | Op::Sync(Question::SetToken { .. })
        )
        .then(|| {
            self.edit_serial += 1;
            format!("engine-{}", self.edit_serial)
        });
        self.between
            .push((self.journal.len(), Between::Call { op, edit, source }));
    }

    fn last_edit(&self) -> String {
        self.between
            .last()
            .and_then(|(_, call)| call.edit())
            .expect("an accepted edit has a journal entry")
            .into()
    }

    fn edit_token(&mut self, name: String, value: String) -> Result<Answer, Refused> {
        match self.handle(Op::Sync(Question::SetToken { name, value }))? {
            Answer::Answered(Answered::Texts(diff)) => {
                let Answer::Design(design) = self.handle(Op::Design)? else {
                    unreachable!("the design read answers its revision")
                };
                Ok(Answer::TokenEdited {
                    diff,
                    design,
                    edit: self.last_edit(),
                })
            }
            answer => Ok(answer),
        }
    }

    fn authorize(&self, claimed: &CapabilityInfo) -> Result<&E::Capability, Verdict> {
        let same_holder = |expected: &CapabilityInfo| {
            claimed.session == expected.session
                && claimed.owner == expected.owner
                && claimed.kind == expected.kind
        };
        #[cfg(test)]
        use tests::AuthorizationStep;
        #[cfg(test)]
        self.count_authorization(AuthorizationStep::Held);
        let held = self.books.held.get(&claimed.ticket);
        if let Some((authority, seen)) = held.filter(|(_, seen)| same_holder(&seen.capability)) {
            #[cfg(test)]
            self.count_authorization(AuthorizationStep::Compare);
            if claimed.generation == seen.capability.generation {
                return Ok(authority);
            }
        }
        let archived_ticket = || {
            #[cfg(test)]
            self.count_authorization(AuthorizationStep::Archive);
            self.abandoned.has_ram_ticket(claimed.ticket)
        };
        #[cfg(test)]
        if self.generation_seed == Some(tests::GenerationSeed::LookupArchiveTwice) {
            std::hint::black_box(archived_ticket());
        }
        let abandoned = if archived_ticket() {
            #[cfg(test)]
            self.count_authorization(AuthorizationStep::ArchivedGeneration);
            self.abandoned.get_ram(claimed.ticket, claimed.generation)
        } else {
            None
        };
        if abandoned.is_some_and(|release| same_holder(&release.capability))
            || self.abandoned.is_evicted_holder(claimed)
        {
            return Err(Verdict::StaleGeneration);
        }
        let verdict = match held {
            None => Verdict::UnknownCapability,
            Some((_, seen)) if claimed.session != seen.capability.session => Verdict::WrongSession,
            Some((_, seen)) if claimed.owner != seen.capability.owner => Verdict::OwnerGone,
            Some((_, seen)) if claimed.kind != seen.capability.kind => Verdict::UnknownCapability,
            Some(_) => Verdict::StaleGeneration,
        };
        Err(verdict)
    }

    #[cfg(test)]
    fn count_authorization(&self, step: tests::AuthorizationStep) {
        let mut counts = self.authorization_counts.get();
        counts[step as usize] += 1;
        self.authorization_counts.set(counts);
    }

    fn offer_current(&mut self, legacy: &CapabilityInfo) {
        let ticket = legacy.ticket;
        if self.books.outstanding.contains(&ticket)
            && self.books.held.get(&ticket).is_some_and(|(_, work)| {
                work.capability.session == legacy.session
                    && work.capability.kind == legacy.kind
                    && work.method != CALL
            })
            && self.legacy_reoffered.insert(ticket)
        {
            self.legacy_offers.insert(ticket);
        }
    }

    fn take_work(&mut self) -> Vec<Seen> {
        let mut work = std::mem::take(&mut self.work);
        if !self.legacy_offers.is_empty() {
            let mut offers = std::mem::take(&mut self.legacy_offers);
            for queued in &work {
                offers.remove(&queued.capability.ticket);
            }
            work.extend(offers.into_iter().filter_map(|ticket| {
                self.books
                    .outstanding
                    .contains(&ticket)
                    .then(|| self.books.held[&ticket].1.clone())
            }));
        }
        work
    }

    fn absorb(&mut self, mut admitted: Option<(Ticket, Reply)>) {
        #[cfg(test)]
        let generation = self.restore_generation;
        #[cfg(not(test))]
        let generation = None;
        let (released, cancelled, calls) = self.books.take(&mut self.engine, generation);
        let turns = self.engine.turns(self.turns());
        let moved = !turns.is_empty();
        for turn in turns {
            let refused = turn.verdict == Verdict::CommitRefused;
            let unchanged = refused
                && matches!(&turn.cause, Cause::Event(event) if !matches!(event, Event::Clock { .. }));
            let entry = match turn.cause {
                Cause::Open(url) => Entry::Open(url),
                Cause::Event(event) => Entry::Event(event, turn.arrival),
                Cause::ClockFired(firing) => Entry::Clock(firing),
                Cause::Deliver(ticket) => {
                    let reply = admitted.take_if(|(t, _)| *t == ticket);
                    Entry::Deliver(ticket, reply.map(|(_, reply)| reply))
                }
                Cause::Edit(_) => Entry::Edit,
            };
            let (moved, at) = self.digests[self.journal.len()];
            self.digests.push(match unchanged {
                true => (moved, at),
                false => (moved + 1, entry.digest(at)),
            });
            self.journal.push(entry);
            self.revisions.push(self.seen);
            self.mounts.push(Default::default());
        }
        // The scene after the request: what changed is the last turn's.
        if moved {
            let now = self.scene();
            let before = std::mem::replace(&mut self.shown, now);
            if let Some(last) = self.mounts.last_mut() {
                *last = delta(&before, &self.shown);
            }
        }
        self.test_work
            .as_mut()
            .unwrap_or(&mut self.work)
            .extend(released);
        self.cancelled.extend(cancelled);
        self.asked.extend(calls);
    }
    /// The identity of every node of the engine's scene.
    fn scene(&self) -> BTreeSet<MountKey> {
        Self::scene_of(&self.engine)
    }

    fn scene_of(engine: &E) -> BTreeSet<MountKey> {
        if let Some(plain) = engine.plain_mounts() {
            return plain
                .into_iter()
                .map(|(site, keys)| MountKey::new(site, None, keys))
                .collect();
        }
        engine
            .scene()
            .into_iter()
            .map(|m| MountKey::new(m.site, m.use_id, m.keys.unwrap_or_default()))
            .collect()
    }
    /// The calls released since the last take, for the carrier.
    pub fn take_asked(&mut self) -> Vec<Asked> {
        let asked = std::mem::take(&mut self.asked).into_iter();
        let asked = asked.filter(|t| self.books.outstanding.contains(t));
        let asked = asked.filter_map(|t| self.books.held.get(&t).map(|(_, s)| (t, s)));
        asked
            .filter_map(|(ticket, seen)| {
                let saved = self.saved_calls.remove(&ticket);
                if saved.is_none() && !self.dispatched_calls.insert(ticket) {
                    return None;
                }
                Some(Asked {
                    epoch: seen.capability.generation,
                    ticket,
                    source: seen.url.clone(),
                    args: seen.body.clone(),
                    saved,
                })
            })
            .collect()
    }
    /// Only a test inspecting the initial screen may read through outstanding calls.
    pub fn waiting_for_calls(&self) -> bool {
        self.deferred.is_none() && self.books.outstanding.iter().any(|t| self.books.is_call(t))
    }
    /// Deliver only to the verified release the carrier was asked for.
    pub fn called(&mut self, epoch: u64, ticket: Ticket, reply: Reply) -> bool {
        let Some((capability, seen)) = self.books.held.get(&ticket) else {
            return false;
        };
        if seen.capability.generation != epoch
            || seen.method != CALL
            || !self.dispatched_calls.contains(&ticket)
        {
            return false;
        }
        let live = self.books.outstanding.contains(&ticket);
        #[cfg(test)]
        let live = live || self.seed == Some(crate::calls_tests::Seed::AppliesLate);
        if !live {
            if self.books.retired.contains(&ticket) {
                // This is the carrier's completed execution. Keep its outcome for a
                // rewind of that release. A retired answer has no delivery journal entry.
                self.saved_calls.entry(ticket).or_insert(reply);
            }
            return false;
        }
        if let Some(pending) = &mut self.deferred {
            pending.push((seen.capability.clone(), reply));
            return false;
        }
        self.land(ticket, capability.clone(), reply);
        true
    }
    /// Deliver what the partition's writer answered, and journal the turns it caused.
    pub fn collected(&mut self) {
        self.engine.collected();
        self.absorb(None);
    }
    /// Every call released, by ticket, with how it settled, read from the journal.
    fn calls(&self) -> Vec<api::Called> {
        if !self.books.held.keys().any(|t| self.books.is_call(t)) {
            return vec![];
        }
        let turns = self.engine.turns(0);
        let calls = self
            .books
            .held
            .iter()
            .filter(|(t, _)| self.books.is_call(t));
        let called = calls.map(|(t, (_, seen))| {
            let delivered = self.journal.iter().enumerate().find_map(|(i, e)| match e {
                Entry::Deliver(d, Some(reply)) if d == t => Some((turns.get(i), reply)),
                _ => None,
            });
            let refused = |turn: &exact_engine_api::Turn| {
                let detail = self.engine.detail(turn.index).and_then(|d| d.refusal);
                format!("refused: {}", detail.unwrap_or(turn.verdict.fix().into()))
            };
            let settled = match delivered {
                _ if self.books.outstanding.contains(t) => "outstanding".into(),
                None => "cancelled".into(),
                Some((Some(turn), _)) if turn.verdict != Verdict::Accepted => refused(turn),
                Some((_, Reply::Called(Err(CallFailure { message, .. })))) => {
                    format!("failed: {message}")
                }
                Some(_) => "answered".into(),
            };
            api::Called {
                ticket: *t,
                target: seen.target.clone(),
                source: seen.url.clone(),
                args: exact_engine_carrier::args_json(&seen.body),
                settled,
            }
        });
        #[cfg(test)]
        if self.seed == Some(crate::calls_tests::Seed::SharesTicket) {
            let mut one = BTreeMap::new();
            for c in called {
                one.entry((c.source.clone(), c.args.clone())).or_insert(c);
            }
            return one.into_values().collect();
        }
        called.collect()
    }
    /// Replace the engine with a fresh one replayed to checkpoint `id`.
    fn reopen(&mut self, id: &str) -> Result<Answer, Refused> {
        let (n, cursor, selected) = self.located(id)?;
        let result = self.restored(n, cursor, Some(id))?;
        self.selection.truncate(selected);
        Ok(result)
    }
    /// [`State::rebuild`] from the app's files as they stood at turn `n` and between-turn
    /// call `cursor`: the design as opened, which the replay's token edits write again, and
    /// the source as opened with the typed edits before `cursor` applied, which the replay
    /// skips. Each file is written back as it was when the replay is refused.
    fn restored(
        &mut self,
        n: usize,
        cursor: usize,
        restore: Option<&str>,
    ) -> Result<Answer, Refused> {
        let not = |message: String| Refused::new(Code::NotReproduced, message);
        let outside = "the session's edits changed its app, and a session outside the app's `.exact` directory keeps no copy of it";
        let source = self.app.as_ref().map(|app| app.join("app.contract"));
        let kinds = [
            (
                false,
                self.design.clone(),
                self.kept
                    .clone()
                    .map(|(opened, written)| TrackedFile::UnchangedOutside { opened, written }),
            ),
            (true, source, self.source.clone()),
        ];
        // Each file an edit wrote: as opened, as last written, and as the replay starts.
        let mut files = vec![];
        for (typed, path, kept) in kinds {
            let edits = |op: &Op| {
                matches!(
                    op,
                    Op::Sync(_)
                        | Op::SetStyle { .. }
                        | Op::Studio {
                            op: exact_studio::api::Op::Edit { .. },
                            ..
                        }
                )
            };
            let kind = |op: &Op| typed == matches!(op, Op::SetStyle { .. });
            if !self
                .between
                .iter()
                .filter_map(|(_, record)| record.call())
                .any(|op| edits(op) && kind(op))
            {
                continue;
            }
            let Some(path) = path else {
                return Err(not(outside.into()));
            };
            let (opened, written) = match kept {
                None => return Err(not(outside.into())),
                Some(TrackedFile::ExternallyChanged) => {
                    let since = "changed outside the session since its last edit";
                    return Err(not(format!("{} {since}", path.display())));
                }
                Some(TrackedFile::UnchangedOutside { opened, written }) => (opened, written),
            };
            if std::fs::read(&path).ok().as_ref() != Some(&written) {
                let since = "changed outside the session since its last edit";
                return Err(not(format!("{} {since}", path.display())));
            }
            let at = if typed {
                self.source_at(&opened, cursor).map_err(not)?
            } else {
                opened.clone()
            };
            files.push((typed, path, opened, written, at));
        }
        let write =
            |path: &Path, bytes: &[u8]| std::fs::write(path, bytes).map_err(|e| not(e.to_string()));
        for (_, path, _, _, at) in &files {
            write(path, at)?;
        }
        let rebuilt = self.rebuild(n, cursor, restore, None);
        for (typed, path, opened, written, _) in files {
            if rebuilt.is_err() {
                write(&path, &written)?;
                continue;
            }
            let now = std::fs::read(&path).unwrap_or_default();
            if typed {
                self.source = Some(TrackedFile::UnchangedOutside {
                    opened,
                    written: now,
                });
            } else {
                self.kept = Some((opened, now));
            }
        }
        rebuilt
    }
    pub(super) fn check_saved_design(&self) -> Result<(), String> {
        if let Some((path, (_, written))) = self.design.as_ref().zip(self.kept.as_ref()) {
            if std::fs::read(path).ok().as_ref() != Some(written) {
                return Err(format!(
                    "{} changed outside the session; reopen it before editing",
                    path.display()
                ));
            }
        }
        Ok(())
    }

    /// The journal's turns and between-turn calls checkpoint `id` names, if it is on it.
    fn located(&self, id: &str) -> Result<(usize, usize, usize), Refused> {
        self.located_selection(id).ok_or_else(|| {
            let message = format!("no checkpoint {id} on this session's journal");
            Refused::new(Code::UnknownCheckpoint, message)
        })
    }

    fn located_selection(&self, id: &str) -> Option<(usize, usize, usize)> {
        let (count, _) = api::parse_checkpoint(id)?;
        // Only board operations and selections add to the moved turn count.
        // Refusals can share that count, so keep every matching prefix.
        let extra = self.boards(self.between.len()) + self.selection.len() as u64;
        let first = self
            .digests
            .partition_point(|&(moved, _)| moved < count.saturating_sub(extra));
        let end = self.digests.partition_point(|&(moved, _)| moved <= count);
        (first..end).find_map(|n| {
            // Presentation resets preserve the checkpoint id. Include the latest
            // matching reset so replay can reproduce turns before the next take.
            let last = self.between.partition_point(|(at, _)| *at <= n);
            (0..=last).rev().find_map(|cursor| {
                let base = self.checkpoint_parts(n, cursor);
                let selected = usize::try_from(count.checked_sub(base.0)?).ok()?;
                (self.selection.includes((n, cursor), selected)
                    && self.selection.checkpoint(base, selected) == id)
                    .then_some((n, cursor, selected))
            })
        })
    }
    /// Replay to turn `n` and between-turn call `cursor`, from the app the engine's maker
    /// reads, and take the result if it reproduces the journal.
    fn rebuild(
        &mut self,
        n: usize,
        cursor: usize,
        restore: Option<&str>,
        commit: Option<(crate::edit::Staged, bool)>,
    ) -> Result<Answer, Refused> {
        self.rebuild_with_session(n, cursor, restore, commit, None)
    }

    pub(super) fn rebuild_with_session(
        &mut self,
        n: usize,
        cursor: usize,
        restore: Option<&str>,
        commit: Option<(crate::edit::Staged, bool)>,
        compile_session: Option<&mut contract::CompileSession>,
    ) -> Result<Answer, Refused> {
        let not = |message: String| Refused::new(Code::NotReproduced, message);
        let replay_design = commit
            .as_ref()
            .is_none_or(|(_, replay_design)| *replay_design);
        let was = self.engine.turns(0);
        let (mut fresh, mut books, mut seen, mounts) = self
            .replay(n, cursor, replay_design, &was, compile_session)
            .map_err(not)?;
        let now = fresh.turns(0);
        let (prefix, suffix) = was.split_at(n.min(was.len()));
        let changed = "; the app or the engine changed since";
        if let Some(i) = (0..n.max(now.len())).find(|&i| prefix.get(i) != now.get(i)) {
            let (now, was) = (now.get(i), prefix.get(i));
            return Err(not(format!(
                "turn {i} replays as {now:?}, not {was:?}{changed}"
            )));
        }
        for (t, (_, seen)) in &mut books.held {
            let old = self.books.held.get(t);
            if let Some((_, released)) = old {
                seen.capability.generation = released.capability.generation;
                if seen == released {
                    continue;
                }
            }
            return Err(not(format!(
                "request {t} replays as {seen:?}, not {:?}{changed}",
                old.map(|h| &h.1)
            )));
        }
        let url = prefix.last().map_or(String::new(), |t| t.url.clone());
        if fresh.url() != url {
            return Err(not(format!(
                "the replay ends at {}, not {url}{changed}",
                fresh.url()
            )));
        }
        let board = commit
            .is_none()
            .then(|| self.replay_board(cursor))
            .transpose()?;
        if let Some((staged, _)) = commit {
            self.check_saved_design().map_err(not)?;
            staged
                .commit()
                .map_err(|error| Refused::new(Code::Malformed, error))?;
        }
        if let Some(checkpoint) = restore {
            for release in self.abandoned_requests(&books, n, suffix, checkpoint) {
                self.abandoned.insert(release);
            }
            #[cfg(test)]
            if self.generation_seed == Some(tests::GenerationSeed::KeepStamp) {
                self.restore_generation = self
                    .books
                    .held
                    .values()
                    .next()
                    .map(|(_, work)| work.capability.generation);
            }
        }
        self.legacy_reoffered
            .retain(|ticket| books.held.contains_key(ticket));
        self.legacy_offers.clear();
        self.saved_calls
            .retain(|ticket, _| books.held.contains_key(ticket));
        for entry in &self.journal[n..] {
            if let Entry::Deliver(ticket, Some(reply)) = entry {
                if books.outstanding.contains(ticket) && books.is_call(ticket) {
                    self.saved_calls.insert(*ticket, reply.clone());
                }
            }
        }
        self.dispatched_calls
            .retain(|ticket| books.held.contains_key(ticket));
        self.asked = books
            .outstanding
            .iter()
            .filter(|ticket| {
                books.is_call(ticket)
                    && (!self.dispatched_calls.contains(ticket)
                        || self.saved_calls.contains_key(ticket))
            })
            .copied()
            .collect();
        if let Some(board) = board {
            self.board = board;
        }
        let reset = fresh.finish_journal_replay();
        if reset {
            seen = Revisions::default();
        }
        (self.engine, self.books) = (fresh, books);
        self.state_schema = None;
        // Mounts are cited by the rebuilt plan's sites and uses, which a source change renumbers.
        self.mounts = mounts;
        self.shown = self.scene();
        self.journal.truncate(n);
        self.between.truncate(cursor);
        if reset {
            self.between.push((n, Between::ResetPresentation));
        }
        self.source_shifts.retain(|(at, _)| *at <= cursor);
        self.authored = self.app.as_deref().map(crate::authored::Sources::read);
        self.digests.truncate(n + 1);
        self.revisions.truncate(n);
        self.seen = seen;
        (self.work, self.cancelled) = (self.books.outstanding(), vec![]);
        #[cfg(test)]
        if self.seed == Some(crate::calls_tests::Seed::ReopenAsks) {
            let calls = self.books.held.keys().filter(|t| self.books.is_call(t));
            self.asked = calls.copied().collect();
        }
        Ok(Answer::Url(self.engine.url()))
    }
    fn replay(
        &self,
        n: usize,
        cursor: usize,
        replay_design: bool,
        original_turns: &[Turn],
        mut compile_session: Option<&mut contract::CompileSession>,
    ) -> Result<(E, Books<E::Capability>, Revisions, Vec<Mounts>), String> {
        #[cfg(test)]
        let cursor = if self.ignore_cursor {
            self.between.len()
        } else {
            cursor
        };
        #[cfg(test)]
        if let Some(hook) = &self.before_replay {
            hook();
        }
        let made = match (compile_session.as_deref_mut(), self.app.as_deref()) {
            (Some(session), Some(app)) => self.engine.from_session(session, app),
            _ => None,
        };
        let (mut engine, mut books, mut seen) = (
            match made {
                Some(res) => res?,
                None => (self.make)()?,
            },
            Books::new(),
            Revisions::default(),
        );
        if let Some(generation) = self.engine.scene_generation() {
            engine.restore_scene_generation(generation);
        }
        let (mut taken, mut applied) = (None::<exact_engine_api::Acknowledgement>, None);
        let (mut mounts, mut shown) = (Vec::with_capacity(n), BTreeSet::new());
        for i in 0..=n {
            for (_, record) in self.between[..cursor].iter().filter(|(at, _)| *at == i) {
                let Some(op) = record.call() else {
                    if engine.finish_journal_replay() {
                        (taken, applied) = (None, None);
                        seen = Revisions::default();
                    }
                    continue;
                };
                match op {
                    Op::TakeRevision => {
                        if let Some(revision) = engine.take_revision()? {
                            let h = revision.header;
                            seen.engine = h.revision;
                            taken = Some(exact_engine_api::Acknowledgement::new(
                                h.session,
                                h.revision,
                                h.generation,
                            ));
                        }
                    }
                    Op::TestPreference { name, value } => {
                        let verdict = engine.test_preference(name, value);
                        if !matches!(verdict, Verdict::Accepted | Verdict::Idle) {
                            return Err(format!(
                                "preference {name} before turn {i} replays as {verdict:?}"
                            ));
                        }
                    }
                    Op::Resize(_) | Op::TestViewport(..) => {
                        let Between::Resize(_, arrival) = record else {
                            unreachable!("a viewport record")
                        };
                        let (verdict, _) = between::resize(&mut engine, op, *arrival);
                        if verdict != Verdict::Accepted {
                            return Err(format!("resize before turn {i} replays as {verdict:?}"));
                        }
                    }
                    Op::Refuse(recorded) => {
                        if let Some(stamp) =
                            taken.filter(|stamp| stamp.revision == recorded.revision)
                        {
                            if engine.refuse(stamp) == Verdict::Accepted {
                                taken = None;
                            }
                        }
                    }
                    Op::Acknowledge(recorded) => {
                        if let Some(stamp) = taken
                            .into_iter()
                            .chain(applied)
                            .find(|stamp| stamp.revision == recorded.revision)
                        {
                            if engine.acknowledge(stamp) == Verdict::Accepted {
                                seen.presented = stamp.revision;
                                applied = Some(stamp);
                                if taken == Some(stamp) {
                                    taken = None;
                                }
                            }
                        }
                    }
                    Op::Sync(edit) if replay_design => {
                        if let (
                            exact_engine_api::Question::SetToken { name, value },
                            Some(session),
                        ) = (edit, compile_session.as_deref_mut())
                        {
                            if let Some(res) = engine.replay_design_token(session, name, value) {
                                res.map_err(|v| format!("an edit replays as {v:?}"))?;
                                books.take(&mut engine, None);
                                continue;
                            }
                        }
                        engine
                            .sync(edit.clone())
                            .map_err(|v| format!("an edit replays as {v:?}"))?;
                    }
                    // An edit candidate already includes the accepted source and design.
                    Op::Sync(_) | Op::SetStyle { .. } | Op::Studio { .. } => {}
                    _ => unreachable!("only host operations and edits are recorded"),
                }
                books.take(&mut engine, None);
            }
            if i == n {
                break;
            }
            match &self.journal[i] {
                Entry::Open(url) => {
                    let _ = engine.open(url);
                }
                Entry::Event(event, arrival) => {
                    let admitted_observation = matches!(event, Event::Observed { .. })
                        && original_turns.get(i).is_some_and(|turn| {
                            // These outcomes reached the live publisher's generation check.
                            matches!(
                                turn.verdict,
                                Verdict::Accepted | Verdict::CommitRefused | Verdict::Dropped
                            )
                        });
                    engine.replay_event(event.clone(), *arrival, admitted_observation);
                }
                Entry::Clock(firing) => {
                    let verdict = engine.replay_clock_step(firing);
                    if !matches!(verdict, Verdict::Accepted | Verdict::CommitRefused) {
                        return Err(format!("clock step in turn {i} replays as {verdict:?}"));
                    }
                }
                #[cfg(test)]
                Entry::Deliver(_, Some(Reply::Called(_)))
                    if self.seed == Some(crate::calls_tests::Seed::ReopenAsks) => {}
                Entry::Deliver(ticket, Some(reply)) => {
                    let held = books.held.get(ticket).map(|h| &h.0);
                    let capability = held.ok_or(format!("turn {i} answers work never released"))?;
                    let arrival = original_turns.get(i).and_then(|turn| turn.arrival);
                    engine.replay_delivery(capability, reply.clone(), arrival);
                    books.outstanding.remove(ticket);
                }
                Entry::Deliver(_, None) | Entry::Edit => {
                    return Err(format!("turn {i}'s input was not recorded"));
                }
            }
            books.take(&mut engine, None);
            mounts.push(match self.mounts.get(i) {
                Some((.., true)) => {
                    let before = std::mem::replace(&mut shown, Self::scene_of(&engine));
                    delta(&before, &shown)
                }
                _ => Mounts::default(),
            });
        }
        Ok((engine, books, seen, mounts))
    }
    pub(super) fn check_state_schema(
        &mut self,
        read: &exact_session_host::StateRead,
    ) -> Result<(), String> {
        if self.state_schema.is_none() {
            self.state_schema = Some(self.engine.state_schema()?);
        }
        read.check_schema(
            self.state_schema
                .as_deref()
                .expect("the running schema was just read"),
        )
    }

    fn read_state(&mut self, read: &exact_session_host::StateRead) -> Result<Vec<String>, String> {
        self.check_state_schema(read)?;
        self.engine.state(&read.paths)
    }

    /// Whether a wait's condition holds: what satisfied it, or the last value seen.
    pub fn holds(&mut self, until: &Until) -> Result<String, String> {
        let seen = match until {
            Until::TestData if self.waiting_for_calls() => {
                return Err("app calls outstanding".into())
            }
            Until::TestData => return Ok("app calls settled".into()),
            Until::TestState { path, expected } => return self.test_state_holds(path, expected),
            Until::State { read, .. } => {
                return crate::condition::evaluate(until, self.read_state(read));
            }
            Until::Presented(wanted) => {
                if self.seen.presented == self.seen.engine {
                    while let Some(revision) = self
                        .engine
                        .take_revision()
                        .map_err(|e| format!("presentation: {e}"))?
                    {
                        let h = revision.header;
                        let ack = exact_engine_api::Acknowledgement::new(
                            h.session,
                            h.revision,
                            h.generation,
                        );
                        self.seen.engine = h.revision;
                        let between = |op| Between::Call {
                            op,
                            edit: None,
                            source: None,
                        };
                        self.between
                            .push((self.journal.len(), between(Op::TakeRevision)));
                        if self.engine.acknowledge(ack) != Verdict::Accepted {
                            return Err("presentation acknowledgement refused".into());
                        }
                        self.seen.presented = h.revision;
                        self.between
                            .push((self.journal.len(), between(Op::Acknowledge(ack))));
                    }
                }
                return crate::condition::presented(
                    self.seen.engine,
                    self.seen.engine,
                    self.seen.presented,
                    wanted.unwrap_or(self.seen.engine),
                    true,
                );
            }
            Until::Settled(ticket) => {
                return match (
                    self.books.outstanding.contains(ticket),
                    self.books.held.contains_key(ticket),
                ) {
                    (false, true) => Ok(format!("request {ticket} settled")),
                    (true, _) => Err(format!("request {ticket} outstanding")),
                    (false, false) => Err(format!("no request {ticket} was released")),
                };
            }
            Until::Shows { test_id, .. } => {
                let find = Question::Find {
                    test_id: test_id.clone(),
                };
                match self.engine.sync(find) {
                    Ok(Answered::Node(Some(node))) => self.engine.sync(Question::Text { node }),
                    Ok(_) => Err(Verdict::AppRefused),
                    Err(verdict) => Err(verdict),
                }
            }
        };
        // A question drains posted input, so it may have run turns.
        self.absorb(None);
        let Until::Shows { test_id, text } = until else {
            unreachable!()
        };
        match seen {
            Ok(Answered::Texts(texts)) if texts.contains(text) => Ok(format!("{texts:?}")),
            Ok(Answered::Texts(texts)) => Err(format!("{texts:?}")),
            _ => Err(format!("no node has test id {test_id}")),
        }
    }

    fn style_trace(
        &mut self,
        target: &str,
        property: &str,
    ) -> Result<exact_style_api::StyleTrace, String> {
        exact_style::style_property(property)?;
        let node = target
            .strip_prefix("node ")
            .unwrap_or(target)
            .parse::<u32>()
            .ok()
            .or_else(|| record::shown_node(&self.engine.scene(), target).map(|(node, _)| node))
            .ok_or_else(|| format!("no node has test id `{target}`"))?;
        self.engine.style_trace(node, property)
    }

    /// The value `property` resolves to on the first node with `test_id`, in the engine's
    /// resolved scene: none where no node has it.
    fn style(&mut self, test_id: &str, property: &str) -> Result<Answer, Refused> {
        let found = self.engine.sync(Question::Find {
            test_id: test_id.into(),
        });
        // A question drains posted input, so it may have run turns.
        self.absorb(None);
        let Ok(Answered::Node(Some(node))) = found else {
            return Ok(Answer::Style(Ok(None)));
        };
        if property == "row_gap" {
            // A length is read from the scene laid out at the viewport the engine stands at,
            // which nothing else lays out until a client takes a revision.
            let viewport = self.engine.read_engine().viewport_sample().viewport();
            self.engine.resize(viewport);
        }
        let refused = |e: String| Refused::new(Code::Malformed, format!("the scene: {e}"));
        let scene = self.engine.resolved().map_err(refused)?;
        let read = |s: exact_scene::Tables| crate::resolved(&s, node, property);
        Ok(Answer::Style(scene.map_or(Ok(None), read)))
    }
}

#[path = "record.rs"]
mod record;

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
