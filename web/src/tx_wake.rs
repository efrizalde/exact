//! Cold-dormant single-session wake-up for content and form routes on `tx_split`
//! publications.
//!
//! Routes whose cold view has no state-reactive collections and no inline tab-key handler
//! ship zero eager activation JS: the full cold activation session is extracted to an
//! SRI-verified ES module `regions/<boot-hash>.js` with Merkle-chained child chunk hashes,
//! leaving only a single-entry `<script type="importmap">` in `<head>` and a ~1.1 KB inline
//! Wake-Up Door that loads and adopts the live single session on first interaction or SPA
//! navigation while preserving typed drafts and replaying the triggering gesture in order.
use crate::{chunk_api, plan::Plan, region_tx::TxDoc, regions};
use std::collections::BTreeMap;

/// Result of deferring a cold `tx_split` document's activation script into an SRI-verified
/// wake-up module `regions/<boot-hash>.js`.
pub(crate) struct DeferredBoot {
    pub html: String,
    pub integrity: BTreeMap<String, String>,
    pub boot_path: String,
}

/// Minimum raw boot-script size (bytes) before extracting an interactive cold route behind
/// a network wake round-trip; handler-free content routes stay dormant at any size.
const MIN_WAKE_BOOT_BYTES: usize = 16_000;

const EARLY_RECORDER_HEAD: &str =
    "<script>{const s=document.currentScript,r=s.parentNode;const q=r._log=[];";
const EARLY_RECORDER_TAIL: &str = "s.replaceWith('');}</script>";
const LOAD_REGION_ORIG: &str = "const loadRegion=path=>{const i=regionIntegrity()?.['/'+path];if(!i)return Promise.reject(Error('Region integrity check failed: '+path));return verifiedRegion(path,i);};";

/// Attempt to convert an already-patched cold `tx_split` document into a Cold-Dormant
/// Single-Session Wake-Up document. Returns `None` when the route stays eager inline
/// (e.g., interactive list/tab pages like `/order`, or documents needing boot-time effects).
pub(crate) fn maybe_defer_boot(
    plan: &Plan,
    defer_nav: bool,
    doc: &TxDoc,
    patched: &str,
    integrity: &BTreeMap<String, String>,
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<Option<DeferredBoot>, String> {
    if !eligible(plan, defer_nav, doc, patched) {
        return Ok(None);
    }

    let Some((script_start, body_start, body_end, script_end)) = find_tx_script_span(patched)
    else {
        return Ok(None);
    };
    let raw_body = &patched[body_start..body_end];
    if doc.has_cold_handlers && raw_body.len() < MIN_WAKE_BOOT_BYTES {
        return Ok(None);
    }
    if !raw_body.contains("const r=document.currentScript.parentElement;")
        || !raw_body.contains(LOAD_REGION_ORIG)
        || !raw_body.contains("function regionRunLink(")
        || !raw_body.contains("function regionEntryChange(")
    {
        return Ok(None);
    }

    // 1. Build the SRI-authenticated ES boot module with Merkle-chained hashes for
    // `regions/nav-<hash>.js` and sibling/cold route templates.
    let verify_js: String = include_str!("region-verified.js")
        .lines()
        .map(str::trim)
        .collect();
    let hashes_json = serde_json::to_string(integrity).unwrap();
    let load_region_merkle = format!(
        "const regionHashes={hashes_json};\
const loadRegion=path=>{{const i=regionIntegrity()?.['/'+path]||regionHashes['/'+path];\
if(!i)return Promise.reject(Error('Region integrity check failed: '+path));\
return verifiedRegion(path,i);}};"
    );

    let mut boot_body = raw_body
        .replacen("const r=document.currentScript.parentElement;", "", 1)
        .replacen("document.currentScript.remove();", "", 1)
        .replacen(&verify_js, "", 1)
        .replacen(LOAD_REGION_ORIG, &load_region_merkle, 1)
        .replacen("routeURL(routeAddress(),true)", "routeURL(initUrl,true)", 1)
        .replacen(",routeAddress(),", ",initUrl,", 1)
        .replacen("===routeAddress()", "===initUrl", 1);

    // Ensure no leftover currentScript references remain inside the ES module body.
    if boot_body.contains("document.currentScript") {
        return Ok(None);
    }
    boot_body.push_str("return {runLink:regionRunLink,onEntryChange:regionEntryChange};");

    let boot_src = format!("export default function(r,verifiedRegion,initUrl){{{boot_body}}}");
    let boot_path = format!("regions/{}.js", chunk_api::digest(boot_src.as_bytes()));
    files.insert(boot_path.clone(), boot_src.into_bytes());

    let mut boot_integrity = BTreeMap::new();
    boot_integrity.insert(format!("/{boot_path}"), regions::sri_of(&boot_path));

    // 2. Build the compact inline Cold Wake-Up Door and replace the main activation script
    // (also removing any redundant inline early-input recorder script and cold `data-k="n..."`
    // attributes that `coldPatch` stamps automatically on wake).
    let door = build_wake_door(plan);
    let mut out = String::with_capacity(patched.len() - (script_end - script_start) + door.len());
    let prefix = strip_cold_data_k(&strip_early_recorder(&patched[..script_start]));
    out.push_str(&prefix);
    out.push_str(&door);
    out.push_str(&patched[script_end..]);

    Ok(Some(DeferredBoot {
        html: out,
        integrity: boot_integrity,
        boot_path,
    }))
}

fn eligible(plan: &Plan, defer_nav: bool, doc: &TxDoc, patched: &str) -> bool {
    defer_nav
        && !doc.has_inline_tabs
        && !doc.has_reactive_each
        && plan.timers.is_empty()
        && plan.resources.is_empty()
        && plan.module_events.is_empty()
        && plan.tools.is_empty()
        && plan.sequences.is_empty()
        && !plan.facts.drawings.enabled()
        && !plan.facts.media.enabled()
        && !plan.facts.modules.enabled()
        && !crate::window_mode::enabled(plan)
        && patched.contains("coldPatch=true")
        && !patched.contains("data-exact-height-target")
        && !patched.contains("r._focus")
        && !patched.contains("data-exact-viewport")
}

fn find_tx_script_span(html: &str) -> Option<(usize, usize, usize, usize)> {
    let marker = html.find("const regionViews=new Map(")?;
    let script_start = html[..marker].rfind("<script>(()=>{")?;
    let body_start = script_start + "<script>(()=>{".len();
    let close_rel = html[marker..].find("})();</script>")?;
    let body_end = marker + close_rel;
    let script_end = body_end + "})();</script>".len();
    Some((script_start, body_start, body_end, script_end))
}

fn strip_early_recorder(prefix: &str) -> String {
    let Some(start) = prefix.find(EARLY_RECORDER_HEAD) else {
        return prefix.to_owned();
    };
    let Some(rel_end) = prefix[start..].find(EARLY_RECORDER_TAIL) else {
        return prefix.to_owned();
    };
    let end = start + rel_end + EARLY_RECORDER_TAIL.len();
    let mut out = String::with_capacity(prefix.len() - (end - start));
    out.push_str(&prefix[..start]);
    out.push_str(&prefix[end..]);
    out
}

/// Strip ` data-k="n<digits>"` inside opening HTML tags of a Cold-Dormant document.
/// When the session wakes, `coldPatch` adopts children by index and stamps `node.dataset.k = row.key`.
fn strip_cold_data_k(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let bytes = html.as_bytes();
    let mut i = 0usize;
    let mut copied = 0usize;
    let mut in_tag = false;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if !in_tag {
            if b == b'<' {
                in_tag = true;
            }
            i += 1;
            continue;
        }
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            i += 1;
            continue;
        }
        if b == b'>' {
            in_tag = false;
            i += 1;
            continue;
        }
        if b == b' ' && html[i..].starts_with(" data-k=\"n") {
            let mut j = i + " data-k=\"n".len();
            let digits_start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > digits_start && bytes.get(j) == Some(&b'"') {
                out.push_str(&html[copied..i]);
                i = j + 1;
                copied = i;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&html[copied..]);
    out
}

fn build_wake_door(plan: &Plan) -> String {
    let script = "(()=>{const s=document.currentScript,r=s.parentElement,iu=location.pathname+location.search;s.remove();\
async function verifiedRegion(p,i){if(!('integrity'in Request.prototype))throw Error('SRI');\
const q=await fetch('/'+p,{integrity:i,mode:'same-origin'});\
if(!q.ok)throw Error(p);\
const u=URL.createObjectURL(new Blob([await q.arrayBuffer()],{type:'text/javascript'}));\
try{return await import(u);}finally{URL.revokeObjectURL(u);}}\
let mp,api,aw=0;const dirty=new Set(),q=[],ac=new AbortController(),sig={capture:1,signal:ac.signal},\
on=(t,e,f)=>t.addEventListener(e,f,sig),\
inp='input,textarea,select',btn='button,[role=\"button\"],[role=\"tab\"]',\
ev=(n,t)=>n.dispatchEvent(new Event(t,{bubbles:1,cancelable:1})),\
go=()=>{wake().catch(()=>{});};\
const load=()=>mp??=(async()=>{const m=document.querySelector('script[type=\"importmap\"]'),\
e=m&&Object.entries(JSON.parse(m.textContent).integrity||{})[0];\
if(!e)throw Error('SRI');return(await verifiedRegion(e[0].slice(1),e[1])).default;})().catch(e=>{mp=0;throw e;});\
const wake=()=>api?Promise.resolve(api):load().then(fn=>{if(api)return api;aw=1;ac.abort();\
const vs=[...dirty].map(n=>[n,n.type==='checkbox'||n.type==='radio'?n.checked:n.value]);dirty.clear();\
api=fn(r,verifiedRegion,iu);\
for(const[n,v]of vs){if(!r.contains(n))continue;\
if(n.type==='checkbox'||n.type==='radio'){if(n.checked!==v)n.checked=v;if(n.model!==v)ev(n,'change');}\
else{if(n.value!==v)n.value=v;if(n.model!==v)ev(n,n.localName==='select'?'change':'input');}}\
for(const[k,t,e]of q.splice(0)){if(!r.contains(t)||t.disabled||t.closest('[inert]'))continue;\
if(k)ev(t,'submit');else if(t._door&&t._press)t._door(e);else t./*click*/;}\
return api;});\
on(r,'pointerdown',e=>{if(e.target?.closest?.('a,'+btn+','+inp))load().catch(()=>{});});\
on(r,'focusin',e=>{if(e.target?.matches?.(inp))load().catch(()=>{});});\
const mk=e=>{const t=e.target;if(t?.matches?.(inp)){dirty.add(t);go();}};\
on(r,'input',mk);on(r,'change',mk);\
on(r,'click',e=>{const t=e.target?.closest?.(btn);if(!t||t.disabled||t.closest('a'))return;e.preventDefault();e.stopPropagation();q.push([0,t,e]);go();});\
on(r,'submit',e=>{if(!e.target)return;e.preventDefault();e.stopPropagation();q.push([1,e.target,e]);go();});\
const nv=globalThis.navigation;\
if(nv){\
on(nv,'navigate',e=>{if(aw||!r.isConnected||!e.canIntercept||e.hashChange||e.downloadRequest!==null||!/^push|replace$/.test(e.navigationType))return;\
const a=e.sourceElement?.closest('a');if(a?.matches('[target],[download]'))return;\
const u=new URL(e.destination.url);if(u.origin!==location.origin)return;\
e.intercept({focusReset:'manual',scroll:'manual',async handler(){try{const b=await wake();e.signal.throwIfAborted();await b.runLink(e,u,a);}catch{if(!e.signal.aborted)location.assign(e.destination.url);}}});});\
on(nv,'currententrychange',e=>{if(!aw&&e.navigationType==='traverse')wake().then(b=>b.onEntryChange(e),()=>location.reload());});\
}else on(self,'popstate',()=>{if(!aw)wake().then(b=>b.onEntryChange({navigationType:'traverse'}),()=>location.reload());});\
})();";
    let script = script.replace(
        "/*click*/",
        crate::active::events::replay_click(plan.takes_mouse_record()),
    );
    let body = crate::sanitize::escape_inline_script(&script);
    format!("<script>{body}</script>")
}
