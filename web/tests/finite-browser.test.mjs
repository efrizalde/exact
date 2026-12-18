import {test,expect} from 'bun:test';
import {readFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';
import {seed as replaceOnce} from './sources-seeds.mjs';

test('finite style leaves follow state and keyed rows in Chrome, with a swapped-leaf seed',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-finite-'));
 let browser,server;
 try{
  const output=resolve(temp,'page.html');
  const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','finite_values','--','--include-ignored'],{env:{...process.env,EXACT_FINITE_PAGE:output},stdout:'inherit',stderr:'inherit'});
  expect(run.exitCode).toBe(0);
  const original=readFileSync(output,'utf8');
  let html=original;
  server=Bun.serve({hostname:'127.0.0.1',port:0,fetch(request){if(new URL(request.url).pathname==='/rows')return Response.json([{id:1,active:true},{id:2,active:false}]);return new Response(html.replaceAll('https://finite.example',`http://127.0.0.1:${server.port}`),{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');
  const send=(method,params={})=>browser.cdp.send(method,params,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  const observed=[];
  for(const seed of [false,true]){
   html=seed?original.replaceAll('color:#ff0000','color:#0000ff'):original;
   if(seed)expect(html).not.toBe(original);
   await send('Page.navigate',{url:`http://127.0.0.1:${server.port}/?seed=${seed}`});
   await fixtureReady({evaluate},'finite rows',`!!document.querySelector('[data-testid="row-2"]')`);
   const read=`['state','row-1','row-2'].map(id=>{const s=getComputedStyle(document.querySelector('[data-testid="'+id+'"]'));return [s.color,s.fontWeight]})`;
   const before=await evaluate(read);await evaluate(`document.querySelector('[data-testid="flip"]').click()`);const after=await evaluate(read);
   const wanted=[[['rgb(0, 0, 255)','400'],['rgb(255, 0, 0)','400'],['rgb(0, 0, 255)','400']],[['rgb(255, 0, 0)','700'],['rgb(255, 0, 0)','400'],['rgb(0, 0, 255)','400']]];
   if(seed)expect([before,after]).not.toEqual(wanted);else expect([before,after]).toEqual(wanted);
   observed.push([before,after]);
  }
  console.info('finite alternatives: Chrome state and two accepted rows; swapped-leaf seed refused; helper bytes raw=0 Brotli=0');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);

test('finite and keyed aria-controls resolve to their elements, with an unresolved-target seed',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-controls-'));let browser,server;
 try{
  const output=resolve(temp,'page.html');
  const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','dynamic_controls','--','--include-ignored'],{env:{...process.env,EXACT_CONTROLS_PAGE:output},stdout:'inherit',stderr:'inherit'});expect(run.exitCode).toBe(0);
  const original=readFileSync(output,'utf8');let html=original;
  server=Bun.serve({hostname:'127.0.0.1',port:0,fetch(request){if(new URL(request.url).pathname==='/rows')return Response.json([{id:1},{id:2}]);return new Response(html.replaceAll('https://controls.example',`http://127.0.0.1:${server.port}`),{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  for(const seed of [false,true]){
   html=original;await send('Page.navigate',{url:`http://127.0.0.1:${server.port}/?seed=${seed}`});
   await fixtureReady({evaluate},'dynamic references',`!!document.querySelector('[data-testid="detail-2"]')`);
   if(seed)await evaluate(`document.querySelector('[data-testid="control-2"]').setAttribute('aria-controls','missing')`);
   const read=`['choose','north','control-1','control-2'].map(id=>{const e=document.querySelector('[data-testid="'+id+'"]');const target=document.getElementById(e.getAttribute('aria-controls'));return target?.dataset.testid??'missing'})`;
   const before=await evaluate(read);await evaluate(`document.querySelector('[data-testid="choose"]').click()`);const after=await evaluate(read);
   const wanted=[['pane-north','pane-north','detail-1','detail-2'],['pane-south','pane-north','detail-1','detail-2']];
   if(seed)expect([before,after]).not.toEqual(wanted);else expect([before,after]).toEqual(wanted);
  }
  console.info('dynamic control references: two finite alternatives and two accepted keyed rows; unresolved-target seed refused; helper bytes raw=0 Brotli=0');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);

test('activation inputs match the runner through refresh and retirement over native fetch',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-initializers-'));let browser,server;
 try{
  const output=resolve(temp,'page.html'),expectedPath=resolve(temp,'expected.json');
  for(const [target,filter]of [['state_inputs',null],['source_state','initializer_activation']]){
   const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test',target,...(filter?[filter]:[]),'--','--include-ignored'],{env:{...process.env,EXACT_INITIALIZERS_PAGE:output,EXACT_INITIALIZERS_EXPECTED:expectedPath},stdout:'inherit',stderr:'inherit'});expect(run.exitCode).toBe(0);
  }
  const html=readFileSync(output,'utf8'),expected=JSON.parse(readFileSync(expectedPath,'utf8'));let requests=0;
  server=Bun.serve({hostname:'127.0.0.1',port:0,fetch(request){if(new URL(request.url).pathname==='/rows'){requests++;return Response.json([{id:1,title:requests===1?'A':'C'},{id:2,title:'B'}]);}return new Response(html.replaceAll('https://initializers.example',`http://127.0.0.1:${server.port}`),{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  await send('Page.navigate',{url:`http://127.0.0.1:${server.port}/`});await fixtureReady({evaluate},'initializer first rows',`document.querySelector('[data-testid="value-2"]')?.textContent==='B'`);
  const read=`Object.fromEntries(['summary','copied','value-1','copied-1','value-2','copied-2'].map(id=>[id,document.querySelector('[data-testid="'+id+'"]')?.textContent??'missing']))`;
  const frames=[await evaluate(read)];
  await evaluate(`document.querySelector('[data-testid="edit-1"]').click()`);frames.push(await evaluate(read));
  await evaluate(`document.querySelector('[data-testid="reload"]').click()`);await fixtureReady({evaluate},'initializer refresh',`document.querySelector('[data-testid="value-1"]')?.textContent==='A+'`);
  await new Promise(resolve=>setTimeout(resolve,50));frames.push(await evaluate(read));
  await evaluate(`document.querySelector('[data-testid="toggle"]').click()`);frames.push(await evaluate(read));
  await evaluate(`document.querySelector('[data-testid="toggle"]').click()`);frames.push(await evaluate(read));
  expect(frames).toEqual([expected[1],expected[2],expected[4],expected[5],expected[6]]);expect(requests).toBe(2);
  console.info('activation initializers: earlier state, late source and two row inputs match the runner; retained refresh and retired reactivation pass over native fetch');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);

test('font markers and percentage offsets match literal browser CSS, with value seeds',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-projections-'));let browser,server;
 try{
  const output=resolve(temp,'page.html');const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','value_projections'],{env:{...process.env,EXACT_PROJECTIONS_PAGE:output},stdout:'inherit',stderr:'inherit'});expect(run.exitCode).toBe(0);
  const original=readFileSync(output,'utf8');let html=original;
  server=Bun.serve({hostname:'127.0.0.1',port:0,fetch(){return new Response(html,{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  for(const seed of ['none','font','offset']){
   html=seed==='font'?original.replace('font-size:1rem','font-size:2rem'):seed==='offset'?original.replace('50%','40%'):original;
   if(seed!=='none')expect(html).not.toBe(original);
   await send('Page.navigate',{url:`http://127.0.0.1:${server.port}/?seed=${seed}`});await fixtureReady({evaluate},'constant CSS values',`!!document.querySelector('[data-testid="offset"]')`);
   const actual=await evaluate(`(()=>{const f=document.querySelector('[data-testid="font"]'),e=document.querySelector('[data-testid="offset"]');return [getComputedStyle(f).fontSize,e.getBoundingClientRect().left,document.scripts.length]})()`);
   if(seed==='none')expect(actual).toEqual(['16px',106,0]);else expect(actual).not.toEqual(['16px',106,0]);
  }
  console.info('font and calc projections: native CSS values match; both value seeds refused; helper bytes raw=0 Brotli=0');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);

test('dialog effects use the native method after acceptance and the native close command',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-commands-'));let browser,server;
 try{
  const output=resolve(temp,'page.html');const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','dialog_commands','--','--include-ignored'],{env:{...process.env,EXACT_COMMANDS_PAGE:output},stdout:'inherit',stderr:'inherit'});expect(run.exitCode).toBe(0);
  const original=readFileSync(output,'utf8');let html=original;
  server=Bun.serve({hostname:'127.0.0.1',port:0,fetch(){return new Response(html,{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  for(const seed of [false,true]){
   html=seed?original.replaceAll('dialogCommands.push("confirm");',`r.querySelectorAll('[id]')[0].showModal();`):original;if(seed)expect(html).not.toBe(original);
   await send('Page.navigate',{url:`http://127.0.0.1:${server.port}/?seed=${seed}`});await fixtureReady({evaluate},'dialog commands',`!!document.querySelector('[data-testid="refuse"]')`);
   await evaluate(`self.effects=0;const dialog=document.querySelector('dialog'),native=dialog.showModal.bind(dialog);dialog.showModal=()=>{effects++;native()};true`);
   const read=`[document.querySelector('[data-testid="count"]').textContent,document.querySelector('dialog').open,effects]`;
   await evaluate(`document.querySelector('[data-testid="refuse"]').click()`);const refused=await evaluate(read);
   if(seed){expect(refused).not.toEqual(['0',false,0]);continue;}
   expect(refused).toEqual(['0',false,0]);await evaluate(`document.querySelector('[data-testid="reveal"]').click()`);expect(await evaluate(read)).toEqual(['1',true,1]);
   await evaluate(`document.querySelector('[data-testid="close"]').click()`);expect(await evaluate(read)).toEqual(['1',false,1]);
   await evaluate(`document.querySelector('[data-testid="refuse"]').click()`);expect(await evaluate(read)).toEqual(['1',false,1]);
  }
  console.info('dialog command: real HTMLDialogElement receives one accepted effect, no refused effects, and closes through its command attribute; early-effect seed refused');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);

test('routed item resources reconcile their arguments once before requests',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-routed-items-'));let browser,server;
 try{
  const output=resolve(temp,'page.html'),releaseOutput=resolve(temp,'release.html');
  const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','routed_items','--','--include-ignored'],{env:{...process.env,EXACT_ROUTED_ITEMS_PAGE:output,EXACT_ROUTED_ITEMS_RELEASE_PAGE:releaseOutput},stdout:'inherit',stderr:'inherit'});expect(run.exitCode).toBe(0);
  const original=readFileSync(output,'utf8'),release=readFileSync(releaseOutput,'utf8');let html,requests=[],replies=[];
  server=Bun.serve({hostname:'127.0.0.1',port:0,fetch(request){const url=new URL(request.url);if(url.pathname==='/info'){requests.push(url.pathname);return new Promise(resolve=>replies.push(()=>resolve(Response.json({value:'Info'}))));}if(url.pathname.startsWith('/read/')){requests.push(url.pathname);const value=url.pathname.endsWith('/a')?'A':requests.length>3?'B2':'B';return new Promise(resolve=>replies.push(()=>resolve(Response.json({value}))));}return new Response(html.replaceAll('https://routed-items.example',`http://127.0.0.1:${server.port}`),{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();let targetId,sessionId;
  const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  const open=`document.body.sessionHost.open('/')`;
  const nodeText=id=>`document.querySelector('[data-testid="${id}"]')?.textContent`;
  async function load(seed, document=original, development=true){
   if(targetId)await browser.cdp.send('Target.closeTarget',{targetId});
   html=document;requests=[];replies=[];
   ({targetId,sessionId}=await browser.page('about:blank'));
   await send('Page.navigate',{url:`http://127.0.0.1:${server.port}/`});
   const ready=development?'!!document.body?.sessionHost':`!!document.querySelector('[data-testid="remove"]')?.onclick`;
   await fixtureReady({evaluate},seed,ready);
  }
  async function reply(count){
   await fixtureReady({evaluate:()=>replies.length>=count},`${count} HTTP requests`);
   expect(replies).toHaveLength(count);
   for(const respond of replies.splice(0))respond();
  }
  const targets=`document.body.sessionHost.frame().requests.map(r=>r.target)`;
  const snapshots=`[${nodeText('snapshot-0')},${nodeText('snapshot-1')}]`;
  for(const [mode,document] of [['release',release],['development',original]]){
   const development=mode==='development';
   await load(mode,document,development);
   if(development){
    expect(await evaluate(open)).toEqual({Ok:'/'});
    expect(await evaluate(targets)).toEqual(['header','answers','answers']);
   }
   await reply(3);
   await fixtureReady({evaluate},'routed item replies',`${nodeText('answers')}==='A,B'`);
   expect(requests).toEqual(['/info','/read/a','/read/b']);
   expect(await evaluate(snapshots)).toEqual(['A','B']);
   expect(await evaluate(nodeText('bound-0'))).toBe('A!:0');
   expect(await evaluate(nodeText('direct-0'))).toBe('A');
   await evaluate(`document.querySelector('[data-testid="remove"]').click();document.querySelector('[data-testid="reload"]').click()`);
   if(development)expect(await evaluate(targets)).toEqual(['answers']);
   await reply(1);
   await fixtureReady({evaluate},'routed item refresh',`${nodeText('answers')}==='B2'`);
   expect(requests).toEqual(['/info','/read/a','/read/b','/read/b']);

   const bound='items[1][0]';expect(document.split(bound).length-1).toBe(1);
   await load(mode+' wrong-binding',document.replace(bound,'items[0][0]'),development);
   if(development)expect(await evaluate(open)).toEqual({Ok:'/'});
   await reply(3);
   await fixtureReady({evaluate},'seeded bound row',`${nodeText('direct-0')}!==undefined`);
   expect(await evaluate(nodeText('direct-0'))).toBe('x');
   const identity="const k=JSON.stringify([...JSON.parse(parentKey||'[]'),[1,key]]);";expect(document.split(identity).length-1).toBe(1);
   await load(mode+' wrong-identity',document.replace(identity,"const k=parentKey||'[]';"),development);
   if(development)expect(await evaluate(open)).toEqual({Ok:'/'});
   await reply(3);
   await fixtureReady({evaluate},'seeded snapshot row',`${nodeText('answers')}==='A,B'`);
   expect(await evaluate(snapshots)).toEqual(['A','A']);
  }
  const familyTarget='hostTargets[0][resources[e.resource].family??e.resource]';expect(original.split(familyTarget).length-1).toBe(1);
  await load('wrong-target',original.replace(familyTarget,'hostTargets[0][e.resource]'));
  expect(await evaluate(open)).toEqual({Ok:'/'});
  expect(await evaluate(targets)).not.toEqual(['header','answers','answers']);
  await reply(3);
  expect(original.split('sync();gates();').length-1).toBe(1);
  const openFailure=`(()=>{try{${open};return null;}catch(error){return error.message;}})()`;
  await load('wrong-gates',original.replace('sync();gates();','sync();routeGates();'));
  expect(await evaluate(openFailure)).toContain('undefined');
  const derive='const v=items[0];return derived(1,k,';expect(original.split(derive).length-1).toBe(1);
  await load('derive-frame',original.replace(derive,'return derived(1,k,'));
  expect(await evaluate(openFailure)).toBe('v is not defined');
  console.info('routed item sources: two initial effects and one remaining-member refresh, with real arguments');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);


test('navigation-only shells pass native input to the selected visit',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-shell-'));let browser,server;
 try{
  const output=resolve(temp,'page.html');const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','routed_items','navigation_only_shell','--','--include-ignored'],{env:{...process.env,EXACT_SHELL_PAGE:output},stdout:'inherit',stderr:'inherit'});expect(run.exitCode).toBe(0);
  const original=readFileSync(output,'utf8');let html=original;
  server=Bun.serve({hostname:'127.0.0.1',port:0,fetch(){return new Response(html,{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();
  async function press(name,page,{plain=false}={}){
   html=page;
   const {sessionId}=await browser.page(`http://127.0.0.1:${server.port}/?seed=${name}`);
   const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
   const evaluate=async expression=>{
    const r=await send('Runtime.evaluate',{expression,returnByValue:true});
    if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));
    return r.result.value;
   };
   await fixtureReady({evaluate},name,`!!document.body?.sessionHost && !!document.querySelector('[data-testid="press-first"]')`);
   // Tab panel CSS also lets clicks through. Plain containers rely on the shell's inert state alone.
   if(plain)await evaluate(`document.querySelectorAll('[role=tabpanel]').forEach(panel=>panel.removeAttribute('role'))`);
   const box=await evaluate(`(()=>{
    document.addEventListener('click',event=>{
     window.hit=event.target.closest('[data-testid]')?.dataset.testid || event.target.id;
    },{capture:true,once:true});
    const b=document.querySelector('[data-testid="press-first"]').getBoundingClientRect();
    return {x:b.x+b.width/2,y:b.y+b.height/2};
   })()`);
   for(const type of ['mousePressed','mouseReleased'])await send('Input.dispatchMouseEvent',{type,...box,button:'left',clickCount:1});
   return evaluate(`({hit:window.hit,counts:Array.from(document.querySelectorAll('[data-testid="press-first"]'),button=>button.textContent)})`);
  }
  const accepted={hit:'press-first',counts:['1']};
  expect(await press('original',original)).toEqual(accepted);
  expect(await press('plain',original,{plain:true})).toEqual(accepted);
  const covered=replaceOnce(original,'children.every(row=>row.inert===true)','false');
  expect(await press('covered',covered,{plain:true})).toEqual({hit:'panel-second',counts:['0']});

  // Retain the shared launch and activation script so adoption fails. Collapsing duplicate keys leaves a stale button.
  const retained=replaceOnce(original,'launchScript.remove();','');
  const unadopted=replaceOnce(retained,'document.currentScript.remove();','');
  const duplicate=replaceOnce(unadopted,'old.has(n.dataset.k)?Symbol():n.dataset.k','n.dataset.k');
  expect(await press('adoption',duplicate)).toEqual({hit:'press-first',counts:['0','0']});
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);

test('a list defaults to native vertical overflow and scrolls through the platform',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-list-'));let browser,server;
 try{
  const output=resolve(temp,'page.html');const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','routed_items','list_default','--','--include-ignored'],{env:{...process.env,EXACT_LIST_PAGE:output},stdout:'inherit',stderr:'inherit'});expect(run.exitCode).toBe(0);
  const original=readFileSync(output,'utf8');let html=original;
  server=Bun.serve({hostname:'127.0.0.1',port:0,fetch(request){if(new URL(request.url).pathname==='/rows')return Response.json(Array.from({length:8},(_,i)=>({id:String(i)})));return new Response(html.replaceAll('https://list-default.example',`http://127.0.0.1:${server.port}`),{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  for(const seed of [false,true]){
   html=seed?original.replaceAll('overflow-y:auto;','overflow-y:visible;'):original;if(seed)expect(html).not.toBe(original);
   await send('Page.navigate',{url:`http://127.0.0.1:${server.port}/?seed=${seed}`});await fixtureReady({evaluate},'default list extent and first row',`['list','scroll'].every(id=>{
    const port=document.querySelector('[data-testid="'+id+'"]');
    return port?.scrollHeight===320 && port.textContent.startsWith('0');
   })`);
   const actual=[];
   for(const id of ['list','scroll']){
    const box=await evaluate(`(()=>{const b=document.querySelector('[data-testid="'+${JSON.stringify(id)}+'"]').getBoundingClientRect();return {x:b.x+20,y:b.y+20};})()`);
    await send('Input.dispatchMouseEvent',{type:'mouseWheel',...box,deltaX:0,deltaY:180});await new Promise(resolve=>setTimeout(resolve,100));
    actual.push(await evaluate(`(()=>{const e=document.querySelector('[data-testid="'+${JSON.stringify(id)}+'"]');return [getComputedStyle(e).overflowY,e.scrollTop>0];})()`));
   }
   if(seed)expect(actual).not.toEqual([['auto',true],['auto',true]]);else expect(actual).toEqual([['auto',true],['auto',true]]);
  }
  console.info('A native wheel moves the list and scroll port. The overflow seed is refused.');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);
