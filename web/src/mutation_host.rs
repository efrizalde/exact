//! The development host runtime: the host template of a development page, its reply hook,
//! and the omitted-style and member-target hooks it places in that template.
use super::*;
const MEMBER_TARGET: &str = "hostTargets[0][e.resource]";
pub(super) fn mutation_sends(plan: &Plan) -> Checked<(bool, bool)> {
    use exact_plan::{bytecode::instructions, StrId};

    let module = &plan.facts.app_module;
    let mut any_send = false;
    let mut app_send = false;
    for action in &plan.actions {
        let ops = instructions(plan.code(action.body))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("{error:?}"))?;
        let mut sends = ops.iter().filter(|op| op.op == Opcode::Send).peekable();
        if sends.peek().is_none() {
            continue;
        }
        any_send = true;
        app_send |= module.enabled()
            && sends.any(|op| module.has_source(plan.str(StrId(op.args[1] as u32))));
        if ops.iter().any(|op| {
            op.op == Opcode::StoreSlot
                && plan.mutations.iter().any(|m| m.slot.0 == op.args[0] as u32)
        }) {
            return Err("mutation actions cannot mix sends and mutation assignments; put the assignment in a separate action".into());
        }
    }
    Ok((any_send, app_send))
}

pub(super) fn host_runtime(
    plan: &Plan,
    visit: bool,
    census: &Census,
    reply_cause: bool,
) -> Checked<String> {
    let window = crate::window_mode::enabled(plan);
    let modes = crate::mode::retained(plan);
    let leaves = modes && crate::leaf_updates::enabled(plan);
    let previous = if window {
        "hostStamp?.rows"
    } else {
        "hostStamp"
    };
    let result = if window { "rows" } else { "stamp" };
    let (commit, prepared, finish) = if window {
        ("  const mode=modeTurn,rowsAtCommit=prepared;hostCommit();\n  const present=(tuple=modeTuple)=>{\n", "rowsAtCommit", "};if(mode)mode.present=present;else present();\n")
    } else {
        ("  hostCommit();\n", "prepared", "")
    };
    let (mut stamp, selection) = if modes {
        (if leaves {
            format!("  const leaves=Array.from(leafPaint,([node,row])=>[node,hostModeEntries.get(node._row),row]);\n{commit}  const changed=hostModeChanged(leaves), next=hostModeStamp({prepared},{previous},true);\n  const {result}=changed&&next==={previous}?{{...next}}:next;\n")
        } else {
            format!("  const clean=typeof leafPaint==='undefined'||!leafPaint.size;\n{commit}  const {result}=hostModeStamp({prepared},{previous},clean);\n")
        }, "      const entry=hostSites[n.dataset.site],selection=n._row?.selection?JSON.parse(n._row.selection())[property]:undefined;\n")
    } else {
        // Lazy rows share all source items and keys. Stamp each owner once per commit.
        let stamp = if census.list_windows.lazy {
            "const owners=new Map(),stamp=JSON.stringify(prepared,(k,v)=>{if(k==='_w'&&typeof v?.emit==='function'){if(owners.has(v))return owners.get(v);owners.set(v,owners.size);}return v;});"
        } else {
            "const stamp=JSON.stringify(prepared);"
        };
        (format!("  {stamp}\n{commit}"),
         "      const entry=hostSites[n.dataset.site],selection=n.dataset.selection?JSON.parse(n.dataset.selection)[property]:undefined;\n")
    };
    if window {
        stamp.push_str("  const stamp=rows===hostStamp?.rows&&tuple===hostStamp.mode?hostStamp:{rows,mode:tuple};\n");
    }
    let revision =
        format!("  if(stamp!==hostStamp){{hostStamp=stamp;hostAdvance();}}\n{finish}}};\n");
    let mut runtime = include_str!("host-dev-start.js").to_owned();
    runtime.push_str(&stamp);
    runtime.push_str(&revision);
    runtime.push_str(include_str!("host-edit.js"));
    runtime.push_str(include_str!("host-dev.js"));
    runtime.push_str(selection);
    let components = !plan.component_uses.is_empty();
    let callers = |template| {
        crate::routes::select_template(
            template,
            "mounted-caller",
            components && census.session_selection,
        )
    };
    runtime.push_str(&crate::routes::select_template(
        &crate::routes::select_template(
            &callers(include_str!("host-dev-style.js")),
            "selection",
            census
                .sites
                .iter()
                .any(|site| site.get("selections").is_some()),
        ),
        "token-links",
        !plan.theme.is_empty() || census.paint.is_some(),
    ));
    runtime.push_str(if census.session_selection {
        "  mounted:(sites,elements=[...r.querySelectorAll('[data-site]')])=>elements."
    } else {
        "  mounted:sites=>[...r.querySelectorAll('[data-site]')]."
    });
    runtime.push_str(&crate::routes::select_template(
        include_str!("host-dev-mount.js"),
        "component-frames",
        components,
    ));
    runtime.push_str(&host_reply(include_str!("host-dev-end.js"), reply_cause)?);
    if census.session_selection {
        runtime.push_str(include_str!("host-dev-selection.js"));
    }
    if modes {
        if leaves {
            runtime.push_str(include_str!("host-mode-leaves.js"));
        }
        runtime.push_str(include_str!("host-mode-stamp.js"));
        runtime.push_str(if leaves {
            "    const entry=before?.fields===fields&&before.below===below?before:{fields,below};\n    hostModeEntries.set(row,Object.assign(entry,{row}));\n    return entry;\n"
        } else {
            "    if(before?.fields===fields&&before.below===below){before.row=row;return before;}\n    return {row,fields,below};\n"
        });
        runtime.push_str(include_str!("host-mode-stamp-end.js"));
        runtime.push_str(include_str!("host-mode-trace.js"));
        let tuple = if census.sites.iter().any(|site| site.get("tuple").is_some()) {
            "hostSites[node.dataset.site].tuple??"
        } else {
            ""
        };
        runtime.push_str(&format!("    const node=nodes[row.node], tuple={tuple}node.closest('[data-exact-mode]')?.dataset.exactMode;\n"));
        runtime.push_str(include_str!("host-mode.js"));
    }
    if crate::resource::sources::keyed(plan) {
        runtime = crate::active::events::replace_once(
            &runtime,
            MEMBER_TARGET,
            "hostTargets[0][resources[e.resource].family??e.resource]",
        )?;
    }
    if visit {
        for (anchor, replacement) in [
            ("commitView=()=>{", "commitView=visit=>{"),
            ("hostCommit();", "hostCommit(visit);"),
        ] {
            runtime = crate::active::events::replace_once(&runtime, anchor, replacement)?;
        }
    }
    if census.uses_omitted_style_reader() {
        runtime = omitted_style_runtime(&runtime)?;
    }
    if census
        .paint
        .as_ref()
        .is_some_and(|paint| paint.install_ranges)
    {
        runtime.push_str(&callers(include_str!("host-edit-ranges.js")));
        if census.editable_button_layout {
            runtime.push_str(include_str!("host-edit-layout.js"));
        }
    }
    Ok(runtime
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("//"))
        .collect())
}

const STYLE_LOOKUP: &str = "const nodes=[...r.querySelectorAll('[data-site]')],number=n=>nodes.indexOf(n),numeric=/^(?:node )?([0-9]+)$/.exec(id);\n    const first=numeric&&Number(numeric[1])<=0xffffffff?nodes[Number(numeric[1])]:this.node(id);";
const STYLE_READ: &str = "const read=n=>{";

fn omitted_style_runtime(base: &str) -> Checked<String> {
    use crate::active::events::replace_once;
    let indexed = replace_once(
        base,
        STYLE_LOOKUP,
        r"hostStyleVisits=0;
    const nodes=hostMutations?hostNodes:[...r.querySelectorAll('[data-site]')];
    const number=n=>hostMutations?hostNumbers.get(n):nodes.indexOf(n),numeric=/^(?:node )?([0-9]+)$/.exec(id);
    hostStyleVisits++;
    const first=numeric&&Number(numeric[1])<=0xffffffff?nodes[Number(numeric[1])]:hostMutations?hostNamed.get(id):this.node(id);",
    )?;
    let mut indexed = replace_once(
        &indexed,
        STYLE_READ,
        "const read=n=>hostOmittedTrace(n,property,resolve(n));\n    const resolve=n=>{",
    )?;
    indexed.push_str(include_str!("host-style-index.js"));
    Ok(indexed)
}

#[test]
fn seeded_omitted_style_hooks_refuse_absent_and_duplicate_anchors() {
    let runtime = include_str!("host-dev.js");
    for anchor in [STYLE_LOOKUP, STYLE_READ] {
        for replacement in [String::new(), anchor.repeat(2)] {
            let seeded = runtime.replace(anchor, &replacement);
            assert_ne!(runtime, seeded);
            let refusal = omitted_style_runtime(&seeded).unwrap_err();
            assert!(refusal.contains(&format!("{anchor:?}")), "{refusal}");
        }
    }
}

#[test]
fn seeded_member_target_hooks_refuse_absent_and_duplicate_anchors() {
    let runtime = include_str!("host-dev.js");
    for changed in [
        runtime.replace(MEMBER_TARGET, ""),
        runtime.replace(MEMBER_TARGET, &MEMBER_TARGET.repeat(2)),
    ] {
        assert!(
            crate::active::events::replace_once(&changed, MEMBER_TARGET, "member-family")
                .unwrap_err()
                .contains(MEMBER_TARGET)
        );
    }
}

pub(super) fn host_reply(template: &str, reply_cause: bool) -> Checked<String> {
    let reply = if reply_cause {
        concat!(
            "(ticket,reply)=>{let refusal;reply.refused=error=>{refusal=error;};",
            "const replied=complete(capabilities.find(c=>c.ticket===ticket),reply);",
            "const commit=replied==='CommitRefused';",
            "if(!commit&&(replied!=='ReplyRefused'||!refusal))return replied;",
            "const error=commit?(refusal??turn.error):refusal;",
            "return {[commit?'reply_commit_refused':'reply_refused']:{cause:error.message??JSON.stringify(error)}};}"
        )
    } else {
        "(ticket,reply)=>complete(capabilities.find(c=>c.ticket===ticket),reply)"
    };
    crate::active::events::replace_once(template, "/*reply.host*/", reply)
}

pub(super) fn reply_recovery(
    template: &str,
    reply_source: bool,
    reply_cause: bool,
) -> Checked<String> {
    let recovery = "turn(apply({failure:['error',turn.error.message,'']}))";
    let observe = if reply_cause {
        "reply.refused?.(turn.error),"
    } else {
        ""
    };
    let with_verdict = format!("({observe}{recovery},verdict=result)");
    crate::active::events::replace_once(
        template,
        "/*reply.recovery*/",
        if reply_source {
            &with_verdict
        } else {
            recovery
        },
    )
}

pub(super) fn checkpoint(
    template: &str,
    local: bool,
    late: bool,
    instances: Option<&crate::routes::InstanceSlots<'_>>,
) -> Checked<String> {
    let (save, restore) = if late {
        ("initialized,", "initialized=saved.initialized;")
    } else {
        ("", "")
    };
    let (locals, rollback) = match instances {
        Some(slots) if slots.keeps() => (
            ",kept:keptBegin(),instances:structuredClone(routeLocals)",
            "routeLocals=saved.instances;keptFinish(saved.kept,true);",
        ),
        Some(_) => (
            ",instances:structuredClone(routeLocals)",
            "routeLocals=saved.instances;",
        ),
        None => ("", ""),
    };
    // Without the request fields the preceding slot or control already ends in a comma.
    let locals = if local {
        locals.trim_start_matches(',')
    } else {
        locals
    };
    crate::control_emission::parts(
        template,
        &[
            ("late-save", save),
            ("late-restore", restore),
            ("instance-save", locals),
            ("instance-restore", rollback),
        ],
    )
}

pub(super) fn request_template(source: &str, writes: bool, scheduled: bool) -> String {
    let source = crate::routes::select_template(source, "scheduled", writes && scheduled);
    crate::routes::select_template(&source, "writes", writes)
}

pub(super) fn local_request_rows(plan: &Plan) -> Checked<()> {
    let source = plan
        .fetches
        .first()
        .map(|row| plan.sources[row.source.0 as usize].name)
        .or_else(|| plan.resources.first().map(|row| row.name))
        .or_else(|| {
            plan.mutations
                .first()
                .map(|row| plan.slots[row.slot.0 as usize].name)
        });
    if let Some(name) = source {
        return Err(format!(
            "Local continuation omits request delivery for {}; select the request delivery template",
            plan.str(name)
        ));
    }
    Ok(())
}

// Local turns omit delivery and scheduling from the same turn template.
pub(super) const DELIVERY_MARKERS: [&str; 3] = ["/*delivery{*/", "/*}else{*/", "/*}delivery*/"];

#[cfg(test)]
pub(crate) fn transaction_template(source: &str, local: bool) -> Checked<String> {
    test_transaction(source, local, true)
}

#[cfg(test)]
pub(crate) fn plan_transaction(plan: &Plan) -> String {
    test_transaction(
        include_str!("mutation.js"),
        false,
        !crate::resource::sources::read_only(plan),
    )
    .unwrap()
}

#[cfg(test)]
fn test_transaction(source: &str, local: bool, writes: bool) -> Checked<String> {
    transaction_with_requests(
        &reply_recovery(&request_template(source, writes, true), true, false)?,
        local,
        false,
        crate::routes::requests::Transport {
            mutations: true,
            ..Default::default()
        },
        false,
        false,
        None,
    )
}

pub(super) fn transaction_with_requests(
    source: &str,
    local: bool,
    launch: bool,
    transport: crate::routes::requests::Transport,
    normalized: bool,
    keep_headers: bool,
    drawing_runtime: Option<(&str, bool)>,
) -> Checked<String> {
    if DELIVERY_MARKERS
        .iter()
        .any(|marker| source.matches(marker).count() != 32)
    {
        return Err("Restore the delivery alternatives in the transaction template".into());
    }
    let source = crate::drawing::turn(source, drawing_runtime)?;
    let source = crate::routes::requests::wire_transport(
        &source,
        launch,
        transport,
        normalized,
        keep_headers,
    )?;
    let source = if local {
        crate::active::events::replace_once(&source, crate::resource::sources::GATES_END, "")?
    } else {
        source
    };
    Ok(crate::routes::select_template(&source, "delivery", !local))
}

#[cfg(test)]
pub(crate) fn full_transaction() -> String {
    transaction_template(include_str!("mutation.js"), false).unwrap()
}

/// Large development pages load the site table as data. The compact JSON
/// has already been escaped for an inline script, including line separators.
pub(super) fn inspector_sites(json: String) -> String {
    if json.len() < 128 * 1024 {
        return json;
    }
    let mut out = String::with_capacity(json.len() + 16);
    out.push_str("JSON.parse('");
    let mut start = 0;
    for (at, _) in json.match_indices(['\\', '\'']) {
        out.push_str(&json[start..at]);
        out.push('\\');
        start = at;
    }
    out.push_str(&json[start..]);
    out.push_str("')");
    out
}

#[test]
fn large_inspector_tables_preserve_inline_text_and_source_locations() {
    let site = serde_json::json!({"file":"it's\\quoted</script>\u{2028}漢.contract","line": 19});
    let sites = vec![site; 4096];
    let raw = crate::sanitize::escape_inline_script(&serde_json::to_string(&sites).unwrap());
    assert_eq!(inspector_sites("[]".into()), "[]");
    let script = inspector_sites(raw);
    assert!(script.starts_with("JSON.parse("));
    assert!(!script.contains("</script>"));
    let mut child = std::process::Command::new("bun")
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    writeln!(
        child.stdin.take().unwrap(),
        "console.log(JSON.stringify({script}))"
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<Vec<serde_json::Value>>(&output.stdout).unwrap(),
        sites
    );
}

pub(super) fn route_turn(
    plan: &Plan,
    mut runtime: String,
    visit: bool,
    local: bool,
) -> Checked<String> {
    let (capture, arg) = if visit {
        ("const visit=routeState();", "visit")
    } else {
        ("", "")
    };
    const SYNC: &str = "sync();gates();";
    let (prepare, gates) = if local {
        ("/*route.prepare*/", "")
    } else if crate::resource::sources::keyed(plan) {
        (SYNC, SYNC)
    } else {
        (SYNC, "sync();routeGates();")
    };
    let commit = crate::routes::commit_call(plan, true);
    for (anchor, replacement) in [
        (prepare, format!("{capture}{gates}").as_str()),
        ("commitView();", &format!("commitView({arg});")),
        (
            "function commitView(){patch(r,prepared);}",
            &format!("function commitView(){{patch(r,prepared);{commit}}}"),
        ),
        (
            "return {slots:read(),",
            "return {navigation:nav,slots:read(),",
        ),
        (
            "restore(saved.slots);",
            "restore(saved.slots);nav=saved.navigation;",
        ),
    ] {
        runtime = crate::active::events::replace_once(&runtime, anchor, replacement)?;
    }
    Ok(runtime)
}

// Queue writes on a single draft. A refused view still restores the original slots.
pub(super) fn draft(runtime: &str) -> Checked<String> {
    let hook = crate::active::events::replace_once;
    let runtime = hook(runtime, "edits.push([i,v]);", "edits[i]=v;")?;
    let runtime = hook(&runtime, ";edits=[];", ";edits=read();")?;
    hook(
        &runtime,
        "for(const [i,v]of edits)applyWrite(i,v);",
        "restore(edits);",
    )
}

pub(crate) fn request(plan: &Plan, f: &exact_plan::FetchesRow) -> Checked<String> {
    if crate::resource::sources::carried(plan, f) {
        return crate::resource::sources::request(plan, f);
    }
    let params = plan
        .fetch_parts(f.params)
        .map(|(name, _)| name)
        .collect::<Vec<_>>();
    let body = if plan.str(f.body).is_empty() {
        "''".into()
    } else {
        format!(
            "JSON.stringify({{{}}})",
            params
                .iter()
                .enumerate()
                .map(|(i, name)| format!("{}:args[{i}]", quote(name)))
                .collect::<Vec<_>>()
                .join(",")
        )
    };
    Ok(format!(
        "args=>({{method:{},url:{},body:{body},headers:{}}})",
        quote(plan.str(f.method)),
        params
            .iter()
            .enumerate()
            .fold(quote(plan.str(f.url)), |url, (i, name)| format!(
                "{url}.replaceAll({},encode(args[{i}]))",
                quote(&format!("{{{name}}}"))
            )),
        if plan.str(f.body).is_empty() {
            "[['Accept','application/json']]"
        } else {
            "[['Accept','application/json'],['Content-Type','application/json']]"
        }
    ))
}
