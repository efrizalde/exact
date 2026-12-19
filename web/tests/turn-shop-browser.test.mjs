import {pinModules} from './support/reply-script.mjs';
import {beforeAll,afterAll,describe,test,expect} from 'bun:test';
import {readFileSync,writeFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';
import {shopSizes,shopActions,shopFailures} from './turn-shop-laws.mjs';
const once=(s,a,b)=>{if(s.split(a).length!==2)throw Error('shop probe requires one hook: '+a);return s.replace(a,b)};
const cardMapping='resources[0].value.map((a0,a1)=>[a0[0],(($parsed(a0,1)!==null)?$fixed($parsed(a0,1),2):"-")])';
const countedCard=cardMapping.slice(0,-1).replace('=>[','=>($work.calls++,[')+'))';
describe('routed source turn costs',()=>{
 const modules=new Map();
 let temp,browser,server,html,releaseDir,release,served,n,invalidRow=false,requests=0;
 beforeAll(async()=>{
  temp=mkdtempSync(resolve(tmpdir(),'exact-shop-turn-'));
  const run=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','turn','turn_fixture_publications'],{env:{...process.env,EXACT_TURN_OUTPUT:temp},stdout:'inherit',stderr:'inherit'});
  expect(await run.exited).toBe(0);
  html=readFileSync(resolve(temp,'dev/turn-shop/index.html'),'utf8');
  releaseDir=resolve(temp,'release/turn-shop');
  release=readFileSync(resolve(releaseDir,'index.html'),'utf8');
  server=Bun.serve({hostname:'127.0.0.1',port:0,fetch(req){
   const path=new URL(req.url).pathname;
   if(modules.has(path))return new Response(modules.get(path),{headers:{'content-type':'text/javascript'}});
   if(path==='/products'){requests++;return Response.json(Array.from({length:n},(_,id)=>({id,price:id===0&&invalidRow?'invalid':`${id}.50`})))}
   if(path==='/cart'){requests++;return Response.json({id:0,price:'0.50'})}
   return new Response(served.replaceAll('https://turn.example',server.url.origin),{headers:{'content-type':'text/html'}});
  }});
  browser=await cdpBrowser();
 },120000);
 afterAll(async()=>{await browser?.close();server?.stop(true);if(temp)rmSync(temp,{recursive:true,force:true})});
 function instrument(s){
  if(s.includes('function $retain(old,next){'))s=once(s,'function $retain(old,next){','function $retain(old,next){$work.replyVisits++;');
  s=once(s,'let cursor=parent.firstElementChild;for(const row of rows){','let cursor=parent.firstElementChild;for(const row of rows){$work.patchRows++;');
  s=once(s,'function kept(id,key,inputs,compute,site){','function kept(id,key,inputs,compute,site){$work.cacheVisits++;');
  s=once(s,'const scopeNew=()=>({','const scopeNew=()=>($work.scopeOps++,{');
  s=once(s,'function scopeUse(kind,identity){','function scopeUse(kind,identity){$work.scopeOps++;');
  s=once(s,'function scopeKeep(identity,scope){','function scopeKeep(identity,scope){$work.scopeOps++;');
  s=once(s,'function walk(a,b){','function walk(a,b){$work.scopeOps++;');
  s=once(s,'function scopeCapture(identity,compute,site,key,inputs){','function scopeCapture(identity,compute,site,key,inputs){$work.scopes++;');
  const mapping=s.includes('$parsed(')?cardMapping:cardMapping.replaceAll('$parsed(a0,1)','$num(a0[1])');
  const counted=mapping.slice(0,-1).replace('=>[','=>($work.calls++,[')+'))';
  if(s.split(mapping).length===2)s=once(s,mapping,counted);
  else {s=once(s,mapping+'.length',counted+'.length');s=once(s,'$slice('+mapping+',','$slice('+counted+',');}
  // Count setters independently of MutationObserver, including native properties.
  const probe=`globalThis.shopWrites=0;globalThis.domCalls=0;for(const [type,name]of [[Node,'textContent'],[CharacterData,'data'],[HTMLInputElement,'value'],[HTMLElement,'inert'],...["onclick","oninput","onbeforeinput"].map(name=>[HTMLElement,name])]){const d=Object.getOwnPropertyDescriptor(type.prototype,name);if(!d?.get||!d?.set)throw Error('DOM probe needs '+name);Object.defineProperty(type.prototype,name,{...d,set(v){domCalls++;if(!Object.is(d.get.call(this),v))shopWrites++;return d.set.call(this,v)}})}for(const [type,name]of [[Element,'setAttribute'],[Node,'insertBefore'],[Element,'remove'],[Element,'addEventListener'],[HTMLInputElement,'setSelectionRange']]){const f=type.prototype[name];type.prototype[name]=function(...a){domCalls++;shopWrites++;return f.apply(this,a)}};`;
  s=once(s,'node=document.createElement(row.tag);node.dataset.k=row.key;','node=document.createElement(row.tag);node.dataset.k=row.key;shopWrites++;domCalls+=2;');
  return once(s,'const r=document.currentScript.parentElement;',`${probe}const r=document.currentScript.parentElement;`);
 }
 function measured(source,dir){
  // Release can move both timed functions into the shared route module.
  const timer=`const nativeTurn=turn,nativeDeliver=deliver;let scriptDepth=0;const timed=body=>{const start=performance.now();scriptDepth++;try{return body()}finally{if(--scriptDepth===0)document.body.scriptMs=(document.body.scriptMs||0)+performance.now()-start}};turn=(...args)=>timed(()=>nativeTurn(...args));deliver=(...args)=>timed(()=>nativeDeliver(...args));`;
  const inline='const r=document.currentScript.parentElement;',library='function regionLibrary($c){';
  if(source.includes(inline))return once(source,inline,inline+timer);
  let owners=0;
  modules.clear();
  const page=pinModules(source,dir,modules,text=>{
   if(text.includes(library)){owners++;text=once(text,library,library+timer)}
   return text.replaceAll('https://turn.example',server.url.origin);
  });
  expect(owners).toBe(1);
  return page;
 }
 async function run(size,action,{seed=s=>s,releasing=false,hide=false,retry=false,invalid=false,releaseSource=release}={}){
  n=size;invalidRow=invalid;served=seed(releasing?releaseSource:instrument(html));
  // Time only app script, including every turn caused by a reply.
  served=measured(served,releaseSource===release?releaseDir:resolve(process.env.EXACT_SHOP_RELEASE_BEFORE,'..'));
  const {targetId,sessionId}=await browser.page(),send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value};
  try{
   await send('Page.enable');await send('Runtime.enable');await send('Page.addScriptToEvaluateOnNewDocument',{source:"globalThis.errors=[];addEventListener('error',e=>errors.push(e.message));"});await send('Page.navigate',{url:server.url.href});
   await fixtureReady({evaluate},'shop load',`document.querySelectorAll('[data-testid^="price-"]').length===${n}&&document.querySelector('[data-testid=loading]')?.textContent==='false'`);
   await evaluate(`globalThis.root=document.body;globalThis.click=id=>document.querySelector('[data-testid="'+id+'"]').click();`);
   if(action==='reply')await evaluate("click('search')");
   if(action==='append')n+=4;
   const beforeRequests=requests;
   await evaluate(`root.scriptMs=0;shopWrites=0;domCalls=0;if(root.turnWork){Object.assign(root.turnWork,{derives:{},calls:0,scopes:0,cacheVisits:0,scopeOps:0,leafWork:0,replyVisits:0,patchRows:0,bindings:0,parses:0,turns:0})}`);
   const command=action==='tab'?"click('search')":action==='other'?"click('other')":action==='reply'?"click('save')":action==='open'?(size?"click('open-0')":"click('product')"):action==='append'?"click('refresh')":size?"const q=document.querySelector('[data-testid=quantity]');q.value='2';shopWrites=0;domCalls=0;q.dispatchEvent(new InputEvent('input',{bubbles:true,data:'2'}))":"void 0";
   await evaluate(`(()=>{${command}})()`);
   if(retry){expect(await evaluate("root.exact.verdict")).toBe('CommitRefused');expect(await evaluate("document.querySelector('[data-testid=quantity]').value")).toBe('1');expect(await evaluate("document.querySelector('[data-testid=accepted]').textContent")).toBe('1');await evaluate(`(()=>{${command}})()`);}
   if(action==='reply'||action==='append'){
    await fixtureReady({evaluate},'shop reply',action==='reply'?"document.querySelector('[data-testid=pending]').textContent==='false'&&document.querySelector('[data-testid=route]').textContent==='home'":`document.querySelectorAll('[data-testid^="price-"]').length===${n}`);
    expect(requests-beforeRequests).toBe(1);
   }
   await evaluate('new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))');
   if(hide)await evaluate("root.routeCheck.move('push','/collections/hidden')");
   const row=await evaluate(`(()=>{const w=root.turnWork||{};return {n:${size},action:'${action}',derives:Object.values(w.derives||{}).reduce((a,b)=>a+b,0),calls:w.calls,parses:w.parses,scopes:w.scopes,scopeOps:w.scopeOps,cacheVisits:w.cacheVisits,leafWork:w.leafWork,replyVisits:w.replyVisits,patchRows:w.patchRows,bindings:w.bindings,turns:w.turns,writes:shopWrites,domCalls,ms:root.scriptMs||0,errors,prices:[...document.querySelectorAll('[data-testid^="price-"]')].map(e=>e.textContent),quantity:document.querySelector('[data-testid=accepted]')?.textContent,route:document.querySelector('[data-testid=route]').textContent,verdict:root.exact?.verdict||'Accepted'}})()`);
   expect(row.errors).toEqual([]);expect(row.verdict).toBe('Accepted');expect(row.prices).toEqual(Array.from({length:hide?0:n},(_,i)=>i===0&&invalid?'-':`${i}.50`));if(n&&!hide)expect(row.quantity).toBe(action==='edit'?'2':'1');
   expect(row.route).toBe(hide?'collection':({tab:'search',other:'other',reply:'home',open:'product',edit:'home',append:'home'})[action]);
   if(action==='open'&&!hide)expect(await evaluate("document.querySelector('[data-testid=product-id]')?.textContent")).toBe('0');
   delete row.errors;delete row.prices;delete row.quantity;delete row.route;delete row.verdict;return row;
  }finally{await browser.cdp.send('Target.closeTarget',{targetId})}
 }
 test('the measured source fixture refuses the declared cost laws',()=>{
  const before=JSON.parse(readFileSync(new URL('./turn-shop-before.json',import.meta.url)));
  expect([...new Set(shopFailures(before).map(f=>f.law))].sort()).toEqual(['fields','numbers','pure','scopes','writes']);
 });
 test('source rows declare and measure each operation before its optimization',async()=>{
  const rows=[];for(const size of shopSizes)for(const action of shopActions)rows.push(await run(size,action));
  console.info('SHOP_COUNTS='+JSON.stringify(rows));
  if(process.env.EXACT_SHOP_RECORD)writeFileSync(process.env.EXACT_SHOP_RECORD,JSON.stringify(rows,null,2)+'\n');
  const failures=shopFailures(rows),awaited=JSON.parse(process.env.EXACT_SHOP_EXPECTED_LAWS??readFileSync(new URL('./turn-shop-awaited.json',import.meta.url),'utf8'));
  console.info('SHOP_FAILURES='+JSON.stringify(failures));
  expect([...new Set(failures.map(f=>f.law))].sort()).toEqual(awaited.slice().sort());
 },120000);
 test('whole navigation invalidation is refused by the same count law',async()=>{
  const row=await run(64,'other',{seed:s=>once(s,'[resources[0].value,routeTop()?.[4]?.[0]]','[resources[0].value,nav]')});
  expect(shopFailures([row],[64],['other']).some(f=>f.law==='fields')).toBe(true);
 });
 test('under-reporting a route field leaves stale rows and is refused',async()=>{
  await run(64,'other',{hide:true});
  await expect(run(64,'other',{hide:true,seed:s=>once(s,'[resources[0].value,routeTop()?.[4]?.[0]]','[resources[0].value]')})).rejects.toThrow();
 });
 test('re-expanding a mapped argument per group fails the same card-call bound',async()=>{
  const row=await run(64,'append',{seed:s=>once(s,'$slice(l0,',`$slice(${countedCard},`)});
  expect(shopFailures([row],[64],['append']).some(f=>f.law==='pure')).toBe(true);
 });
 test('re-parsing retained decimal fields fails the same append bound',async()=>{
  const row=await run(64,'append',{seed:s=>once(s,'if(old&&old[0]===input)','if(false&&old&&old[0]===input)')});
  expect(shopFailures([row],[64],['append']).some(f=>f.law==='numbers')).toBe(true);
 });
 test('restoring whole-record subtree inputs refuses the scope and visit bound',async()=>{
  const row=await run(256,'other',{seed:s=>once(s,"[d0(''),items,indices]","[d0(''),nav,items,indices]")});
  expect(shopFailures([row],[256],['other']).some(f=>f.law==='scopes')).toBe(true);
 });
 test('dropping scalar leaf preparation leaves an old quantity and is refused',async()=>{
  await expect(run(64,'edit',{seed:s=>once(s,'prepared=leafPrepare(saved.slots,view);','prepared=view();')})).rejects.toThrow();
 });
 test('refused leaf preparation restores accepted controls before an equal retry',async()=>{
  const refused=s=>once(s,'prepared=leafPrepare(saved.slots,view);',"prepared=leafPrepare(saved.slots,view);if(read()[0]==='2'&&!r.leafRefused){r.leafRefused=true;throw Error('leaf preparation refused')}");
  await run(64,'edit',{retry:true,seed:refused});
  await expect(run(64,'edit',{retry:true,seed:s=>once(refused(s),'function putBack(saved){cacheRefuse();','function putBack(saved){')})).rejects.toThrow();
 });
 test('card-call counts include invalid decimal rows',async()=>{
  const row=await run(64,'append',{invalid:true});
  expect(row.calls).toBe(68);expect(shopFailures([row],[64],['append'])).toEqual([]);
 });
 test('release listeners on a field mounted after activation fail the append write bound',async()=>{
  const editor='function controlEditor(n){if(n._editor)return;n._editor=true;';
  const row=await run(0,'append',{seed:s=>once(s,editor,editor+"n.addEventListener('keyup',()=>controlRelease(n));n.addEventListener('blur',()=>controlRelease(n));")});
  expect(shopFailures([row],[0],['append']).some(f=>f.law==='writes')).toBe(true);
 });
 test('excess parent-link work is refused by its own iteration bound',async()=>{
  const row=await run(64,'edit',{seed:s=>once(s,'for(const link of parents.values()){','for(const link of [...parents.values()].flatMap(link=>Array(64).fill(link))){')});
  expect(shopFailures([row],[64],['edit']).some(f=>f.law==='scopes')).toBe(true);
 });
 test('repeating decoded record retention exceeds the supplied-reply bound',async()=>{
  const row=await run(64,'append',{seed:s=>once(s,'return {value:$retain(row.value,row.decode(parsed))};','return {value:$retain($retain(row.value,row.decode(parsed)),row.decode(parsed))};')});
  expect(shopFailures([row],[64],['append']).some(f=>f.law==='numbers')).toBe(true);
 });
 test('release script time includes decoding and every caused turn',async()=>{
  const versions=[['after',release]];
  if(process.env.EXACT_SHOP_RELEASE_BEFORE)versions.unshift(['before',readFileSync(process.env.EXACT_SHOP_RELEASE_BEFORE,'utf8')]);
  const rows=[];for(const [version,releaseSource]of versions)for(const size of shopSizes)for(const action of shopActions)rows.push({version,...await run(size,action,{releasing:true,releaseSource})});
  const times=rows.map(({version,n,action,ms})=>({version,n,action,ms}));
  console.info('SHOP_RELEASE_MS='+JSON.stringify(times));
  if(process.env.EXACT_SHOP_TIMES)writeFileSync(process.env.EXACT_SHOP_TIMES,JSON.stringify(times,null,2)+'\n');
 },120000);
});
