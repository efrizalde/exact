import {beforeAll,afterAll,describe,test,expect} from 'bun:test';
import {readFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {turnFailures} from './turn-laws.mjs';
import {fixtureReady} from './support/browser.mjs';
describe('counted turn work',()=>{
let browser,server,temp,html,releaseHTML;
function once(s,a,b){if(s.split(a).length!==2)throw Error('counter or seed requires one hook: '+a);return s.replace(a,b)}
const pause=ms=>new Promise(done=>setTimeout(done,ms));
const present=(expression,ready)=>`new Promise(done=>{
  const read=()=>{if(${ready})done(${expression});else requestAnimationFrame(read);};
  requestAnimationFrame(()=>requestAnimationFrame(read));
})`;
const list="[...document.querySelectorAll('[data-testid=rows]')].find(n=>!n.closest('[inert]'))";
const slotSelector='[aria-posinset][aria-setsize]';
const slots=`[...rows.querySelectorAll('${slotSelector}')]`;
async function shownRows(evaluate,n){
  // The rail can exist before layout gives a newly shown list its first slots.
  const ready=`(()=>{const rows=${list};return rows&&(${n}===0||!rows.firstElementChild?._windowRail||rows.querySelector('${slotSelector}'));})()`;
  const actual=await evaluate(present(`(()=>{const rows=${list};return {windowed:!!rows.firstElementChild?._windowRail,rows:[...rows.children].length,slots:${slots}.map(slot=>[Number(slot.getAttribute('aria-posinset')),Number(slot.getAttribute('aria-setsize'))])};})()`,ready));
  if(!actual.windowed){expect(actual.rows).toBe(n);return;}
  if(n)expect(actual.slots.length).toBeGreaterThan(0);
  expect(actual.slots.length).toBeLessThanOrEqual(Math.min(n,12));
  expect(actual.slots).toEqual(actual.slots.map((_,i)=>[i+1,n]));
}
beforeAll(async()=>{
  temp=mkdtempSync(resolve(tmpdir(),'exact-turn-'));
  const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','turn'],{env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_TURN_OUTPUT:temp},stdout:'inherit',stderr:'inherit'});
  expect(await child.exited).toBe(0);
  html=readFileSync(resolve(temp,'dev/index.html'),'utf8');releaseHTML=readFileSync(resolve(temp,'release/index.html'),'utf8');
  html=once(html,'function kept(id,key,inputs,compute,site){','function kept(id,key,inputs,compute,site){$work.cacheReads++;');
  html=once(html,'const cacheEqual=(a,b)=>Object.is(a,b)||','const cacheEqual=(a,b)=>(($work.compares++),Object.is(a,b))||');
  html=once(html,'let cursor=parent.firstElementChild;for(const row of rows){','let cursor=parent.firstElementChild;for(const row of rows){$work.patchRows++;');
  server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:()=>new Response(html,{headers:{'content-type':'text/html'}})});
  browser=await cdpBrowser();
},120000);
afterAll(async()=>{await browser?.close();server?.stop(true);if(temp)rmSync(temp,{recursive:true,force:true})});
async function outcomes(evaluate,n,query,count){
  const actual=await evaluate(`(()=>{const rows=document.querySelector('[data-testid=rows]');const windowed=!!rows.firstElementChild?._windowRail;const cards=windowed?${slots}.map(slot=>slot.firstElementChild):[...rows.children];return {input:document.querySelector('[data-testid=query]').value,found:document.querySelector('[data-testid=found]').textContent,count:document.querySelector('[data-testid=count]').textContent,badge:document.querySelector('[data-testid=badge]').textContent,windowed,prices:cards.map(row=>[...row.children].map(n=>n.textContent)),verdict:root.exact.verdict};})()`);
  const visible=actual.windowed?actual.prices.length:n;
  const found=query?'Beta':'Alpha,Beta,Gamma,Delta';
  if(n)expect(visible).toBeGreaterThan(0);
  if(actual.found!==found)throw Error(`Presented search results: expected ${found}, received ${actual.found}`);
  expect(actual).toEqual({input:query,found,count:String(count),badge:'0',windowed:actual.windowed,prices:Array.from({length:visible},(_,i)=>[`${i}.50`,String(n),`${i}.50`]),verdict:'Accepted'});
}
async function run(n,mutate=s=>s,{echo=false,own=false,styles=false,cold=false}={}){
  const original=html;html=mutate(html);
  const {targetId,sessionId}=await browser.page(),send=(method,params)=>browser.cdp.send(method,params,sessionId);
  const evaluate=async expression=>{const answer=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(answer.exceptionDetails)throw Error(JSON.stringify(answer.exceptionDetails));return answer.result.value};
  try{
    await send('Page.enable');await send('Runtime.enable');await send('Page.navigate',{url:server.url.href});
    if(cold){
      await fixtureReady({evaluate},'cold turn activation',"!!document.querySelector('[data-testid=increment]')?.onclick");
      return await evaluate("[...document.querySelectorAll('[data-testid=count]')].map(n=>n.textContent)");
    }
    for(let i=0;i<500&&!await evaluate('!!document.body?.turnWork');i++)await pause(10);
    await evaluate(`globalThis.root=document.body;globalThis.click=id=>document.querySelector('[data-testid="'+id+'"]').click();`);
    if(n)await evaluate(`click('load-${n}')`);
    await shownRows(evaluate,n);
    await evaluate("click('search')");await pause(30);
    await evaluate("globalThis.controls=Object.fromEntries(['query','increment','cart','more'].map(id=>[id,document.querySelector('[data-testid='+id+']')]));click=id=>controls[id]?controls[id].click():document.querySelector('[data-testid='+id+']').click();");
    if(echo)await evaluate(`globalThis.historyEchoes=0;globalThis.historyBefore=navigation.entries().length;for(const name of ['pushState','replaceState']){const native=history[name].bind(history);history[name]=(...args)=>{const value=native(...args);if(historyEchoes===0){historyEchoes++;const event=new Event('navigate');Object.defineProperties(event,{canIntercept:{value:true},hashChange:{value:false},downloadRequest:{value:null},navigationType:{value:'replace'},sourceElement:{value:null},destination:{value:{url:location.href}},intercept:{value:({handler})=>handler()}});navigation.dispatchEvent(event);}return value;};}`);
    await outcomes(evaluate,n,'',0);
    await evaluate(`globalThis.cards=()=>{const rows=document.querySelector('[data-testid=rows]');return rows.firstElementChild?._windowRail?${slots}.map(slot=>slot.firstElementChild):[...rows.children];};globalThis.retained=cards();`);
    const readings=[];
    for(const action of ['key','counter','tab','more']){
      const row=await evaluate(`(()=>{const w=root.turnWork;w.derives={};w.bindings=w.writes=w.parses=w.turns=w.cacheReads=w.compares=w.patchRows=0;const observer=new MutationObserver(()=>{});observer.observe(root,{subtree:true,attributes:true,attributeOldValue:true,childList:true,characterData:true,characterDataOldValue:true});const start=performance.now();${action==='key'?`const q=controls.query;q.value='Beta';q.dispatchEvent(new InputEvent('input',{bubbles:true,data:'Beta'}));`:action==='counter'?"click('increment');":action==='tab'?((echo||own)?"root.routeCheck.move('go','/cart');":"click('cart');"):"click('more');"}const ms=performance.now()-start;const mutations=observer.takeRecords();observer.disconnect();return {action:'${action}',n,ms,...w,writes:mutations.length,mutations:mutations.length,redundant:mutations.filter(m=>m.type==='attributes'&&m.oldValue===m.target.getAttribute(m.attributeName)).length};})()`.replace('n,ms',`n:${n},ms`));
      await pause(20);
      const final=await evaluate('root.turnWork.turns');row.turns=final;
      if(echo)row.echoes=await evaluate('historyEchoes');
      await outcomes(evaluate,n,'Beta',action==='key'?0:1);
      expect(await evaluate("(()=>{const current=cards();return retained.every((node,i)=>node===current[i]);})()")).toBe(true);
      readings.push(row);
    }
    expect(await evaluate("document.querySelector('[data-testid=count]').textContent")).toBe('1');
    expect(await evaluate("document.querySelector('[data-testid=badge]').textContent")).toBe('0');
    expect(await evaluate("root.exact.verdict")).toBe('Accepted');
    await evaluate("click('home')");
    await shownRows(evaluate,n+1);
    await outcomes(evaluate,n+1,'Beta',1);
    expect(await evaluate("(()=>{const current=cards();return retained.every((node,i)=>node===current[i]);})()")).toBe(true);
    if(echo){expect(await evaluate('historyEchoes')).toBe(1);expect(await evaluate('navigation.entries().length')).toBe(await evaluate('historyBefore')+2);}
    await evaluate("click('add');click('open')");
    expect(await evaluate("document.querySelector('[data-testid=badge]').textContent")).toBe('1');
    expect(await evaluate('location.pathname')).toBe('/collection');
    await evaluate("click('search')");expect(await evaluate('location.pathname')).toBe('/search');
    await evaluate("click('home')");expect(await evaluate('location.pathname')).toBe('/collection');
    await shownRows(evaluate,n+1);
    if(styles){
      readings.styleChanged=await evaluate(`(()=>{const count=root.querySelector('[data-testid=count]');const styles={[count.dataset.site]:(count.getAttribute('style')||'')+'color:rgb(1, 2, 3);'};root.sessionHost.setTokens(styles,[]);return getComputedStyle(count).color==='rgb(1, 2, 3)';})()`);
    }
    return readings;
  }finally{html=original;await browser.cdp.send('Target.closeTarget',{targetId})}
}
test('cost ceilings accept saved work and refuse growth',()=>{
  const rows=[0,8,64].flatMap(n=>['key','counter','tab','more'].map(action=>({
    n,action,derives:{},bindings:0,parses:0,redundant:0,writes:{key:1,counter:1,tab:4,more:0}[action],turns:1,ms:0,
    cacheReads:16,compares:n?15:16,patchRows:16,
  })));
  expect(turnFailures(rows,[0,8,64])).toEqual([]);
  const seed=structuredClone(rows);seed.find(r=>r.n===64&&r.action==='key').compares=17;
  expect(turnFailures(seed,[0,8,64])).toEqual([{law:'bindings',action:'key',detail:'compares grows with retained rows'}]);
});
test('the historical turn measurement receipt is retained separately from current bounds',()=>{
  const baseline=JSON.parse(readFileSync(new URL('./turn-main.json',import.meta.url)));
  expect(baseline.length).toBe(16);expect(turnFailures(baseline).length).toBeGreaterThan(0);
  console.info('TURN_BASELINE_RECEIPT=web/tests/turn-main.json; 16 historical readings');
});

test('one input costs its changed dependency closure across retained row counts',async()=>{
  const readings=[];for(const n of [0,64,256,1024])readings.push(...await run(n));
  console.info('TURN_READINGS='+JSON.stringify(readings));
  const failures=turnFailures(readings),awaited=JSON.parse(readFileSync(new URL('./turn-awaited.json',import.meta.url)));
  expect(failures.filter(f=>f.law==='time')).toEqual([]);
  for(const law of ['derive','bindings','writes','turns'])expect(failures.some(f=>f.law===law),`${law}: ${JSON.stringify(failures)}`).toBe(awaited.includes(law));
},120000);

test('actual runtime mutations refuse repeated work, redundant writes and a stale shown region',async()=>{
  for(const [name,from,to,law] of [
    ['unrelated bindings',"old=bindingCache.get(identity);if(old&&","old=bindingCache.get(identity);if(false&&old&&",'bindings'],
    ['redundant inert write','if(node.inert!==inert){node.inert=inert','{node.inert=inert','writes'],
    ['hidden region walk','if(!visible){const covered=members?scopeCovered(identity,old,version,members,site,key):old;scopeKeep(identity,covered?.scope);return covered?.value||[];}','','bindings'],
    ['stale on show','const inputs=version(site,key);if(old&&!old.invalid&&','const inputs=version(site,key);if(old||false&&','show'],
  ]){
    const mutated=once(html,from,to);let refused=false;
    try{const rows=await run(64,()=>mutated);refused=turnFailures(rows,[64]).some(r=>r.law===law);}catch{refused=true;}
    expect(refused,name).toBe(true);console.info('TURN_SEED_REFUSED='+name);
  }
},120000);

test('an own-history echo stays in its input turn with one entry per tab selection',async()=>{
  const native=[];for(const n of [0,64,256,1024])native.push(...await run(n,s=>s,{own:true}));
  const rows=await run(64,s=>s,{echo:true});
  const failures=turnFailures(rows,[64]);
  console.info('TURN_NATIVE_HISTORY='+JSON.stringify(native));
  const awaited=JSON.parse(readFileSync(new URL('./turn-awaited.json',import.meta.url)));
  console.info('TURN_HISTORY_ECHO='+JSON.stringify(rows));
  expect(failures.some(f=>f.law==='turns')).toBe(awaited.includes('history-echo'));
  expect(turnFailures(native).some(f=>f.law==='turns')).toBe(awaited.includes('history-echo'));
},30000);

test('removing the own-history guard restores the repeated native turn',async()=>{
  const mutated=once(html,'if(publishing||!r.isConnected||','if(!r.isConnected||');
  const rows=await run(64,()=>mutated,{own:true});
  expect(turnFailures(rows,[64]).some(f=>f.law==='turns')).toBe(true);
  console.info('TURN_SEED_REFUSED=own history re-entry');
},30000);

test('cold adoption refuses a map that discards duplicate server keys',async()=>{
  const from='const old=new Map();for(const n of parent.children)old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);';
  for (const source of [html, releaseHTML]) {
    const [row] = source.match(/<div data-k="[^"]+" data-testid="count">0<\/div>/) ?? [];
    expect(row, 'server renders the counter row').toBeDefined();
    const duplicate = once(source, row, row + row);
    const mutated = once(duplicate, from, 'const old=new Map(Array.from(parent.children,n=>[n.dataset.k,n]));');
    expect(await run(0, () => duplicate, {cold:true})).toEqual(['0']);
    expect(await run(0, () => mutated, {cold:true})).toEqual(['0','0']);
  }
  console.info('TURN_SEED_REFUSED=orphan server rows');
},30000);

test('a kept style publication repaints the presented control',async()=>{
  const rows=await run(0,s=>s,{styles:true});
  const awaited=JSON.parse(readFileSync(new URL('./turn-awaited.json',import.meta.url)));
  expect(rows.styleChanged).toBe(!awaited.includes('style-publication'));
  console.info('TURN_STYLE_PUBLICATION='+rows.styleChanged);
},30000);

test('skipping a mounted reader refuses the same presented color check',async()=>{
  const from="node.setAttribute('style',value+node._hostStyleSuffix);";
  const mutated=once(html,from,"if(node.dataset.testid!=='count')"+from);
  const rows=await run(0,()=>mutated,{styles:true});
  expect(rows.styleChanged).toBe(false);console.info('TURN_SEED_REFUSED=skipped style reader');
},30000);

test('release script times exclude development recording and retain presented outcomes',async()=>{
  const original=html,readings=[];
  const versions=[['after',releaseHTML]];
  if(process.env.EXACT_TURN_RELEASE_BEFORE)versions.unshift(['before',readFileSync(process.env.EXACT_TURN_RELEASE_BEFORE,'utf8')]);
  try{for(const [version,source]of versions)for(const n of [0,64,256,1024])for(let sample=0;sample<3;sample++){
    html=source;const {targetId,sessionId}=await browser.page();const call=(method,params)=>browser.cdp.send(method,params,sessionId);
    const evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
    try{
      await call('Page.enable');await call('Page.navigate',{url:server.url.href});
      let ready=false;for(let i=0;i<500;i++){if(await evaluate("!!document.querySelector('[data-testid=increment]')?.onclick")){ready=true;break;}await pause(10);}expect(ready).toBe(true);
      if(n)await evaluate(`document.querySelector('[data-testid=load-${n}]').click()`);
      await evaluate("document.querySelector('[data-testid=search]').click()");await pause(20);
      const row=await evaluate(`(()=>{const controls=Object.fromEntries(['query','increment','cart','more'].map(id=>[id,document.querySelector('[data-testid='+id+']')])),actions={key:()=>{controls.query.value='Beta';controls.query.dispatchEvent(new InputEvent('input',{bubbles:true,data:'Beta'}));},counter:()=>controls.increment.click(),tab:()=>controls.cart.click(),more:()=>controls.more.click()},times={};for(const [name,run]of Object.entries(actions)){const start=performance.now();run();times[name]=performance.now()-start;}return times;})()`);
      await evaluate("new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))");
      expect(await evaluate("document.querySelector('[data-testid=count]').textContent")).toBe('1');
      await evaluate("document.querySelector('[data-testid=home]').click()");await pause(20);
      await shownRows(evaluate,n+1);
      readings.push({version,n,sample,...row});
    }finally{await browser.cdp.send('Target.closeTarget',{targetId});}
  }}finally{html=original;}
  console.info('TURN_RELEASE_TIMES='+JSON.stringify(readings));
  expect(readings.length).toBe(12*versions.length);
  for(const r of readings.filter(r=>r.version==='after'))for(const key of ['key','counter','tab','more'])expect(r[key]).toBeLessThan(100);
},120000);

test('a wrong search result is refused by the counted outcome check',async()=>{
  const source='["Alpha","Beta","Gamma","Delta"].filter((a0,a1)=>a0.includes(s3))';
  const mutated=once(html,source,source+'.slice(0,0)');
  await expect(run(64,()=>mutated)).rejects.toThrow('Presented search results');
  console.info('TURN_SEED_REFUSED=wrong search result with unchanged evaluation counts');
},30000);

});

import './turn-correctness-browser.test.mjs';
import "./modal-derive-browser.test.mjs";
import "./mechanism-matrix-browser.test.mjs";

import "./native-controls-browser.test.mjs";
import "./turn-shop-browser.test.mjs";

import './control-slice-browser.test.mjs';

import "./covered-members-browser.test.mjs";
import './keyed-stack-browser.test.mjs';

import "./turn-push-browser.test.mjs";
import './turn-reply-browser.test.mjs';
