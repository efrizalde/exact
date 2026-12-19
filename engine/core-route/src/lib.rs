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
use alloc::collections::BTreeSet;
use core::cell::RefCell;
use exact_plan::{Plan, RoutePresentation, Value};
use exact_route::Tab;
pub use exact_route::{
    active_split_layout, compute_column_rects, encode_uri_component, open,
    project_stacks_for_viewport, project_stacks_with_presentation_requests, replace_entity, reset,
    top, ActiveSplitLayout, ColumnRect, Entry, HingeRect, Router, SplitSpec, StackPresentation,
    Table, ViewportGeometry, WidthClass, PLACEHOLDER_VISIT_BIT,
};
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
    use exact_location::{canonical_resolved, undeclared, Declared, Redirect};
    let mut ty = plan.slot(plan.router.ok_or_else(undeclared)?).ty;
    for name in ["tabs", "stack", "params"] {
        let fields = plan.type_(ty).fields;
        let field = fields
            .iter()
            .map(|id| plan.field(id))
            .find(|f| plan.str(f.name) == name);
        ty = field.ok_or_else(undeclared)?.ty;
        if name != "params" {
            ty = plan.type_(ty).elem.ok_or_else(undeclared)?;
        }
    }
    let declared = plan.type_(ty).fields;
    let params: Vec<_> = declared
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
            pages: plan
                .route_static_pages(r)
                .map(exact_location::StaticPages::new),
        })
        .collect();
    let enums = enum_lists(plan);
    let typed_params: Vec<_> = typed_params(plan, &enums).collect();
    let redirect_maps: Vec<Vec<(&str, &str)>> = plan
        .redirects
        .iter()
        .map(|rd| {
            plan.str(rd.param_map)
                .split(',')
                .filter(|s| !s.is_empty())
                .filter_map(|pair| pair.split_once('='))
                .collect()
        })
        .collect();
    let redirects: Vec<Redirect<'_>> = plan
        .redirects
        .iter()
        .enumerate()
        .filter_map(|(i, rd)| {
            let target = plan.routes.get(rd.to_route.0 as usize)?;
            Some(Redirect {
                from_pattern: plan.str(rd.from_pattern),
                to_route: plan.str(target.name),
                param_map: &redirect_maps[i],
                status: rd.status as u16,
            })
        })
        .collect();
    canonical_resolved(
        &rows,
        &params,
        &queries,
        &typed_params,
        &redirects,
        true,
        raw,
    )
}

fn enum_lists(plan: &Plan) -> Vec<Vec<&str>> {
    plan.route_params
        .iter()
        .map(|p| {
            let raw = plan.str(p.enum_values);
            if raw.is_empty() {
                Vec::new()
            } else {
                raw.split(',').collect()
            }
        })
        .collect()
}

fn typed_params<'a>(
    plan: &'a Plan,
    enums: &'a [Vec<&'a str>],
) -> impl Iterator<Item = exact_location::DeclaredParam<'a>> + 'a {
    use exact_location::{DeclaredParam, Kind};
    plan.route_params
        .iter()
        .zip(enums)
        .map(move |(p, variants)| {
            let kind = match p.kind {
                exact_plan::RouteParamKind::Text => Kind::Text,
                exact_plan::RouteParamKind::SafeUint => Kind::SafeUint,
                exact_plan::RouteParamKind::SafeInt => Kind::SafeInt,
                exact_plan::RouteParamKind::Bool => Kind::Bool,
                exact_plan::RouteParamKind::Enum => Kind::Enum(variants),
            };
            let raw_default = plan.str(p.default_value);
            DeclaredParam {
                route_index: p.route.0 as usize,
                name: plan.str(p.name),
                kind,
                required: p.required,
                identity: p.identity,
                default_value: (!raw_default.is_empty()).then_some(raw_default),
            }
        })
}

/// Validate the open route patterns in a plan whose enumerated pages have already
/// been checked against their concrete output paths (LLP 1235 D1).
pub fn check_open_patterns(plan: &Plan) -> Result<(), exact_location::Refusal> {
    let enums = enum_lists(plan);
    let mut params = vec![Vec::new(); plan.routes.len()];
    for p in typed_params(plan, &enums) {
        let route = params
            .get_mut(p.route_index)
            .ok_or_else(exact_location::undeclared)?;
        route.push(exact_location::Param {
            name: p.name,
            kind: p.kind,
            required: p.required,
        });
    }
    let patterns: Vec<_> = plan
        .routes
        .iter()
        .zip(&params)
        .filter(|(r, _)| !r.notfound && plan.str(r.pages) != exact_plan::STATIC_PAGES)
        .map(|(r, params)| exact_location::PathPattern {
            name: plan.str(r.name),
            pattern: plan.str(r.pattern),
            params,
        })
        .collect();
    exact_location::check_path_patterns(&patterns)
}

#[derive(Clone, Debug)]
struct StoredRedirect {
    from_pattern: String,
    to_route: String,
    param_map: Vec<(String, String)>,
    status: u16,
}

#[derive(Clone, Debug)]
struct StoredTypedParam {
    route_index: usize,
    name: String,
    kind: exact_plan::RouteParamKind,
    enum_values: Vec<String>,
    required: bool,
    identity: bool,
    default_value: Option<String>,
}

pub struct Routes {
    pub table: exact_route::CheckedTable,
    names: Vec<String>,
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
    router: Option<Router>,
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
        Self::with_index(p, false)
    }

    pub fn with_index(p: &Plan, indexed: bool) -> Result<Self, String> {
        let table =
            exact_route::CheckedTable::new(route_table(p), indexed).map_err(|e| e.message)?;
        let names = table.param_names().into_iter().map(str::to_owned).collect();
        let queries = p
            .query_params
            .iter()
            .map(|q| p.str(q.name).to_owned())
            .collect();
        let typed_params = p
            .route_params
            .iter()
            .map(|rp| {
                let raw_enum = p.str(rp.enum_values);
                let enum_values = if raw_enum.is_empty() {
                    Vec::new()
                } else {
                    raw_enum.split(',').map(str::to_owned).collect()
                };
                let raw_default = p.str(rp.default_value);
                StoredTypedParam {
                    route_index: rp.route.0 as usize,
                    name: p.str(rp.name).to_owned(),
                    kind: rp.kind,
                    enum_values,
                    required: rp.required,
                    identity: rp.identity,
                    default_value: (!raw_default.is_empty()).then(|| raw_default.to_owned()),
                }
            })
            .collect();
        let presentations = p
            .routes
            .iter()
            .map(|r| match r.presentation {
                RoutePresentation::Push => StackPresentation::Push,
                RoutePresentation::Sheet => StackPresentation::Sheet,
                RoutePresentation::FullScreen => StackPresentation::FullScreen,
                RoutePresentation::ModalOnCompact => StackPresentation::ModalOnCompact,
            })
            .collect();
        let splits: Vec<SplitSpec> = p
            .route_splits
            .iter()
            .map(|s| SplitSpec {
                route: s.route.0 as usize,
                width: s.width,
                min_width: s.min_width,
            })
            .collect();
        let mut window_policies =
            alloc::vec![exact_route::loc::WindowPolicy::Current; p.routes.len()];
        for w in &p.route_windows {
            if let Some(slot) = window_policies.get_mut(w.route.0 as usize) {
                *slot = exact_route::loc::WindowPolicy::from_u32(w.policy);
            }
        }
        let detents = p
            .routes
            .iter()
            .map(|r| p.str(r.detents).to_owned())
            .collect();
        let mut identity_queries = Vec::new();
        for rp in &p.route_params {
            if rp.is_query && rp.identity {
                let name = p.str(rp.name).to_owned();
                if !identity_queries.contains(&name) {
                    identity_queries.push(name);
                }
            }
        }
        let redirects = p
            .redirects
            .iter()
            .filter_map(|rd| {
                let target = p.routes.get(rd.to_route.0 as usize)?;
                let param_map = p
                    .str(rd.param_map)
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .filter_map(|pair| {
                        let (dst, src) = pair.split_once('=')?;
                        Some((dst.to_owned(), src.to_owned()))
                    })
                    .collect();
                Some(StoredRedirect {
                    from_pattern: p.str(rd.from_pattern).to_owned(),
                    to_route: p.str(target.name).to_owned(),
                    param_map,
                    status: rd.status as u16,
                })
            })
            .collect();
        let routes = Self {
            table,
            names,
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

    fn with_declared<T>(
        &self,
        f: impl FnOnce(
            &[exact_route::loc::Declared<'_>],
            &[&str],
            &[&str],
            &[exact_route::loc::DeclaredParam<'_>],
            &[exact_route::loc::Redirect<'_>],
        ) -> T,
    ) -> T {
        let rows: Vec<exact_route::loc::Declared<'_>> = self
            .table
            .routes
            .iter()
            .map(|r| exact_route::loc::Declared {
                name: &r.name,
                pattern: &r.pattern,
                parent: r.parent,
                tab: r.tab,
                notfound: r.notfound,
                pages: r
                    .allowed_values
                    .clone()
                    .map(exact_location::StaticPages::new),
            })
            .collect();
        let param_refs: Vec<&str> = self.names.iter().map(String::as_str).collect();
        let query_refs: Vec<&str> = self.queries.iter().map(String::as_str).collect();
        let enum_slices: Vec<Vec<&str>> = self
            .typed_params
            .iter()
            .map(|tp| tp.enum_values.iter().map(String::as_str).collect())
            .collect();
        let typed_params: Vec<exact_route::loc::DeclaredParam<'_>> = self
            .typed_params
            .iter()
            .enumerate()
            .map(|(i, tp)| {
                let kind = match tp.kind {
                    exact_plan::RouteParamKind::Text => exact_route::loc::Kind::Text,
                    exact_plan::RouteParamKind::SafeUint => exact_route::loc::Kind::SafeUint,
                    exact_plan::RouteParamKind::SafeInt => exact_route::loc::Kind::SafeInt,
                    exact_plan::RouteParamKind::Bool => exact_route::loc::Kind::Bool,
                    exact_plan::RouteParamKind::Enum => {
                        exact_route::loc::Kind::Enum(enum_slices[i].as_slice())
                    }
                };
                exact_route::loc::DeclaredParam {
                    route_index: tp.route_index,
                    name: &tp.name,
                    kind,
                    required: tp.required,
                    identity: tp.identity,
                    default_value: tp.default_value.as_deref(),
                }
            })
            .collect();
        let param_maps: Vec<Vec<(&str, &str)>> = self
            .redirects
            .iter()
            .map(|rd| {
                rd.param_map
                    .iter()
                    .map(|(d, s)| (d.as_str(), s.as_str()))
                    .collect()
            })
            .collect();
        let redirects: Vec<exact_route::loc::Redirect<'_>> = self
            .redirects
            .iter()
            .enumerate()
            .map(|(i, rd)| exact_route::loc::Redirect {
                from_pattern: &rd.from_pattern,
                to_route: &rd.to_route,
                param_map: param_maps[i].as_slice(),
                status: rd.status,
            })
            .collect();
        f(&rows, &param_refs, &query_refs, &typed_params, &redirects)
    }

    /// Resolve static redirects and validate/canonicalize `raw` (`LLP 1212.000` D3 pre-commit check).
    pub fn canonical_url(&self, raw: &str) -> Result<String, String> {
        self.with_declared(|rows, params, queries, typed_params, redirects| {
            exact_route::loc::canonical_resolved(
                rows,
                params,
                queries,
                typed_params,
                redirects,
                true,
                Some(raw),
            )
            .map_err(|e| e.to_string())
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
        self.with_declared(|rows, params, queries, typed_params, redirects| {
            let res = match reuse_override {
                Some(true) => exact_route::loc::canonical_entity_key_for_policy(
                    rows,
                    params,
                    queries,
                    typed_params,
                    redirects,
                    exact_route::loc::WindowPolicy::Reuse,
                    webpage_origin,
                    raw,
                ),
                Some(false) => Ok(None),
                None => exact_route::loc::canonical_entity_key(
                    rows,
                    params,
                    queries,
                    typed_params,
                    redirects,
                    &self.window_policies,
                    webpage_origin,
                    raw,
                ),
            };
            res.map_err(|e| e.to_string())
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
        Value::record(vec![
            Value::str(&r.tab),
            Value::list(
                r.tabs
                    .iter()
                    .map(|t| {
                        Value::record(vec![
                            Value::str(&t.name),
                            Value::list(t.stack.iter().map(|e| self.entry_value(e)).collect()),
                        ])
                    })
                    .collect(),
            ),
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
        Some(Entry {
            id: integer(id)?,
            name: name.as_str()?.into(),
            url: url.as_str()?.into(),
            tab: tab.as_str()?.into(),
            params: self
                .names
                .iter()
                .zip(values)
                .map(|(n, v)| Some((n.clone(), v.as_str()?.into())))
                .collect::<Option<_>>()?,
            fragment: fragment.as_str()?.into(),
        })
    }
    pub fn router(&self, value: &Value) -> Option<Router> {
        if let Some(read) = self
            .last
            .borrow()
            .as_ref()
            .filter(|r| same(&r.value, value))
        {
            return read.router.clone();
        }
        let router = self.read(value);
        if matches!(value, Value::Record(_)) {
            *self.last.borrow_mut() = Some(Read {
                value: value.clone(),
                router: router.clone(),
                spelling: None,
            });
        }
        router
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
        let router = self.router(value)?;
        let held = |r: &&Read| same(&r.value, value);
        if let Some(spelling) = self.last.borrow().as_ref().filter(held) {
            if let Some(spelling) = &spelling.spelling {
                return Some(spelling.clone());
            }
        }
        let spelling = spell(&router);
        if let Some(read) = self
            .last
            .borrow_mut()
            .as_mut()
            .filter(|r| same(&r.value, value))
        {
            read.spelling = Some(spelling.clone());
        }
        Some(spelling)
    }
    fn read(&self, value: &Value) -> Option<Router> {
        let [tab, Value::List(tabs), next] = fields(value)? else {
            return None;
        };
        let next = integer(next)?;
        let mut names = BTreeSet::new();
        let mut ids = BTreeSet::new();
        let tabs = tabs
            .iter()
            .map(|value| {
                let [name, Value::List(entries)] = fields(value)? else {
                    return None;
                };
                let name = name.as_str()?;
                if !names.insert(name) {
                    return None;
                }
                let stack: Vec<_> = entries
                    .iter()
                    .map(|v| {
                        let e = self.entry(v)?;
                        let m = self.table.matches(&e.url)?;
                        (e.tab == name
                            && e.id < next
                            && ids.len() < 1 << 31
                            && ids.insert(e.id)
                            && exact_route::canonical(&e.url) == e.url
                            && m.name == e.name
                            && m.params == e.params)
                            .then_some(e)
                    })
                    .collect::<Option<_>>()?;
                stack
                    .first()
                    .is_some_and(|e| e.name == name || self.rooted)
                    .then(|| Tab {
                        name: name.into(),
                        stack,
                    })
            })
            .collect::<Option<_>>()?;
        let r = Router {
            tab: tab.as_str()?.into(),
            tabs,
            next,
        };
        exact_route::top(&r).is_some().then_some(r)
    }
}
fn fields(value: &Value) -> Option<&[Value]> {
    if let Value::Record(v) = value {
        Some(v)
    } else {
        None
    }
}
fn integer(value: &Value) -> Option<u64> {
    let n = value.as_number()?;
    ((0.0..=9_007_199_254_740_991.).contains(&n) && (n as u64) as f64 == n).then_some(n as u64)
}
