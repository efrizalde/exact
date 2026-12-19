//! @ref LLP 1038 D2/D3 — one checked table, four positional shapes, encoded paths.

use super::*;
use contract_syntax::RouteParamKindAst;

#[path = "routes_guards.rs"]
mod guards;
pub(super) use guards::check_route_guards;
#[path = "routes_pages.rs"]
mod pages;
pub use pages::is_external_pages_call;
pub(super) use pages::pages_source;

/// The router's table of the routes the author declared, unchecked: what a
/// location is matched against at run time (`Table::matches`), so what a
/// location written elsewhere (the manifest's `share_target.action`) is
/// checked against too.
pub fn table(routes: &contract_syntax::RoutesDecl) -> exact_route::Table {
    exact_route::Table {
        routes: routes
            .rows
            .iter()
            .map(|r| exact_route::Route {
                name: r.name.clone(),
                pattern: r.pattern.clone(),
                parent: r.parent,
                tab: r.tab,
                notfound: r.notfound,
                allowed_values: None,
            })
            .collect(),
    }
}

/// Why a pattern's escapes are not the one spelling of its URL, or None. The
/// URL Standard keeps an escape as written and the router compares paths as
/// serialized, while a host decodes every escape to find a file: an escape of
/// a character a path carries as itself (`%41`) or in lower case (`%c3`)
/// would be another route than the URL a browser sends for the same page.
/// Escapes of what a literal cannot hold raw (`%2F`, `%25`, `%3A`, …) stay.
fn escape_spelling(pattern: &str) -> Option<String> {
    // What a path carries as itself: printable ASCII that `canonical` leaves
    // raw and a literal admits, but `%` and `/`, which an escape alone means.
    let raw = |b: u8| (0x21..=0x7e).contains(&b) && !br#"%/\:?#*(){}+"<>^`|"#.contains(&b);
    let bytes = pattern.as_bytes();
    let (mut spelled, mut said, mut i) = (String::new(), None, 0);
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .filter(|h| h.iter().all(u8::is_ascii_hexdigit));
        let (Some(hex), b'%') = (hex, bytes[i]) else {
            let len = pattern[i..].chars().next().map_or(1, char::len_utf8);
            spelled.push_str(&pattern[i..i + len]);
            i += len;
            continue;
        };
        let escape = &pattern[i..i + 3];
        let byte = u8::from_str_radix(&escape[1..], 16).ok()?;
        if raw(byte) {
            said.get_or_insert(format!(
                "`{escape}` escapes `{}`, which a URL carries as itself",
                byte as char
            ));
            spelled.push(byte as char);
        } else {
            if hex.iter().any(u8::is_ascii_lowercase) {
                said.get_or_insert(format!(
                    "a browser writes `{escape}` as `{}`",
                    escape.to_ascii_uppercase()
                ));
            }
            spelled.push_str(&escape.to_ascii_uppercase());
        }
        i += 3;
    }
    said.map(|said| format!("{said}; the router matches a path only as written, while a host serves both spellings alike: write `{spelled}`"))
}

/// Check route order and shape against the supplied domains and locate the failing declaration.
pub fn check_table(
    routes: &contract_syntax::RoutesDecl,
    table: &exact_route::Table,
) -> Result<(), TypeError> {
    if let Err(e) = table.check() {
        let id = match e.code.as_str() {
            "route-duplicate" => "route-duplicate",
            "route-shadowed" => "route-shadowed",
            "route-parent-param" => "route-parent-param",
            "route-root" => "route-root",
            _ => "route-pattern",
        };
        return err(
            id,
            e.message,
            routes.rows.get(e.route).map_or(routes.span, |r| r.span),
        );
    }
    Ok(())
}

pub(super) fn declare(file: &File, shapes: &mut Shapes) -> Result<(), TypeError> {
    let Some(routes) = &file.routes else {
        return Ok(());
    };
    if file.components.is_empty() {
        return err(
            "analyze-routes-not-root",
            "`routes` belongs to the app's root file",
            routes.span,
        );
    }
    let mut table = table(routes);
    // A pure page list becomes known after its expression has been checked and evaluated.
    // An empty provisional domain can never shadow a later route.
    for (route, row) in table.routes.iter_mut().zip(&routes.rows) {
        if row
            .fields
            .iter()
            .any(|f| f.name == "pages" && !is_external_pages_call(&f.value, shapes))
        {
            route.allowed_values = Some(Vec::new());
        }
    }
    check_table(routes, &table)?;
    for route in &mut table.routes {
        route.allowed_values = None;
    }
    let check_pure_component = |attr_name: &str,
                                err_id: &'static str,
                                context: &str,
                                field: &contract_syntax::Attr|
     -> Result<(), TypeError> {
        let Expr::Ident(comp_name, _) = &field.value else {
            return err(
                err_id,
                format!("`{attr_name}=` on {context} must name a component"),
                field.span,
            );
        };
        let Some(comp) = file.components.iter().find(|c| c.name == *comp_name) else {
            return err(
                err_id,
                format!("`{attr_name}=` on {context} names unknown component `{comp_name}`"),
                field.span,
            );
        };
        let has_required_prop = !comp.props.is_empty();
        let has_effects = !comp.resources.is_empty() || !comp.mutations.is_empty();
        if has_required_prop || has_effects {
            return err(
                err_id,
                format!(
                    "`{attr_name}=` component `{comp_name}` on {context} must be a pure view with no required props, resources, or mutations"
                ),
                field.span,
            );
        }
        Ok(())
    };
    // Validate optional `shell=<Component>` and `pending=<Component>` header attributes.
    for field in &routes.fields {
        if field.name == "shell" {
            let Expr::Ident(comp_name, _) = &field.value else {
                return err(
                    "route-shell",
                    "`shell=` on `routes` takes a component name (e.g. `shell=ShopShell`)",
                    field.span,
                );
            };
            if !file.components.iter().any(|c| c.name == *comp_name) {
                return err(
                    "syntax-unknown-component",
                    file.unknown_component_message(comp_name),
                    field.span,
                );
            }
        } else if field.name == "pending" {
            check_pure_component("pending", "route-guard-pending-pure", "`routes`", field)?;
        }
    }
    let check_enum = |kind: &contract_syntax::RouteParamKindAst,
                      span: Span|
     -> Result<(), TypeError> {
        if let contract_syntax::RouteParamKindAst::Enum(ename) = kind {
            let Some(decl) = file.enums.iter().find(|e| e.name == *ename) else {
                return err(
                    "route-param-type",
                    format!("route parameter enum `{ename}` is not declared"),
                    span,
                );
            };
            if decl.variants.is_empty() || decl.variants.iter().any(|v| !v.fields.is_empty()) {
                return err(
                    "route-param-type",
                    format!("route parameter enum `{ename}` must be a non-empty closed unit enum"),
                    span,
                );
            }
        }
        Ok(())
    };
    shapes.route_slot = Some(routes.slot.clone());
    // Track effective minWidth and minPane per split route for nested monotonicity
    // validation (`LLP 1212.000` D2, `LLP 1212.002` D2).
    let mut split_min_widths: Vec<Option<u32>> = vec![None; routes.rows.len()];
    let mut split_min_panes: Vec<Option<u32>> = vec![None; routes.rows.len()];
    for (row_idx, row) in routes.rows.iter().enumerate() {
        if let Some(comp) = &row.component {
            shapes.route_components.insert(comp.clone());
        }
        if !row.notfound && row.tab {
            shapes.route_tabs.insert(row.name.clone());
        }
        if row.split {
            if row.notfound || row.presentation.is_some() {
                return err(
                    "route-split-modal",
                    format!(
                        "`split` on route `{}` cannot be combined with `modal`, `fullscreen`, `modal-on-compact`, or `notfound`",
                        row.name
                    ),
                    row.span,
                );
            }
            let has_push_child = routes.rows.iter().any(|child| {
                !child.notfound && child.parent == Some(row_idx) && child.presentation.is_none()
            });
            if !has_push_child {
                return err(
                    "route-split-leaf",
                    format!(
                        "`split` on route `{}` has no non-modal child route to project into its detail column; nest a child route or remove `split`",
                        row.name
                    ),
                    row.span,
                );
            }
            let mut split_ancestors = 0usize;
            let mut parent_min_width: Option<u32> = None;
            let mut parent_min_pane: Option<u32> = None;
            let mut cur = row.parent;
            while let Some(p) = cur {
                if routes.rows[p].split {
                    split_ancestors += 1;
                    if parent_min_width.is_none() {
                        parent_min_width = split_min_widths[p];
                        parent_min_pane = split_min_panes[p];
                    }
                }
                cur = routes.rows[p].parent;
            }
            if split_ancestors >= 2 {
                return err(
                    "route-split-depth",
                    format!(
                        "`split` on route `{}` exceeds maximum depth of two nested splits (three columns)",
                        row.name
                    ),
                    row.span,
                );
            }
            let mut width: u32 = 320;
            let mut min_width: u32 = 600;
            let mut min_pane: Option<(u32, Span)> = None;
            let mut max_pane: Option<(u32, Span)> = None;
            let parse_pos_u32 =
                |field_name: &str, f: &contract_syntax::Attr| -> Result<u32, TypeError> {
                    let Expr::Number(n, _) = f.value else {
                        return err(
                            "route-split-width",
                            format!(
                                "`{field_name}=` on split route `{}` must be a positive integer",
                                row.name
                            ),
                            f.span,
                        );
                    };
                    if !n.is_finite() || n <= 0.0 || n.fract() != 0.0 || n > u32::MAX as f64 {
                        return err(
                            "route-split-width",
                            format!(
                                "`{field_name}=` on split route `{}` must be a positive integer",
                                row.name
                            ),
                            f.span,
                        );
                    }
                    Ok(n as u32)
                };
            for field in &row.fields {
                match field.name.as_str() {
                    "width" => width = parse_pos_u32("width", field)?,
                    "minWidth" => min_width = parse_pos_u32("minWidth", field)?,
                    "minPane" => min_pane = Some((parse_pos_u32("minPane", field)?, field.span)),
                    "maxPane" => max_pane = Some((parse_pos_u32("maxPane", field)?, field.span)),
                    "empty" => {
                        check_pure_component(
                            "empty",
                            "route-split-empty",
                            &format!("split route `{}`", row.name),
                            field,
                        )?;
                    }
                    _ => {}
                }
            }
            match (min_pane, max_pane) {
                (Some((lo, lo_span)), Some((hi, _))) => {
                    if lo >= hi {
                        return err(
                            "route-split-width",
                            format!(
                                "`minPane={lo}` on split route `{}` must be strictly less than `maxPane={hi}`",
                                row.name
                            ),
                            lo_span,
                        );
                    }
                    if width < lo || width > hi {
                        return err(
                            "route-split-width",
                            format!(
                                "`width={width}` on split route `{}` must lie within `minPane={lo}`..=`maxPane={hi}`",
                                row.name
                            ),
                            row.span,
                        );
                    }
                }
                (Some((_, sp)), None) => {
                    return err(
                        "route-split-field",
                        format!(
                            "`minPane=` on split route `{}` requires a paired `maxPane=`",
                            row.name
                        ),
                        sp,
                    );
                }
                (None, Some((_, sp))) => {
                    return err(
                        "route-split-field",
                        format!(
                            "`maxPane=` on split route `{}` requires a paired `minPane=`",
                            row.name
                        ),
                        sp,
                    );
                }
                (None, None) => {}
            }
            if min_width <= width {
                return err(
                    "route-split-width",
                    format!(
                        "`minWidth={min_width}` on split route `{}` must be greater than `width={width}`",
                        row.name
                    ),
                    row.span,
                );
            }
            if let Some(p_min) = parent_min_width {
                if min_width < p_min {
                    return err(
                        "route-split-width",
                        format!(
                            "nested split route `{}` has `minWidth={min_width}` smaller than parent split `minWidth={p_min}`",
                            row.name
                        ),
                        row.span,
                    );
                }
            }
            let eff_min_pane = min_pane.map_or(width, |(lo, _)| lo);
            if let Some(p_min_pane) = parent_min_pane {
                if min_pane.is_some() && p_min_pane.saturating_add(eff_min_pane) >= min_width {
                    return err(
                        "route-split-width",
                        format!(
                            "nested split route `{}` requires `parent.minPane ({p_min_pane}) + minPane ({eff_min_pane}) < minWidth ({min_width})`",
                            row.name
                        ),
                        row.span,
                    );
                }
            }
            split_min_widths[row_idx] = Some(min_width);
            split_min_panes[row_idx] = Some(eff_min_pane);
        } else {
            for field in &row.fields {
                if matches!(
                    field.name.as_str(),
                    "width" | "minWidth" | "minPane" | "maxPane" | "empty"
                ) {
                    return err(
                        "route-split-field",
                        format!(
                            "`{}=` belongs only on a `split` route (route `{}`)",
                            field.name, row.name
                        ),
                        field.span,
                    );
                }
            }
        }
        for field in &row.fields {
            if field.name == "detents" {
                let is_modal = matches!(
                    row.presentation.as_deref(),
                    Some("modal" | "modal-on-compact" | "inspector")
                );
                if row.notfound || row.split || !is_modal {
                    return err(
                        "route-detents",
                        format!(
                            "`detents=` belongs only on a `modal` or `modal-on-compact` route (route `{}`)",
                            row.name
                        ),
                        field.span,
                    );
                }
                let Expr::Str(raw, _) = &field.value else {
                    return err(
                        "route-detents",
                        format!(
                            "`detents=` on route `{}` must be a string literal (e.g. \"medium,large\")",
                            row.name
                        ),
                        field.span,
                    );
                };
                let words: Vec<&str> = raw
                    .split(|c: char| c == ',' || c.is_ascii_whitespace())
                    .filter(|w| !w.is_empty())
                    .collect();
                let valid_detent = |w: &str| {
                    matches!(w, "large" | "medium" | "fit-content")
                        || w.parse::<f64>().is_ok_and(|h| h.is_finite() && h > 0.0)
                        || w.strip_suffix('%').is_some_and(|p| {
                            p.parse::<f64>()
                                .is_ok_and(|p| p.is_finite() && p > 0.0 && p <= 100.0)
                        })
                };
                if words.is_empty() || !words.iter().all(|w| valid_detent(w)) {
                    return err(
                        "route-detents",
                        format!(
                            "invalid `detents=\"{raw}\"` on route `{}`: use `medium`, `large`, `fit-content`, a positive height, or a percentage (1%..=100%)",
                            row.name
                        ),
                        field.span,
                    );
                }
            }
            if field.name == "pending" {
                check_pure_component(
                    "pending",
                    "route-guard-pending-pure",
                    &format!("route `{}`", row.name),
                    field,
                )?;
            }
            if field.name == "window" {
                let valid = matches!(
                    &field.value,
                    Expr::Ident(w, _) if matches!(w.as_str(), "current" | "reuse" | "single" | "new")
                );
                if row.notfound || !valid {
                    return err(
                        "route-window-policy",
                        format!(
                            "`window=` on route `{}` must be one of `current`, `reuse`, `single`, or `new` (and cannot be set on `notfound`)",
                            row.name
                        ),
                        field.span,
                    );
                }
            }
        }
        if let Some(message) = escape_spelling(&row.pattern) {
            return err(
                "route-pattern",
                format!("route {}: {message}", row.name),
                row.span,
            );
        }
        for pp in &row.path_params {
            check_enum(&pp.kind, pp.span)?;
            shapes
                .route_param_kinds
                .insert((row.name.clone(), pp.name.clone()), pp.kind.clone());
        }
        for qp in &row.query_params {
            check_enum(&qp.kind, qp.span)?;
            shapes
                .route_query_kinds
                .insert((row.name.clone(), qp.name.clone()), qp.kind.clone());
        }
        if let Some(guard) = &row.guard {
            let Some(target) = routes
                .rows
                .iter()
                .find(|r| !r.notfound && r.name == guard.redirect_to)
            else {
                return err(
                    "route-guard-target",
                    format!(
                        "guard on route `{}` redirects to unknown route `{}`",
                        row.name, guard.redirect_to
                    ),
                    guard.span,
                );
            };
            let has_path_param = !target.path_params.is_empty()
                || target.pattern.split('/').any(|s| s.starts_with(':'));
            let has_required_query = target
                .query_params
                .iter()
                .any(|q| q.default_value.is_none());
            if has_path_param || has_required_query {
                return err(
                    "route-guard-target-params",
                    format!(
                        "guard on route `{}` cannot redirect to `{}` because target routes may not require path or query parameters",
                        row.name, target.name
                    ),
                    guard.span,
                );
            }
        }
    }
    // Propagate parent guards onto nested descendants, verify acyclicity (DAG),
    // and refuse `render=build` / `render=cached` on guarded routes (`LLP 1212.001` D1).
    let mut expanded_edges: Vec<Vec<(usize, Span)>> = vec![Vec::new(); routes.rows.len()];
    for (row_idx, row) in routes.rows.iter().enumerate() {
        let mut chain = Vec::new();
        let mut cur = Some(row_idx);
        while let Some(ci) = cur {
            chain.push(ci);
            cur = routes.rows[ci].parent;
        }
        chain.reverse();
        for ci in chain {
            if let Some(g) = &routes.rows[ci].guard {
                if let Some(target_idx) = routes
                    .rows
                    .iter()
                    .position(|r| !r.notfound && r.name == g.redirect_to)
                {
                    if !expanded_edges[row_idx]
                        .iter()
                        .any(|(t, _)| *t == target_idx)
                    {
                        expanded_edges[row_idx].push((target_idx, g.span));
                    }
                }
            }
        }
        if !expanded_edges[row_idx].is_empty() {
            for field in &row.fields {
                if field.name == "render"
                    && matches!(&field.value, Expr::Ident(w, _) if matches!(w.as_str(), "build" | "cached"))
                {
                    return err(
                        "route-guard-static-render",
                        format!(
                            "guarded route `{}` cannot use `render=build` or `render=cached` (P13)",
                            row.name
                        ),
                        field.span,
                    );
                }
            }
        }
    }
    let mut color = vec![0u8; routes.rows.len()];
    fn guard_dfs(
        u: usize,
        edges: &[Vec<(usize, Span)>],
        rows: &[contract_syntax::RouteDecl],
        color: &mut [u8],
    ) -> Result<(), TypeError> {
        color[u] = 1;
        for &(v, span) in &edges[u] {
            if color[v] == 1 {
                return err(
                    "route-guard-cycle",
                    format!(
                        "route guard redirect cycle involving `{}` -> `{}`",
                        rows[u].name, rows[v].name
                    ),
                    span,
                );
            }
            if color[v] == 0 {
                guard_dfs(v, edges, rows, color)?;
            }
        }
        color[u] = 2;
        Ok(())
    }
    for i in 0..routes.rows.len() {
        if color[i] == 0 && !expanded_edges[i].is_empty() {
            guard_dfs(i, &expanded_edges, &routes.rows, &mut color)?;
        }
    }
    // Validate static acyclic single-hop redirect rows (`LLP 1209` D1/D2).
    fn segs_of(p: &str) -> Vec<&str> {
        p.split('/').filter(|s| !s.is_empty()).collect()
    }
    fn intersects(a: &[&str], b: &[&str]) -> bool {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(x, y)| x == y || x.starts_with(':') || y.starts_with(':'))
    }
    let mut redirect_patterns: Vec<Vec<&str>> = Vec::with_capacity(routes.redirects.len());
    for rd in &routes.redirects {
        if !matches!(rd.status, 301 | 302 | 307 | 308) {
            return err(
                "route-redirect",
                format!(
                    "redirect status `{}` must be 301, 302, 307, or 308",
                    rd.status
                ),
                rd.span,
            );
        }
        if !rd.from_pattern.starts_with('/') {
            return err(
                "route-redirect",
                format!("redirect pattern `{}` must start with `/`", rd.from_pattern),
                rd.span,
            );
        }
        for tp in &rd.typed_params {
            check_enum(&tp.kind, tp.span)?;
        }
        let rsegs = segs_of(&rd.from_pattern);
        if redirect_patterns
            .iter()
            .any(|prev| intersects(prev, &rsegs))
        {
            return err(
                "route-redirect",
                format!(
                    "redirect pattern `{}` overlaps an earlier redirect",
                    rd.from_pattern
                ),
                rd.span,
            );
        }
        // A literal redirect may reclaim a retired slug from a closed-domain static
        // `pages=` route (`LLP 1235` D2: e.g. `redirect "/docs/intro" -> home` after
        // removing `"intro"` from `doc "/docs/:slug" render=build pages=slugs`);
        // `contract/cli/src/route_pages.rs` still rejects any overlap with an active
        // enumerated slug!
        let overlaps_route = routes.rows.iter().filter(|r| !r.notfound).any(|r| {
            if !intersects(&segs_of(&r.pattern), &rsegs) {
                return false;
            }
            let is_literal_redirect = !rsegs.iter().any(|s| s.starts_with(':'));
            let is_static_pages_route = r
                .fields
                .iter()
                .any(|f| f.name == "pages" && !is_external_pages_call(&f.value, shapes));
            !(is_literal_redirect && is_static_pages_route)
        });
        if overlaps_route {
            return err(
                "route-redirect",
                format!(
                    "redirect pattern `{}` overlaps a declared route pattern (redirects must be disjoint and acyclic)",
                    rd.from_pattern
                ),
                rd.span,
            );
        }
        let Some(target) = routes
            .rows
            .iter()
            .find(|r| !r.notfound && r.name == rd.to_route)
        else {
            return err(
                "route-redirect",
                format!("redirect targets unknown route `{}`", rd.to_route),
                rd.span,
            );
        };
        let src_captures: std::collections::BTreeSet<&str> =
            rsegs.iter().filter_map(|s| s.strip_prefix(':')).collect();
        for dst in segs_of(&target.pattern)
            .iter()
            .filter_map(|s| s.strip_prefix(':'))
        {
            if !src_captures.contains(dst) {
                return err(
                    "route-redirect",
                    format!(
                        "redirect `{}` -> `{}` is missing capture `:{dst}` required by target pattern `{}`",
                        rd.from_pattern, rd.to_route, target.pattern
                    ),
                    rd.span,
                );
            }
        }
        redirect_patterns.push(rsegs);
    }
    // @ref LLP 1116.009 D2 — the `notfound` the compiler writes, beside the
    // table the author wrote and checked: the check above is of that table,
    // so a missing `/` is still refused.
    if contract_syntax::implicit_notfound(file) {
        table.routes.push(exact_route::Route {
            name: "notfound".into(),
            pattern: String::new(),
            parent: None,
            tab: false,
            notfound: true,
            allowed_values: None,
        });
    }
    for s in &file.shapes {
        if matches!(
            s.name.as_str(),
            "Router" | "Tab" | "Entry" | "Params" | "SharedFiles"
        ) {
            return err(
                "type-shape-reserved",
                format!("`{}` is declared by `routes`", s.name),
                s.span,
            );
        }
    }
    let record = |name: &str| Ty::Record(name.into());
    let list = |ty| Ty::List(Box::new(ty));
    for (name, fields) in [
        (
            "Router",
            vec![
                ("tab", Ty::String),
                ("tabs", list(record("Tab"))),
                ("next", Ty::Number),
            ],
        ),
        (
            "Tab",
            vec![("name", Ty::String), ("stack", list(record("Entry")))],
        ),
        (
            "Entry",
            vec![
                ("id", Ty::Number),
                ("name", Ty::String),
                ("url", Ty::String),
                ("tab", Ty::String),
                ("params", record("Params")),
                // @ref LLP 1153 D5 — beside the url, never part of it.
                ("fragment", Ty::String),
            ],
        ),
        // @ref LLP 1133.024 D3 — what `sharedFiles(entry, name)` answers.
        (
            "SharedFiles",
            vec![
                ("files", list(record("Picked"))),
                ("dropped", Ty::Number),
                ("pending", Ty::Number),
            ],
        ),
        (
            "Params",
            table
                .param_names()
                .into_iter()
                .map(|n| (n, Ty::String))
                .collect(),
        ),
    ] {
        shapes.map.insert(
            name.into(),
            fields.into_iter().map(|(n, t)| (n.into(), t)).collect(),
        );
    }
    shapes.routes = Some(table);
    Ok(())
}

/// A router value selects the roster overload even when an action has the
/// same name. Ordinary curried action references retain their precedence.
pub(super) fn value_call(name: &str, args: &[Expr], scope: &Scope, shapes: &Shapes) -> bool {
    shapes.routes.is_some()
        && Stdlib::from_name(name).is_some_and(|f| f.params().first() == Some(&"Router"))
        && args
            .first()
            .is_some_and(|e| infer(e, scope, shapes).ok() == Some(Ty::Record("Router".into())))
}

/// Router roster entries require the runtime context declared by `routes`.
/// The router's `push` and `replace` are also the web's list and text
/// spellings (`xs.push(x)`, `s.replace(a, b)`): a call that cannot be the
/// router's says what to write instead (@ref LLP 1088 D7.4).
pub(super) fn not_the_router(
    f: Stdlib,
    args: &[Expr],
    scope: &Scope,
    shapes: &Shapes,
    span: Span,
) -> Result<(), TypeError> {
    let list = || {
        args.first().is_some_and(|a| {
            matches!(
                infer(a, scope, shapes),
                Ok(Ty::List(_) | Ty::BoundedList(_, _))
            )
        })
    };
    let why = match f {
        Stdlib::Push if list() => {
            contract_syntax::idioms::refusal("push").expect("refused")
        }
        Stdlib::Replace if args.len() == 3 => "`replace(nav, location)` is the router's; for text, write `s.replaceAll(find, with)`, the web's `String.prototype.replaceAll` (LLP 1088 D2)".into(),
        _ => return Ok(()),
    };
    err("type-refused-idiom", why, span)
}

/// Whether a standard function exists only in an app with a `routes`
/// declaration: the router functions, and `encodeRouteSegment`.
pub fn needs_routes(f: Stdlib) -> bool {
    f.params()
        .iter()
        .copied()
        .chain(std::iter::once(f.returns()))
        .any(|ty| matches!(ty, "Router" | "Entry" | "list<Entry>"))
        || f == Stdlib::EncodeRouteSegment
}

pub(super) fn require_table(f: Stdlib, shapes: &Shapes, span: Span) -> Result<(), TypeError> {
    if needs_routes(f) && shapes.routes.is_none() {
        return err(
            "type-unknown-function",
            format!("declare `routes` to use `{}`", f.name()),
            span,
        );
    }
    Ok(())
}

pub(super) fn check_route_location(
    arg: &Expr,
    scope: &Scope,
    shapes: &Shapes,
) -> Result<(), TypeError> {
    let Some(table) = &shapes.routes else {
        return Ok(());
    };
    match arg {
        Expr::Template(parts, span) => {
            let call = path_call(parts, table, scope, shapes)
                .map(|c| match c.contains('`') {
                    true => format!(": write `` {c} ``"),
                    false => format!(": write `{c}`"),
                })
                .unwrap_or_default();
            err("route-template", format!("a computed location is `path(\"route\", …)`, which encodes each parameter (a `/` or `%` in a template's would make another location){call}"), *span)
        }
        Expr::Str(url, span) if table.matches_pattern(url).is_none() => {
            err("route-no-match", format!("no route matches `{url}`"), *span)
        }
        _ => Ok(()),
    }
}

pub(super) fn location(
    f: Stdlib,
    args: &[Expr],
    scope: &Scope,
    shapes: &Shapes,
) -> Result<(), TypeError> {
    if f == Stdlib::SearchParam && !matches!(args.get(1), Some(Expr::Str(..))) {
        return err(
            "type-argument",
            "`searchParam` declares a query parameter: use a string literal for its name",
            args[1].span(),
        );
    }
    if !matches!(
        f,
        Stdlib::Open | Stdlib::Push | Stdlib::Replace | Stdlib::Go | Stdlib::Reset
    ) {
        return Ok(());
    }
    check_route_location(&args[1], scope, shapes)
}

/// Type-check `openWindow(location[, reuse=bool])` (`LLP 1212.000` D3).
pub(super) fn check_open_window(
    args: &[Expr],
    scope: &Scope,
    shapes: &Shapes,
    span: Span,
) -> Result<(), TypeError> {
    if shapes.routes.is_none() {
        return err(
            "type-open-window",
            "declare `routes` to use `openWindow(...)`",
            span,
        );
    }
    let mut positional = None;
    let mut saw_reuse = false;
    for arg in args {
        match arg {
            Expr::NamedArg(k, v, arg_span) if k == "reuse" => {
                if saw_reuse {
                    return err(
                        "type-open-window",
                        "duplicate `reuse=` argument in `openWindow(...)`",
                        *arg_span,
                    );
                }
                saw_reuse = true;
                if infer(v, scope, shapes)? != Ty::Bool {
                    return err(
                        "type-open-window",
                        "`reuse=` in `openWindow(...)` must be a `bool`",
                        *arg_span,
                    );
                }
            }
            Expr::NamedArg(k, _, arg_span) => {
                return err(
                    "type-open-window",
                    format!(
                        "unknown argument `{k}=` in `openWindow(...)`; only `reuse=` is supported"
                    ),
                    *arg_span,
                );
            }
            expr => {
                if positional.is_some() {
                    return err(
                        "type-open-window",
                        "`openWindow(location[, reuse=bool])` takes one positional location argument",
                        expr.span(),
                    );
                }
                positional = Some(expr);
            }
        }
    }
    let Some(url_arg) = positional else {
        return err(
            "type-open-window",
            "`openWindow(location[, reuse=bool])` requires a location argument",
            span,
        );
    };
    if infer(url_arg, scope, shapes)? != Ty::String {
        return err(
            "type-open-window",
            "`openWindow` location argument must be a `string` (use `path(...)`)",
            url_arg.span(),
        );
    }
    check_route_location(url_arg, scope, shapes)
}

fn path_kind<'a>(shapes: &'a Shapes, route: &str, param: &str) -> &'a RouteParamKindAst {
    shapes
        .route_param_kinds
        .get(&(route.to_owned(), param.to_owned()))
        .unwrap_or(&RouteParamKindAst::Text)
}

fn accepts_route_value(kind: &RouteParamKindAst, ty: &Ty) -> bool {
    match kind {
        RouteParamKindAst::Text => ty.is_string() || matches!(ty, Ty::Number | Ty::Id(..)),
        RouteParamKindAst::SafeUint | RouteParamKindAst::SafeInt => matches!(
            ty,
            Ty::Number | Ty::Id(_, contract_syntax::IdCarrier::Number)
        ),
        RouteParamKindAst::Bool => *ty == Ty::Bool,
        RouteParamKindAst::Enum(_) => ty.is_string(),
    }
}

/// The `path()` a template location spells, when each interpolation is a
/// whole segment of one route's pattern and simple enough to write back:
/// `` `/day/${d.key}` `` is `path("day", d.key)`. A query after it is
/// concatenated, `path("open") + `?u=${u}``.
fn path_call(
    parts: &[TemplatePart],
    table: &exact_route::Table,
    scope: &Scope,
    shapes: &Shapes,
) -> Option<String> {
    // Text that reads the same written back in a string or a template: no
    // escape, quote, backtick or `$` (the generic hint covers the rest).
    fn plain(s: &str) -> bool {
        !s.chars()
            .any(|c| matches!(c, '\\' | '`' | '"' | '$') || c.is_control())
    }
    fn written(e: &Expr) -> Option<String> {
        Some(match e {
            Expr::Ident(n, _) => n.clone(),
            Expr::Member(base, field, _) => format!("{}.{field}", written(base)?),
            Expr::Str(s, _) if plain(s) => format!("\"{s}\""),
            Expr::Number(n, _) => n.to_string(),
            Expr::Call(f, args, _) => {
                let args = args.iter().map(written).collect::<Option<Vec<_>>>()?;
                // A method, and `length`, as the author writes them.
                match (f.as_str(), args.split_first()) {
                    ("length", Some((recv, []))) => format!("{recv}.length"),
                    (m, Some((recv, rest))) if contract_syntax::idioms::is_method(m) => {
                        format!("{recv}.{m}({})", rest.join(", "))
                    }
                    _ => format!("{f}({})", args.join(", ")),
                }
            }
            _ => return None,
        })
    }
    if parts
        .iter()
        .any(|p| matches!(p, TemplatePart::Text(t) if !plain(t)))
    {
        return None;
    }
    // The path's segments, each its pieces, and the query's own text.
    let mut segments: Vec<Vec<Result<String, &Expr>>> = vec![Vec::new()];
    let mut query: Option<String> = None;
    for part in parts {
        match (part, query.as_mut()) {
            (TemplatePart::Text(t), Some(q)) => q.push_str(t),
            (TemplatePart::Expr(e), Some(q)) => q.push_str(&format!("${{{}}}", written(e)?)),
            (TemplatePart::Expr(e), None) => segments.last_mut()?.push(Err(e)),
            (TemplatePart::Text(t), None) => {
                for (i, c) in t.char_indices() {
                    match c {
                        '/' => segments.push(Vec::new()),
                        '?' | '#' => {
                            query = Some(t[i..].to_string());
                            break;
                        }
                        _ => match segments.last_mut()?.last_mut() {
                            Some(Ok(s)) => s.push(c),
                            _ => segments.last_mut()?.push(Ok(String::from(c))),
                        },
                    }
                }
            }
        }
    }
    let route = table.routes.iter().find(|r| {
        let pattern: Vec<&str> = r.pattern.split('/').collect();
        !r.notfound
            && pattern.len() == segments.len()
            && pattern
                .iter()
                .zip(&segments)
                .all(|(p, s)| match s.as_slice() {
                    [Err(_)] => p.starts_with(':'),
                    [Ok(text)] => p.starts_with(':') || *p == text.as_str(),
                    [] => p.is_empty(),
                    _ => false,
                })
    })?;
    let mut args = vec![format!("\"{}\"", route.name)];
    for (p, s) in route.pattern.split('/').zip(&segments) {
        match (p.starts_with(':'), s.as_slice()) {
            (true, [Err(e)]) => {
                let value = written(e)?;
                let ty = infer(e, scope, shapes).ok()?;
                let kind = path_kind(shapes, &route.name, p.strip_prefix(':')?);
                args.push(if accepts_route_value(kind, &ty) {
                    value
                } else if matches!(kind, RouteParamKindAst::Text) {
                    format!("`${{{value}}}`")
                } else {
                    return None;
                });
            }
            (true, [Ok(text)]) => args.push(format!("\"{text}\"")),
            _ => {}
        }
    }
    let query = query.map(|q| format!(" + `{q}`")).unwrap_or_default();
    Some(format!("path({}){query}", args.join(", ")))
}

/// Keep the encoder separate from authored calls, which can resolve to app functions.
pub enum PathPart<'a> {
    /// Literal path or query punctuation and names.
    Text(String),
    /// A value subject to route segment validation and encoding.
    Segment(&'a Expr),
    /// A value encoded as a URI component.
    Query(&'a Expr),
}

/// Check the declared parameters and return the parts in URL order.
pub fn expand_path<'a>(
    args: &'a [Expr],
    span: Span,
    scope: &Scope,
    shapes: &Shapes,
) -> Result<Vec<PathPart<'a>>, TypeError> {
    let unknown = || {
        TypeError::new(
            "route-unknown",
            "`path()` needs a known route name and its exact parameter count".into(),
            span,
        )
    };
    let Some(table) = &shapes.routes else {
        return err("route-unknown", "declare `routes` to use `path()`", span);
    };
    let Some(Expr::Str(name, _)) = args.first() else {
        return err(
            "route-unknown",
            "`path()` needs a string-literal route name as its first argument",
            span,
        );
    };
    let mut positional: Vec<&Expr> = Vec::new();
    let mut named: Vec<(&str, &Expr, Span)> = Vec::new();
    for arg in args.iter().skip(1) {
        if let Expr::NamedArg(qname, qval, qspan) = arg {
            if named.iter().any(|(prev, _, _)| *prev == qname.as_str()) {
                return err(
                    "route-query-duplicate",
                    format!("`path(\"{name}\", ...)` sets query parameter `{qname}` twice"),
                    *qspan,
                );
            }
            named.push((qname.as_str(), qval, *qspan));
        } else if !named.is_empty() {
            return err(
                "type-argument",
                "`path()` positional path arguments must come before named query arguments",
                arg.span(),
            );
        } else {
            positional.push(arg);
        }
    }
    // Table::path is the arity/name authority, including refusal of notfound.
    table
        .path(
            name,
            &positional
                .iter()
                .map(|arg| match arg {
                    Expr::Str(value, _) => value.as_str(),
                    _ => "parameter",
                })
                .collect::<Vec<_>>(),
        )
        .map_err(|e| TypeError::new("route-unknown", e.message, span))?;
    let route = table
        .routes
        .iter()
        .find(|r| &r.name == name)
        .ok_or_else(unknown)?;
    // Keep a static path as one literal so the runner never joins its segments.
    if args.len() == 1 {
        return Ok(vec![PathPart::Text(route.pattern.clone())]);
    }
    let mut values = positional.into_iter();
    let mut parts = Vec::new();
    for (i, segment) in route.pattern.split('/').enumerate() {
        if i > 0 {
            parts.push(PathPart::Text("/".into()));
        }
        if let Some(param_name) = segment.strip_prefix(':') {
            let arg = values.next().expect("arity checked");
            let arg_ty = infer(arg, scope, shapes)?;
            let kind = path_kind(shapes, &route.name, param_name);
            if !accepts_route_value(kind, &arg_ty) {
                let message = match kind {
                    RouteParamKindAst::Text => format!(
                        "`path()` expects a string, number, or `Id<T>`, given `{arg_ty}`"
                    ),
                    _ => format!(
                        "`path(\"{name}\", ...)` parameter `:{param_name}` expects `{kind:?}`, given `{arg_ty}`"
                    ),
                };
                return err("type-argument", message, arg.span());
            }
            parts.push(PathPart::Segment(arg));
        } else if !segment.is_empty() {
            parts.push(PathPart::Text(segment.into()));
        }
    }
    if !named.is_empty() {
        named.sort_by(|a, b| a.0.cmp(b.0));
        for (idx, (qname, qval, qspan)) in named.into_iter().enumerate() {
            let arg_ty = infer(qval, scope, shapes)?;
            if qname == "_context" {
                if shapes.route_tabs.len() < 2 {
                    return err(
                        "route-query-unknown",
                        format!(
                            "`path(\"{}\", ...)` cannot set `_context` without multiple declared tabs",
                            route.name
                        ),
                        qspan,
                    );
                }
                if !arg_ty.is_string() {
                    return err(
                        "type-argument",
                        format!(
                            "`path(\"{}\", ...)` `_context` expects `string`, given `{arg_ty}`",
                            route.name
                        ),
                        qval.span(),
                    );
                }
            } else {
                let Some(declared_kind) = shapes
                    .route_query_kinds
                    .get(&(route.name.clone(), qname.to_owned()))
                else {
                    return err(
                        "route-query-unknown",
                        format!(
                            "route `{}` has no declared query parameter `{qname}`",
                            route.name
                        ),
                        qspan,
                    );
                };
                if !accepts_route_value(declared_kind, &arg_ty) {
                    return err(
                        "type-argument",
                        format!(
                            "`path(\"{}\", ...)` query parameter `{qname}` expects `{declared_kind:?}`, given `{arg_ty}`",
                            route.name
                        ),
                        qval.span(),
                    );
                }
            }
            let sep = if idx == 0 { "?" } else { "&" };
            parts.push(PathPart::Text(format!("{sep}{qname}=")));
            parts.push(PathPart::Query(qval));
        }
    }
    Ok(parts)
}

/// Every query read in the app's executable expressions, before route selection.
pub fn query_calls(file: &File) -> Vec<&Expr> {
    calls(file, "searchParam")
}

/// A named path becomes a string during lowering. Reject a call that could
/// produce a different destination before that name is lost.
pub fn check_reserved_paths(file: &File) -> Result<(), TypeError> {
    let Some(routes) = &file.routes else {
        return Ok(());
    };
    if file.fns.iter().any(|f| f.name == "path") {
        return Ok(());
    }
    for call in calls(file, "path") {
        let Expr::Call(_, args, span) = call else {
            continue;
        };
        let [Expr::Str(name, _), values @ ..] = args.as_slice() else {
            continue;
        };
        let Some(index) = routes.rows.iter().position(|r| &r.name == name) else {
            continue;
        };
        let pattern = &routes.rows[index].pattern;
        if !pattern.contains(':') {
            continue;
        }
        for earlier in &routes.rows[..index] {
            if earlier.notfound || earlier.pattern.contains(':') {
                continue;
            }
            let mut input = values.iter();
            let mut literal = earlier.pattern.split('/');
            let matches = pattern.split('/').all(|part| {
                let Some(value) = literal.next() else {
                    return false;
                };
                if !part.starts_with(':') {
                    return part == value;
                }
                match input.next() {
                    Some(Expr::Str(s, _)) => {
                        exact_route::encode_route_segment(s).as_deref() == Ok(value)
                    }
                    Some(Expr::Number(n, _)) => n.to_string() == value,
                    Some(Expr::Bool(b, _)) => b.to_string() == value,
                    Some(Expr::NamedArg(..)) | None => false,
                    Some(_) => true,
                }
            });
            if matches && literal.next().is_none() {
                return err(
                    "route-unknown",
                    format!("path(\"{name}\", ...) could open another destination. {} is reserved for {}. Use distinct path patterns or a non-reserved literal value.", earlier.pattern, earlier.name),
                    *span,
                );
            }
        }
    }
    Ok(())
}

fn calls<'a>(file: &'a File, function: &str) -> Vec<&'a Expr> {
    use contract_syntax::{Node, Stmt};
    fn statements<'a>(body: &'a [Stmt], roots: &mut Vec<&'a Expr>) {
        for stmt in body {
            match stmt {
                Stmt::Let { expr, .. } | Stmt::Assign { expr, .. } => roots.push(expr),
                Stmt::Command { args, .. } | Stmt::Send { args, .. } => roots.extend(args),
                Stmt::If {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    roots.push(cond);
                    statements(then, roots);
                    statements(otherwise, roots);
                }
                Stmt::Match {
                    subject,
                    some,
                    none,
                    ..
                } => {
                    roots.push(subject);
                    statements(&some.1, roots);
                    statements(none, roots);
                }
                Stmt::MatchArms {
                    subject,
                    outcome,
                    arms,
                    ..
                } => {
                    roots.push(subject);
                    if let Some(o) = outcome {
                        if let Some(g) = &o.gate {
                            roots.push(g);
                        }
                    }
                    for arm in arms {
                        statements(&arm.body, roots);
                    }
                }
                Stmt::Call { args, body, .. } => {
                    roots.extend(args);
                    statements(body, roots);
                }
                Stmt::Refresh { .. } | Stmt::More { .. } | Stmt::Retry { .. } => {}
            }
        }
    }
    let mut roots = Vec::new();
    roots.extend(file.fns.iter().map(|f| &f.body));
    for row in file.routes.iter().flat_map(|r| &r.rows) {
        roots.extend(row.fields.iter().map(|f| &f.value));
    }
    for c in file.components.iter().chain(file.members.iter()) {
        roots.extend(
            c.states
                .iter()
                .chain(&c.derives)
                .chain(&c.provides)
                .map(|b| &b.expr),
        );
        for r in &c.resources {
            roots.extend(&r.args);
            roots.extend(r.gate.iter());
            roots.extend(r.pages.iter().map(|p| &p.next));
            if let Some(p) = &r.placeholder {
                roots.extend(&p.args);
            }
            if let Some(each) = &r.each {
                roots.push(&each.list);
                roots.extend(each.key.iter());
            }
        }
        for action in &c.actions {
            statements(&action.body, &mut roots);
        }
        for task in &c.tasks {
            roots.push(&task.timer.0);
            roots.extend(task.gate.iter().chain(task.key.iter()));
            roots.extend(task.options.iter().map(|o| &o.1));
        }
        for sequence in &c.sequences {
            roots.push(&sequence.tracks);
            roots.extend(sequence.gate.iter().chain(sequence.key.iter()));
            roots.extend(sequence.options.iter().map(|o| &o.1));
        }
        for tool in &c.tools {
            roots.extend(
                tool.returns
                    .iter()
                    .chain(tool.fails.iter())
                    .chain(tool.available.iter()),
            );
        }
        for node in Node::walk(&c.view) {
            roots.extend(node.exprs());
        }
    }
    roots
        .into_iter()
        .flat_map(Expr::walk)
        .filter(|e| matches!(e, Expr::Call(name, _, _) if name == function))
        .collect()
}

#[cfg(test)]
mod query_tests {
    use super::*;
    #[test]
    fn app_corpus_and_reference_query_names_are_literals() {
        fn collect(path: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(path).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    collect(&p, files);
                } else if p.extension().is_some_and(|s| s == "contract") {
                    files.push(p);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut files = vec![];
        for directory in ["apps", "contract/corpus", "contract/reference"] {
            collect(&root.join(directory), &mut files);
        }
        let (mut literal, mut computed) = (0, vec![]);
        for path in files {
            let source = std::fs::read_to_string(&path).unwrap();
            if !source.contains("searchParam") {
                continue;
            }
            let file = contract_syntax::parse(&source).unwrap();
            for call in query_calls(&file) {
                let Expr::Call(_, args, _) = call else {
                    unreachable!()
                };
                if matches!(args.get(1), Some(Expr::Str(..))) {
                    literal += 1;
                } else {
                    computed.push(path.strip_prefix(&root).unwrap().display().to_string());
                }
            }
        }
        println!(
            "searchParam inventory: {literal} literal calls, {} computed calls",
            computed.len()
        );
        assert!(literal >= 5);
        assert!(computed.is_empty(), "{}", computed.join("\n"));
    }
}
