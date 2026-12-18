//! The record's reader (LLP 1172.025 A3): each turn the journal holds, with what the
//! engine's provenance adds, as `record` prints it; and `why`, answered from those
//! records and the session's restore history. Neither runs a turn nor moves a checkpoint.
use super::{Abandoned, Books, Entry, State};
use crate::api::Op;
use crate::api::{Absent, Excluded, Noded};
use crate::api::{Cited, Commit, Handler, How, Input, Issued, Range, Recorded};
use crate::api::{Refused, Requested, Settled, Stated, Why, Written};
use crate::state::MountKey;
use crate::{Provenance, Resolved};
use exact_core_engine::{Declaration, Detail};
use exact_engine_api::{Cause, Event, Mounted, Question, Reply, Turn, Verdict};
use std::collections::{HashMap, HashSet};

/// What `why` answers today, for a refusal to name.
const ANSWERS: &str = "`why` answers a request ticket (`<n>`, or `<session>/<n>`), a state path, or a node by test id or `node <n>`";

impl<E: crate::Carries + Resolved + Provenance> State<E> {
    /// The record of the turns `range` names, each edit between turns as an entry of its own.
    pub(super) fn record(&self, range: &Range) -> Result<Vec<Recorded>, Refused> {
        let (n, cursor) = match range {
            Range::Last => (self.journal.len(), self.between.len()),
            Range::Since(None) => (0, 0),
            Range::At(id) | Range::Since(Some(id)) => self.located(id).map(|(n, k, _)| (n, k))?,
        };
        // An edit just after the boundary takes its URL from the preceding turn.
        let start = n.saturating_sub(1);
        let turns = self.engine.turns(start as u64);
        let first = self.between.partition_point(|(at, _)| *at < n);
        let edit = |k: usize| {
            let (at, entry) = &self.between[k];
            let prior = at.checked_sub(start + 1).and_then(|i| turns.get(i));
            self.edited(*at, k, entry.call()?, prior)
        };
        if !matches!(range, Range::Since(_)) {
            // Only an edit ending at the named cursor can supersede its turn.
            let from = if *range == Range::Last {
                first
            } else {
                first.max(cursor.saturating_sub(1))
            };
            let last = (from..cursor).rev().find_map(edit).or_else(|| {
                let i = n.checked_sub(1)?;
                Some(self.recorded(i, turns.first()?, first))
            });
            return Ok(last.into_iter().collect());
        }

        // Between-turn calls are already in journal order.
        let mut records = Vec::with_capacity(self.journal.len() - n);
        let mut k = cursor.max(first);
        for i in n..=self.journal.len() {
            while self.between.get(k).is_some_and(|(at, _)| *at == i) {
                records.extend(edit(k));
                k += 1;
            }
            if let Some(turn) = turns.get(i - start) {
                records.push(self.recorded(i, turn, k));
            }
        }
        Ok(records)
    }

    /// An edit between turns `n - 1` and `n`, the `k`th between-turn call, as the record
    /// shows it; none for a presentation call.
    fn edited(&self, n: usize, k: usize, op: &Op, prior: Option<&Turn>) -> Option<Recorded> {
        let input = match op {
            Op::Studio { op, .. } => Input::Studio(op.clone()),
            Op::Sync(Question::SetToken { name, .. }) => Input::Edit {
                token: name.clone(),
            },
            Op::SetStyle {
                test_id,
                property,
                value,
            } => Input::Style {
                target: test_id.clone(),
                property: property.clone(),
                value: value.clone(),
            },
            _ => return None,
        };
        Some(Recorded {
            turn: n as u64,
            checkpoint: self.checkpoint_at(n, k + 1),
            input,
            arrival: None,
            handler: Handler::Absent,
            writes: vec![],
            issued: vec![],
            cancelled: vec![],
            completed: None,
            commit: Commit::Accepted,
            url: prior.map(|t| t.url.clone()).unwrap_or_default(),
            revisions: prior
                .and_then(|t| self.revisions.get(t.index as usize))
                .copied()
                .unwrap_or_default(),
            mounted: vec![],
            unmounted: vec![],
        })
    }

    fn recorded(&self, i: usize, turn: &Turn, cursor: usize) -> Recorded {
        let detail = self.engine.detail(turn.index).unwrap_or_default();
        let (input, handler) = self.input(i, &turn.cause, &detail);
        let write = |(k, w): (usize, &exact_engine_api::Write)| Written {
            path: w.slot.clone(),
            old: detail.old.get(k).cloned().flatten(),
            new: w.value.clone(),
            at: w.source.and_then(|s| self.engine.place(s)),
        };
        let issued = |t: &u64| {
            let (_, seen) = self.books.held.get(t)?;
            Some(Issued {
                ticket: *t,
                method: seen.method.clone(),
                url: seen.url.clone(),
                target: seen.target.clone(),
            })
        };
        let commit = match turn.verdict {
            Verdict::Accepted => Commit::Accepted,
            Verdict::ReplyRefused => Commit::ReplyRefused {
                cause: detail
                    .refusal
                    .clone()
                    .unwrap_or_else(|| Verdict::ReplyRefused.fix().into()),
            },
            v @ (Verdict::CommitRefused | Verdict::AppRefused) => Commit::Refused {
                cause: detail.refusal.clone().unwrap_or(v.fix().into()),
            },
            v => Commit::Door {
                verdict: format!("{v:?}"),
            },
        };
        let completed = match (&turn.cause, &commit) {
            (_, Commit::Door { .. }) => None,
            (Cause::Deliver(t), _) => Some(*t),
            _ => None,
        };
        Recorded {
            turn: turn.index,
            checkpoint: self.checkpoint_at(i + 1, cursor),
            input,
            arrival: turn.arrival,
            handler,
            writes: turn.writes.iter().enumerate().map(write).collect(),
            issued: turn.released.iter().filter_map(issued).collect(),
            cancelled: turn.cancelled.clone(),
            completed,
            commit,
            url: turn.url.clone(),
            revisions: self.revisions.get(i).copied().unwrap_or_default(),
            mounted: self.mounts.get(i).map_or_else(Vec::new, |m| {
                m.0.iter().cloned().map(MountKey::record).collect()
            }),
            unmounted: self.mounts.get(i).map_or_else(Vec::new, |m| {
                m.1.iter().cloned().map(MountKey::record).collect()
            }),
        }
    }

    /// A turn's input, and what ran it.
    #[allow(unexpected_cfgs)]
    fn input(&self, i: usize, cause: &Cause, detail: &Detail) -> (Input, Handler) {
        let other = |kind: &str| (Input::Other { kind: kind.into() }, Handler::Absent);
        let clock = |ms: Option<f64>| {
            let by_ms = ms.map(|n| n.to_string());
            (Input::Clock { by_ms }, Handler::Absent)
        };
        let label = |node: u32| {
            detail
                .target
                .clone()
                .unwrap_or_else(|| format!("node {node}"))
        };
        let action = || {
            detail.handler.clone().map_or(Handler::Absent, |name| {
                let at = self.engine.declared(Declaration::Action, &name);
                Handler::Action { name, at }
            })
        };
        let (target, text) = match cause {
            Cause::Open(url) => return (Input::Open { url: url.clone() }, Handler::Router),
            Cause::Event(Event::Back | Event::DismissModal { .. }) => {
                return (Input::Back, Handler::Router)
            }
            Cause::Event(Event::Scroll { node, position, .. }) => {
                return (
                    Input::Scroll {
                        target: label(*node),
                        offset: position.map(|p| p.offset.to_string()),
                    },
                    action(),
                )
            }
            Cause::Event(Event::Clock { by_ms }) => return clock(*by_ms),
            Cause::ClockFired(firing) => return clock(firing.step.map(|step| step.by_ms)),
            Cause::Event(Event::KeyboardHeight { points }) => {
                let points = points.map(|height| height.to_string());
                return (Input::KeyboardHeight { points }, action());
            }
            Cause::Event(Event::ContextMenu { node }) => {
                let target = label(*node);
                return (Input::ContextMenu { target }, action());
            }
            Cause::Event(Event::Press { node }) => (*node, None),
            Cause::Event(Event::Text { node, text }) => (*node, Some(text.clone())),
            Cause::Event(Event::Field { .. }) => return other("field"),
            Cause::Event(Event::Shown { .. }) => return other("shown"),
            Cause::Event(Event::Observed { .. }) => return other("observed"),
            #[cfg(exact_native)]
            Cause::Event(Event::Native { .. }) => return other("native"),
            #[cfg(exact_native)]
            Cause::Event(Event::Submit { .. }) => return other("submit"),
            Cause::Edit(token) => {
                return (
                    Input::Edit {
                        token: token.clone(),
                    },
                    Handler::Absent,
                )
            }
            Cause::Deliver(ticket) => {
                let reply = match self.journal.get(i) {
                    Some(Entry::Deliver(_, Some(Reply::Response { status, .. }))) => {
                        format!("response {status}")
                    }
                    Some(Entry::Deliver(_, Some(Reply::Failed { kind, message }))) => {
                        format!("failed {kind:?} {message:?}")
                    }
                    Some(Entry::Deliver(_, Some(Reply::Called(Ok(_))))) => "called".into(),
                    Some(Entry::Deliver(_, Some(Reply::Called(Err(f))))) => {
                        format!("failed {:?} {:?}", f.kind, f.message)
                    }
                    _ => "reply absent".into(),
                };
                let handler = self
                    .books
                    .held
                    .get(ticket)
                    .map_or(Handler::Absent, |(_, seen)| {
                        let at = self.declared_target(&seen.target);
                        Handler::Lands {
                            target: seen.target.clone(),
                            at,
                        }
                    });
                return (
                    Input::Deliver {
                        ticket: *ticket,
                        reply,
                    },
                    handler,
                );
            }
        };
        let target = label(target);
        let input = match text {
            Some(text) => Input::Type { target, text },
            None => Input::Press { target },
        };
        (input, action())
    }

    /// The declaration of the resource or mutation `target`.
    fn declared_target(&self, target: &str) -> Option<String> {
        let kinds = [Declaration::Resource, Declaration::Slot];
        kinds
            .into_iter()
            .find_map(|k| self.engine.declared(k, target))
    }

    /// Retain the provenance of releases removed from the journal by this restore.
    pub(super) fn abandoned_requests(
        &self,
        retained: &Books<E::Capability>,
        n: usize,
        suffix: &[Turn],
        checkpoint: &str,
    ) -> Vec<Abandoned> {
        let mut omitted: HashMap<_, _> = self
            .books
            .held
            .iter()
            .filter(|(ticket, _)| !retained.held.contains_key(ticket))
            .map(|(&ticket, (_, seen))| (ticket, (seen, None)))
            .collect();
        if omitted.is_empty() {
            return vec![];
        }
        for (i, turn) in suffix.iter().enumerate() {
            let i = n + i;
            for ticket in &turn.released {
                if let Some((_, origin @ None)) = omitted.get_mut(ticket) {
                    let detail = self.engine.detail(turn.index).unwrap_or_default();
                    let (input, handler) = self.input(i, &turn.cause, &detail);
                    let cursor = self.between.partition_point(|(at, _)| *at <= i);
                    let issued = Cited {
                        turn: turn.index,
                        checkpoint: self.checkpoint_at(i + 1, cursor),
                        input,
                    };
                    *origin = Some((issued, handler));
                }
            }
        }
        let restored = Cited {
            turn: n as u64,
            checkpoint: checkpoint.into(),
            input: Input::Other {
                kind: "restore".into(),
            },
        };
        omitted
            .into_iter()
            .map(|(ticket, (seen, origin))| {
                let (issued, handler) = origin.unwrap_or_else(|| {
                    let issued = Cited {
                        turn: self.turns(),
                        checkpoint: self.checkpoint(),
                        input: Input::Other {
                            kind: "release without a recorded turn".into(),
                        },
                    };
                    (issued, Handler::Absent)
                });
                let why = Requested {
                    ticket,
                    issued,
                    handler,
                    from: self.declared_target(&seen.target),
                    settled: Some(Settled {
                        how: How::Cancelled,
                        by: restored.clone(),
                        because: format!("abandoned generation {}", seen.capability.generation),
                    }),
                };
                Abandoned {
                    capability: seen.capability.clone(),
                    why,
                }
            })
            .collect()
    }

    /// `why <subject>`, from the whole record.
    pub(super) fn why(&mut self, subject: &str) -> Result<Why, String> {
        let ticket_ref = |s: &str| -> Option<(u64, Option<u64>)> {
            match s.split_once('@') {
                Some((ticket, generation)) => {
                    Some((ticket.parse().ok()?, Some(generation.parse().ok()?)))
                }
                None => Some((s.parse().ok()?, None)),
            }
        };
        let (session, reference) = match subject.split_once('/') {
            Some((session, reference)) => (Some(session), reference),
            None => (None, subject),
        };
        let requested = ticket_ref(reference);
        let qualified = requested.and_then(|(ticket, generation)| Some((ticket, generation?)));
        if let Some((ticket, generation)) = qualified {
            let scene = self.engine.scene();
            if let Some((node, shown)) = shown_node(&scene, subject) {
                let all = self.record(&Range::Since(None)).map_err(|r| r.message)?;
                let mut answer = self.node(&all, subject, node, shown);
                if session.is_none_or(|s| s == self.name) {
                    answer.abandoned_request = self.abandoned_reference(&scene, ticket, generation);
                }
                return Ok(Why::Node(answer));
            }
        }
        if let Some(session) = session.filter(|&s| requested.is_some() && s != self.name) {
            let mine = &self.name;
            let theirs =
                format!("request {reference} is session {session}'s, not this session's ({mine})");
            return Err(format!("{theirs}; ask `why` in that session's app"));
        }
        let ticket =
            requested.and_then(|(ticket, generation)| generation.is_none().then_some(ticket));
        let mut expired_fallback = None;
        let mut spill_unreadable = false;
        if let Some((ticket, generation)) = requested {
            match self.abandoned.lookup_why(ticket, generation) {
                crate::abandoned::AbandonedLookup::Found(why) => return Ok(Why::Request(*why)),
                crate::abandoned::AbandonedLookup::SpillUnreadable => {
                    spill_unreadable = true;
                }
                crate::abandoned::AbandonedLookup::Expired(expired) => {
                    expired_fallback = Some(expired);
                }
                crate::abandoned::AbandonedLookup::NotFound => {}
            }
        }
        let all = self.record(&Range::Since(None)).map_err(|r| r.message)?;
        // Qualified `<ticket>@<gen>` subjects address abandoned generations only
        // (`record()` holds only the current generation, where every issued ticket
        // is retained in `books.held`). Suppress a Bloom false-positive or spill
        // error if `books.held` proves `(t, gen)` is a current-generation request;
        // otherwise surface the spill error or expired provenance notice.
        if let Some((t, Some(gen))) = requested {
            let current_matches = self
                .books
                .held
                .get(&t)
                .is_some_and(|(_, seen)| seen.capability.generation == gen);
            if !current_matches {
                if spill_unreadable {
                    return Err(format!(
                        "abandoned provenance spill for request {reference} is unreadable"
                    ));
                }
                if let Some(expired) = expired_fallback {
                    return Ok(Why::ProvenanceExpired(expired));
                }
            }
        }
        let node = subject
            .strip_prefix("node ")
            .and_then(|n| n.parse::<u32>().ok());
        let path = self.engine.declared(Declaration::Slot, subject).is_some()
            || all
                .iter()
                .any(|t| t.writes.iter().any(|w| w.path == subject));
        match (ticket, node) {
            (Some(t), _) => match request(&all, t, |target| self.declared_target(target)) {
                Ok(found) => Ok(found),
                Err(_) if spill_unreadable && !self.books.held.contains_key(&t) => Err(format!(
                    "abandoned provenance spill for request {reference} is unreadable"
                )),
                Err(_) if expired_fallback.is_some() && !self.books.held.contains_key(&t) => {
                    Ok(Why::ProvenanceExpired(expired_fallback.unwrap()))
                }
                Err(err) => Err(err),
            },
            (None, Some(node)) => {
                let shown = self
                    .engine
                    .scene()
                    .into_iter()
                    .find(|m| m.node == Some(node));
                shown
                    .map(|shown| Why::Node(self.node(&all, subject, node, &shown)))
                    .ok_or_else(|| format!("no node {node} is in the scene now; {ANSWERS}"))
            }
            (None, None) if path => self.state(&all, subject),
            (None, None) => {
                let scene = qualified.is_none().then(|| self.engine.scene());
                match scene.as_deref().and_then(|s| shown_node(s, subject)) {
                    Some((node, shown)) => Ok(Why::Node(self.node(&all, subject, node, shown))),
                    None => match self.engine.excluded(subject) {
                        Some(excluded) => self.absent(&all, subject, excluded),
                        None => self.state(&all, subject),
                    },
                }
            }
        }
    }

    fn abandoned_reference(
        &self,
        scene: &[Mounted],
        ticket: u64,
        generation: u64,
    ) -> Option<String> {
        if self
            .books
            .held
            .get(&ticket)
            .is_some_and(|(_, seen)| seen.capability.generation == generation)
        {
            return None;
        }
        if !self.abandoned.has_reference(ticket, generation) {
            return None;
        }
        let mut reference = format!("{}/{ticket}@{generation}", self.name);
        if shown_node(scene, &reference).is_some() {
            let mounted: HashSet<_> = scene
                .iter()
                .filter_map(|m| m.node.and(m.test_id.as_deref()))
                .collect();
            // Leading zeroes name the same ticket and leave exact test ids addressable.
            while mounted.contains(reference.as_str()) {
                reference.insert(self.name.len() + 1, '0');
            }
        }
        Some(reference)
    }

    /// A node of the scene: its identity, declaration, and the last turn that mounted it.
    fn node(&mut self, all: &[Recorded], subject: &str, node: u32, shown: &Mounted) -> Noded {
        let key = MountKey::new(
            shown.site,
            shown.use_id,
            shown.keys.clone().unwrap_or_default(),
        );
        let at = self.mounts.iter().rposition(|(on, ..)| on.contains(&key));
        let turn = at.and_then(|i| all.iter().find(|r| r.turn == i as u64 && !is_edit(r)));
        Noded {
            subject: subject.into(),
            node: node.into(),
            declared: self.engine.located(0, shown.site),
            mount: key.record(),
            mounted: turn.map(Cited::of),
            handler: turn.map(|t| t.handler.clone()),
            abandoned_request: None,
        }
    }

    /// A test id the plan declares and the scene lacks: the region that keeps each of its
    /// declarations out, and why each state path that region reads is as it is.
    fn absent(
        &mut self,
        all: &[Recorded],
        subject: &str,
        excluded: Vec<exact_core_engine::Exclusion>,
    ) -> Result<Why, String> {
        let mut declarations = vec![];
        for e in excluded {
            let reads = e.reads.iter().filter_map(|p| match self.state(all, p) {
                Ok(Why::State(s)) => Some(s),
                _ => None,
            });
            let reads = reads.collect();
            declarations.push(Excluded {
                declared: self.engine.located(0, e.site),
                use_id: e.use_id,
                caller: e
                    .caller
                    .map(|(file, range)| exact_session_host::selection::Place {
                        file,
                        start: range.start,
                        end: range.end,
                    }),
                kind: Some(e.kind.into()),
                at: self.engine.located(2, e.region),
                now: Some(e.now.into()),
                reads,
            });
        }
        let subject = subject.into();
        Ok(Why::Absent(Absent {
            subject,
            declarations,
        }))
    }

    fn state(&self, all: &[Recorded], path: &str) -> Result<Why, String> {
        let declared = self.engine.declared(Declaration::Slot, path);
        let mut writes = (all.iter().rev()).flat_map(|t| {
            t.writes
                .iter()
                .filter(|w| w.path == path)
                .map(move |w| (t, w))
        });
        let last = writes.next();
        if last.is_none() && declared.is_none() {
            let neither = format!("`{path}` is no request, state path or test id of this session");
            return Err(format!("{neither}; {ANSWERS}"));
        }
        // A write with no value before it is the value at launch.
        let (written, launched) = match last {
            Some((by, w)) if w.old.is_none() => {
                (None, Some(format!("{} at turn {}", w.new, by.turn)))
            }
            Some((by, w)) => (Some((Cited::of(by), w.clone())), None),
            None => (None, None),
        };
        let earlier = writes
            .filter(|(_, w)| w.old.is_some())
            .map(|(t, _)| Cited::of(t));
        let earlier = earlier.filter(|_| written.is_some()).collect();
        let path = path.into();
        Ok(Why::State(Stated {
            path,
            written,
            launched,
            earlier,
            declared,
        }))
    }
}

/// The first matching node the scene can explain, in tree order.
pub(super) fn shown_node<'a>(scene: &'a [Mounted], test_id: &str) -> Option<(u32, &'a Mounted)> {
    scene
        .iter()
        .filter(|m| m.test_id.as_deref() == Some(test_id))
        .find_map(|m| Some((m.node?, m)))
}

fn is_edit(r: &Recorded) -> bool {
    matches!(
        r.input,
        Input::Edit { .. } | Input::Style { .. } | Input::Studio(_)
    )
}

/// How request `t` stands, read from the turns after the one that issued it.
fn request(
    all: &[Recorded],
    t: u64,
    declared: impl Fn(&str) -> Option<String>,
) -> Result<Why, String> {
    let issued = |r: &Recorded| {
        r.issued
            .iter()
            .find(|i| i.ticket == t)
            .map(|i| i.target.clone())
    };
    let Some((at, target)) = all
        .iter()
        .enumerate()
        .find_map(|(k, r)| Some((k, issued(r)?)))
    else {
        return Err(format!(
            "no request {t} was issued in this session's record; {ANSWERS}"
        ));
    };
    let mut settled = None;
    for (k, turn) in all.iter().enumerate().skip(at + 1) {
        let by = Cited::of(turn);
        if turn.cancelled.contains(&t) {
            let superseded = turn.issued.iter().find(|i| i.target == target);
            let because = match (&turn.commit, superseded) {
                (Commit::Refused { .. }, _) => "a refused turn".to_string(),
                (_, Some(next)) => format!("superseded by request {}", next.ticket),
                _ if all[k - 1].url != turn.url => {
                    format!("left the route {} for {}", all[k - 1].url, turn.url)
                }
                _ => "its owner went".to_string(),
            };
            settled = Some(Settled {
                how: How::Cancelled,
                by,
                because,
            });
            break;
        }
        if !matches!(turn.input, Input::Deliver { ticket, .. } if ticket == t) {
            continue;
        }
        let (how, because) = match &turn.commit {
            Commit::Door { verdict } => (How::RefusedAtDoor, verdict.clone()),
            commit => (How::Completed, commit.to_string()),
        };
        settled = Some(Settled { how, by, because });
        // A refusal at the door consumes nothing: a later delivery may still complete it.
        if how == How::Completed {
            break;
        }
    }
    let (issued, handler) = (Cited::of(&all[at]), all[at].handler.clone());
    let from = declared(&target);
    Ok(Why::Request(Requested {
        ticket: t,
        issued,
        handler,
        from,
        settled,
    }))
}
