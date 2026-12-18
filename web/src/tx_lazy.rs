//! In-memory lazy cold activation for interactive release documents.
//!
//! Large interactive single-session documents that stay 0-RTT inline (rather than extracting
//! an external `tx_wake` module) previously executed their full activation script and cold
//! `turn(()=>{})` synchronously inside the HTML parser, blocking `DOMContentLoaded` and
//! contending with early taps right after first paint.
//!
//! Wrapping the inline runtime inside a lazy-parsed `function _boot(_s){...}` behind a
//! compact synchronous capture-phase Wake-Up Door preserves 0-RTT inline delivery (zero extra
//! HTTP requests on Safari/4G) while eliminating cold load JS execution and waking
//! synchronously on the first user gesture (or settled pre-launched route request).
use crate::{census::Census, plan::Plan};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Minimum raw script body size (bytes) where in-memory lazy boot pays for the ~900 B door
/// under P9 ("pay for what you use"), keeping tiny apps and small fixtures at 0 B overhead.
const MIN_LAZY_SCRIPT_BYTES: usize = 24_000;

/// Minimum raw `_boot` body size (bytes) and sharing threshold (documents) at which
/// extracting a deduplicated SRI-verified external `<script defer>` eliminates N× redundant
/// inline script copies across multi-page static publications (e.g. 120-page docs portals).
const SHARED_EXTERNAL_MIN_BYTES: usize = 48_000;
const SHARED_EXTERNAL_MIN_DOCS: usize = 4;

struct NavSpan {
    expr_start: usize,
    expr_end: usize,
    wrapped_shape: bool,
}

struct Candidate {
    file: String,
    script_start: usize,
    body_start: usize,
    body_end: usize,
    script_end: usize,
    raw_len: usize,
    raw_hash: [u8; 32],
    nav_span: Option<NavSpan>,
    is_startup: bool,
}

enum BuiltWrap {
    External {
        boot_path: String,
        sri: String,
        js_bytes: Vec<u8>,
    },
    Inline {
        door_body: String,
    },
}

/// Wrap eligible large interactive release documents in an in-memory synchronous Wake-Up Door,
/// extracting startup route-request boots and heavily shared large multi-page boots to a
/// deduplicated SRI-verified `<script defer>` with high-priority head preload.
pub(crate) fn maybe_wrap_documents(
    plan: &Plan,
    options: &crate::Build,
    census: &Census,
    document_files: &BTreeSet<String>,
    files: &mut BTreeMap<String, Vec<u8>>,
) {
    if !eligible_plan(plan, options, census) {
        return;
    }
    let mut candidates = Vec::new();
    let mut shared_counts: HashMap<[u8; 32], usize> = HashMap::new();
    for file in document_files {
        let Some(bytes) = files.get(file) else {
            continue;
        };
        let Ok(html) = std::str::from_utf8(bytes) else {
            continue;
        };
        // Use the same large-range cutoff, counting only this site's
        // baked buttons. Another page can mount a different set.
        let repeated = census.shared_buttons.iter().any(|id| {
            let key = format!(r#"<button data-k="n{id}""#);
            html.matches(&key).nth(47).is_some()
        });
        let Some(cand) = analyze_document(plan, file, html, repeated) else {
            continue;
        };
        if !cand.is_startup {
            *shared_counts.entry(cand.raw_hash).or_default() += 1;
        }
        candidates.push(cand);
    }
    if candidates.is_empty() {
        return;
    }
    let kept_prefix = if !crate::web_keep::eligible_indices(plan, census).is_empty() {
        Some(format!(
            "exact:kept:v1:{}:",
            crate::web_keep::plan_digest12(plan)
        ))
    } else {
        None
    };
    let mut built: HashMap<([u8; 32], bool, bool), Option<BuiltWrap>> = HashMap::new();
    let mut pending: Vec<(String, Vec<u8>)> = Vec::new();
    let mut emitted_external: BTreeSet<String> = BTreeSet::new();
    for cand in candidates {
        let shared = !cand.is_startup
            && cand.raw_len >= SHARED_EXTERNAL_MIN_BYTES
            && shared_counts.get(&cand.raw_hash).copied().unwrap_or(0) >= SHARED_EXTERNAL_MIN_DOCS;
        let external = cand.is_startup || shared;
        let html = std::str::from_utf8(files.get(&cand.file).unwrap()).unwrap();
        let raw_body = &html[cand.body_start..cand.body_end];
        let param_nav = external && cand.nav_span.is_some();
        let key = (cand.raw_hash, cand.is_startup, external);
        let entry = built.entry(key).or_insert_with(|| {
            let body = if let (true, Some(span)) = (param_nav, &cand.nav_span) {
                let mut norm = String::with_capacity(raw_body.len());
                norm.push_str(&raw_body[..span.expr_start]);
                norm.push_str(if span.wrapped_shape {
                    "routeShape(r._ir(initUrl))"
                } else {
                    "r._ir(initUrl)"
                });
                norm.push_str(&raw_body[span.expr_end..]);
                std::borrow::Cow::Owned(norm)
            } else {
                std::borrow::Cow::Borrowed(raw_body)
            };
            build_wrap_payload(
                &body,
                cand.is_startup,
                external,
                kept_prefix.as_deref(),
                plan.router.is_some(),
            )
        });
        let Some(payload) = entry.as_ref() else {
            continue;
        };
        match payload {
            BuiltWrap::External {
                boot_path,
                sri,
                js_bytes,
            } => {
                let nav_init = cand.nav_span.as_ref().map(|span| {
                    let expr = &raw_body[span.expr_start..span.expr_end];
                    let inner = if span.wrapped_shape {
                        &expr["routeShape(".len()..expr.len() - 1]
                    } else {
                        expr
                    };
                    inner.replace("routeAddress()", "initUrl")
                });
                let wrapped = apply_external_wrap(
                    html,
                    cand.script_start,
                    cand.body_start,
                    cand.body_end,
                    cand.script_end,
                    boot_path,
                    sri,
                    nav_init.as_deref(),
                );
                pending.push((cand.file, wrapped.into_bytes()));
                if emitted_external.insert(boot_path.clone()) {
                    pending.push((boot_path.clone(), js_bytes.clone()));
                }
            }
            BuiltWrap::Inline { door_body } => {
                let mut out = String::with_capacity(html.len() + 1024);
                out.push_str(&html[..cand.body_start]);
                out.push_str(door_body);
                out.push_str(&html[cand.body_end..]);
                pending.push((cand.file, out.into_bytes()));
            }
        }
    }
    for (path, bytes) in pending {
        files.insert(path, bytes);
    }
}

fn eligible_plan(plan: &Plan, options: &crate::Build, census: &Census) -> bool {
    !options.development
        && options.fragment.is_none()
        && census.embed.is_none()
        && !census.edit_only
        && !census.split_regions
        && !crate::routes::visit_state(plan)
        && all_timers_cold_off(plan)
        && plan.module_events.is_empty()
        && plan.tools.is_empty()
        && plan.sequences.is_empty()
        && !plan.facts.drawings.enabled()
        && !plan.facts.media.enabled()
        && !plan.facts.modules.enabled()
        && !crate::window_mode::enabled(plan)
        && !crate::web_persist::has_persisted_slots(plan)
        && !crate::tx_opt::has_virtualized_list(plan)
        && !crate::resource::sources::platforms(plan)
}

/// True when the plan has zero timers, or every timer is statically proven off at cold load
/// (gated solely by a boolean state slot initialized to `false` and never reading `performance.now()`).
fn all_timers_cold_off(plan: &Plan) -> bool {
    use exact_plan::{Opcode, Stdlib};
    plan.timers.iter().all(|t| {
        let body = plan.action(t.action).body;
        if crate::active::walk(plan, vec![body])
            .iter()
            .any(|op| op.op == Opcode::Call && op.args[0] == Stdlib::PerformanceNow as u64)
        {
            return false;
        }
        let Ok(ops) =
            exact_plan::bytecode::instructions(plan.code(t.gate)).collect::<Result<Vec<_>, _>>()
        else {
            return false;
        };
        if ops.len() == 2 && ops[0].op == Opcode::LoadSlot && ops[1].op == Opcode::Return {
            if let Some(slot) = plan.slots.get(ops[0].args[0] as usize) {
                let Ok(init_ops) = exact_plan::bytecode::instructions(plan.code(slot.init))
                    .collect::<Result<Vec<_>, _>>()
                else {
                    return false;
                };
                return init_ops.len() == 2
                    && init_ops[0].op == Opcode::Bool
                    && init_ops[0].args[0] == 0
                    && init_ops[1].op == Opcode::Return;
            }
        }
        false
    })
}

fn find_nav_init_span(raw_body: &str) -> Option<NavSpan> {
    const PREFIX: &str = "let nav=";
    const SUFFIX: &str = ";if(start.router";
    let start = raw_body.find(PREFIX)?;
    let expr_start = start + PREFIX.len();
    let rel_end = raw_body[expr_start..].find(SUFFIX)?;
    let expr_end = expr_start + rel_end;
    let expr = &raw_body[expr_start..expr_end];
    if raw_body[expr_end..].contains(PREFIX) {
        return None;
    }
    let wrapped_shape = expr.starts_with("routeShape({") && expr.ends_with("})");
    if !wrapped_shape && !(expr.starts_with('{') && expr.ends_with('}')) {
        return None;
    }
    Some(NavSpan {
        expr_start,
        expr_end,
        wrapped_shape,
    })
}

fn analyze_document(plan: &Plan, file: &str, html: &str, repeated: bool) -> Option<Candidate> {
    let (script_start, body_start, body_end, script_end) = find_main_iife_span(html)?;
    let raw_body = &html[body_start..body_end];
    if raw_body.len() < MIN_LAZY_SCRIPT_BYTES && !repeated
        || !raw_body.contains("coldPatch=true")
        || !raw_body.contains("const r=document.currentScript.parentElement;")
        || html.contains("data-exact-height-target")
        || raw_body.contains("r._focus")
        || html.contains("data-exact-viewport")
    {
        return None;
    }
    let is_startup = raw_body.contains("!startupBoundary(activate))activate();");
    if !plan.resources.is_empty() && !(is_startup && html.contains("data-exact-route-requests")) {
        return None;
    }
    let nav_span = find_nav_init_span(raw_body);
    let mut hasher = Sha256::new();
    if let Some(span) = &nav_span {
        hasher.update(&raw_body.as_bytes()[..span.expr_start]);
        hasher.update(b"\0EXACT_NAV_INIT\0");
        hasher.update([u8::from(span.wrapped_shape)]);
        hasher.update(&raw_body.as_bytes()[span.expr_end..]);
    } else {
        hasher.update(raw_body.as_bytes());
    }
    Some(Candidate {
        file: file.to_owned(),
        script_start,
        body_start,
        body_end,
        script_end,
        raw_len: raw_body.len(),
        raw_hash: hasher.finalize().into(),
        nav_span,
        is_startup,
    })
}

fn build_wrap_payload(
    raw_body: &str,
    is_startup: bool,
    external: bool,
    kept_prefix: Option<&str>,
    routed: bool,
) -> Option<BuiltWrap> {
    let mut boot_body = raw_body
        .replacen("const r=document.currentScript.parentElement;", "", 1)
        .replacen("document.currentScript.remove();", "", 1)
        .replacen("routeURL(routeAddress(),true)", "routeURL(initUrl,true)", 1)
        .replacen("===routeAddress()", "===initUrl", 1);
    if let Some(span) = find_nav_init_span(&boot_body) {
        let replaced =
            boot_body[span.expr_start..span.expr_end].replace("routeAddress()", "initUrl");
        boot_body.replace_range(span.expr_start..span.expr_end, &replaced);
    }
    if boot_body.contains("document.currentScript") {
        return None;
    }

    if is_startup {
        boot_body = boot_body.replacen(
            "!startupBoundary(activate))activate();",
            "_s||!startupBoundary(activate))activate();",
            1,
        );
    }

    let ret_tail = if boot_body.contains("function regionRunLink(")
        && boot_body.contains("function regionEntryChange(")
    {
        "return {rl:regionRunLink,ec:regionEntryChange};"
    } else if boot_body.contains("function routeInput(") {
        // A listener installed during dispatch can miss the event that woke the session.
        // Give that event to the same handlers that own subsequent links and traversals.
        for (event, handler, signature) in [
            ("navigate", "firstLink", "event=>{"),
            ("currententrychange", "firstEntry", "({navigationType"),
        ] {
            let listener = format!("navigation.addEventListener('{event}',");
            let hook = format!("{listener}{signature}");
            let (before, after) = boot_body.split_once(&hook)?;
            if after.contains(&hook) {
                return None;
            }
            boot_body = format!("{before}let {handler};{listener}{handler}={signature}{after}");
        }
        "return {nav(e){routeCapture(e);firstLink(e);},ec:firstEntry};"
    } else {
        "return {};"
    };
    boot_body.push_str(ret_tail);

    // A reload or a return after eviction must restore the entry before a
    // traversal can move the browser to another record.
    let resume = if routed {
        "if(!aw&&(nv?nv.currentEntry?.getState()?.router:history.state?.router))wake();"
    } else {
        ""
    };
    if external {
        let kept_wake = match kept_prefix {
            Some(prefix) if is_startup => format!(
                "let hk=false;try{{const s=globalThis.localStorage;if(s)for(let i=0;i<s.length;i++)if(s.key(i)?.startsWith('{prefix}')){{hk=true;break;}}}}catch{{}}"
            ),
            _ => String::new(),
        };
        let settle_hook = if is_startup {
            if kept_wake.is_empty() {
                "r._eac?.abort();const eq=r._eq?.splice(0)||[];delete r._eq;delete r._eac;\
const ed=r._ed;delete r._ed;if(ed)for(const n of ed)dirty.add(n);\
for(const it of eq)q.push(it);if(eq.length||dirty.size)wake();\
else r.exactLaunchScript?.exactLaunch?.onSettled?.(wake);"
                    .to_owned()
            } else {
                format!(
                    "r._eac?.abort();const eq=r._eq?.splice(0)||[];delete r._eq;delete r._eac;\
const ed=r._ed;delete r._ed;if(ed)for(const n of ed)dirty.add(n);\
for(const it of eq)q.push(it);{kept_wake}if(hk||eq.length||dirty.size)wake();\
else r.exactLaunchScript?.exactLaunch?.onSettled?.(wake);"
                )
            }
        } else {
            "r._eac?.abort();const eq=r._eq?.splice(0)||[];delete r._eq;delete r._eac;\
const ed=r._ed;delete r._ed;if(ed)for(const n of ed)dirty.add(n);\
for(const it of eq)q.push(it);if(eq.length||dirty.size)wake();"
                .to_owned()
        };
        let ext_body = build_lazy_door_body(
            "const r=document.body,iu=location.pathname+location.search;",
            &boot_body,
            &format!("{settle_hook}{resume}"),
        );
        let ext_src = format!("(()=>{{{ext_body}}})();");
        let boot_path = format!(
            "regions/{}.js",
            crate::chunk_api::digest(ext_src.as_bytes())
        );
        let sri = crate::regions::sri_of(&boot_path);
        return Some(BuiltWrap::External {
            boot_path,
            sri,
            js_bytes: ext_src.into_bytes(),
        });
    }

    let door_body = build_lazy_door_body(
        "const s=document.currentScript,r=s.parentElement,iu=location.pathname+location.search;s.remove();",
        &boot_body,
        resume,
    );
    Some(BuiltWrap::Inline { door_body })
}

#[allow(clippy::too_many_arguments)]
fn apply_external_wrap(
    html: &str,
    script_start: usize,
    body_start: usize,
    body_end: usize,
    script_end: usize,
    boot_path: &str,
    sri: &str,
    nav_init: Option<&str>,
) -> String {
    let capture_door = "const s=document.currentScript,r=s.parentElement;s.remove();\
const q=r._eq=[],d=r._ed=new Set(),ac=r._eac=new AbortController(),sig={capture:1,signal:ac.signal};\
r.addEventListener('click',e=>{const t=e.target?.closest?.('button,[role=\"button\"],[role=\"tab\"],[role=\"checkbox\"],[role=\"switch\"],[role=\"radio\"]');\
if(!t||t.disabled||t.closest('a'))return;e.preventDefault();e.stopPropagation();q.push([0,t,e]);},sig);\
r.addEventListener('submit',e=>{if(!e.target)return;e.preventDefault();e.stopPropagation();q.push([1,e.target,e]);},sig);\
const mk=e=>{if(e.target?.matches?.('input,textarea,select'))d.add(e.target);};\
r.addEventListener('input',mk,sig);r.addEventListener('change',mk,sig);";
    let nav_extra = nav_init.map_or(0, |s| s.len() + 24);
    let mut out = String::with_capacity(html.len() - (script_end - script_start) + 896 + nav_extra);
    let head_prefix = &html[..body_start];
    if let Some(head_close) = head_prefix.rfind("</head>") {
        out.push_str(&head_prefix[..head_close]);
        out.push_str("<link rel=\"preload\" as=\"script\" fetchpriority=\"high\" href=\"/");
        out.push_str(boot_path);
        out.push_str("\" integrity=\"");
        out.push_str(sri);
        out.push_str("\">");
        out.push_str(&head_prefix[head_close..]);
    } else {
        out.push_str(head_prefix);
    }
    out.push_str(capture_door);
    if let Some(init) = nav_init {
        out.push_str("r._ir=initUrl=>(");
        out.push_str(init);
        out.push_str(");");
    }
    out.push_str(&html[body_end..script_end]);
    out.push_str("<script defer src=\"/");
    out.push_str(boot_path);
    out.push_str("\" integrity=\"");
    out.push_str(sri);
    out.push_str("\"></script>");
    out.push_str(&html[script_end..]);
    out
}

#[cfg(test)]
pub(crate) fn wrap_document(
    plan: &Plan,
    html: &str,
) -> Option<(String, Option<(String, Vec<u8>)>)> {
    let cand = analyze_document(plan, "", html, false)?;
    let payload = build_wrap_payload(
        &html[cand.body_start..cand.body_end],
        cand.is_startup,
        cand.is_startup,
        None,
        plan.router.is_some(),
    )?;
    match payload {
        BuiltWrap::External {
            boot_path,
            sri,
            js_bytes,
        } => {
            let out = apply_external_wrap(
                html,
                cand.script_start,
                cand.body_start,
                cand.body_end,
                cand.script_end,
                &boot_path,
                &sri,
                None,
            );
            Some((out, Some((boot_path, js_bytes))))
        }
        BuiltWrap::Inline { door_body } => {
            let mut out = String::with_capacity(html.len() + 1024);
            out.push_str(&html[..cand.body_start]);
            out.push_str(&door_body);
            out.push_str(&html[cand.body_end..]);
            Some((out, None))
        }
    }
}

fn find_main_iife_span(html: &str) -> Option<(usize, usize, usize, usize)> {
    const OPEN: &str = "<script>(()=>{";
    const CLOSE: &str = "})();</script>";
    let mut best: Option<(usize, usize, usize, usize)> = None;
    let mut cursor = 0usize;
    while let Some(rel_open) = html[cursor..].find(OPEN) {
        let script_start = cursor + rel_open;
        let body_start = script_start + OPEN.len();
        let Some(rel_close) = html[body_start..].find(CLOSE) else {
            break;
        };
        let body_end = body_start + rel_close;
        let script_end = body_end + CLOSE.len();
        if best.is_none_or(|(_, bs, be, _)| (body_end - body_start) > (be - bs)) {
            best = Some((script_start, body_start, body_end, script_end));
        }
        cursor = script_end;
    }
    best
}

fn build_lazy_door_body(root_init: &str, boot_body: &str, settle_hook: &str) -> String {
    let head = format!("{root_init}function _boot(_s,initUrl){{");
    let tail = format!(
        "}}let api,aw=0;const dirty=new Set(),q=[],ac=new AbortController(),sig={{capture:1,signal:ac.signal}},\
on=(t,e,f)=>t.addEventListener(e,f,sig),\
inp='input,textarea,select',btn='button,[role=\"button\"],[role=\"tab\"],[role=\"checkbox\"],[role=\"switch\"],[role=\"radio\"]',\
ev=(n,t)=>n.dispatchEvent(new Event(t,{{bubbles:1,cancelable:1}}));\
function wake(){{if(aw)return api;aw=1;ac.abort();\
const vs=[...dirty].map(n=>[n,n.type==='checkbox'||n.type==='radio'?n.checked:n.value]);dirty.clear();\
api=_boot(1,iu);\
for(const[n,v]of vs){{if(!r.contains(n))continue;\
if(n.type==='checkbox'||n.type==='radio'){{if(n.checked!==v)n.checked=v;if(n.model!==v)ev(n,'change');}}\
else{{if(n.value!==v)n.value=v;if(n.model!==v)ev(n,n.localName==='select'?'change':'input');}}}}\
for(const[k,t,e]of q.splice(0)){{if(!r.contains(t)||t.disabled||t.closest('[inert]'))continue;\
if(k)ev(t,'submit');else if(t._door&&t._press)t._door(e);else t.click();}}\
return api;}}\
on(r,'pointerdown',e=>{{if(e.target?.closest?.('a,'+btn+','+inp+',label'))wake();}});\
on(r,'focusin',e=>{{if(e.target?.matches?.(inp))wake();}});\
on(r,'keydown',e=>{{if(e.key==='Enter'||e.key===' '||e.key.startsWith('Arrow'))wake();}});\
const mk=e=>{{const t=e.target;if(t?.matches?.(inp)){{dirty.add(t);wake();}}}};\
on(r,'input',mk);on(r,'change',mk);\
on(r,'click',e=>{{const t=e.target?.closest?.(btn);if(!t||t.disabled||t.closest('a'))return;e.preventDefault();e.stopPropagation();q.push([0,t,e]);wake();}});\
on(r,'submit',e=>{{if(!e.target)return;e.preventDefault();e.stopPropagation();q.push([1,e.target,e]);wake();}});\
const nv=globalThis.navigation;\
if(nv){{\
on(nv,'navigate',e=>{{if(aw||!r.isConnected||!e.canIntercept||e.hashChange||e.downloadRequest!==null||!/^push|replace$/.test(e.navigationType))return;\
const a=e.sourceElement?.closest('a');if(a?.matches('[target],[download]'))return;\
const u=new URL(e.destination.url);if(u.origin!==location.origin)return;\
const b=wake();if(b.nav)return b.nav(e);if(b.rl)e.intercept({{focusReset:'manual',scroll:'manual',handler:()=>b.rl(e,u,a)}});}});\
on(nv,'currententrychange',e=>{{if(!aw&&e.navigationType==='traverse')wake().ec?.(e);}});\
}}else on(self,'popstate',()=>{{if(!aw)wake().ec?.({{navigationType:'traverse'}});}});\
{settle_hook}"
    );
    let mut out = String::with_capacity(head.len() + boot_body.len() + tail.len());
    out.push_str(&head);
    out.push_str(boot_body);
    out.push_str(&tail);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build, Build};

    #[test]
    fn seeded_tx_lazy_door_wraps_large_cold_patch_and_skips_small_apps() {
        let compiled = contract::compile("component App\n  state n = 0\n  action inc\n    n = n + 1\n  view\n    button press=inc\n      text `${n}`\n").unwrap();
        let plan = Plan::new(&compiled);
        let pad = " ".repeat(MIN_LAZY_SCRIPT_BYTES);
        let mut big_html = String::from(
            "<!doctype html><html><body><div><button>0</button><script>(()=>{const r=document.currentScript.parentElement;document.currentScript.remove();let coldPatch=false;coldPatch=true;",
        );
        big_html.push_str(&pad);
        big_html.push_str("})();</script></div></body></html>");
        let (wrapped, ext) =
            wrap_document(&plan, &big_html).expect("large coldPatch script must wrap");
        assert!(ext.is_none());
        assert!(wrapped.contains("function _boot(_s,initUrl){"));
        assert!(wrapped.contains("on(r,'pointerdown'"));
        assert!(!wrapped.contains("const r=document.currentScript.parentElement;"));

        // Startup route-request documents extract to SRI-verified external `<script defer>`.
        let mut startup_html = String::from(
            "<!doctype html><html><body><script data-exact-route-requests></script><div><button>0</button><script>(()=>{const r=document.currentScript.parentElement;document.currentScript.remove();let coldPatch=false;coldPatch=true;if(!startupBoundary(activate))activate();",
        );
        startup_html.push_str(&pad);
        startup_html.push_str("})();</script></div></body></html>");
        let (swrapped, sext) =
            wrap_document(&plan, &startup_html).expect("large startup script must externalize");
        let (path, js_bytes) = sext.expect("startup doc must emit external boot module");
        assert!(path.starts_with("regions/") && path.ends_with(".js"));
        assert!(swrapped.contains(&format!(
            "<script defer src=\"/{path}\" integrity=\"sha256-"
        )));
        assert!(swrapped.contains("r._eq=[]"));
        let js_str = std::str::from_utf8(&js_bytes).unwrap();
        assert!(js_str.contains(
            "const r=document.body,iu=location.pathname+location.search;function _boot(_s,initUrl){"
        ));
        assert!(js_str.contains("_s||!startupBoundary(activate))activate();"));

        // Seeded small script (< MIN_LAZY_SCRIPT_BYTES) stays eager inline (P9).
        let small_html = "<!doctype html><html><body><div><button>0</button><script>(()=>{const r=document.currentScript.parentElement;let coldPatch=false;coldPatch=true;})();</script></div></body></html>";
        assert!(wrap_document(&plan, small_html).is_none());
    }

    #[test]
    fn seeded_tx_dynamic_style_declaration_order_matches_ssr_and_js() {
        // Declare color (higher StyleId) BEFORE border-color and background-color (lower StyleId)
        // in Contract source; both SSR HTML and JS row.attrs.style must emit in canonical StyleId order.
        let src = r##"routes nav
  home "/" render=build
  notfound render=build

component App
  state active = false
  action toggle
    active = !active
  view
    column
      button testId="btn" press=toggle padding=8 color=(active ? "#ffffff" : "#111111") border-color=(active ? "#b45309" : "#e5ddd0") background-color=(active ? "#b45309" : "#ffffff")
        text "Toggle"
"##;
        let dir = std::env::temp_dir().join(format!("exact-tx-style-order-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let out_dir = dir.join("out");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("app.json"),
            r#"{"app":{"name":"StyleOrder","id":"style.order"}}"#,
        )
        .unwrap();
        std::fs::write(dir.join("app.contract"), src).unwrap();
        let built = build(&Build {
            app: dir.clone(),
            out: out_dir.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        let html = std::fs::read_to_string(out_dir.join("index.html")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let ssr_pos_bg = html.find("background-color:#ffffffff;").expect("SSR bg");
        let ssr_pos_border = html
            .find("border-top-color:#e5ddd0ff;")
            .expect("SSR border");
        let ssr_pos_color = html.find("color:#111111ff;").expect("SSR color");
        assert!(
            ssr_pos_bg < ssr_pos_border && ssr_pos_border < ssr_pos_color,
            "SSR dynamic styles must be in StyleId order"
        );
        let script = html.split("<script>").nth(1).unwrap();
        let js_pos_bg = script.find("background-color:#ffffffff;").expect("JS bg");
        let js_pos_border = script
            .find("border-top-color:#e5ddd0ff;")
            .expect("JS border");
        let js_pos_color = script.find("color:#111111ff;").expect("JS color");
        assert!(
            js_pos_bg < js_pos_border && js_pos_border < js_pos_color,
            "JS dynamic styles must match SSR canonical StyleId order (bg={js_pos_bg}, border={js_pos_border}, color={js_pos_color})"
        );
    }

    #[test]
    fn seeded_tx_wire_cold_patch_removes_doomed_before_place_and_aligns_heads() {
        let dom = "function patch(parent,rows){if(parent._rows===rows)return;parent._rows=rows;const old=new Map();for(const n of parent.children)old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);let cursor=parent.firstElementChild;for(const row of rows){let node=old.get(row.key);const fresh=!node;old.delete(row.key);if(node&&node._row===row){if(node!==cursor)parent.insertBefore(node,cursor);else cursor=cursor.nextElementSibling;continue;}if(!node){node=document.createElement(row.tag);node.dataset.k=row.key;}if(!node._door){node._door=e=>e;}for(const [name,value]of Object.entries(row.attrs)){if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);}if(row.text!==undefined){node.textContent=row.text;}else patch(node,row.children);node._row=row;node._press=row.press;if(node!==cursor)parent.insertBefore(node,cursor);else cursor=cursor.nextElementSibling;}for(const node of old.values()){controlDrop(node);node.remove();}if(parent===r)documentHead();}";
        let wired = crate::tx_patch::wire_cold_patch(
            dom.to_owned(),
            true,
            false,
            false,
            "",
            "if(node!==cursor)parent.insertBefore(node,cursor);else cursor=cursor.nextElementSibling;",
            "for(const node of old.values()){controlDrop(node);node.remove();}",
            "if(parent===r)documentHead();",
        )
        .unwrap();
        let dead_pos = wired
            .find("const keep=new Set();")
            .expect("dead-before-place");
        let loop_pos = wired
            .find("for(const row of rows){let node,fresh;")
            .unwrap();
        assert!(
            dead_pos < loop_pos,
            "doomed children must be removed before the placement loop"
        );
        assert!(
            wired.contains("controlDrop(node);node.remove();"),
            "controlDrop must run during dead-before-place removal"
        );
        assert!(
            wired.contains("parent.insertBefore(node,anchors[i])"),
            "coldHeads must insert at exact index via captured anchors"
        );
    }

    #[test]
    fn external_startup_lazy_boot_emits_high_priority_head_preload() {
        let mut html = String::from(
            "<!doctype html><html><head><title>T</title></head><body>\
<script data-exact-route-requests></script>\
<script>(()=>{const r=document.currentScript.parentElement;document.currentScript.remove();\
let coldPatch=true;",
        );
        html.push_str(&" ".repeat(25_000));
        html.push_str("if(!startupBoundary(activate))activate();})();</script></body></html>");
        let compiled = contract::compile("component App\n  view\n    text \"ok\"\n").unwrap();
        let plan = Plan::new(&compiled);
        let (wrapped, ext) = wrap_document(&plan, &html).expect("wrapped external defer");
        let (boot_path, _) = ext.expect("external defer module");
        let preload = format!(
            "<link rel=\"preload\" as=\"script\" fetchpriority=\"high\" href=\"/{boot_path}\""
        );
        let preload_pos = wrapped.find(&preload).expect("head preload link");
        let head_end = wrapped.find("</head>").expect("closing head");
        assert!(
            preload_pos < head_end,
            "preload link must appear inside <head>"
        );
        assert!(
            wrapped.contains(&format!("<script defer src=\"/{boot_path}\"")),
            "matching defer script must be emitted"
        );
    }

    #[test]
    fn seeded_shared_external_boot_deduplicates_multipage_nav_and_keeps_small_sites_inline() {
        let compiled = contract::compile(
            "component App\n  state n = 0\n  action inc\n    n = n + 1\n  view\n    button press=inc\n      text `${n}`\n",
        )
        .unwrap();
        let plan = Plan::new(&compiled);
        let opts = Build {
            app: std::path::PathBuf::from("."),
            out: std::path::PathBuf::from("out"),
            development: false,
            fragment: None,
        };
        let census = Census::default();
        let pad = " ".repeat(SHARED_EXTERNAL_MIN_BYTES);
        let make_doc = |slug: &str, extra: &str| {
            let mut html = String::from("<!doctype html><html><head><title>");
            html.push_str(slug);
            html.push_str("</title></head><body><div><button>");
            html.push_str(slug);
            html.push_str(
                "</button><script>(()=>{const r=document.currentScript.parentElement;\
document.currentScript.remove();let coldPatch=false;coldPatch=true;",
            );
            html.push_str(extra);
            html.push_str(&pad);
            html.push_str(
                "let nav=routeShape({tabs:[[\"doc\",[[1,\"doc\",routeAddress(),\"doc\",[\"",
            );
            html.push_str(slug);
            html.push_str(
                "\"],'']]]],tab:\"doc\",next:2});\
if(start.router?.stack?.at(-1)?.[2]===routeAddress())nav=routeShape(start.router);})();</script></div></body></html>",
            );
            html
        };

        // 5 sibling pages (>= SHARED_EXTERNAL_MIN_DOCS) sharing >= 48 KB script except nav slug:
        let slugs = ["alpha", "beta", "gamma", "delta", "epsilon"];
        let mut docs = BTreeSet::new();
        let mut files = BTreeMap::new();
        for slug in slugs {
            let file = format!("docs/{slug}/index.html");
            docs.insert(file.clone());
            files.insert(file, make_doc(slug, "").into_bytes());
        }
        maybe_wrap_documents(&plan, &opts, &census, &docs, &mut files);
        let ext_files: Vec<_> = files
            .keys()
            .filter(|k| k.starts_with("regions/") && k.ends_with(".js"))
            .cloned()
            .collect();
        assert_eq!(
            ext_files.len(),
            1,
            "all 5 sibling pages must deduplicate to one shared external boot module"
        );
        let ext_js = std::str::from_utf8(&files[&ext_files[0]]).unwrap();
        assert!(
            ext_js.contains("let nav=routeShape(r._ir(initUrl));if(start.router"),
            "shared external boot must read per-page router initializer from r._ir(initUrl)"
        );
        for slug in slugs {
            let html = std::str::from_utf8(&files[&format!("docs/{slug}/index.html")]).unwrap();
            assert!(
                html.len() < 4096,
                "wrapped HTML must shrink from >48 KB to a compact shell (got {} B)",
                html.len()
            );
            assert!(html.contains(&format!(
                "<link rel=\"preload\" as=\"script\" fetchpriority=\"high\" href=\"/{}\"",
                ext_files[0]
            )));
            assert!(html.contains(&format!(
                "<script defer src=\"/{}\" integrity=\"sha256-",
                ext_files[0]
            )));
            assert!(
                html.contains(&format!("r._ir=initUrl=>({{tabs:[[\"doc\",[[1,\"doc\",initUrl,\"doc\",[\"{slug}\"],'']]]],tab:\"doc\",next:2}});")),
                "each page must supply its own exact slug via r._ir(initUrl)"
            );
        }

        // Seeded refusal 1 (P9): fewer than 4 documents stay 0-RTT inline (0 external files).
        let mut small_docs = BTreeSet::new();
        let mut small_files = BTreeMap::new();
        for slug in ["one", "two", "three"] {
            let file = format!("docs/{slug}/index.html");
            small_docs.insert(file.clone());
            small_files.insert(file, make_doc(slug, "").into_bytes());
        }
        maybe_wrap_documents(&plan, &opts, &census, &small_docs, &mut small_files);
        assert!(
            !small_files.keys().any(|k| k.starts_with("regions/")),
            "sites below SHARED_EXTERNAL_MIN_DOCS must remain 0-RTT inline"
        );

        // Seeded refusal 2: a non-nav script difference must never collide with the shared module.
        let mut mixed_docs = BTreeSet::new();
        let mut mixed_files = BTreeMap::new();
        for slug in ["a", "b", "c", "d"] {
            let file = format!("docs/{slug}/index.html");
            mixed_docs.insert(file.clone());
            mixed_files.insert(file, make_doc(slug, "").into_bytes());
        }
        mixed_docs.insert("docs/custom/index.html".into());
        mixed_files.insert(
            "docs/custom/index.html".into(),
            make_doc("custom", "const uniqueMarker=1;").into_bytes(),
        );
        maybe_wrap_documents(&plan, &opts, &census, &mixed_docs, &mut mixed_files);
        let custom_html = std::str::from_utf8(&mixed_files["docs/custom/index.html"]).unwrap();
        assert!(
            custom_html.contains("const uniqueMarker=1;")
                && !custom_html.contains("<script defer src=\"/regions/"),
            "distinct non-nav script body must stay isolated from the shared external boot"
        );
    }
}
