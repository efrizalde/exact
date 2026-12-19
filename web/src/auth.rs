//! The web target's account sign-in (LLP 1172.009 E5, E15). A backend on the page's own
//! origin keeps the tokens and sets an `HttpOnly` session cookie, so no script on the page
//! reads a credential. The build answers `exactAccount()`, `exactSignIn()` and
//! `exactSignOut()` as declared requests to the endpoints `auth.web` names, carried by the
//! page's request runtime with the session cookie (`credentials: 'same-origin'`). The account
//! runtime (`auth.js`) is emitted only into a page that declares web sign-in, so every other
//! page keeps every byte (P9).

use crate::plan::Plan;
use exact_plan::{FetchPartsRange, FetchPartsRow, FetchesRow, StrId};

/// The account sources, each with its method and the `auth.web` endpoint it asks.
const SOURCES: [(&str, &str); 3] = [
    ("exactAccount", "GET"),
    ("exactSignIn", "POST"),
    ("exactSignOut", "POST"),
];

/// Answer `plan`'s account sources from `manifest`'s `auth.web`, after lowering: each becomes
/// a declared request to the page's own origin. A plan that names no account source, or a
/// manifest without `auth.web`, is left as it was.
pub(crate) fn lower(plan: &mut exact_plan::Plan, manifest: &serde_json::Value) {
    let Ok(Some(web)) = contract::web_auth(manifest) else {
        return;
    };
    for (name, method) in SOURCES {
        let url = match name {
            "exactAccount" => &web.session,
            "exactSignIn" => &web.sign_in,
            _ => &web.sign_out,
        };
        let Some(source) = plan.sources.iter().position(|s| plan.str(s.name) == name) else {
            continue;
        };
        if plan.fetch_named(name).is_some() {
            continue;
        }
        let headers = if method == "POST" {
            // A header a cross-site form cannot send: a cross-origin caller is preflighted.
            vec![("X-Exact-Account", name)]
        } else {
            vec![]
        };
        let start = plan.fetch_parts.len() as u32;
        for (header, value) in headers {
            let row = FetchPartsRow {
                name: intern(plan, header),
                value: intern(plan, value),
            };
            plan.fetch_parts.push(row);
        }
        let headers = FetchPartsRange {
            start,
            len: plan.fetch_parts.len() as u32 - start,
        };
        let row = FetchesRow {
            source: exact_plan::SourcesId(source as u32),
            method: intern(plan, method),
            url: intern(plan, url),
            origin: intern(plan, "this page's origin"),
            params: FetchPartsRange { start, len: 0 },
            headers,
            body: intern(plan, ""),
            document: intern(plan, ""),
            pointer: intern(plan, ""),
        };
        plan.fetches.push(row);
    }
}

fn intern(plan: &mut exact_plan::Plan, text: &str) -> StrId {
    let found = plan.strings.iter().position(|s| s == text);
    StrId(found.unwrap_or_else(|| {
        plan.strings.push(text);
        plan.strings.len() - 1
    }) as u32)
}

/// Whether `plan` answers account sources as `lower` writes them: a page with web sign-in.
/// Such a page keeps no visit values on browser entries: a draft can contain an account
/// answer, and an entry has no login generation to check it against on a later traversal
/// (LLP 1172.007.000 I24).
pub(crate) fn declared(plan: &Plan) -> bool {
    SOURCES
        .iter()
        .any(|(name, _)| plan.fetch_named(name).is_some())
}

/// All visits share the live document's account and request book.
pub(crate) fn refusal(
    plan: &Plan,
    census: &crate::census::Census,
    live: bool,
) -> Option<&'static str> {
    if !declared(plan) {
        return None;
    }
    if census.split_regions || census.tx_split {
        return Some("account sign-in requires a whole document. Publish without split regions");
    }
    if census.fragment.is_some() || census.embed.is_some() {
        return Some(
            "account sign-in requires a whole document. Build without a fragment or embedding",
        );
    }
    if plan.resources.iter().any(|r| r.keep) {
        return Some("account sign-in cannot keep answers across launches. Remove `keep`");
    }
    if plan.router.is_some() && crate::web_persist::has_persisted_slots(plan) {
        return Some("routed account sign-in cannot share state between logins. Remove `persist`");
    }
    if !live {
        return Some(
            "account sign-in on the web requires a live document. Publish without snapshots",
        );
    }
    None
}

/// The session GET establishes the login. Every other request uses it.
pub(crate) fn factory(plan: &Plan, f: &FetchesRow, request: String) -> String {
    if !declared(plan) {
        return request;
    }
    let make = format!("({request})(args)");
    match plan.str(plan.sources[f.source.0 as usize].name) {
        "exactAccount" => format!("args=>({{...{make},check:true}})"),
        "exactSignIn" | "exactSignOut" => format!("args=>accountSend({make},true)"),
        _ => format!("args=>accountSend({make})"),
    }
}

const RAW_REPLY: &str = "/*account.reply.raw*/";

/// Account validation needs the original reply even when decoding retains numeric rows.
pub(crate) fn reply_fields(plan: &Plan, template: &str) -> Result<String, String> {
    let raw = if declared(plan) { ",raw:parsed" } else { "" };
    crate::active::events::replace_once(template, RAW_REPLY, raw)
}

fn account_script(paginated: bool) -> Result<String, String> {
    let template = include_str!("auth.js");
    if !paginated {
        return Ok(template.to_owned());
    }
    // An account switch can reopen the same query in this turn. Close it
    // first so a forced refresh cannot preserve the previous login's pages.
    let script = crate::active::events::replace_once(
        template,
        "resources.map(row=>row.value)",
        "resources.map(row=>row.pageLimit?null:row.value)",
    )?;
    crate::active::events::replace_once(
        &script,
        "    Object.assign(row,blank);",
        "    if(row.pageLimit){pageGate(row,i,false);continue;}Object.assign(row,blank);",
    )
}

/// Attach the account runtime to the document's request and delivery paths.
/// Each edit must find exactly one hook in the selected runtime.
pub(crate) fn runtime(
    plan: &Plan,
    web: Option<&contract::WebAuth>,
    activation: &mut String,
) -> Result<(), String> {
    if !declared(plan) {
        return Ok(());
    }
    let web = web.ok_or("account sign-in on the web needs `auth.web`")?;
    let indices = |name: &str| -> Vec<String> {
        let rows = plan.resources.iter().map(|r| plan.str(r.source));
        let rows = rows.enumerate().filter(|(_, source)| match name {
            "" => *source != "exactAccount" && plan.fetch_named(source).is_some(),
            _ => *source == name,
        });
        rows.map(|(i, _)| i.to_string()).collect()
    };
    let fetch = |name: &str| {
        let found = plan
            .fetches
            .iter()
            .position(|f| plan.str(plan.sources[f.source.0 as usize].name) == name);
        found.map_or("-1".into(), |i| i.to_string())
    };
    let rows = indices("exactAccount");
    let template = account_script(!plan.resource_pages.is_empty())?;
    let mut script = crate::routes::select_template(&template, "routed", plan.router.is_some());
    for (from, to) in [
        ("/*account.app*/''", crate::resource::quote(&plan.app_id)),
        ("/*account.issuer*/''", crate::resource::quote(&web.issuer)),
        (
            "/*account.session*/''",
            crate::resource::quote(&web.session),
        ),
        ("/*account.rows*/[]", format!("[{}]", rows.join(","))),
        (
            "/*account.scoped*/[]",
            format!("[{}]", indices("").join(",")),
        ),
        ("/*account.sign-in*/-1", fetch("exactSignIn")),
        ("/*account.sign-out*/-1", fetch("exactSignOut")),
    ] {
        script = script.replacen(from, &to, 1);
    }
    let mut edit = |from: &str, to: &str| -> Result<(), String> {
        if activation.matches(from).count() != 1 {
            return Err(format!(
                "Restore the request runtime the account runtime edits: {from}"
            ));
        }
        *activation = activation.replacen(from, to, 1);
        Ok(())
    };
    // The action can copy a private reply before it asks to change the login.
    // Discard that turn's buffered writes while keeping later navigation live.
    if plan.fetch_named("exactSignIn").is_some() || plan.fetch_named("exactSignOut").is_some() {
        edit(
            "for(const [i,v]of edits)applyWrite(i,v);",
            "if(!accountLeaving(true))for(const [i,v]of edits)applyWrite(i,v);",
        )?;
    }
    edit("credentials:'omit'", "credentials:'same-origin'")?;
    edit(
        "const session=crypto.randomUUID()",
        "const session=accountId()",
    )?;
    if !plan.resources.is_empty() {
        edit(
            "options.cache=forced?'reload':'default';",
            "options.cache='no-store';",
        )?;
    }
    edit(
        "fetch(request.url,options)",
        "accountFetch(request,options)",
    )?;
    edit(
        "const result=turn(apply(decodeReply(entry,reply)));",
        "const result=accountReceive(entry,reply,apply);",
    )?;
    let anchor = "function turn(";
    if activation.matches(anchor).count() != 1 {
        return Err(format!(
            "Restore the turn the account runtime precedes: {anchor}"
        ));
    }
    let at = activation.find(anchor).expect("counted once");
    activation.insert_str(at, &script);
    Ok(())
}

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;
