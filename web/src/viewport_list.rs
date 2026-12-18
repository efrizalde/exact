//! Platform turns retain list regions as DOM ranges; no element wraps their rows.
use crate::{expr::Scope, plan::Plan};
use exact_plan::RegionKind;
type Checked<T> = Result<T, String>;
pub(crate) fn enabled(plan: &Plan) -> bool {
    crate::resource::sources::platforms(plan)
        && plan
            .regions
            .iter()
            .enumerate()
            .any(|(id, _)| retained_region(plan, id))
}
fn retained_region(plan: &Plan, id: usize) -> bool {
    plan.regions[id].kind == RegionKind::Each
        && !crate::list_window::contains_region(plan, id)
        && !crate::resource::range_rows::viewport_text(plan, id)
}
pub(crate) fn retained(plan: &Plan, id: usize) -> bool {
    crate::resource::sources::platforms(plan) && retained_region(plan, id)
}
// These rows retain the element and its dispatch function. The patch
// can update the current action without reinstalling that function.
pub(crate) fn retain_events(plan: &Plan) -> bool {
    plan.facts.visit_resource_inputs.get() || !plan.facts.compared_rows.borrow().is_empty()
}

pub(crate) const TOP: &str = "row.group?row.top:row.attrs['data-route-top']===true";

pub(crate) fn region(
    plan: &Plan,
    id: usize,
    scope: &Scope,
    value: String,
    census: &mut crate::census::Census,
) -> Checked<String> {
    if !retained(plan, id) {
        return Ok(value);
    }
    let r = &plan.regions[id];
    let mut codes = vec![r.subject, r.key];
    let mut navigation = false;
    for arm in r.arms.iter() {
        let (child, pane) = crate::bindings::codes(plan, None, Some(arm));
        codes.extend(child);
        navigation |= pane;
    }
    // A tab stack can change the pane even when the captured visit stays equal.
    let deps = crate::bindings::subtree_inputs(plan, codes, scope, navigation)?;
    let inputs = crate::shapes::inputs(plan, scope, deps);
    let rows = value
        .strip_prefix("...")
        .ok_or("viewport list needs its declared spread")?;
    let inert = if plan.facts.development {
        "($work.patchRows++,row.inert===true)"
    } else {
        "row.inert===true"
    };
    let top = if crate::routes::split::active(plan, census) {
        format!(",top:children.some(row=>{TOP})")
    } else {
        String::new()
    };
    let (children, metadata) = if plan.facts.compared_rows.borrow().contains_key(&id) {
        (
            format!("compared={rows},children=compared.children"),
            ",compared",
        )
    } else if plan.facts.display_rows.borrow().contains(&id) {
        (format!("children={rows}"), ",display:true")
    } else {
        (format!("children={rows}"), "")
    };
    let compute = format!("const {children};return {{group:true,key:'viewport-list:{id}'+k,inert:children.every(row=>{inert}){top}{metadata},children}};");
    if scope.flat {
        let name = census.view_functions.compute(plan, scope, &compute);
        Ok(format!("viewportList({id},k,{inputs},{name})"))
    } else {
        Ok(format!("viewportList({id},k,{inputs},()=>{{{compute}}})"))
    }
}
pub(crate) const STABLE_CURSOR: &str = "let cursor=parent.firstElementChild,focus;";
// A full patch installs the new slot map before removing anything
// from the old one. The ordered path keeps its map and skips removal.
const DOM_HOOKS:&[(&str,&str)]=&[
        ("const old=new Map();for(const n of parent.children)old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);", "const old=viewportOld(parent),next=new Map();parent._slots=next;"),
        ("let cursor=parent.firstElementChild;", "let cursor=viewportCursor(parent,parent.firstChild);"),
        ("for(const row of rows){", "for(const row of rows){if(row.group){let unit=old.get(row.key);const fresh=!unit;old.delete(row.key);if(!unit)unit=viewportRange(parent,row,old,cursor);next.set(row.key,unit);patch(unit,row.children);if(!fresh&&unit.start!==cursor)viewportMove(parent,unit,cursor);cursor=viewportCursor(parent,unit.end.nextSibling);continue;}"),
        ("let node=old.get(row.key);", "let node=old.get(row.key);if(node)next.set(row.key,node);"),
        ("node.dataset.k=row.key;}", "node.dataset.k=row.key;}next.set(row.key,node);"),
    ];
pub(crate) fn dom(plan: &Plan, mut source: String, retire: &str) -> Checked<String> {
    if !enabled(plan) {
        return Ok(source);
    }
    let hook = crate::active::events::replace_once;
    for &(from, to) in DOM_HOOKS {
        source = hook(&source, from, to)?;
    }
    let anchor = "cursor=cursor.nextElementSibling";
    if source.matches(anchor).count() != 2 {
        return Err("viewport list needs both DOM cursor advances".into());
    }
    source = source.replace(anchor, "cursor=viewportCursor(parent,cursor.nextSibling)");
    let mut runtime = if plan.facts.flat_view.get() {
        hook(RUNTIME, "inputs.length===old.inputs.length&&inputs.every((value,i)=>cacheEqual(value,old.inputs[i]))", "shapeSameInputs(inputs,old.inputs)")?
    } else {
        RUNTIME.to_owned()
    };
    if !plan.facts.compared_rows.borrow().is_empty() {
        use crate::resource::range_rows::{ATTRIBUTE_KEYS, PRESS, WRITE_KEY};
        for (from, to) in [
            (
                ATTRIBUTE_KEYS.0,
                crate::resource::range_rows::OWN_ATTRIBUTES,
            ),
            WRITE_KEY,
            (
                "if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);",
                "if((fresh&&!row.control)||node.getAttribute(name)!==String(value))node.setAttribute(name,value);",
            ),
            (
                "patch(unit,row.children);",
                "viewportGroup(unit,row);",
            ),
        ] {
            source = hook(&source, from, to)?;
        }
        // A different event door can carry control, lifecycle or component work.
        let mut compared = compared_rows(plan.facts.filtered_rows.get())?;
        if source.contains(&format!("if(!node._door){{{PRESS}}}")) {
            source = hook(
                &source,
                "function patch(parent,rows){",
                "function patch(parent,rows,batch){",
            )?;
            source = hook(
                &source,
                "let node=old.get(row.key);",
                concat!(
                    "let node=old.get(row.key);",
                    "if(batch)position++;",
                    "if(!node&&batch?.tree){",
                    "const copy=batch.tree.cloneNode(true);",
                    "if(viewportFill(copy,row,batch.row,rows[position],batch)){",
                    "if(batch.refresh){batch.tree=copy.cloneNode(true);batch.row=row;batch.refresh=false;}",
                    "next.set(row.key,copy);parent.insertBefore(copy,cursor);continue;}}"
                ),
            )?;
            source = hook(
                &source,
                "node._row=row;",
                "if(fresh&&batch&&!batch.tree){batch.tree=node.cloneNode(true);batch.row=row;}node._row=row;",
            )?;
            let fresh = if plan.facts.display_rows.borrow().is_empty() {
                ""
            } else {
                "row.display&&!unit._rows&&row.children.length>1||"
            };
            compared = hook(
                &compared,
                "patch(unit,row.children);",
                &format!(
                    "const batch={fresh}row.compared&&unit._rows&&row.children.length>unit._rows.length+1?{{}}:null;\
                     if(row.compared&&viewportEdges(unit,row.children,batch))return;\
                     patch(unit,row.children,null,batch);"
                ),
            )?;
            runtime.extend(EDGES.lines().map(str::trim_start));
            let fill = hook(FILL, "/*press*/", PRESS)?;
            runtime.extend(fill.lines().map(str::trim_start));
        }
        runtime.extend(compared.lines().map(str::trim_start));
    }
    let remove = if retire.is_empty() {
        "node=>node.remove()"
    } else {
        runtime.push_str(&format!(
            "function viewportRetire(node){{if(node.nodeType===1){{{retire}}}}}"
        ));
        "node=>{viewportRetire(node);node.remove();}"
    };
    runtime = hook(&runtime, "/*viewport.remove*/", remove)?;
    for (from, to) in [
        ("/*viewport.foreign*/", "$work.domScans++;"),
        ("/*viewport.scan*/", "$work.domScans++;"),
        ("/*viewport.range*/", "$work.domScans++;"),
        ("/*viewport.transfer*/", "$work.domScans++;"),
        ("/*viewport.flatten*/", "$work.patchRows+=rows.length;"),
    ] {
        runtime = hook(&runtime, from, if plan.facts.development { to } else { "" })?;
    }
    source.push_str(&runtime);
    if crate::list_window::containment(plan) {
        source.push_str(&hook(
            STYLE_RUNTIME,
            "/*viewport.style*/",
            if plan.facts.development {
                "$work.patchRows+=rows.length;"
            } else {
                ""
            },
        )?);
    }
    Ok(source)
}
const TURN_HOOKS: &[(&str, &str)] = &[
    (
        "const saved=snapshot();",
        "const saved=snapshot();viewportBegin();",
    ),
    (
        "function cacheRefuse(){",
        "function cacheRefuse(){viewportRollback();",
    ),
];
const TURN_END: (&str, &str) = (
    "turn.error=error;}return verdict;}",
    "turn.error=error;}viewportEnd();return verdict;}",
);
pub(crate) fn finish(plan: &Plan, mut source: String) -> Checked<String> {
    if !enabled(plan) {
        return Ok(source);
    }
    let hook = crate::active::events::replace_once;
    for &(from, to) in TURN_HOOKS {
        source = hook(&source, from, to)?;
    }
    if !plan.facts.drawings.enabled() {
        source = hook(&source, TURN_END.0, TURN_END.1)?;
    }
    Ok(source)
}
pub(crate) fn preserve(plan: &Plan, source: String, retire: &str, window: bool) -> Checked<String> {
    let platforms = crate::resource::sources::platforms(plan);
    if !platforms && !window {
        return Ok(source);
    }
    let anchor = if enabled(plan) {
        "let cursor=viewportCursor(parent,parent.firstChild);"
    } else if source.contains(STABLE_CURSOR) {
        // The patcher that leaves a focused row in place declares its focus
        // beside the cursor.
        STABLE_CURSOR
    } else {
        "let cursor=parent.firstElementChild;"
    };
    let wanted = if enabled(plan) {
        concat!(
            "const wanted=new Set();",
            "for(const item of rows){",
            "wanted.add(item.key);",
            "if(item.group&&!old.has(item.key))",
            "for(const child of viewportFlatten(item.children))wanted.add(child.key);",
            "}"
        )
    } else {
        "const wanted=new Set(rows.map(row=>row.key));"
    };
    let count = if plan.facts.development && platforms {
        "$work.patchRows+=rows.length;$work.domScans+=old.size;"
    } else {
        ""
    };
    let reuse = platforms && !plan.facts.compared_rows.borrow().is_empty();
    let (open, close) = if reuse {
        ("if(!ordered&&old.size){", "}")
    } else if platforms {
        ("", "")
    } else {
        ("if(parent._windowRail){", "}")
    };
    let source = crate::active::events::replace_once(
        &source,
        anchor,
        &format!(
            "{open}{count}{wanted}for(const [key,node]of old)if(!wanted.has(key)){{{retire}node.remove();old.delete(key);}}{close}{anchor}"
        ),
    )?;
    if reuse {
        ordered(source)
    } else {
        Ok(source)
    }
}

// The accepted slot map already names each element and group. Reuse it
// only when every child key stays in place. Both paths share one writer
// for text, controls, events and attributes.
const ORDERED_HOOKS: &[(&str, &str)] = &[
    (
        "function patch(parent,rows",
        "function patch(parent,rows,changes",
    ),
    (
        "parent._rows=rows;const old=viewportOld(parent),next=new Map();parent._slots=next;",
        concat!(
            "const before=parent._rows,ordered=changes||viewportOrdered(parent,before,rows);",
            "parent._rows=rows;let position=0;",
            "const old=ordered?parent._slots:viewportOld(parent),next=ordered?old:new Map();",
            "parent._slots=next;"
        ),
    ),
    (
        "let cursor=viewportCursor(parent,parent.firstChild);",
        "let cursor=ordered?null:viewportCursor(parent,parent.firstChild);",
    ),
    (
        "for(const row of rows){if(row.group){",
        concat!(
            "for(const row of changes||rows){if(ordered&&!changes&&before[position++]===row)continue;",
            "if(row.group){if(ordered){viewportGroup(old.get(row.key),row);continue;}"
        ),
    ),
    (
        "if(node)next.set(row.key,node);const fresh=!node;old.delete(row.key);",
        "const fresh=!node;if(!ordered&&node){old.delete(row.key);next.set(row.key,node);}",
    ),
    ("}next.set(row.key,node);", "next.set(row.key,node);}"),
    (
        "for(const node of old.values())",
        "if(!ordered)for(const node of old.values())",
    ),
];
fn ordered(mut source: String) -> Checked<String> {
    for &(from, to) in ORDERED_HOOKS {
        source = crate::active::events::replace_once(&source, from, to)?;
    }
    if source.matches(PLACE).count() != 2 {
        return Err("ordered viewport rows need both placement hooks".into());
    }
    Ok(source.replace(PLACE, &format!("if(ordered)continue;{PLACE}")))
}
const PLACE: &str = "if(node!==cursor)parent.insertBefore(node,cursor);";

pub(crate) fn adopt_rows(plan: &Plan, development: bool, startup: bool) -> &'static str {
    if startup {
        if development {
            "const children=parent===r?Array.from(parent.children).filter(n=>n.dataset.k!==undefined):parent.children;if(children.length!==rows.length){hostAdoptionAgrees=false;return;}rows.forEach((row,i)=>{const node=children[i];"
        } else {
            "const children=parent===r?Array.from(parent.children).filter(n=>n.dataset.k!==undefined):parent.children;if(children.length!==rows.length)return;rows.forEach((row,i)=>{const node=children[i];"
        }
    } else if enabled(plan) && development {
        "rows=viewportFlatten(rows);if(parent.children.length!==rows.length)hostAdoptionAgrees=false;let cursor=parent.firstElementChild;rows.forEach(row=>{while(cursor&&(!cursor.dataset.k||cursor.localName!==row.tag))cursor=cursor.nextElementSibling;const node=cursor;if(!node){hostAdoptionAgrees=false;return;}cursor=node.nextElementSibling;"
    } else if enabled(plan) {
        "rows=viewportFlatten(rows);let cursor=parent.firstElementChild;rows.forEach(row=>{while(cursor&&(!cursor.dataset.k||cursor.localName!==row.tag))cursor=cursor.nextElementSibling;const node=cursor;if(!node)return;cursor=node.nextElementSibling;"
    } else if development {
        "let children=parent.children;if(parent===r&&globalThis.exactSessionCold&&children.length!==rows.length)children=Array.from(children).filter(node=>!['script','style','template'].includes(node.localName));if(children.length!==rows.length){hostAdoptionAgrees=false;return;}rows.forEach((row,i)=>{const node=children[i];"
    } else if plan.facts.tx_split {
        "let children=parent.children;if(parent===r&&children.length!==rows.length)children=Array.from(children).filter(n=>n.localName!=='script');if(children.length!==rows.length)return;rows.forEach((row,i)=>{const node=children[i];"
    } else {
        "if(parent.children.length!==rows.length)return;rows.forEach((row,i)=>{const node=parent.children[i];"
    }
}

// For a change at the ends, give the ordinary patcher just the departing
// and arriving rows. Descriptor identity proves the overlap needs no writes.
// A returning key must still go through full placement to keep its node.
const EDGES: &str = r#"
function viewportEdges(unit,rows,batch){
  const before=unit._rows,slots=unit._slots;
  if(!before?.length||!rows.length||before===rows)return false;
  let skip=0,lead=0;
  if(before[0]===rows[0]){
    if(before.length===rows.length)return false;
  }else{
    skip=before.indexOf(rows[0]);
    if(skip<0){
      skip=0;
      lead=rows.indexOf(before[0]);
      if(lead<0)return false;
    }
  }
  const count=Math.min(before.length-skip,rows.length-lead);
  if(skip&&skip+count<before.length||lead&&lead+count<rows.length)return false;
  for(let i=0;i<count;i++)if(before[i+skip]!==rows[i+lead])return false;
  const added=lead?rows.slice(0,lead):rows.slice(count);
  if(added.some(row=>slots.has(row.key)))return false;
  const removed=skip?before.slice(0,skip):before.slice(count);
  const leaving=new Map();
  for(const row of removed)leaving.set(row.key,slots.get(row.key));
  const end=lead?slots.get(before[0].key):unit.end;
  const edge={_slots:leaving,firstChild:null,insertBefore(node){unit.insertBefore(node,end);}};
  patch(edge,added,null,batch);
  for(const row of removed)slots.delete(row.key);
  for(const row of added)slots.set(row.key,edge._slots.get(row.key));
  unit._rows=rows;
  return true;
}
"#;

// A repeated style can start a new run within the batch. Copy the new
// template before insertion. A unique style needs no new template.
const FILL: &str = r#"
function viewportFill(node,row,base,next,batch){
  if(row.tag!==base.tag||row.control||row.events||row.event||row.group)return false;
  node.setAttribute('data-k',row.key);
  const attrs=row.attrs,prior=base.attrs;
  for(const name in prior){
    if(!Object.hasOwn(attrs,name)&&Object.hasOwn(prior,name))node.removeAttribute(name);
  }
  for(const name in attrs){
    if(!Object.hasOwn(attrs,name))continue;
    if(Object.hasOwn(prior,name)&&attrs[name]===prior[name])continue;
    node.setAttribute(name,attrs[name]);
    if(name==='style'&&next?.attrs?.style===attrs.style)batch.refresh=true;
  }
  if(row.text!==undefined){
    if(base.text===undefined)return false;
    node._text=node.firstChild;
    if(row.text!==base.text){
      if(node._text)node._text.data=String(row.text);
      else{
        node.textContent=String(row.text);
        node._text=node.firstChild;
      }
    }
  }else{
    if(base.text!==undefined||row.children.length!==base.children.length)return false;
    let child=node.firstElementChild;
    for(let i=0;i<row.children.length;i++){
      if(!child||!viewportFill(child,row.children[i],base.children[i],next?.children?.[i],batch))return false;
      child=child.nextElementSibling;
    }
    node._rows=row.children;
  }
  node._row=row;
  node._press=row.press;
  if(row.inert!==undefined)node.inert=!!row.inert||attrs.inert==='';
  if(row.press){
    /*press*/
    node.onclick=node._door;
  }
  return true;
}
"#;

// A lookup by array identity cannot outlive the source. Keep one
// complete description index, without its predecessor or changes.
const FILTERED: &str = r#"
function viewportEach(id,selectors,values,key,render,site,source){
  const current=viewportRegions.get('viewport-list:'+id+'|'+site[0])?.value.compared;
  const full=current?.hidden?.get(source);
  const prior=full&&source===values?full:current;
  const next=viewportRows(prior,selectors,values,key,render,site,full);
  if(source&&source!==values){
    if(full)next.hidden=current.hidden;
    else if(current?.values===source){
      const {selectors,keys,positions,children}=current;
      next.hidden=new WeakMap([[source,{values:source,selectors,keys,positions,children}]]);
    }
  }
  return next;
}
function viewportRows(prior,selectors,values,key,render,site,full){
  const visible=prior;
"#;
const ORDINARY: &str = r#"
function viewportEach(id,selectors,values,key,render,site){
  const prior=viewportRegions.get('viewport-list:'+id+'|'+site[0])?.value.compared;
"#;
fn compared_rows(filtered: bool) -> Checked<String> {
    let (head, lookup) = if filtered {
        (
            FILTERED,
            concat!(
                "let prior=visible,index=viewportIndex(prior,part,ordinal);",
                "if(index===undefined&&full){prior=full;index=viewportIndex(full,part,ordinal);}"
            ),
        )
    } else {
        (ORDINARY, "const index=viewportIndex(prior,part,ordinal);")
    };
    crate::active::events::replace_once(&[head, COMPARED].concat(), "/*viewport.lookup*/", lookup)
}

// The list owns its index, so rollback and retirement cover it too.
// A matching key, duplicate ordinal and item let the row keep its description
// while the results of all comparisons agree. Each row has a single element.
// A single occurrence needs only its index. Allocate an array on the
// second occurrence. Numeric items use the number directly for lookup.
// Other items use their JSON spelling, distinct from every numeric key.
// With the same items, only occurrences of the old and new numeric
// selectors can change. Apply the subset only to its exact predecessor.
const COMPARED: &str = r#"
  if(prior&&prior.values===values){
    const {keys,positions,children:before}=prior;
    const indices=new Set();
    for(let j=0;j<selectors.length;j++){
      if(selectors[j]===prior.selectors[j])continue;
      for(const value of [prior.selectors[j],selectors[j]]){
        const found=positions.get(value);
        if(typeof found==='number')indices.add(found);
        else if(found)for(const i of found)indices.add(i);
      }
    }
    if(!indices.size)return {selectors,values,keys,positions,children:before};
    const children=before.slice(),changes=[];
    for(const i of [...indices].sort((a,b)=>a-b)){
      children[i]=render(values[i],keys[i],site)[0];
      changes.push(children[i]);
    }
    return {selectors,values,keys,positions,children,before,changes};
  }
  const keys=[],positions=new Map();
  const children=values.map((v,i)=>{
    const part=Number.isFinite(v)?v:JSON.stringify(key(v,site));
    const found=positions.get(part);
    let ordinal=0;
    if(found===undefined)positions.set(part,i);
    else if(typeof found==='number'){
      positions.set(part,[found,i]);
      ordinal=1;
    }else ordinal=found.push(i)-1;
    /*viewport.lookup*/
    keys.push(index===undefined?part+':'+ordinal:prior.keys[index]);
    if(index!==undefined&&Object.is(v,prior.values[index])){
      let same=true;
      for(let j=0;j<selectors.length;j++){
        if((v===selectors[j])!==(v===prior.selectors[j])){same=false;break;}
      }
      if(same)return prior.children[index];
    }
    return render(v,keys[i],site)[0];
  });
  return {selectors,values,keys,positions,children};
}
function viewportIndex(list,part,ordinal){
  const found=list?.positions.get(part);
  if(typeof found==='number')return ordinal===0?found:undefined;
  return found?.[ordinal];
}
function viewportGroup(unit,row){
  const compared=row.compared;
  if(compared?.changes&&unit._rows===compared.before&&unit._slots){
    patch(unit,row.children,compared.changes);
    return;
  }
  patch(unit,row.children);
}
function viewportOrdered(parent,before,rows){
  return parent._slots&&before&&before.length===rows.length&&
    rows.every((row,i)=>row.key===before[i].key);
}
"#;
const RUNTIME: &str = r#"
const viewportRegions=new Map(),viewportJournals=[];
function viewportBegin(){viewportJournals.push(new Map());}
function viewportRemember(identity){const journal=viewportJournals.at(-1);if(journal&&!journal.has(identity))journal.set(identity,viewportRegions.get(identity));}
function viewportRollback(){const journal=viewportJournals.at(-1);if(!journal)return;for(const [identity,entry]of journal)if(entry)viewportRegions.set(identity,entry);else viewportRegions.delete(identity);journal.clear();}
function viewportEnd(){const journal=viewportJournals.pop(),parent=viewportJournals.at(-1);if(parent)for(const [identity,entry]of journal)if(!parent.has(identity))parent.set(identity,entry);}
function viewportForget(identity){viewportRemember(identity);viewportRegions.delete(identity);}
function viewportList(id,key,inputs,compute){const identity='viewport-list:'+id+'|'+key,old=viewportRegions.get(identity);if(old&&inputs.length===old.inputs.length&&inputs.every((value,i)=>cacheEqual(value,old.inputs[i])))bindingCache.set(identity,old);const value=kept('viewport-list:'+id,key,inputs,compute),entry=bindingCache.get(identity);if(entry!==old){viewportRemember(identity);viewportRegions.set(identity,entry);}return value;}

function viewportFlatten(rows){/*viewport.flatten*/return rows.flatMap(row=>row.group?viewportFlatten(row.children):[row]);}
function viewportCursor(parent,node){while(node&&node!==parent.end&&!node._viewportEdge&&!node.dataset?.k){/*viewport.foreign*/node=node.nextSibling;}return node===parent.end?null:node;}
function viewportOld(parent){if(parent._slots)return parent._slots;const old=new Map();for(const node of parent.children){/*viewport.scan*/if(!node.dataset.k)continue;old.set(old.has(node.dataset.k)?Symbol():node.dataset.k,node);}return old;}
function viewportMove(parent,unit,cursor){viewportNodes(unit,node=>parent.insertBefore(node,cursor));}
function viewportNodes(unit,visit){let node=unit.start;while(node){const next=node===unit.end?null:node.nextSibling;/*viewport.range*/visit(node);node=next;}}
function viewportRange(parent,row,old,cursor){const start=document.createComment(''),end=document.createComment(''),physical=parent.physical||parent;start._viewportEdge=end._viewportEdge=true;const slots=new Map();if(old.size)for(const child of viewportFlatten(row.children)){/*viewport.transfer*/const node=old.get(child.key);if(node){slots.set(child.key,node);old.delete(child.key);}}const first=slots.values().next().value,last=Array.from(slots.values()).at(-1);parent.insertBefore(start,first||cursor);parent.insertBefore(end,last?last.nextSibling:cursor);return {start,end,physical,_slots:slots,get firstChild(){const node=start.nextSibling;return node===end?null:node;},insertBefore(node,before){physical.insertBefore(node,before||end);},remove(){viewportNodes(this,/*viewport.remove*/);}};}
"#;
const STYLE_RUNTIME: &str = r#"
const viewportStyles=new WeakMap();
function viewportStyleRows(rows,style){/*viewport.style*/return rows.map(row=>{if(!row.group)return {...row,attrs:{...row.attrs,style:(row.attrs.style||'')+style}};const old=viewportStyles.get(row);if(old?.style===style)return old.value;const value={...row,children:viewportStyleRows(row.children,style)};viewportStyles.set(row,{style,value});return value;});}
"#;
#[cfg(test)]
mod tests {
    use super::*;
    fn contained_plan() -> exact_plan::Plan {
        let source = crate::events::replace_once(
            include_str!("../tests/fixtures/viewport/paged.contract"),
            "text item height=40",
            "text item height=40 min-height=0",
        )
        .unwrap();
        contract::compile(&source).unwrap()
    }
    #[test]
    fn seeded_list_hooks_refuse_missing_or_duplicate_anchors() {
        let compiled = contained_plan();
        let plan = Plan::new(&compiled);
        let runtime = crate::control_emission::row_runtime();
        let source = crate::bindings::dom(
            &runtime,
            false,
            "",
            false,
            crate::control_emission::ROW_PLACEMENT,
        )
        .unwrap();
        assert!(dom(&plan, source.clone(), "").is_ok());
        for &(anchor, _) in DOM_HOOKS {
            for value in [String::new(), anchor.repeat(2)] {
                assert!(dom(&plan, source.replace(anchor, &value), "").is_err());
            }
        }
        let generated = dom(&plan, source.clone(), "").unwrap();
        assert!(ordered(generated.clone()).is_ok());
        for anchor in ORDERED_HOOKS.iter().map(|h| h.0).chain([PLACE]) {
            for replacement in [String::new(), anchor.repeat(2)] {
                assert!(
                    ordered(generated.replace(anchor, &replacement)).is_err(),
                    "{anchor}"
                );
            }
        }
        assert!(preserve(&plan, generated.clone(), "", false).is_ok());
        for value in [
            String::new(),
            "let cursor=viewportCursor(parent,parent.firstChild);".repeat(2),
        ] {
            assert!(preserve(
                &plan,
                generated.replace(
                    "let cursor=viewportCursor(parent,parent.firstChild);",
                    &value
                ),
                "",
                false,
            )
            .is_err());
        }
        let source = include_str!("mutation.js");
        let hooks = &[("adopt-rows", adopt_rows(&plan, false, false))];
        let marker = "/*control.adopt-rows*/";
        assert!(crate::control_emission::parts(source, hooks).is_ok());
        for replacement in [String::new(), marker.repeat(2)] {
            assert!(
                crate::control_emission::parts(&source.replace(marker, &replacement), hooks)
                    .is_err()
            );
        }
    }
    #[test]
    fn viewport_copies_only_own_attributes() {
        let check = r#"
const writes=[],removed=[];
const node={firstChild:{},setAttribute:(k,v)=>writes.push([k,v]),removeAttribute:k=>removed.push(k)};
const prior=Object.assign(Object.create({absent:'skip',fresh:'new'}),{old:'remove',kept:'same',changed:'from'});
const attrs=Object.assign(Object.create({ghost:'skip'}),{kept:'same',changed:'to',fresh:'new'});
const row={tag:'div',key:'now',attrs,text:''};
if(!viewportFill(node,row,{...row,attrs:prior},null,{}))throw Error('missed copy');
if(removed.join()!=='old')throw Error('wrong removals');
if(JSON.stringify(writes)!=='[["data-k","now"],["changed","to"],["fresh","new"]]')throw Error('wrong writes');
"#;
        for (error, fill) in [
            ("", FILL.to_owned()),
            (
                "wrong removals",
                FILL.replace("&&Object.hasOwn(prior,name)", ""),
            ),
            (
                "wrong writes",
                FILL.replace("if(!Object.hasOwn(attrs,name))continue;", ""),
            ),
            (
                "wrong writes",
                FILL.replace("Object.hasOwn(prior,name)&&", ""),
            ),
        ] {
            let output = std::process::Command::new("bun")
                .args(["-e", &format!("{fill}{check}")])
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(
                output.status.success(),
                error.is_empty(),
                "{error}: {stderr}"
            );
            assert!(stderr.contains(error), "{error}: {stderr}");
        }
    }
    #[test]
    fn viewport_retains_keys_without_staging_row_arrays() {
        let compiled = contained_plan();
        let cursor = "let cursor=viewportCursor(parent,parent.firstChild);";
        let prune = preserve(&Plan::new(&compiled), cursor.to_owned(), "", false).unwrap();
        let fixture = r#"
const parent={firstChild:null},removed=[];
const old=new Map(['kept','existing','nested','gone'].map(key=>[key,{remove(){removed.push(key)}}]));
const rows=[
  {key:'kept'},
  {key:'existing',group:true,get children(){throw Error('rescanned an existing group')}},
  {key:'fresh',group:true,children:[{key:'inside',group:true,children:[{key:'nested'}]}]},
];
class Set extends globalThis.Set {
  constructor(input){
    if(Array.isArray(input))throw Error('temporary key array');
    super(input);
  }
}
"#;
        for (error, code) in [
            ("", prune.clone()),
            (
                "temporary key array",
                prune.replace("new Set()", "new Set(rows.map(r=>r.key))"),
            ),
            (
                "wrong survivors",
                prune.replace("viewportFlatten(item.children)", "[]"),
            ),
        ] {
            let check = "if(removed.join()!=='gone'||old.size!==3)throw Error('wrong survivors');";
            let script = format!("{RUNTIME}{fixture}{code}{check}");
            let output = std::process::Command::new("bun")
                .args(["-e", &script])
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(
                output.status.success(),
                error.is_empty(),
                "{error}: {stderr}"
            );
            assert!(stderr.contains(error), "{error}: {stderr}");
        }
    }
    #[test]
    fn retained_list_journals_restore_reused_versions_and_nested_publications() {
        for seed in ["", "rollback", "nested"] {
            let runtime = match seed {
                "rollback" => RUNTIME.replace(
                    "for(const [identity,entry]of journal)if(entry)",
                    "for(const [identity,entry]of [])if(entry)",
                ),
                "nested" => RUNTIME.replace(
                    "if(parent)for(const [identity,entry]of journal)",
                    "if(false)for(const [identity,entry]of journal)",
                ),
                _ => RUNTIME.into(),
            };
            let check = r#"
const assert=Object.assign(value=>{if(!value)throw Error('cache assertion');},{equal:(actual,expected)=>{if(!Object.is(actual,expected))throw Error('cache assertion '+actual+' != '+expected);}});let version=0,value=0,calls=0;
const read=id=>viewportList(id,'k',[version],()=>({value,calls:++calls}));read(0);read(1);
viewportBegin();version=1;value=1;read(0);viewportBegin();read(1);viewportEnd();
viewportRollback();cacheRefuse();version=0;value=0;viewportEnd();
const before=calls;assert.equal(read(0).value,0);assert.equal(read(1).value,0);assert.equal(calls,before);
viewportBegin();version=1;value=2;read(0);viewportRollback();cacheRefuse();viewportEnd();
version=0;value=0;viewportBegin();version=1;value=3;assert.equal(read(0).value,3);viewportEnd();
viewportBegin();viewportForget('viewport-list:0|k');viewportRollback();viewportEnd();assert(viewportRegions.has('viewport-list:0|k'));
viewportForget('viewport-list:0|k');viewportForget('viewport-list:1|k');assert.equal(viewportRegions.size,0);
"#;
            let script = format!(
                "{}{}{}{}",
                crate::bindings::EQUALITY,
                crate::bindings::RUNTIME,
                runtime,
                check
            );
            let output = std::process::Command::new("bun")
                .args(["-e", &script])
                .output()
                .unwrap();
            assert_eq!(
                output.status.success(),
                seed.is_empty(),
                "{seed}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
    #[test]
    fn compared_rows_follow_occurrences_and_discard_a_refused_index() {
        let check = r#"
const read=(items,selected)=>viewportList(7,'',[items,selected],()=>({
  compared:viewportEach(7,[selected],items,x=>x,(x,key)=>[{key,on:x===selected}],[''])
})).compared;
const items=[2,1,2],first=read(items,9);
viewportBegin();
const moved=read([2,2,1],9);
if(moved.children[1]!==first.children[2])throw Error('occurrence');
viewportRollback();
cacheRefuse();
viewportEnd();
const restored=read(items,1);
if(restored.keys!==first.keys||restored.children[2]!==first.children[2])throw Error('rollback');
if(!restored.children[1].on)throw Error('selector');
if(first.children[1].on)throw Error('snapshot');
viewportForget('viewport-list:7|');
cacheRefuse();
if(read(items,1).keys===first.keys)throw Error('retirement');
const values=[-0,2,2,3,1];
const pair=(a,b)=>viewportList(8,'',[values,a,b],()=>({
  compared:viewportEach(8,[a,b],values,x=>x,(x,key)=>[{key,on:x===a,open:x===b}],[''])
})).compared;
const before=pair(2,0),after=pair(3,2);
if(after.changes.map(r=>r.key).join()!=='0:0,2:0,2:1,3:0')throw Error('subset');
if(!after.children[2].open||after.children[2].on||!after.children[3].on)throw Error('multiple');
if(before.children[0].open!==true||after.children[0].open)throw Error('snapshot');
if(after.children[4]!==before.children[4])throw Error('untouched');
const group={compared:after,children:after.children};
function patch(parent,rows,changes){
  if(rows!==after.children||changes!==parent.expected)throw Error('predecessor');
}
viewportGroup({_rows:before.children,_slots:new Map(),expected:after.changes},group);
viewportGroup({_rows:before.children.slice(),_slots:new Map()},group);
viewportGroup({_rows:before.children},group);
const describe=(x,key)=>[{key,x}];
const list=items=>viewportEach(9,[1],items,x=>x,describe,['']);
for(const n of [8,128]){
  viewportRegions.clear();
  const items=Array.from({length:n},(_,i)=>i);
  const saved=list(items);
  viewportRegions.set('viewport-list:9|',{value:{compared:saved}});
  const set=Map.prototype.set;
  let writes=0;
  let shifted;
  try{
    Map.prototype.set=function(k,v){writes++;return set.call(this,k,v);};
    shifted=list(items.map(i=>i-1));
  }finally{
    Map.prototype.set=set;
  }
  if(writes!==n)throw Error('index writes '+writes);
  if(shifted.keys[0]!=='-1:0'||shifted.keys[n-1]!==saved.keys[n-2])throw Error('shift');
  if(shifted.children[1]!==saved.children[0])throw Error('reuse');
  const repeated=list([0,0]);
  if(repeated.keys[1]!=='0:1'||repeated.children[1]===saved.children[0])throw Error('insert');
}
viewportRegions.clear();
const mixed=list([1,'1',-0,0,1,1,'1']);
if(mixed.keys.join()!=='1:0,"1":0,0:0,0:1,1:1,1:2,"1":1')throw Error('keys');
viewportRegions.set('viewport-list:9|',{value:{compared:mixed}});
const back=list([0,1,1,1,'1']);
if(!Object.is(back.children[0].x,0)||back.children[3]!==mixed.children[5])throw Error('signed');
"#;
        let ordinary = compared_rows(false).unwrap();
        for (expected, src) in [
            ("", ordinary.clone()),
            ("", compared_rows(true).unwrap()),
            (
                "occurrence",
                ordinary.replace(
                    "index=viewportIndex(prior,part,ordinal)",
                    "index=prior?i:undefined",
                ),
            ),
            (
                "rollback",
                ordinary.replace("prior&&prior.values===values", "false"),
            ),
            (
                "selector",
                ordinary.replace("[prior.selectors[j],selectors[j]]", "[prior.selectors[j]]"),
            ),
            (
                "subset",
                ordinary.replace(
                    "for(const i of found)indices.add(i)",
                    "indices.add(found[0])",
                ),
            ),
            ("subset", ordinary.replace(".sort((a,b)=>a-b)", "")),
            (
                "index writes",
                ordinary.replace("let ordinal=0;", "positions.set(part,i);let ordinal=0;"),
            ),
            ("keys", ordinary.replace("found.push(i)-1", "found.push(i)")),
            (
                "insert",
                ordinary.replace("ordinal===0?found:undefined", "found"),
            ),
            (
                "signed",
                ordinary.replace(
                    "Object.is(v,prior.values[index])",
                    "v===prior.values[index]",
                ),
            ),
            ("snapshot", ordinary.replace("before.slice()", "before")),
            (
                "predecessor",
                ordinary.replace("unit._rows===compared.before&&", ""),
            ),
            ("predecessor", ordinary.replace("&&unit._slots", "")),
        ] {
            let script = format!(
                "{}{}{RUNTIME}{src}{check}",
                crate::bindings::EQUALITY,
                crate::bindings::RUNTIME,
            );
            let output = std::process::Command::new("bun")
                .args(["-e", &script])
                .output()
                .unwrap();
            let error = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.success(), expected.is_empty(), "{error}");
            assert!(error.contains(expected), "{error}");
        }
    }
    #[test]
    fn filtered_indexes_follow_the_source_and_release_the_predecessor() {
        let check = r#"
const all=[2,1,2,3],other=all.slice(),identity='viewport-list:5|';
function see(items,selected,source=all){
  const compared=viewportEach(5,[selected],items,x=>x,(x,key)=>[{key,on:x===selected}],[''],source);
  viewportRemember(identity);
  viewportRegions.set(identity,{value:{compared}});
  return compared;
}
see(all,1);
const start=see(all,2);
const narrow=see([3],2);
if(!(narrow.hidden instanceof WeakMap))throw Error('weak');
const saved=narrow.hidden.get(all);
if(saved.before||saved.changes||saved.hidden)throw Error('history');
viewportBegin();
const different=see([2,2],2,other);
if(different.hidden||different.children[1]===start.children[2])throw Error('source');
viewportRollback();
viewportEnd();
const wider=see([2,2,3],2);
if(wider.children[1]!==start.children[2])throw Error('duplicate');
const reset=see(all,1);
if(reset.hidden||reset.positions!==start.positions||reset.children[3]!==start.children[3])throw Error('restore');
if(!reset.children[1].on||reset.children[2].on)throw Error('selector');
see([],1);
viewportForget(identity);
if(see(all,1).children[3]===start.children[3])throw Error('retired');
"#;
        let body = compared_rows(true).unwrap();
        assert!(!compared_rows(false).unwrap().contains("hidden"));
        for (error, source) in [
            ("", body.clone()),
            ("weak", body.replace("new WeakMap(", "new Map(")),
            (
                "history",
                body.replace(
                    "values:source,selectors",
                    "...current,values:source,selectors",
                ),
            ),
            (
                "source",
                body.replace("hidden?.get(source)", "hidden?.get(all)"),
            ),
            (
                "duplicate",
                body.replace("if(index===undefined&&full)", "if(false)"),
            ),
            (
                "restore",
                body.replace("source===values?full:current", "false?full:current"),
            ),
        ] {
            let script = format!("{RUNTIME}{source}{check}");
            let output = std::process::Command::new("bun")
                .args(["-e", &script])
                .output()
                .unwrap();
            let message = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.success(), error.is_empty(), "{message}");
            assert!(message.contains(error), "{error}: {message}");
        }
    }

    #[test]
    fn seeded_publication_hooks_require_every_anchor() {
        let compiled = contained_plan();
        let plan = Plan::new(&compiled);
        plan.facts.binding_graph.set(true);
        let anchors = TURN_HOOKS
            .iter()
            .map(|(from, _)| *from)
            .chain([TURN_END.0])
            .collect::<Vec<_>>();
        let source = anchors.join(";");
        assert!(finish(&plan, source.clone()).is_ok());
        for anchor in anchors {
            for replacement in [String::new(), anchor.repeat(2)] {
                assert!(finish(&plan, source.replace(anchor, &replacement)).is_err());
            }
        }
    }
}
