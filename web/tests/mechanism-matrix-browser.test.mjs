import {test,expect} from 'bun:test';
import {readFileSync,mkdtempSync,rmSync,existsSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve,extname,sep} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';
function differences(expected,actual,errors=[]){return [...Object.entries(expected).filter(([id,value])=>actual[id]!==value).map(([id,value])=>`${id}: expected ${JSON.stringify(value)}, got ${JSON.stringify(actual[id])}`),...errors.map(e=>{const fields=Object.fromEntries((e.exception?.preview?.properties||[]).map(p=>[p.name,p.value]));return `page error: ${fields.reason?fields.reason+': '+fields.detail:(e.exception?.description||e.text).split('\n')[0]}`})]}
function once(s,a,b){expect(s.split(a).length,a).toBe(2);return s.replace(a,b)}
test('every published mechanism pair boots in Chrome and retains both standalone values',async()=>{
 const start=performance.now(),owned=!process.env.EXACT_MATRIX_OUTPUT;
 const temp=owned?mkdtempSync(resolve(tmpdir(),'exact-mechanisms-')):resolve(process.env.EXACT_MATRIX_OUTPUT);
 let browser,server,site,mutate=s=>s;
 try{
  if(owned){const run=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','mechanism_matrix'],{env:{...process.env,EXACT_MATRIX_OUTPUT:temp},stdout:'inherit',stderr:'inherit'});expect(await run.exited).toBe(0);}
  const receipt=JSON.parse(readFileSync(resolve(temp,'matrix.json'),'utf8'));
  const failures=[],solos=new Map();let completed=0,unsupported=0;
  server=Bun.serve({hostname:'127.0.0.1',port:0,fetch(request){
   const name=decodeURIComponent(new URL(request.url).pathname).slice(1)||'index.html',path=resolve(site,name);
   if(!path.startsWith(site+sep)||!existsSync(path))return new Response('Missing',{status:404});
   const type=extname(path)==='.js'?'text/javascript':extname(path)==='.json'?'application/json':'text/html';
   return new Response(name==='index.html'?mutate(readFileSync(path,'utf8')):Bun.file(path),{headers:{'content-type':type}});
  }});
  browser=await cdpBrowser();
  const {sessionId}=await browser.page();
  const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value};
  await send('Page.enable');await send('Runtime.enable');
  // An outgoing page can save state during pagehide. Clear it before the new page runs.
  await send('Page.addScriptToEvaluateOnNewDocument',{
   source:"if(self===top&&location.protocol==='http:'){sessionStorage.clear();window.name=''}",
  });
  async function read(row,seed=s=>s,event=null){
   site=resolve(temp,row.name);mutate=seed;
   const errors=[];
   const listener=m=>{if(m.sessionId===sessionId&&m.method==='Runtime.exceptionThrown')errors.push(m.params.exceptionDetails)};browser.cdp.listeners.push(listener);
   try{
    await send('Page.navigate',{url:server.url.href});
    await fixtureReady({evaluate},row.name,`location.protocol==='http:'&&document.readyState==='complete'`);
    await evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');
    let historyBefore;
    if(event){historyBefore=await evaluate('navigation.entries().length');await evaluate(`globalThis.matrixTurns=0;const input=document.querySelector('input');input.value='Changed';input.dispatchEvent(${event==='keydown'||event==='keyup'?`new KeyboardEvent('${event}',{key:'Changed',bubbles:true})`:`new Event('${event}',{bubbles:true})`});`);await evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');}
    const observed=await evaluate(`Object.fromEntries(${JSON.stringify(row.ids.map(i=>receipt.mechanisms[i]))}.map(m=>{
     const n=document.querySelector('[data-testid="'+m.id+'"]');
     if(!n)return [m.id,null];
     if(m.read==='link')return [m.id,n.textContent+' '+n.closest('a')?.getAttribute('href')];
     return [m.id,m.read==='color'?getComputedStyle(n).color:n.textContent];
    }))`);
    return {observed,errors,turns:event?await evaluate('matrixTurns'):null,history:event?await evaluate('navigation.entries().length'):null,historyBefore};
   }finally{
    browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(listener),1);
    // Wait for the blank document to commit before dropping the old history.
    await send('Page.navigate',{url:'about:blank'});
    await fixtureReady({evaluate},row.name,"location.href==='about:blank'");
    await send('Page.resetNavigationHistory');
   }
  }
  for(const row of receipt.cases){
   if(!row.accepted){if(row.unsupported)unsupported++;else failures.push(`${row.name}: publication refused: ${JSON.stringify(row.findings)}`);continue;}
   if(row.findings.length){failures.push(`${row.name}: published with findings`);continue;}
   try{
    const {observed,errors}=await read(row);
    const expected=Object.fromEntries(row.ids.map(i=>{const m=receipt.mechanisms[i];return [m.id,row.ids.length===1?m.value:solos.get(m.id)]}));
    failures.push(...differences(expected,observed,errors).map(f=>`${row.name}: ${f}`));
    if(row.ids.length===1)for(const [id,value]of Object.entries(observed))solos.set(id,value);
    completed++;
   }catch(error){failures.push(`${row.name}: ${error.message}`)}
  }
  const report={publish_wall_ms:receipt.wall_ms,mechanisms:receipt.mechanisms.length,pairs:receipt.pairs,completed,unsupported,failures,wall_ms:Math.round(performance.now()-start)};
  if(process.env.EXACT_MATRIX_BROWSER_REPORT)writeFileSync(process.env.EXACT_MATRIX_BROWSER_REPORT,JSON.stringify(report,null,2));
  console.info('MATRIX_CHROME='+JSON.stringify({...report,failures:failures.length}));
  expect(failures).toEqual([]);
  // Run actual broken publications through the same browser, reader and comparison.
  const pair=receipt.cases.find(r=>r.name==='modal-command+numeric-derive');expect(pair?.accepted).toBe(true);
  const expected=Object.fromEntries(pair.ids.map(i=>{const m=receipt.mechanisms[i];return [m.id,solos.get(m.id)]}));
  for(const [name,seed]of [
   ['wrong value',s=>once(s,'finite((10/s0)','finite((11/s0)')],
   ['missing half',s=>s.replaceAll('data-testid="m3"','data-removed="m3"').replaceAll("'data-testid':\"m3\"","'data-removed':\"m3\"")],
   ['boot error',s=>s.replace(/<script>(?![\s\S]*<script>)/,'<script>throw Error("matrix boot seed");')],
  ]){const {observed,errors}=await read(pair,seed);expect(differences(expected,observed,errors).length,name).toBeGreaterThan(0);console.info('MATRIX_SEED_REFUSED='+name);}
  for(const [name,pairName,seed]of [
   ['fragment selection','routed-href',s=>once(s,"(i=r.indexOf('#'))","(i=-1)")],
   ['edge callback','event-multiple+paged-append',s=>once(s,'n._eventRun=row.press;listEdge(n,row);','listEdge(n,row);')],
   ['indexed instance keys','indexed-list+owned-state',s=>{const pattern=/const k=JSON.stringify\(\[\.\.\.JSON.parse\(parentKey\|\|'\[\]'\),\[(\d+),key\]\]\);/g;expect([...s.matchAll(pattern)].length).toBeGreaterThan(0);return s.replace(pattern,"const k='r$1:'+key;");}],
  ]){const row=receipt.cases.find(r=>r.name===pairName),expected=Object.fromEntries(row.ids.map(i=>{const m=receipt.mechanisms[i];return [m.id,solos.get(m.id)]}));const {observed,errors}=await read(row,seed);expect(differences(expected,observed,errors).length,name).toBeGreaterThan(0);console.info('MATRIX_SEED_REFUSED='+name);}
  const handlers=JSON.parse(readFileSync(resolve(temp,'handlers.json'),'utf8'));
  for(const frame of handlers){const row=receipt.cases.find(r=>r.name===frame.name),seed=s=>once(s,'function turn(body){','function turn(body){globalThis.matrixTurns=(globalThis.matrixTurns||0)+1;');const {observed,errors,turns,history,historyBefore}=await read(row,seed,frame.event);expect(differences({[frame.id]:frame.value},{[frame.id]:observed[frame.id]},errors)).toEqual([]);expect(turns).toBe(1);expect(history).toBe(historyBefore);}
  console.info('MATRIX_HANDLER_TURNS=5 runner comparisons, one turn each, unchanged native history count');
  expect(solos.size).toBe(receipt.mechanisms.length);
  expect(completed).toBe(receipt.accepted);
  expect(completed+unsupported).toBe(receipt.cases.length);
 }finally{await browser?.close();server?.stop(true);if(owned)rmSync(temp,{recursive:true,force:true})}
},900000);
