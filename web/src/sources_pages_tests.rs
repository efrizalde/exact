use super::*;

#[test]
fn development_reports_unobserved_page_failures_independently() {
    let mut script = String::new();
    for (read, expected) in [
        ("feed.length.toString()", "head,tail"),
        ("failed(feed) ? \"failed\" : \"\"", "tail"),
        ("failedMore(feed) ? \"failed\" : \"\"", "head"),
        ("failed(feed) || failedMore(feed) ? \"failed\" : \"\"", ""),
    ] {
        let source = format!(
            r#"type Page = {{ token: string? }}
component App:
  resource feed = read(cursor)
    pages cursor: string
    next p => p.token
    limit 2
    as shape Page
  view:
    text {read}
"#
        );
        let compiled = contract::compile(&source).unwrap();
        let plan = Plan::new(&compiled);
        let release = page_helpers(false);
        let runtime = super::super::wire_unhandled_failure_log(&plan, release.clone()).unwrap();
        assert_eq!(runtime == release, expected.is_empty());
        let check = r#"
const messages=[],console={error:text=>messages.push(text.split(' ').at(-1))};
const forced=new Set(),r=pages({pageLimit:2,gate:()=>true,query:()=>[],request:c=>c,next:v=>v[0]});
pageGate(r,0);
pageAnswer(r,r.active,{failure:['shape','head','']});
r.demandRetry=true;
pageGate(r,0);
pageAnswer(r,r.active,{value:['after']});
r.demandMore=true;
pageGate(r,0);
pageAnswer(r,r.active,{failure:['offline','tail','']});
"#;
        script.push_str(&format!(
            "(()=>{{{}{runtime}{check}if(messages.join()!=={expected:?})throw Error(messages.join());}})();",
            crate::derive::equality()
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
fn seeded_page_hooks_need_one_live_transaction_site() {
    let template = crate::mutation::full_transaction();
    let mut keyed = format!("{template}{}", include_str!("sources-keyed.js"));
    for anchor in [
        "const row=resources[index],enabled=f.gate(item)",
        "\n        return index;",
    ] {
        for replacement in [String::new(), anchor.repeat(2)] {
            assert!(
                members(&mut keyed.replace(anchor, &replacement), false).is_err(),
                "{anchor}"
            );
        }
    }
    members(&mut keyed, false).unwrap();
    let wired = wire(keyed.clone(), true, false).unwrap();
    assert!(wired.contains("if(pageScalarGate(row,index,forced.has(family)"));
    let anchor = "if(!f.entries)return;";
    for replacement in [String::new(), anchor.repeat(2)] {
        assert!(
            wire(keyed.replace(anchor, &replacement), true, false).is_err(),
            "{anchor}"
        );
    }
    let wired = wire(template.clone(), false, true).unwrap();
    assert!(wired.contains("function releasePageApp("));
    for anchor in [
        "for(const r of resources){const enabled=r.gate();if(enabled!==r.enabled){",
        "else if(r.enabled!==before[index]||forced.has(index))",
        "resources:resources.map(r=>(",
        "...saved.resources);",
        "row.active=null;row.pending=false;row.failed=!success;row.failure=answer.failure||null;if(success)row.value=answer.value;",
        "for(const entry of wanted)if(!entry.capability){",
    ] {
        for replacement in [String::new(), anchor.repeat(2)] {
            let seeded = template.replace(anchor, &replacement);
            assert!(wire(seeded, false, true).is_err(), "{anchor}");
        }
    }
}

fn check_app_page(check: &str) {
    check_page_items(
        "string[2]",
        exact_plan::bytecode::MAX_VALUE_NODES,
        exact_plan::bytecode::MAX_VALUE_BYTES,
        check,
    );
}

fn check_page_items(items: &str, max_nodes: u64, max_bytes: u64, check: &str) {
    let compiled = contract::compile(
        &r#"
type Cursor = { ids: number[2] }
type Filter = { after: Cursor? }
type Page = { token: Cursor?, items: ITEMS }
component App:
  resource feed = batch(Filter(after=cursor))
    pages cursor: Cursor
    next page => page.token
    limit 3
    as shape Page
  derive rows = feed.map(p => p.items).flat()
  view:
    text rows.length.toString()
"#
        .replace("ITEMS", items),
    )
    .unwrap();
    let mut plan = Plan::new(&compiled);
    plan.facts.app_module.asset_path = "app.mjs".into();
    plan.facts.app_module.exports.insert("batch".into());
    let source = row(&plan, &plan.resource_pages[0]).unwrap();
    let script = format!(
        "{}{}{}{}{}const resources=[{source}];{check}",
        crate::derive::equality(),
        super::super::helpers(&plan),
        crate::list_maximum::runtime(&plan, false, crate::list_maximum::Carrier::Transaction),
        page_helpers(true)
            .replace(
                &format!("maxNodes={}", exact_plan::bytecode::MAX_VALUE_NODES),
                &format!("maxNodes={max_nodes}"),
            )
            .replace(
                &format!("maxBytes={}", exact_plan::bytecode::MAX_VALUE_BYTES),
                &format!("maxBytes={max_bytes}"),
            ),
        crate::app_data::esm::runtime(&plan)
    );
    check_page_script(&script);
}

fn check_page_script(script: &str) {
    let output = crate::tests::bun::run(script);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn app_pages_reject_sparse_items_and_cursor_fields() {
    check_app_page(
        r#"
const {decode}=resources[0];
const accepted=[];
for(const [field,reply] of [
  ['items',{items:[,'item'],token:null}],
  ['ids',{items:['item'],token:{ids:[1,,]}}]
]){
  try{decode(reply);accepted.push(field);}
  catch(error){if(!error.message.includes(field))throw error;}
}
if(accepted.length)throw Error('accepted sparse '+accepted);
"#,
    );
}

#[test]
fn app_pages_decode_only_the_checked_indices() {
    check_app_page(
        r#"
const items=['item'],ids=[2,1];
items[Symbol.iterator]=function*(){yield* ['a','b','c'];};
ids[Symbol.iterator]=function*(){yield* [3,4,5];};
const page=resources[0].decode({items,token:{ids}});
if(!equal(page,[[[2,1]],['item']]))throw Error('decoded module iterator '+JSON.stringify(page));
const growing=['first'];
Object.defineProperty(growing,0,{get(){growing.push('second','third');return 'first';}});
if(!equal(resources[0].decode({items:growing,token:null})[1],['first']))throw Error('length changed');
const oversized=new Array(0xffffffff);
Object.defineProperty(oversized,0,{get(){throw Error('read before size check');}});
if(resources[0].decode({items:oversized,token:null})!==pageOverflow)throw Error('accepted oversized list');
"#,
    );
}

#[test]
fn module_pages_check_declared_bounds_before_allocating_the_copy() {
    check_app_page(
        r#"
const wide=new globalThis.Array(128);
let allocations=0;
const Array=new Proxy(globalThis.Array,{construct(target,args){
  if(args[0]===wide.length)allocations++;
  return Reflect.construct(target,args);
}});
let limit;
try{resources[0].decode({items:wide,token:null});}catch(error){limit=error.message;}
if(allocations||!limit?.includes('exceeds the declared maximum 2'))
  throw Error('allocated before checking the declared bound: '+allocations+' '+limit);
"#,
    );
}

#[test]
fn http_pages_charge_missing_optional_fields_before_expanding_records() {
    let compiled = contract::compile(
        r#"type Item = { id: string? }
type Page = { token: string?, items: Item[] }
source catalog(after: string) -> Page:
  url "https://requests.example/{after}"
component App:
  resource feed = catalog(cursor ?? "")
    pages cursor: string
    next page => page.token
    limit 3
  view:
    text feed.length.toString()
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    let source = row(&plan, &plan.resource_pages[0]).unwrap();
    let runtime = page_helpers(false)
        .replace(
            &format!("maxNodes={}", exact_plan::bytecode::MAX_VALUE_NODES),
            "maxNodes=10",
        )
        .replace(
            &format!("maxBytes={}", exact_plan::bytecode::MAX_VALUE_BYTES),
            "maxBytes=2",
        );
    // The prefix costs four nodes. A tail with two one-field records
    // costs seven, even when the optional fields are absent.
    let check = r#"
const forced=new Set(),requestFor=()=>({});
pageGate(row,0);
pageAnswer(row,row.active,{value:row.decode({token:'a',items:[]})});
if(row.size.nodes!==4)throw Error('prefix');
row.demandMore=true;
pageGate(row,0);
let reads=0;
const item=new Proxy({},{getOwnPropertyDescriptor(){reads++;return undefined;}});
const tail=row.active;
const next=row.next;
row.next=()=>{throw Error('continuation ran before aggregate check');};
let bytes;
try{pageAnswer(row,tail,{value:row.decode({token:'π',get items(){throw Error('read items');}})});}catch(error){bytes=error.message;}
if(bytes!=='ValueTooLarge')throw Error(bytes??'oversized cursor');
row.next=next;
const value=row.decode({token:'b',items:[item,item]});
let trap;
try{pageAnswer(row,tail,{value});}catch(error){trap=error.message;}
if(reads!==1||trap!=='ValueTooLarge'||!row.pendingMore||row.count!==1)
  throw Error('read '+reads+' records before '+trap);
pageAnswer(row,tail,{failure:['error',trap,'']});
row.demandRetry=true;
pageGate(row,0);
pageAnswer(row,tail,{value});
pageAnswer(row,row.active,{value:row.decode({token:'c',items:[{}]})});
if(row.count!==2||row.size.nodes!==9)throw Error('retry');
forced.add(0);
pageGate(row,0);
pageAnswer(row,row.active,{value:row.decode({token:null,items:[{},{},{}]})});
if(row.count!==1||row.size.nodes!==10)throw Error('refresh at exact limit');
"#;
    check_page_script(&format!(
        "{}{}{runtime}const row={source};{check}",
        crate::derive::equality(),
        super::super::helpers(&plan),
    ));
}

#[test]
fn module_pages_stop_at_the_first_string_over_the_retained_byte_limit() {
    check_page_items(
        "string[]",
        64,
        5,
        r#"
const forced=new Set(),row=resources[0];
pageGate(row,0);
pageAnswer(row,row.active,{value:row.decode({token:{ids:[1]},items:['a']})});
pageDemand(0,'more');
pageGate(row,0);
const items=['π','π','x'];
Object.defineProperty(items,3,{get(){throw Error('read beyond byte limit');}});
if(row.decode({token:null,items})!==pageOverflow)throw Error('expected overflow');
pageAnswer(row,row.active,{value:row.decode({token:null,items:['π','π']})});
if(row.size.bytes!==5||row.count!==2)throw Error('exact byte limit refused');
forced.add(0);
pageGate(row,0);
pageAnswer(row,row.active,{value:row.decode({token:null,items:['🛒','x']})});
if(row.size.bytes!==5||row.count!==1)throw Error('charged the old prefix on refresh');
"#,
    );
}

#[test]
fn module_pages_charge_nested_lists_before_reading_their_items() {
    // The first page and enclosing list cost six nodes. A second page
    // with two inner lists costs seven more before counting their items.
    check_page_items(
        "string[][2]",
        18,
        exact_plan::bytecode::MAX_VALUE_BYTES,
        r#"
const forced=new Set(),hidden=false,row=resources[0];
function turn(apply){
  try{apply();return 'Accepted';}
  catch(error){turn.error=error;return 'CommitRefused';}
}
let reply={token:{ids:[1]},items:[]},reads=0;
$appLoad=async()=>({batch:()=>reply});
async function ask(){
  if(!pageGate(row,0))throw Error('expected request');
  await releasePageApp(row.active);
}
await ask();
const shared=['a','b','c'];
Object.defineProperty(shared,0,{get(){reads++;return 'a';}});
reply={token:{ids:[2]},items:[shared,shared]};
pageDemand(0,'more');
await ask();
if(reads!==1||row.count!==1||row.failureMore?.[0]!=='error'||!row.failureMore[1].includes('ValueTooLarge'))
  throw Error('over-budget page read '+reads+' nested lists: '+row.failureMore);
reply.items=[shared,['a','b']];
pageDemand(0,'retry');
await ask();
if(row.count!==2||row.size.nodes!==18)throw Error('exact limit refused');
forced.add(0);
await ask();
if(row.count!==1||row.size.nodes!==13)throw Error('refresh charged an old page');
"#,
    );
}

#[test]
fn scalar_module_errors_remain_retryable_without_pages() {
    use crate::app_data::esm;
    let compiled = contract::compile(
        "component App:\n  resource meta = read() as shape number\n  view:\n    text meta.toString()\n",
    )
    .unwrap();
    let mut plan = crate::plan::Plan::new(&compiled);
    plan.facts.app_module.asset_path = "app.mjs".into();
    plan.facts.app_module.exports.insert("read".into());
    let check = r#"
const forced=new Set([0]),hidden=false;
const meta={appEsm:"read",args:()=>[],gate:()=>true,decode:v=>v};
const resources=[meta],turn=apply=>apply();
const bad={get message(){throw Object.create(null);}};
const mod={read:()=>{throw bad;}};
$appLoad=async()=>mod;
for(const loaded of [null,mod]){
  $appMod=loaded;
  appEsmSync();appEsmRelease();
  await new Promise(setImmediate);
  if(meta.pending||!meta.failed||meta.failure?.[0]!=='error')throw Error('unsettled');
}
mod.read=()=>2;
appEsmSync();appEsmRelease();
if(meta.pending||meta.failed||meta.value!==2)throw Error('retry '+JSON.stringify(meta));
"#;
    let script = format!("{}{check}", esm::runtime(&plan));
    let output = crate::tests::bun::run(&script);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn app_pages_retry_after_unprintable_module_failures() {
    check_app_page(
        r#"
const forced=new Set(),hidden=false,r=resources[0];
const turn=apply=>{apply();return 'Accepted';};
let batch=()=>({token:{ids:[1]},items:['first']});
$appLoad=async()=>({batch});
async function ask(){
  if(!pageGate(r,0))throw Error('expected request');
  await releasePageApp(r.active);
}
await ask();
pageDemand(0,'more');
const bad={get message(){throw Object.create(null);}};
for(const [code,reply] of [
  ['error',()=>{throw Object.create(null);}],
  ['error',()=>Promise.reject(bad)],
  ['shape',()=>({get items(){throw bad;},token:null})]
]){
  batch=reply;
  await ask();
  if(r.active||r.pendingMore||!r.failedMore||r.failureMore?.[0]!==code||r.count!==1||!equal(r.cursor,[[1]]))
    throw Error('unsettled '+code);
  pageDemand(0,'retry');
}
batch=()=>({items:['second'],token:null});
await ask();
if(r.count!==2||r.failedMore||r.active||r.pendingMore)throw Error('lost retry');
"#,
    );
}

#[test]
fn app_pages_dispatch_record_arguments_and_validate_one_reply_at_a_time() {
    check_app_page(
        r#"
const forced=new Set(),hidden=false,seen=[];
const turn=apply=>{apply();return 'Accepted';};
$appLoad=async()=>({batch:({after})=>{
  seen.push(after?.ids.slice()??null);
  if(after)after.ids.sort();
  if(seen.length===3)return {token:null,items:['a','b','c']};
  return {token:after===null?{ids:[2,1]}:1,items:['item']};
}});
const r=resources[0];
let refusal;
try{r.request([[1,Infinity]]);}catch(error){refusal=error.message;}
if(refusal!=='source argument is not finite'||seen.length)throw Error('nested module argument');
async function ask(){
  if(!pageGate(r,0))throw Error('expected a request');
  await releasePageApp(r.active);
}
await ask();
if(!r.hasMore||r.count!==1||r.views.size!==1)throw Error(r.failure?.[1]??'page type');
pageDemand(0,'more');
await ask();
if(!equal(seen,[null,[2,1]])||r.failureMore?.[0]!=='shape'||r.count!==1)throw Error('cursor or shape');
if(!equal(r.cursor,[[2,1]])||!equal(r.value[0][0],r.cursor))throw Error('mutated cursor');
pageDemand(0,'retry');
await ask();
if(!equal(seen[2],[2,1])||r.failureMore?.[0]!=='shape'||r.count!==1)throw Error('page item bound');
"#,
    );
}

#[test]
fn page_size_counts_only_the_new_chunk_against_the_remaining_budget() {
    use exact_plan::bytecode::{MAX_VALUE_BYTES, MAX_VALUE_DEPTH, MAX_VALUE_NODES};
    let runtime = page_helpers(false)
        .replace(&format!("maxBytes={MAX_VALUE_BYTES}"), "maxBytes=5")
        .replace(&format!("maxNodes={MAX_VALUE_NODES}"), "maxNodes=7")
        .replace(&format!("maxDepth={MAX_VALUE_DEPTH}"), "maxDepth=3");
    let check = r#"
const forced=new Set(),row=pages({pageLimit:3,gate:()=>true,query:()=>[],request:c=>c,next:v=>v[1]});
pageGate(row,0);
const first=['é',1];
pageAnswer(row,row.active,{value:first});
Object.defineProperty(first,0,{get(){throw Error('prefix reread');}});
row.demandMore=true;
pageGate(row,0);
for(const [value,expected]of [[['🛒',2],'ValueTooLarge'],[[[0],2],'ValueTooLarge'],[[[[0]],2],'ValueTooDeep']]){
  let trap;
  try{pageAnswer(row,row.active,{value});}catch(e){trap=e.message;}
  if(trap!==expected||row.count!==1||!row.pendingMore||row.cursor!==1)throw Error('page budget');
}
pageAnswer(row,row.active,{value:['abc',2]});
if(row.count!==2||row.cursor!==2)throw Error('exact bound');
forced.add(0);
pageGate(row,0);
pageAnswer(row,row.active,{value:['12345',null]});
if(row.count!==1||row.hasMore)throw Error('new head budget');
"#;
    let mut script = crate::derive::equality().to_owned();
    for (seed, replacement, outcome) in [
        ("", "", ""),
        ("prefix?.bytes??0", "0", "page budget"),
        ("prefix?.nodes??1", "1", "page budget"),
        ("measure(value,depth)", "measure(value,0)", "page budget"),
    ] {
        let body = runtime.replacen(seed, replacement, 1);
        if !seed.is_empty() {
            assert_ne!(body, runtime, "missing budget check {seed}");
        }
        let expected = quote(outcome);
        script.push_str(&format!(
                "{{let cause='';try{{(()=>{{{body}{check}}})();}}catch(e){{cause=e.message;}}if(cause!=={expected})throw Error('expected '+{expected}+', got '+cause);}}"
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
fn seeded_page_snapshots_keep_the_committed_prefix_on_rollback() {
    let template = crate::mutation::full_transaction();
    let runtime = wire(template, false, false).unwrap();
    let snapshot = &runtime
        [runtime.find("function snapshot(").unwrap()..runtime.find("function basis(").unwrap()];
    let check = r#"
const read=()=>[],restore=()=>{},mutations=[],forced=new Set();
let sequence=0;
const resources=[pages({pageLimit:3,gate:()=>true,query:()=>[],request:c=>c,next:v=>v[1]})];
const r=resources[0], initial=r.version;
pageGate(r,0);
const chunk=[["a"],"one"];
pageAnswer(r,r.active,{value:chunk});
const first=r.value,head=pageView(r,0),prefix=head.value;
if(r.version===initial||head.version!==r.version||head.previous!==null||prefix!==head.value)throw Error('generation');
if(first!==pageView(r,-1).value||head.chain!==r.chunks||head.length!==1)throw Error('raw pages');
Object.defineProperty(chunk,0,{get(){throw Error('prefix reread');}});
pageDemand(0,'more');
pageGate(r,0);
const saved=snapshot();
pageAnswer(r,r.active,{value:[["b","discard"],"two"]});
const draft=pageView(r,0);
if(draft.previous!==head.version||draft.version===head.version||draft.chain!==head.chain)throw Error('append');
if(first.length!==1||prefix.length!==1||pageView(r,-1).aggregate||draft.aggregate)throw Error('eager copy or mutated reader');
if(draft.length!==3||draft.at(1)!=='b'||head.at(1)!==undefined)throw Error('window');
putBack(saved);
const restored=resources[0];
if(restored.value!==first||restored.chunks.length!==1||!restored.pendingMore)throw Error('rollback');
if(pageView(restored,0).value!==prefix||head.items.length!==1)throw Error('projection rollback');
pageAnswer(restored,restored.active,{value:[["c"],"two"]});
const committed=pageView(restored,0);
if(!equal(committed.value,['a','c'])||committed.at(2)!==undefined)throw Error('retry');
forced.add(0);
pageGate(restored,0);
pageAnswer(restored,restored.active,{value:[["d"],null]});
const replaced=pageView(restored,0);
if(replaced.chain===head.chain||replaced.previous!==null||replaced.version===committed.version)throw Error('head swap');
if(!equal(replaced.value,['d']))throw Error('replace');
const bounded=pages({pageLimit:2,gate:()=>true,query:()=>[],request:c=>c,next:v=>v[1],check:r=>pageView(r,0)});
pageGate(bounded,1);
pageAnswer(bounded,bounded.active,{value:[new Array(pageSteps-2),'after']});
bounded.demandMore=true;
pageGate(bounded,1);
let trap;
try{pageAnswer(bounded,bounded.active,{value:[[],null]});}catch(error){trap=error.message;}
if(trap!=='IterationLimit')throw Error('flat steps');
for(const cursor of [1e200*1e200,[true,[NaN]]]){
  const chain=pages({pageLimit:2,gate:()=>true,query:()=>[],request:c=>c,next:v=>v});
  pageGate(chain,2);
  pageAnswer(chain,chain.active,{value:0});
  chain.demandMore=true;
  pageGate(chain,2);
  trap=null;
  try{pageAnswer(chain,chain.active,{value:cursor});}catch(error){trap=error.message;}
  if(trap!=='non-finite pagination cursor'||chain.count!==1||chain.cursor!==0)throw Error('numeric cursor');
}
"#;
    let helpers = page_helpers(false);
    let mut script = crate::derive::equality().to_owned();
    for (seed, replacement, expected) in [
        ("", "", ""),
        ("row.chunks.length=row.count", "", "rollback"),
        ("view.items.length=view.length", "", "projection rollback"),
        ("old?.count", "0", "prefix reread"),
        ("2*count", "0", "flat steps"),
        ("if(!pageFinite(next))", "if(false)", "numeric cursor"),
        ("value.every(pageFinite)", "true", "numeric cursor"),
    ] {
        let runtime = helpers.replacen(seed, replacement, 1);
        let expected = quote(expected);
        script.push_str(&format!(
            r#"{{let cause='';
try{{(()=>{{{runtime}{snapshot}{check}}})();}}catch(e){{cause=e.message;}}
if(cause!=={expected})throw Error('expected '+{expected}+', got '+cause);
}}"#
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
fn page_failure_recovery_enforces_guards_and_keeps_mutation_refreshes() {
    let paged = r#"catalog(cursor ?? "")
    pages cursor: string
    next page => some(page)
    limit 3"#;
    let template = crate::mutation::full_transaction()
        .replace("/*mode.body*/", "body();")
        .replace("/*guard.enforce*/", "routeGuardEnforce();")
        .replace("sync();gates();", "sync();routeGates();");
    let http = r#"source catalog(after: string) -> string:
  url "https://requests.example/{after}"
source write() -> string:
  url "https://requests.example/save"
  method "POST"
"#;
    let module = format!("{paged}\n    as shape string");
    for (sources, feed, covered) in [
        (http, paged, true),
        (http, paged, false),
        (http, r#"catalog("")"#, true),
        ("", module.as_str(), false),
    ] {
        let source = format!(
            r#"routes nav:
  home "/" render=build
{sources}
component App:
  resource feed = {feed}
  mutation saved as shape string queue refreshes feed
  action save:
    send saved = write()
  task reminder when failed(saved):
    after(300, save)
  view:
    button "Save" press=save testId="save"
"#
        );
        let compiled = contract::compile(&source).unwrap();
        let mut plan = Plan::new(&compiled);
        if sources.is_empty() {
            let module = &mut plan.facts.app_module;
            module.asset_path = "app.mjs".into();
            module.exports.extend(["catalog".into(), "write".into()]);
        }
        plan.facts.binding_graph.set(true);
        plan.facts.covered_regions.set(covered);
        let template = crate::bindings::cache_turn(&plan, &template, true).unwrap();
        let runtime =
            super::super::spent(&plan, template, true, &Default::default(), false).unwrap();
        let runtime = crate::bindings::rollback(&runtime, false).unwrap();
        let runtime = crate::admission::clock::wire(&plan, runtime, true, false).unwrap();
        let clock = "globalThis.exactClock={now:()=>0,set(){},clear(){}};";
        let journal = include_str!("binding-journal.js");
        let transaction = &runtime[..runtime.find("addEventListener('pagehide'").unwrap()];
        let failed = &runtime[runtime.find("function failedTurn(").unwrap()..];
        let test = r#"
let routeSeen;
const queueMicrotask=()=>{throw Error('unexpected recovery deferral');};
const log=[],scopeNew=()=>log.push('scope'),read=()=>[],restore=()=>{};
const r={},patch=()=>log.push('commit'),sourceNames=['write'],origins=['example'];
const capability={session},entry={mutation:0,number:1,source:0,status:'Pending',capability};
const resources=[],mutations=[{active:[entry],waiting:[],refresh:[0],decode:x=>x}];
book.set(capability,entry);
function routeGuardEnforce(){log.push(mutations[0].failure?'failure':'success');}
function routeGates(){log.push(forced.has(0)?'refresh':'missed');forced.clear();}
let refuseAgain=false,wakeQueue;
function setTimeout(callback){wakeQueue=callback;return 1;}
function view(){if(!mutations[0].failure||refuseAgain)throw Error('refused reply');}
function settle(){
  const cap={session},write={mutation:0,number:2,source:0,status:'Pending',capability:cap};
  book.set(cap,write);
  mutations[0].active.push(write);
  return deliver(cap,{status:200,body:'"ok"'});
}
deliver(capability,{status:200,body:'"ok"'});
if(log.join()!=='scope,success,refresh,scope,failure,refresh,commit')throw Error(log.join());
if(mutations[0].pending||mutations[0].failure[1]!=='refused reply')throw Error('spent');
if(T[0].at!==300)throw Error('missed failure timer');
refuseAgain=true;
settle();
refuseAgain=false;
log.length=0;
turn(()=>{});
turn(()=>{});
if(log.join()!=='scope,failure,refresh,commit,scope,failure,missed,commit')throw Error('owed refresh: '+log.join());
const next={mutation:0,number:3,source:0,args:[]};
Object.assign(mutations[0],{mode:'queue',next:Infinity,due:Infinity,stalled:null,waiting:[next]});
refuseAgain=rejectRecovery;
log.length=0;
settle();
if(log.includes('commit')===rejectRecovery)throw Error('recovery commit');
if(!wakeQueue||!Number.isFinite(mutations[0].next))throw Error('stranded write, refused='+rejectRecovery);
"#;
        let cases = format!(
            "for(const rejectRecovery of [false,true]){{{journal}{transaction}{failed}{test}}}"
        );
        let output = crate::tests::bun::run(&format!("{clock}{cases}"));
        assert!(
            output.status.success(),
            "{feed}, covered {covered}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn module_and_http_families_load_only_new_keys_after_a_page_lands() {
    use crate::app_data::esm;
    let compiled = contract::compile(
        r#"type Page = { label: string, token: string? }
source remote(label: string) -> string:
  url "https://requests.example/remote/{label}"
component App:
  resource feed = batch(cursor)
    pages cursor: string
    next page => page.token
    limit 3
    as shape Page
  resource labels = detail(label) for label in feed.map(p => p.label) as shape string
  resource prices = remote(label) for label in feed.map(p => p.label) as shape string
  view:
    text labels.join(",") + prices.join(",")
"#,
    )
    .unwrap();
    let mut plan = Plan::new(&compiled);
    plan.facts.app_module.asset_path = "app.mjs".into();
    plan.facts
        .app_module
        .exports
        .extend(["batch".into(), "detail".into()]);
    let runtime = super::super::wire(
        &plan,
        crate::mutation::plan_transaction(&plan),
        &Default::default(),
        false,
        false,
    )
    .unwrap();
    assert!(runtime.contains("function pageGate("));
    assert!(!runtime.contains("mutation.due=sample()"));
    assert!(!runtime.contains("scan("));
    let runtime = esm::wire(&plan, runtime, true).unwrap();
    let dispatch = &runtime[runtime.find("function resourceKey(").unwrap()
        ..runtime.find("function schedule(").unwrap()];
    let deliver = &runtime
        [runtime.find("function deliver(").unwrap()..runtime.find("function complete(").unwrap()];
    let failed = &runtime[runtime.find("function failedTurn(").unwrap()..];
    let check = r#"
const forced=new Set(),hidden=false,mutations=[],book=new Map(),calls=[];
const requests=[];
function requestFor(source,args){requests.push(args[0]);return {args};}
$appLoad=async()=>({
  batch(cursor){calls.push('batch');return cursor?{label:'b',token:null}:{label:'a',token:'next'};},
  detail(label){calls.push(label);return label+'!';}
});
let refuse=false,verdict;
function turn(apply){
  if(refuse){turn.error=Error('refused view');return 'CommitRefused';}
  apply();gates();appEsmRelease();return 'Accepted';
}
turn(()=>{});
await new Promise(setImmediate);
turn(()=>pageDemand(0,'more'));
await new Promise(setImmediate);
if(calls.join()!=='batch,a,batch,b'||resources[1].value.join()!=='a!,b!')
  throw Error('module family '+calls.join()+' value '+resources[1].value);
const members=resources[2].members.map(i=>resources[i].active?.request.args[0]);
if(requests.join()!=='a,b'||members.join()!=='a,b')throw Error('HTTP family '+requests+' '+members);
const session=1,prices=resources[2];
function decodeReply(){return {value:'ok'};}
turn(()=>forced.add(1));
refuse=true;
await new Promise(setImmediate);
const labels=resources[1];
if(labels.pending||!labels.failed||labels.failure?.[1]!=='refused view')
  throw Error('missing module family failure');
for(const i of prices.members){
  const cap={session},entry=resources[i].active;
  entry.status='Pending';
  book.set(cap,entry);
  if(deliver(cap,{})!=='CommitRefused')throw Error('expected refused HTTP reply');
  if(!prices.failed||prices.failure?.[1]!=='refused view')throw Error('missing HTTP family failure');
}
if(prices.pending)throw Error('spent family still pending');
"#;
    check_page_script(&format!(
        "{}{}{}{}{dispatch}{deliver}{failed}const resources=[{},{},{}];{check}",
        crate::derive::equality(),
        page_helpers(true),
        super::super::helpers(&plan),
        esm::runtime(&plan),
        row(&plan, &plan.resource_pages[0]).unwrap(),
        esm::resource_row(&plan, &plan.resources[1]).unwrap(),
        super::super::keyed_row(&plan, &plan.resources[2]).unwrap(),
    ));
}

#[test]
fn module_page_and_dependent_calls_settle_in_declaration_order() {
    use crate::app_data::esm;
    let compiled = contract::compile(
        r#"type Page = { token: string? }
component App:
  resource feed = batch(cursor)
    pages cursor: string
    next page => page.token
    limit 3
    as shape Page
  resource meta = read() when pending(feed) as shape number else empty()
  view:
    text meta.toString()
"#,
    )
    .unwrap();
    let mut plan = Plan::new(&compiled);
    plan.facts.app_module.asset_path = "app.mjs".into();
    plan.facts
        .app_module
        .exports
        .extend(["batch".into(), "read".into()]);
    let runtime = super::super::wire(
        &plan,
        crate::mutation::plan_transaction(&plan),
        &Default::default(),
        false,
        false,
    )
    .unwrap();
    let runtime = esm::wire(&plan, runtime, true).unwrap();
    let dispatch = &runtime
        [runtime.find("function gates(){").unwrap()..runtime.find("function schedule(").unwrap()];
    let check = r#"
const forced=new Set(),hidden=false,mutations=[],book=new Map(),calls=[];
const mod={batch(){calls.push('batch');return {token:null}},read(){calls.push('read');return 1}};
$appLoad=async()=>mod;
function turn(apply){
  const [feed,meta]=resources,saved=[pageResource({...feed}),{...meta}];
  apply();
  try{
    if(meta.failed||feed.failedMore||feed.count>1&&block)throw Error('refused view');
    pageArgument([1/(1-meta.value)]);
  }catch(error){
    turn.error=error;
    resources.splice(0,2,...saved);
    pageRestore(resources[0]);
    return 'CommitRefused';
  }
  gates();release();return 'Accepted';
}
let block=true;
for(const loaded of [null,mod]){
  $appMod=loaded;
  calls.length=0;
  forced.add(0);
  gates();release();
  if(!resources[1].pending)throw Error('missing dependent');
  await new Promise(setImmediate);
  if(calls.join()!=='batch,read'||resources[0].count!==1||resources[1].value!==0||resources[1].pending)
    throw Error('module order '+calls.join()+' value '+resources[1].value);
}
resources[1].gate=()=>resources[0].current;
gates();release();
await new Promise(setImmediate);
if(resources[1].pending||!resources[1].failed||resources[1].value!==0)throw Error('spent module answer');
mod.read=()=>2;
forced.add(1);
gates();release();
await new Promise(setImmediate);
if(resources[1].pending||resources[1].failed||resources[1].value!==2)throw Error('module retry');
mod.batch=cursor=>({token:cursor===null?'next':null});
forced.add(0);
gates();release();
await new Promise(setImmediate);
pageDemand(0,'more');
gates();release();
await new Promise(setImmediate);
const spent=resources[0];
if(spent.active||spent.pendingMore||!spent.failedMore||spent.count!==1||spent.cursor!=='next')
  throw Error('spent page answer');
block=false;
pageDemand(0,'retry');
gates();release();
await new Promise(setImmediate);
if(resources[0].count!==2||resources[0].failedMore||resources[0].pendingMore)throw Error('page retry');
"#;
    let script = format!(
        "{}{}{}{}{dispatch}const resources=[{},{}];{check}",
        crate::derive::equality(),
        page_helpers(true),
        super::super::helpers(&plan),
        esm::runtime(&plan),
        row(&plan, &plan.resource_pages[0]).unwrap(),
        esm::resource_row(&plan, &plan.resources[1]).unwrap(),
    );
    let output = crate::tests::bun::run(&script);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn page_dependencies_drop_module_calls_before_release_and_after_import() {
    use crate::app_data::esm;
    let compiled = contract::compile(
        r#"type Page = { token: string? }
type Window = { width: number }
component App:
  resource feed = load(cursor)
    pages cursor: string
    next page => page.token
    limit 3
    as shape Page
  resource meta = read() when !pending(feed) as shape number else empty()
  resource viewport = exactViewport() as shape Window
  view:
    text `${pending(meta)} ${viewport.width}`
"#,
    )
    .unwrap();
    let mut plan = crate::plan::Plan::new(&compiled);
    plan.facts.app_module.asset_path = "app.mjs".into();
    plan.facts.app_module.exports.insert("read".into());
    let row = esm::resource_row(&plan, &plan.resources[1]).unwrap();
    let runtime = super::super::wire(
        &plan,
        crate::mutation::plan_transaction(&plan),
        &Default::default(),
        false,
        false,
    )
    .unwrap();
    let runtime = esm::wire(&plan, runtime, true).unwrap();
    let gates = &runtime
        [runtime.find("function gates(){").unwrap()..runtime.find("function commitView(").unwrap()];
    let check = r#"
const forced=new Set(),hidden=false;
const feed=pages({pageLimit:3,gate:()=>true,query:()=>[],request:()=>[],next:v=>v[0]});
const screen={platform:{},gate:()=>true};
function platformReplay(){}
function platformGate(row){row.enabled=true;}
const resources=[feed,meta,screen];
let imports=0,calls=0;
const mod={read:()=>++calls};
$appLoad=async()=>{imports++;return mod};
function close(){
  feed.pending=true;
  appEsmSync(false);
}
gates();
appEsmRelease();
if(imports||!feed.pending||!screen.enabled)throw Error('import after gate closed');
pageAnswer(feed,feed.active,{value:[null]});
gates();
appEsmRelease();
close();
await Promise.resolve();
if(imports!==1||calls)throw Error('call after gate closed');
$appMod=mod;
feed.pending=false;
appEsmSync();
close();
appEsmRelease();
if(calls)throw Error('call before gate settled');
feed.pending=false;
appEsmSync();
appEsmRelease();
await Promise.resolve();
if(calls!==1)throw Error('lost call');
await new Promise(setImmediate);
forced.add(1);
for(const deferred of [true,false]){
  meta.afterPages=deferred;
  const bad={get message(){throw Object.create(null);}};
  mod.read=()=>{throw bad;};
  appEsmSync();appEsmRelease();
  await new Promise(setImmediate);
  if(meta.pending||!meta.failed||meta.failure?.[0]!=='error')throw Error('scalar failure');
  mod.read=()=>2;
  const decode=meta.decode;
  meta.decode=()=>{throw bad;};
  appEsmSync();appEsmRelease();
  await new Promise(setImmediate);
  if(meta.pending||!meta.failed||meta.failure?.[0]!=='shape')throw Error('scalar decode');
  meta.decode=decode;
  appEsmSync();appEsmRelease();
  await new Promise(setImmediate);
  if(meta.pending||meta.failed||meta.value!==2)throw Error('scalar retry');
}
"#;
    let script = format!(
        "{}{}{}{}{gates}const meta={row};function turn(apply){{apply();return 'Accepted';}}{check}",
        crate::derive::equality(),
        page_helpers(false),
        super::super::helpers(&plan),
        esm::runtime(&plan)
    );
    let output = crate::tests::bun::run(&script);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn app_esm_and_mutations_preserve_bounded_source_error_codes() {
    use crate::app_data::esm;
    let compiled = contract::compile(
        "component App:\n  resource meta = read() as shape number\n  view:\n    text meta.toString()\n",
    )
    .unwrap();
    let mut plan = crate::plan::Plan::new(&compiled);
    plan.facts.app_module.asset_path = "app.mjs".into();
    plan.facts.app_module.exports.insert("read".into());
    let app_mutation = include_str!("app-mutation.js");
    let check = r#"
const forced=new Set([0]),hidden=false;
const meta={appEsm:"read",args:()=>[],gate:()=>true,decode:v=>v};
const resources=[meta],turn=apply=>apply();
const tagged=(code)=>{const e=new Error("boom");e.code=code;return e;};
let getterRuns=0;
const getterErr=new Error("getter");
Object.defineProperty(getterErr,"code",{get(){getterRuns++;throw new Error("boom");}});
const ownReturnGetter=new Error("own getter");
Object.defineProperty(ownReturnGetter,"code",{get(){getterRuns++;return "POWN1";}});
class ProtoGetterError extends Error {
  get code(){getterRuns++;return "PGET1";}
}
class ProtoDataError extends Error {}
ProtoDataError.prototype.code="PDATA1";
const {proxy:revokedProxy,revoke}=Proxy.revocable({},{});
revoke();
const cases=[
  ["XX000",()=> {throw tagged("XX000");}],
  ["23505",()=> Promise.reject(tagged("23505"))],
  ["PDATA1",()=> {throw new ProtoDataError("proto data");}],
  ["error",()=> {throw new Error("plain");}],
  ["error",()=> {throw tagged("");}],
  ["error",()=> {throw tagged(42);}],
  ["error",()=> {throw tagged("has space");}],
  ["error",()=> {throw tagged("has\nnewline");}],
  ["error",()=> {throw tagged("A".repeat(65));}],
  ["error",()=> {throw getterErr;}],
  ["error",()=> {throw ownReturnGetter;}],
  ["error",()=> {throw new ProtoGetterError("proto getter");}],
  ["error",()=> {throw revokedProxy;}],
];
for(const [expected,fn] of cases){
  const mod={read:fn};
  $appLoad=async()=>mod;
  for(const loaded of [null,mod]){
    $appMod=loaded;
    appEsmSync();appEsmRelease();
    await new Promise(setImmediate);
    if(meta.pending||!meta.failed||meta.failure?.[0]!==expected)
      throw Error('resource expected '+expected+' got '+JSON.stringify(meta.failure));
  }
}
const mutations=[{active:[],decode:v=>v}];
let completed=null;
function complete(_cap,reply){completed=reply;}
for(const [expected,fn] of cases){
  completed=null;
  $appLoad=async()=>({save:fn});
  const entry={mutation:0,capability:1,request:{appSource:"save",args:[]}};
  mutations[0].active=[entry];
  await appMutationStart(entry);
  const res=appMutationReply(entry,completed);
  if(res.failure?.[0]!==expected)
    throw Error('mutation expected '+expected+' got '+JSON.stringify(res));
}
if(getterRuns!==0)throw Error('code getter ran '+getterRuns+' times');
"#;
    let script = format!("{}{app_mutation}\n{check}", esm::runtime(&plan));
    let output = crate::tests::bun::run(&script);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
