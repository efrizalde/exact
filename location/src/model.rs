use alloc::{
    borrow::ToOwned,
    collections::{BTreeMap, BTreeSet},
    string::{String, ToString},
    sync::Arc,
    vec,
    vec::Vec,
};
use core::fmt;

pub const MAX_DEPTH: usize = 8;
pub const MAX_NODES: usize = 64;
/// Largest unsigned integer represented losslessly by Contract/Plan binary64 numbers (2^53 - 1).
pub const SAFE_INT_MAX: u64 = (1u64 << 53) - 1;
/// Smallest signed integer represented losslessly by Contract/Plan binary64 numbers (-(2^53 - 1)).
pub const SAFE_INT_MIN: i64 = -(SAFE_INT_MAX as i64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Reason {
    Table,
    Syntax,
    Escape,
    Utf8,
    UnknownRoute,
    UnknownParameter,
    Duplicate,
    Missing,
    Type,
    Placement,
    Limit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub reason: Reason,
    pub detail: String,
    pub fix: &'static str,
}

pub(crate) fn refuse(reason: Reason, detail: impl Into<String>, fix: &'static str) -> Refusal {
    Refusal {
        reason,
        detail: detail.into(),
        fix,
    }
}
impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}; fix: {}", self.reason, self.detail, self.fix)
    }
}
impl core::error::Error for Refusal {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind<'a> {
    Text,
    Uint,
    SafeUint,
    SafeInt,
    Bool,
    Enum(&'a [&'a str]),
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Parameter {
    Text(String),
    Uint(u64),
    SafeUint(u64),
    SafeInt(i64),
    Bool(bool),
    Enum(String),
}
impl Parameter {
    pub(crate) fn matches_kind(&self, kind: Kind<'_>) -> bool {
        match (self, kind) {
            (Self::Text(_), Kind::Text)
            | (Self::Uint(_), Kind::Uint)
            | (Self::SafeUint(_), Kind::SafeUint)
            | (Self::SafeInt(_), Kind::SafeInt)
            | (Self::Bool(_), Kind::Bool) => true,
            (Self::Enum(s), Kind::Enum(variants)) => variants.contains(&s.as_str()),
            _ => false,
        }
    }
    pub(crate) fn spelling(&self) -> String {
        match self {
            Self::Text(s) | Self::Enum(s) => s.clone(),
            Self::Uint(n) | Self::SafeUint(n) => n.to_string(),
            Self::SafeInt(n) => n.to_string(),
            Self::Bool(b) => b.to_string(),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Param<'a> {
    pub name: &'a str,
    pub kind: Kind<'a>,
    pub required: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place<'a> {
    Main,
    Context,
    Outlet(&'a str),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    Column,
    Modal,
    ModalOnPhone,
}
#[derive(Clone, Debug)]
pub struct Route<'a> {
    pub name: &'a str,
    pub pattern: &'a str,
    /// Path parameters are named by `:name` in the pattern; the remainder are query parameters.
    pub params: &'a [Param<'a>],
    pub places: &'a [Place<'a>],
    pub contexts: &'a [&'a str],
    pub default_context: Option<&'a str>,
    pub outlets: &'a [&'a str],
    pub parent: Option<&'a str>,
    pub presentation: Presentation,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Destination {
    pub(crate) route: String,
    pub(crate) params: BTreeMap<String, Parameter>,
}
impl Destination {
    pub fn route(&self) -> &str {
        &self.route
    }
    pub fn params(&self) -> &BTreeMap<String, Parameter> {
        &self.params
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub(crate) destination: Destination,
    pub(crate) context: Option<Destination>,
    pub(crate) outlets: BTreeMap<String, Location>,
    pub(crate) fragment: Option<String>,
}
impl Location {
    pub fn destination(&self) -> &Destination {
        &self.destination
    }
    pub fn context(&self) -> Option<&Destination> {
        self.context.as_ref()
    }
    pub fn outlets(&self) -> &BTreeMap<String, Location> {
        &self.outlets
    }
    /// Encoded fragment body without leading `#`, or `None` when absent.
    pub fn fragment(&self) -> Option<&str> {
        self.fragment.as_deref()
    }
    /// Attach or clear a fragment; empty strings normalize to `None`.
    pub fn with_fragment(mut self, fragment: Option<&str>) -> Self {
        self.fragment = fragment
            .map(crate::url::encode_fragment)
            .filter(|f| !f.is_empty());
        self
    }
    /// Clone this location with its `#fragment` stripped (LLP 1209 D1).
    pub fn without_fragment(&self) -> Self {
        let mut copy = self.clone();
        copy.fragment = None;
        copy
    }
    /// Destination identity compares destination, context, and outlets without fragment.
    pub fn same_identity(&self, other: &Location) -> bool {
        self.destination == other.destination
            && self.context == other.context
            && self.outlets.len() == other.outlets.len()
            && self
                .outlets
                .iter()
                .zip(&other.outlets)
                .all(|((ka, va), (kb, vb))| ka == kb && va.same_identity(vb))
    }
}

/// Session-owned visits are deliberately outside Location and its URL codec.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VisitHistory {
    pub visits: Vec<Location>,
}

#[derive(Clone, Debug)]
pub struct Routes<'a> {
    rows: &'a [Route<'a>],
    index: Arc<RouteIndex<'a>>,
}

/// The decoded segments admitted by a statically enumerated route (LLP 1235 D2).
#[derive(Clone, Debug)]
pub struct StaticPages(Arc<[String]>);

impl StaticPages {
    pub fn new(mut values: Vec<String>) -> Self {
        values.sort_unstable();
        Self(values.into())
    }

    pub(crate) fn contains(&self, segment: &str) -> bool {
        self.0.binary_search_by(|s| s.as_str().cmp(segment)).is_ok()
    }

    fn accepts(&self, pattern: &str, segments: &[&str]) -> bool {
        parts(pattern)
            .zip(segments)
            .all(|(part, value)| !part.starts_with(':') || self.contains(value))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Debug, Default)]
struct RouteIndex<'a> {
    reserve_literals: bool,
    names: BTreeMap<&'a str, usize>,
    pages: BTreeMap<&'a str, StaticPages>,
    patterns: Vec<PatternNode<'a>>,
    #[cfg(debug_assertions)]
    validation_visits: usize,
    /// Present only on a table built to be measured.
    #[cfg(debug_assertions)]
    lookup_visits: Option<core::sync::atomic::AtomicUsize>,
}

/// Where a pattern holds a literal segment rather than a capture.
type Shape = Vec<bool>;

/// Patterns of one length and shape, with their literals projected onto each set of
/// positions a later pattern shares with them.
#[derive(Debug, Default)]
struct ShapeGroup<'a> {
    rows: Vec<Vec<&'a str>>,
    projections: BTreeMap<Shape, BTreeSet<Vec<&'a str>>>,
}

/// Shape groups, indexed by each position: the shapes of a length that hold a capture there,
/// and the shapes with a row that holds a given literal there.
#[derive(Debug, Default)]
struct Shapes<'a> {
    groups: BTreeMap<(usize, Shape), ShapeGroup<'a>>,
    captures: BTreeMap<(usize, usize), Vec<Shape>>,
    literals: BTreeMap<(usize, usize, &'a str), BTreeSet<Shape>>,
}

fn project<'b>(parts: &[&'b str], shared: &[bool]) -> Vec<&'b str> {
    parts
        .iter()
        .zip(shared)
        .filter_map(|(part, &kept)| kept.then_some(*part))
        .collect()
}

/// Two patterns of one length overlap exactly when they agree on every position where
/// both hold literals. Only a shape with a capture or the same literal at the pattern's
/// most selective literal position can overlap it; a pattern meets each such shape once,
/// and each stored pattern enters a projection once, whatever the declaration order.
/// Choosing that position reads two stored lengths at each literal position, one visit per
/// position; every candidate shape walked is a visit, counted where it is yielded.
fn overlaps<'a>(shapes: &mut Shapes<'a>, parts: &[&'a str], visit: impl FnMut()) -> bool {
    let visit = core::cell::RefCell::new(visit);
    let visit = || (visit.borrow_mut())();
    let length = parts.len();
    let shape: Shape = parts.iter().map(|part| !part.starts_with(':')).collect();
    let candidate_count = |at: usize| {
        shapes.captures.get(&(length, at)).map_or(0, Vec::len)
            + shapes
                .literals
                .get(&(length, at, parts[at]))
                .map_or(0, BTreeSet::len)
    };
    let Some((at, count)) = (0..length)
        .filter(|&at| shape[at])
        .map(|at| {
            visit();
            (at, candidate_count(at))
        })
        .min_by_key(|&(_, count)| count)
    else {
        // A pattern of captures overlaps every pattern of its length.
        visit();
        let same_length = (length, Shape::new())..(length + 1, Shape::new());
        if shapes.groups.range(same_length).next().is_some() {
            return true;
        }
        return insert(shapes, parts, shape, visit);
    };
    if count == 0 {
        return insert(shapes, parts, shape, visit);
    }
    let walked = candidates(shapes, length, at, parts[at], &visit);
    for other in walked.cloned().collect::<Vec<_>>() {
        let group = shapes.groups.get_mut(&(length, other.clone())).unwrap();
        let shared: Shape = shape.iter().zip(&other).map(|(a, b)| *a && *b).collect();
        let rows = &group.rows;
        let keys = group.projections.entry(shared.clone()).or_insert_with(|| {
            rows.iter()
                .map(|row| {
                    visit();
                    project(row, &shared)
                })
                .collect()
        });
        if keys.contains(&project(parts, &shared)) {
            return true;
        }
    }
    insert(shapes, parts, shape, visit)
}

/// The shapes of patterns of `length` segments with a capture or `part` at position `at`,
/// one visit for each shape yielded.
fn candidates<'s, 'a>(
    shapes: &'s Shapes<'a>,
    length: usize,
    at: usize,
    part: &'a str,
    visit: &'s impl Fn(),
) -> impl Iterator<Item = &'s Shape> + 's {
    let captured = shapes.captures.get(&(length, at)).into_iter().flatten();
    let literal = shapes.literals.get(&(length, at, part));
    captured
        .chain(literal.into_iter().flatten())
        .inspect(move |_| visit())
}

fn insert<'a>(
    shapes: &mut Shapes<'a>,
    parts: &[&'a str],
    shape: Shape,
    mut visit: impl FnMut(),
) -> bool {
    let length = parts.len();
    for (at, part) in parts.iter().enumerate().filter(|(at, _)| shape[*at]) {
        let literal = shapes.literals.entry((length, at, *part));
        literal.or_default().insert(shape.clone());
    }
    let group = shapes.groups.entry((length, shape.clone())).or_default();
    if group.rows.is_empty() {
        for at in (0..length).filter(|&at| !shape[at]) {
            shapes
                .captures
                .entry((length, at))
                .or_default()
                .push(shape.clone());
        }
    }
    for (shared, keys) in &mut group.projections {
        visit();
        keys.insert(project(parts, shared));
    }
    group.rows.push(parts.to_vec());
    false
}

#[derive(Debug, Default)]
struct PatternNode<'a> {
    children: BTreeMap<&'a str, usize>,
    rows: Vec<usize>,
}

impl<'a> RouteIndex<'a> {
    fn insert(&mut self, parts: &[&'a str], row: usize) {
        let mut node = 0;
        for part in parts {
            let next = self.patterns.len();
            let key = if part.starts_with(':') { ":" } else { part };
            node = *self.patterns[node].children.entry(key).or_insert(next);
            if node == next {
                self.patterns.push(PatternNode::default());
            }
        }
        self.patterns[node].rows.push(row);
    }

    fn find(&self, rows: &[Route<'a>], parts: &[&str], mut visit: impl FnMut()) -> Option<usize> {
        let mut pending = vec![(0, 0)];
        let mut matched: Option<usize> = None;
        let mut fallback: Option<usize> = None;
        while let Some((id, depth)) = pending.pop() {
            visit();
            let node = &self.patterns[id];
            let Some(&part) = parts.get(depth) else {
                for &idx in &node.rows {
                    let row = &rows[idx];
                    if let Some(pages) = self.pages.get(row.name) {
                        if !pages.accepts(row.pattern, parts) {
                            // A malformed capture still gets its ordinary decoding diagnostic.
                            if crate::model::parts(row.pattern).zip(parts).any(
                                |(pattern, value)| {
                                    pattern.starts_with(':') && !valid_path_text(value)
                                },
                            ) {
                                fallback.get_or_insert(idx);
                            }
                            continue;
                        }
                    }
                    if row_path_captures_match(row, parts) {
                        if self.pages.is_empty() {
                            return Some(idx);
                        }
                        matched = Some(matched.map_or(idx, |earlier| earlier.min(idx)));
                    } else {
                        fallback.get_or_insert(idx);
                    }
                }
                continue;
            };
            if !part.is_empty() {
                if let Some(&child) = node.children.get(":") {
                    pending.push((child, depth + 1));
                }
                if part != ":" {
                    if let Some(&child) = node.children.get(part) {
                        pending.push((child, depth + 1));
                    }
                }
            }
        }
        matched.or(fallback)
    }
}

fn valid_path_text(value: &str) -> bool {
    !value.is_empty() && value != "." && value != ".." && !value.contains(['/', '\\'])
}

fn row_path_captures_match(row: &Route<'_>, segments: &[&str]) -> bool {
    parts(row.pattern).zip(segments).all(|(pat, seg)| {
        let Some(name) = pat.strip_prefix(':') else {
            return true;
        };
        let Some(p) = row.params.iter().find(|p| p.name == name) else {
            return false;
        };
        match p.kind {
            Kind::Text => valid_path_text(seg),
            Kind::Uint => {
                !seg.is_empty()
                    && seg.bytes().all(|b| b.is_ascii_digit())
                    && seg.parse::<u64>().is_ok()
            }
            Kind::SafeUint => {
                let canonical_uint = *seg == "0"
                    || (!seg.is_empty()
                        && !seg.starts_with('0')
                        && seg.bytes().all(|b| b.is_ascii_digit()));
                canonical_uint && seg.parse::<u64>().is_ok_and(|n| n <= SAFE_INT_MAX)
            }
            Kind::SafeInt => {
                let digits = seg.strip_prefix('-').unwrap_or(seg);
                let canonical_int = if *seg == "0" {
                    true
                } else if *seg == "-0" {
                    false
                } else {
                    !digits.is_empty()
                        && !digits.starts_with('0')
                        && digits.bytes().all(|b| b.is_ascii_digit())
                };
                canonical_int
                    && seg
                        .parse::<i64>()
                        .is_ok_and(|n| n >= SAFE_INT_MIN && n <= SAFE_INT_MAX as i64)
            }
            Kind::Bool => matches!(*seg, "true" | "false"),
            Kind::Enum(variants) => variants.contains(seg),
        }
    })
}
pub(crate) fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
fn contract_identifier(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().enumerate().all(|(i, b)| {
            b.is_ascii_alphanumeric()
                || b == b'_'
                || b == b'-' && s.as_bytes().get(i + 1).is_some_and(u8::is_ascii_alphabetic)
        })
}
fn literal_matches_kind(lit: &str, kind: Kind<'_>) -> bool {
    match kind {
        Kind::Text => true,
        Kind::SafeInt => {
            let digits = lit.strip_prefix('-').unwrap_or(lit);
            !digits.is_empty()
                && digits.bytes().all(|b| b.is_ascii_digit())
                && lit
                    .parse::<i64>()
                    .is_ok_and(|n| n.unsigned_abs() <= SAFE_INT_MAX)
        }
        Kind::Uint => {
            !lit.is_empty() && lit.bytes().all(|b| b.is_ascii_digit()) && lit.parse::<u64>().is_ok()
        }
        Kind::SafeUint => {
            !lit.is_empty()
                && lit.bytes().all(|b| b.is_ascii_digit())
                && lit.parse::<u64>().is_ok_and(|n| n <= SAFE_INT_MAX)
        }
        Kind::Bool => matches!(lit, "true" | "false"),
        Kind::Enum(variants) => variants.contains(&lit),
    }
}

/// A route's path and parameter types, independent of its tab and parent.
#[derive(Clone, Copy)]
pub struct PathPattern<'a> {
    pub name: &'a str,
    pub pattern: &'a str,
    pub params: &'a [Param<'a>],
}

/// Check disjointness of declared open URL patterns in source order.
pub fn check_path_patterns(rows: &[PathPattern<'_>]) -> Result<(), Refusal> {
    index_patterns(rows, false, |row| *row, |_| true, |_, _, _| {})
}

/// Check plain open patterns when earlier literals reserve their exact paths.
pub fn check_reserved_path_patterns(rows: &[PathPattern<'_>]) -> Result<(), Refusal> {
    index_patterns(rows, true, |row| *row, |_| true, |_, _, _| {})
}

fn segment_overlaps(a: PathPattern<'_>, sx: &str, b: PathPattern<'_>, sy: &str) -> bool {
    match (sx.strip_prefix(':'), sy.strip_prefix(':')) {
        (None, None) => sx == sy,
        (Some(name), None) => a
            .params
            .iter()
            .find(|p| p.name == name)
            .is_none_or(|p| literal_matches_kind(sy, p.kind)),
        (None, Some(name)) => b
            .params
            .iter()
            .find(|p| p.name == name)
            .is_none_or(|p| literal_matches_kind(sx, p.kind)),
        (Some(na), Some(nb)) => match (
            a.params.iter().find(|p| p.name == na).map(|p| p.kind),
            b.params.iter().find(|p| p.name == nb).map(|p| p.kind),
        ) {
            (Some(Kind::Enum(va)), Some(Kind::Enum(vb))) => va.iter().any(|v| vb.contains(v)),
            _ => true,
        },
    }
}

fn invalid_table(name: &str) -> Refusal {
    refuse(
        Reason::Table,
        name,
        "declare unique, disjoint routes with valid typed parents and placements",
    )
}

fn check_static_paths(
    rows: &[Route<'_>],
    pages: &BTreeMap<&str, StaticPages>,
) -> Result<(), Refusal> {
    if pages.is_empty() {
        return Ok(());
    }
    let mut claimed = BTreeSet::new();
    for row in rows {
        let mut path: Vec<_> = parts(row.pattern).collect();
        if let Some(domain) = pages.get(row.name) {
            let mut captures = path.iter().enumerate().filter(|(_, s)| s.starts_with(':'));
            let Some((pos, _)) = captures.next() else {
                return Err(invalid_table(row.name));
            };
            if captures.next().is_some() {
                return Err(invalid_table(row.name));
            }
            for slug in domain.0.iter() {
                path[pos] = slug;
                if !claimed.insert(path.clone()) {
                    return Err(invalid_table(row.name));
                }
            }
        } else if !path.iter().any(|s| s.starts_with(':')) && !claimed.insert(path) {
            return Err(invalid_table(row.name));
        }
    }
    Ok(())
}

fn index_patterns<'a, T>(
    rows: &'a [T],
    reserve_literals: bool,
    pattern_of: impl Fn(&'a T) -> PathPattern<'a>,
    open: impl Fn(&T) -> bool,
    mut accepted: impl FnMut(usize, &[&'a str], usize),
) -> Result<(), Refusal> {
    let has_typed_params = rows
        .iter()
        .any(|r| pattern_of(r).params.iter().any(|p| p.kind != Kind::Text));
    let mut shapes = Shapes::default();
    for (i, item) in rows.iter().enumerate() {
        let row = pattern_of(item);
        if !row.pattern.starts_with('/') {
            return Err(invalid_table(row.name));
        }
        let pattern = parts(row.pattern).collect::<Vec<_>>();
        #[allow(unused_mut)]
        let mut visits = 0;
        let visit = || {
            #[cfg(debug_assertions)]
            {
                visits += 1;
            }
        };
        if open(item) && overlaps(&mut shapes, &pattern, visit) {
            let after_literals = reserve_literals && pattern.iter().any(|p| p.starts_with(':'));
            let truly_overlaps = (!after_literals && !has_typed_params)
                || rows[..i].iter().filter(|b| open(b)).any(|b| {
                    let b = pattern_of(b);
                    let y: Vec<_> = parts(b.pattern).collect();
                    (!after_literals || y.iter().any(|s| s.starts_with(':')))
                        && pattern.len() == y.len()
                        && pattern
                            .iter()
                            .zip(&y)
                            .all(|(sx, sy)| segment_overlaps(row, sx, b, sy))
                });
            if truly_overlaps {
                return Err(invalid_table(row.name));
            }
            let shape: Shape = pattern.iter().map(|part| !part.starts_with(':')).collect();
            let _ = insert(&mut shapes, &pattern, shape, || {});
        }
        accepted(i, &pattern, visits);
    }
    Ok(())
}

pub(crate) fn parts(pattern: &str) -> impl Iterator<Item = &str> {
    pattern[1..].split('/').filter(move |_| pattern != "/")
}
impl<'a> Routes<'a> {
    pub fn new(rows: &'a [Route<'a>]) -> Result<Self, Refusal> {
        Self::checked(rows, RouteIndex::default())
    }

    /// Build a table with finite domains for the named single-capture routes.
    pub fn with_static_pages(
        rows: &'a [Route<'a>],
        pages: impl IntoIterator<Item = (&'a str, StaticPages)>,
    ) -> Result<Self, Refusal> {
        Self::checked(
            rows,
            RouteIndex {
                pages: pages.into_iter().collect(),
                ..Default::default()
            },
        )
    }

    pub(crate) fn static_pages(&self, name: &str) -> Option<&StaticPages> {
        self.index.pages.get(name)
    }

    /// A table whose path lookups count the index nodes they visit, for development
    /// measurements. Ordinary tables do no counting.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn observed(rows: &'a [Route<'a>]) -> Result<Self, Refusal> {
        Self::observed_with_static_pages(rows, [])
    }

    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn observed_with_static_pages(
        rows: &'a [Route<'a>],
        pages: impl IntoIterator<Item = (&'a str, StaticPages)>,
    ) -> Result<Self, Refusal> {
        Self::checked(
            rows,
            RouteIndex {
                pages: pages.into_iter().collect(),
                lookup_visits: Some(Default::default()),
                ..Default::default()
            },
        )
    }

    /// A full literal path declared before a capture reserves that one URL.
    /// Both the lookup trie and a first-match browser codec select the literal.
    pub fn with_reserved_literals(rows: &'a [Route<'a>]) -> Result<Self, Refusal> {
        Self::checked(
            rows,
            RouteIndex {
                reserve_literals: true,
                ..Default::default()
            },
        )
    }

    fn checked(rows: &'a [Route<'a>], mut index: RouteIndex<'a>) -> Result<Self, Refusal> {
        for (i, row) in rows.iter().enumerate() {
            index.names.entry(row.name).or_insert(i);
        }
        let mut table = Self {
            rows,
            index: Arc::new(index),
        };
        for (i, row) in rows.iter().enumerate() {
            if !contract_identifier(row.name)
                || table.index.names.get(row.name) != Some(&i)
                || !row.pattern.starts_with('/')
            {
                return Err(invalid_table(row.name));
            }
            let mut params = BTreeSet::new();
            for p in row.params {
                if p.name.is_empty() || !params.insert(p.name) {
                    return Err(invalid_table(row.name));
                }
            }
            let mut captures = BTreeSet::new();
            for segment in parts(row.pattern) {
                if let Some(name) = segment.strip_prefix(':') {
                    if !name
                        .starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '_' | '$'))
                        || !name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_$".contains(&b))
                        || !captures.insert(name)
                        || !row.params.iter().any(|p| p.name == name && p.required)
                    {
                        return Err(invalid_table(row.name));
                    }
                } else if !identifier(segment.strip_prefix('_').unwrap_or(segment)) {
                    return Err(invalid_table(row.name));
                }
            }
            for p in row.params {
                if let Kind::Enum(variants) = p.kind {
                    if variants.is_empty()
                        || variants
                            .iter()
                            .enumerate()
                            .any(|(i, v)| v.is_empty() || variants[..i].contains(v))
                    {
                        return Err(invalid_table(row.name));
                    }
                }
            }
            if row
                .params
                .iter()
                .any(|p| p.name.starts_with('_') && !captures.contains(p.name))
            {
                return Err(invalid_table(row.name));
            }
            if row.places.is_empty() {
                return Err(invalid_table(row.name));
            }
            for (i, place) in row.places.iter().enumerate() {
                if row.places[..i].contains(place) {
                    return Err(invalid_table(row.name));
                }
                if let Place::Outlet(name) = place {
                    if !identifier(name) {
                        return Err(invalid_table(row.name));
                    }
                }
            }
            for (i, name) in row.outlets.iter().enumerate() {
                if !identifier(name) || row.outlets[..i].contains(name) {
                    return Err(invalid_table(row.name));
                }
            }
            for context in row.contexts {
                if !table.row(context)?.places.contains(&Place::Context) {
                    return Err(invalid_table(row.name));
                }
            }
            if let Some(context) = row.default_context {
                if !row.contexts.contains(&context)
                    || table.destination(context, BTreeMap::new()).is_err()
                {
                    return Err(invalid_table(row.name));
                }
            }
            let mut ancestor = row;
            let mut seen = BTreeSet::from([row.name]);
            while let Some(parent) = ancestor.parent {
                ancestor = table.row(parent)?;
                if !seen.insert(parent) || !ancestor.places.contains(&Place::Main) {
                    return Err(invalid_table(row.name));
                }
                for p in ancestor.params.iter().filter(|p| p.required) {
                    if !row
                        .params
                        .iter()
                        .any(|q| q.name == p.name && q.kind == p.kind && q.required)
                    {
                        return Err(invalid_table(row.name));
                    }
                }
            }
        }
        let index = Arc::get_mut(&mut table.index).unwrap();
        index.patterns.push(PatternNode::default());
        let pages = core::mem::take(&mut index.pages);
        check_static_paths(rows, &pages)?;
        index_patterns(
            rows,
            index.reserve_literals,
            |row| PathPattern {
                name: row.name,
                pattern: row.pattern,
                params: row.params,
            },
            |r| !pages.contains_key(r.name),
            |i, pattern, _visits| {
                #[cfg(debug_assertions)]
                {
                    index.validation_visits += _visits;
                }
                index.insert(pattern, i);
            },
        )?;
        index.pages = pages;
        Ok(table)
    }

    pub(crate) fn path_row(&self, segments: &[String]) -> Option<&'a Route<'a>> {
        let parts = segments.iter().map(String::as_str).collect::<Vec<_>>();
        #[cfg(debug_assertions)]
        if let Some(count) = &self.index.lookup_visits {
            let mut visits = 0;
            let row = self.index.find(self.rows, &parts, || visits += 1);
            count.fetch_add(visits, core::sync::atomic::Ordering::Relaxed);
            return row.map(|i| &self.rows[i]);
        }
        self.index
            .find(self.rows, &parts, || {})
            .map(|i| &self.rows[i])
    }

    /// Development counts of nodes visited by overlap checks and, on an observed table,
    /// path lookups.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn path_visits(&self) -> (usize, usize) {
        (
            self.index.validation_visits,
            self.index
                .lookup_visits
                .as_ref()
                .map_or(0, |count| count.load(core::sync::atomic::Ordering::Relaxed)),
        )
    }

    pub fn rows(&self) -> &'a [Route<'a>] {
        self.rows
    }
    pub fn row(&self, name: &str) -> Result<&'a Route<'a>, Refusal> {
        self.index
            .names
            .get(name)
            .map(|&i| &self.rows[i])
            .ok_or_else(|| {
                refuse(
                    Reason::UnknownRoute,
                    name,
                    "use a destination declared in the routes table",
                )
            })
    }
    pub fn destination(
        &self,
        route: &str,
        params: BTreeMap<String, Parameter>,
    ) -> Result<Destination, Refusal> {
        self.unshadowed_destination(route, params)?.ok_or_else(|| {
            refuse(
                Reason::UnknownRoute,
                route,
                "choose a path value that does not name a reserved literal",
            )
        })
    }

    /// A shadowed ancestor is omitted from a longer path's cold stack.
    pub(crate) fn unshadowed_destination(
        &self,
        route: &str,
        params: BTreeMap<String, Parameter>,
    ) -> Result<Option<Destination>, Refusal> {
        let row = self.row(route)?;
        for (name, value) in &params {
            let p = row.params.iter().find(|p| p.name == name).ok_or_else(|| {
                refuse(
                    Reason::UnknownParameter,
                    name,
                    "declare the parameter on this destination",
                )
            })?;
            if !value.matches_kind(p.kind) {
                return Err(refuse(
                    Reason::Type,
                    name,
                    "supply the declared parameter type",
                ));
            }
            if let Parameter::SafeUint(n) = value {
                if *n > SAFE_INT_MAX {
                    return Err(refuse(
                        Reason::Type,
                        name,
                        "use an exact binary64 unsigned integer (0..=9007199254740991)",
                    ));
                }
            }
            if let Parameter::SafeInt(n) = value {
                if !(*n >= SAFE_INT_MIN && *n <= SAFE_INT_MAX as i64) {
                    return Err(refuse(
                        Reason::Type,
                        name,
                        "use an exact binary64 signed integer (-9007199254740991..=9007199254740991)",
                    ));
                }
            }
            if let Parameter::Text(s) = value {
                if parts(row.pattern).any(|s| s.strip_prefix(':') == Some(name))
                    && !valid_path_text(s)
                {
                    return Err(refuse(
                        Reason::Type,
                        name,
                        "use a non-empty, non-dot path segment without separators",
                    ));
                }
            }
        }
        for p in row.params.iter().filter(|p| p.required) {
            if !params.contains_key(p.name) {
                return Err(refuse(
                    Reason::Missing,
                    p.name,
                    "supply the required typed parameter",
                ));
            }
        }
        if let Some(pages) = self.static_pages(row.name) {
            for capture in parts(row.pattern).filter_map(|s| s.strip_prefix(':')) {
                if !params
                    .get(capture)
                    .is_some_and(|v| pages.contains(&v.spelling()))
                {
                    return Err(refuse(
                        Reason::UnknownRoute,
                        row.name,
                        "use a declared static page",
                    ));
                }
            }
        }
        if self.index.reserve_literals && row.pattern.contains(':') {
            let segments = parts(row.pattern)
                .map(|part| match part.strip_prefix(':') {
                    Some(name) => params[name].spelling(),
                    None => part.to_owned(),
                })
                .collect::<Vec<_>>();
            if self
                .path_row(&segments)
                .is_some_and(|owner| owner.name != route)
            {
                return Ok(None);
            }
        }
        Ok(Some(Destination {
            route: route.to_owned(),
            params,
        }))
    }
    /// Construction canonicalizes an explicitly supplied, empty default context to None.
    pub fn location(
        &self,
        destination: Destination,
        mut context: Option<Destination>,
        outlets: BTreeMap<String, Location>,
    ) -> Result<Location, Refusal> {
        let row = self.row(destination.route())?;
        if context
            .as_ref()
            .is_some_and(|c| Some(c.route()) == row.default_context && c.params.is_empty())
        {
            context = None;
        }
        let value = Location {
            destination,
            context,
            outlets,
            fragment: None,
        };
        self.validate(&value)?;
        Ok(value)
    }
    pub fn validate(&self, value: &Location) -> Result<(), Refusal> {
        self.validate_at(value, 0, &mut 0, Place::Main)
    }
    pub(crate) fn validate_at(
        &self,
        v: &Location,
        depth: usize,
        count: &mut usize,
        place: Place,
    ) -> Result<(), Refusal> {
        *count += 1 + usize::from(v.context.is_some());
        if depth >= MAX_DEPTH || *count > MAX_NODES {
            return Err(refuse(
                Reason::Limit,
                "location tree",
                "reduce nesting below 8 levels and size to 64 destinations",
            ));
        }
        let row = self.row(v.destination.route())?;
        self.destination(v.destination.route(), v.destination.params.clone())?;
        // Inherited arguments must also satisfy every ancestor's path constraints.
        self.declared_chain(v)?;
        if !row.places.contains(&place) {
            return Err(refuse(
                Reason::Placement,
                row.name,
                "use a declared placement for this destination",
            ));
        }
        if let Some(c) = &v.context {
            self.destination(c.route(), c.params.clone())?;
            if !row.contexts.contains(&c.route())
                || !self.row(c.route())?.places.contains(&Place::Context)
            {
                return Err(refuse(
                    Reason::Placement,
                    c.route(),
                    "choose a context allowed by the destination",
                ));
            }
            if Some(c.route()) == row.default_context && c.params.is_empty() {
                return Err(refuse(
                    Reason::Syntax,
                    c.route(),
                    "omit the implied context",
                ));
            }
        }
        for (name, child) in &v.outlets {
            let declared = row.outlets.iter().find(|n| **n == name).ok_or_else(|| {
                refuse(
                    Reason::Placement,
                    name,
                    "declare this outlet on its owning destination",
                )
            })?;
            self.validate_at(child, depth + 1, count, Place::Outlet(declared))?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn overlapping_patterns_refuse_the_later_row_in_either_order() {
    let rows = [("one", "/fixed/:id"), ("two", "/:id/fixed")].map(|(name, pattern)| Route {
        name,
        pattern,
        params: &[Param {
            name: "id",
            kind: Kind::Text,
            required: true,
        }],
        places: &[Place::Main],
        contexts: &[],
        default_context: None,
        outlets: &[],
        parent: None,
        presentation: Presentation::Column,
    });
    for pair in [rows.clone(), [rows[1].clone(), rows[0].clone()]] {
        let error = Routes::new(&pair).unwrap_err();
        assert_eq!(error.reason, Reason::Table);
        assert_eq!(error.detail, pair[1].name);
    }
}

#[cfg(test)]
#[test]
fn disjoint_enum_captures_and_literal_backtracking_both_match() {
    let enum_rows = [
        Route {
            name: "by_status",
            pattern: "/items/:status",
            params: &[Param {
                name: "status",
                kind: Kind::Enum(&["open", "closed"]),
                required: true,
            }],
            places: &[Place::Main],
            contexts: &[],
            default_context: None,
            outlets: &[],
            parent: None,
            presentation: Presentation::Column,
        },
        Route {
            name: "by_kind",
            pattern: "/items/:kind",
            params: &[Param {
                name: "kind",
                kind: Kind::Enum(&["book", "pen"]),
                required: true,
            }],
            places: &[Place::Main],
            contexts: &[],
            default_context: None,
            outlets: &[],
            parent: None,
            presentation: Presentation::Column,
        },
    ];
    let table = Routes::new(&enum_rows).unwrap();
    let open = table.open("/items/open").unwrap();
    assert_eq!(open.destination().route(), "by_status");
    assert_eq!(
        open.destination().params().get("status"),
        Some(&Parameter::Enum("open".into()))
    );
    let book = table.open("/items/book").unwrap();
    assert_eq!(book.destination().route(), "by_kind");
    assert_eq!(
        book.destination().params().get("kind"),
        Some(&Parameter::Enum("book".into()))
    );
    assert_eq!(table.open("/items/other").unwrap_err().reason, Reason::Type);

    let bt_rows = [
        Route {
            name: "text_x",
            pattern: "/:a/x",
            params: &[Param {
                name: "a",
                kind: Kind::Text,
                required: true,
            }],
            places: &[Place::Main],
            contexts: &[],
            default_context: None,
            outlets: &[],
            parent: None,
            presentation: Presentation::Column,
        },
        Route {
            name: "foo_bool",
            pattern: "/foo/:b",
            params: &[Param {
                name: "b",
                kind: Kind::Bool,
                required: true,
            }],
            places: &[Place::Main],
            contexts: &[],
            default_context: None,
            outlets: &[],
            parent: None,
            presentation: Presentation::Column,
        },
    ];
    let bt_table = Routes::new(&bt_rows).unwrap();
    let hit = bt_table.open("/foo/x").unwrap();
    assert_eq!(hit.destination().route(), "text_x");
    assert_eq!(
        hit.destination().params().get("a"),
        Some(&Parameter::Text("foo".into()))
    );
    let bool_hit = bt_table.open("/foo/true").unwrap();
    assert_eq!(bool_hit.destination().route(), "foo_bool");
    assert_eq!(
        bool_hit.destination().params().get("b"),
        Some(&Parameter::Bool(true))
    );
}

#[cfg(all(test, debug_assertions))]
fn typed_rows<'a>(declared: &'a [(String, String)], captured: &'a [Param<'a>]) -> Vec<Route<'a>> {
    declared
        .iter()
        .map(|(name, pattern)| Route {
            name,
            pattern,
            params: if pattern.contains(':') { captured } else { &[] },
            places: &[Place::Main],
            contexts: &[],
            default_context: None,
            outlets: &[],
            parent: None,
            presentation: Presentation::Column,
        })
        .collect()
}

#[cfg(all(test, debug_assertions))]
const ID: [Param<'static>; 1] = [Param {
    name: "id",
    kind: Kind::Text,
    required: true,
}];

#[cfg(all(test, debug_assertions))]
#[test]
fn seeded_path_index_work_refuses_pair_and_row_scans() {
    for count in [8, 64, 512] {
        let declared = (0..count)
            .map(|i| (format!("r{i}"), format!("/r{i}/:id")))
            .collect::<Vec<_>>();
        let rows = typed_rows(&declared, &ID);
        let start = std::time::Instant::now();
        let table = Routes::observed(&rows).unwrap();
        for (name, _) in &declared {
            let opened = table.open(&format!("/{name}/value")).unwrap();
            assert_eq!(opened.destination().route(), name);
        }
        let bounded = |(overlap, open)| overlap <= 3 * count && open <= 3 * count;
        let indexed = table.path_visits();
        assert!(bounded(indexed), "{count} routes visited {indexed:?}");
        println!(
            "{count} typed routes visited {indexed:?} in {:?}",
            start.elapsed()
        );

        let (mut pair_visits, mut row_visits) = (0, 0);
        for (i, row) in rows.iter().enumerate() {
            for other in &rows[..i] {
                pair_visits += 1;
                let overlap = parts(row.pattern)
                    .zip(parts(other.pattern))
                    .all(|(a, b)| a == b || a.starts_with(':') || b.starts_with(':'));
                assert!(!overlap);
            }
            let found = rows
                .iter()
                .find(|other| {
                    row_visits += 1;
                    parts(other.pattern).next() == Some(row.name)
                })
                .unwrap();
            assert_eq!(found.name, row.name);
        }
        assert!(!bounded((pair_visits, indexed.1)));
        assert!(!bounded((indexed.0, row_visits)));
        println!(
            "{count} typed routes refused {pair_visits} pair visits and {row_visits} row visits"
        );
    }
}

/// The pattern walk that follows every child at a capture, which this table replaced.
#[cfg(all(test, debug_assertions))]
fn expanded_overlap_visits(rows: &[Route<'_>]) -> usize {
    let mut index = RouteIndex::default();
    index.patterns.push(PatternNode::default());
    let mut visits = 0;
    for (i, row) in rows.iter().enumerate() {
        let parts = parts(row.pattern).collect::<Vec<_>>();
        let mut pending = vec![(0, 0)];
        while let Some((id, depth)) = pending.pop() {
            visits += 1;
            let node = &index.patterns[id];
            let Some(&part) = parts.get(depth) else {
                assert!(node.rows.is_empty(), "disjoint fixture");
                continue;
            };
            if part.starts_with(':') {
                pending.extend(node.children.values().map(|&id| (id, depth + 1)));
            } else {
                pending.extend(node.children.get(":").map(|&id| (id, depth + 1)));
                pending.extend(node.children.get(part).map(|&id| (id, depth + 1)));
            }
        }
        index.insert(&parts, i);
    }
    visits
}

#[cfg(all(test, debug_assertions))]
#[test]
fn disjoint_shapes_check_overlap_once_per_shape_in_either_order() {
    for count in [8, 64, 512] {
        let half = count / 2;
        let literal = (0..half).map(|i| (format!("a{i}"), format!("/a{i}/left")));
        let captured = (0..half).map(|i| (format!("b{i}"), format!("/:id/b{i}")));
        let orders = [
            literal.clone().chain(captured.clone()).collect::<Vec<_>>(),
            captured.chain(literal).collect::<Vec<_>>(),
        ];
        for (order, declared) in orders.iter().enumerate() {
            let rows = typed_rows(declared, &ID);
            let table = Routes::observed(&rows).unwrap();
            for (name, pattern) in declared {
                let url = pattern.replace(":id", "x");
                assert_eq!(table.open(&url).unwrap().destination().route(), name);
            }
            let (overlap, lookups) = table.path_visits();
            println!(
                "{count} disjoint routes from {}: {overlap} overlap and {lookups} lookup visits",
                declared[0].1
            );
            assert!(overlap <= 4 * count && lookups <= 4 * count);
            let ordinary = Routes::new(&rows).unwrap();
            for (_, pattern) in declared {
                ordinary.open(&pattern.replace(":id", "x")).unwrap();
            }
            assert_eq!(ordinary.path_visits(), (overlap, 0));
            let seed = expanded_overlap_visits(&rows);
            println!("{count} disjoint routes: the capture walk visits {seed}");
            // Literal rows first leave every capture to expand all of them.
            if count == 512 && order == 0 {
                assert!(seed > 4 * count, "the seed must exceed the bound");
            }
        }
    }
}

/// Visits of the shape-group check this index replaced: every earlier shape of a
/// pattern's length, whatever its literals.
#[cfg(all(test, debug_assertions))]
fn every_shape_visits(rows: &[Route<'_>]) -> usize {
    let mut seen = BTreeSet::new();
    let mut visits = 0;
    for row in rows {
        let parts = parts(row.pattern).collect::<Vec<_>>();
        let shape: Shape = parts.iter().map(|part| !part.starts_with(':')).collect();
        visits += seen
            .iter()
            .filter(|(length, _)| *length == parts.len())
            .count();
        seen.insert((parts.len(), shape));
    }
    visits
}

/// Visits of a selection that walks each literal position's candidate shapes to count them,
/// which the stored lengths replaced: the overlap check's own visits plus every shape the
/// walk passes.
#[cfg(all(test, debug_assertions))]
fn walked_selection_visits(rows: &[Route<'_>]) -> usize {
    let mut shapes = Shapes::default();
    let visits = core::cell::Cell::new(0);
    let visit = || visits.set(visits.get() + 1);
    for row in rows {
        let parts = parts(row.pattern).collect::<Vec<_>>();
        let length = parts.len();
        for at in (0..length).filter(|&at| !parts[at].starts_with(':')) {
            candidates(&shapes, length, at, parts[at], &visit).for_each(drop);
        }
        assert!(!overlaps(&mut shapes, &parts, visit));
    }
    visits.get()
}

#[cfg(all(test, debug_assertions))]
#[test]
fn disjoint_first_segments_skip_every_other_shape() {
    use std::fmt::Write;
    let names = (1..=9).map(|k| format!("c{k}")).collect::<Vec<_>>();
    for count in [8, 64, 512] {
        // Each route has its own shape after a first segment no other route shares.
        let declared = (0..count)
            .map(|i: usize| {
                let mut pattern = format!("/r{i}");
                for k in 1..=9 {
                    if i >> (k - 1) & 1 == 1 {
                        write!(pattern, "/:c{k}").unwrap();
                    } else {
                        write!(pattern, "/s{k}").unwrap();
                    }
                }
                (format!("r{i}"), pattern)
            })
            .collect::<Vec<_>>();
        let params = (0..count)
            .map(|i| {
                (1..=9)
                    .filter(|k| i >> (k - 1) & 1 == 1)
                    .map(|k| Param {
                        name: &names[k - 1],
                        kind: Kind::Text,
                        required: true,
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let rows = typed_rows(&declared, &[])
            .into_iter()
            .zip(&params)
            .map(|(row, params)| Route { params, ..row })
            .collect::<Vec<_>>();
        let table = Routes::observed(&rows).unwrap();
        for (name, pattern) in &declared {
            let url = pattern
                .split('/')
                .map(|part| if part.starts_with(':') { "x" } else { part })
                .collect::<Vec<_>>()
                .join("/");
            assert_eq!(table.open(&url).unwrap().destination().route(), name);
        }
        let (overlap, lookups) = table.path_visits();
        let seed = every_shape_visits(&rows);
        let walked = walked_selection_visits(&rows);
        println!("{count} disjoint first segments: {overlap} overlap and {lookups} lookup visits; every shape: {seed}; walked selection: {walked}");
        // Choosing a position reads one pair of stored lengths per literal segment, ten at
        // most here; a first segment no other route holds leaves no shape to compare. A
        // lookup visits the root and one node per segment, eleven here.
        let literals = declared
            .iter()
            .map(|(_, pattern)| pattern.split('/').filter(|p| p.starts_with(['r', 's'])))
            .map(Iterator::count)
            .sum::<usize>();
        assert_eq!(overlap, literals);
        assert!(overlap <= 14 * count && lookups <= 11 * count);
        if count == 512 {
            assert_eq!(seed, 130_816);
            assert!(seed > 14 * count, "the seed must exceed the bound");
        }
        if count >= 64 {
            assert!(
                walked > 14 * count,
                "the walked selection must exceed the bound"
            );
        }
    }
}
