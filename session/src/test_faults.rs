//! Test-only selectors and the typed replies they deliver to the session.
use contract_syntax::{
    CallFailure as CallWord, FetchAssertion, FetchCheck, FetchFailure as FetchWord, Step,
};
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

#[derive(Clone, Copy)]
pub enum Release<'a> {
    Fetch(&'a Work<CapabilityInfo>),
    Call(&'a str),
}

struct Armed {
    word: String,
    line: u32,
    reply: Result<Reply, Failure>,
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
}

#[derive(Default)]
struct Filter {
    rule: Option<Armed>,
    releases: u64,
    headers: BTreeMap<String, bool>,
}

/// Fixture changes leave the observations at each prefix intact.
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
    fn release(&mut self, work: &Work<CapabilityInfo>) -> Option<&mut Armed> {
        let mut node = 0;
        let mut best = None;
        let header_names = || work.headers.iter().map(|(name, _)| name);
        for byte in work.url.bytes() {
            let Some(&next) = self.edges.get(&(node, byte)) else {
                break;
            };
            node = next;
            // The wildcard sorts before a method at the same prefix.
            for (index, (key, filter)) in self.entries[node].iter_mut().enumerate() {
                if key.as_ref().is_some_and(|m| m != &work.method) {
                    continue;
                }
                filter.releases += 1;
                for (name, present) in &mut filter.headers {
                    *present = header_names().any(|key| key.eq_ignore_ascii_case(name));
                }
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
    pub before_data: bool,
    pub carrier_asks: usize,
    pub errors: Vec<String>,
    #[cfg(test)]
    counts: tests::Counts,
}

impl Faults {
    pub fn watching(steps: &[Step]) -> Self {
        let mut table = Table::default();
        for step in steps {
            if let Step::ExpectFetch { assertion, .. } = step {
                let filter = table.fetch.filter(&assertion.prefix, &assertion.method);
                if let FetchCheck::HasHeader(name) = &assertion.check {
                    filter.headers.insert(name.clone(), false);
                }
            } else if matches!(
                step,
                Step::ExpectNoFailures { .. } | Step::ExpectRefusal { .. }
            ) {
                table.watch_failures = true;
            }
        }
        Self(Arc::new(Mutex::new(table)))
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, Table> {
        self.0.lock().expect("test driver fault table")
    }
}

impl Table {
    pub fn check_fetch(&mut self, assertion: &FetchAssertion) -> Option<String> {
        let prefix = &assertion.prefix;
        let filter = &self.fetch.filters(prefix)[&assertion.method];
        let actual = filter.releases;
        let target = || match &assertion.method {
            Some(m) => format!("fetch {prefix:?} method {m}"),
            None => format!("fetch {prefix:?}"),
        };
        match &assertion.check {
            FetchCheck::Times(n) if actual != u64::from(*n) => {
                Some(format!("{} expected {n}, got {actual}", target()))
            }
            FetchCheck::HasHeader(_) if actual == 0 => Some(format!("no matching {}", target())),
            FetchCheck::HasHeader(name) if !filter.headers[name] => {
                Some(format!("last {} missing header {name:?}", target()))
            }
            _ => None,
        }
    }

    pub fn arm(&mut self, step: &Step) -> bool {
        let armed = |kind, left| Armed {
            word: step.failure_line().expect("a failure step"),
            line: step.span().line,
            reply: Err(kind),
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
                    reply: Ok(Reply::Response {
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
        self.fetch.release(work);
    }

    /// A held response records its hit on delivery. A refused fault stays armed.
    pub fn deliver(
        &mut self,
        release: Release<'_>,
        door: impl FnOnce(Reply) -> Result<Option<Work<CapabilityInfo>>, String>,
    ) -> bool {
        #[cfg(test)]
        if self.counts.seed {
            let _ = self.lookup(release);
        }
        let Some((armed, name)) = self.lookup(release) else {
            return false;
        };
        let reply = armed.reply.clone().unwrap_or_else(|kind| kind.reply(name));
        match door(reply.clone()) {
            Ok(None) => {}
            Ok(Some(work)) => {
                armed.left = armed.left.map(|n| n - 1);
                armed.met = true;
                self.hits.push(Hit { work, reply });
            }
            Err(why) => {
                let refusal = format!("{}: {why}", armed.word);
                self.errors.push(refusal);
            }
        }
        true
    }

    fn lookup<'a>(&mut self, release: Release<'a>) -> Option<(&mut Armed, &'a str)> {
        #[cfg(test)]
        self.counts.lookup();
        match release {
            Release::Fetch(work) => Some((self.fetch.release(work)?, &work.url)),
            Release::Call(name) => Some((self.calls.get_mut(name).filter(|a| a.live())?, name)),
        }
    }

    pub fn unmet(&self) -> Vec<String> {
        let filters = self.fetch.entries.iter().flat_map(BTreeMap::values);
        let fetches = filters.filter_map(|filter| filter.rule.as_ref());
        let rules = fetches.chain(self.calls.values());
        let mut out: Vec<_> = rules.filter_map(Armed::unmet).collect();
        out.sort();
        out
    }
}

#[cfg(test)]
#[path = "test_faults_tests.rs"]
mod tests;
