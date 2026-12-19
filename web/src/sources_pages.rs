//! One source reply is one page. The aggregate is only materialized on a full read.
use super::*;

const RUNTIME: &str = include_str!("sources-pages.js");

// A transient gate closure would discard a committed prefix even if a later
// pass reopened it. Settle the inputs first, keeping the request slots fixed.
pub(crate) fn order_gates(plan: &Plan, head: &mut String, runtime: String) -> Checked<String> {
    use crate::active::events::replace_once;
    let order = crate::derive::reply_order(plan, true)?;
    if order.iter().copied().eq(0..order.len()) {
        return Ok(runtime);
    }
    if super::keyed(plan) {
        return replace_once(
            &runtime,
            "resources.forEach((f,family)=>{",
            &format!("{order:?}.forEach(family=>{{const f=resources[family];"),
        );
    }
    if head.contains("function routeGates(){") {
        *head = replace_once(
            head,
            "for(const [index,row]of resources.entries()){",
            &format!("for(const index of {order:?}){{const row=resources[index];"),
        )?;
    }
    replace_once(
        &runtime,
        "for(const [index,r]of resources.entries()){",
        &format!("for(const index of {order:?}){{const r=resources[index];"),
    )
}

pub(crate) fn page_helpers(app: bool) -> String {
    use exact_plan::bytecode::{MAX_LIST_STEPS, MAX_VALUE_BYTES, MAX_VALUE_DEPTH, MAX_VALUE_NODES};
    let runtime = crate::routes::select_template(RUNTIME, "page-app", app);
    let measure = crate::expr::Helper::measure_value();
    let equality = crate::bindings::EQUALITY;
    format!(
        "{equality}const pageSteps={MAX_LIST_STEPS},maxNodes={MAX_VALUE_NODES};\
         function pageSize(value,prefix,depth=1){{\
         const maxBytes={MAX_VALUE_BYTES},maxDepth={MAX_VALUE_DEPTH};\
         let bytes=prefix?.bytes??0,nodes=prefix?.nodes??1;\
         {measure}measure(value,depth);return {{bytes,nodes}}}}\
         function pageValue(v,depth=0){{pageSize(v,{{bytes:0,nodes:0}},depth);return v}}{runtime}"
    )
}

// Validate each settled projection at the landing, including when its view
// is offscreen. Direct expressions are checked when the view reads them.
fn projection_checks(plan: &Plan, resource: exact_plan::ResourcesId) -> String {
    let mut checks = std::collections::BTreeSet::new();
    for (i, derive) in plan.derives.iter().enumerate() {
        let Some(view) = exact_plan::bytecode::page_derive(plan, i)
            .filter(|view| view.resource == resource.0 as usize)
        else {
            continue;
        };
        let call = format!("pageView(row,{})", view.field);
        checks.insert(match plan.list_maximum(derive.ty) {
            Some(max) => format!("if({call}.length>{max})throw Error('ValueTooLarge');"),
            None => format!("{call};"),
        });
    }
    if checks.is_empty() {
        String::new()
    } else {
        format!("check:row=>{{{}}},", checks.into_iter().collect::<String>())
    }
}

pub(crate) fn row(plan: &Plan, page: &exact_plan::ResourcePagesRow) -> Checked<String> {
    let row = plan.resource(page.resource);
    let elem = plan.type_(row.ty).elem.ok_or("page element type")?;
    let name = plan.str(row.source);
    let gate = gates(plan, row)?
        .into_iter()
        .next()
        .unwrap_or_else(|| "true".into());
    let checks = projection_checks(plan, page.resource);
    let query = request_expr(plan, page.query_key_expr)?;
    let next = request_expr(plan, page.next_expr)?;
    let app = crate::app_data::esm::resource(plan, row);
    let (request, origin, selected) = if app {
        let args = crate::app_data::esm::arguments(plan, row)?;
        (format!("({{pageArgs:[{args}]}})"), "", "v".into())
    } else {
        let (source, fetch) = plan
            .fetches
            .iter()
            .enumerate()
            .find(|(_, f)| plan.str(plan.sources[f.source.0 as usize].name) == name)
            .ok_or("paginated resource needs a declared source")?;
        let args = arguments(plan, row)?;
        (
            format!("pageRequest({source},[{args}])"),
            plan.str(fetch.origin),
            super::selected(plan, fetch.pointer, "v"),
        )
    };
    let decode = decode_reply(plan, elem, &selected, Some(plan.str(row.name)), true)?;
    let decode = format!("pageDecoder((v,charge,text)=>{decode})");
    Ok(format!(
        "pages({{{checks}pageLimit:{},source:{},origin:{},gate:()=>{gate},query:()=>{query},request:p0=>{request},next:(p0,p1)=>{next},decode:{decode}}})",
        page.max_pages, quote(name), quote(origin)
    ))
}

pub(super) fn members(gates: &mut String, app_families: bool) -> Checked<()> {
    let start = "const row=resources[index],enabled=f.gate(item)";
    let http = format!(
        "{start};if(pageScalarGate(row,index,forced.has(family),enabled,enabled?f.args(item):null))changed=true;"
    );
    if app_families {
        // Module arguments may be records. Keep the family's encoded signature and dispatch.
        *gates = replace_once(
            gates,
            start,
            &format!("if(!f.appMember){{{http}return index;}}{start}"),
        )?;
        Ok(())
    } else {
        super::replace_section(gates, start, "\n        return index;", &http)
    }
}

pub(super) fn wire(mut runtime: String, keyed: bool, app: bool) -> Checked<String> {
    if keyed {
        runtime = replace_once(
            &runtime,
            "if(!f.entries)return;",
            concat!(
                "if(f.pageLimit){if(pageGate(f,family))changed=true;return;}",
                "if(f.inputs){if(pageScalarGate(f,family,forced.delete(family)))changed=true;return;}",
                "if(!f.entries)return;"
            ),
        )?;
    } else {
        runtime = replace_once(
            &runtime,
            "for(const r of resources){const enabled=r.gate();if(enabled!==r.enabled){",
            concat!(
                "for(const [index,r]of resources.entries()){",
                "if(r.pageLimit){if(pageGate(r,index))changed=true;continue;}",
                "if(r.inputs){if(pageScalarGate(r,index,forced.delete(index)))changed=true;continue;}",
                "const enabled=r.gate();",
                "if(enabled!==r.enabled||enabled&&!r.platform&&!r.pending&&forced.has(index)){"
            ),
        )?;
        runtime = replace_once(
            &runtime,
            "else if(r.enabled!==before[index]||forced.has(index))",
            "else if(!r.pageLimit&&!r.inputs&&(r.enabled!==before[index]||forced.has(index)))",
        )?;
    }
    // Keep the prior page vector and its committed length. The getter is
    // non-enumerable so saving a turn never materializes the aggregate.
    runtime = replace_once(
        &runtime,
        "resources:resources.map(r=>(",
        "resources:resources.map(r=>r.pageLimit?pageResource({...r}):(",
    )?;
    runtime = replace_once(
        &runtime,
        "...saved.resources);",
        "...saved.resources);for(const row of resources)if(row.pageLimit)pageRestore(row);",
    )?;
    let scalar = concat!(
        "row.active=null;row.pending=false;row.failed=!success;",
        "row.failure=answer.failure||null;if(success)row.value=answer.value;"
    );
    runtime = replace_once(
        &runtime,
        scalar,
        &format!("if(row.pageLimit)pageAnswer(row,entry,answer);else{{{scalar}}}"),
    )?;
    if app {
        let launch = "for(const entry of wanted)if(!entry.capability){";
        let send = "if(entry.request.pageArgs)continue;";
        runtime = replace_once(&runtime, launch, &format!("{launch}{send}"))?;
    }
    runtime.push_str(&page_helpers(app));
    Ok(runtime)
}

#[cfg(test)]
#[path = "sources_pages_tests.rs"]
mod tests;
