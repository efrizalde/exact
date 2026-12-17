//! Test-only selectors and the typed replies they deliver to the session.
use contract_syntax::{CallFailure as CallWord, FetchFailure as FetchWord, Step};
use exact_engine_api::{CallFailure, CallFailureKind, CapabilityInfo, FailureKind, Reply, Work};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
pub enum Failure {
    Fetch(FailureKind),
    Call(CallFailureKind),
}

impl Failure {
    pub fn reply(self, name: &str) -> Reply {
        match self {
            Self::Fetch(kind) => {
                let message = match kind {
                    FailureKind::Network => format!("fetch failed (driver fault): {name}"),
                    _ => format!("the verification world returned {kind:?} for {name}"),
                };
                Reply::Failed { kind, message }
            }
            Self::Call(kind) => Reply::Called(Err(CallFailure::new(
                kind,
                format!("{name}: the verification world returned {kind:?}"),
            ))),
        }
    }

    pub fn step(self, name: String) -> Step {
        let span = Default::default();
        match self {
            Self::Fetch(kind) => Step::FailFetch {
                prefix: name,
                kind: match kind {
                    FailureKind::Network => None,
                    FailureKind::Timeout => Some(FetchWord::Timeout),
                    FailureKind::Refused => Some(FetchWord::Refused),
                    FailureKind::Status => Some(FetchWord::Status),
                    FailureKind::Decode => Some(FetchWord::Decode),
                },
                times: Some(1),
                span,
            },
            Self::Call(kind) => Step::FailCall {
                source: name,
                kind: match kind {
                    CallFailureKind::UnknownSource => CallWord::UnknownSource,
                    CallFailureKind::BadArguments => CallWord::BadArguments,
                    CallFailureKind::Unavailable => CallWord::Unavailable,
                },
                times: 1,
                span,
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct Hit {
    pub work: Work<CapabilityInfo>,
    pub reply: Reply,
}

enum Injection {
    Failure(Failure),
    Response(Reply),
}

struct Armed {
    word: String,
    line: u32,
    injection: Injection,
    // None means every release; Some(0) means exhausted.
    left: Option<u32>,
    met: bool,
}

impl Armed {
    fn live(&self) -> bool {
        self.left != Some(0)
    }

    fn unmet(&self) -> Option<String> {
        (self.left.is_some() && !self.met)
            .then(|| format!("line {}: `{}` matched no release", self.line, self.word))
    }

    fn met(&mut self) {
        self.left = self.left.map(|n| n - 1);
        self.met = true;
    }
}

/// Byte edges select the longest live prefix. Only terminal nodes hold response rules.
#[derive(Default)]
struct Prefixes {
    edges: HashMap<(usize, u8), usize>,
    entries: Vec<Vec<(Option<String>, Armed)>>,
}

impl Prefixes {
    fn insert(&mut self, prefix: &str, method: Option<String>, rule: Armed) -> Option<Armed> {
        if self.entries.is_empty() {
            self.entries.push(Vec::new());
        }
        let mut node = 0;
        for byte in prefix.bytes() {
            node = *self.edges.entry((node, byte)).or_insert_with(|| {
                self.entries.push(Vec::new());
                self.entries.len() - 1
            });
        }
        let entries = &mut self.entries[node];
        if let Some((_, old)) = entries.iter_mut().find(|(m, _)| *m == method) {
            return Some(std::mem::replace(old, rule));
        }
        entries.push((method, rule));
        None
    }

    fn path<'a>(&'a self, text: &'a str) -> impl Iterator<Item = usize> + 'a {
        text.bytes().scan(0, |node, byte| {
            *node = *self.edges.get(&(*node, byte))?;
            Some(*node)
        })
    }

    fn take(&mut self, prefix: &str) -> Vec<(Option<String>, Armed)> {
        let node = prefix
            .bytes()
            .try_fold(0, |node, byte| self.edges.get(&(node, byte)).copied());
        node.and_then(|i| self.entries.get_mut(i))
            .map(std::mem::take)
            .unwrap_or_default()
    }

    fn lookup(&mut self, url: &str, method: &str) -> Option<&mut Armed> {
        let (node, index) = self
            .path(url)
            .filter_map(|node| {
                self.entries[node]
                    .iter()
                    .enumerate()
                    .filter(|(_, (m, r))| r.live() && m.as_deref().is_none_or(|m| m == method))
                    .max_by_key(|(_, (m, _))| m.is_some())
                    .map(|(index, _)| (node, index))
            })
            .last()?;
        Some(&mut self.entries[node][index].1)
    }
}

#[derive(Clone, Default)]
pub(crate) struct Faults(Arc<Mutex<Table>>);

#[derive(Default)]
pub(crate) struct Table {
    fetch: Prefixes,
    calls: HashMap<String, Armed>,
    pub hits: Vec<Hit>,
    pub watch_failures: bool,
    pub carrier_asks: usize,
    pub errors: Vec<String>,
    #[cfg(test)]
    counts: tests::Counts,
}

impl Faults {
    pub fn lock(&self) -> std::sync::MutexGuard<'_, Table> {
        self.0.lock().expect("test driver fault table")
    }
}

impl Table {
    pub fn arm(&mut self, step: &Step) -> bool {
        let armed = |kind, left| Armed {
            word: step.failure_line().expect("a failure step"),
            line: step.span().line,
            injection: Injection::Failure(kind),
            left,
            met: false,
        };
        match step {
            Step::AnswerFetch {
                prefix,
                method,
                status,
                headers,
                body,
                ..
            } => {
                let rule = Armed {
                    word: format!("answer fetch {prefix:?}"),
                    line: step.span().line,
                    injection: Injection::Response(Reply::Response {
                        status: *status,
                        headers: headers.clone(),
                        body: body.as_bytes().to_vec(),
                    }),
                    left: None,
                    met: false,
                };
                let prior = self.fetch.insert(prefix, method.clone(), rule);
                self.errors.extend(prior.and_then(|r| r.unmet()));
            }
            Step::FailFetch {
                prefix,
                kind,
                times,
                ..
            } => {
                let kind = match kind {
                    None => FailureKind::Network,
                    Some(FetchWord::Timeout) => FailureKind::Timeout,
                    Some(FetchWord::Refused) => FailureKind::Refused,
                    Some(FetchWord::Status) => FailureKind::Status,
                    Some(FetchWord::Decode) => FailureKind::Decode,
                };
                let prior = self
                    .fetch
                    .insert(prefix, None, armed(Failure::Fetch(kind), *times));
                self.errors.extend(prior.and_then(|prior| prior.unmet()));
            }
            Step::FailCall {
                source,
                kind,
                times,
                ..
            } => {
                let kind = match kind {
                    CallWord::UnknownSource => CallFailureKind::UnknownSource,
                    CallWord::BadArguments => CallFailureKind::BadArguments,
                    CallWord::Unavailable => CallFailureKind::Unavailable,
                };
                let prior = self
                    .calls
                    .insert(source.clone(), armed(Failure::Call(kind), Some(*times)));
                self.errors.extend(prior.and_then(|prior| prior.unmet()));
            }
            Step::PassFetch { prefix, .. } => {
                self.errors.extend(
                    self.fetch
                        .take(prefix)
                        .into_iter()
                        .filter_map(|(_, r)| r.unmet()),
                );
                return true;
            }
            _ => return false,
        }
        #[cfg(test)]
        self.counts.arm();
        true
    }

    /// Deliver once through the supplied door. A refusal at admission leaves the fault armed.
    pub fn deliver(
        &mut self,
        name: &str,
        method: Option<&str>,
        door: impl FnOnce(Reply) -> Result<Work<CapabilityInfo>, String>,
    ) -> bool {
        #[cfg(test)]
        if self.counts.seed {
            let _ = self.lookup(name, method);
        }
        let selected = self.lookup(name, method);
        let Some(armed) = selected else { return false };
        let reply = match &armed.injection {
            Injection::Failure(kind) => kind.reply(name),
            Injection::Response(reply) => reply.clone(),
        };
        match door(reply.clone()) {
            Ok(work) => {
                armed.met();
                self.hits.push(Hit { work, reply });
            }
            Err(why) => {
                let refusal = format!("{}: {why}", armed.word);
                self.errors.push(refusal);
            }
        }
        true
    }

    fn lookup(&mut self, name: &str, method: Option<&str>) -> Option<&mut Armed> {
        #[cfg(test)]
        self.counts.lookup();
        match method {
            Some(method) => self.fetch.lookup(name, method),
            None => self.calls.get_mut(name).filter(|a| a.live()),
        }
    }

    pub fn unmet(&self) -> Vec<String> {
        let mut out: Vec<_> = self
            .fetch
            .entries
            .iter()
            .flatten()
            .map(|(_, rule)| rule)
            .chain(self.calls.values())
            .filter_map(Armed::unmet)
            .collect();
        out.sort();
        out
    }
}

#[cfg(test)]
#[path = "test_faults_tests.rs"]
mod tests;
