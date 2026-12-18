use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
struct ResolvedUrl {
    route: String,
    params: BTreeMap<String, String>,
    query: BTreeMap<String, String>,
    url: String,
    fragment: String,
    redirected: bool,
    status: Option<u16>,
}

fn eval_guard(
    expr: &GuardExpr,
    params: &BTreeMap<String, String>,
    query: &BTreeMap<String, String>,
) -> bool {
    match expr {
        GuardExpr::ParamEq { name, value } => params.get(name).is_some_and(|v| v == value),
        GuardExpr::ParamNe { name, value } => params.get(name).is_none_or(|v| v != value),
        GuardExpr::QueryEq { name, value } => query.get(name).is_some_and(|v| v == value),
        GuardExpr::QueryNe { name, value } => query.get(name).is_none_or(|v| v != value),
        GuardExpr::QueryPresent { name } => query.contains_key(name),
        GuardExpr::StateSlot { .. } => false,
        GuardExpr::Not(inner) => !eval_guard(inner, params, query),
        GuardExpr::And(items) => items.iter().all(|e| eval_guard(e, params, query)),
        GuardExpr::Or(items) => items.iter().any(|e| eval_guard(e, params, query)),
    }
}

fn validate_param(ty: &ParamType, name: &str, value: &str) -> Result<(), String> {
    match ty {
        ParamType::Text => Ok(()),
        ParamType::SafeUint => {
            if !is_canonical_uint(value) {
                return Err(format!("Type: {name}"));
            }
            let n: u64 = value.parse().map_err(|_| format!("Type: {name}"))?;
            if n > exact_location::SAFE_INT_MAX {
                return Err(format!("Type: {name}"));
            }
            Ok(())
        }
        ParamType::SafeInt => {
            let digits = value.strip_prefix('-').unwrap_or(value);
            if (value.starts_with('-') && digits == "0") || !is_canonical_uint(digits) {
                return Err(format!("Type: {name}"));
            }
            let n: i64 = value.parse().map_err(|_| format!("Type: {name}"))?;
            if !(exact_location::SAFE_INT_MIN..=exact_location::SAFE_INT_MAX as i64).contains(&n) {
                return Err(format!("Type: {name}"));
            }
            Ok(())
        }
        ParamType::Bool => {
            if matches!(value, "true" | "false") {
                Ok(())
            } else {
                Err(format!("Type: {name}"))
            }
        }
        ParamType::Enum(variants) => {
            if variants.iter().any(|v| v == value) {
                Ok(())
            } else {
                Err(format!("Type: {name}"))
            }
        }
    }
}

fn is_canonical_uint(s: &str) -> bool {
    s == "0" || (!s.is_empty() && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit()))
}

fn strict_decode(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if !(0x21..=0x7e).contains(&b) {
            return Err("Syntax: raw URL byte".into());
        }
        if b == b'%' {
            if i + 2 >= bytes.len() {
                return Err("Escape: percent escape".into());
            }
            let hi = (bytes[i + 1] as char)
                .to_digit(16)
                .ok_or_else(|| "Escape: percent escape".to_string())?;
            let lo = (bytes[i + 2] as char)
                .to_digit(16)
                .ok_or_else(|| "Escape: percent escape".to_string())?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "Utf8: escaped bytes".into())
}

fn rfc3986_encode(text: &str) -> String {
    const HEX: &[u8] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 15) as usize] as char);
        }
    }
    out
}

fn resolve_spec(spec: &CodecSpec, raw: &str, external: bool) -> Result<ResolvedUrl, String> {
    let (base, fragment) = match raw.split_once('#') {
        Some((b, f)) => (b, exact_location::url::encode_fragment(f)),
        None => (raw, String::new()),
    };
    let (path, query) = match base.split_once('?') {
        Some((p, q)) => (p, q),
        None => (base, ""),
    };
    if !path.starts_with('/') || path.starts_with("//") || path.contains(['?', '#', '\\']) {
        return Err("Syntax: path".into());
    }
    let segments: Vec<String> = if path == "/" {
        Vec::new()
    } else {
        path[1..]
            .split('/')
            .map(strict_decode)
            .collect::<Result<_, _>>()?
    };

    let (segments, mut redirected, mut status) = if let Some((rule, bound)) =
        spec.redirects.iter().find_map(|rule| {
            let parts = split_parts(&rule.from_pattern, false);
            if parts.len() != segments.len() {
                return None;
            }
            let mut bound = BTreeMap::new();
            for (pat, seg) in parts.iter().zip(&segments) {
                if let Some(name) = pat.strip_prefix(':') {
                    if seg.is_empty() || seg == "." || seg == ".." || seg.contains(['/', '\\']) {
                        return None;
                    }
                    bound.insert(name.to_owned(), seg.clone());
                } else if *pat != seg {
                    return None;
                }
            }
            Some((rule, bound))
        }) {
        let target = spec
            .routes
            .iter()
            .find(|r| !r.notfound && r.name == rule.to_route)
            .ok_or_else(|| format!("UnknownRoute: {}", rule.to_route))?;
        let next_segments = split_parts(&target.pattern, false)
            .into_iter()
            .map(|part| {
                if let Some(dst) = part.strip_prefix(':') {
                    let src = rule
                        .param_map
                        .iter()
                        .find(|(d, _)| d == dst)
                        .map(|(_, s)| s.as_str())
                        .ok_or_else(|| format!("Missing: {dst}"))?;
                    bound
                        .get(src)
                        .cloned()
                        .ok_or_else(|| format!("Missing: {src}"))
                } else {
                    Ok(part.to_owned())
                }
            })
            .collect::<Result<Vec<_>, String>>()?;
        (next_segments, true, Some(rule.status))
    } else {
        (segments, false, None)
    };

    let resolved = resolve_matched(
        spec, &segments, query, &fragment, external, redirected, status,
    )?;
    if let Some(guard) = spec.guards.iter().find(|g| g.route == resolved.route) {
        if !eval_guard(&guard.allow, &resolved.params, &resolved.query) {
            redirected = true;
            status = Some(guard.status);
            let target_url = if guard.redirect_to.contains('#') || fragment.is_empty() {
                guard.redirect_to.clone()
            } else {
                format!("{}#{fragment}", guard.redirect_to)
            };
            let (t_base, t_frag) = match target_url.split_once('#') {
                Some((b, f)) => (b, exact_location::url::encode_fragment(f)),
                None => (target_url.as_str(), String::new()),
            };
            let (t_path, t_query) = match t_base.split_once('?') {
                Some((p, q)) => (p, q),
                None => (t_base, ""),
            };
            let t_segs: Vec<String> = if t_path == "/" {
                Vec::new()
            } else {
                t_path[1..]
                    .split('/')
                    .map(strict_decode)
                    .collect::<Result<_, _>>()?
            };
            return resolve_matched(
                spec, &t_segs, t_query, &t_frag, external, redirected, status,
            );
        }
    }
    Ok(resolved)
}

fn resolve_matched(
    spec: &CodecSpec,
    segments: &[String],
    query: &str,
    fragment: &str,
    external: bool,
    redirected: bool,
    status: Option<u16>,
) -> Result<ResolvedUrl, String> {
    let all_queries = spec.all_query_names();
    let mut values = BTreeMap::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (name_raw, val_raw) = match pair.split_once('=') {
            Some((k, v)) => (k, Some(v)),
            None => (pair, None),
        };
        let key = match strict_decode(name_raw) {
            Ok(k) => k,
            Err(_) if external => continue,
            Err(e) => return Err(e),
        };
        if external && !key.starts_with('_') && !all_queries.iter().any(|q| q == &key) {
            continue;
        }
        let Some(val_raw) = val_raw else {
            return Err(format!("Syntax: {pair}"));
        };
        let value = strict_decode(val_raw)?;
        if values.contains_key(&key) {
            return Err(format!("Duplicate: {key}"));
        }
        values.insert(key, value);
    }
    let original_values = values.clone();
    if let Some(ctx) = values.remove("_context") {
        let child = resolve_spec(spec, &ctx, false)?;
        return Err(format!("Placement: {}", child.route));
    }
    let outlet_keys: Vec<String> = values
        .keys()
        .filter(|k| k.starts_with("_outlet."))
        .cloned()
        .collect();
    for key in outlet_keys {
        let val = values.remove(&key).unwrap();
        let name = &key[8..];
        if name.is_empty()
            || !name
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        {
            return Err(format!("Syntax: {key}"));
        }
        resolve_spec(spec, &val, false)?;
        return Err(format!("Placement: {name}"));
    }

    let matched = spec.routes.iter().find(|r| {
        if r.notfound {
            return false;
        }
        let parts = split_parts(&r.pattern, false);
        parts.len() == segments.len()
            && parts.iter().zip(segments).all(|(p, s)| {
                if p.starts_with(':') {
                    !s.is_empty()
                } else {
                    *p == s
                }
            })
    });
    let (row, unmatched) = match matched {
        Some(r) => (r, false),
        None => match spec.routes.iter().find(|r| r.notfound) {
            Some(nf) => (nf, true),
            None => return Err("UnknownRoute".into()),
        },
    };
    if unmatched {
        values = original_values;
    }
    let mut params = BTreeMap::new();
    for name in spec.param_names() {
        params.insert(name, String::new());
    }
    let parts = split_parts(&row.pattern, row.notfound);
    let mut path_param_names = BTreeSet::new();
    for (i, part) in parts.iter().enumerate() {
        if let Some(name) = part.strip_prefix(':') {
            if values.contains_key(name) {
                return Err(format!("Duplicate: {name}"));
            }
            let val = segments[i].clone();
            if val.is_empty() || val == "." || val == ".." || val.contains(['/', '\\']) {
                return Err(format!("Type: {name}"));
            }
            if let Some(p) = row.path_params.iter().find(|p| p.name == name) {
                validate_param(&p.ty, name, &val)?;
            }
            path_param_names.insert(name.to_owned());
            params.insert(name.to_owned(), val.clone());
            values.insert(name.to_owned(), val);
        }
    }
    let allowed_queries: Vec<&str> = if spec.has_route_scoped_queries() {
        row.query_params
            .iter()
            .map(|q| q.name.as_str())
            .chain(spec.shared_queries.iter().map(String::as_str))
            .collect()
    } else {
        spec.shared_queries.iter().map(String::as_str).collect()
    };
    let mut out_query = BTreeMap::new();
    for (name, value) in &values {
        if path_param_names.contains(name) {
            continue;
        }
        if !allowed_queries.contains(&name.as_str()) {
            if external {
                continue;
            }
            return Err(format!("UnknownParameter: {name}"));
        }
        if let Some(q) = row.query_params.iter().find(|q| q.name == *name) {
            validate_param(&q.ty, name, value)?;
        }
        out_query.insert(name.clone(), value.clone());
    }
    for q in &row.query_params {
        if q.required && !out_query.contains_key(&q.name) {
            return Err(format!("Missing: {}", q.name));
        }
    }
    let path_out = if unmatched {
        let joined = segments
            .iter()
            .map(|s| rfc3986_encode(s))
            .collect::<Vec<_>>()
            .join("/");
        exact_location::url::canonical(&format!("/{joined}"))
    } else {
        let mut segs = Vec::with_capacity(parts.len());
        for part in &parts {
            if let Some(name) = part.strip_prefix(':') {
                segs.push(rfc3986_encode(&params[name]));
            } else {
                segs.push(exact_location::url::canonical(&format!("/{part}"))[1..].to_owned());
            }
        }
        format!("/{}", segs.join("/"))
    };
    let suffix = out_query
        .iter()
        .map(|(k, v)| format!("{}={}", rfc3986_encode(k), rfc3986_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let url = if suffix.is_empty() {
        path_out
    } else {
        format!("{path_out}?{suffix}")
    };
    Ok(ResolvedUrl {
        route: row.name.clone(),
        params,
        query: out_query,
        url,
        fragment: fragment.to_owned(),
        redirected,
        status,
    })
}

fn rich_codec_spec() -> CodecSpec {
    CodecSpec {
        routes: vec![
            RouteSpec {
                name: "home".into(),
                pattern: "/".into(),
                parent: None,
                tab: false,
                notfound: false,
                presentation: exact_plan::RoutePresentation::Push,
                path_params: vec![],
                query_params: vec![ParamSpec {
                    name: "tab".into(),
                    ty: ParamType::Enum(vec!["all".into(), "open".into(), "closed".into()]),
                    required: false,
                    identity: false,
                    default_value: String::new(),
                }],
                static_pages: None,
            },
            RouteSpec {
                name: "item".into(),
                pattern: "/items/:id/:offset".into(),
                parent: Some(0),
                tab: false,
                notfound: false,
                presentation: exact_plan::RoutePresentation::Push,
                path_params: vec![
                    ParamSpec {
                        name: "id".into(),
                        ty: ParamType::SafeUint,
                        required: true,
                        identity: false,
                        default_value: String::new(),
                    },
                    ParamSpec {
                        name: "offset".into(),
                        ty: ParamType::SafeInt,
                        required: true,
                        identity: false,
                        default_value: String::new(),
                    },
                ],
                query_params: vec![
                    ParamSpec {
                        name: "preview".into(),
                        ty: ParamType::Bool,
                        required: false,
                        identity: false,
                        default_value: String::new(),
                    },
                    ParamSpec {
                        name: "mode".into(),
                        ty: ParamType::Enum(vec!["read".into(), "edit".into()]),
                        required: false,
                        identity: false,
                        default_value: String::new(),
                    },
                ],
                static_pages: None,
            },
            RouteSpec {
                name: "admin".into(),
                pattern: "/admin/:section".into(),
                parent: Some(0),
                tab: false,
                notfound: false,
                presentation: exact_plan::RoutePresentation::Push,
                path_params: vec![ParamSpec {
                    name: "section".into(),
                    ty: ParamType::Text,
                    required: true,
                    identity: false,
                    default_value: String::new(),
                }],
                query_params: vec![ParamSpec {
                    name: "role".into(),
                    ty: ParamType::Enum(vec!["guest".into(), "staff".into()]),
                    required: false,
                    identity: false,
                    default_value: String::new(),
                }],
                static_pages: None,
            },
            RouteSpec {
                name: "login".into(),
                pattern: "/login".into(),
                parent: Some(0),
                tab: false,
                notfound: false,
                presentation: exact_plan::RoutePresentation::Push,
                path_params: vec![],
                query_params: vec![],
                static_pages: None,
            },
        ],
        shared_queries: vec![],
        numbered_queries: vec![],
        preserve_query_order: false,
        identity_queries: vec![],
        redirects: vec![StaticRedirect {
            from_pattern: "/legacy/:oldId".into(),
            to_route: "item".into(),
            param_map: vec![
                ("id".into(), "oldId".into()),
                ("offset".into(), "oldId".into()),
            ],
            status: 308,
        }],
        guards: vec![SyncGuard {
            route: "admin".into(),
            allow: GuardExpr::And(vec![
                GuardExpr::QueryPresent {
                    name: "role".into(),
                },
                GuardExpr::QueryEq {
                    name: "role".into(),
                    value: "staff".into(),
                },
                GuardExpr::ParamNe {
                    name: "section".into(),
                    value: "locked".into(),
                },
            ]),
            redirect_to: "/login".into(),
            status: 302,
        }],
        reserve_literals: false,
        has_splits: false,
        has_open_window: false,
    }
}

#[test]
fn browser_urls_keep_pluses_distinct_from_encoded_spaces() {
    let mut spec = rich_codec_spec();
    spec.routes[0].query_params[0].ty = ParamType::Text;
    let raw = "/?tab=a+b%2Bc%20d";
    let result = eval_js_codec(&emit_codec(&spec), &[(raw, true), (raw, false)]);
    assert_eq!(result[0]["url"], "/?tab=a%2Bb%2Bc%20d");
    assert_eq!(result[1]["url"], result[0]["url"]);
}

fn eval_js_codec(codec_js: &str, cases: &[(&str, bool)]) -> Vec<serde_json::Value> {
    let script = format!(
        r#"{codec_js}
const cases = {cases_json};
const out = cases.map(([raw, ext]) => {{
  try {{
    const d = routeURL(raw, ext);
    return {{ ok: true, route: d.row.name, url: d.url, fragment: d.fragment, redirected: !!d.redirected, status: d.status ?? null, params: d.params }};
  }} catch (e) {{
    return {{ ok: false, reason: e.reason, detail: e.detail }};
  }}
}});
console.log(JSON.stringify(out));
"#,
        cases_json = serde_json::to_string(cases).unwrap(),
    );
    let output = crate::tests::bun::run(&script);
    assert!(
        output.status.success(),
        "bun failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("json output from bun")
}

#[test]
fn compiled_codec_matches_rust_for_fragments_typed_params_scoped_queries_redirects_and_guards() {
    let spec = rich_codec_spec();
    assert!(spec.has_typed_params());
    assert!(spec.has_route_scoped_queries());
    let js = emit_codec(&spec);

    let cases: Vec<(&str, bool)> = vec![
        ("/#top", false),
        ("/# a\tb\nc \"<>`café ", false),
        ("/items/42/-7?preview=true&mode=edit#sec-1", false),
        ("/items/0/0", false),
        ("/items/9007199254740991/-9007199254740991", false),
        ("/items/9007199254740992/0", false),
        ("/items/42/-0", false),
        ("/items/01/0", false),
        ("/items/42/1?preview=yes", false),
        ("/items/42/1?mode=invalid", false),
        ("/?tab=open", false),
        ("/?tab=bad", false),
        ("/items/1/2?tab=open", false),
        ("/items/1/2?tab=open", true),
        ("/legacy/99?mode=read#jump", false),
        ("/legacy/notanumber", false),
        ("/admin/users?role=staff#row-1", false),
    ];

    let js_results = eval_js_codec(&js, &cases);
    for ((raw, ext), js_res) in cases.iter().zip(&js_results) {
        let rust_res = resolve_spec(&spec, raw, *ext);
        match rust_res {
            Ok(expected) => {
                assert_eq!(js_res["ok"], json!(true), "raw={raw} ext={ext}: {js_res}");
                assert_eq!(js_res["route"], json!(expected.route), "raw={raw}");
                assert_eq!(js_res["url"], json!(expected.url), "raw={raw}");
                assert_eq!(js_res["fragment"], json!(expected.fragment), "raw={raw}");
                assert_eq!(
                    js_res["redirected"],
                    json!(expected.redirected),
                    "raw={raw}"
                );
                assert_eq!(js_res["status"], json!(expected.status), "raw={raw}");
            }
            Err(why) => {
                assert_eq!(
                    js_res["ok"],
                    json!(false),
                    "raw={raw} ext={ext} expected Rust Err({why}), got JS {js_res}"
                );
                let expected_reason = why.split(':').next().unwrap();
                assert_eq!(js_res["reason"], json!(expected_reason), "raw={raw}");
            }
        }
    }
}

#[test]
fn seeded_compiled_route_codec_refuses_type_and_guard_drift() {
    let spec = rich_codec_spec();
    let js = emit_codec(&spec);
    let bad_uint = js.replace("||Number(v)>9007199254740991", "");
    assert_ne!(bad_uint, js);
    let out = eval_js_codec(&bad_uint, &[("/items/9007199254740992/0", false)]);
    assert_eq!(out[0]["ok"], json!(true));
    assert!(resolve_spec(&spec, "/items/9007199254740992/0", false).is_err());
}

#[test]
fn guard_expr_covers_param_eq_query_ne_not_and_or() {
    let expr = GuardExpr::Or(vec![
        GuardExpr::ParamEq {
            name: "section".into(),
            value: "public".into(),
        },
        GuardExpr::Not(Box::new(GuardExpr::QueryNe {
            name: "role".into(),
            value: "staff".into(),
        })),
    ]);
    let mut p = BTreeMap::new();
    let mut q = BTreeMap::new();
    p.insert("section".into(), "private".into());
    q.insert("role".into(), "guest".into());
    assert!(!eval_guard(&expr, &p, &q));
    p.insert("section".into(), "public".into());
    assert!(eval_guard(&expr, &p, &q));
    p.insert("section".into(), "private".into());
    q.insert("role".into(), "staff".into());
    assert!(eval_guard(&expr, &p, &q));
    assert!(expr.emit_js().contains("||"));
}

#[test]
fn compiled_plan_codec_and_session_verbs_execute_typed_params_redirects_guards_reset_and_replace() {
    let src = r#"
enum SortOrder = Relevance | Newest

routes nav:
  notes "/" NotesList:
    newNote "/notes/new" modal NewNote
    note "/notes/:id: uint" ?edit: bool = false & sort: SortOrder = Relevance & rev: string = "" identity NoteDetail:
      when signedIn && !locked else redirect login
  login "/login" ?next: string = "" Login
  redirect "/n/:id: uint" -> note status = 301
  notfound NotFound

component App:
  state signedIn = true
  state locked = false
  action openNote(n: number):
    nav = push(nav, path("note", n))
  action swapNote(n: number):
    nav = replace(nav, path("note", n))
  action signOut:
    signedIn = false
    nav = reset(nav, "/login")
  view:
    main:
      outlet

component NotesList:
  view:
    text "Notes"

component NewNote:
  view:
    text "New"

component NoteDetail:
  props:
    id: number
    edit: bool
    sort: string
    rev: string
  view:
    text `${id}`

component Login:
  view:
    text "Login"

component NotFound:
  view:
    text "404"
"#;

    let compiled = contract::compile(src).expect("declarative routes compile");
    let plan = Plan::new(&compiled);
    let spec = CodecSpec::from_plan(&plan);
    assert!(spec.has_typed_params());
    assert!(spec.has_route_scoped_queries());
    assert_eq!(spec.redirects.len(), 1);
    assert_eq!(plan.route_guards.len(), 1);
    assert_eq!(spec.identity_queries, vec!["rev".to_string()]);

    let codec_js = emit_for_plan(&plan);
    let reached = crate::active::reached(&plan);
    let guards_js = emit_guards(&plan, &reached).expect("emit_guards");
    let signed_in_idx = plan
        .slots
        .iter()
        .position(|s| plan.str(s.name) == "signedIn")
        .expect("signedIn slot") as u32;
    let signed_in_var = reached
        .iter()
        .position(|id| *id == signed_in_idx)
        .expect("signedIn in reached slots");

    let locked_idx = plan
        .slots
        .iter()
        .position(|s| plan.str(s.name) == "locked")
        .expect("locked slot") as u32;
    let locked_var = reached
        .iter()
        .position(|id| *id == locked_idx)
        .expect("locked in reached slots");

    // 1. Verify routeURL stays 100% pure over (Table, URL), while routeAdmit enforces
    //    compiled compound predicate bytecode (`signedIn and not locked`) after slot declarations
    //    with `?next=` forwarding.
    let guard_script = format!(
        r#"{codec_js}
let s{signed_in_var} = false;
let s{locked_var} = false;
{guards_js}
const pureWhenSignedOut = routeURL('/notes/42#sec');
const blocked = routeAdmit(routeURL('/notes/42#sec'));
const blockedRedir = routeAdmit(routeURL('/n/42#sec'));
s{signed_in_var} = true;
s{locked_var} = true;
const blockedLocked = routeAdmit(routeURL('/notes/42#sec'));
s{locked_var} = false;
const allowed = routeAdmit(routeURL('/notes/42?edit=true&sort=Newest&rev=v1#sec'));
const literalNew = routeAdmit(routeURL('/notes/new'));
const redirAllowed = routeAdmit(routeURL('/n/42#sec'));
let badOverflow = null;
try {{ routeURL('/notes/9007199254740992'); }} catch (e) {{ badOverflow = e.reason; }}
let badEnum = null;
try {{ routeURL('/notes/42?sort=Invalid'); }} catch (e) {{ badEnum = e.reason; }}
console.log(JSON.stringify({{
  pureWhenSignedOut: {{ route: pureWhenSignedOut.row.name, url: pureWhenSignedOut.url, fragment: pureWhenSignedOut.fragment }},
  blocked: {{ route: blocked.row.name, url: blocked.url, redirected: !!blocked.redirected, status: blocked.status, fragment: blocked.fragment }},
  blockedLocked: {{ route: blockedLocked.row.name, url: blockedLocked.url, redirected: !!blockedLocked.redirected }},
  blockedRedir: {{ route: blockedRedir.row.name, url: blockedRedir.url, redirected: !!blockedRedir.redirected }},
  allowed: {{ route: allowed.row.name, url: allowed.url, redirected: !!allowed.redirected, fragment: allowed.fragment }},
  literalNew: {{ route: literalNew.row.name, url: literalNew.url }},
  redirAllowed: {{ route: redirAllowed.row.name, url: redirAllowed.url, redirected: !!redirAllowed.redirected, status: redirAllowed.status, fragment: redirAllowed.fragment }},
  badOverflow,
  badEnum,
}}));
"#
    );
    let output = crate::tests::bun::run(&guard_script);
    assert!(
        output.status.success(),
        "bun failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let res: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(res["pureWhenSignedOut"]["route"], "note");
    assert_eq!(res["pureWhenSignedOut"]["url"], "/notes/42");
    assert_eq!(res["blocked"]["route"], "login");
    assert_eq!(res["blocked"]["url"], "/login?next=%2Fnotes%2F42%23sec");
    assert_eq!(res["blocked"]["redirected"], true);
    assert_eq!(res["blocked"]["fragment"], "");
    assert_eq!(res["blockedLocked"]["route"], "login");
    assert_eq!(
        res["blockedLocked"]["url"],
        "/login?next=%2Fnotes%2F42%23sec"
    );
    assert_eq!(res["blockedLocked"]["redirected"], true);
    assert_eq!(res["blockedRedir"]["route"], "login");
    assert_eq!(res["allowed"]["route"], "note");
    assert_eq!(res["allowed"]["fragment"], "sec");
    assert_eq!(res["literalNew"]["route"], "newNote");
    assert_eq!(res["redirAllowed"]["route"], "note");
    assert_eq!(res["redirAllowed"]["url"], "/notes/42");
    assert_eq!(res["redirAllowed"]["redirected"], true);
    assert_eq!(res["redirAllowed"]["status"], 301);
    assert_eq!(res["redirAllowed"]["fragment"], "sec");
    assert_eq!(res["badOverflow"], "Type");
    assert_eq!(res["badEnum"], "Type");

    // 2. Verify emitted routeMove entity-aware `replace` (VisitId minted on path or identity-query
    //    change, preserved on ordinary query/fragment update) and `reset` (clears stacks and mints
    //    strictly fresh VisitIds above prior `next`).
    let session_js = crate::routes::session(&plan, true, false, false, (false, false)).unwrap();
    // Extract routeMove & helpers by running in a tiny stubbed environment.
    let session_script = format!(
        r#"((pathname) => {{
{codec_js}
const r = {{ isConnected: false, querySelector: () => null,
  set textContent(text) {{ throw Error('session refused the initial URL: '+text); }}
}};
globalThis.navigation = {{
  currentEntry: {{ key: 'k0', index: 0, getState: () => ({{}}) }},
  entries: () => [],
  updateCurrentEntry() {{}},
  addEventListener() {{}},
}};
const location = {{ pathname, search: '', hash: '', origin: 'http://localhost' }};
const history = {{ pushState() {{}}, replaceState() {{}} }};
const addEventListener = () => {{}};
const routeRetire = () => {{}};
const turn = fn => fn();
{session_js}
let s{signed_in_var} = false;
let s{locked_var} = false;
{guards_js}
routeGuardEnforce();
if(pathname==='/notes/1'){{
  if(routeTop()[1]!=='login'||routeTop()[2]!=='/login?next=%2Fnotes%2F1')
    throw Error('signed-out initial URL did not redirect: '+JSON.stringify(routeTop()));
  return;
}}
if(routeTop()[1]!=='notes')throw Error('a guarded detail prevented opening the root');
if(routeMove('open',nav,'/notes/1').stack.at(-1)[1]!=='login')throw Error('signed-out visit admitted');
s{signed_in_var} = true;
let st = routeMove('open', nav, '/notes/1?edit=false&rev=a#h1');
const v1 = st.stack.at(-1)[0];
const frag1 = st.stack.at(-1)[5];
// Ordinary query + fragment update keeps VisitId!
st = routeMove('replace', st, '/notes/1?edit=true&rev=a#h2');
const v1Same = st.stack.at(-1)[0];
const frag2 = st.stack.at(-1)[5];
// Identity query change mints fresh VisitId at same depth!
const depthBefore = st.stack.length;
st = routeMove('replace', st, '/notes/1?edit=true&rev=b');
const v1NewRev = st.stack.at(-1)[0];
const depthAfterRev = st.stack.length;
// Path param change mints fresh VisitId at same depth!
st = routeMove('replace', st, '/notes/2?edit=true&rev=b');
const v2 = st.stack.at(-1)[0];
const depthAfterPath = st.stack.length;
// Reset discards stack and mints strictly fresh VisitId above prior next!
const nextBeforeReset = st.next;
st = routeMove('reset', st, '/login');
const vReset = st.stack.at(-1)[0];
console.log(JSON.stringify({{ v1, frag1, v1Same, frag2, v1NewRev, v2, depthBefore, depthAfterRev, depthAfterPath, nextBeforeReset, vReset, resetLen: st.stack.length }}));
}})
"#
    );
    let session_script =
        format!("const openSession = {session_script}; openSession('/notes/1'); openSession('/');");
    let out2 = crate::tests::bun::run(&session_script);
    assert!(
        out2.status.success(),
        "bun session failed: {}{}",
        String::from_utf8_lossy(&out2.stdout),
        String::from_utf8_lossy(&out2.stderr)
    );
    let sres: serde_json::Value = serde_json::from_slice(&out2.stdout).unwrap();
    assert_eq!(sres["frag1"], "h1");
    assert_eq!(
        sres["v1Same"], sres["v1"],
        "ordinary query/fragment replace must keep VisitId"
    );
    assert_eq!(sres["frag2"], "h2");
    assert!(
        sres["v1NewRev"].as_u64().unwrap() > sres["v1"].as_u64().unwrap(),
        "identity query replace must mint fresh VisitId: {sres}"
    );
    assert_eq!(sres["depthAfterRev"], sres["depthBefore"]);
    assert!(
        sres["v2"].as_u64().unwrap() > sres["v1NewRev"].as_u64().unwrap(),
        "path param replace must mint fresh VisitId: {sres}"
    );
    assert_eq!(sres["depthAfterPath"], sres["depthBefore"]);
    assert!(
        sres["vReset"].as_u64().unwrap() >= sres["nextBeforeReset"].as_u64().unwrap(),
        "reset must mint VisitId >= prior next: {sres}"
    );
    assert_eq!(sres["resetLen"], 1);
}

#[test]
fn tabs_without_query_keys_encode_just_the_checked_context() {
    let source = include_str!("../tests/workloads/routes.contract");
    let single = contract::compile(source).unwrap();
    let sole = CodecSpec::from_plan(&Plan::new(&single));
    let source = source.replace("  notfound", "    saved \"/saved\"\n  notfound");
    let compiled = contract::compile(&source).unwrap();
    let plan = Plan::new(&compiled);
    let spec = CodecSpec::from_plan(&plan);
    let cases = [
        ("/items/7", false),
        ("/items/7?_context=%2F", false),
        ("/items/7?_context=%2Fother#part", false),
        ("/items/7?extra=1&_context=%2Fother", true),
        ("/items/7?extra=1", false),
        ("/items/7?id=8", false),
        ("/items/7?_context=%2F&_context=%2Fother", false),
        ("/items/7?_context=%2Fitems%2F1", false),
        ("/saved?_context=%2Fother", false),
        ("/saved?_context=%2F", false),
        ("/other?_context=%2F", false),
    ];
    for opening in [false, true] {
        let js = emit(&spec, opening);
        let decoded = eval_js_codec(&js, &cases);
        assert_eq!(decoded[0]["url"], "/items/7");
        assert_eq!(decoded[1]["url"], decoded[0]["url"]);
        assert_eq!(decoded[2]["url"], "/items/7?_context=%2Fother");
        assert_eq!(decoded[3]["url"], decoded[2]["url"]);
        if !opening {
            assert_eq!(decoded[2]["fragment"], "part");
        }
        assert_eq!(decoded[4]["reason"], "UnknownParameter");
        assert_eq!(decoded[5]["reason"], "Duplicate");
        assert_eq!(decoded[6]["reason"], "Duplicate");
        assert_eq!(decoded[7]["reason"], "Placement");
        assert_eq!(decoded[8]["url"], "/saved");
        assert_eq!(decoded[9]["url"], "/saved?_context=%2F");
        assert_eq!(decoded[10]["reason"], "Placement");
        assert_eq!(js.matches(r#"["home","other"]"#).count(), 1);
        assert!(emit(&sole, opening).contains(r#""contexts":["home","other"]"#));
        let mut detached = spec.clone();
        detached
            .routes
            .iter_mut()
            .find(|r| r.name == "saved")
            .unwrap()
            .parent = None;
        let entry = eval_js_codec(&emit(&detached, opening), &[cases[8]]);
        assert_eq!(entry[0]["url"], "/saved?_context=%2Fother");
        assert!(!js.contains("const qPairs="));
    }
}

#[test]
fn cross_host_rust_and_emitted_js_agree_on_contexts_redirects_fragments_and_types() {
    let source = r#"routes nav
  tab home "/"
    product "/product/:id: uint" ?variant: string = ""
  tab search "/search" ?q: string = ""
  redirect "/p/:id: uint" -> product

component App
  view
    text top(nav).url
"#;
    let compiled = contract::compile(source).expect("compile shop-like routes");
    let plan = Plan::new(&compiled);
    let codec_js = emit_for_plan(&plan);
    let cases = [
        "/product/42",
        "/product/42?_context=%2F",
        "/product/42?_context=%2Fsearch",
        "/product/42?_context=%2Fsearch%3Fq%3Dchair&variant=oak#specs",
        "/p/42?_context=%2Fsearch#top",
        "/product/01",
        "/p/01",
        "/product/42?_context=%2Fproduct%2F1",
    ];
    let script = format!(
        r#"{codec_js}
const cases = {cases_json};
const out = cases.map(raw => {{
  try {{
    const d = routeURL(raw);
    return {{ ok: d.url + (d.fragment ? '#' + d.fragment : '') }};
  }} catch (e) {{
    return {{ err: e.reason || String(e) }};
  }}
}});
console.log(JSON.stringify(out));
"#,
        cases_json = serde_json::to_string(&cases).unwrap()
    );
    let out = crate::tests::bun::run(&script);
    assert!(
        out.status.success(),
        "bun difftest failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let js_results: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap();
    for (raw, js_res) in cases.iter().zip(&js_results) {
        let rust_res = crate::routes::address(&plan, raw);
        match (rust_res, js_res.get("ok").and_then(|v| v.as_str())) {
            (Ok(rust_url), Some(js_url)) => {
                assert_eq!(rust_url, js_url, "Rust vs JS mismatch on {raw}");
            }
            (Err(rust_err), None) => {
                let js_reason = js_res.get("err").and_then(|v| v.as_str()).unwrap_or("");
                assert!(
                    rust_err.starts_with(js_reason),
                    "Rust vs JS error reason mismatch on {raw}: rust={rust_err:?}, js={js_reason:?}"
                );
            }
            (rust_res, js_ok) => {
                panic!(
                    "Rust vs JS outcome mismatch on {raw}: rust={rust_res:?}, js={js_ok:?} ({js_res})"
                );
            }
        }
    }
    // Verify routes.json includes static redirect rows.
    let (_, routes_json_bytes, _) = crate::routes::documents(&plan, false).expect("documents");
    let routes_json: Vec<serde_json::Value> = serde_json::from_slice(&routes_json_bytes).unwrap();
    assert!(
        routes_json
            .iter()
            .any(|row| row["pattern"] == "/p/:id" && row["redirect"] == "/product/:id"),
        "routes.json must include static redirect rows: {routes_json:?}"
    );
}

#[test]
fn guarded_tab_selection_uses_the_writes_of_the_same_turn() {
    check_guarded_tabs(
        r#"routes nav:
  tab home "/"
  tab other "/other":
    when allowed else redirect home

component App:
  state allowed = false
  action visit:
    allowed = true
    nav = select(nav, "other")
  view:
    button top(nav).name press=visit
"#,
        &[
            ("/", false),
            ("/", true),
            ("/other", false),
            ("/other", true),
        ],
        r#"function expectTab(name, url) {
  routeGuardEnforce();
  const top = routeTop();
  if (nav.tab !== name || top[1] !== name || top[2] !== url)
    throw Error('expected ' + name + ' from ' + pathname + ', got ' + JSON.stringify(top));
}
expectTab('home', '/');
// A transactional action stages its slot writes until the body returns.
edits.push([0, grant]);
nav = routeMove('select', nav, 'other');
for (const [, value] of edits) s0 = value;
if (grant) expectTab('other', '/other');
else expectTab('home', '/');
"#,
    );
}

#[test]
fn guard_redirect_prunes_the_tab_it_leaves_before_the_next_selection() {
    check_guarded_tabs(
        r#"routes nav:
  tab home "/"
  tab library "/library":
    details "/library/details":
      when allowed else redirect home
    shelf "/library/shelf":
      item "/library/shelf/item":
        when allowed else redirect home
        preview "/library/shelf/item/preview"

component App:
  state allowed = true
  action visit:
    nav = select(nav, "library")
  view:
    button top(nav).name press=visit
"#,
        &[
            ("/library/details", true),
            ("/library/shelf/item/preview", true),
        ],
        r#"s0 = grant;
routeGuardEnforce();
const deep = pathname.endsWith('/preview');
const expected = deep ? '/library/shelf' : '/library';
const before = nav;
const keep = deep ? 2 : 1;
const lastAllowed = before.stack[keep - 1];
if (routeTop()[2] !== pathname || lastAllowed[2] !== expected) throw Error('wrong initial stack');
s0 = false;
routeGuardEnforce();
if (nav.tab !== 'home' || routeTop()[2] !== '/') throw Error('missed redirect');
if (before.stack.length !== (deep ? 4 : 2)) throw Error('changed previous navigation snapshot');
const retained = routeTab(nav.tabs, 'library')[1];
if (retained.length !== keep || retained.some((entry, i) => entry !== before.stack[i])) throw Error('stale library history');
nav = routeMove('select', nav, 'library');
routeGuardEnforce();
if (routeTop() !== lastAllowed || routeTop()[2] !== expected) throw Error('lost first selection');
"#,
    );
}

fn check_guarded_tabs(source: &str, cases: &[(&str, bool)], check: &str) {
    let cases = serde_json::to_string(cases).unwrap();
    let compiled = contract::compile(source).unwrap();
    let mut script = String::new();
    for development in [true, false] {
        let mut plan = Plan::new(&compiled);
        plan.facts.development = development;
        let reached = crate::active::reached(&plan);
        assert_eq!(reached.len(), 1);
        assert_eq!(plan.str(plan.slots[reached[0] as usize].name), "allowed");
        let codec = emit_for_plan(&plan);
        let session = crate::routes::session(&plan, false, false, false, (false, false)).unwrap();
        let guards = emit_guards(&plan, &reached).unwrap();
        script.push_str(&format!(
            r#"for (const [pathname, grant] of {cases}) (() => {{
const location = {{pathname, search: '', hash: '', origin: 'http://localhost'}};
const history = {{state: null}}, addEventListener = () => {{}};
const BroadcastChannel = null, localStorage = null, sessionStorage = null;
const r = {{set textContent(text) {{ throw Error('initial URL refused: ' + text); }} }};
{codec}
{session}
let s0 = false;
const edits = [];
{guards}
{check}
}})();
"#
        ));
    }
    let output = crate::tests::bun::run(&script);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn web_session_boots_without_navigation_api_and_fences_reload_after_reset() {
    let source = r#"routes nav
  notes "/" NotesList
    note "/notes/:id: uint" NoteDetail
      when signedIn else redirect login
  login "/login" ?next: string = "" Login

component App
  state signedIn = true
  action openNote(id: number)
    nav = push(nav, path("note", id))
  action signOut
    signedIn = false
    nav = reset(nav, "/login")
  view
    main
      outlet

component NotesList
  view
    text "Notes"

component NoteDetail
  props
    id: number
  view
    text `Note ${id}`

component Login
  props
    next: string
  view
    text "Login"
"#;
    let compiled = contract::compile(source).expect("compile");
    let plan = Plan::new(&compiled);
    let codec_js = emit_for_plan(&plan);
    let session_js = crate::routes::session(&plan, false, false, false, (false, false)).unwrap();
    let script = format!(
        r#"(() => {{
// Simulate a browser/WebView with NO `window.navigation` API!
const store = new Map();
globalThis.sessionStorage = {{ getItem: k => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)) }};
let hState = null;
globalThis.location = {{ pathname: '/', search: '', hash: '', href: 'https://example.test/' }};
globalThis.history = {{ get state() {{ return hState; }}, pushState(s, _, u) {{ hState = s; }}, replaceState(s, _, u) {{ hState = s; }} }};
globalThis.document = {{ activeElement: null }};
globalThis.addEventListener = () => {{}};
globalThis.crypto = {{ randomUUID: () => 'u1' }};
const r = {{ textContent: '', dataset: {{}} }};
const routeRetire = () => {{}};
const routeAdmit = d => d;
const turn = fn => fn();
{codec_js}
{session_js}
// Boot succeeded without ReferenceError! Now push, capture history state, then reset!
nav = routeMove('push', nav, '/notes/7');
stamp('/notes/7', true);
const savedBeforeReset = structuredClone(hState);
const visitBeforeReset = nav.stack.at(-1)[0];
const genBefore = routeAuthGen;
nav = routeMove('reset', nav, '/login');
const genAfter = routeAuthGen;
// Simulate a cold reload whose history.state still carries the pre-reset authGen.
let adoptedStaleVisit = null;
(() => {{
  hState = savedBeforeReset;
  globalThis.location = {{ pathname: '/notes/7', search: '', hash: '', href: 'https://example.test/notes/7' }};
  {session_js}
  adoptedStaleVisit = nav.stack.at(-1)[0] === visitBeforeReset;
}})();
console.log(JSON.stringify({{
  bootUrl: nav.stack.at(-1)[2],
  genBefore,
  genAfter,
  savedAuthGen: savedBeforeReset?.authGen,
  adoptedStaleVisit,
  globalNavUntouched: typeof globalThis.navigation === 'undefined',
}}));
}})();"#,
    );
    let out = crate::tests::bun::run(&script);
    assert!(
        out.status.success(),
        "bun fallback test failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let res: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(res["bootUrl"], "/login");
    assert_eq!(res["genBefore"], "0");
    let gen_after: u64 = res["genAfter"]
        .as_str()
        .expect("genAfter string")
        .parse()
        .expect("genAfter numeric");
    assert!(
        gen_after > 0,
        "expected monotonic authGen > 0, got {gen_after}"
    );
    assert_eq!(res["savedAuthGen"], "0");
    assert_eq!(res["adoptedStaleVisit"], false);
    assert_eq!(res["globalNavUntouched"], true);
}

#[test]
fn numbered_queries_preserve_values_and_keep_other_names_closed() {
    let mut spec = rich_codec_spec();
    spec.shared_queries.push("tag".into());
    spec.numbered_queries.push("tag".into());
    let js = emit_codec(&spec);
    let cases = [
        ("/?tag-327=%26&tag-1=one", true),
        ("/?tag-1=one", false),
        ("/?tag-01=bad&tag-0=bad&other-1=bad", true),
        ("/?tag-any=bad", false),
        ("/?tag-2=a&tag-2=b", false),
    ];
    let result = eval_js_codec(&js, &cases);
    assert_eq!(result[0]["url"], "/?tag-1=one&tag-327=%26");
    assert_eq!(result[1]["url"], "/?tag-1=one");
    assert_eq!(result[2]["url"], "/");
    assert_eq!(result[3]["ok"], false);
    assert_eq!(result[4]["ok"], false);
}

#[test]
fn reserved_literal_refuses_a_captured_destination_with_the_same_path() {
    let compiled = contract::compile(
        r#"routes nav:
  home "/"
    create "/items/new"
    item "/items/:id"
component App:
  view:
    text top(nav).name
"#,
    )
    .unwrap();
    let mut plan = Plan::new(&compiled);
    read_options(&mut plan, &json!({"web_routes":{"reserved_literals":true}})).unwrap();
    let mut js = emit_for_plan(&plan);
    js.push_str(
        r#"
const item=routeRows.find(row=>row.name==='item');
if(routeURL('/items/%6Eew').row.name!=='create')throw Error('lost literal');
if(routeURL(routePathname(item,{id:'newer'})).row!==item)throw Error('lost capture');
let refused;
try{routePathname(item,{id:'new'});}catch(error){refused=error;}
if(refused?.reason!=='UnknownRoute'||refused.detail!=='item')throw Error('shadowed destination');
"#,
    );
    let output = crate::tests::bun::run(&js);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn reserved_literal_precedence_is_opt_in_and_both_codecs_agree_on_back() {
    let compiled = contract::compile(
        r#"routes nav:
  home "/"
    create "/items/new"
    item "/items/:id"
      edit "/items/:id/edit"
component App:
  view:
    text top(nav).name
"#,
    )
    .unwrap();

    // Without web_routes.reserved_literals, literal-over-capture overlap is refused.
    let plain_plan = Plan::new(&compiled);
    let plain_params = super::super::location_params(&plain_plan);
    let plain_rows = super::super::location_rows(&plain_plan, &plain_params);
    assert!(exact_location::Routes::new(&plain_rows).is_err());
    assert!(!CodecSpec::from_plan(&plain_plan).reserve_literals);
    assert!(!emit_for_plan(&plain_plan).contains("reservedPaths"));

    // With web_routes.reserved_literals enabled, literal wins its exact URL, shadowed capture
    // cannot generate that URL, and both Rust and browser codecs agree on Back (omitting the
    // shadowed ancestor for /items/new/edit while keeping it for /items/newer/edit).
    let mut plan = Plan::new(&compiled);
    read_options(&mut plan, &json!({"web_routes":{"reserved_literals":true}})).unwrap();
    assert!(CodecSpec::from_plan(&plan).reserve_literals);
    let params = super::super::location_params(&plan);
    let rows = super::super::location_rows(&plan, &params);
    let table = exact_location::Routes::with_reserved_literals(&rows).unwrap();

    assert_eq!(
        table.open("/items/new").unwrap().destination().route(),
        "create"
    );
    assert_eq!(
        table.open("/items/newer").unwrap().destination().route(),
        "item"
    );
    let shadowed = [(
        "id".to_owned(),
        exact_location::Parameter::Text("new".to_owned()),
    )]
    .into();
    let refusal = table.destination("item", shadowed).unwrap_err();
    assert_eq!(refusal.reason, exact_location::Reason::UnknownRoute);
    assert_eq!(refusal.detail, "item");

    let rust_chain = |url: &str| -> Vec<(String, String)> {
        let loc = table.open(url).unwrap();
        table
            .declared_chain(&loc)
            .unwrap()
            .into_iter()
            .map(|d| {
                let route = d.route().to_owned();
                let step = table.location(d, None, BTreeMap::new()).unwrap();
                (route, table.url(&step).unwrap())
            })
            .collect()
    };
    let rust_shadowed_back = rust_chain("/items/new/edit");
    let rust_normal_back = rust_chain("/items/newer/edit");
    assert_eq!(
        rust_shadowed_back,
        vec![
            ("home".into(), "/".into()),
            ("edit".into(), "/items/new/edit".into()),
        ]
    );
    assert_eq!(
        rust_normal_back,
        vec![
            ("home".into(), "/".into()),
            ("item".into(), "/items/newer".into()),
            ("edit".into(), "/items/newer/edit".into()),
        ]
    );

    let mut js = emit_for_plan(&plan);
    js.push('\n');
    js.push_str(include_str!("route-ancestor.js"));
    js.push_str(
        r#"
function browserChain(raw) {
  const d = routeURL(raw);
  const chain = [[d.row.name, d.url]];
  for (let row = routeRows[d.row.parent]; row; row = routeRows[row.parent]) {
    const anc = routeAncestor(row, d.params);
    if (anc) chain.push([anc.row.name, anc.url]);
  }
  return chain.reverse();
}
if (routeURL('/items/new').row.name !== 'create') throw Error('literal did not win');
const item = routeRows.find(r => r.name === 'item');
let refused;
try { routePathname(item, { id: 'new' }); } catch (e) { refused = e; }
if (refused?.reason !== 'UnknownRoute' || refused.detail !== 'item') throw Error('shadowed capture allowed');
console.log(JSON.stringify({
  shadowed: browserChain('/items/new/edit'),
  normal: browserChain('/items/newer/edit'),
}));
"#,
    );
    let output = crate::tests::bun::run(&js);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: Json = serde_json::from_slice(&output.stdout).unwrap();
    let to_pairs = |key: &str| -> Vec<(String, String)> {
        parsed[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| (e[0].as_str().unwrap().into(), e[1].as_str().unwrap().into()))
            .collect()
    };
    assert_eq!(to_pairs("shadowed"), rust_shadowed_back);
    assert_eq!(to_pairs("normal"), rust_normal_back);
}
