//! @ref LLP 1038 D2/D3 — the table and launch slot; generated paths use the standard URL encoders.

use super::*;

/// Metadata from a declarative `routes` block used to synthesize `NavigationKey`,
/// `NavigationBack`, and `NavigationScroll` when not authored explicitly (LLP 1212 D2/D3).
#[derive(Clone)]
pub(crate) struct DeclaredRoutesMeta {
    pub(crate) slot: String,
    pub(crate) back: String,
    pub(crate) scrolls: Vec<(String, Expr)>,
}

impl DeclaredRoutesMeta {
    pub(crate) fn from_file(file: &File) -> Option<Self> {
        let routes = file.routes.as_ref()?;
        let back_field = routes
            .fields
            .iter()
            .find(|f| f.name == "back")
            .and_then(|f| {
                if let Expr::Str(s, _) = &f.value {
                    Some(s.clone())
                } else {
                    None
                }
            });
        let scrolls: Vec<(String, Expr)> = routes
            .rows
            .iter()
            .filter_map(|r| {
                r.fields
                    .iter()
                    .find(|f| f.name == "scroll")
                    .map(|f| (r.name.clone(), f.value.clone()))
            })
            .collect();
        let declarative = back_field.is_some()
            || !scrolls.is_empty()
            || routes.fields.iter().any(|f| f.name == "shell")
            || routes
                .rows
                .iter()
                .any(|r| r.component.is_some() || r.presentation.is_some());
        if !declarative {
            return None;
        }
        Some(Self {
            slot: routes.slot.clone(),
            back: back_field.unwrap_or_default(),
            scrolls,
        })
    }

    pub(crate) fn scroll_expr(
        &self,
        entry_var: &str,
        arm_route: Option<&str>,
        span: Span,
    ) -> Option<Expr> {
        if let Some(name) = arm_route {
            return self
                .scrolls
                .iter()
                .find(|(r, _)| r == name)
                .map(|(_, e)| resolve_scroll_expr(e, entry_var, span));
        }
        let pairs: Vec<(String, Expr)> = self
            .scrolls
            .iter()
            .map(|(r, e)| (r.clone(), resolve_scroll_expr(e, entry_var, span)))
            .collect();
        route_dispatch_expr(entry_var, &pairs, span)
    }
}

fn resolve_scroll_expr(expr: &Expr, entry_var: &str, span: Span) -> Expr {
    match expr {
        Expr::Str(s, _) => Expr::Str(s.clone(), span),
        Expr::Template(parts, _) => Expr::Template(
            parts
                .iter()
                .map(|p| match p {
                    contract_syntax::TemplatePart::Text(s) => {
                        contract_syntax::TemplatePart::Text(s.clone())
                    }
                    contract_syntax::TemplatePart::Expr(Expr::Ident(name, _)) if name == "id" => {
                        contract_syntax::TemplatePart::Expr(Expr::Member(
                            Box::new(Expr::Ident(entry_var.into(), span)),
                            "id".into(),
                            span,
                        ))
                    }
                    contract_syntax::TemplatePart::Expr(other) => {
                        contract_syntax::TemplatePart::Expr(other.clone())
                    }
                })
                .collect(),
            span,
        ),
        other => other.clone(),
    }
}

fn route_dispatch_expr(entry_var: &str, pairs: &[(String, Expr)], span: Span) -> Option<Expr> {
    if pairs.is_empty() {
        return None;
    }
    let mut expr = Expr::Str(String::new(), span);
    for (route, value) in pairs.iter().rev() {
        let cond = Expr::Binary(
            contract_syntax::BinOp::Eq,
            Box::new(Expr::Member(
                Box::new(Expr::Ident(entry_var.into(), span)),
                "name".into(),
                span,
            )),
            Box::new(Expr::Str(route.clone(), span)),
            span,
        );
        expr = Expr::Ternary(
            Box::new(cond),
            Box::new(value.clone()),
            Box::new(expr),
            span,
        );
    }
    Some(expr)
}

pub(crate) fn top_id_expr(slot: &str, span: Span) -> Expr {
    Expr::Template(
        vec![contract_syntax::TemplatePart::Expr(Expr::Member(
            Box::new(Expr::Call(
                "top".into(),
                vec![Expr::Ident(slot.into(), span)],
                span,
            )),
            "id".into(),
            span,
        ))],
        span,
    )
}

pub(crate) fn entry_id_expr(entry_var: &str, span: Span) -> Expr {
    Expr::Template(
        vec![contract_syntax::TemplatePart::Expr(Expr::Member(
            Box::new(Expr::Ident(entry_var.into(), span)),
            "id".into(),
            span,
        ))],
        span,
    )
}

pub(crate) fn is_stack_list(list: &Expr, slot: &str) -> bool {
    match list {
        Expr::Call(f, args, _) => {
            f == "stack" && matches!(args.as_slice(), [Expr::Ident(name, _)] if name == slot)
        }
        Expr::Member(_, field, _) => field == "stack",
        _ => false,
    }
}

pub(crate) fn route_arm_match(cond: &Expr) -> Option<String> {
    let Expr::Binary(contract_syntax::BinOp::Eq, l, r, _) = cond else {
        return None;
    };
    match (&**l, &**r) {
        (Expr::Member(_, field, _), Expr::Str(name, _)) if field == "name" => Some(name.clone()),
        (Expr::Str(name, _), Expr::Member(_, field, _)) if field == "name" => Some(name.clone()),
        _ => None,
    }
}

impl Lowerer<'_> {
    pub(super) fn declare_routes(&mut self, file: &File) {
        let Some(routes) = &file.routes else { return };
        let mut names: std::collections::BTreeSet<String> =
            contract_types::routes::query_calls(file)
                .into_iter()
                .filter_map(|e| match e {
                    Expr::Call(_, args, _) => match args.get(1) {
                        Some(Expr::Str(name, _)) => Some(name.clone()),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
        for row in &routes.rows {
            for qp in &row.query_params {
                names.insert(qp.name.clone());
            }
        }
        for name in names {
            self.b.query_param(&name);
        }
        let mut route_ids: Vec<(String, exact_plan::RoutesId)> = Vec::new();
        for row in &routes.rows {
            let id = self.b.route(
                &row.name,
                &row.pattern,
                row.parent.map(|p| exact_plan::RoutesId(p as u32)),
                row.tab,
                row.notfound,
            );
            route_ids.push((row.name.clone(), id));
            let presentation = match row.presentation.as_deref() {
                Some("inspector") => {
                    self.b.route_inspector(id);
                    exact_plan::RoutePresentation::Sheet
                }
                Some("modal") => exact_plan::RoutePresentation::Sheet,
                Some("fullscreen") => exact_plan::RoutePresentation::FullScreen,
                Some("modal-on-compact") => exact_plan::RoutePresentation::ModalOnCompact,
                _ => exact_plan::RoutePresentation::Push,
            };
            let detents = row
                .fields
                .iter()
                .find(|f| f.name == "detents")
                .and_then(|f| match &f.value {
                    Expr::Str(s, _) => Some(s.as_str()),
                    _ => None,
                })
                .unwrap_or("");
            self.b.set_route_presentation(id, presentation, detents);
            if row.split {
                let width = row
                    .fields
                    .iter()
                    .find(|f| f.name == "width")
                    .and_then(|f| match f.value {
                        Expr::Number(n, _) => Some(n as u32),
                        _ => None,
                    })
                    .unwrap_or(320);
                let min_width = row
                    .fields
                    .iter()
                    .find(|f| f.name == "minWidth")
                    .and_then(|f| match f.value {
                        Expr::Number(n, _) => Some(n as u32),
                        _ => None,
                    })
                    // Zero keeps an omitted threshold distinct from an authored 600.
                    .unwrap_or(0);
                let min_pane = row
                    .fields
                    .iter()
                    .find(|f| f.name == "minPane")
                    .and_then(|f| match f.value {
                        Expr::Number(n, _) => Some(n as u32),
                        _ => None,
                    })
                    .unwrap_or(0);
                let max_pane = row
                    .fields
                    .iter()
                    .find(|f| f.name == "maxPane")
                    .and_then(|f| match f.value {
                        Expr::Number(n, _) => Some(n as u32),
                        _ => None,
                    })
                    .unwrap_or(0);
                self.b
                    .route_split_bounds(id, width, min_width, min_pane, max_pane);
            }
            if let Some(policy) = row
                .fields
                .iter()
                .find(|f| f.name == "window")
                .and_then(|f| match &f.value {
                    Expr::Ident(w, _) => match w.as_str() {
                        "reuse" => Some(1u32),
                        "single" => Some(2u32),
                        "new" => Some(3u32),
                        _ => None,
                    },
                    _ => None,
                })
            {
                self.b.route_window(id, policy);
            }
            let map_kind =
                |k: &contract_syntax::RouteParamKindAst| -> (exact_plan::RouteParamKind, String) {
                    match k {
                        contract_syntax::RouteParamKindAst::Text => {
                            (exact_plan::RouteParamKind::Text, String::new())
                        }
                        contract_syntax::RouteParamKindAst::SafeUint => {
                            (exact_plan::RouteParamKind::SafeUint, String::new())
                        }
                        contract_syntax::RouteParamKindAst::SafeInt => {
                            (exact_plan::RouteParamKind::SafeInt, String::new())
                        }
                        contract_syntax::RouteParamKindAst::Bool => {
                            (exact_plan::RouteParamKind::Bool, String::new())
                        }
                        contract_syntax::RouteParamKindAst::Enum(ename) => {
                            let vals = file
                                .enums
                                .iter()
                                .find(|e| e.name == *ename)
                                .map(|e| {
                                    e.variants
                                        .iter()
                                        .map(|v| v.name.as_str())
                                        .collect::<Vec<_>>()
                                        .join(",")
                                })
                                .unwrap_or_default();
                            (exact_plan::RouteParamKind::Enum, vals)
                        }
                    }
                };
            for pp in &row.path_params {
                let (kind, enum_vals) = map_kind(&pp.kind);
                self.b
                    .route_param(id, &pp.name, false, kind, true, true, "", &enum_vals);
            }
            for qp in &row.query_params {
                let (kind, enum_vals) = map_kind(&qp.kind);
                self.b.route_param(
                    id,
                    &qp.name,
                    true,
                    kind,
                    qp.identity,
                    qp.default_value.is_none(),
                    qp.default_value.as_deref().unwrap_or(""),
                    &enum_vals,
                );
            }
            match route_policy(row) {
                Ok((render, activate, paint)) => {
                    self.b.set_route_policy(id, render, activate, paint)
                }
                Err(e) => self.errors.push(e),
            }
            // @ref LLP 1048.000 D2, LLP 1235 D2 — either a pre-evaluated pure static
            // `pages=<expr>` list (stored as `pages = "@static"`, `pages_args = [slugs...]`)
            // or an external `pages=source(lit...)` call.
            let pages = row.fields.iter().find(|f| f.name == "pages");
            if let Some(static_slugs) = file.route_static_pages(&row.name) {
                let values: Vec<Value> = static_slugs.iter().map(|s| Value::str(s)).collect();
                self.b
                    .set_route_pages(id, exact_plan::STATIC_PAGES, &values);
            } else if let Some(field) = pages {
                if contract_types::routes::is_external_pages_call(&field.value, &self.types.shapes)
                {
                    if let Expr::Call(source, args, _) = &field.value {
                        let args: Vec<Value> = args
                            .iter()
                            .map(|arg| match arg {
                                Expr::Number(n, _) => Value::Number(*n),
                                Expr::Str(s, _) => Value::str(s),
                                Expr::Bool(b, _) => Value::Bool(*b),
                                _ => Value::Unit,
                            })
                            .collect();
                        self.b.set_route_pages(id, source, &args);
                    }
                }
            }
        }
        for rd in &routes.redirects {
            if let Some((_, target_id)) = route_ids.iter().find(|(n, _)| n == &rd.to_route) {
                let target_row = &routes.rows[target_id.0 as usize];
                let param_map = target_row
                    .pattern
                    .split('/')
                    .filter_map(|s| s.strip_prefix(':'))
                    .map(|p| format!("{p}={p}"))
                    .collect::<Vec<_>>()
                    .join(",");
                self.b
                    .redirect(&rd.from_pattern, *target_id, &param_map, rd.status);
            }
        }
        // @ref LLP 1116.009 D2 — the `notfound` the compiler writes: the
        // table `contract_types::routes` checked, in the plan.
        if contract_syntax::implicit_notfound(file) {
            self.b.route("notfound", "", None, false, true);
        }
        // expand inserted this root slot before all authored/lifted states.
        self.b.set_router(self.slots[0]);
    }

    pub(super) fn compile_route_guards(
        &mut self,
        file: &File,
        scope: &Scope,
    ) -> Result<(), LowerError> {
        let Some(routes) = &file.routes else {
            return Ok(());
        };
        let default_pending = routes
            .fields
            .iter()
            .find_map(|f| {
                (f.name == "pending")
                    .then(|| match &f.value {
                        Expr::Ident(name, _) => Some(name.as_str()),
                        _ => None,
                    })
                    .flatten()
            })
            .unwrap_or("");
        let hold_slot = self.slots.iter().copied().find(|&id| {
            self.b.plan().str(self.b.plan().slot(id).name)
                == contract_syntax::inline::routes::ROUTE_HOLD_SLOT
        });
        for (idx, row) in routes.rows.iter().enumerate() {
            // Propagate ancestor guards outermost -> innermost (`LLP 1212.001` D1).
            let mut chain = Vec::new();
            let mut cur = Some(idx);
            while let Some(ci) = cur {
                chain.push(ci);
                cur = routes.rows[ci].parent;
            }
            chain.reverse();
            let route_pending = row
                .fields
                .iter()
                .find_map(|f| {
                    (f.name == "pending")
                        .then(|| match &f.value {
                            Expr::Ident(name, _) => Some(name.as_str()),
                            _ => None,
                        })
                        .flatten()
                })
                .unwrap_or(default_pending);
            let mut emitted: Vec<(usize, exact_plan::Code)> = Vec::new();
            for ci in chain {
                let Some(guard) = &routes.rows[ci].guard else {
                    continue;
                };
                let Some(target_idx) = routes
                    .rows
                    .iter()
                    .position(|r| !r.notfound && r.name == guard.redirect_to)
                else {
                    continue;
                };
                let code = self.expr_code(&guard.condition, scope, 0)?;
                if emitted.iter().any(|&(t, c)| t == target_idx && c == code) {
                    continue;
                }
                emitted.push((target_idx, code));
                let slot_name = match &guard.condition {
                    Expr::Ident(name, _) => name.clone(),
                    Expr::Unary(contract_syntax::UnOp::Not, inner, _) => match inner.as_ref() {
                        Expr::Ident(name, _) => format!("!{name}"),
                        _ => String::new(),
                    },
                    _ => String::new(),
                };
                let res_names =
                    contract_syntax::inline::routes::guard_root_resources(file, &guard.condition);
                let mut res_indices: Vec<u32> = res_names
                    .iter()
                    .filter_map(|rname| {
                        self.b
                            .plan()
                            .resources
                            .iter()
                            .position(|r| self.b.plan().str(r.name) == rname)
                            .map(|i| i as u32)
                    })
                    .collect();
                res_indices.sort_unstable();
                res_indices.dedup();
                let guard_hold = (!res_indices.is_empty()).then_some(hold_slot).flatten();
                let pending = if res_indices.is_empty() {
                    ""
                } else {
                    route_pending
                };
                self.b.route_guard_full(
                    exact_plan::RoutesId(idx as u32),
                    code,
                    exact_plan::RoutesId(target_idx as u32),
                    &slot_name,
                    &res_indices,
                    pending,
                    guard_hold,
                );
            }
        }
        Ok(())
    }

    pub(crate) fn compile_path(
        &mut self,
        asm: &mut exact_plan::asm::Asm,
        args: &[Expr],
        span: Span,
        scope: &Scope,
        locals: &mut u16,
    ) -> Result<Ty, LowerError> {
        use contract_types::routes::PathPart;
        use exact_plan::{Opcode, Stdlib};
        let parts = contract_types::routes::expand_path(args, span, scope, &self.types.shapes)
            .map_err(|e| LowerError {
                id: e.id,
                message: e.message,
                span: e.span,
            })?;
        for (i, part) in parts.iter().enumerate() {
            match part {
                PathPart::Text(s) => {
                    asm.str(self.b.str(s));
                }
                PathPart::Segment(arg) | PathPart::Query(arg) => {
                    let ty = crate::expr::compile(self, asm, arg, scope, locals)?;
                    if !ty.is_string()
                        && !matches!(ty, Ty::Id(_, contract_syntax::IdCarrier::String))
                    {
                        asm.call(Stdlib::ToString);
                    }
                    asm.call(match part {
                        PathPart::Segment(_) => Stdlib::EncodeRouteSegment,
                        _ => Stdlib::EncodeURIComponent,
                    });
                }
            }
            if i != 0 {
                asm.simple(Opcode::Concat);
            }
        }
        Ok(Ty::String)
    }
}

/// A route's policy fields (LLP 1048.003 D5): `render=client|build|cached|
/// request`, undeclared `client`; `activate=idle|never|interaction`, inferred when
/// undeclared; `paint=settled|boot` (LLP 1048.005), undeclared `settled`. Each
/// value is a word, read by its spelling.
fn route_policy(
    row: &contract_syntax::RouteDecl,
) -> Result<
    (
        exact_plan::RenderPolicy,
        exact_plan::ActivatePolicy,
        exact_plan::PaintPolicy,
    ),
    LowerError,
> {
    use exact_plan::{ActivatePolicy, PaintPolicy, RenderPolicy};
    let mut render = RenderPolicy::Client;
    let mut activate = ActivatePolicy::Inferred;
    let mut paint = PaintPolicy::Settled;
    for field in &row.fields {
        let word = match &field.value {
            Expr::Ident(word, _) => word.as_str(),
            _ => "",
        };
        let refusal = match (field.name.as_str(), word) {
            ("render", "client") => {
                render = RenderPolicy::Client;
                continue;
            }
            ("render", "build") => {
                render = RenderPolicy::Build;
                continue;
            }
            ("render", "cached") => {
                render = RenderPolicy::Cached;
                continue;
            }
            ("render", "request") => {
                render = RenderPolicy::Request;
                continue;
            }
            ("activate", "idle") => {
                activate = ActivatePolicy::Idle;
                continue;
            }
            ("activate", "never") => {
                activate = ActivatePolicy::Never;
                continue;
            }
            ("activate", "interaction") => {
                activate = ActivatePolicy::Interaction;
                continue;
            }
            ("paint", "settled") => {
                paint = PaintPolicy::Settled;
                continue;
            }
            ("paint", "boot") => {
                paint = PaintPolicy::Boot;
                continue;
            }
            // Checked by types (`pages=`, `width=`, `minWidth=`, `minPane=`, `maxPane=`,
            // `empty=`, `pending=`, `window=`, `detents=`) or `scroll=`.
            (
                "pages" | "scroll" | "detents" | "width" | "minWidth" | "minPane" | "maxPane"
                | "empty" | "pending" | "window",
                _,
            ) => {
                continue;
            }
            ("render", _) => "`render` is a word: client, build, cached or request".to_owned(),
            ("activate", _) => "`activate` is a word: idle, never or interaction".to_owned(),
            ("paint", _) => "`paint` is a word: settled or boot".to_owned(),
            (other, _) => format!(
                "a route has no field `{other}`: it takes `render=`, `activate=`, `paint=`, `pages=`, `scroll=`, `detents=`, `width=`, `minWidth=`, `minPane=`, `maxPane=`, `empty=`, `pending=`, or `window=`"
            ),
        };
        return err(
            "lower-route-field",
            format!("{refusal} (route `{}`)", row.name),
            field.span,
        );
    }
    // A parameterized route renders at build only the pages `pages=` lists
    // (LLP 1048.000 D2); `pages=` names pages a build or a server renders.
    let listed = row.fields.iter().any(|f| f.name == "pages");
    if render == RenderPolicy::Build
        && !listed
        && row.pattern.split('/').any(|s| s.starts_with(':'))
    {
        return err(
            "lower-route-field",
            format!(
                "route `{}` has parameters, so it renders at build only the pages `pages=source()` lists",
                row.name
            ),
            row.span,
        );
    }
    if listed && render == RenderPolicy::Client {
        return err(
            "lower-route-field",
            format!(
                "route `{}` renders on the client, so it has no pages to list: `pages=` goes with `render=build`, `cached` or `request`",
                row.name
            ),
            row.span,
        );
    }
    // A boot document is sent while a served page waits on its answers; a
    // page made at build, or on the client, waits on nothing a reader sees.
    if paint == PaintPolicy::Boot && !matches!(render, RenderPolicy::Cached | RenderPolicy::Request)
    {
        return err(
            "lower-route-field",
            format!(
                "route `{}` is not rendered per request, so it has no boot document to paint first: `paint=boot` goes with `render=cached` or `request`",
                row.name
            ),
            row.span,
        );
    }
    Ok((render, activate, paint))
}

/// Where an element sits relative to a navigation root (LLP 1038 D6, LLP
/// 1075.003 §3.7). Every host finds a root's routes among its own children
/// and among its linked tabpanels' children, and nowhere else: a route behind a
/// wrapper was ignored, with only a runtime log naming its key, so the compiler refuses it.
#[derive(Clone, Debug, Default)]
pub(crate) enum NavPlace {
    /// No navigation root encloses it.
    #[default]
    Outside,
    /// A root's child: the tags from the root down and any possible tab links.
    RootChild(Vec<String>, Vec<Expr>),
    /// A child of a root that holds tabs, whose routes are its tabpanels'
    /// children only (LLP 1075.003 §3.7).
    TabbedRootChild(Vec<String>, Vec<Expr>),
    /// A linked tabpanel's child, with the root's tab links.
    PanelChild(Vec<String>, Vec<Expr>),
    /// Deeper inside a root, behind a wrapper, outside any route.
    InRoot(Vec<String>, Vec<Expr>),
    /// Inside a route, with its literal primary scroller when known.
    InRoute(Option<std::rc::Rc<str>>),
}

/// @ref LLP 1116.006 D2 — the attribute marking a box as the split's own placeholder, written as
/// a literal: a wide window's split shows it in the detail pane while nothing is selected, and
/// it is no box anywhere else (its `display` is `none`, which the web shell overrides there).
pub(crate) fn split_placeholder(attrs: &[Attr]) -> Option<&Attr> {
    attrs.iter().find(|a| {
        a.name == "navigationSplit" && matches!(&a.value, Expr::Str(s, _) if s == "placeholder")
    })
}

impl NavPlace {
    fn is_root(&self, first_root: bool, attrs: &[Attr]) -> bool {
        first_root
            && matches!(self, NavPlace::Outside)
            && attrs.iter().any(|a| a.name == "navigationKey")
    }

    /// @ref LLP 1116 D6, LLP 1115 D5 — the app's first element carrying a
    /// `navigationKey` is the navigation root with or without
    /// `navigationBack`. One that names no Back control is given the empty
    /// name, which no element's `id` carries: every host and the runner
    /// find the root by that attribute, and the platform's Back from a
    /// route is then the root's `navigate`, else the router's own `back`.
    pub(crate) fn unnamed(
        &self,
        first_root: bool,
        attrs: &[Attr],
        span: Span,
    ) -> Option<Vec<Attr>> {
        let has = |name: &str| attrs.iter().any(|a| a.name == name);
        (self.is_root(first_root, attrs) && !has("navigationBack")).then(|| {
            let mut attrs = attrs.to_vec();
            attrs.push(Attr {
                name: "navigationBack".into(),
                value: Expr::Str(String::new(), span),
                span,
                written: crate::IMPLIED,
            });
            attrs
        })
    }

    /// @ref LLP 1116.007 D5 — a route whose scroll is a grouped list is on
    /// the grouped page's ground (the metric `grouped-page-ground`), bar to
    /// bottom edge: on iOS the role `-exact-grouped-background`, as a
    /// hand-built `UITableViewController`'s screen is, so what sits between
    /// the `header` and the list (a segmented switcher, a summary) is on the
    /// list's grey, not the page's white; on the web the page's own ground,
    /// on which the list's cards stand. The row is the compiler's, set and
    /// not written (LLP 1115.000 D2), and pushed before the author's, so a
    /// `background-color` on the route (or its class) wins; a box between
    /// the header and the list paints its own, over it. Each host resolves
    /// the role its own way (`systemGroupedBackground` on iOS). `None` where
    /// this is no route, or the route's scroll is anything else or cannot be
    /// told.
    pub(crate) fn grouped_page(
        &self,
        tag: &str,
        attrs: &[Attr],
        children: &[Node],
        span: Span,
    ) -> Option<Vec<Attr>> {
        let has = |name: &str| attrs.iter().any(|a| a.name == name);
        if !self.is_route(attrs)
            || has("background-color")
            || !scrolls_a_grouped_list(tag, attrs, children)
        {
            return None;
        }
        let role = Attr {
            name: "background-color".into(),
            value: Expr::Str(crate::metrics::grouped("page-ground"), span),
            span,
            written: crate::IMPLIED,
        };
        Some([&[role][..], attrs].concat())
    }

    /// @ref LLP 1116.009 D3 — a sheet is never transparent: a route that
    /// `navigationPresentation="modal"` presents is on the page's own ground,
    /// `-exact-background`, unless its author said otherwise. A hand-built
    /// UIKit sheet is never see-through: it has the system background, or
    /// below its large detent UIKit's glass, to which the iOS host leaves
    /// this ground (LLP 1141.001 D3); a web or Mac host
    /// keeps the covered route in view, so a form whose author wrote no
    /// background would be see-through there. The row is the compiler's, set and not written (LLP
    /// 1115.000 D2) and pushed before the author's, as `grouped_page`'s is,
    /// so a `background-color` on the route (or its class) wins; and it runs
    /// after it, so a sheet that scrolls a grouped list is on that grey. A
    /// presentation that is computed is not told, and `None` is a route that
    /// is not a sheet, or already says its ground.
    pub(crate) fn sheet_page(&self, attrs: &[Attr], span: Span) -> Option<Vec<Attr>> {
        let has = |name: &str| attrs.iter().any(|a| a.name == name);
        let route = self.is_route(attrs);
        let modal = attrs
            .iter()
            .rev()
            .find(|a| a.name == "navigationPresentation");
        if !route
            || has("background-color")
            || !matches!(modal.map(|a| &a.value), Some(Expr::Str(s, _)) if s == "modal")
        {
            return None;
        }
        let role = Attr {
            name: "background-color".into(),
            value: Expr::Str("-exact-background".into(), span),
            span,
            written: crate::IMPLIED,
        };
        Some([&[role][..], attrs].concat())
    }

    pub(crate) fn primary_scroll(&self, attrs: &[Attr]) -> bool {
        let Self::InRoute(Some(name)) = self else {
            return false;
        };
        attrs
            .iter()
            .rfind(|a| a.name == "id")
            .is_some_and(|a| matches!(&a.value, Expr::Str(id, _) if id == name.as_ref()))
    }

    /// Whether an element here with `attrs` is a route: a child of the
    /// navigation root or of a linked `role="tabpanel"` in it, with a `navigationKey`.
    pub(crate) fn is_route(&self, attrs: &[Attr]) -> bool {
        let has = |name: &str| attrs.iter().any(|a| a.name == name);
        matches!(self, NavPlace::RootChild(..) | NavPlace::PanelChild(..))
            && has("navigationKey")
            && !has("navigationBack")
    }

    /// The place of `tag`'s children, or the refusal of a route `tag` that
    /// no host would find here.
    pub(crate) fn enter(
        &self,
        first_root: bool,
        tag: &str,
        attrs: &[Attr],
        children: &[Node],
        span: Span,
    ) -> Result<NavPlace, LowerError> {
        let has = |name: &str| attrs.iter().any(|a| a.name == name);
        let path = |p: &[String]| [p, &[tag.to_string()]].concat();
        let root = self.is_root(first_root, attrs);
        if has("navigationKey") && has("navigationBack") && !root {
            return err(
                "lower-route-place",
                "`navigationKey` with `navigationBack` marks a navigation root, which must be the app view's first element, outside any wrapper, branch or existing navigation root. Move the pair onto that first element and put the keyed screens directly inside it or its linked tabpanels (docs/recipes/navigation-stack.md)",
                attrs.iter().find(|a| a.name == "navigationBack").unwrap().span,
            );
        }
        // @ref LLP 1115.000 D5.2 — the bar is each route's, so `navigationBar`
        // is a route's word: on the root or on a box inside a screen no host
        // reads it, and the screen would keep the bar it meant to drop.
        if has("navigationBar") && (!has("navigationKey") || has("navigationBack")) {
            let on = if has("navigationKey") {
                "the navigation root"
            } else {
                "an element with no `navigationKey`"
            };
            return err(
                "lower-route-bar",
                format!("`navigationBar` is on {on}, where no host reads it: it belongs to a route (an element with a `navigationKey`, a child of the navigation root or of a linked `role=\"tabpanel\"` in it) and says whether that one screen shows the platform's navigation bar. Move it onto each route that draws its own chrome (docs/recipes/navigation-stack.md)"),
                attrs
                    .iter()
                    .find(|a| a.name == "navigationBar")
                    .map_or(span, |a| a.span),
            );
        }
        // Only a route is presented. gradebook wrote `navigationPresentation="modal"` on the
        // root of a form component its stack drew with no `navigationKey`: every host drew
        // the form in place, and on iOS its header sat under the status bar, where Save and
        // Cancel got no touches.
        if let Some(a) = attrs
            .iter()
            .rev()
            .find(|a| a.name == "navigationPresentation")
            .filter(|a| {
                !has("navigationKey") && !matches!(&a.value, Expr::Str(s, _) if s.is_empty())
            })
        {
            return err(
                "lower-route-place",
                format!("`navigationPresentation` is on a `{tag}` with no `navigationKey`, which is no route, so no host presents it: it is drawn in place, and on iOS what it draws at the screen's top sits under the status bar, where its buttons get no touches. A sheet is a route: write `navigationKey` (the entry's id, `${{e.id}}`) and `navigationPresentation` on the stack's child that draws this; or pass the id into this component and write `navigationKey` here beside it (docs/recipes/edit-sheet.md)"),
                a.span,
            );
        }
        // A sheet opens at one of its own heights, which its route says; a
        // list the compiler cannot read is given the benefit of the doubt
        // (iOS journals a miss).
        if let Some(a) = attrs
            .iter()
            .rev()
            .find(|a| a.name == "navigationInitialDetent")
        {
            if !self.is_route(attrs) {
                return err(
                    "lower-attr-value",
                    "`navigationInitialDetent` is read only on a route (an element with a `navigationKey`, a child of the navigation root or of a linked `role=\"tabpanel\"` in it), beside its `navigationDetent`: move both onto the sheet's route",
                    a.span,
                );
            }
            // Empty, as `navigationDetent=""` is, it is unsaid: the first.
            if matches!(&a.value, Expr::Str(word, _) if !word.is_empty() && !crate::vocab::detent_word(word))
            {
                return err(
                    "lower-attr-value",
                    "`navigationInitialDetent` takes one word of the route's `navigationDetent`, the height its sheet opens at",
                    a.span,
                );
            }
            let detents = attrs.iter().rev().find(|a| a.name == "navigationDetent");
            // The words, and whether the route wrote them.
            let heights = match detents.map(|a| &a.value) {
                Some(Expr::Str(s, _)) if !s.trim().is_empty() => Some((s.as_str(), true)),
                Some(Expr::Str(..)) | None => Some(("large", false)),
                Some(_) => None,
            };
            if let (Expr::Str(word, _), Some((heights, written))) = (&a.value, heights) {
                if !word.is_empty() && !heights.split(' ').any(|w| w == word) {
                    let said = if written {
                        format!("`navigationDetent=\"{heights}\"`")
                    } else {
                        "`large` alone, as the route says no `navigationDetent`".into()
                    };
                    return err(
                        "lower-attr-value",
                        format!("`navigationInitialDetent=\"{word}\"` is not one of this sheet's heights, {said}; it names the one of them the sheet opens at"),
                        a.span,
                    );
                }
            }
        }
        // @ref LLP 1116.006 D2 — the split's placeholder is a box in the root route; a route
        // marked so would never show.
        if let Some(a) = split_placeholder(attrs).filter(|_| has("navigationKey")) {
            return err(
                "lower-attr-value",
                "`navigationSplit=\"placeholder\"` marks a box inside the stack's root route, which a wide window shows in the detail pane while nothing is selected; on a route it would hide the route. Put it on a box in the route (docs/recipes/navigation-stack.md)",
                a.span,
            );
        }
        if root {
            let path = vec![tag.to_string()];
            let (tabs, tabbed) = linked_tabs(children);
            return Ok(if tabbed {
                NavPlace::TabbedRootChild(path, tabs)
            } else {
                NavPlace::RootChild(path, tabs)
            });
        }
        if has("navigationKey") {
            let shown = match self {
                NavPlace::InRoot(p, _) => p.join(" > "),
                // @ref LLP 1116.020 D2 — 's contacts took its add sheet out of the
                // tab's stack and drew it beside the tabs: no host presented it, and its
                // header sat under the status bar with Save and Cancel dead.
                NavPlace::TabbedRootChild(..) => {
                    let modal = attrs.iter().rev().find(|a| a.name == "navigationPresentation");
                    let sheet = if modal.is_some() {
                        " (a `navigationPresentation=\"modal\"` here is no sheet: it is drawn over the page, its header under the status bar)"
                    } else {
                        ""
                    };
                    return err(
                        "lower-route-place",
                        format!("this `{tag}` has a `navigationKey` beside the root's tabpanels; with tabs every host finds routes only among a tabpanel's children, so this one is never a route{sheet}. Render it in the tab's stack, in the panel's `for e in t.stack` with the other routes and not filtered out of it: a modal route there is presented as a sheet over the tabs (docs/contract-for-agents.md, \"Tabs and stacks\")"),
                        modal.map_or(span, |a| a.span),
                    );
                }
                NavPlace::InRoute(_) => {
                    return err(
                        "lower-route-place",
                        format!("this `{tag}` has a `navigationKey` inside another route; a route is a child of the navigation root or of a linked `role=\"tabpanel\"` in it, never of a route, so no host would show it"),
                        span,
                    )
                }
                NavPlace::Outside => return Ok(NavPlace::Outside),
                _ => {
                    return check_scroll(tag, attrs, children).map(NavPlace::InRoute);
                }
            };
            return err(
                "lower-route-place",
                format!("this `{tag}` has a `navigationKey` but sits at `{shown} > {tag}`; the hosts find a route only as a child of the navigation root (the app view's first element, carrying `navigationKey`) or of a linked `role=\"tabpanel\"` in it, so this one is never shown. Put the route directly in the root or a linked panel; move any wrapper's layout onto the route or inside it (docs/contract-for-agents.md, \"Tabs and stacks\")"),
                span,
            );
        }
        // A computed role or link may name a tabpanel; a literal mismatch cannot.
        let panel = attrs
            .iter()
            .rev()
            .find(|a| a.name == "role")
            .is_some_and(|a| match &a.value {
                Expr::Str(v, _) => v == "tabpanel",
                _ => true,
            });
        Ok(match self {
            NavPlace::RootChild(p, tabs)
            | NavPlace::TabbedRootChild(p, tabs)
            | NavPlace::PanelChild(p, tabs)
            | NavPlace::InRoot(p, tabs) => {
                let id = attrs.iter().rev().find(|a| a.name == "id");
                if panel && id.is_some_and(|a| tabs.iter().any(|tab| may_name(tab, &a.value))) {
                    NavPlace::PanelChild(path(p), tabs.clone())
                } else {
                    NavPlace::InRoot(path(p), tabs.clone())
                }
            }
            other => other.clone(),
        })
    }
}

/// Possible links from the first linked tablist, as hosts discover it. Computed roles allow
/// panel routes without ruling out root-child routes.
fn linked_tabs(children: &[Node]) -> (Vec<Expr>, bool) {
    struct Name<'a> {
        value: &'a Expr,
        literal_role: bool,
        unconditional: bool,
    }
    struct List<'a> {
        literal_role: bool,
        unconditional: bool,
        controls: Vec<Name<'a>>,
    }
    let (mut lists, mut panels): (Vec<List<'_>>, Vec<Name<'_>>) = (Vec::new(), Vec::new());
    let mut stack: Vec<_> = children
        .iter()
        .rev()
        .map(|n| (n, None::<usize>, true))
        .collect();
    while let Some((node, in_list, unconditional)) = stack.pop() {
        match node {
            Node::Element {
                attrs, children, ..
            } => {
                if attrs.iter().any(|a| a.name == "navigationKey") {
                    continue;
                }
                let value = |name| {
                    attrs
                        .iter()
                        .rev()
                        .find(|a| a.name == name)
                        .map(|a| &a.value)
                };
                let role = value("role");
                let may_be = |word| {
                    role.is_some_and(|role| match role {
                        Expr::Str(r, _) => r == word,
                        _ => true,
                    })
                };
                let literal_role = matches!(role, Some(Expr::Str(..)));
                if let Some(index) = in_list.filter(|_| may_be("tab")) {
                    if let Some(value) = value("aria-controls") {
                        lists[index].controls.push(Name {
                            value,
                            literal_role,
                            unconditional,
                        });
                    }
                }
                if may_be("tabpanel") {
                    if let Some(value) = value("id") {
                        panels.push(Name {
                            value,
                            literal_role,
                            unconditional,
                        });
                    }
                }
                let list = may_be("tablist").then(|| {
                    let index = lists.len();
                    lists.push(List {
                        literal_role,
                        unconditional,
                        controls: Vec::new(),
                    });
                    index
                });
                stack.extend(children.iter().rev().map(|n| (n, list, unconditional)));
            }
            Node::When {
                then, otherwise, ..
            } => {
                stack.extend(
                    then.iter()
                        .chain(otherwise)
                        .rev()
                        .map(|n| (n, in_list, false)),
                );
            }
            Node::Each { body, .. } => {
                stack.extend(body.iter().rev().map(|n| (n, in_list, false)));
            }
            Node::Match { some, none, .. } => {
                stack.extend(some.1.iter().chain(none).rev().map(|n| (n, in_list, false)));
            }
            Node::MatchArms { arms, .. } => {
                for arm in arms.iter().rev() {
                    stack.extend(arm.body.iter().rev().map(|n| (n, in_list, false)));
                }
            }
            Node::Let { body, .. } | Node::WithStyle { body, .. } | Node::Section { body, .. } => {
                stack.extend(body.iter().rev().map(|n| (n, in_list, unconditional)));
            }
            Node::Use { .. }
            | Node::Children { .. }
            | Node::Empty(_)
            | Node::Hole(_)
            | Node::Slot { .. } => {}
        }
    }
    let (mut controls, mut tabbed) = (Vec::new(), false);
    for list in lists {
        let mut selected = false;
        for control in list.controls {
            for panel in &panels {
                if !may_name(control.value, panel.value) {
                    continue;
                }
                controls.push(control.value.clone());
                let literal_roles = list.literal_role && control.literal_role && panel.literal_role;
                tabbed |= literal_roles;
                selected |= literal_roles
                    && list.unconditional
                    && control.unconditional
                    && panel.unconditional
                    && matches!((control.value, panel.value), (Expr::Str(..), Expr::Str(..)));
            }
        }
        // A later list can own the stack only while an earlier one's links are uncertain.
        if selected {
            break;
        }
    }
    (controls, tabbed)
}

fn may_name(control: &Expr, panel: &Expr) -> bool {
    match (control, panel) {
        (Expr::Str(a, _), Expr::Str(b, _)) => a == b,
        _ => true,
    }
}

// A choice is closed only when both branches have known ids.
pub(super) fn matches_id(value: &Expr, name: &str) -> Option<bool> {
    match value {
        Expr::Str(id, _) => Some(id == name),
        Expr::Ternary(_, a, b, _) => Some(matches_id(a, name)? | matches_id(b, name)?),
        _ => None,
    }
}

/// A route's literal `navigationScroll` names its content scroller by HTML
/// id (LLP 1075.003 §3.5), resolved inside the route as `navigationBack` is.
/// Refused only where that provably fails: no element of the route can carry
/// the id, or every one that does is a plain box that never scrolls on y.
/// Anything the compiler cannot see through — an open id or overflow, a
/// class, an unexpanded use — is given the benefit.
fn check_scroll<'a>(
    tag: &'a str,
    attrs: &[Attr],
    children: &'a [Node],
) -> Result<Option<std::rc::Rc<str>>, LowerError> {
    let Some(named) = attrs.iter().rev().find(|a| a.name == "navigationScroll") else {
        return Ok(None);
    };
    let Expr::Str(name, _) = &named.value else {
        return Ok(None);
    };
    if name.is_empty() {
        return Ok(None);
    }
    let mut still = None;
    let mut could_scroll = |tag: &'a str, attrs: &[Attr]| {
        let Some(id) = attrs.iter().rfind(|a| a.name == "id") else {
            return false;
        };
        match matches_id(&id.value, name) {
            Some(false) => false,
            Some(true) if still_on_y(tag, attrs) => {
                still.get_or_insert((tag, id.span));
                false
            }
            _ => true,
        }
    };
    if could_scroll(tag, attrs)
        || Node::walk(children).any(|node| match node {
            Node::Element { tag, attrs, .. } => could_scroll(tag, attrs),
            Node::Use { .. } | Node::Children { .. } => true,
            _ => false,
        })
    {
        return Ok(Some(std::rc::Rc::from(name.as_str())));
    }
    match still {
        None => err(
            "lower-route-scroll",
            format!("this route's `navigationScroll=\"{name}\"` names no element: nothing in the route has `id=\"{name}\"`, so no host finds its content scroller (on iOS the large title stays still and nothing scrolls under the bar). Give the route's scroller, a `scroll` or `list` right after its `header`, `id=\"{name}\"`, or remove `navigationScroll` (docs/contract-for-agents.md, \"Routes and web documents\")"),
            named.span,
        ),
        Some((tag, span)) => err(
            "lower-route-scroll",
            format!("this route's `navigationScroll=\"{name}\"` names a `{tag}` that never scrolls on y: its overflow-y is visible or hidden, so it grows with or clips its content and the host has no scroller to follow (on iOS the large title stays still). Make `id=\"{name}\"` a `scroll` or `list` with `flex=1 min-height=0`, or give it `overflow-y=\"auto\"` and a bounded height (docs/contract-for-agents.md, \"Routes and web documents\")"),
            span,
        ),
    }
}

/// The tags that are plain boxes: they scroll only where an `overflow` row says so.
const PLAIN: &[&str] = &[
    "view", "box", "column", "row", "main", "header", "nav", "section", "footer", "article",
    "aside",
];

/// Whether a box provably never scrolls on y: a plain box, or a `scroll` or
/// `list` (whose block axis scrolls unless a row says otherwise), whose
/// literal overflow rows leave y visible or hidden, CSS's computation
/// included (a visible y beside a non-visible x computes to auto). A class,
/// a style or a computed row may say otherwise, so they are doubt.
fn still_on_y(tag: &str, attrs: &[Attr]) -> bool {
    let scrolls = matches!(tag, "scroll" | "list");
    if !scrolls && !PLAIN.contains(&tag) {
        return false;
    }
    let doubt = |a: &Attr| {
        matches!(a.name.as_str(), "class" | "className" | "style") || a.name.starts_with("ua:")
    };
    if attrs.iter().any(doubt) {
        return false;
    }
    let y = if scrolls { "scroll" } else { "visible" };
    crate::overflow::Overflow::of(attrs, y).scrolls_y() == Some(false)
}

/// Whether a route's content scroller is a grouped list (`list
/// appearance="auto"`, `listStyle` `inset-grouped` or `grouped`: the two that
/// draw the grouped grey), resolved as the hosts resolve it (LLP 1115.000
/// D11.1): the element a literal `navigationScroll` names by `id`, else the
/// shallowest one that scrolls on y, eight levels down at most, in tree
/// order at each depth. False where the compiler cannot tell (a computed
/// name or id, a class or a computed row on a box that may scroll): the
/// platform's default is then not supplied, as a doubt is never the author's
/// loss.
fn scrolls_a_grouped_list(tag: &str, attrs: &[Attr], children: &[Node]) -> bool {
    type El<'a> = (&'a str, &'a [Attr], &'a [Node]);
    // The elements `nodes` hold, through `if`, `for` and `match` but not
    // through an element, in order.
    fn level<'a>(nodes: &'a [Node], out: &mut Vec<El<'a>>) {
        for node in nodes {
            match node {
                Node::Element {
                    tag,
                    attrs,
                    children,
                    ..
                } => out.push((tag, attrs, children)),
                Node::Use { .. } => {}
                node => {
                    for list in node.child_lists() {
                        level(list, out);
                    }
                }
            }
        }
    }
    let grouped = |(tag, attrs, _): &El| {
        matches!(
            crate::grouped::style(tag, attrs),
            Ok(Some("inset-grouped" | "grouped"))
        )
    };
    let named = attrs.iter().rev().find(|a| a.name == "navigationScroll");
    let named = match named.map(|a| &a.value) {
        None => None,
        Some(Expr::Str(name, _)) if name.is_empty() => None,
        Some(Expr::Str(name, _)) => Some(name),
        Some(_) => return false,
    };
    if let Some(name) = named {
        // Every element of the route: the carriers of the id must all be
        // grouped lists, and a computed id may name another.
        let (mut carriers, mut all, mut stack) = (Vec::new(), Vec::new(), Vec::new());
        level(children, &mut stack);
        while let Some(el) = stack.pop() {
            all.push(el);
            level(el.2, &mut stack);
        }
        for el in all {
            match el.1.iter().rev().find(|a| a.name == "id").map(|a| &a.value) {
                Some(Expr::Str(id, _)) if id == name => carriers.push(el),
                Some(Expr::Str(..)) | None => {}
                Some(_) => return false,
            }
        }
        return !carriers.is_empty() && carriers.iter().all(grouped);
    }
    // The route itself comes first, as the hosts' search starts at it.
    let mut row: Vec<El> = vec![(tag, attrs, children)];
    for _ in 0..8 {
        for el in &row {
            match scrolls_y(el.0, el.1) {
                Some(false) => {}
                Some(true) => return grouped(el),
                None => return false,
            }
        }
        let mut next = Vec::new();
        for el in &row {
            level(el.2, &mut next);
        }
        if next.is_empty() {
            break;
        }
        row = next;
    }
    false
}

/// Whether a box scrolls on y by its literal rows, `None` where a class, a
/// style or a computed row may say otherwise: a `scroll` or `list` unless an
/// overflow row stills it, a plain box only by `overflow` `auto` or `scroll`.
fn scrolls_y(tag: &str, attrs: &[Attr]) -> Option<bool> {
    let scroller = matches!(tag, "scroll" | "list");
    if !scroller && !PLAIN.contains(&tag) {
        return Some(false);
    }
    for a in attrs {
        match a.name.as_str() {
            "class" | "style" => return None,
            "flex-direction" if scroller => return None,
            name if name.starts_with("ua:") => return None,
            _ => {}
        }
    }
    let y = if scroller { "scroll" } else { "visible" };
    crate::overflow::Overflow::of(attrs, y).scrolls_y()
}
