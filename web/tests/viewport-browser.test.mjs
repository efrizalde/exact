import {beforeAll,afterAll,test,expect} from 'bun:test';
import {readFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureDeadlineMs,fixtureReady} from './support/browser.mjs';
let temp,browser,server,html,streaming=false,holdActivation=false,releaseActivation,holdEnable=null;
function once(s,from,to){if(s.split(from).length!==2)throw Error('viewport seed needs exactly one anchor: '+from);return s.replace(from,to);}
beforeAll(async()=>{
 temp=mkdtempSync(resolve(tmpdir(),'exact-viewport-'));
 server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:async req=>{if(new URL(req.url).pathname.startsWith('/enable/')){if(holdEnable)await holdEnable;return Response.json('ready');}const body=html;if(streaming){const at=body.lastIndexOf('<script>'),encoder=new TextEncoder();let timer,finish;return new Response(new ReadableStream({start(controller){controller.enqueue(encoder.encode(body.slice(0,at)));finish=()=>{if(releaseActivation===finish)releaseActivation=null;controller.enqueue(encoder.encode(body.slice(at)));controller.close();};if(holdActivation)releaseActivation=finish;else timer=setTimeout(finish,200);},cancel(){clearTimeout(timer);if(releaseActivation===finish)releaseActivation=null;}}),{headers:{'content-type':'text/html','cache-control':'no-store'}});}return new Response(body,{headers:{'content-type':'text/html','cache-control':'no-store'}});}});
 const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','viewport','viewport_publication'],{env:{...process.env,EXACT_VIEWPORT_OUTPUT:temp,EXACT_VIEWPORT_ORIGIN:server.url.origin},stdout:'inherit',stderr:'inherit'});
 expect(await child.exited).toBe(0);

 browser=await cdpBrowser();
},120000);
afterAll(async()=>{await browser?.close();server?.stop(true);if(temp)rmSync(temp,{recursive:true,force:true});});
async function page(name,width,check,seed=s=>s,options={}){
 const results=[];for(const variant of [name,name+'-two'])results.push(await onePage(variant,width,check,seed,options));return results;
}

// Keep the initial environment so the seed exercises a stale range after activation.
const staleRange = s => once(s, 'function viewportList(id,key,inputs,compute){',
 'function viewportList(id,key,inputs,compute){inputs=viewportRegions.get("viewport-list:"+id+"|"+key)?.inputs??inputs;');
async function onePage(name,width,check,seed=s=>s,options={}){
 html=seed(readFileSync(resolve(temp,name+'.html'),'utf8'));
 if(options.door)html=exposeDoor(html);
 if(false)html='<!doctype html><html><head><meta name="viewport" content="width=device-width,initial-scale=1"></head><body style="margin:0"><div id="mount" style="width:'+width+'px;height:333px;'+(options.mountStyle||'')+'">'+html+'</div></body></html>';
 const {targetId,sessionId}=await browser.page(),send=(m,p={})=>browser.cdp.send(m,p,sessionId);
 const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
 try{
  await send('Page.enable');await send('Runtime.enable');
  if(options.inject)await send('Page.addScriptToEvaluateOnNewDocument',{source:options.inject});
  if(options.scriptDisabled)await send('Emulation.setScriptExecutionDisabled',{value:true});
  if(options.contrast)await send('Emulation.setEmulatedMedia',contrastMedia(options.contrast));
  if(options.print)await send('Emulation.setEmulatedMedia',{media:'print'});
  if(options.safeArea)await send('Emulation.setSafeAreaInsetsOverride',{insets:options.safeArea});
  await send('Emulation.setDeviceMetricsOverride',{width,height:options.height||600,deviceScaleFactor:1,mobile:false});
  await send('Page.addScriptToEvaluateOnNewDocument',{source:`globalThis.viewportErrors=[];addEventListener('error',e=>viewportErrors.push(e.message));globalThis.viewportSeen=[];globalThis.viewportFirstFrame=null;const sample=()=>{for(const n of document.querySelectorAll('[data-testid=size]'))if(getComputedStyle(n).visibility!=='hidden'){viewportSeen.push(n.textContent);globalThis.viewportFirstFrame??=[n.textContent];}if(document.readyState!=='complete')requestAnimationFrame(sample);};requestAnimationFrame(sample);globalThis.viewportCLS=0;new PerformanceObserver(list=>{for(const e of list.getEntries())if(!e.hadRecentInput)viewportCLS+=e.value;}).observe({type:'layout-shift',buffered:true});`});
  await send('Page.addScriptToEvaluateOnNewDocument',{source:`globalThis.guardAdded=0;globalThis.viewportPaints=[];new MutationObserver(records=>{for(const record of records)for(const node of record.addedNodes)if(node.nodeType===1&&node.matches('style[data-exact-viewport-pending]'))guardAdded++;}).observe(document,{childList:true,subtree:true});const capture=()=>{const content=document.querySelector('[data-testid=content]');if(content&&getComputedStyle(content).visibility==='visible')viewportPaints.push({text:content.textContent,sidebar:document.querySelectorAll('[data-testid=sidebar]').length,at:performance.now()});if(document.readyState!=='complete')requestAnimationFrame(capture);};requestAnimationFrame(capture);`});
  holdActivation=!!(streaming&&options.beforeActivate);
  await send('Page.navigate',{url:server.url.href});
  if(options.beforeActivate)try{await options.beforeActivate(evaluate,send);expect(await evaluate(`document.readyState==='loading'`)).toBe(true);}finally{releaseActivation?.();holdActivation=false;}
  await fixtureReady({evaluate},name,`document.readyState==='complete'`);
  if(!options.scriptDisabled)await frames(evaluate);
  return await check(evaluate,send,name);
 }finally{releaseActivation?.();holdActivation=false;await browser.cdp.send('Target.closeTarget',{targetId});}
}
function exposeDoor(html){return once(html,'platformFirst();',"platformFirst();r.viewportDoor={deliver:complete,capabilities:[platformCapability],get verdict(){return verdict},get latest(){return Array.from(platformLatest.values())},get observation(){return {sequence:platformEntry.sequence,values:resources.filter(row=>row.platform).map(row=>row.value),observed:resources.filter(row=>row.platform).map(row=>row.platform.observed)}}};");}
const frames=e=>e('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');
const visible=`id=>[...document.querySelectorAll('[data-testid="'+id+'"]')].filter(n=>n.getClientRects().length)`;
test('the reduced motion preference updates the declared transition and viewport value together', async () => {
 for (const name of ['motion','motion-dev']) await onePage(name,800,async (evaluate,send) => {
  for (const [value,text,property] of [['reduce','Still','none'],['no-preference','Moving','background-color']]) {
   await send('Emulation.setEmulatedMedia',{features:[{name:'prefers-reduced-motion',value}]});
   await fixtureReady({evaluate},name,`document.querySelector('[data-testid="preference"]').textContent===${JSON.stringify(text)}`);
   expect(await evaluate("getComputedStyle(document.querySelector('[data-testid=action]')).transitionProperty")).toBe(property);
  }
 });
});
const contrastMedia = value => ({features:[{name:'prefers-contrast',value}]});
test('Forma state and optional Badge tints agree before and after activation', async () => {
  const colors = `(() => {
    const labels = [...document.querySelectorAll('div')].filter(n => !n.children.length);
    const fill = n => getComputedStyle(n).backgroundColor;
    return [fill(document.querySelector('[data-testid=swatch]')),
      ...['State','Token','Hex','Default'].map(t => fill(labels.find(n => n.textContent === t).parentElement))];
  })()`;
  const ocean = 'rgb(18, 52, 86)', sky = 'rgb(171, 205, 239)';
  for (const name of ['tints', 'tints-dev']) {
    const snapshot = await onePage(name, 800, evaluate => evaluate(colors), undefined, {scriptDisabled:true});
    const neutral = snapshot[4];
    expect(neutral).not.toBe(ocean);
    expect(neutral).not.toBe(sky);
    expect(snapshot).toEqual([ocean, ocean, neutral, ocean, neutral]);
    await onePage(name, 800, async evaluate => {
      expect(await evaluate('viewportErrors')).toEqual([]);
      expect(await evaluate(colors)).toEqual(snapshot);
      for (const expected of [[sky, sky, sky, neutral, neutral], snapshot]) {
        await evaluate('document.querySelector("button").click()');
        expect(await evaluate(colors)).toEqual(expected);
      }
      expect(await evaluate('viewportErrors')).toEqual([]);
    });
  }
});
test('Badge follows the document contrast preference and preserves literal fills', async () => {
 for (const [name, initial] of [['contrast','no-preference'], ['contrast-dev','custom']]) {
  await onePage(name,800,async (evaluate,send) => {
   expect(await evaluate('guardAdded')).toBe(initial === 'custom' ? 1 : 0);
   const invalid = await evaluate(`document.body.viewportDoor.deliver(document.body.viewportDoor.capabilities[0],
    {kind:'Platform',sequence:999,values:[[0,['high']]]})`);
   expect(invalid).toBe('Shape');
   const queries = ['custom','less','more'].map(value => '(prefers-contrast: '+value+')');
   const active = await evaluate('mediaWork');
   expect(active.registrations.sort()).toEqual([...queries,...queries].sort());
   expect(active.removals.sort()).toEqual(queries);
   let ordinary;
   for (const [index,value] of [initial,'more','less','custom','no-preference'].entries()) {
    if (index) await send('Emulation.setEmulatedMedia',contrastMedia(value));
    await fixtureReady({evaluate},name,`document.querySelector('[data-testid=contrast]').textContent===${JSON.stringify(value)}`);
    const colors = await evaluate(`(() => {
     const reference = document.createElement('div');
     reference.style.cssText = 'background:Highlight;color:HighlightText';
     document.body.append(reference);
     const pair = node => [getComputedStyle(node.parentElement).backgroundColor,getComputedStyle(node).color];
     const highlight = [getComputedStyle(reference).backgroundColor,getComputedStyle(reference).color];
     reference.remove();
     const labels = [...document.querySelectorAll('div')].filter(n => !n.children.length);
     const badge = label => pair(labels.find(n => n.textContent === label));
     return {highlight,roles:['Full','Locked','New'].map(badge),literal:badge('Literal')};
    })()`);
    if (value === 'custom') {
     for (const role of colors.roles) expect(role).toEqual(colors.highlight);
    } else {
     ordinary ??= colors.roles;
     expect(colors.roles).toEqual(ordinary);
     expect(colors.roles[0][0]).toBe('rgb(255, 141, 40)');
     expect(colors.roles).not.toContainEqual(colors.highlight);
    }
    expect(colors.literal[0]).toBe('rgb(255, 149, 0)');
    expect(await evaluate('viewportErrors')).toEqual([]);
   }
   await evaluate("document.body.dispatchEvent(new Event('exact-retire'))");
   expect(await evaluate('mediaWork.removals.sort()')).toEqual(active.registrations);
  }, undefined, {contrast:initial,door:true,inject:mediaProbe('prefers-contrast')});
 }
});
async function cold(name,width,seed){return page(name,width,async e=>{
 const value=await e(`(()=>{const q=${visible};return {content:q('content').map(n=>n.textContent),sidebar:q('sidebar').length,style:q('style').map(n=>getComputedStyle(n).color),size:q('size').map(n=>n.textContent),first:viewportFirstFrame,cls:viewportCLS,errors:viewportErrors};})()`);
 expect(value.errors).toEqual([]);expect(value.cls).toBe(0);
 if(name.startsWith('presence')){expect(value.content).toEqual(['Content']);expect(value.sidebar).toBe(width>=640?1:0);}
 if(name.startsWith('style'))expect(value.style).toEqual([width>=640?'rgb(255, 0, 0)':'rgb(0, 0, 255)']);
 if(name.startsWith('data')){const expected=width+','+(name.includes('embed')?333:600);expect(value.size).toEqual([expected]);expect(value.first).toEqual([expected]);}
 return value;
 },seed);}
let refusedSeeds=0;
async function refuses(check,seed,expected){
 let applied=0,failure;
 try{await check(s=>{const next=seed(s);if(next===s)throw Error('viewport seed changed nothing');applied++;return next;});}catch(error){failure=error;}
 expect(applied).toBeGreaterThan(0);
 expect(failure).toBeDefined();
 const reason=failure.message.replace(/\x1b\[[0-9;]*m/g,'');
 expect(reason).not.toMatch(/viewport seed needs|seed changed nothing|did not become ready|exceptionDetails/);
 if(expected)expect(reason).toMatch(expected);
 console.info('VIEWPORT_SEED_REFUSED='+JSON.stringify({seed:++refusedSeeds,reason:reason.slice(0,700)}));
}

async function layoutAcceptance(seed=s=>s,scrollbar=16){
 for(const name of ['data','data-dev'])await page(name,800,async(e,send)=>{
  expect(await e(`document.querySelector('[data-testid=size]').textContent`)).toBe('800,600');
  await e(`document.head.appendChild(Object.assign(document.createElement('style'),{textContent:'::-webkit-scrollbar{width:${scrollbar}px;height:${scrollbar}px}'}));document.documentElement.style.cssText='overflow:scroll;width:399.5px';dispatchEvent(new Event('resize'));`);await frames(e);
  expect(await e(`document.querySelector('[data-testid=size]').textContent`)).toBe('800,600');
  expect(await e(`document.documentElement.clientHeight<innerHeight`)).toBe(true);
  await send('Emulation.setDeviceMetricsOverride',{width:640,height:480,deviceScaleFactor:1,mobile:false});await frames(e);
  expect(await e(`document.querySelector('[data-testid=size]').textContent`)).toBe('640,480');
  expect(await e('viewportErrors')).toEqual([]);
 },seed);
}
test('layout viewport includes classic scrollbars and ignores document CSS widths',async()=>{await layoutAcceptance();},60000);
test('content-box measurement seed fails the same viewport acceptance',async()=>{
 await refuses(layoutAcceptance,s=>once(s,'read:()=>[Math.round(innerWidth),Math.round(innerHeight)]','read:()=>[document.documentElement.clientWidth,document.documentElement.clientHeight]'));
 await expect(layoutAcceptance(s=>s,0)).rejects.toThrow();
},60000);
const lifetimeProbe=`globalThis.viewportListeners=[];const add=globalThis.addEventListener,remove=globalThis.removeEventListener;globalThis.addEventListener=function(type,callback,...rest){if(['resize','scroll','orientationchange','geometrychange','change'].includes(type))viewportListeners.push({type,callback,live:true});return add.call(this,type,callback,...rest);};globalThis.removeEventListener=function(type,callback,...rest){for(const row of viewportListeners)if(row.type===type&&row.callback===callback)row.live=false;return remove.call(this,type,callback,...rest);};globalThis.liveViewportListeners=()=>viewportListeners.filter(v=>v.live).map(v=>v.type);globalThis.viewportSamplesProbe=0;`;
async function lifetimeAcceptance(seed=s=>s){
 for(const name of ['data','data-dev'])await page(name,630,async e=>{
  expect(await e('liveViewportListeners()')).toEqual(['resize']);
  await e(`globalThis.sampleBase=viewportSamplesProbe;dispatchEvent(new Event('resize'));dispatchEvent(new Event('resize'));`);await frames(e);
  expect(await e('viewportSamplesProbe-sampleBase')).toBe(1);
  await e('globalThis.sampleBase=viewportSamplesProbe');await frames(e);await frames(e);
  expect(await e('viewportSamplesProbe-sampleBase')).toBe(0);
  await e(`dispatchEvent(new PageTransitionEvent('pageshow',{persisted:true}));`);await frames(e);
  expect(await e('viewportSamplesProbe-sampleBase')).toBe(1);
  const published=await e('document.body.viewportDoor.observation');
  await e(`dispatchEvent(new Event('resize'));document.body.dispatchEvent(new Event('exact-retire'));globalThis.sampleBase=viewportSamplesProbe;`);await frames(e);
  expect(await e('viewportSamplesProbe-sampleBase')).toBe(0);
  expect(await e('liveViewportListeners()')).toEqual([]);
  expect(await e(`document.body.viewportDoor.deliver(document.body.viewportDoor.capabilities[0],{kind:'Platform',sequence:999,values:[[0,[900,600]]]})`)).toBe('OwnerGone');
  expect(await e('document.body.viewportDoor.observation')).toEqual(published);
  expect(await e('viewportErrors')).toEqual([]);
 },s=>once(seed(s),'function platformRead(row){','function platformRead(row){viewportSamplesProbe++;'),{door:true,inject:lifetimeProbe});
}
test('one resize subscription coalesces frames, stays idle, restores and retires',async()=>{await lifetimeAcceptance();},60000);
test('a leaked subscription and a lost final sample fail lifecycle acceptance',async()=>{
 for(const seed of [s=>once(s,"removeEventListener('resize',platformChanged);","void 0;"),s=>once(s,'platformFrame=requestAnimationFrame(()=>platformSample())','platformFrame=requestAnimationFrame(()=>{})')])await refuses(lifetimeAcceptance,seed);
},60000);
async function duringCommitAcceptance(seed=s=>s){
 for(const name of ['data','data-dev'])await page(name,630,async e=>{
  await e(`globalThis.beforeTurns=document.body.turnWork?.turns;globalThis.resizeOnCommit=true;document.querySelector('[data-testid=add]').click();`);await frames(e);
  expect(await e(`document.querySelector('[data-testid=size]').textContent`)).toBe('902,600');
  if(name.startsWith('data-dev'))expect(await e('document.body.turnWork.turns-beforeTurns')).toBe(2);
  expect(await e('viewportErrors')).toEqual([]);
 },s=>once(seed(s),'function commitView(){',`function commitView(){if(globalThis.resizeOnCommit){resizeOnCommit=false;Object.defineProperty(globalThis,'innerWidth',{configurable:true,value:901});dispatchEvent(new Event('resize'));Object.defineProperty(globalThis,'innerWidth',{configurable:true,value:902});dispatchEvent(new Event('resize'));}`));
}
test('two resizes during a commit deliver the final size in one following turn',async()=>{await duringCommitAcceptance();},60000);
test('discarding events during a commit fails final-value acceptance',async()=>{
 await refuses(duringCommitAcceptance,s=>once(s,'function platformChanged(){','function platformChanged(){if(globalThis.resizeOnCommit===false)return;'));
},60000);
async function adoptionAcceptance(seed=s=>s){
 for(const name of ['ratio','ratio-dev'])await page(name,800,async e=>{
  expect(await e('globalThis.adoptionInput')).toEqual([[390]]);
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e(`globalThis.adoptedRatio`)).toBe(String(100/390));
  expect(await e(`document.querySelector('[data-testid=ratio]').textContent`)).toBe('0.125');
  expect(await e('document.body.viewportDoor.verdict')).toBe('Accepted');
 },s=>once(seed(s),'adopt(r,view());',`globalThis.adoptionInput=resources.filter(row=>row.platform).map(row=>row.value);adopt(r,view());globalThis.adoptedRatio=r.querySelector('[data-testid=ratio]').textContent;`),{door:true});
}
test('adoption uses the baked nonzero size and the first measured turn enters the door',async()=>{await adoptionAcceptance();},60000);
test('zero-size adoption seed fails the same ratio acceptance',async()=>{
 await refuses(adoptionAcceptance,s=>once(s,'adopt(r,view());',"for(const row of resources)if(row.platform)row.value=row.value.map(()=>0);adopt(r,view());"));
},60000);
async function observationAcceptance(seed=s=>s){
 for(const name of ['refused','refused-dev'])await page(name,480,async(e,send)=>{
  const before=await e('document.body.viewportDoor.observation');
  const turns=await e('document.body.turnWork?.turns');
  for(const width of [640,641,642]){
   await send('Emulation.setDeviceMetricsOverride',{width,height:600,deviceScaleFactor:1,mobile:false});await frames(e);
   expect(await e('document.body.viewportDoor.verdict')).toBe('CommitRefused');
   expect(await e('document.body.viewportDoor.observation')).toEqual(before);
  }
  if(name==='refused-dev')expect(await e('document.body.turnWork.turns')).toBe(turns+1);
  await e(`document.querySelector('[data-testid=fix]').click()`);
  expect(await e('document.body.viewportDoor.verdict')).toBe('Accepted');
  expect(await e(`document.querySelector('[data-testid=class]').textContent`)).toBe('Wide');
  const after=await e('document.body.viewportDoor.observation');
  expect(after.sequence).toBeGreaterThan(before.sequence);
  expect(after.values).toEqual([[642]]);expect(after.observed).toEqual([[642]]);
 },seed,{door:true});
}
test('refused observations roll back every published record and repair without another resize',async()=>{await observationAcceptance();},60000);
test('shared rollback records, early sequences and per-pixel refusal retries fail observation acceptance',async()=>{
 for(const seed of [
  s=>once(s,'platform:{...r.platform}','platform:r.platform'),
  s=>once(s,'platformSequence=Math.max(platformSequence,reply.sequence);','resources[platformRows[0]].platform.sequence=reply.sequence;platformSequence=Math.max(platformSequence,reply.sequence);'),
  s=>once(s,'platformAttempted.get(index)','row.platform.key(row.platform.observed)'),
 ])await refuses(observationAcceptance,seed);
},60000);
async function leafAcceptance(seed=s=>s){
 for(const size of [8,64])for(const suffix of ['', '-dev'])await page('leaf-'+size+suffix,800,async(e,send)=>{
  expect(await e('viewportErrors')).toEqual([]);
  await e(`globalThis.firstRow=document.querySelector('[data-testid=retained]');globalThis.foreign=document.createElement('aside');foreign.textContent='Host';const start=firstRow.previousSibling;if(start?.nodeType!==Node.COMMENT_NODE)throw Error('list range missing');start.before(foreign);document.querySelector('[data-testid=edit]').click();`);
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e('document.body.viewportDoor.verdict')).toBe('Accepted');
  expect(await e(`document.querySelector('[data-testid=label]').textContent`)).toBe('After');
  expect(await e(`Array.from(document.querySelectorAll('[data-testid=retained]'),n=>n.textContent)`)).toEqual(Array(size).fill('After'));
  expect(await e(`foreign.isConnected&&foreign.compareDocumentPosition(firstRow)===Node.DOCUMENT_POSITION_FOLLOWING&&firstRow===document.querySelector('[data-testid=retained]')`)).toBe(true);
  const before=await e('({...primitiveWork})'),scans=await e('document.body.turnWork?.domScans');
  await send('Emulation.setDeviceMetricsOverride',{width:480,height:600,deviceScaleFactor:1,mobile:false});await frames(e);
  expect(await e(`foreign.compareDocumentPosition(firstRow)===Node.DOCUMENT_POSITION_FOLLOWING`)).toBe(true);
  const after=await e('({...primitiveWork})');
  expect(Object.fromEntries(Object.keys(before).map(key=>[key,after[key]-before[key]]))).toEqual({turns:1,bindings:2,rows:0,samples:1,writes:2});
  if(scans!==undefined)expect(await e('document.body.turnWork.domScans')-scans).toBeLessThanOrEqual(2*7+1);
 },s=>countPrimitives(seed(s)),{door:true,inject:primitiveProbe});
}
test('scalar leaf edits compose with retained ranges and a foreign preceding node',async()=>{await leafAcceptance();},60000);
test('dropping a retained range input fails the same scalar edit acceptance',async()=>{
 await refuses(leafAcceptance,staleRange);
},60000);

async function paintAcceptance(kind,seed=s=>s){
 const name=kind==='refused'?'refused':kind==='agree'||kind==='differ'?'presence':'data';
 const width=kind==='agree'?480:960;
 streaming=true;
 try {await page(name,width,async e=>{
  if(kind==='agree'){
   expect(await e('guardAdded')).toBe(0);
   expect(await e(`viewportPaints.some(frame=>frame.at<activationAt&&frame.sidebar===0)`)).toBe(true);
   expect(await e(`performance.getEntriesByType('paint').find(p=>p.name==='first-contentful-paint').startTime<activationAt`)).toBe(true);
  }else if(kind==='differ'){
   expect(await e('guardAdded')).toBe(1);
   expect(await e('viewportPaints.length')).toBeGreaterThan(0);
   expect(await e('viewportPaints.every(frame=>frame.sidebar===1)')).toBe(true);
   expect(await e('viewportCLS')).toBe(0);
  }else {
   if(kind==='missing')await e('new Promise(resolve=>setTimeout(resolve,1100))');
   if(kind==='print')expect(await e(`viewportSeen.includes('390,844')`)).toBe(true);
   if(kind==='noscript')expect(await e(`document.querySelector('[data-testid=size]').textContent`)).toBe('390,844');
   expect(await e(`getComputedStyle(document.body).visibility`)).toBe('visible');
   expect(await e(`getComputedStyle(document.querySelector('[data-testid=${kind==='refused'?'fix':'count'}]')).visibility`)).toBe('visible');
   if(kind==='refused')expect(await e('document.body.viewportDoor.verdict')).toBe('CommitRefused');
  }
  expect(await e(`document.querySelectorAll('style[data-exact-viewport-pending]').length`)).toBe(0);
 },s=>{
  s=seed(s);
  if(kind==='missing')return s.slice(0,s.lastIndexOf('<script>'));
  if(kind==='error')return once(s,'const r=document.currentScript.parentElement;',"const r=document.currentScript.parentElement;throw Error('activation seed');");
  return once(s,'adopt(r,view());', 'globalThis.activationAt=performance.now();adopt(r,view());');
 },{door:kind==='refused',scriptDisabled:kind==='noscript',print:kind==='print'});
 }finally{streaming=false;}
}
test('equal comparison answers paint the snapshot without a guard or delayed first contentful paint',async()=>{await paintAcceptance('agree');},60000);
test('different comparison answers never paint the baked arm and have zero activation shift',async()=>{await paintAcceptance('differ');},60000);
test('the mount is revealed after refusal, activation error, missing activation, without script and in print',async()=>{
 for(const kind of ['refused','error','missing','noscript','print'])await paintAcceptance(kind);
},60000);
test('paint, reveal, fallback, print and guard-removal seeds fail their unchanged checks',async()=>{
 const seeds=[
  ['agree',s=>once(s,'if((v[0]>=640)!==false)document.head.append(guard);','if(true)document.head.append(guard);')],
  ['differ',s=>once(s,'visibility:hidden!important','visibility:visible!important')],
  ['refused',s=>once(once(s,"r._viewportReveal?.();addEventListener('resize',platformChanged);","addEventListener('resize',platformChanged);"),'platformFirst();r._viewportReveal?.();','platformFirst();')],
  ['error',s=>once(s,"addEventListener('error',reveal);",'')],
  ['missing',s=>once(s,'timer=setTimeout(reveal,1000)','timer=setTimeout(()=>{},1000)')],
  ['noscript',s=>s.replace('<body>','<body style="visibility:hidden">')],
  ['print',s=>once(s,'@media screen{body,body *','@media all{body,body *')],
  ['differ',s=>once(s,'reveal=()=>{guard.remove();','reveal=()=>{void guard;')],
 ];
 for(const [kind,seed]of seeds)await refuses(s=>paintAcceptance(kind,s),seed);
},60000);
const primitiveProbe=`globalThis.primitiveWork={turns:0,bindings:0,rows:0,samples:0,writes:0};for(const [proto,name]of [[CharacterData.prototype,'data'],[Node.prototype,'textContent']]){const descriptor=Object.getOwnPropertyDescriptor(proto,name);Object.defineProperty(proto,name,{...descriptor,set(value){if(this.isConnected&&document.body?.contains(this))primitiveWork.writes++;return descriptor.set.call(this,value);}});}for(const [proto,name]of [[Element.prototype,'setAttribute'],[Node.prototype,'insertBefore'],[Element.prototype,'remove'],[CharacterData.prototype,'remove']]){const original=proto[name];proto[name]=function(...args){if(this.isConnected&&document.body?.contains(this))primitiveWork.writes++;return original.apply(this,args);};}`;
function countPrimitives(s){
 s=once(s,'function turn(body){','function turn(body){primitiveWork.turns++;');
 s=once(s,'function kept(id,key,inputs,compute,site){','function kept(id,key,inputs,compute,site){const uncounted=compute;compute=(...args)=>{if(id.startsWith("binding:"))primitiveWork.bindings++;return uncounted(...args);};');
 s=once(s,'rows.flatMap(v=>{','rows.flatMap(v=>{primitiveWork.rows++;');
 return once(s,'function platformRead(row){','function platformRead(row){primitiveWork.samples++;');
}
async function costAcceptance(seed=s=>s){
 const results=[];
 for(const size of [8,64])for(const release of [false,true])await page('work-'+size+(release?'-release':''),630,async(e,send,variant)=>{
  const startup=await e('({...primitiveWork,ms:performance.now()})');
  expect(startup.rows).toBeLessThanOrEqual(2*size);expect(startup.bindings).toBeLessThanOrEqual(4*size+32);expect(startup.turns).toBe(1);expect(startup.writes).toBeLessThanOrEqual(20*size+64);
  const rows=[],scanBase=await e('document.body.turnWork?{patch:document.body.turnWork.patchRows,scans:document.body.turnWork.domScans}:null');
  for(const width of [631,639,640,641,720,799,800,801]){
   const before=await e('({...primitiveWork})'),start=performance.now();
   await send('Emulation.setDeviceMetricsOverride',{width,height:600,deviceScaleFactor:1,mobile:false});await frames(e);
   const after=await e('({...primitiveWork})'),crossing=width===640||width===800;
   const delta=Object.fromEntries(Object.keys(before).map(key=>[key,after[key]-before[key]]));
   const scans=await e('document.body.turnWork?{patch:document.body.turnWork.patchRows,scans:document.body.turnWork.domScans}:null');
   if(scans){const prior=rows.at(-1)?.scans||scanBase;expect(scans.patch-prior.patch).toBeLessThanOrEqual(crossing?12:0);expect(scans.scans-prior.scans).toBeLessThanOrEqual(crossing?2*5:0);}
   rows.push({width,...delta,scans,ms:performance.now()-start});
   expect(delta).toEqual({turns:crossing?1:0,bindings:crossing?2:0,rows:0,samples:1,writes:crossing?1:0});
  }
  const before=await e('({...primitiveWork})');await frames(e);await frames(e);
  expect(await e('({...primitiveWork})')).toEqual(before);
  expect(await e(`document.querySelector('[data-testid=class]').textContent+','+document.querySelector('[data-testid=second]').textContent`)).toBe('Wide,Large');
  expect(await e('viewportErrors')).toEqual([]);
  results.push({size,release,roots:variant.endsWith('-two')?2:1,startup,rows});
 },s=>countPrimitives(seed(s)),{inject:primitiveProbe});
 console.info('VIEWPORT_COST='+JSON.stringify(results));
}
test('crossings cost one turn, two changed bindings, one DOM write and zero retained row visits',async()=>{await costAcceptance();},60000);
test('per-frame sampling, retained-row walking, duplicate turns and extra DOM writes exceed the same law',async()=>{
 const seeds=[
  s=>once(s,'function platformSample(first=false){platformFrame=null;','function platformSample(first=false){platformFrame=null;platformChanged();'),
  s=>once(s,"const value=kept('viewport-list:'+id,key,inputs,compute)","const value=(bindingCache.delete(identity),kept('viewport-list:'+id,key,inputs,compute))"),
  s=>once(s,'return turn(()=>{});','const result=turn(()=>{});turn(()=>{});return result;'),
  s=>once(s,'node._text.data=value;','node._text.data=value;node._text.data=value;'),
  s=>once(s,'function viewportOld(parent){',"function viewportOld(parent){for(const ignored of parent.children||[])$work.domScans++;"),
 ];
 for(const seed of seeds)await refuses(costAcceptance,seed);
},60000);
async function refusedCostAcceptance(seed=s=>s){
 for(const size of [8,64])for(const release of [false,true])await page('refused-list-'+size+(release?'-release':''),480,async(e,send)=>{
  const before=await e('({...primitiveWork})'),start=performance.now();
  for(const width of [640,641,642]){await send('Emulation.setDeviceMetricsOverride',{width,height:600,deviceScaleFactor:1,mobile:false});await frames(e);}
  const after=await e('({...primitiveWork})');
  expect(after.turns-before.turns).toBe(1);expect(after.rows-before.rows).toBe(0);expect(after.writes-before.writes).toBe(0);expect(after.bindings-before.bindings).toBeLessThanOrEqual(2);
  console.info('VIEWPORT_REFUSAL_COST='+JSON.stringify({size,release,turns:after.turns-before.turns,rows:after.rows-before.rows,bindings:after.bindings-before.bindings,writes:after.writes-before.writes,ms:performance.now()-start}));
  await e(`document.querySelector('[data-testid=fix]').click()`);
  expect(await e(`document.querySelector('[data-testid=class]').textContent`)).toBe('Wide');
  expect(await e(`document.querySelectorAll('[data-testid=retained]').length`)).toBe(size);
 },s=>countPrimitives(seed(s)),{inject:primitiveProbe});
}
test('a refused crossing attempts once and visits no retained row at either size',async()=>{await refusedCostAcceptance();},60000);
test('discarding retained ranges on refusal fails the same attempted-publication law',async()=>{
 await refuses(refusedCostAcceptance,s=>once(s,'function viewportRollback(){','function viewportRollback(){viewportRegions.clear();'));
},60000);
test('gated viewport resources settle after size and real request inputs',async()=>{
 for(const name of ['gated','gated-dev','keyed-gate','keyed-gate-dev'])await page(name,800,async(e,send,variant)=>{
  await fixtureReady({evaluate:e},variant,`document.querySelector('[data-testid=measured]').textContent==='800'||viewportErrors.length>0`);
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e(`document.querySelector('[data-testid=measured]').textContent`)).toBe('800');
  await send('Emulation.setDeviceMetricsOverride',{width:960,height:600,deviceScaleFactor:1,mobile:false});await frames(e);
  expect(await e(`document.querySelector('[data-testid=measured]').textContent`)).toBe('960');
 },s=>s);
},60000);
test('gated viewport resources deliver resizes back to the pre-gate width',async()=>{
 for(const name of ['keyed-gate','keyed-gate-dev']){
  let release;
  holdEnable=new Promise(resolve=>{release=resolve;});
  try{
   await onePage(name,800,async(e,send)=>{
    await send('Emulation.setDeviceMetricsOverride',{width:480,height:600,deviceScaleFactor:1,mobile:false});
    await frames(e);
    release();
    await fixtureReady({evaluate:e},name+' opens at 480',`document.querySelector('[data-testid=measured]').textContent==='480'||viewportErrors.length>0`);
    expect(await e('viewportErrors')).toEqual([]);
    await send('Emulation.setDeviceMetricsOverride',{width:800,height:600,deviceScaleFactor:1,mobile:false});
    await frames(e);
    expect(await e(`document.querySelector('[data-testid=measured]').textContent`)).toBe('800');
   },s=>s);
  }finally{release?.();holdEnable=null;}
 }
},60000);
async function removeUnpinnedRow(seed=s=>s) {
 await page('keyed-removal',800,async e=>{
  expect(await e(`document.querySelector('[data-testid=measured]').textContent`)).toBe('800');
  expect(await e(`document.querySelectorAll('[data-testid=removable][data-k]').length`)).toBe(1);
  await e(`document.querySelector('[data-testid=hide]').click()`);
  expect(await e('JSON.stringify(viewportErrors)'), 'keyed removal errors').toBe('[]');
  expect(await e(`document.querySelectorAll('[data-testid=removable]').length`)).toBe(0);
 },seed);
}
test('release viewport without window pins removes a keyed row',async()=>{
 await removeUnpinnedRow(html=>{
  expect(html).not.toContain('dropPins(');
  return html;
 });
 await refuses(removeUnpinnedRow,html=>once(html,'node.remove();old.delete(key);',
  "if(node.dataset.testid==='removable')try{dropPins(node)}catch(error){viewportErrors.push(error.message);throw error}node.remove();old.delete(key);"),
  /dropPins is not defined/);
},60000);
test('displayed dimensions compare actual sizes and never paint baked numbers',async()=>{
 streaming=true;
 try{for(const name of ['data','data-dev'])await page(name,480,async e=>{
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e('guardAdded')).toBe(1);
  expect(await e('viewportSeen.length')).toBeGreaterThan(0);
  expect(await e(`viewportSeen.every(size=>size==='480,600')`)).toBe(true);
  expect(await e('viewportCLS')).toBe(0);
 });}finally{streaming=false;}
},60000);
test('using a foreign sibling as the range cursor fails the same scalar and crossing check',async()=>{
 await refuses(leafAcceptance,s=>once(s,'while(node&&node!==parent.end&&!node._viewportEdge&&!node.dataset?.k)','while(false)'));
},60000);

async function rowAdoptionAcceptance(seed=s=>s,focus=false,nested=false,foreignTag='aside'){
 streaming=true;
 try {for(const size of [8,64])for(const suffix of ['', '-dev'])await page('adopt-'+(nested?'nested-':'')+size+suffix,480,async e=>{
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e(`originalRow===document.querySelector('[data-testid=adopt-row]')`)).toBe(true);
  expect(await e('originalRow.value')).toBe('Draft before activation');
  expect(await e('adoptionWork.created')).toBe(0);
  if(focus){expect(await e('adoptionWork.moves')).toBe(0);expect(await e('document.activeElement===originalRow')).toBe(true);expect(await e('hostAside.isConnected')).toBe(true);}
 },seed,{inject:`globalThis.adoptionWork={created:0,moves:0};const create=document.createElement.bind(document);document.createElement=(tag,...args)=>{if(tag==='input')adoptionWork.created++;return create(tag,...args);};const insert=Node.prototype.insertBefore;Node.prototype.insertBefore=function(node,before){if(node.isConnected&&node.nodeType===1){adoptionWork.moves++;(adoptionWork.moved??=[]).push(node.tagName+':'+node.dataset.k);}return insert.call(this,node,before);};`,beforeActivate:async(e,send)=>{
  await fixtureReady({evaluate:e},'streamed rows',`document.querySelectorAll('[data-testid=adopt-row]').length===${size}`);
  await e(`globalThis.originalRow=document.querySelector('[data-testid=adopt-row]');originalRow.focus();`);
  expect(await e('document.activeElement===originalRow')).toBe(true);
  await send('Input.insertText',{text:'Draft before activation'});
  if(focus)await e(`globalThis.hostAside=document.createElement(${JSON.stringify(foreignTag)});hostAside.textContent='Host';originalRow.before(hostAside);adoptionWork.created=0;`);
 }});}finally{streaming=false;}
}
test('streamed list adoption keeps the original drafted input and creates zero rows',async()=>{await rowAdoptionAcceptance();},60000);
test('returning before adoption fails the same node and row count acceptance',async()=>{
 await refuses(rowAdoptionAcceptance,s=>once(s,'function adopt(parent,rows){','function adopt(parent,rows){return;'));
},60000);
test('initial ranges move zero rows and keep focus and unkeyed host children',async()=>{await rowAdoptionAcceptance(s=>s,true);},60000);
test('moving adopted rows or collecting unkeyed children fails the same focus acceptance',async()=>{
 for(const seed of [
  s=>once(s,"parent.insertBefore(end,last?last.nextSibling:cursor);","parent.insertBefore(end,first||cursor);"),
  s=>once(s,"if(!node.dataset.k)continue;",""),
 ])await refuses(s=>rowAdoptionAcceptance(s,true),seed);
},60000);

async function integerAcceptance(seed=s=>s){
 for(const name of ['data','data-dev'])await page(name,480,async e=>{
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e(`document.querySelector('[data-testid=size]').textContent`)).toBe('640,600');
  expect(await e('document.body.viewportDoor.verdict')).toBe('Accepted');
  const published=await e('document.body.viewportDoor.observation');
  expect(await e(`document.body.viewportDoor.deliver(document.body.viewportDoor.capabilities[0],{kind:'Platform',sequence:999,values:[[0,[639.5,600]]]})`)).toBe('Shape');
  expect(await e('document.body.viewportDoor.observation')).toEqual(published);
  await e(`Object.defineProperty(window,'innerWidth',{configurable:true,value:NaN});dispatchEvent(new Event('resize'));`);await frames(e);
  expect(await e('document.body.viewportDoor.latest')).toEqual([[640,600]]);
  await e(`document.querySelector('button').click()`);
  expect(await e(`document.querySelector('[data-testid=size]').textContent`)).toBe('640,600');
  expect(await e('document.body.viewportDoor.verdict')).toBe('Accepted');
 },seed,{door:true,inject:`Object.defineProperty(window,'innerWidth',{configurable:true,value:639.5});`});
}
test('fractional dimensions activate as integers and invalid samples never enter replay',async()=>{await integerAcceptance();},60000);
test('unrounded and unvalidated samples fail the same integer and replay acceptance',async()=>{
 const sample='if(!first&&equal(value,platformLatest.get(index)))return;';
 for(const seed of [s=>once(s,'read:()=>[Math.round(innerWidth),Math.round(innerHeight)]','read:()=>[innerWidth,Math.round(innerHeight)]'),s=>once(s,sample+'if(row.platform.valid(value)){',sample+'{')])await refuses(integerAcceptance,seed);
},60000);

async function fieldPaintAcceptance(seed=s=>s,kinds=['fields','document','derive','local','param'],width=480){
 streaming=true;
 try {for(const kind of kinds)for(const suffix of ['', '-dev'])await page('paint-'+kind+suffix,width,async e=>{
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e('guardAdded')).toBe(0);
  expect(await e('viewportPaints.length')).toBeGreaterThan(0);
  expect(await e(`performance.getEntriesByType('paint').find(p=>p.name==='first-contentful-paint').startTime<activationAt`)).toBe(true);
 },s=>once(seed(s),'adopt(r,view());','globalThis.activationAt=performance.now();adopt(r,view());'),{height:844});}finally{streaming=false;}
}
for(const kind of ['fields','document','derive','local','param'])test('first paint compares '+kind+' without hiding equal answers',async()=>{await fieldPaintAcceptance(s=>s,[kind]);},60000);
test('whole-width paint classification fails each equal-answer acceptance',async()=>{
 for(const kind of ['fields','document','derive','local','param'])await refuses(seed=>fieldPaintAcceptance(seed,[kind]),s=>once(s,'if((v[0]>=640)!==false'+(kind==='fields'?'||v[1]!==844':'')+')document.head.append(guard);','if(v[0]!==390)document.head.append(guard);'));
},60000);

async function earlyResizeAcceptance(seed=s=>s){
 streaming=true;
 try {for(const name of ['presence','presence-dev'])await page(name,480,async e=>{
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e('liveViewportListeners()')).toEqual(['resize']);
  expect(await e('maximumResizeListeners')).toBe(1);
  expect(await e(`document.querySelectorAll('[data-testid=sidebar]').length`)).toBe(1);
  expect(await e(`viewportPaints.filter(frame=>frame.at>=resizedAt).every(frame=>frame.sidebar===1)`)).toBe(true);
 },s=>once(seed(s),'const check=()=>{',"const check=()=>{if(document.querySelector('[data-testid=content]'))globalThis.resizedAt=performance.now();"),{inject:lifetimeProbe+`globalThis.maximumResizeListeners=0;const register=globalThis.addEventListener;globalThis.addEventListener=function(...args){const value=register.apply(this,args);maximumResizeListeners=Math.max(maximumResizeListeners,liveViewportListeners().filter(type=>type==='resize').length);return value;};`,beforeActivate:async(e,send)=>{
  await fixtureReady({evaluate:e},'preactivation content',`!!document.querySelector('[data-testid=content]')`);
  await send('Emulation.setDeviceMetricsOverride',{width:960,height:600,deviceScaleFactor:1,mobile:false});await frames(e);
  expect(await e(`document.readyState!=='complete'`)).toBe(true);
  expect(await e(`getComputedStyle(document.querySelector('[data-testid=content]')).visibility`)).toBe('hidden');
  expect(await e('liveViewportListeners()')).toEqual(['resize']);
 }});}finally{streaming=false;}
}
test('resize before activation guards the baked arm and transfers its single listener',async()=>{await earlyResizeAcceptance();},60000);
test('a fixed guard and overlapping listeners fail the same early-resize acceptance',async()=>{
 for(const seed of [s=>once(s,"addEventListener('resize',check);",''),s=>once(s,"r._viewportReveal?.();addEventListener('resize',platformChanged);","addEventListener('resize',platformChanged);")])await refuses(earlyResizeAcceptance,seed);
},60000);

async function refusedLeafAcceptance(seed=s=>s){
 for(const size of [8,64])for(const suffix of ['', '-dev'])await page('refused-leaf-'+size+suffix,480,async(e,send)=>{
  await e(`globalThis.retainedNodes=Array.from(document.querySelectorAll('[data-testid=retained]'));`);
  const before=await e('({...primitiveWork})');await e('globalThis.beforeWrites=primitiveWork.writes');
  await send('Emulation.setDeviceMetricsOverride',{width:800,height:600,deviceScaleFactor:1,mobile:false});await frames(e);
  expect(await e('document.body.viewportDoor.verdict')).toBe('CommitRefused');
  expect(await e(`retainedNodes.every(node=>node.isConnected&&node.textContent==='Before')`)).toBe(true);
  expect(await e('primitiveWork.writes-beforeWrites'),).toBe(0);
  const start=await e('({...primitiveWork})'),at=performance.now();
  await e(`document.querySelector('[data-testid=fix]').click()`);
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e('document.body.viewportDoor.verdict')).toBe('Accepted');
  expect(await e(`Array.from(document.querySelectorAll('[data-testid=retained]'),node=>node.textContent)`)).toEqual(Array(size).fill('After'));
  expect(await e(`retainedNodes.every((node,i)=>node===document.querySelectorAll('[data-testid=retained]')[i])`)).toBe(true);
  const after=await e('({...primitiveWork})');
  expect(after.turns-start.turns).toBe(1);expect(after.rows-start.rows).toBeLessThanOrEqual(size);expect(after.bindings-start.bindings).toBeLessThanOrEqual(size+4);expect(after.writes-start.writes).toBe(size+1);
  console.info('VIEWPORT_REPAIR_COST='+JSON.stringify({size,suffix,rows:after.rows-start.rows,bindings:after.bindings-start.bindings,writes:after.writes-start.writes,ms:performance.now()-at}));
 },s=>countPrimitives(seed(s)),{door:true,inject:primitiveProbe});
}
test('a refused crossing leaves retained rows responsive to the repairing scalar action',async()=>{await refusedLeafAcceptance();},60000);
test('stale retained range inputs fail the same refused-crossing repair acceptance',async()=>{
 await refuses(refusedLeafAcceptance,staleRange);
},60000);

test('nested initial ranges preserve draft and focus with zero moves at both sizes',async()=>{await rowAdoptionAcceptance(s=>s,true,true);},60000);
async function fractionalPaintAcceptance(seed=s=>s){
 streaming=true;
 try {for(const name of ['presence','presence-dev'])await page(name,480,async e=>{
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e('guardAdded')).toBe(1);
  expect(await e('viewportPaints.length')).toBeGreaterThan(0);
  expect(await e('viewportPaints.every(frame=>frame.sidebar===1)')).toBe(true);
 },seed,{inject:`Object.defineProperty(window,'innerWidth',{configurable:true,value:639.5});`});}finally{streaming=false;}
}
test('first paint classifies a fractional dimension only after rounding and validation',async()=>{await fractionalPaintAcceptance();},60000);
test('an unrounded guard fails the same fractional first-paint acceptance',async()=>{
 await refuses(fractionalPaintAcceptance,s=>once(s,'const v=[Math.round(innerWidth)];','const v=[innerWidth];'));
},60000);
async function guardCostAcceptance(seed=s=>s){
 streaming=true;
 try{for(const size of [8,64])for(const suffix of ['', '-dev'])await page('adopt-'+size+suffix,480,async e=>{
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e('guardWork.checks')).toBe(9);
  expect(await e('guardWork.reads')).toBe(10);
  expect(await e(`guardRows.every((node,i)=>node===document.querySelectorAll('[data-testid=adopt-row]')[i])`)).toBe(true);
 },s=>once(seed(s),'const check=()=>{','const check=()=>{guardWork.checks++;'),{inject:`globalThis.guardWork={checks:0,reads:0};const width=Object.getOwnPropertyDescriptor(window,'innerWidth');Object.defineProperty(window,'innerWidth',{...width,get(){guardWork.reads++;return width.get.call(window);}});`,beforeActivate:async(e,send)=>{
  await fixtureReady({evaluate:e},'guard workload',`document.querySelectorAll('[data-testid=adopt-row]').length===${size}`);
  await e(`globalThis.guardRows=Array.from(document.querySelectorAll('[data-testid=adopt-row]'));`);
  const at=performance.now();await send('Emulation.setDeviceMetricsOverride',{width:960,height:600,deviceScaleFactor:1,mobile:false});await frames(e);
  await e(`for(let i=0;i<7;i++)dispatchEvent(new Event('resize'));`);
  expect(await e('guardWork')).toEqual({checks:9,reads:9});
  console.info('VIEWPORT_GUARD_COST='+JSON.stringify({size,suffix,events:8,checks:9,reads:9,ms:performance.now()-at}));
 }});}finally{streaming=false;}
}
test('eight preactivation resizes cost nine guard evaluations at eight and sixty-four rows',async()=>{await guardCostAcceptance();},60000);
test('repeating a guard evaluation exceeds its unchanged count law',async()=>{
 await refuses(guardCostAcceptance,s=>once(s,'check();document.currentScript.remove();','check();check();document.currentScript.remove();'));
},60000);

async function routedPaintAcceptance(seed=s=>s){
 streaming=true;
 try{for(const name of ['paint-navigate','paint-navigate-dev'])await page(name,960,async e=>{
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e('guardAdded')).toBe(1);
  expect(await e('viewportPaints.length')).toBeGreaterThan(0);
  expect(await e(`viewportPaints.every(frame=>frame.text==='Wide')`)).toBe(true);
 },seed);}finally{streaming=false;}
}
test('routed input attachment retains the first-paint guard before different answers',async()=>{await routedPaintAcceptance();},60000);
test('a missing routed guard fails its streamed different-answer acceptance',async()=>{
 await refuses(routedPaintAcceptance,s=>once(s,'visibility:hidden!important','visibility:visible!important'));
},60000);

async function invalidPaintAcceptance(seed=s=>s){
 streaming=true;
 try {for(const name of ['data','data-dev'])await page(name,480,async e=>{
  expect(await e('guardAdded')).toBe(0);
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e('document.body.viewportDoor.verdict')).toBe('Accepted');
  expect(await e(`document.querySelector('[data-testid=size]').textContent`)).toBe('390,844');
  await e(`document.querySelector('button').click();Object.defineProperty(window,'innerWidth',{configurable:true,value:640});dispatchEvent(new Event('resize'));`);await frames(e);
  expect(await e(`document.querySelector('[data-testid=size]').textContent`)).toBe('640,600');
 },seed,{door:true,inject:`Object.defineProperty(window,'innerWidth',{configurable:true,value:NaN});`});}finally{streaming=false;}
}
test('an invalid first sample leaves the bake visible and still attaches controls',async()=>{await invalidPaintAcceptance();},60000);
test('comparing an invalid guard sample fails its same visible-bake acceptance',async()=>{
 await refuses(invalidPaintAcceptance,s=>once(s,'if(!v.every(n=>Number.isInteger(n)&&n>=0))return;',''));
},60000);
test('an unkeyed host input is skipped when stamping view-owned input rows',async()=>{await rowAdoptionAcceptance(s=>s,true,false,'input');},60000);

async function coldParityAcceptance(seed=s=>s){
 for(const name of ['presence','presence-dev','style','style-dev','data','data-dev']){
  const live=await page(name,480,async(e,send)=>{
   await send('Emulation.setDeviceMetricsOverride',{width:960,height:600,deviceScaleFactor:1,mobile:false});await frames(e);
   expect(await e('viewportErrors')).toEqual([]);
   return e(`(()=>{const q=${visible};return {content:q('content').map(n=>n.textContent),sidebar:q('sidebar').length,style:q('style').map(n=>getComputedStyle(n).color),size:q('size').map(n=>n.textContent)};})()`);
  },seed);
  const fresh=await cold(name,960,seed);
  expect(live.length).toBe(2);expect(fresh.length).toBe(2);
  expect(live).toEqual(fresh.map(({content,sidebar,style,size})=>({content,sidebar,style,size})));
 }
}
test('live width changes equal cold publications for structure, styles and displayed sizes',async()=>{await coldParityAcceptance();},60000);
test('replaying the bake fails the same cold and live comparison',async()=>{
 await refuses(coldParityAcceptance,s=>once(s,'platformLatest.set(i,value.slice());','platformLatest.set(i,value.map((n,j)=>j===0?390:n));'));
},60000);
test('a shared action uses only the painted route arguments for its comparison facts',async()=>{await fieldPaintAcceptance(s=>s,['shared'],720);},60000);
test('an unselected shared action comparison fails its same painted-route acceptance',async()=>{
 await refuses(seed=>fieldPaintAcceptance(seed,['shared'],720),s=>once(s,'if((v[0]>=800)!==false)document.head.append(guard);','if((v[0]>=800)!==false||(v[0]>=640)!==false)document.head.append(guard);'));
},60000);

const pointerValues = ['fine', 'coarse', 'none'];
const mediaProbe = feature => `globalThis.mediaWork = {queries:[], registrations:[], removals:[]};
globalThis.mediaOracle = matchMedia.bind(globalThis);
globalThis.matchMedia = query => {
 const list = mediaOracle(query);
 if (query.startsWith('(${feature}:')) {
  mediaWork.queries.push(query);
  const add = list.addEventListener.bind(list), remove = list.removeEventListener.bind(list);
  list.addEventListener = (type, listener) => { if (type === 'change') mediaWork.registrations.push(query); add(type, listener); };
  list.removeEventListener = (type, listener) => { if (type === 'change') mediaWork.removals.push(query); remove(type, listener); };
 }
 return list;
};`;

const touchEmulation = (send, enabled) => send('Emulation.setTouchEmulationEnabled', {enabled});

async function changeTouch(page, send, enabled) {
 await page.evaluate(() => {
  globalThis.pointerSettled = false;
  const coarse = (globalThis.mediaOracle ?? matchMedia.bind(globalThis))('(pointer: coarse)');
  coarse.addEventListener('change', () => {
   requestAnimationFrame(() => requestAnimationFrame(() => { globalThis.pointerSettled = true; }));
  }, {once:true});
 });
 await touchEmulation(send, enabled);
 await page.waitForFunction(() => globalThis.pointerSettled, null, {timeout:fixtureDeadlineMs});
 // Disabling touch restores the browser's own primary pointer.
 const matches = await page.evaluate(values => {
  const oracle = globalThis.mediaOracle ?? matchMedia.bind(globalThis);
  return values.filter(value => oracle('(pointer: '+value+')').matches);
 }, pointerValues);
 expect(matches).toHaveLength(1);
 const [value] = matches;
 expect(enabled ? ['coarse'] : ['fine','none']).toContain(value);
 return value;
}

async function pointerAcceptance(host, native, seed = s => s, variants = ['pointer','pointer-eight','pointer-style','pointer-style-topology','pointer-compare']) {
 const readings = [];
 for (const variant of variants) for (const development of [false, true]) for (const routes of ['', '-two']) {
  const name = variant + (development ? '-dev' : '') + routes;
  const onlyStyle = variant.startsWith('pointer-style'), compared = variant === 'pointer-compare';
  const shown = value => compared && value !== 'coarse' ? 'other' : value;
  const count = variant === 'pointer-eight' ? 8 : 1;
  for (const start of [native, 'coarse']) {
   html = seed(readFileSync(resolve(temp, name + '.html'), 'utf8'));
   if (onlyStyle && !development) expect(html.includes('<script')).toBe(false);
   const context = await host.newContext({viewport:{width:800,height:600}});
   try {
    const page = await context.newPage(), cdp = await context.newCDPSession(page);
    const send = (method, params) => cdp.send(method, params);
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.addInitScript(mediaProbe('pointer'));
    if (start === 'coarse') await touchEmulation(send, true);
    const oracle = () => page.evaluate(values => values.filter(value => mediaOracle('(pointer: '+value+')').matches), pointerValues);
    const checkStyle = async value => {
     expect(await oracle()).toEqual([value]);
     const color = (onlyStyle ? value === 'none' : value === 'coarse') ? 'rgb(255, 0, 0)' : 'rgb(0, 0, 255)';
     expect(await page.getByTestId('pointer-style').evaluate(node => getComputedStyle(node).color)).toBe(color);
     if (onlyStyle) {
      const box = page.getByTestId('pointer-box');
      expect(await box.isVisible()).toBe(value !== 'none');
      expect(await box.evaluate(node => getComputedStyle(node).display)).toBe(value === 'none' ? 'none' : 'flex');
      expect(await page.getByTestId('pointer-detail').isVisible()).toBe(value !== 'coarse');
      expect(await page.getByTestId('pointer-large').isVisible()).toBe(value === 'coarse');
     }
    };
    const text = () => page.getByTestId('pointer').allTextContents();
    streaming = !onlyStyle;
    holdActivation = streaming;
    try {
     await send('Page.navigate',{url:server.url.href});
     const style = page.getByTestId('pointer-style');
     await style.waitFor({state:'attached',timeout:fixtureDeadlineMs});
     await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
     await checkStyle(start);
     if (!onlyStyle) {
      expect(await text()).toEqual(Array(count).fill(shown('fine')));
      expect(await style.isVisible()).toBe(shown(start) === shown('fine'));
     }
    } finally {
     releaseActivation?.();
     holdActivation = streaming = false;
    }
    await page.waitForLoadState('load',{timeout:fixtureDeadlineMs});
    if (!onlyStyle) {
     expect(await text()).toEqual(Array(count).fill(shown(start)));
     expect(await page.getByTestId('pointer-style').isVisible()).toBe(true);
    }
    const reading = () => page.evaluate(() => {
     const {turns, viewportSamples:samples} = document.body.turnWork ?? {};
     return {turns,samples};
    });
    const before = await reading();
    const started = performance.now();
    const target = await changeTouch(page,send,start !== 'coarse');
    await checkStyle(target);
    if (!onlyStyle) expect(await text()).toEqual(Array(count).fill(shown(target)));
    if (compared) expect(await page.getByTestId('pointer-answer').textContent()).toBe('Unrecorded');
    const actual = await page.evaluate(() => mediaWork);
    const after = await reading();
    const queries = (onlyStyle ? [] : compared ? ['coarse'] : pointerValues).map(value => '(pointer: '+value+')').sort();
    const guard = onlyStyle ? [] : [compared ? '(pointer: coarse)' : '(pointer: coarse),(pointer: none)'];
    const observed = [...queries,...guard].sort();
    expect(actual.queries.sort()).toEqual(observed);
    expect(actual.registrations.sort()).toEqual(observed);
    expect(actual.removals).toEqual(guard);
    if (development) {
     expect(after.turns-before.turns).toBe(onlyStyle?0:1);
     if (!onlyStyle) expect(after.samples-before.samples).toBe(1);
    }
    if (compared) {
     await page.getByTestId('pointer-call').click();
     expect(await page.getByTestId('pointer-answer').textContent()).toBe(shown(target));
    }
    if (!onlyStyle) {
     const prior = await reading();
     await page.evaluate(() => {
      mediaOracle('(pointer: coarse)').addEventListener('change', () =>
       document.body.dispatchEvent(new Event('exact-retire')), {once:true});
     });
     await changeTouch(page,send,target !== 'coarse');
     expect((await page.evaluate(() => mediaWork.removals)).sort()).toEqual(observed);
     expect(await text()).toEqual(Array(count).fill(shown(target)));
     expect(await reading()).toEqual(prior);
    }
    expect(errors).toEqual([]);
    readings.push({name,start,target,queries:queries.length,registrations:actual.registrations.length,turns:development?after.turns-before.turns:undefined,samples:development&&!onlyStyle?after.samples-before.samples:undefined,ms:performance.now()-started});
   } finally { await context.close(); }
  }
 }
 console.info('VIEWPORT_POINTER='+JSON.stringify(readings));
}

// Chromium uses these launch settings for the primary and available devices.
// CDP touch emulation then changes the actual media features on the open page.
const pointerBrowser = (primary, available) => ({
 ignoreDefaultArgs:['--blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=4'],
 args:[`--blink-settings=primaryPointerType=${primary},availablePointerTypes=${available}`],
});
const noPrimaryPointer = pointerBrowser(1,1);
test('primary pointer CSS holds before activation and the live value changes once', async () => {
 const {suiteBrowser} = await import('../../tools/browser/launch.mjs');
 const headed = process.env.EXACT_POINTER_HEADED === '1';
 for (const [native, options] of [['fine',headed?{headless:false,needs:['perf']}:{}], ['none',noPrimaryPointer]]) {
  const host = await suiteBrowser('chromium',options);
  try { await pointerAcceptance(host,native); }
  finally { await host.close(); }
 }
},60000);

test('pointer media and listener seeds fail through the same browser acceptance', async () => {
 const {suiteBrowser} = await import('../../tools/browser/launch.mjs');
 const headless = await suiteBrowser('chromium',noPrimaryPointer);
 try {
  await refuses(seed => pointerAcceptance(headless,'none',seed,['pointer']), s =>
   once(s,'@media (pointer: coarse)','@media (pointer: fine)'), /rgb\(255, 0, 0\)/);
  await refuses(seed => pointerAcceptance(headless,'none',seed,['pointer']), s =>
   once(s,"list.addEventListener('change',platformChanged)", "{list.addEventListener('change',platformChanged);list.addEventListener('change',()=>platformChanged())}"), /\(pointer: none\)/);
  await refuses(seed => pointerAcceptance(headless,'none',seed,['pointer']), s =>
   once(s,"list.addEventListener('change',platformChanged)", "list.addEventListener('change',()=>{})"), /\+ +\"none\"/);
 } finally { await headless.close(); }
},60000);

test('a fine primary pointer wins when a coarse device is also available', async () => {
 const {suiteBrowser} = await import('../../tools/browser/launch.mjs');
 const host = await suiteBrowser('chromium',pointerBrowser(4,6));
 try {
  const page = await host.newPage();
  expect(await page.evaluate(() => [matchMedia('(pointer: fine)').matches,matchMedia('(any-pointer: coarse)').matches])).toEqual([true,true]);
  await pointerAcceptance(host,'fine',undefined,['pointer']);
  await refuses(seed => pointerAcceptance(host,'fine',seed,['pointer']), s =>
   once(s,'@media (pointer: coarse)','@media (any-pointer: coarse)'), /rgb\(0, 0, 255\)/);
 } finally { await host.close(); }
},30000);

test('a refused pointer observation leaves the rendered state intact', async () => {
 const {suiteBrowser} = await import('../../tools/browser/launch.mjs');
 const host = await suiteBrowser('chromium', noPrimaryPointer);
 try {
  for (const suffix of ['', '-two', '-dev', '-dev-two']) {
   html = readFileSync(resolve(temp,'pointer-refused'+suffix+'.html'),'utf8');
   const context = await host.newContext();
   const page = await context.newPage(), cdp = await context.newCDPSession(page);
   const send = (method, params) => cdp.send(method, params);
   try {
    await touchEmulation(send,true);
    await page.goto(server.url.href);
    const rendered = () => page.getByTestId('pointer').textContent();
    expect(await rendered()).toBe('coarse');
    expect(await page.getByTestId('pointer-result').textContent()).toBe('50');
    const arm = page.getByTestId('pointer-arm');
    await arm.click();
    expect(await arm.isDisabled()).toBe(true);
    await changeTouch(page,send,false);
    expect(await rendered()).toBe('coarse');
    expect(await page.getByTestId('pointer-result').textContent()).toBe('50');
   } finally { await context.close(); }
  }
 } finally { await host.close(); }
},30000);

import './viewport-composition-browser.test.mjs';
