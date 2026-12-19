import {beforeAll,afterAll,test,expect} from 'bun:test';
import {readFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady,selectByTyping} from './support/browser.mjs';
let browser,server,temp,html,ranges,site;
const fallback='if(r.contains(n)&&edit===n._edit)controlRepair(n)';
const settlement = s => s.includes('if(r.contains(n)&&!(n._offer&&!run))controlRepair(n)')
 ? 'if(r.contains(n)&&!(n._offer&&!run))controlRepair(n)' : 'if(r.contains(n))controlRepair(n)';
const ended = "if(change&&n._ended!==undefined&&n._ended===n._edit){if(n._cancel!==n._edit)controlRepair(n);return 'Dropped'}";
const stale = 'if(change&&n._ended!==undefined)';
const seedFailures=[];
function once(s,a,b){const count=s.split(a).length-1;if(count!==1){seedFailures.push({anchor:a,count});throw Error('seed needs one anchor: '+a)}return s.replace(a,b)}
beforeAll(async()=>{
 temp=process.env.EXACT_CONTROL_REPAIRS_MAIN||mkdtempSync(resolve(tmpdir(),'exact-control-repairs-'));
 if(!process.env.EXACT_CONTROL_REPAIRS_MAIN){const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','native_control_repairs'],{env:{...process.env,EXACT_CONTROL_REPAIRS:temp},stdout:'inherit',stderr:'inherit'});expect(await child.exited).toBe(0)}
 ranges=JSON.parse(readFileSync(resolve(temp,'range-oracle.json'),'utf8'));
 server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:async request=>{
  const path=new URL(request.url).pathname;
  if(site&&path.startsWith('/regions/')){
   return new Response(Bun.file(resolve(site,'.'+path)));
  }
  return new Response(html,{headers:{'content-type':'text/html'}});
 }});
 browser=await cdpBrowser();
},120000);
afterAll(async()=>{await browser?.close();server?.stop(true);if(temp&&!process.env.EXACT_CONTROL_REPAIRS_MAIN)rmSync(temp,{recursive:true,force:true});expect(seedFailures).toEqual([])});
async function page(name,mode,check,mutate=s=>s){
 site=name.startsWith('retire-')?resolve(temp,`${name}-${mode}`):null;
 html=mutate(readFileSync(resolve(temp,`${name}-${mode}.html`),'utf8'));
 const {targetId,sessionId}=await browser.page(),send=(m,p={})=>browser.cdp.send(m,p,sessionId);
 const e=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value};
 try{await send('Page.enable');await send('Page.addScriptToEvaluateOnNewDocument',{source:"globalThis.pageErrors=[];addEventListener('error',e=>pageErrors.push(e.message));"});await send('Page.navigate',{url:server.url.href});await fixtureReady({evaluate:e},name,`document.readyState==='complete'`);const result=await check(e,send);expect(await e('pageErrors')).toEqual([]);return result}finally{const errors=await e('pageErrors');if(errors?.length)seedFailures.push({name,mode,errors});await browser.cdp.send('Target.closeTarget',{targetId})}
}
async function key(send,key,code,number){await send('Input.dispatchKeyEvent',{type:'keyDown',key,code,windowsVirtualKeyCode:number});await send('Input.dispatchKeyEvent',{type:'keyUp',key,code,windowsVirtualKeyCode:number})}
async function point(e,selector='input',fraction=.5){return e(`(()=>{const b=document.querySelector('${selector}').getBoundingClientRect();return {x:b.x+8+(b.width-16)*${fraction},y:b.y+b.height/2}})()`)}
async function click(e,send,selector='input'){const p=await point(e,selector);for(const type of ['mousePressed','mouseReleased'])await send('Input.dispatchMouseEvent',{type,...p,button:'left',clickCount:1})}
async function pressReader(e,send){await click(e,send);expect(await e(`({checked:document.querySelector('input').checked,model:document.querySelector('[data-testid=accepted]').textContent,count:document.querySelector('[data-testid=count]').textContent})`)).toEqual({checked:true,model:'true',count:'1'});await e(`document.querySelector('input').focus()`);await key(send,' ','Space',32);expect(await e(`({checked:document.querySelector('input').checked,model:document.querySelector('[data-testid=accepted]').textContent,count:document.querySelector('[data-testid=count]').textContent})`)).toEqual({checked:false,model:'false',count:'2'})}
for(const mode of ['release','development'])for(const kind of ['checkbox','switch'])for(const reader of ['input','change'])test(`${mode} press beside ${reader} on ${kind} retains the native toggle`,()=>page(`press-${kind}-${reader}`,mode,pressReader));

for(const mode of ['release','development'])test(`${mode} premature click repair fails the native toggle check`,async()=>{await expect(page('press-checkbox-input',mode,pressReader,s=>once(s,"const click=e.type==='click'&&n._reader,edit=n._edit;",'const click=false,edit=n._edit;'))).rejects.toThrow('checked')});
async function cancelGesture(kind,e,send){
 const selector=kind==='select'?'select':'input';
 await e(`globalThis.cancelEvents=[];for(const type of ['input','change','keydown','pointercancel'])document.querySelector('${selector}').addEventListener(type,e=>cancelEvents.push([e.type,e.key,e.target.value]))`);
 if(kind==='select'){await e(`(()=>{const n=document.querySelector('select');n.focus();n.value='c';n.dispatchEvent(new Event('input'));n.addEventListener('keydown',e=>{if(e.key==='Escape')n.value='b'})})()`)}else{await send('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:1});await send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[await point(e,'input',.2)]});await send('Input.dispatchTouchEvent',{type:'touchMove',touchPoints:[await point(e,'input',.8)]})}
 // The touch dispatch reply can arrive before Chrome delivers the input.
 const saw=event=>fixtureReady({evaluate:e},kind+' '+event,`cancelEvents.some(([type])=>type==='${event}')`);
 await saw('input');
 await e(`globalThis.cancelWork={repairs:0,reads:0,turns:0};globalThis.cancelStart=performance.now()`);
 console.info('CANCEL_BEFORE_'+kind+'='+JSON.stringify(await e(`({events:cancelEvents,value:document.querySelector('${selector}').value,observation:(document.querySelector('${selector}')._offer??null),model:document.querySelector('[data-testid=accepted]').textContent})`)));
 if(kind==='select')await key(send,'Escape','Escape',27);else await send('Input.dispatchTouchEvent',{type:'touchCancel',touchPoints:[]});
 if(kind==='range')await saw('pointercancel');
 await e(`new Promise(done=>setTimeout(done,0))`);
 const r=await e(`({events:cancelEvents,value:document.querySelector('${selector}').value,observation:(document.querySelector('${selector}')._offer??null),model:document.querySelector('[data-testid=accepted]').textContent})`);
 console.info('CANCEL_AFTER_'+kind+'='+JSON.stringify(r));
 expect(r.events.some(e=>e[0]==='input')).toBe(true);expect(r.events.some(e=>e[0]==='change')).toBe(false);if(kind==='range')expect(r.events.filter(e=>e[0]==='pointercancel').length).toBe(1);
 expect(r.observation).toBeNull();expect(r.value).toBe(r.model);return e(`({...cancelWork,ms:performance.now()-cancelStart})`);
}
for(const mode of ['release','development'])for(const kind of ['range','select'])test(`${mode} cancelled ${kind} immediately drops its observation and paints the model`,()=>page(`late-change-${kind}-8`,mode,(e,send)=>cancelGesture(kind,e,send)));

for(const mode of ['release','development'])for(const kind of ['range','select'])test(`${mode} missing ${kind} cancellation fails immediate observation cleanup`,async()=>{await expect(page(`late-change-${kind}-8`,mode,(e,send)=>cancelGesture(kind,e,send),s=>once(s,"const edit=n._edit;controlRetire(n);","const edit=n._edit;"))).rejects.toThrow('toBeNull')});

function cancelProbe(s,excess=false){s=once(s,'function controlRepair(n,write=false){','function controlRepair(n,write=false){if(globalThis.cancelWork)cancelWork.repairs++;');s=once(s,'function controlRead(n){','function controlRead(n){if(globalThis.cancelWork)cancelWork.reads++;');s=once(s,'function turn(body){','function turn(body){if(globalThis.cancelWork)cancelWork.turns++;');if(excess)s=once(s,'function controlCancel(n){','function controlCancel(n){if(r.contains(n))controlRepair(n);');return s}
function cancelWorkFails(r){return r.repairs!==1||r.reads!==0||r.turns!==0}
for(const mode of ['release','development'])for(const kind of ['range','select'])test(`${mode} ${kind} cancel costs one repair and no read or turn beside 8 and 64 controls`,async()=>{for(const n of [8,64]){const r=await page(`late-change-${kind}-${n}`,mode,(e,send)=>cancelGesture(kind,e,send),s=>cancelProbe(s));expect(cancelWorkFails(r),JSON.stringify(r)).toBe(false);console.info(`CANCEL_WORK_${mode}_${kind}_${n}=`+JSON.stringify(r));const seed=await page(`late-change-${kind}-${n}`,mode,(e,send)=>cancelGesture(kind,e,send),s=>cancelProbe(s,true));expect(cancelWorkFails(seed)).toBe(true)}});

async function lateChange(e,send,kind){
 const selector=kind==='range'?'input':'select',initial=kind==='range'?'2':'b';
 await e(`(()=>{
   const n=document.querySelector('${selector}');
   n.focus();
   globalThis.lateChanges=0;
   n.addEventListener('${kind==='range'?'pointercancel':'keydown'}',e=>{
     if(e.type==='keydown'&&e.key!=='Escape')return;
     lateChanges++;
     n.dispatchEvent(new Event('change'));
   });
 })()`);
 if(kind==='range'){
  await send('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:1});
  await send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[await point(e,selector,.2)]});
  await send('Input.dispatchTouchEvent',{type:'touchMove',touchPoints:[await point(e,selector,.8)]});
 }else await e(`const n=document.querySelector('select');n.value='c';n.dispatchEvent(new Event('input'))`);
 await fixtureReady({evaluate:e},kind+' offer',`document.querySelector('${selector}')._offer?.value!==undefined`);
 const read=()=>e(`({
   model:document.querySelector('[data-testid=accepted]').textContent,
   edits:Number(document.querySelector('[data-testid=edits]').textContent),
   value:document.querySelector('${selector}').value
 })`);
 expect(await read()).toMatchObject({model:initial,edits:0});
 await e('globalThis.cancelWork={repairs:0,reads:0,turns:0};globalThis.cancelStart=performance.now()');
 if(kind==='range')await send('Input.dispatchTouchEvent',{type:'touchCancel',touchPoints:[]});
 else await key(send,'Escape','Escape',27);
 await fixtureReady({evaluate:e},kind+' cancel','lateChanges>0');
 // The cancel handler posts the repair after the event.
 await e('new Promise(done=>setTimeout(done,0))');
 expect(await e('lateChanges')).toBe(1);
 expect(await read()).toEqual({model:initial,edits:0,value:initial});
 return {read,work:await e('({...cancelWork,ms:performance.now()-cancelStart})')};
}

async function nextControlGesture(e,send,kind,pointer,read){
 if(pointer){
  await send('Emulation.setTouchEmulationEnabled',{enabled:false});
  const p=await point(e,'input',.8);
  for(const type of ['mousePressed','mouseReleased'])await send('Input.dispatchMouseEvent',{type,...p,button:'left',clickCount:1});
  const accepted=await read();
  expect(accepted.edits).toBe(1);
  expect(Number(accepted.model)).toBeGreaterThan(2);
  expect(accepted.value).toBe(accepted.model);
 }else if(kind==='range'){
  await e("document.querySelector('input').focus()");
  await key(send,'ArrowRight','ArrowRight',39);
  expect(await read()).toEqual({model:'3',edits:1,value:'3'});
 }else{
  await selectByTyping(e,send,'g','c');
  expect(await read()).toEqual({model:'c',edits:1,value:'c'});
 }
}

for(const mode of ['release','development'])for(const kind of ['range','select']){
 test(`${mode} ${kind} late change after cancellation leaves the accepted record`,async()=>{
  for(const n of [8,64])await page(`late-change-${kind}-${n}`,mode,async(e,send)=>{
   const {read,work}=await lateChange(e,send,kind);
   if(mode==='development'){
    expect(cancelWorkFails(work),JSON.stringify(work)).toBe(false);
    console.info(`LATE_CHANGE_WORK_${kind}_${n}=`+JSON.stringify(work));
   }
   await nextControlGesture(e,send,kind,kind==='range'&&n===64,read);
  },mode==='development'?cancelProbe:undefined);
 });
 test(`${mode} ${kind} late change without the cancelled guard commits the aborted gesture`,async()=>{
  await expect(page(`late-change-${kind}-8`,mode,(e,send)=>lateChange(e,send,kind),
   s=>once(s,ended,''))).rejects.toThrow('edits');
 });
}
for(const mode of ['release','development'])test(`${mode} retaining the cancelled mark blocks the next gesture`,async()=>{
 await expect(page('late-change-range-64',mode,async(e,send)=>{
  const {read}=await lateChange(e,send,'range');
  await nextControlGesture(e,send,'range',false,read);
 },s=>once(s,'if(change&&n._ended!==undefined&&n._ended===n._edit)',stale))).rejects.toThrow('1');
});
for(const kind of ['range','select'])test(`development extra abort work fails the ${kind} late change bound`,async()=>{
 for(const n of [8,64]){
  const {work}=await page(`late-change-${kind}-${n}`,'development',(e,send)=>lateChange(e,send,kind),s=>cancelProbe(s,true));
  expect(cancelWorkFails(work),JSON.stringify(work)).toBe(true);
 }
});
async function refusedText(e,send,composition=false){
 await e(`(()=>{const n=document.querySelector('input');n.focus();n.select()})()`);
 if(composition){await send('Input.imeSetComposition',{text:'draft',selectionStart:5,selectionEnd:5});expect(await e(`document.querySelector('input').value`)).toBe('draft');await send('Input.insertText',{text:'draft'})}else await send('Input.insertText',{text:'draft'});
 expect(await e(`({value:document.querySelector('input').value,model:document.querySelector('[data-testid=accepted]').textContent})`)).toEqual({value:'Initial',model:'Initial'});
}
for(const mode of ['release','development'])for(const composition of [false,true])test(`${mode} refused text ${composition?'composition commit':'input'} restores the accepted text without binding caching`,()=>page('refused-text',mode,(e,send)=>refusedText(e,send,composition)));

for(const mode of ['release','development']){
 for(const composition of [false,true])test(`${mode} text repair also works without a native value reader ${composition}`,()=>page('refused-text-no-reader',mode,(e,send)=>refusedText(e,send,composition)));
 for(const composition of [false,true])test(`${mode} missing ordinary text repair fails ${composition?'composition':'typing'}`,async()=>{await expect(page('refused-text',mode,(e,send)=>refusedText(e,send,composition),s=>once(s,'function controlRepair(n,write=false){','function controlRepair(n,write=false){if(!write)return;'))).rejects.toThrow('Initial')});
 test(`${mode} a cancelled composition retains the accepted text`,()=>page('refused-text',mode,async(e,send)=>{await e(`(()=>{const n=document.querySelector('input');n.focus();n.select()})()`);await send('Input.imeSetComposition',{text:'draft',selectionStart:5,selectionEnd:5});expect(await e(`document.querySelector('input').value`)).toBe('draft');await send('Input.imeSetComposition',{text:'',selectionStart:0,selectionEnd:0});expect(await e(`document.querySelector('input').value`)).toBe('Initial');expect(await e(`document.querySelector('[data-testid=accepted]').textContent`)).toBe('Initial')}));
}

function textProbe(s,excess=false){
 s=once(s,'<script>(()=>{',`<script>(()=>{globalThis.textWork={writes:0,turns:0};
 const proto=HTMLInputElement.prototype,value=Object.getOwnPropertyDescriptor(proto,'value');
 const count=write=>function(...args){textWork.writes++;return write.apply(this,args)};
 Object.defineProperty(proto,'value',{...value,set:count(value.set)});
 proto.setRangeText=count(proto.setRangeText);`);s=once(s,'function turn(body){','function turn(body){textWork.turns++;');if(excess)s=once(s,settlement(s),`${settlement(s)};n.value=n.model;`);return s}
function textWorkFails(r){return r.writes!==1||r.turns!==1}
for(const mode of ['release','development'])test(`${mode} refused text costs one turn and one write at 8 and 64 siblings`,async()=>{for(const n of [8,64])for(const seed of [false,true]){const r=await page(`refused-text-${n}`,mode,async(e,send)=>{await e(`textWork.writes=textWork.turns=0;globalThis.textStart=performance.now()`);await refusedText(e,send);return e(`({...textWork,ms:performance.now()-textStart})`)},s=>textProbe(s,seed));expect(textWorkFails(r),JSON.stringify(r)).toBe(seed);if(!seed)console.info(`TEXT_WORK_${mode}_${n}=`+JSON.stringify(r))}});
async function rebuiltChoice(e,send,choice){const expected=choice==='b'?['b','b']:['',''];expect(await e(`[...document.querySelectorAll('select')].map(n=>n.value)`)).toEqual(expected);await e(`globalThis.previousSelects=[...document.querySelectorAll('select')]`);await click(e,send,'button');expect(await e(`[...document.querySelectorAll('select')].every(n=>!previousSelects.includes(n))`)).toBe(true);expect(await e(`[...document.querySelectorAll('select')].map(n=>n.value)`)).toEqual(expected);expect(await e(`[...document.querySelectorAll('select')].map(n=>n.selectedIndex)`)).toEqual(choice==='b'?[2,2]:[0,0])}
for(const mode of ['release','development'])for(const choice of ['b','missing'])test(`${mode} constant select ${choice} retains its initial identity after real keyed recreation`,()=>page(`constant-${choice}`,mode,(e,send)=>rebuiltChoice(e,send,choice)));
for(const mode of ['release','development'])test(`${mode} losing the mounted choice fails real keyed recreation`,async()=>{await expect(page('constant-b',mode,(e,send)=>rebuiltChoice(e,send,'b'),s=>once(s,'function controlSelect(n,write){','function controlSelect(n,write){return;'))).rejects.toThrow('b')});

const rangeValue="Number(document.querySelector('input').value)";
function inspectColdRange(s){return once(s,'<script>(()=>{',`<script>globalThis.coldRange=${rangeValue}</script><script>(()=>{`)}
async function defaultRange(e,send){
 expect(await e('coldRange')).toBe(ranges.default[0]);
 expect(await e(rangeValue)).toBe(ranges.default[0]);
 await e(`document.querySelector('input').focus()`);
 await key(send,'ArrowRight','ArrowRight',39);
 expect(await e(`({value:${rangeValue},model:document.querySelector('[data-testid=accepted]').textContent})`)).toEqual({value:ranges.default[1],model:String(ranges.default[1])});
}
async function decimalRange(e,send){await e(`document.querySelector('input').focus()`);await key(send,'ArrowRight','ArrowRight',39);expect(await e(`({value:Number(document.querySelector('input').value),model:document.querySelector('[data-testid=accepted]').textContent})`)).toEqual({value:.85,model:'0.85'});expect(await e(`controlNumberProbe('0.8500000000000001','0.01','-1','1')`)).toBe(ranges.decimal)}
async function anyRange(e,send){
 const model="Number(document.querySelector('[data-testid=accepted]').textContent)";
 expect(await e("document.querySelector('input').step")).toBe('any');
 await e("document.querySelector('input').focus()");
 await key(send,'End','End',35);
 // The native setter clamps before dispatch. Supply just the raw read to
 // exercise the publisher's own bounds check through the real input reader.
 const values=await e(`(()=>{
   const n=document.querySelector('input'),native=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value');
   return [${model},...['-3.25','0.123456789123'].map(raw=>{
     let unread=true;
     Object.defineProperty(n,'value',{configurable:true,set:native.set,get(){
       if(unread){unread=false;return raw}
       return native.get.call(this);
     }});
     try{n.dispatchEvent(new InputEvent('input',{bubbles:true}))}
     finally{delete n.value}
     return ${model};
   })];
 })()`);
 expect(values).toEqual(ranges.any);
 expect(await e(rangeValue)).toBe(ranges.any[2]);
}
for(const mode of ['release','development']){
 test(`${mode} default-step range agrees with Range sanitize cold and live`,()=>page('range-default-step',mode,defaultRange,inspectColdRange));
 test(`${mode} decimal range reader agrees with Range sanitize`,()=>page('range-decimal',mode,decimalRange,exposeNumber));
}

for(const mode of ['release','development']){
 test(`${mode} missing range minimum changes the cold property with activation intact`,async()=>{
  await expect(page('range-default-step',mode,defaultRange,s=>inspectColdRange(once(s,' min="0.25"','')))).rejects.toThrow('2.25');
 });
 test(`${mode} an untidied number reader fails Range sanitize`,async()=>{await expect(page('range-decimal',mode,decimalRange,s=>exposeNumber(once(s,readFileSync(resolve(import.meta.dir,'../src/range-number.js'),'utf8'),'function controlNumber(value,step,min,max){return Number(value)}')))).rejects.toThrow('0.85')});
 test(`${mode} published step any clamps bounds and preserves precision`,()=>page('range-any',mode,anyRange));
 test(`${mode} step any without the clamp commits the out-of-bounds input`,async()=>{
  await expect(page('range-any',mode,anyRange,s=>once(s,"if(step?.toLowerCase()==='any')return clamped;","if(step?.toLowerCase()==='any')return Number(value);"))).rejects.toThrow('-3.25');
 });
}

function exposeNumber(s){const signature=s.match(/function controlNumber\([^)]*\)\{/)[0];return once(s,signature,'globalThis.controlNumberProbe=controlNumber;'+signature)}
function flatProbe(s,excess=false){
 s=once(s,'<script>(()=>{',"<script>(()=>{globalThis.flatWork={rows:0,scans:0,repairs:0,unrelated:0};const query=Element.prototype.querySelectorAll;Element.prototype.querySelectorAll=function(...args){const result=query.apply(this,args);flatWork.scans+=result.length;return result};");
 s=once(s,'let cursor=parent.firstElementChild;for(const row of rows){','let cursor=parent.firstElementChild;for(const row of rows){flatWork.rows++;');
 s=once(s,'function controlRepair(n,write=false){',"function controlRepair(n,write=false){flatWork.repairs++;if(n.dataset.testid==='retained')flatWork.unrelated++;");
 if(s.includes('const old=new Map(Array.from(parent.children,n=>[n.dataset.k,n]));'))s=once(s,'const old=new Map(Array.from(parent.children,n=>[n.dataset.k,n]));','const old=new Map(Array.from(parent.children,n=>(flatWork.scans++,[n.dataset.k,n])));');else s=once(s,'for(const n of parent.children)old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);','for(const n of parent.children){flatWork.scans++;old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);}');
 if(excess)s=once(s,settlement(s),"for(const c of r.querySelectorAll('input'))controlRepair(c)");return s;
}
function flatFails(r){return r.rows>1||r.scans>1||r.repairs!==1||r.unrelated!==0}
async function flatRun(n,mode,seed=false){return page(`flat-${n}`,mode,async(e,send)=>{await e(`flatWork.rows=flatWork.scans=flatWork.repairs=flatWork.unrelated=0;globalThis.flatStart=performance.now();document.querySelector('input').focus()`);await key(send,' ','Space',32);expect(await e(`document.querySelector('input').checked`)).toBe(false);expect(await e(`document.querySelectorAll('[data-testid=retained]').length`)).toBe(n);return e(`({...flatWork,ms:performance.now()-flatStart})`)},s=>flatProbe(s,seed))}
for(const mode of ['release','development'])test(`${mode} flat controls repair one property without visiting constant siblings`,async()=>{const rows=[];for(const n of [8,64]){const r=await flatRun(n,mode);rows.push(r);console.info(`FLAT_WORK_${mode}_${n}=`+JSON.stringify(r))}expect(rows.filter(flatFails)).toEqual([])});

for(const mode of ['release','development'])test(`${mode} scanning flat siblings fails the same control law`,async()=>{for(const n of [8,64])expect(flatFails(await flatRun(n,mode,true))).toBe(true)});

function checkboxPageBytes(s){const script=s.match(/<script[^>]*>([\s\S]*?)<\/script>/)?.[1];expect(script).toBeDefined();const row=Bun.TOML.parse(readFileSync(resolve(import.meta.dir,'../ratchets/native_checkbox_page.toml'),'utf8')).native_checkbox_page;const size=Buffer.byteLength(script);expect(size).toBeLessThanOrEqual(row.raw);return row.raw-size}
test('release whole checkbox script stays under its publication ratchet',()=>{const html=readFileSync(resolve(temp,'one-checkbox-release.html'),'utf8'),spare=checkboxPageBytes(html);expect(()=>checkboxPageBytes(once(html,'<script>(()=>{','<script>(()=>{'+' '.repeat(spare+1)))).toThrow('toBeLessThanOrEqual')});
for(const mode of ['release','development'])test(`${mode} the whole one-checkbox page handles real input without transport effects`,()=>page('one-checkbox',mode,async(e,send)=>{await click(e,send);expect(await e(`document.querySelector('input').checked`)).toBe(true);await e(`document.querySelector('input').focus()`);await key(send,' ','Space',32);expect(await e(`document.querySelector('input').checked`)).toBe(false);expect(await e('controlRequests')).toBe(0)},s=>once(s,'<script>(()=>{','<script>(()=>{globalThis.controlRequests=0;const controlFetch=fetch;globalThis.fetch=(...args)=>{controlRequests++;return controlFetch(...args)};')));

async function flatAccepted(n,mode,seed=false){return page(`flat-accepted-${n}`,mode,async(e,send)=>{await e(`flatWork.rows=flatWork.scans=flatWork.repairs=flatWork.unrelated=0;globalThis.flatStart=performance.now();document.querySelector('input').focus()`);await key(send,' ','Space',32);expect(await e(`document.querySelector('input').checked`)).toBe(true);expect(await e(`document.querySelectorAll('[data-testid=retained]').length`)).toBe(n);return e(`({...flatWork,ms:performance.now()-flatStart})`)},s=>flatProbe(s,seed))}
function acceptedFlatFails(r){return r.rows>2||r.scans>2||r.repairs>3||r.unrelated!==0}
for(const mode of ['release','development'])test(`${mode} accepted flat checkbox edits do not visit constant siblings`,async()=>{const rows=[];for(const n of [0,8,64]){const r=await flatAccepted(n,mode);rows.push(r);console.info(`FLAT_ACCEPTED_${mode}_${n}=`+JSON.stringify(r))}expect(rows.filter(acceptedFlatFails)).toEqual([])});

for(const mode of ['release','development'])test(`${mode} an excess accepted-flat scan fails the same law`,async()=>{for(const n of [8,64])expect(acceptedFlatFails(await flatAccepted(n,mode,true))).toBe(true)});

for(const mode of ['release','development']){
 test(`${mode} default range agrees cold live and rebuilt`,async()=>{
  const live=await page('range-default-step',mode,async(e,send)=>{await defaultRange(e,send);return e(rangeValue)},inspectColdRange);
  await page('range-default-step-rebuilt',mode,async e=>{
   expect(await e('coldRange')).toBe(live);
   expect(await e(rangeValue)).toBe(live);
  },inspectColdRange);
 });
 test(`${mode} flat Boolean leaves agree with cold rebuilt publications`,async()=>{const read=e=>e(`[...document.querySelectorAll('input')].map(n=>n.checked)`);for(const n of [0,8,64]){const live=await page(`flat-accepted-${n}`,mode,async(e,send)=>{await click(e,send);return read(e)});expect(live).toEqual(Array(n+1).fill(true));expect(live).toEqual(await page(`flat-rebuilt-${n}`,mode,read));expect(live).toEqual(await page(`flat-rebuilt-${n}`,mode,read,s=>s.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,'')))}});
}
for(const mode of ['release','development'])test(`${mode} missing Boolean leaf publication fails the real accepted gesture`,async()=>{for(const n of [8,64])await expect(page(`flat-accepted-${n}`,mode,async(e,send)=>{await click(e,send);expect(await e(`document.querySelector('input').checked`)).toBe(true)},s=>once(s,'function leafCommit(){','function leafCommit(){return;'))).rejects.toThrow('true')});

async function deferredDisabled(e,send){await click(e,send);await e(`new Promise(done=>setTimeout(done,0))`);expect(await e(`({checked:document.querySelector('input').checked,disabled:document.querySelector('input').disabled,model:document.querySelector('[data-testid=accepted]').textContent})`)).toEqual({checked:false,disabled:true,model:'false'})}
async function deferredSelect(e,send){await click(e,send,'select');await key(send,'Escape','Escape',27);await e(`new Promise(done=>setTimeout(done,0))`);expect(await e(`({value:document.querySelector('select').value,model:document.querySelector('[data-testid=accepted]').textContent})`)).toEqual({value:'b',model:'b'})}

async function blockedActivation(e,send,kind,block,gesture){
 const selector=kind==='select'?'select':'input';
 await e(`globalThis.activated=document.querySelector('${selector}')`);
 if(gesture==='Space'){
  await e('activated.focus()');
  await key(send,' ','Space',32);
 }else{
  const p=await point(e,selector,kind==='range'?.2:.5);
  for(const type of ['mousePressed','mouseReleased'])await send('Input.dispatchMouseEvent',{type,...p,button:'left',clickCount:1});
 }
 if(kind==='select')await key(send,'Escape','Escape',27);
 await e('new Promise(done=>setTimeout(done,0))');
 const result=await e(`({
   locked:document.querySelector('[data-testid=locked]').textContent,
   edits:document.querySelector('[data-testid=edits]').textContent,
   model:document.querySelector('[data-testid=accepted]').textContent,
   connected:activated.isConnected,
   blocked:activated.matches(':disabled')||!!activated.closest('[inert]'),
   value:activated.isConnected?String(activated.type==='checkbox'?activated.checked:activated.value):null
 })`);
 const pressed=gesture==='click'||kind==='checkbox';
 const model=kind==='checkbox'?'false':kind==='range'?(pressed?'3':'2'):(pressed?'b':'a');
 const connected=!pressed||block!=='removed';
 expect(result).toEqual({locked:String(pressed),edits:'0',model,connected,blocked:connected&&pressed,value:connected?model:null});
}
// The publisher does not admit fieldsets. Use an actual disabled fieldset at
// the same keyed position to exercise the browser's inherited disabled state.
function fieldset(s){
 const wrapper=s.match(/<div data-k="n1" [^>]*>.*?<\/div>/s)[0];
 s=once(s,wrapper,wrapper.replace(/^<div/,'<fieldset').replace(/<\/div>$/,'</fieldset>'));
 return once(s,"{tag:'div',key:'n1'+k,attrs:{inert:","{tag:'fieldset',key:'n1'+k,attrs:{disabled:");
}
for(const mode of ['release','development'])for(const kind of ['checkbox','range','select'])
for(const block of ['disabled','inert','ancestor','fieldset','removed'])for(const gesture of ['click','Space']){
 const fixture=`blocked-${kind}-${block==='fieldset'?'ancestor':block}`;
 test(`${mode} blocked activation ${kind} ${block} by ${gesture} ends at the accepted record`,
  ()=>page(fixture,mode,(e,send)=>blockedActivation(e,send,kind,block,gesture),block==='fieldset'?fieldset:undefined));
}
for(const mode of ['release','development'])test(`${mode} an own-disabled check admits a change under a disabled fieldset`,async()=>{
 await expect(page('blocked-checkbox-ancestor',mode,
  (e,send)=>blockedActivation(e,send,'checkbox','fieldset','Space'),
  s=>once(fieldset(s),"n.matches(':disabled')||","n.disabled||"))).rejects.toThrow('edits');
});

for(const mode of ['release','development']){
 test(`${mode} regression deferred disabled checkbox activation ends at its accepted model`,()=>page('deferred-disabled',mode,deferredDisabled));
 test(`${mode} regression deferred select Escape ends at its accepted model`,()=>page('deferred-select',mode,deferredSelect));
}

for(const mode of ['release','development']){
 test(`${mode} missing select dismissal repair fails the deferred choice regression`,async()=>{await expect(page('deferred-select',mode,deferredSelect,s=>once(s,fallback,'if(false)controlRepair(n)'))).rejects.toThrow('value')});
}

function activationProbe(s,excess=false){s=once(s,'function controlRead(n){','function controlRead(n){if(globalThis.activationWork)activationWork.reads++;');s=once(s,'function controlRepair(n,write=false){',"function controlRepair(n,write=false){if(globalThis.activationWork){activationWork.repairs++;if(n.dataset.testid==='retained')activationWork.unrelated++;}");s=once(s,'function turn(body){','function turn(body){if(globalThis.activationWork)activationWork.turns++;');if(excess)s=once(s,fallback,`if(globalThis.activationWork)activationWork.unrelated+=r.querySelectorAll('input,select').length-1;${fallback}`);return s}
function activationFails(r){return r.reads!==0||r.turns!==1||r.repairs>4||r.unrelated!==0}
for(const mode of ['release','development'])for(const kind of ['disabled','select'])test(`${mode} deferred ${kind} activation work stays bounded beside 8 and 64 controls`,async()=>{for(const n of [8,64])for(const seed of [false,true]){const result=await page(`deferred-${kind}-${n}`,mode,async(e,send)=>{await e(`globalThis.activationWork={reads:0,turns:0,repairs:0,unrelated:0};globalThis.activationStart=performance.now()`);await (kind==='disabled'?deferredDisabled:deferredSelect)(e,send);return e(`({...activationWork,ms:performance.now()-activationStart})`)},s=>activationProbe(s,seed));expect(activationFails(result),JSON.stringify(result)).toBe(seed);if(!seed)console.info(`ACTIVATION_WORK_${mode}_${kind}_${n}=`+JSON.stringify(result))}});
async function unreadTurn(e,send,counterOnly=false){
 await click(e,send);
 expect(await e(`document.querySelector('input').checked`),'immediate unread repair').toBe(true);
 await click(e,send,'[data-testid=bump]');
 expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('1');
 expect(await e(`document.querySelector('input').checked`)).toBe(true);
 if(counterOnly)return;
 await click(e,send,'[data-testid=toggle]');
 expect(await e(`document.querySelector('input').checked`)).toBe(false);
}
function unreadProbe(s,excess=false){
 s=flatProbe(s);
 s=once(s,'function turn(body){','function turn(body){if(globalThis.flatWork)flatWork.turns++;');
 if(excess)s=once(s,'if(n._control===1&&!n._reader)controlRepair(n)',"for(const c of r.querySelectorAll('input'))if(c._control===1&&!c._reader)controlRepair(c)");
 return s;
}
function unreadFails(r){return r.turns!==1||r.repairs!==1||r.unrelated!==0||r.rows>8||r.scans>8}
for(const mode of ['release','development']){
 test(`${mode} an unread checkbox repairs at the event and the next counter turn stays quiet`,async()=>{
  for(const n of [8,64])for(const seed of [false,true]){
   const result=await page(`dirty-${n}`,mode,async(e,send)=>{
    await e('Object.keys(flatWork).forEach(key=>flatWork[key]=0);globalThis.unreadStart=performance.now()');
    await unreadTurn(e,send,true);
    return e('({...flatWork,ms:performance.now()-unreadStart})');
   },s=>unreadProbe(s,seed));
   expect(unreadFails(result),JSON.stringify(result)).toBe(seed);
   if(!seed)console.info(`UNREAD_WORK_${mode}_${n}=`+JSON.stringify(result));
  }
 });
 test(`${mode} missing delegated repair leaves the unread checkbox toggled`,async()=>{
  await expect(page('dirty-8',mode,unreadTurn,s=>once(s,"r.addEventListener('input',controlObserve,true);",''))).rejects.toThrow('immediate unread repair');
 });
 test(`${mode} an unread checkbox and its counter agree with a cold rebuild`,async()=>{
  const read=e=>e(`({checks:[...document.querySelectorAll('input')].map(n=>n.checked),count:document.querySelector('[data-testid=count]').textContent})`);
  for(const n of [0,8,64]){
   const live=await page(`dirty-${n}`,mode,async(e,send)=>{await unreadTurn(e,send,true);return read(e)});
   for(const cold of [false,true])expect(live).toEqual(await page(`dirty-rebuilt-${n}`,mode,read,s=>cold?s.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,''):s));
  }
 });
 test(`${mode} a refused counter turn leaves the repaired checkbox and accepted counter`,()=>page('dirty-refused-8',mode,async(e,send)=>{
  await click(e,send);
  await click(e,send,'[data-testid=bump]');
  expect(await e(`[document.querySelector('input').checked,document.querySelector('[data-testid=count]').textContent]`)).toEqual([true,'0']);
  await click(e,send,'[data-testid=settle]');
  expect(await e(`[document.querySelector('input').checked,document.querySelector('[data-testid=count]').textContent]`)).toEqual([true,'1']);
 }));
}
test('the unread input listener is omitted when every controlled node has a reader',()=>{
 for(const mode of ['release','development']){
  expect(readFileSync(resolve(temp,`one-checkbox-${mode}.html`),'utf8').includes('const controlObserve=')).toBe(false);
  expect(readFileSync(resolve(temp,`dirty-8-${mode}.html`),'utf8').includes('const controlObserve=')).toBe(true);
 }
});
async function endpoints(e,send,i){const expected=JSON.parse(readFileSync(resolve(temp,'endpoint-oracle.json'),'utf8'))[i];await e(`document.querySelector('input').focus()`);for(const [at,name,number] of [[0,'Home',36],[1,'End',35]]){await key(send,name,name,number);expect(await e(`Number(document.querySelector('[data-testid=accepted]').textContent)`)).toBe(expected[at])}}
for(const mode of ['release','development'])test(`${mode} regression subnanodecimal range endpoints agree with the runner`,async()=>{for(const i of [0,1,2])await page(`endpoint-${i}`,mode,(e,send)=>endpoints(e,send,i))});

async function endpointHome(e,send){const expected=JSON.parse(readFileSync(resolve(temp,'endpoint-oracle.json'),'utf8'))[0][0];await e(`document.querySelector('input').focus()`);await key(send,'Home','Home',36);expect(await e(`Number(document.querySelector('[data-testid=accepted]').textContent)`)).toBe(expected)}
for(const mode of ['release','development'])test(`${mode} regression Home retains the subnanodecimal minimum`,()=>page('endpoint-0',mode,endpointHome));

async function numericOracle(e){const rows=JSON.parse(readFileSync(resolve(temp,'numeric-oracle.json'),'utf8'));expect(rows.length).toBeGreaterThanOrEqual(49);expect(await e(`(${JSON.stringify(rows)}).map(row=>controlNumberProbe(...row.slice(0,4)))`)).toEqual(rows.map(row=>row[4]))}
for(const mode of ['release','development'])test(`${mode} complete range reader operation agrees with 49 runner cases`,()=>page('range-decimal',mode,numericOracle,exposeNumber));

const numericSeeds=[
 ['initial clamp','clamped=Math.min(hi,Math.max(lo,Number(value)))','clamped=Number(value)'],
 ['step snapping','let snapped=lo+Math.floor((clamped-lo)/size+0.5)*size;','let snapped=clamped;'],
 ['upper step','if(snapped>hi)snapped-=size;',''],
 ['decimal rounding','const tidy=Math.round(Math.abs(snapped)*1e9)/1e9*Math.sign(snapped);','const tidy=snapped;'],
 ['final clamp','return Math.min(hi,Math.max(lo,tidy));','return tidy;'],
 ['any precision',"if(step?.toLowerCase()==='any')return clamped;",'']
];
for(const mode of ['release','development'])for(const [name,anchor,replacement] of numericSeeds)test(`${mode} missing range ${name} fails the runner comparison`,async()=>{await expect(page('range-decimal',mode,numericOracle,s=>exposeNumber(once(s,anchor,replacement)))).rejects.toThrow('toEqual')});
function numberWorkProbe(s,excess=false){s=once(s,'function controlNumber(value,step,min,max){','function controlNumber(value,step,min,max){if(globalThis.numberWork)numberWork.conversions++;');s=once(s,'function controlRead(n){','function controlRead(n){if(globalThis.numberWork)numberWork.reads++;');s=once(s,'function turn(body){','function turn(body){if(globalThis.numberWork)numberWork.turns++;');if(excess)s=once(s,'return Math.min(hi,Math.max(lo,tidy));','if(!globalThis.numberSeed){globalThis.numberSeed=true;try{controlNumber(value,step,min,max)}finally{globalThis.numberSeed=false}}return Math.min(hi,Math.max(lo,tidy));');return s}
function numberFails(r){return r.conversions!==2||r.reads!==2||r.turns!==2}
for(const mode of ['release','development'])test(`${mode} range endpoints convert once per reader beside 8 and 64 controls`,async()=>{for(const n of [8,64])for(const seed of [false,true]){const result=await page(`endpoint-0-${n}`,mode,async(e,send)=>{await e(`globalThis.numberWork={conversions:0,reads:0,turns:0};globalThis.numberStart=performance.now()`);await endpoints(e,send,0);return e(`({...numberWork,ms:performance.now()-numberStart})`)},s=>numberWorkProbe(s,seed));expect(numberFails(result),JSON.stringify(result)).toBe(seed);if(!seed)console.info(`NUMBER_WORK_${mode}_${n}=`+JSON.stringify(result))}});
for(const mode of ['release','development'])test(`${mode} range endpoints agree live and rebuilt before and after activation`,async()=>{const read=e=>e(`({value:document.querySelector('input').value,model:document.querySelector('[data-testid=accepted]').textContent})`);for(const i of [0,1,2]){const live=await page(`endpoint-${i}`,mode,async(e,send)=>{await endpoints(e,send,i);return read(e)});for(const cold of [false,true])expect(live).toEqual(await page(`endpoint-rebuilt-${i}`,mode,read,s=>cold?s.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,''):s))}});

for(const mode of ['release','development'])test(`${mode} missing observed range bounds fails the native Home regression`,async()=>{await expect(page('endpoint-0',mode,endpointHome,s=>once(s,'step:n.step,min:n.min,max:n.max','step:n.step'))).rejects.toThrow('1e-10')});

for(const mode of ['release','development'])test(`${mode} deferred activation repairs agree with cold rebuilt states`,async()=>{for(const kind of ['disabled','select']){const read=e=>e(kind==='disabled'?`({checked:document.querySelector('input').checked,disabled:document.querySelector('input').disabled,model:document.querySelector('[data-testid=accepted]').textContent})`:`({value:document.querySelector('select').value,model:document.querySelector('[data-testid=accepted]').textContent})`);const live=await page(`deferred-${kind}`,mode,async(e,send)=>{await (kind==='disabled'?deferredDisabled:deferredSelect)(e,send);return read(e)});for(const cold of [false,true])expect(live).toEqual(await page(`deferred-${kind}-rebuilt`,mode,read,s=>cold?s.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,''):s))}});

const coldMarkup=s=>s.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,'');
const listCount=e=>e("document.querySelector('[data-testid=count]').textContent");
async function countInList(e,send,windowed=false){
 expect(await listCount(e)).toBe('0');
 await click(e,send,'[data-testid=bump]');
 if(windowed)await e('new Promise(resolve=>requestAnimationFrame(resolve))');
 expect(await listCount(e)).toBe('1');
}
function copiedLeaf(s){
 const row=s.match(/kept\('n7',k,\[(?:hostStyles,)?s0\],.+?(?=,kept\('n8')/)?.[0];
 expect(row).toContain('"count"');
 const kept=row.includes('[hostStyles,s0]')?'hostStyles':'';
 const inputs=kept?`${kept},s0`:'s0';
 const leaf=once(row,`kept('n7',k,[${inputs}],`,`leaf('n7',k,()=>[${inputs}],`).slice(0,-1)+',[0])';
 s=once(once(s,'const leafInputs=[1];','const leafInputs=[0,1];'),row,leaf);
 for(const n of ['n0','n6'])s=once(s,`kept('${n}',k,[${inputs}],`,`kept('${n}',k,[${kept}],`);
 return s;
}
for(const mode of ['release','development']){
 test(`${mode} counter directly in a copied list row updates and agrees with a cold rebuild`,async()=>{
  await page('list-counter',mode,countInList);
  await page('list-counter-styled',mode,(e,send)=>countInList(e,send,true));
  for(const mutate of [undefined,coldMarkup])expect(await page('list-counter-rebuilt',mode,listCount,mutate)).toBe('1');
 });
 test(`${mode} subscribing a copied list row freezes the counter`,async()=>{
  await expect(page('list-counter',mode,countInList,copiedLeaf)).rejects.toThrow('Received: "0"');
 });
}

async function changeAfterEscape(e,send,pending,withInput=pending){
 await e(`document.querySelector('select').focus()`);
 if(pending)await e(`document.querySelector('select').dispatchEvent(new Event('input'))`);
 await key(send,'Escape','Escape',27);
 await e(`(()=>{const n=document.querySelector('select');n.value='c';${withInput?"n.dispatchEvent(new Event('input'));":''}n.dispatchEvent(new Event('change'));})()`);
 const state=await selectState(e);
 expect(state).toEqual({value:'c',model:'c',edits:'1'});
 return state;
}
const selectState=e=>e(`({
 value:document.querySelector('select').value,
 model:document.querySelector('[data-testid=accepted]').textContent,
 edits:document.querySelector('[data-testid=edits]').textContent
})`);
for(const mode of ['release','development']){
 for(const [pending,withInput] of [[false,false],[false,true],[true,true]])test(
  `${mode} ${pending?'cancelled select gesture':'closed select Escape'} accepts ${withInput?'input then change':'change alone'}`,
  ()=>page('late-change-select-8',mode,(e,send)=>changeAfterEscape(e,send,pending,withInput)));
 test(`${mode} a change after Escape agrees with both cold and activated markup`,async()=>{
  const live=await page('select-after-escape-paired',mode,(e,send)=>changeAfterEscape(e,send,true));
  for(const mutate of [undefined,coldMarkup])expect(await page('select-after-escape-rebuilt',mode,selectState,mutate)).toEqual(live);
 });
 for(const [pending,anchor,replacement] of [
  [false,"if(e.key==='Escape'&&n._offer)controlCancel(n)","if(e.key==='Escape'){n._ended=n._edit??=0;controlCancel(n)}"],
  [true,'if(change&&n._ended!==undefined&&n._ended===n._edit)',stale],
 ])test(`${mode} a stale mark suppresses ${pending?'fresh input and change':'change after closed Escape'}`,async()=>{
  await expect(page('late-change-select-8',mode,(e,send)=>changeAfterEscape(e,send,pending),s=>once(s,anchor,replacement))).rejects.toThrow('edits');
 });
 test(`${mode} a stale mark suppresses change after an authored input reader`,async()=>{
  await expect(page('select-after-escape-paired',mode,(e,send)=>changeAfterEscape(e,send,true),
   s=>once(s,'if(change&&n._ended!==undefined&&n._ended===n._edit)',stale))).rejects.toThrow('edits');
 });
}

async function decimalGrammar(e){
 const rows=JSON.parse(readFileSync(resolve(temp,'range-grammar.json'),'utf8'));
 expect(rows.length).toBe(33);
 const actual=await e(`(${JSON.stringify(rows)}).map(([s,...args])=>controlNumberProbe(...args.slice(0,4)))`);
 expect(rows.flatMap(([s,value,step,min,max,expected],i)=>
   actual[i]===expected?[]:[{s,value,step,min,max,expected,actual:actual[i]}])).toEqual([]);
}
async function hexStep(e,send){
 await e("document.querySelector('input').focus()");
 await key(send,'ArrowRight','ArrowRight',39);
 const state=await rangeState(e);
 expect(state).toEqual({model:'3',value:'3'});
 return state;
}
const rangeState=e=>e(`({
 model:document.querySelector('[data-testid=accepted]').textContent,
 value:document.querySelector('input').value
})`);
const legacyNumber=s=>once(s,
 "const number=(s,f)=>/^[+-]?(?:\\d+\\.?\\d*|\\.\\d+)(?:e[+-]?\\d+)?$/i.test(s)&&Number.isFinite(+s)?+s:f;",
 "const number=(s,f)=>s&&Number.isFinite(+s)?+s:f;");
for(const mode of ['release','development']){
 test(`${mode} native range with hexadecimal step advances by one and agrees with a rebuild`,async()=>{
  const live=await page('range-hex',mode,hexStep);
  for(const mutate of [undefined,coldMarkup])expect(await page('range-hex-rebuilt',mode,rangeState,mutate)).toEqual(live);
 });
 test(`${mode} finite decimal grammar agrees with the runner for all range attributes`,()=>page('range-decimal',mode,decimalGrammar,exposeNumber));
 test(`${mode} a permissive numeric parser disagrees with the runner`,async()=>{
  await expect(page('range-decimal',mode,decimalGrammar,s=>exposeNumber(legacyNumber(s)))).rejects.toThrow('0x10');
 });
}

function retiredProbe(s){
 return once(s,'const controlObserve=e=>{','const controlObserve=e=>{globalThis.coldControlReads=(globalThis.coldControlReads||0)+1;');
}
async function retiredRoute(e,send,n){
 await click(e,send);
 expect(await e("document.querySelector('input').checked")).toBe(true);
 await e('import(regionPress).then(()=>{})');
 await click(e,send,'[data-testid=next]');
 await fixtureReady({evaluate:e},'live route',"location.pathname==='/next' && !!document.querySelector('[data-testid=mount]')");
 const result=await e(`(()=>{
  const before=globalThis.coldControlReads||0;
  const toggle=document.querySelector('[data-testid=mount]');
  for(let i=0;i<${n};i++){
   const control=document.querySelector('input');
   control.click();
   if(!control.checked)throw Error('Unread checkbox was left edited');
   toggle.click();
   if(control.isConnected)throw Error('Continuation failed to remove the control');
   toggle.click();
  }
  return (globalThis.coldControlReads||0)-before;
 })()`);
 expect(result,'retired listener invocations').toBe(0);
}
for(const n of [8,64]){
 test(`release cold unread listener retires across ${n} route rounds`,()=>page('retire-dynamic','release',(e,send)=>retiredRoute(e,send,n),retiredProbe));
 test(`release a still-registered cold listener fails after ${n} route rounds`,async()=>{
  await expect(page('retire-dynamic','release',(e,send)=>retiredRoute(e,send,n),
   s=>retiredProbe(once(s,"r.removeEventListener('input',controlObserve,true);",'')))).rejects.toThrow('retired listener invocations');
 });
}
for(const mode of ['release','development'])test(`${mode} scalar cold route settles its unread control at the edit`,()=>page('retire-scalar',mode,(e,send)=>unreadTurn(e,send,true)));
