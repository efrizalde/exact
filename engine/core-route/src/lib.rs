#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]
//! The format's positional Router, Tab, Entry and Params values at the
//! boundary to the pure route operations.
extern crate alloc;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
pub(crate) mod no_std_prelude {
    pub use alloc::{
        borrow::ToOwned,
        boxed::Box,
        format,
        string::{String, ToString},
        vec,
        vec::Vec,
    };
}
use alloc::borrow::Cow;
use alloc::collections::BTreeSet;
use alloc::rc::Rc;
use core::cell::{Cell, RefCell};
use exact_plan::{Plan, RoutePresentation, Value};
pub use exact_route::{
    active_split_layout, compute_column_rects, encode_uri_component, open,
    project_stacks_for_viewport, project_stacks_with_presentation_requests, replace_entity, reset,
    top, ActiveSplitLayout, ColumnRect, Entry, HingeRect, Router, SplitSpec, StackPresentation,
    Table, ViewportGeometry, WidthClass, PLACEHOLDER_VISIT_BIT,
};
use exact_route::{loc, Tab};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use no_std_prelude::*;

/// Admit a document load or restore from outside the app on the web.
/// A fragment belongs to the browser and is not passed here; supply the path and query.
pub fn web_entry_url(plan: &Plan, raw: &str) -> Result<String, exact_location::Refusal> {
    let filtered = exact_location::web_entry_query(raw, |name| {
        plan.query_params.iter().any(|q| plan.str(q.name) == name)
    })?;
    canonical_url(plan, Some(&filtered))
}

/// Canonicalize a route URL against the plan's declared router table.
/// `None` validates the plan's table at construction; `Some` opens a URL.
pub fn canonical_url(plan: &Plan, raw: Option<&str>) -> Result<String, exact_location::Refusal> {
    use loc::{canonical_resolved, undeclared, Declared, Redirect};
    let mut ty = plan.slot(plan.router.ok_or_else(undeclared)?).ty;
    for name in ["tabs", "stack", "params"] {
        ty = plan
            .type_(ty)
            .fields
            .iter()
            .map(|id| plan.field(id))
            .find(|f| plan.str(f.name) == name)
            .ok_or_else(undeclared)?
            .ty;
        if name != "params" {
            ty = plan.type_(ty).elem.ok_or_else(undeclared)?;
        }
    }
    let params: Vec<_> = plan
        .type_(ty)
        .fields
        .iter()
        .map(|f| plan.str(plan.field(f).name))
        .collect();
    let queries: Vec<_> = plan.query_params.iter().map(|q| plan.str(q.name)).collect();
    let rows: Vec<_> = plan
        .routes
        .iter()
        .map(|r| Declared {
            name: plan.str(r.name),
            pattern: plan.str(r.pattern),
            parent: r.parent.map(|p| p.0 as usize),
            tab: r.tab,
            notfound: r.notfound,
            pages: plan.route_static_pages(r).map(loc::StaticPages::new),
        })
        .collect();
    let enums = enum_lists(plan);
    let typed: Vec<_> = typed_params(plan, &enums).collect();
    let maps: Vec<Vec<_>> = plan
        .redirects
        .iter()
        .map(|r| parse_param_map(plan.str(r.param_map)).collect())
        .collect();
    let redirects: Vec<_> = plan
        .redirects
        .iter()
        .zip(&maps)
        .filter_map(|(r, param_map)| {
            let target = plan.routes.get(r.to_route.0 as usize)?;
            Some(Redirect {
                from_pattern: plan.str(r.from_pattern),
                to_route: plan.str(target.name),
                param_map,
                status: r.status as u16,
            })
        })
        .collect();
    canonical_resolved(&rows, &params, &queries, &typed, &redirects, true, raw)
}

fn param_kind<'a>(
    kind: exact_plan::RouteParamKind,
    variants: &'a [&'a str],
) -> exact_location::Kind<'a> {
    use exact_location::Kind;
    match kind {
        exact_plan::RouteParamKind::Text => Kind::Text,
        exact_plan::RouteParamKind::SafeUint => Kind::SafeUint,
        exact_plan::RouteParamKind::SafeInt => Kind::SafeInt,
        exact_plan::RouteParamKind::Bool => Kind::Bool,
        exact_plan::RouteParamKind::Enum => Kind::Enum(variants),
    }
}

fn parse_param_map(raw: &str) -> impl Iterator<Item = (&str, &str)> {
    raw.split(',')
        .filter(|s| !s.is_empty())
        .filter_map(|pair| pair.split_once('='))
}

fn enum_lists(plan: &Plan) -> Vec<Vec<&str>> {
    plan.route_params
        .iter()
        .map(|p| {
            let r = plan.str(p.enum_values);
            (!r.is_empty())
                .then(|| r.split(',').collect())
                .unwrap_or_default()
        })
        .collect()
}

fn typed_params<'a>(
    plan: &'a Plan,
    enums: &'a [Vec<&'a str>],
) -> impl Iterator<Item = loc::DeclaredParam<'a>> + 'a {
    plan.route_params.iter().zip(enums).map(move |(p, v)| {
        let def = plan.str(p.default_value);
        loc::DeclaredParam {
            route_index: p.route.0 as usize,
            name: plan.str(p.name),
            kind: param_kind(p.kind, v),
            required: p.required,
            identity: p.identity,
            default_value: (!def.is_empty()).then_some(def),
        }
    })
}

/// Validate the open route patterns in a plan whose enumerated pages have already
/// been checked against their concrete output paths (LLP 1235 D1).
pub fn check_open_patterns(plan: &Plan) -> Result<(), exact_location::Refusal> {
    let enums = enum_lists(plan);
    let mut params = vec![Vec::new(); plan.routes.len()];
    for p in typed_params(plan, &enums) {
        let route = params.get_mut(p.route_index).ok_or_else(loc::undeclared)?;
        route.push(loc::Param {
            name: p.name,
            kind: p.kind,
            required: p.required,
        });
    }
    let mut patterns = Vec::new();
    for (r, params) in plan.routes.iter().zip(&params) {
        if !r.notfound && plan.str(r.pages) != exact_plan::STATIC_PAGES {
            patterns.push(loc::PathPattern {
                name: plan.str(r.name),
                pattern: plan.str(r.pattern),
                params,
            });
        }
    }
    loc::check_path_patterns(&patterns)
}

#[derive(Clone, Debug)]
struct StoredRedirect {
    from_pattern: String,
    to_route: String,
    param_map: String,
    status: u16,
}

#[derive(Clone, Debug)]
struct StoredTypedParam {
    route_index: usize,
    name: String,
    kind: exact_plan::RouteParamKind,
    enum_values: String,
    required: bool,
    identity: bool,
    default_value: Option<String>,
}

type DeclaredArgs<'a> = (
    &'a [loc::Declared<'a>],
    &'a [&'a str],
    &'a [&'a str],
    &'a [loc::DeclaredParam<'a>],
    &'a [loc::Redirect<'a>],
    &'a [loc::WindowPolicy],
);

pub struct Routes {
    pub table: exact_route::CheckedTable,
    names: Vec<String>,
    param_order: Vec<usize>,
    queries: Vec<String>,
    typed_params: Vec<StoredTypedParam>,
    presentations: Vec<StackPresentation>,
    splits: Vec<SplitSpec>,
    window_policies: Vec<exact_route::loc::WindowPolicy>,
    detents: Vec<String>,
    identity_queries: Vec<String>,
    redirects: Vec<StoredRedirect>,
    refused: Option<String>,
    rooted: bool,
    location_valid: Cell<bool>,
    /// The router value last read, one allocation, and what it read as. A turn reads its
    /// router once for the step, once for each admission, once for each `top` or `stack`
    /// a binding calls and once for the projection, and matches every visit each time.
    last: RefCell<Option<Read>>,
}
/// The selected tab's stack, and how many visits the tabs before it hold.
pub struct Selected<'a> {
    before: usize,
    stack: &'a [Value],
}
impl<'a> Selected<'a> {
    /// The visits over the one that `order` numbers among the visits of every tab, or none
    /// where it is not on this stack.
    pub fn over(&self, order: u32) -> Option<impl Iterator<Item = u64> + 'a> {
        let at = (order as usize).checked_sub(self.before)?;
        let over = self.stack.get(at + 1..)?;
        Some(
            over.iter()
                .filter_map(|visit| integer(fields(visit)?.first()?)),
        )
    }
}
/// A router value's reading and, once a caller has asked, its top visit's spelling.
struct Read {
    value: Value,
    router: Option<Rc<Router>>,
    spelling: Option<Option<String>>,
}
/// One record allocation: what it holds cannot have changed.
fn same(a: &Value, b: &Value) -> bool {
    matches!((a, b), (Value::Record(a), Value::Record(b)) if exact_plan::Items::ptr_eq(a, b))
}
pub fn route_table(p: &Plan) -> Table {
    Table {
        routes: p
            .routes
            .iter()
            .map(|r| exact_route::Route {
                name: p.str(r.name).into(),
                pattern: p.str(r.pattern).into(),
                parent: r.parent.map(|id| id.0 as usize),
                tab: r.tab,
                notfound: r.notfound,
                allowed_values: p.route_static_pages(r),
            })
            .collect(),
    }
}

impl Routes {
    pub fn new(p: &Plan) -> Result<Self, String> {
        Self::with_index(p, p.routes.len() > 4)
    }

    pub fn with_index(p: &Plan, indexed: bool) -> Result<Self, String> {
        let table =
            exact_route::CheckedTable::new(route_table(p), indexed).map_err(|e| e.message)?;
        let names: Vec<String> = table.param_names().into_iter().map(str::to_owned).collect();
        let mut param_order: Vec<usize> = (0..names.len()).collect();
        param_order.sort_by(|&a, &b| names[a].cmp(&names[b]));
        let queries = p
            .query_params
            .iter()
            .map(|q| p.str(q.name).to_owned())
            .collect();
        let mut typed_params = Vec::with_capacity(p.route_params.len());
        let mut identity_queries = Vec::new();
        for rp in &p.route_params {
            let (raw_enum, raw_default) = (p.str(rp.enum_values), p.str(rp.default_value));
            let name = p.str(rp.name);
            if rp.is_query && rp.identity && !identity_queries.iter().any(|n| n == name) {
                identity_queries.push(name.to_owned());
            }
            typed_params.push(StoredTypedParam {
                route_index: rp.route.0 as usize,
                name: name.to_owned(),
                kind: rp.kind,
                enum_values: raw_enum.to_owned(),
                required: rp.required,
                identity: rp.identity,
                default_value: (!raw_default.is_empty()).then(|| raw_default.to_owned()),
            });
        }
        let mut presentations = Vec::with_capacity(p.routes.len());
        let mut detents = Vec::with_capacity(p.routes.len());
        for r in &p.routes {
            presentations.push(match r.presentation {
                RoutePresentation::Push => StackPresentation::Push,
                RoutePresentation::Sheet => StackPresentation::Sheet,
                RoutePresentation::FullScreen => StackPresentation::FullScreen,
                RoutePresentation::ModalOnCompact => StackPresentation::ModalOnCompact,
            });
            detents.push(p.str(r.detents).to_owned());
        }
        let splits = p
            .route_splits
            .iter()
            .map(|s| SplitSpec {
                route: s.route.0 as usize,
                width: s.width,
                min_width: s.min_width,
            })
            .collect();
        let mut window_policies = alloc::vec![loc::WindowPolicy::Current; p.routes.len()];
        for w in &p.route_windows {
            if let Some(slot) = window_policies.get_mut(w.route.0 as usize) {
                *slot = loc::WindowPolicy::from_u32(w.policy);
            }
        }
        let mut redirects = Vec::with_capacity(p.redirects.len());
        for rd in &p.redirects {
            if let Some(target) = p.routes.get(rd.to_route.0 as usize) {
                redirects.push(StoredRedirect {
                    from_pattern: p.str(rd.from_pattern).to_owned(),
                    to_route: p.str(target.name).to_owned(),
                    param_map: p.str(rd.param_map).to_owned(),
                    status: rd.status as u16,
                });
            }
        }
        let routes = Self {
            table,
            names,
            param_order,
            queries,
            typed_params,
            presentations,
            splits,
            window_policies,
            detents,
            identity_queries,
            redirects,
            refused: None,
            rooted: false,
            location_valid: Cell::new(false),
            last: RefCell::new(None),
        };
        routes.check_shape(p)?;
        Ok(routes)
    }

    /// Declared route stack presentations in `table.routes` order (`LLP 1209` D2/D3).
    pub fn presentations(&self) -> &[StackPresentation] {
        &self.presentations
    }

    /// Static adaptive split definitions declared on parent routes (`LLP 1212.000` D2).
    pub fn splits(&self) -> &[SplitSpec] {
        &self.splits
    }

    /// Per-route inbound window targeting policies aligned with `table.routes` (`LLP 1212.000` D3).
    pub fn window_policies(&self) -> &[exact_route::loc::WindowPolicy] {
        &self.window_policies
    }

    fn with_redirects<T>(&self, f: impl FnOnce(&[loc::Redirect<'_>]) -> T) -> T {
        let maps: Vec<Vec<_>> = self
            .redirects
            .iter()
            .map(|r| parse_param_map(&r.param_map).collect())
            .collect();
        let rules: Vec<_> = self
            .redirects
            .iter()
            .zip(&maps)
            .map(|(r, param_map)| loc::Redirect {
                from_pattern: &r.from_pattern,
                to_route: &r.to_route,
                param_map,
                status: r.status,
            })
            .collect();
        f(&rules)
    }

    fn with_declared<T>(
        &self,
        subset: Option<&[usize]>,
        f: impl FnOnce(DeclaredArgs<'_>) -> T,
    ) -> T {
        let pos_of = |i| subset.map_or(Some(i), |s| s.iter().position(|&x| x == i));
        let row = |idx: usize| {
            let r = &self.table.routes[idx];
            loc::Declared {
                name: &r.name,
                pattern: &r.pattern,
                parent: r.parent.and_then(pos_of),
                tab: r.tab,
                notfound: r.notfound,
                pages: r.allowed_values.clone().map(loc::StaticPages::new),
            }
        };
        let rows: Vec<_> = match subset {
            Some(s) => s.iter().copied().map(row).collect(),
            None => (0..self.table.routes.len()).map(row).collect(),
        };
        let params: Vec<_> = self.names.iter().map(String::as_str).collect();
        let queries: Vec<_> = self.queries.iter().map(String::as_str).collect();
        let (mut kept, mut enums) = (Vec::new(), Vec::new());
        for tp in &self.typed_params {
            if let Some(route_index) = pos_of(tp.route_index) {
                kept.push((route_index, tp));
                let v = if tp.enum_values.is_empty() {
                    Vec::new()
                } else {
                    tp.enum_values.split(',').collect()
                };
                enums.push(v);
            }
        }
        let mut typed = Vec::with_capacity(kept.len());
        for (&(route_index, tp), v) in kept.iter().zip(&enums) {
            typed.push(loc::DeclaredParam {
                route_index,
                name: &tp.name,
                kind: param_kind(tp.kind, v),
                required: tp.required,
                identity: tp.identity,
                default_value: tp.default_value.as_deref(),
            });
        }
        if let Some(s) = subset {
            let pol: Vec<_> = s
                .iter()
                .map(|&i| self.window_policies.get(i).copied().unwrap_or_default())
                .collect();
            f((&rows, &params, &queries, &typed, &[], &pol))
        } else {
            self.with_redirects(|rd| {
                f((&rows, &params, &queries, &typed, rd, &self.window_policies))
            })
        }
    }

    fn fast_chain<'a>(&self, raw: &'a str) -> Option<(Cow<'a, str>, Vec<usize>)> {
        if raw.contains("_context") || raw.contains("_outlet.") {
            return None;
        }
        let candidate = if self.redirects.is_empty() {
            Cow::Borrowed(raw)
        } else {
            let (out, _) = self
                .with_redirects(|rules| {
                    loc::RedirectTable::rewrite(rules, raw, |name| {
                        let i = self.table.index_named(name).ok_or_else(loc::undeclared)?;
                        Ok(self.table.routes[i].pattern.as_str())
                    })
                })
                .ok()?;
            Cow::Owned(out)
        };
        let path = candidate.split(['#', '?']).next().unwrap_or("");
        if !is_fast_path(path) {
            return None;
        }
        let idx = self
            .table
            .index_named(&self.table.matches_pattern(path)?.name)?;
        // CheckedTable has already rejected cyclic and missing parents.
        let (mut cur, mut chain) = (Some(idx), Vec::new());
        while let Some(i) = cur {
            chain.push(i);
            cur = self.table.routes[i].parent;
        }
        chain.reverse();
        Some((candidate, chain))
    }

    fn eval_url<T>(
        &self,
        raw: &str,
        eval: impl Fn(DeclaredArgs<'_>, &str) -> Result<T, loc::Refusal>,
    ) -> Result<T, String> {
        if self.location_valid.get() {
            if let Some((candidate, chain)) = self.fast_chain(raw) {
                if let Ok(value) = self.with_declared(Some(&chain), |args| eval(args, &candidate)) {
                    return Ok(value);
                }
            }
        }
        // The first successful full lookup also validates the declarations. A
        // refused URL alone tells us nothing about the rest of the table.
        let value = self
            .with_declared(None, |args| eval(args, raw))
            .map_err(|e| e.to_string())?;
        self.location_valid.set(true);
        Ok(value)
    }

    /// Resolve static redirects and validate/canonicalize `raw` (`LLP 1212.000` D3 pre-commit check).
    pub fn canonical_url(&self, raw: &str) -> Result<String, String> {
        self.eval_url(raw, |(r, p, q, t, rd, _), url| {
            loc::canonical_resolved(r, p, q, t, rd, true, Some(url))
        })
    }

    /// Compute canonical `targetContentIdentifier` for `raw` using the route's declared
    /// `window=` policy or an explicit `reuse_override` (`LLP 1212.000` D3).
    pub fn entity_key(
        &self,
        raw: &str,
        reuse_override: Option<bool>,
        webpage_origin: Option<&str>,
    ) -> Result<Option<String>, String> {
        if reuse_override == Some(false) {
            return Ok(None);
        }
        self.eval_url(raw, |(r, p, q, t, rd, policies), url| {
            if reuse_override == Some(true) {
                loc::canonical_entity_key_for_policy(
                    r,
                    p,
                    q,
                    t,
                    rd,
                    loc::WindowPolicy::Reuse,
                    webpage_origin,
                    url,
                )
            } else {
                loc::canonical_entity_key(r, p, q, t, rd, policies, webpage_origin, url)
            }
        })
    }

    /// Declared static sheet detents string for route index `route_idx` (`LLP 1209` D3).
    pub fn detents(&self, route_idx: usize) -> &str {
        self.detents.get(route_idx).map_or("", String::as_str)
    }

    /// Query parameter names declared as entity-identity keys for `replace_entity` (`LLP 1209` D1/D2).
    pub fn identity_queries(&self) -> &[String] {
        &self.identity_queries
    }

    /// Resolve single-hop static redirects through `exact_location::RedirectTable`
    /// (decoding, `.`/`..` refusal, escaping, and typed canonicalization; LLP 1212 D1).
    pub fn resolve_redirect(&self, raw: &str) -> String {
        if self.redirects.is_empty() {
            return raw.to_owned();
        }
        self.canonical_url(raw).unwrap_or_else(|_| raw.to_owned())
    }
    fn check_shape(&self, p: &Plan) -> Result<(), String> {
        use exact_plan::{TypeKind, TypesId};
        let check = || -> Option<()> {
            let fields = |id, name: &str, keys: &[&str]| -> Option<Vec<TypesId>> {
                let row = p.type_(id);
                if row.kind != TypeKind::Record
                    || p.str(row.name) != name
                    || row.fields.len as usize != keys.len()
                {
                    return None;
                }
                row.fields
                    .iter()
                    .zip(keys)
                    .map(|(id, key)| {
                        let f = p.field(id);
                        (p.str(f.name) == *key).then_some(f.ty)
                    })
                    .collect()
            };
            let element = |id| {
                let row = p.type_(id);
                (row.kind == TypeKind::List).then_some(row.elem).flatten()
            };
            let router = fields(p.slot(p.router?).ty, "Router", &["tab", "tabs", "next"])?;
            let tab = fields(element(router[1])?, "Tab", &["name", "stack"])?;
            let e = fields(
                element(tab[1])?,
                "Entry",
                &["id", "name", "url", "tab", "params", "fragment"],
            )?;
            let keys: Vec<_> = self.names.iter().map(String::as_str).collect();
            let params = fields(e[4], "Params", &keys)?;
            let strings = [router[0], tab[0], e[1], e[2], e[3], e[5]];
            (p.type_(router[2]).kind == TypeKind::Number
                && p.type_(e[0]).kind == TypeKind::Number
                && strings
                    .iter()
                    .chain(&params)
                    .all(|id| p.type_(*id).kind == TypeKind::String))
            .then_some(())
        };
        check().ok_or_else(|| {
            "router slot requires the declared Router, Tab, Entry and Params shapes".into()
        })
    }
    /// A refused location boots `/` and is journaled, as the runner does.
    pub fn from_launch(p: &Plan, location: &str) -> Result<(Self, Value), String> {
        Self::boot(p, location, false)
    }
    /// Boot a secondary window rooted solely at `location`, without ancestor or sibling
    /// tab history (`LLP 1212.000` D3, `LLP 1212.003` D1).
    pub fn from_launch_rooted(p: &Plan, location: &str) -> Result<(Self, Value), String> {
        Self::boot(p, location, true)
    }
    /// Read visits under the same stack rules as the window that owns them.
    pub fn for_window(p: &Plan, rooted: bool) -> Result<Self, String> {
        let mut routes = Self::new(p)?;
        routes.rooted = rooted;
        Ok(routes)
    }
    fn boot(p: &Plan, location: &str, rooted: bool) -> Result<(Self, Value), String> {
        let mut routes = Self::for_window(p, rooted)?;
        let initial = routes.open_initial(location, rooted).or_else(|message| {
            routes.refused = Some(format!("router launch refused: {message}"));
            routes.open_initial("/", rooted)
        })?;
        Ok((routes, initial))
    }
    pub fn launch_refusal(&self) -> Option<&str> {
        self.refused.as_deref()
    }
    pub fn launch(&self, location: &str) -> Result<Value, String> {
        self.open_initial(location, false)
    }
    pub fn launch_rooted(&self, location: &str) -> Result<Value, String> {
        self.open_initial(location, true)
    }
    fn open_initial(&self, location: &str, rooted: bool) -> Result<Value, String> {
        let resolved = self.resolve_redirect(location);
        let (router, refusal) = self.table.launch(&resolved, rooted);
        match refusal {
            None => Ok(self.value(&router)),
            Some(e) => Err(e.message),
        }
    }
    pub fn value(&self, r: &Router) -> Value {
        let tabs = r
            .tabs
            .iter()
            .map(|t| {
                let stack = t.stack.iter().map(|e| self.entry_value(e)).collect();
                Value::record(vec![Value::str(&t.name), Value::list(stack)])
            })
            .collect();
        Value::record(vec![
            Value::str(&r.tab),
            Value::list(tabs),
            Value::Number(r.next as f64),
        ])
    }
    pub fn entry_value(&self, e: &Entry) -> Value {
        let params = self
            .names
            .iter()
            .map(|n| Value::str(e.params.get(n).map_or("", String::as_str)))
            .collect();
        Value::record(vec![
            Value::Number(e.id as f64),
            Value::str(&e.name),
            Value::str(&e.url),
            Value::str(&e.tab),
            Value::record(params),
            Value::str(&e.fragment),
        ])
    }
    pub fn entry(&self, value: &Value) -> Option<Entry> {
        let [id, name, url, tab, params, fragment] = fields(value)? else {
            return None;
        };
        let values = fields(params)?;
        if values.len() != self.names.len() {
            return None;
        }
        let mut params = exact_route::Params::new();
        for &i in &self.param_order {
            params.insert(self.names[i].clone(), values[i].as_str()?.into());
        }
        Some(Entry {
            id: integer(id)?,
            name: name.as_str()?.into(),
            url: url.as_str()?.into(),
            tab: tab.as_str()?.into(),
            params,
            fragment: fragment.as_str()?.into(),
        })
    }
    fn router_rc(&self, value: &Value) -> Option<Rc<Router>> {
        let last = self.last.borrow();
        if let Some(read) = last.as_ref().filter(|r| same(&r.value, value)) {
            return read.router.clone();
        }
        drop(last);
        let router = self.read(value).map(Rc::new);
        if matches!(value, Value::Record(_)) {
            *self.last.borrow_mut() = Some(Read {
                value: value.clone(),
                router: router.clone(),
                spelling: None,
            });
        }
        router
    }
    pub fn router(&self, value: &Value) -> Option<Router> {
        self.router_rc(value).map(|r| (*r).clone())
    }
    /// A router value's selected tab, read where the value holds it: none where the tab is
    /// not a declared one. `read` is told each declaration read.
    pub fn selected<'a>(&self, value: &'a Value, read: impl Fn()) -> Option<Selected<'a>> {
        let [tab, Value::List(tabs), _] = fields(value)? else {
            return None;
        };
        let tab = tab.as_str()?;
        let declared = |route: &exact_route::Route| {
            read();
            route.tab && route.name == tab
        };
        self.table.routes.iter().any(declared).then_some(())?;
        let mut before = 0;
        for held in tabs.iter() {
            let [name, Value::List(stack)] = fields(held)? else {
                return None;
            };
            if name.as_str()? == tab {
                return Some(Selected { before, stack });
            }
            before += stack.len();
        }
        None
    }
    /// Only a retained secondary root can return to the first tab without a pop.
    pub fn tab_return<'a>(&'a self, value: &Value) -> Option<(u64, &'a str)> {
        if self.rooted {
            return None;
        }
        let first = self.table.routes.iter().find(|r| r.tab)?.name.as_str();
        let selected = self.selected(value, || {})?;
        let [only] = selected.stack else { return None };
        let [id, name, _, tab, ..] = fields(only)? else {
            return None;
        };
        (name.as_str()? == tab.as_str()? && tab.as_str()? != first).then_some((integer(id)?, first))
    }

    fn current_stack(value: &Value) -> Option<&[Value]> {
        let [tab, Value::List(tabs), _] = fields(value)? else {
            return None;
        };
        let tab = tab.as_str()?;
        tabs.iter().find_map(|held| {
            let [name, Value::List(stack)] = fields(held)? else {
                return None;
            };
            (name.as_str()? == tab).then_some(stack.as_slice())
        })
    }
    /// Read the selected visit without cloning the router on every drag update.
    pub fn top_visit(&self, value: &Value) -> Option<u64> {
        fields(Self::current_stack(value)?.last()?)?
            .first()
            .and_then(integer)
    }

    /// Borrowed visit id at the top of the selected stack when its depth exceeds 1,
    /// matching `exact_route::back()` without cloning the router value.
    pub fn back_top_visit(&self, value: &Value) -> Option<u64> {
        let stack = Self::current_stack(value)?;
        (stack.len() > 1).then(|| fields(stack.last()?)?.first().and_then(integer))?
    }
    /// Borrowed visit ids removed by `CoreEngine::back` on the selected stack, matching
    /// `exact_route::back` (top entry when depth > 1) or `exact_route::dismiss_group`
    /// when `dismiss_root` names a live inspector's detail root above the tab root.
    pub fn back_popped_visits(&self, value: &Value, dismiss_root: Option<u64>) -> Vec<u64> {
        let Some(stack) = Self::current_stack(value) else {
            return Vec::new();
        };
        let visit_of = |e: &Value| fields(e)?.first().and_then(integer);
        let start = if let Some(root) = dismiss_root {
            let Some(pos) = stack.iter().rposition(|e| visit_of(e) == Some(root)) else {
                return Vec::new();
            };
            if pos == 0 {
                return Vec::new();
            }
            pos
        } else if stack.len() > 1 {
            stack.len() - 1
        } else {
            return Vec::new();
        };
        stack[start..].iter().filter_map(visit_of).collect()
    }
    /// The spelling `spell` gives a router value's reading, `None` for a value that reads
    /// as no router. `spell` is a function of the router alone, so the value last read
    /// keeps what it gave.
    pub fn spelled(
        &self,
        value: &Value,
        spell: impl FnOnce(&Router) -> Option<String>,
    ) -> Option<Option<String>> {
        let last = self.last.borrow();
        if let Some(read) = last.as_ref().filter(|r| same(&r.value, value)) {
            if let Some(spelling) = &read.spelling {
                return Some(spelling.clone());
            }
            if read.router.is_none() {
                return None;
            }
        }
        drop(last);
        let router = self.router_rc(value)?;
        let spelling = spell(&router);
        let mut last = self.last.borrow_mut();
        if let Some(read) = last.as_mut().filter(|r| same(&r.value, value)) {
            read.spelling = Some(spelling.clone());
        }
        Some(spelling)
    }
    fn read(&self, value: &Value) -> Option<Router> {
        let [tab, Value::List(raw_tabs), next] = fields(value)? else {
            return None;
        };
        let next = integer(next)?;
        let (mut names, mut ids) = (BTreeSet::new(), BTreeSet::new());
        let mut tabs = Vec::with_capacity(raw_tabs.len());
        for value in raw_tabs.iter() {
            let [name, Value::List(entries)] = fields(value)? else {
                return None;
            };
            let name = name.as_str()?;
            if !names.insert(name) {
                return None;
            }
            let mut stack = Vec::with_capacity(entries.len());
            for v in entries.iter() {
                let e = self.entry(v)?;
                if e.tab != name || e.id >= next || ids.len() >= 1 << 31 || !ids.insert(e.id) {
                    return None;
                }
                let m = self.table.matches(&e.url)?;
                if exact_route::canonical(&e.url) != e.url
                    || m.name != e.name
                    || m.params != e.params
                {
                    return None;
                }
                stack.push(e);
            }
            if !stack.first().is_some_and(|e| e.name == name || self.rooted) {
                return None;
            }
            tabs.push(Tab {
                name: name.into(),
                stack,
            });
        }
        let r = Router {
            tab: tab.as_str()?.into(),
            tabs,
            next,
        };
        exact_route::top(&r).is_some().then_some(r)
    }
}
// The route index compares encoded segments, while location decodes before
// checking page membership. Only narrow the table for unambiguous spellings.
fn is_fast_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.contains("//")
        && (path.len() == 1 || !path.ends_with('/'))
        && !path.split('/').any(|s| s == "." || s == "..")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~'))
}
fn fields(value: &Value) -> Option<&[Value]> {
    match value {
        Value::Record(v) => Some(v),
        _ => None,
    }
}
fn integer(value: &Value) -> Option<u64> {
    let n = value.as_number()?;
    ((0.0..=9_007_199_254_740_991.).contains(&n) && (n as u64) as f64 == n).then_some(n as u64)
}
