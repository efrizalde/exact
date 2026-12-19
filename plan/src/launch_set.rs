//! The launch set (LLP 1162.000 D3): one row for each root declared-source `GET` whose gate
//! and arguments the launch URL decides, derived from the plan alone, so a host can send it
//! before `Open` asks. Any other resource derives no row and names why; none derives a wrong
//! one. Every item is generic or `#[inline]`, so a product that never derives a set compiles
//! none of it.

use crate::{
    bytes::Reader, FetchesRow, Opcode as O, Operand, Plan, Stdlib, StrId, ThemeRow, Value,
};
use alloc::{
    boxed::Box,
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec,
    vec::Vec,
};

/// What a launch URL decides: a literal, the top route entry's name, one of its path or
/// query parameters, or a test over those.
#[derive(Clone, Debug, PartialEq)]
pub enum Launch<V = Value> {
    /// A literal.
    Literal(V),
    /// The top route entry's name.
    RouteName,
    /// The top entry's path parameter at this place of the route table's parameter record
    /// (`exact_route::Table::param_names`); unbound, it is empty.
    Param(u16),
    /// The top entry's query parameter of this name, as `searchParam` reads it.
    Query(String),
    /// Whether the two are equal.
    Eq(Box<Launch<V>>, Box<Launch<V>>),
    /// The negation of a boolean.
    Not(Box<Launch<V>>),
    /// The second when the first holds, else the third.
    If(Box<Launch<V>>, Box<Launch<V>>, Box<Launch<V>>),
    /// A record constructor whose field names were resolved from the plan's type table (`LLP 1240.002` D2).
    Record(Vec<(String, Launch<V>)>),
    /// An optional value (`Some(v)`).
    OptSome(Box<Launch<V>>),
}

/// How a launch row's HTTP request body is encoded (`LLP 1240.002` D2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LaunchBody<S = String> {
    /// No request body (`GET`).
    #[default]
    Empty,
    /// JSON object of named source parameters (`body json`).
    Json,
    /// GraphQL envelope `{"query": document, "variables": { ... }}` (`body graphql`).
    Graphql(S),
}

/// One request `Open` makes at every launch URL whose top route entry opens `gate`.
#[derive(Clone, Debug, PartialEq)]
pub struct LaunchRow<S = String> {
    /// The resource that asks it, which is the issued request's target.
    pub resource: S,
    /// The declared source.
    pub source: S,
    /// `GET`, or verified read-only GraphQL `POST` (`LLP 1240.002` D2).
    pub method: S,
    /// The RFC 6570 level-1 template over the parameters `args` names.
    pub url: S,
    /// The literal origin, which is the request's grant.
    pub origin: S,
    /// The headers it sends, none templated, `Accept` (and `Content-Type` for JSON bodies) included.
    pub headers: Vec<(S, S)>,
    /// How the request body is encoded (`Empty` for `GET`, `Json` or `Graphql` for read-only `POST`).
    pub body: LaunchBody<S>,
    /// A boolean over the launch URL; true for a resource with no `when`.
    pub gate: Launch,
    /// Each source parameter's name and its argument: a literal, the route name, a path or
    /// query parameter, a record of those, or a branch on the URL between two of one kind.
    pub args: Vec<(S, Launch)>,
}

/// A plan's launch set: at most [`LAUNCH_ROWS`] rows, and each resource that derives none
/// with why.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LaunchSet<S = String> {
    /// The rows.
    pub rows: Vec<LaunchRow<S>>,
    /// Each resource that derives no row, why, and its gate when the gate was decided and
    /// something else refused, so a host can answer whether a route reads it at start.
    pub refused: Vec<(S, &'static str, Option<Launch>)>,
    /// The cost law's count: resources visited, instructions read, term nodes built,
    /// declared sources' names, headers and Forma tokens' names read, rows built, and bytes
    /// of text charged, the term nodes' and the headers a row copies. Each saturates; none is
    /// compared with a bound.
    pub visits: [u32; 8],
}

/// The most rows a set holds: a plan that would derive more derives none.
pub const LAUNCH_ROWS: usize = 8;

/// The plan as the derivation reads it. Each declared source's name, each header and each
/// Forma token's name is read here and counted as it is read, so a scan added to the
/// derivation is counted.
pub struct Reads<'p> {
    /// The plan.
    pub plan: &'p Plan,
    visits: [u32; 8],
    /// The instructions, term nodes and bytes of text the resource being read has spent.
    spent: [u32; 3],
}

impl<'p> Reads<'p> {
    /// The name of `f`'s source.
    #[inline]
    pub fn source(&mut self, f: &FetchesRow) -> &'p str {
        self.visits[3] += 1;
        self.plan.str(self.plan.sources[f.source.0 as usize].name)
    }

    /// `f`'s headers, each as `(name, value)`.
    #[inline]
    pub fn headers(&mut self, f: &FetchesRow) -> Vec<(&'p str, &'p str)> {
        self.visits[4] += f.headers.len;
        self.plan.fetch_parts(f.headers).collect()
    }

    /// The name of token `t`.
    #[inline]
    pub fn token(&mut self, t: &ThemeRow) -> StrId {
        self.visits[5] += 1;
        t.name
    }
}

/// How the derivation finds a resource's declared source and tells a Forma token's name.
pub trait Lookup<'p> {
    /// The declared row `Open` asks source `name` by: the first of that name.
    fn source(&mut self, reads: &mut Reads<'p>, name: &str) -> Option<&'p FetchesRow>;
    /// Whether `s` names a Forma token.
    fn token(&mut self, reads: &mut Reads<'p>, s: StrId) -> bool;
}

/// Each declared source by name and each Forma token's name, each read once.
pub struct Index<'p>(BTreeMap<&'p str, &'p FetchesRow>, BTreeSet<StrId>);

impl<'p> Index<'p> {
    /// The index of the plan `reads` reads.
    #[inline]
    pub fn new(reads: &mut Reads<'p>) -> Self {
        let (plan, mut sources) = (reads.plan, BTreeMap::new());
        for f in &plan.fetches {
            sources.entry(reads.source(f)).or_insert(f);
        }
        Self(sources, plan.theme.iter().map(|t| reads.token(t)).collect())
    }
}

impl<'p> Lookup<'p> for Index<'p> {
    #[inline]
    fn source(&mut self, _: &mut Reads<'p>, name: &str) -> Option<&'p FetchesRow> {
        self.0.get(name).copied()
    }

    #[inline]
    fn token(&mut self, _: &mut Reads<'p>, s: StrId) -> bool {
        self.1.contains(&s)
    }
}

/// A value while a gate or an argument is read. The top entry's fields are at the places
/// the runner checks its router against (`id, name, url, tab, params, fragment`).
#[derive(Clone)]
enum Abs<V = Value> {
    Router,
    Entry,
    Params,
    Term(Launch<V>),
}

impl<S: for<'a> From<&'a str>> LaunchSet<S> {
    /// The launch set of `plan`, in one pass over its resources.
    pub fn derive(plan: &Plan) -> Self {
        Self::derive_by(plan, Index::new)
    }

    /// The launch set of `plan`, finding sources and tokens through the lookup `lookup` makes.
    pub fn derive_by<'p, L: Lookup<'p>>(
        plan: &'p Plan,
        lookup: impl FnOnce(&mut Reads<'p>) -> L,
    ) -> Self {
        let (mut rows, mut refused, mut over) = (Vec::<LaunchRow<S>>::new(), vec![], vec![]);
        let mut reads = Reads {
            plan,
            visits: [0; 8],
            spent: [0; 3],
        };
        let mut lookup = lookup(&mut reads);
        let (mut asks, mut placeholder) = (BTreeMap::new(), vec![false; plan.resources.len()]);
        for r in &plan.resources {
            *asks.entry(r.source).or_insert(0) += 1;
            if let Some(p) = r.placeholder {
                placeholder[p.0 as usize] = true;
            }
        }
        for (r, placeholder) in plan.resources.iter().zip(placeholder) {
            reads.visits[0] += 1;
            let name = plan.str(r.name);
            let fetch = lookup.source(&mut reads, plan.str(r.source));
            // The gate is read first, so that a refusal keeps it, and charged to the
            // resource's allowance as its arguments and headers are. A resource with no `when`
            // is gated on `true`, a node of its row.
            reads.spent = [0, u32::from(r.gate.len == 0), 0];
            reads.visits[2] = reads.visits[2].saturating_add(reads.spent[1]);
            let mut gate = (r.gate.iter().next())
                .map_or(Ok(Launch::Literal(Value::Bool(true))), |g| {
                    decided(plan.arg(g).expr, (&mut reads, &mut lookup))
                });
            let why = match fetch {
                _ if !r.each.is_empty() || placeholder => "not a root resource",
                _ if r.initial.len > 0 => "answered at build",
                None => "not a declared source",
                Some(f) if plan.str(f.method) == "GET" && !plan.str(f.body).is_empty() => {
                    "sends a body"
                }
                Some(f)
                    if plan.str(f.method) != "GET"
                        && !(plan.str(f.method) == "POST"
                            && matches!(plan.str(f.body), "json" | "graphql")) =>
                {
                    "not a GET"
                }
                _ if asks[&r.source] > 1 => "another resource asks its source",
                Some(f) => match (reads.headers(f), &mut lookup) {
                    (parts, _) if parts.iter().any(|(_, v)| v.contains("{secret:")) => {
                        "names a secret"
                    }
                    (parts, _) if parts.iter().any(|(_, v)| v.contains('{')) => {
                        "a templated header"
                    }
                    (parts, lookup) => match read(r, &mut gate, &parts, (&mut reads, lookup)) {
                        Err(why) => why,
                        Ok((gate, args)) => {
                            let is_post = plan.str(f.method) == "POST";
                            let names: Vec<&str> =
                                plan.fetch_parts(f.params).map(|(n, _)| n).collect();
                            let body_kind = if !is_post {
                                LaunchBody::Empty
                            } else if plan.str(f.body) == "graphql" {
                                let doc = plan.str(f.document);
                                if !is_readonly_graphql_document(doc) {
                                    refused.push((
                                        name.into(),
                                        "not a read-only GraphQL query",
                                        Some(gate),
                                    ));
                                    continue;
                                }
                                LaunchBody::Graphql(S::from(doc))
                            } else {
                                // `POST` with `body json`: admit ONLY verified query-only GraphQL JSON.
                                let query_doc = names
                                    .iter()
                                    .zip(&args)
                                    .find(|(n, _)| **n == "query")
                                    .and_then(|(_, term)| match term {
                                        Launch::Literal(v) => v.as_str(),
                                        _ => None,
                                    });
                                if !query_doc.is_some_and(is_readonly_graphql_document) {
                                    refused.push((name.into(), "not a GET", Some(gate)));
                                    continue;
                                }
                                LaunchBody::Json
                            };
                            // The ninth row discards the set; none is built past it.
                            if rows.len() == LAUNCH_ROWS || !over.is_empty() {
                                over.extend(rows.drain(..).map(|w| (w.resource, w.gate)));
                                over.push((name.into(), gate));
                                continue;
                            }
                            let text = |id| S::from(plan.str(id));
                            let accept =
                                parts.iter().any(|(n, _)| n.eq_ignore_ascii_case("accept"));
                            let content_type = parts
                                .iter()
                                .any(|(n, _)| n.eq_ignore_ascii_case("content-type"));
                            let default_accept =
                                (!accept).then_some(("Accept", "application/json"));
                            let default_ct = (is_post && !content_type)
                                .then_some(("Content-Type", "application/json"));
                            reads.visits[6] += 1;
                            rows.push(LaunchRow {
                                resource: name.into(),
                                source: text(r.source),
                                method: text(f.method),
                                url: text(f.url),
                                origin: text(f.origin),
                                headers: parts
                                    .into_iter()
                                    .chain(default_accept)
                                    .chain(default_ct)
                                    .map(|(n, v)| (n.into(), v.into()))
                                    .collect(),
                                body: body_kind,
                                gate,
                                args: names.into_iter().map(S::from).zip(args).collect(),
                            });
                            continue;
                        }
                    },
                },
            };
            refused.push((name.into(), why, gate.ok()));
        }
        refused.extend(
            over.into_iter()
                .map(|(n, g)| (n, "over the launch set's cap", Some(g))),
        );
        let visits = reads.visits;
        Self {
            rows,
            refused,
            visits,
        }
    }
}

/// A root resource's arguments as what the launch URL decides, beside its gate, within the
/// resource's allowance: so a fork per branch stays linear in its code, and a local read
/// twice per application cannot double its term past 256 nodes. The row copies its source's
/// `headers`, so their text is charged as its terms' is. The gate is moved into the row, and
/// left in place when the resource is refused.
fn read<'p, L: Lookup<'p>>(
    r: &crate::ResourcesRow,
    gate: &mut Result<Launch, &'static str>,
    headers: &[(&str, &str)],
    (reads, lookup): (&mut Reads<'p>, &mut L),
) -> Result<(Launch, Vec<Launch>), &'static str> {
    let never = *gate.as_ref().map_err(|why| *why)? == Launch::Literal(Value::Bool(false));
    let text = (headers.iter()).fold(0, |n: usize, (k, v)| n.saturating_add(k.len() + v.len()));
    reads.spend([0, 0, u32::try_from(text).unwrap_or(u32::MAX)])?;
    let args = (r.args.iter())
        .map(|a| decided(reads.plan.arg(a).expr, (reads, &mut *lookup)))
        .collect::<Result<Vec<_>, _>>()?;
    // An argument names a value, or chooses between two of one kind.
    fn named(a: &Launch) -> Result<(), &'static str> {
        match a {
            Launch::If(..) if kind(a).is_none() => Err("a branch whose ways are of two kinds"),
            Launch::If(_, a, b) => named(a).and(named(b)),
            Launch::Eq(..) | Launch::Not(_) => Err("an argument the launch URL does not name"),
            Launch::Record(fields) => fields.iter().try_for_each(|(_, v)| named(v)),
            Launch::OptSome(inner) => named(inner),
            _ => Ok(()),
        }
    }
    match never {
        true => Err("never asked at launch"),
        false => (args.iter().try_for_each(named))
            .and_then(|_| core::mem::replace(gate, Err("read")).map(|gate| (gate, args))),
    }
}

/// What the launch URL decides of `code`.
fn decided<'p, L: Lookup<'p>>(
    code: crate::Code,
    at: (&mut Reads<'p>, &mut L),
) -> Result<Launch, &'static str> {
    match body(code, 0, vec![], vec![], at)? {
        Abs::Term(t) => Ok(t),
        _ => Err("computed"),
    }
}

/// The value of `code` from `pc`, given its stack and locals, each local beside whether it
/// was read; a branch on what the launch URL decides reads both ways. Anything else refuses,
/// named.
fn body<'p, L: Lookup<'p>>(
    code: crate::Code,
    mut pc: usize,
    mut stack: Vec<Abs>,
    mut locals: Vec<(Abs, bool)>,
    (reads, lookup): (&mut Reads<'p>, &mut L),
) -> Result<Abs, &'static str> {
    let (plan, bytes) = (reads.plan, reads.plan.code_at(code));
    loop {
        reads.spend([1, 0, 0])?;
        let mut r = Reader::new(&bytes[pc..]);
        let op = r.u8().ok().and_then(O::from_wire).ok_or("computed")?;
        let mut n = 0;
        for operand in op.operands() {
            n = match operand {
                Operand::U8 | Operand::Enum(_) => r.u8().map(u64::from),
                Operand::U16 => r.u16().map(u64::from),
                Operand::F64 => r.u64(),
                _ => r.u32().map(u64::from),
            }
            .or(Err("computed"))?;
        }
        pc += r.position();
        let literal = |v| Abs::Term(Launch::Literal(v));
        let pushed = match (op, op.operands()) {
            (O::Number, _) => literal(Value::Number(f64::from_bits(n))),
            (O::Bool, _) => literal(Value::Bool(n != 0)),
            (O::None, _) => literal(Value::NONE),
            (O::Some, _) => Abs::Term(Launch::OptSome(Box::new(term(&mut stack)?))),
            (O::Record, _) => {
                let ty = plan.types.get(n as usize).ok_or("computed")?;
                let field_count = ty.fields.len as usize;
                if stack.len() < field_count {
                    return Err("computed");
                }
                let mut vals = Vec::with_capacity(field_count);
                for _ in 0..field_count {
                    vals.push(term(&mut stack)?);
                }
                vals.reverse();
                let mut pairs = Vec::with_capacity(field_count);
                let mut text_bytes = 0u32;
                for (idx, val) in ty.fields.iter().zip(vals) {
                    let fname = plan.str(plan.field(idx).name);
                    text_bytes = text_bytes.saturating_add(fname.len() as u32);
                    pairs.push((String::from(fname), val));
                }
                reads.spend([0, 0, text_bytes])?;
                Abs::Term(Launch::Record(pairs))
            }
            (O::Str, _) if lookup.token(reads, StrId(n as u32)) => {
                return Err("reads a Forma token")
            }
            (O::Str, _) => match plan.str(StrId(n as u32)) {
                s if s.len() > 4096 => return Err(LONG),
                s => literal(Value::str(s)),
            },
            (O::LoadSlot, _) if plan.router.is_some_and(|s| u64::from(s.0) == n) => Abs::Router,
            (O::LoadSlot, _) => return Err("reads state"),
            (_, [Operand::Idx("resources" | "mutations")]) => return Err("reads a reply"),
            (O::LoadDerive, _) if plan.derives[n as usize].owner.is_none() => body(
                plan.derives[n as usize].body,
                0,
                vec![],
                vec![],
                (reads, lookup),
            )?,
            (O::LoadParam | O::LoadItem | O::LoadBound | O::LoadIndex | O::LoadDerive, _) => {
                return Err("reads below the root")
            }
            (O::Call, _) => match (Stdlib::from_wire(n as u8), stack.pop()) {
                (Some(Stdlib::Top), Some(Abs::Router)) => Abs::Entry,
                (Some(Stdlib::SearchParam), Some(Abs::Term(Launch::Literal(q)))) => {
                    match (stack.pop(), q.as_str()) {
                        (Some(Abs::Entry), Some(q)) => Abs::Term(Launch::Query(q.into())),
                        _ => return Err("a query parameter not named by a literal"),
                    }
                }
                (Some(Stdlib::SearchParam), _) => {
                    return Err("a query parameter not named by a literal")
                }
                (Some(Stdlib::PerformanceNow | Stdlib::FormatTime | Stdlib::FormatDate), _) => {
                    return Err("reads the clock")
                }
                _ => return Err("computed"),
            },
            (O::Field, _) => match (stack.pop(), n) {
                (Some(Abs::Entry), 1) => Abs::Term(Launch::RouteName),
                (Some(Abs::Entry), 4) => Abs::Params,
                (Some(Abs::Params), k) => Abs::Term(Launch::Param(k as u16)),
                _ => return Err("reads the launch URL beyond its route name and parameters"),
            },
            (O::Eq | O::Ne | O::Not, _) => {
                let b = term(&mut stack)?;
                let t = match (op, b) {
                    (O::Not, b) => b,
                    (_, b) => match (term(&mut stack)?, b) {
                        // The machine traps comparing two kinds, refusing `Open`.
                        (a, b) if kind(&a).is_none() || kind(&a) != kind(&b) => {
                            return Err("compares values of different kinds")
                        }
                        (Launch::Literal(a), Launch::Literal(b)) => {
                            Launch::Literal(Value::Bool(a == b))
                        }
                        (a, b) => Launch::Eq(Box::new(a), Box::new(b)),
                    },
                };
                Abs::Term(match (op, t) {
                    (O::Eq, t) => t,
                    (_, Launch::Literal(Value::Bool(b))) => Launch::Literal(Value::Bool(!b)),
                    (_, t) => Launch::Not(Box::new(t)),
                })
            }
            (O::BindLocal, _) => {
                locals.push((stack.pop().ok_or("computed")?, false));
                continue;
            }
            (O::LoadLocal, _) => {
                // A local's first read is where its text is kept, charged as the local was
                // made; a later read copies it.
                let (a, read) = locals.get_mut(n as usize).ok_or("computed")?;
                let [made, text] = nodes([&*a]);
                reads.spend([0, made, if *read { text } else { 0 }])?;
                *read = true;
                stack.push(a.clone());
                continue;
            }
            (O::DropLocal, _) => {
                locals.pop();
                continue;
            }
            (O::Jump, _) => {
                pc = n as usize;
                continue;
            }
            (O::JumpIfFalse, _) => match term(&mut stack)? {
                Launch::Literal(Value::Bool(b)) => {
                    pc = if b { pc } else { n as usize };
                    continue;
                }
                c => {
                    let [made, text] = nodes(stack.iter().chain(locals.iter().map(|l| &l.0)));
                    reads.spend([0, made, text])?;
                    let yes = body(code, pc, stack.clone(), locals.clone(), (reads, lookup))?;
                    let no = body(code, n as usize, stack, locals, (reads, lookup))?;
                    return match (yes, no) {
                        (Abs::Term(a), Abs::Term(b)) => {
                            reads.spend([0, 1, 0])?;
                            Ok(Abs::Term(Launch::If(Box::new(c), Box::new(a), Box::new(b))))
                        }
                        _ => Err("computed"),
                    };
                }
            },
            (O::Return, _) => return stack.pop().ok_or("computed"),
            _ => return Err("computed"),
        };
        // The term nodes this step made: a `!=`'s `Eq` and `Not`, and one for any other term;
        // a derive's were counted as its body made them. A string literal is charged its
        // text, which a query parameter it names takes.
        let [made, text] = match (op, &pushed) {
            (O::LoadDerive, _) | (_, Abs::Router | Abs::Entry | Abs::Params) => [0, 0],
            (O::Str, a) => nodes([a]),
            (O::Ne, _) => [2, 0],
            _ => [1, 0],
        };
        reads.spend([0, made, text])?;
        stack.push(pushed);
    }
}

/// Why a resource whose gate, arguments and headers hold more than 4,096 bytes of text
/// derives no row.
const LONG: &str = "a literal too long to read at launch";

impl Reads<'_> {
    /// Counts `n` instructions read, term nodes built and bytes of text charged, refusing the
    /// resource past its 1,024, 256 or 4,096: each compared on the resource's own count, so a
    /// running count that saturates cannot pass one.
    #[inline]
    fn spend(&mut self, n: [u32; 3]) -> Result<(), &'static str> {
        for (k, at) in [1, 2, 7].into_iter().enumerate() {
            self.visits[at] = self.visits[at].saturating_add(n[k]);
            self.spent[k] = self.spent[k].saturating_add(n[k]);
        }
        match self.spent {
            [i, ..] if i > 1024 => Err("computed"),
            [_, n, _] if n > 256 => Err("too large a term"),
            [.., b] if b > 4096 => Err(LONG),
            _ => Ok(()),
        }
    }
}

/// The nodes of the terms `a` holds, and the bytes of their text: a string literal's or a
/// query parameter's name.
fn nodes<'a>(a: impl IntoIterator<Item = &'a Abs>) -> [u32; 2] {
    fn count(t: &Launch, [n, bytes]: [u32; 2]) -> [u32; 2] {
        match t {
            Launch::Literal(v) => [n + 1, bytes + v.as_str().map_or(0, str::len) as u32],
            Launch::Query(q) => [n + 1, bytes + q.len() as u32],
            Launch::Eq(a, b) => count(b, count(a, [n + 1, bytes])),
            Launch::Not(a) => count(a, [n + 1, bytes]),
            Launch::If(c, a, b) => count(b, count(a, count(c, [n + 1, bytes]))),
            Launch::Record(fields) => fields.iter().fold([n + 1, bytes], |acc, (k, v)| {
                let [cn, cb] = count(v, acc);
                [cn, cb.saturating_add(k.len() as u32)]
            }),
            Launch::OptSome(inner) => count(inner, [n + 1, bytes]),
            _ => [n + 1, bytes],
        }
    }
    a.into_iter().fold([0, 0], |n, a| match a {
        Abs::Term(t) => count(t, n),
        _ => n,
    })
}

/// The kind of value `t` is, when every way it reads gives one: number, boolean or string.
#[inline]
fn kind(t: &Launch) -> Option<u8> {
    match t {
        Launch::Literal(Value::Number(_)) => Some(0),
        Launch::Literal(Value::Bool(_)) | Launch::Eq(..) | Launch::Not(_) => Some(1),
        Launch::Literal(Value::Option(_)) | Launch::OptSome(_) => Some(4),
        Launch::Literal(v) => v.as_str().map(|_| 2),
        Launch::RouteName | Launch::Param(_) | Launch::Query(_) => Some(2),
        Launch::Record(_) => Some(3),
        Launch::If(_, a, b) => kind(a).filter(|k| kind(b) == Some(*k)),
    }
}

/// Strictly verify that a GraphQL document contains at least one read-only `query` operation
/// (or shorthand `{ ... }`) and ZERO top-level `mutation` or `subscription` definitions anywhere
/// in the document (`LLP 1240.002` D2). `#![no_std]`-clean.
pub fn is_readonly_graphql_document(doc: &str) -> bool {
    let bytes = doc.as_bytes();
    let mut i = if bytes.starts_with(b"\xEF\xBB\xBF") {
        3
    } else {
        0
    };
    let mut depth = 0usize;
    let mut has_query = false;
    while i < bytes.len() {
        let b = bytes[i];
        // Whitespace and GraphQL insignificant commas.
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b',') {
            i += 1;
            continue;
        }
        // Comments `# ... \n`.
        if b == b'#' {
            while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
            }
            continue;
        }
        // Block string `""" ... """` or quoted string `"..."`.
        if b == b'"' {
            if bytes[i..].starts_with(b"\"\"\"") {
                i += 3;
                let mut closed = false;
                while i < bytes.len() {
                    // Per GraphQL Spec (October 2021 §2.9.4), `\"""` is the only escape
                    // sequence in a block string and `\` does not escape `\`; any `"""`
                    // immediately preceded by `\` stays inside the block string.
                    if bytes[i..].starts_with(b"\\\"\"\"") {
                        i += 4;
                        continue;
                    }
                    if bytes[i..].starts_with(b"\"\"\"") {
                        i += 3;
                        closed = true;
                        break;
                    }
                    i += 1;
                }
                if !closed {
                    return false;
                }
            } else {
                i += 1;
                let mut closed = false;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        if i + 1 >= bytes.len() {
                            return false;
                        }
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        i += 1;
                        closed = true;
                        break;
                    }
                    i += 1;
                }
                if !closed {
                    return false;
                }
            }
            continue;
        }
        if b == b'{' {
            if depth == 0 {
                has_query = true;
            }
            depth += 1;
            i += 1;
            continue;
        }
        if b == b'}' {
            if depth == 0 {
                return false;
            }
            depth -= 1;
            i += 1;
            continue;
        }
        if b == b'(' || b == b'[' {
            depth += 1;
            i += 1;
            continue;
        }
        if b == b')' || b == b']' {
            if depth == 0 {
                return false;
            }
            depth -= 1;
            i += 1;
            continue;
        }
        // Identifier token.
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            if depth == 0 {
                match &doc[start..i] {
                    "query" => has_query = true,
                    "mutation" | "subscription" => return false,
                    _ => {}
                }
            }
            continue;
        }
        i += 1;
    }
    depth == 0 && has_query
}

/// The top of `stack` as what the launch URL decides.
fn term<V>(stack: &mut Vec<Abs<V>>) -> Result<Launch<V>, &'static str> {
    match stack.pop() {
        Some(Abs::Term(t)) => Ok(t),
        _ => Err("computed"),
    }
}
