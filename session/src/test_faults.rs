//! Test-only selectors and the typed replies they deliver to the session.
use contract_syntax::{CallFailure as CallWord, FetchFailure as FetchWord, Step};
use exact_engine_api::{CallFailure, CallFailureKind, CapabilityInfo, FailureKind, Reply, Work};
use std::collections::{BTreeMap, HashMap};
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

#[derive(Default)]
struct Filter {
    rule: Option<Armed>,
    releases: u64,
}

/// Fixture changes leave the counters at each prefix intact.
#[derive(Default)]
struct Prefixes {
    edges: HashMap<(usize, u8), usize>,
    entries: Vec<BTreeMap<Option<String>, Filter>>,
}

impl Prefixes {
    fn filters(&mut self, prefix: &str) -> &mut BTreeMap<Option<String>, Filter> {
        if self.entries.is_empty() {
            self.entries.push(BTreeMap::new());
        }
        let mut node = 0;
        for byte in prefix.bytes() {
            node = *self.edges.entry((node, byte)).or_insert_with(|| {
                self.entries.push(BTreeMap::new());
                self.entries.len() - 1
            });
        }
        &mut self.entries[node]
    }

    fn filter(&mut self, prefix: &str, method: &Option<String>) -> &mut Filter {
        self.filters(prefix).entry(method.clone()).or_default()
    }

    /// Every matching filter counts the release. Only the most specific live rule replies.
    fn release(&mut self, url: &str, method: &str) -> Option<&mut Armed> {
        let mut node = 0;
        let mut best = None;
        for byte in url.bytes() {
            let Some(&next) = self.edges.get(&(node, byte)) else {
                break;
            };
            node = next;
            // The wildcard sorts before a method at the same prefix.
            for (index, (key, filter)) in self.entries[node].iter_mut().enumerate() {
                if key.as_deref().is_some_and(|m| m != method) {
                    continue;
                }
                filter.releases += 1;
                if filter.rule.as_ref().is_some_and(Armed::live) {
                    best = Some((node, index));
                }
            }
        }
        let (node, index) = best?;
        self.entries[node].values_mut().nth(index)?.rule.as_mut()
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
    pub fn watching(steps: &[Step]) -> Self {
        let mut table = Table::default();
        for step in steps {
            match step {
                Step::ExpectNoFailures { .. } | Step::ExpectRefusal { .. } => {
                    table.watch_failures = true
                }
                Step::ExpectFetch { prefix, method, .. } => {
                    table.fetch.filter(prefix, method);
                }
                _ => {}
            }
        }
        Self(Arc::new(Mutex::new(table)))
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, Table> {
        self.0.lock().expect("test driver fault table")
    }
}

impl Table {
    pub fn releases(&mut self, prefix: &str, method: &Option<String>) -> u64 {
        self.fetch.filters(prefix)[method].releases
    }

    pub fn arm(&mut self, step: &Step) -> bool {
        let armed = |kind, left| Armed {
            word: step.failure_line().expect("a failure step"),
            line: step.span().line,
            injection: Injection::Failure(kind),
            left,
            met: false,
        };
        let prior = match step {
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
                self.fetch.filter(prefix, method).rule.replace(rule)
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
                let rule = armed(Failure::Fetch(kind), *times);
                self.fetch.filter(prefix, &None).rule.replace(rule)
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
                self.calls
                    .insert(source.clone(), armed(Failure::Call(kind), Some(*times)))
            }
            Step::PassFetch { prefix, .. } => {
                for filter in self.fetch.filters(prefix).values_mut() {
                    self.errors
                        .extend(filter.rule.take().and_then(|r| r.unmet()));
                }
                return true;
            }
            _ => return false,
        };
        self.errors.extend(prior.and_then(|rule| rule.unmet()));
        #[cfg(test)]
        self.counts.arm();
        true
    }

    pub fn cancelled(&mut self, work: &Work<CapabilityInfo>) {
        self.fetch.release(&work.url, &work.method);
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
        let Some(armed) = self.lookup(name, method) else {
            return false;
        };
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
            Some(method) => self.fetch.release(name, method),
            None => self.calls.get_mut(name).filter(|a| a.live()),
        }
    }

    pub fn unmet(&self) -> Vec<String> {
        let mut out: Vec<_> = self
            .fetch
            .entries
            .iter()
            .flat_map(BTreeMap::values)
            .filter_map(|filter| filter.rule.as_ref())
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
