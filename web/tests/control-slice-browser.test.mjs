import {beforeAll,afterAll,test,expect} from 'bun:test';
import {readFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady,selectByTyping} from './support/browser.mjs';
let browser,server,temp,html,site,assetGate,activationCode,optionRequests=0;
const seedFailures=[];
function once(s,a,b){const count=s.split(a).length-1;if(count!==1){seedFailures.push({anchor:a,count});throw Error('seed needs one anchor: '+a)}return s.replace(a,b)}
beforeAll(async()=>{
 temp=mkdtempSync(resolve(tmpdir(),'exact-control-slice-'));
 const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','control_slice'],{env:{...process.env,EXACT_NATIVE_CONTROLS:temp},stdout:'inherit',stderr:'inherit'});
 expect(await child.exited).toBe(0);
 server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:async request=>{const path=new URL(request.url).pathname;if(path==='/options')return Response.json([{id:'a'+(++optionRequests),value:'a'},{id:'b'+optionRequests,value:'b'}]);if(path==='/typing-choices')return Response.json([{name:'Choice'}]);if(path==='/leave')return new Response('<!doctype html><title>Away</title>',{headers:{'content-type':'text/html'}});if(path==='/activation.js'){if(assetGate)await assetGate;return new Response(activationCode,{headers:{'content-type':'text/javascript'}})}if(path.endsWith('.js'))return new Response(Bun.file(resolve(site,'.'+path)),{headers:{'content-type':'text/javascript'}});return new Response(html,{headers:{'content-type':'text/html'}})}});
 browser=await cdpBrowser({needs:['bfcache']});
},120000);
afterAll(async()=>{await browser?.close();server?.stop(true);if(temp)rmSync(temp,{recursive:true,force:true});expect(seedFailures).toEqual([])});
async function page(name,mode,check,mutate=s=>s,ready=`document.readyState==='complete'`,base=temp){
 optionRequests=0;site=resolve(base,`${name}-${mode}`);html=mutate(readFileSync(resolve(site,'index.html'),'utf8').replaceAll('https://controls.example',server.url.origin));
 const {targetId,sessionId}=await browser.page(),send=(m,p={})=>browser.cdp.send(m,p,sessionId);
 const e=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value};
 try{await send('Page.enable');await send('Accessibility.enable');await send('Page.addScriptToEvaluateOnNewDocument',{source:"globalThis.pageErrors=[];globalThis.pageShows=[];addEventListener('pageshow',e=>pageShows.push(e.persisted));addEventListener('error',e=>pageErrors.push(e.message));"});await send('Page.navigate',{url:server.url.href});await fixtureReady({evaluate:e},name,ready);const result=await check(e,send);expect(await e('pageErrors')).toEqual([]);return result;}finally{const errors=await e('pageErrors');if(errors?.length)seedFailures.push({name,mode,errors});await browser.cdp.send('Target.closeTarget',{targetId})}
}
async function key(send,key,code,number){await send('Input.dispatchKeyEvent',{type:'keyDown',key,code,windowsVirtualKeyCode:number});await send('Input.dispatchKeyEvent',{type:'keyUp',key,code,windowsVirtualKeyCode:number})}
for (const mode of ['release', 'development']) {
  test(`${mode} authored hook text publishes and remains editable`, () => page('authored-hook-text', mode, async (e, send) => {
    const field = "document.querySelector('[data-testid=typed]')";
    const read = () => e(`[${field}.value,document.querySelector('[data-testid=accepted]').textContent]`);
    const authored = 'node._press=row.press;';
    expect(await read()).toEqual([authored, authored]);
    await e(`${field}.select()`);
    await send('Input.insertText', { text: 'Changed' });
    expect(await read()).toEqual(['Changed', 'Changed']);
  }));
}
async function detachedEdit(e) {
  expect(await e(`(()=>{
    const mount=document.body, field=mount.querySelector('[data-testid=typed]');
    const accepted=mount.querySelector('[data-testid=accepted]');
    const before=accepted.textContent;
    mount.remove();
    field.value='Detached';
    field.dispatchEvent(new InputEvent('input',{bubbles:true}));
    return accepted.textContent===before;
  })()`), 'the detached mount keeps its accepted value').toBe(true);
}
for (const mode of ['release', 'development']) {
  test(`${mode} a detached mount drops an input`, () => page('authored-hook-text', mode, detachedEdit));
  test(`${mode} a missing mount check admits the detached input`, async () => {
    await expect(page('authored-hook-text', mode, detachedEdit, s =>
      once(s, 'if(!r.isConnected||!r.contains(n))', 'if(!r.contains(n))')))
      .rejects.toThrow('the detached mount keeps its accepted value');
  });
}
async function typing(e, send, {paste = false} = {}) {
 const field = 'document.querySelector("[data-testid=typed]")';
 const read = () => e(`[${field}.value,document.querySelector('[data-testid=accepted]').textContent]`);
 await e(`{
   const n = ${field};
   globalThis.offeredEdits = [];
   n.addEventListener('beforeinput', event => offeredEdits.push([event.inputType, event.isTrusted]));
   n.focus();
   n.setSelectionRange(n.value.length, n.value.length);
 }`);
 const initial = 'Initial';
 expect(await read()).toEqual([initial,initial]);
 const actual = [];
 const values = [];
 for (const letter of 'abc') {
   const upper = letter.toUpperCase();
   const params = {key:letter, code:'Key'+upper, windowsVirtualKeyCode:upper.charCodeAt(0)};
   await send('Input.dispatchKeyEvent', {type:'keyDown', ...params, text:letter});
   await send('Input.dispatchKeyEvent', {type:'keyUp', ...params});
   actual.push(await read());
   values.push((values.at(-1) ?? initial) + letter);
 }
 const edits = ['insertText', 'insertText', 'insertText'];
 if (paste) {
   await key(send, 'Backspace', 'Backspace', 8);
   actual.push(await read());
   await browser.cdp.send('Browser.grantPermissions', {origin:server.url.origin, browserContextId:browser.browserContextId, permissions:['clipboardReadWrite','clipboardSanitizedWrite']});
   await e("navigator.clipboard.writeText(' pasted')");
   // Execute the platform paste command so it reads the clipboard and emits insertFromPaste.
   const params = {key:'v', code:'KeyV', windowsVirtualKeyCode:86, modifiers:process.platform==='darwin'?4:2};
   await send('Input.dispatchKeyEvent', {type:'rawKeyDown', ...params, commands:['Paste']});
   await send('Input.dispatchKeyEvent', {type:'keyUp', ...params});
   await fixtureReady({evaluate:e}, 'clipboard paste',
     "offeredEdits.some(([type]) => type === 'insertFromPaste')");
   actual.push(await read());
   values.push(initial+'ab', initial+'ab pasted');
   edits.push('deleteContentBackward', 'insertFromPaste');
 }
 expect(await e('offeredEdits')).toEqual(edits.map(type => [type,true]));
 expect(actual, 'typed field and published value').toEqual(values.map(value => [value,value]));
}
for (const mode of ['release', 'development']) {
 for (const count of ['single', 'shared']) {
   for (const sibling of ['alone', 'sibling']) {
     const name = `typing-${count}-${sibling}`;
     test(`${mode} ${name} accepts keys, Backspace and paste`, () =>
       page(name, mode, (e, send) => typing(e, send, {paste:true})));
   }
 }
 for (const writer of ['transactional-row', 'editor-helper', 'routed-input-only', 'resource-form', 'list-row-editor']) {
   const ready = writer === 'resource-form'
     ? `document.querySelector('[data-testid=choices]')?.textContent === '1'`
     : undefined;
   test(`${mode} ${writer} accepts keys`, () => page(`typing-${writer}`, mode, typing, undefined, ready));
 }
}
// The single field is an admitted page (LLP 1172.011.000 section 9) and carries the admitted
// editor; two fields on one slot are outside admission and publish the ordinary editor.
const cancellations = {
 single: ['n.oninput=e=>{if(n.composing&&!e.isComposing)return finish(e);', anchor => 'n.onbeforeinput=()=>false;' + anchor],
 shared: ['n.onbeforeinput=()=>{n._ending=false;};', () => 'n.onbeforeinput=()=>n._ending=false;'],
};
for (const count of ['single', 'shared']) {
 test(`release typing-${count} refuses the cancellation seed`, async () => {
   const [anchor, seeded] = cancellations[count];
   const cancel = html => once(html, anchor, seeded(anchor));
   await expect(page(`typing-${count}-alone`, 'release', typing, cancel))
     .rejects.toThrow('typed field and published value');
 });
}
async function pointer(e,send,selector,fraction=.5){const [x,y]=await e(`(()=>{const b=document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect();return [b.x+8+(b.width-16)*${fraction},b.y+b.height/2]})()`);for(const type of ['mousePressed','mouseReleased'])await send('Input.dispatchMouseEvent',{type,x,y,button:'left',clickCount:1})}
async function observation(e,send){await e(`(()=>{const n=document.querySelector('select');globalThis.painted=[];n.addEventListener('input',()=>painted.push(n.value))})()`);await selectByTyping(e,send,'g','c');expect(await e(`({painted,model:document.querySelector('[data-testid=accepted]').textContent,seen:document.querySelector('[data-testid=seen]').textContent,value:document.querySelector('select').value})`),'select observation').toEqual({painted:['a'],model:'a',seen:'c',value:'a'})}
for(const mode of ['release','development']){
 for(const name of ['observation','observation-reverse'])test(`${mode} ${name} repairs input immediately and change reads the observation`,()=>page(name,mode,observation));
 test(`${mode} refused input restores the accepted value during the gesture`,()=>page('refused-input',mode,async(e,send)=>{await pointer(e,send,'input',.8);expect(await e(`document.querySelector('input').value`)).toBe('2');expect(await e(`document.querySelector('[data-testid=accepted]').textContent`)).toBe('2')}));
}
async function closedChange(e,send){
 await selectByTyping(e,send,'g','c');
 expect(await e(`document.querySelector('[data-testid=seen]').textContent`),'following change reader').toBe('none');
}
function delayedScript(s){const start=s.indexOf('<script>(()=>{'),end=s.indexOf('</script>',start);if(start<0||end<0)throw Error('activation script missing');activationCode=s.slice(start+8,end);return s.slice(0,start)+'<script async src="/activation.js"></script>'+s.slice(end+9)}
for(const mode of ['release','development'])test(`${mode} early text edit delivers at activation`,async()=>{let release;assetGate=new Promise(resolve=>release=resolve);try{const base=process.env.EXACT_MAIN_EARLY;await page('early-text',mode,async(e,send)=>{await e(`document.querySelector('input').focus()`);await send('Input.insertText',{text:'typed'});expect(await e(`document.querySelector('input').value`)).toContain('typed');release();await fixtureReady({evaluate:e},'activated text',`!!document.querySelector('input').oninput`);expect(await e(`({value:document.querySelector('input').value,model:document.querySelector('[data-testid=accepted]').textContent})`)).toEqual(base?{value:mode==='release'?'typedInitial':'Initial',model:'Initial'}:{value:'typedInitial',model:'typedInitial'})},delayedScript,`!!document.querySelector('input')`,base||temp)}finally{release();assetGate=undefined}});
for(const mode of ['release','development']){
 for(const state of ['disabled','removed'])test(`${mode} ${state} control closes the following change reader`,()=>page('observation-'+state,mode,closedChange));
 test(`${mode} blur drops an observation before a change-only delivery`,()=>page('observation-lifetime',mode,async(e,send)=>{await e(`(()=>{const n=document.querySelector('select');n.focus();n.value='c';n.dispatchEvent(new Event('input'));n.blur();n.value='b';n.dispatchEvent(new Event('change'))})()`);expect(await e(`document.querySelector('[data-testid=seen]').textContent`)).toBe('b')}));
}
for(const mode of ['release','development']){
 test(`${mode} rereading the repaired select fails its observation check`,async()=>{await expect(page('observation',mode,observation,s=>once(s,"p?{target:p,stopPropagation:()=>e.stopPropagation()}:e","e"))).rejects.toThrow('select observation')});
 test(`${mode} missing blur cleanup fails the next change reading`,async()=>{await expect(page('observation-lifetime',mode,async e=>{await e(`(()=>{const n=document.querySelector('select');n.focus();n.value='c';n.dispatchEvent(new Event('input'));n.blur();n.value='b';n.dispatchEvent(new Event('change'))})()`);expect(await e(`document.querySelector('[data-testid=seen]').textContent`)).toBe('b')},s=>once(s,"n.onblur=()=>{if(n._offer)controlOffer(n,null)}","n.onblur=()=>{}"))).rejects.toThrow()});
 test(`${mode} missing enabled door delivers a bare change through a disabled control`,async()=>{
   await expect(page('observation-disabled',mode,async e=>{
    await e("const n=document.querySelector('select');n.disabled=true;n.value='c';n.dispatchEvent(new Event('change'));");
    expect(await e("document.querySelector('[data-testid=seen]').textContent"),'disabled bare change').toBe('none');
   },s=>once(s,"n.matches(':disabled')||n.closest('[inert]')","n.closest('[inert]')"))).rejects.toThrow('disabled bare change');
 });
}
for(const mode of ['release','development']){
 test(`${mode} normalization causes zero turns at load`,()=>page('load-normalization',mode,async e=>{expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('0')}));
 test(`${mode} early select edit is repaired without replay`,async()=>{let release;assetGate=new Promise(resolve=>release=resolve);try{await page('observation',mode,async(e,send)=>{await selectByTyping(e,send,'g','c');expect(await e(`document.querySelector('select').value`)).toBe('c');release();await fixtureReady({evaluate:e},'activated select',`!!document.querySelector('select')._press||!!document.querySelector('select')._events`);expect(await e(`({value:document.querySelector('select').value,model:document.querySelector('[data-testid=accepted]').textContent,seen:document.querySelector('[data-testid=seen]').textContent})`)).toEqual({value:'b',model:'b',seen:'none'})},delayedScript,`!!document.querySelector('select')`)}finally{release();assetGate=undefined}});
 test(`${mode} a back forward restore keeps the accepted select without replay`,()=>page('observation',mode,async(e,send)=>{await selectByTyping(e,send,'g','c');await send('Accessibility.disable');const history=await send('Page.getNavigationHistory'),entry=history.entries[history.currentIndex];await send('Page.navigate',{url:new URL('/leave',server.url).href});await fixtureReady({evaluate:e},'away',`document.title==='Away'`);await send('Page.navigateToHistoryEntry',{entryId:entry.id});await fixtureReady({evaluate:e},'restored select',`!!document.querySelector('select')&&document.readyState==='complete'`);expect(await e('pageShows')).toContain(true);expect(await e(`({value:document.querySelector('select').value,model:document.querySelector('[data-testid=accepted]').textContent,seen:document.querySelector('[data-testid=seen]').textContent})`)).toEqual({value:'a',model:'a',seen:'c'})}));
}
for(const mode of ['release','development'])test(`${mode} replaying browser normalization fails the zero-turn check`,async()=>{await expect(page('load-normalization',mode,async e=>{expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('0')},s=>once(s,'function controlRepair(n,write=false){',"function controlRepair(n,write=false){if(!n._replayed&&n.model!==undefined&&n.value!==n.model){n._replayed=true;queueMicrotask(()=>n._door({type:'input',target:n,stopPropagation(){}}));}"))).rejects.toThrow()});
async function selected(e){return e(`(()=>{const n=document.querySelector('select'),o=n.selectedOptions[0];return {index:n.selectedIndex,label:o?.text,blank:o?.hasAttribute('data-control-blank')??false,model:document.querySelector('[data-testid=accepted]')?.textContent}})()`)}
for(const mode of ['release','development']){
 test(`${mode} no matching option agrees cold and live in both directions`,async()=>{const missing=await page('choice-missing',mode,selected),matched=await page('choice-matched',mode,selected),removed=await page('choice-removed',mode,selected);expect(missing).toEqual({index:0,label:'',blank:true,model:'missing'});expect(removed).toEqual({...missing,model:'b'});expect(matched).toMatchObject({label:'a',blank:false,model:'a'});await page('choice-sequence',mode,async(e,send)=>{await pointer(e,send,'[data-testid=missing]');expect(await selected(e)).toEqual(missing);await pointer(e,send,'[data-testid=match]');expect(await selected(e)).toEqual(matched)});await page('choice-sequence',mode,async(e,send)=>{await pointer(e,send,'[data-testid=remove]');expect(await selected(e)).toEqual(removed)})});
 test(`${mode} the blank choice stays out of accessibility and popup options`,()=>page('choice-static-missing',mode,async(e,send)=>{expect(await selected(e)).toMatchObject({index:0,label:'',blank:true});expect(await e(`(()=>{const o=document.querySelector('select').firstElementChild;return [o.hidden,o.disabled,o.selected,o.text]})()`)).toEqual([true,true,true,'']);let tree=await send('Accessibility.getFullAXTree');expect(tree.nodes.filter(n=>!n.ignored&&n.role?.value==='option').map(n=>n.name?.value)).toEqual(['Alpha','Beta']);await pointer(e,send,'select');tree=await send('Accessibility.getFullAXTree');expect(tree.nodes.filter(n=>!n.ignored&&n.role?.value==='option').map(n=>n.name?.value)).toEqual(['Alpha','Beta']);await key(send,'Escape','Escape',27)}));
 test(`${mode} an authored empty disabled option wins over the private blank`,()=>page('choice-empty',mode,async e=>{expect(await selected(e)).toMatchObject({index:1,label:'Empty',blank:false})}));
}
for(const mode of ['release','development']){
 test(`${mode} falling back to the first option fails the no-match outcome`,async()=>{await expect(page('choice-missing',mode,async e=>{expect(await selected(e)).toMatchObject({index:0,label:'',blank:true})},s=>once(s,'const i=n._choices.get(n.model)??0;','const i=n._choices.get(n.model)??1;'))).rejects.toThrow()});
 test(`${mode} an exposed private blank fails the accessibility choices`,async()=>{await expect(page('choice-static-missing',mode,async(e,send)=>{const tree=await send('Accessibility.getFullAXTree');expect(tree.nodes.filter(n=>!n.ignored&&n.role?.value==='option').map(n=>n.name?.value)).toEqual(['Alpha','Beta'])},s=>once(s,'role="none"','').replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,''))).rejects.toThrow()});
}
for(const mode of ['release','development'])for(const kind of ['resource','conditional'])test(`${mode} ${kind} options retain the choice after a refresh with new keys`,()=>page('options-'+kind,mode,async(e,send)=>{await fixtureReady({evaluate:e},'first options',`document.querySelectorAll('option').length===3`);expect(await e(`document.querySelector('select').value`)).toBe('b');const before=await e(`document.querySelectorAll('option')[2].dataset.k`);await pointer(e,send,'[data-testid=reload]');await fixtureReady({evaluate:e},'new options',`document.querySelectorAll('option')[2]?.dataset.k!==${JSON.stringify(before)}`);expect(await e(`document.querySelector('select').value`)).toBe('b');if(kind==='conditional'){await pointer(e,send,'[data-testid=toggle]');expect(await selected(e)).toMatchObject({index:0,label:'',blank:true});await pointer(e,send,'[data-testid=toggle]');expect(await e(`document.querySelector('select').value`)).toBe('b')}}));
for(const mode of ['release','development'])test(`${mode} omitting the region-owned select writer loses the loaded choice`,async()=>{await expect(page('options-resource',mode,async e=>{await fixtureReady({evaluate:e},'seeded options',`document.querySelectorAll('option').length===3`);expect(await e(`document.querySelector('select').value`)).toBe('b')},s=>once(s,'function controlSelect(n,write){','function controlSelect(n,write){return;'))).rejects.toThrow()});
for(const mode of ['release','development'])test(`${mode} the range step base agrees cold live and rebuilt with Range sanitize`,async()=>{const expected=JSON.parse(readFileSync(resolve(temp,'range-base.json'),'utf8')),read=e=>e(`({value:Number(document.querySelector('input').value),min:document.querySelector('input').getAttribute('min')})`);const cold=await page('range-base',mode,read,s=>s.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,''));expect(cold).toEqual({value:expected[0],min:'0'});await page('range-base',mode,async(e,send)=>{expect(await read(e)).toEqual(cold);await pointer(e,send,'button');expect(await read(e)).toEqual({value:expected[1],min:'0'})});expect(await page('range-base-rebuilt',mode,read)).toEqual({value:expected[1],min:'0'})});
for(const mode of ['release','development']){
 test(`${mode} an omitted cold min fails range parity`,async()=>{await expect(page('range-base',mode,async e=>{expect(await e(`Number(document.querySelector('input').value)`)).toBe(3)},s=>once(s,' min="0"','').replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,''))).rejects.toThrow()});
 test(`${mode} a wrong live min fails range parity`,async()=>{await expect(page('range-base',mode,async e=>{expect(await e(`Number(document.querySelector('input').value)`)).toBe(3)},s=>once(s,'min:0,','min:2,'))).rejects.toThrow()});
}
for(const mode of ['release','development'])for(const kind of ['checkbox','switch','range','select'])test(`${mode} lone press on ${kind} is one click and paints the model`,()=>page('click-'+kind,mode,async(e,send)=>{const selector=kind==='select'?'select':'input';await pointer(e,send,selector,.8);if(kind==='select')await key(send,'Escape','Escape',27);expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('1');expect(await e(`(()=>{const n=document.querySelector('${selector}');return n.type==='checkbox'?n.checked:n.value})()`)).toBe(kind==='range'?'2':kind==='select'?'b':false);await e(`document.querySelector('${selector}').dispatchEvent(new Event('input',{bubbles:true}))`);expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('1')}));
for(const mode of ['release','development'])for(const kind of ['checkbox','switch','range','select'])test(`${mode} missing click metadata fails ${kind} press delivery`,async()=>{await expect(page('click-'+kind,mode,async(e,send)=>{const selector=kind==='select'?'select':'input';await pointer(e,send,selector,.8);if(kind==='select')await key(send,'Escape','Escape',27);expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('1');await e(`document.querySelector('${selector}').dispatchEvent(new Event('input',{bubbles:true}))`);expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('1')},s=>once(s,',event:["click","Listener"]',''))).rejects.toThrow()});
// Counts belong to the acceptance document; emitted release artifacts contain none.
function workProbe(s,seed=''){
 if(seed==='double')s=once(s,'n.selectedIndex=i;n._shown=null;','n.selectedIndex=i;n.selectedIndex=i;n._shown=null;');
 s=once(s,'<script>(()=>{',"<script>(()=>{const controlWork=globalThis.controlWork={snapshots:0,reads:0,writes:0,turns:0,rows:0,options:0,scans:0,reading:false};for(const [type,name]of [[HTMLSelectElement,'selectedIndex'],[HTMLSelectElement,'value'],[HTMLInputElement,'checked'],[HTMLInputElement,'value']]){const d=Object.getOwnPropertyDescriptor(type.prototype,name);Object.defineProperty(type.prototype,name,{...d,get(){if(controlWork.reading)controlWork.reads++;return d.get.call(this)},set(value){controlWork.writes++;return d.set.call(this,value)}})}");
 s=once(s,'function turn(body){','function turn(body){controlWork.turns++;');
 s=once(s,'for(const row of rows){let node','for(const row of rows){controlWork.rows++;let node');
 if(s.includes('function controlRead(n){')){
  const extra=seed==='read'?"n.type==='checkbox'?n.checked:n.value;":"";
  s=once(s,'function controlRead(n){', 'function controlRead(n){controlWork.snapshots++;controlWork.reading=true;try{'+extra+'return observed(n)}finally{controlWork.reading=false}}function observed(n){');
 }
 if(s.includes('function controlSelect(n,write){'))s=once(s,'for(let i=1;i<n.options.length;i++){','for(let i=1;i<n.options.length;i++){controlWork.options++;');
 if(seed==='walk')s=once(s,'if(r.contains(n))controlRepair(n)',"if(r.contains(n)){for(const c of r.querySelectorAll('input,select')){controlWork.scans++;controlRepair(c)}controlRepair(n)}");
 return s;
}
function workFailures(r,readers,observations,changes=readers){return r.snapshots!==observations||r.reads!==observations||r.turns!==readers||r.writes>changes||r.rows>8*readers||r.options!==0||r.scans!==0}
async function counted(name,mode,gesture,seed=''){return page(name,mode,async(e,send)=>{
 // A large release page mounts on focus. Count the subsequent input and change.
 if(name.startsWith('work-select-'))expect(await e(`(()=>{
  const n=document.querySelector('select'),before=n.selectedIndex;
  n.focus();
  return n.selectedIndex===before&&!!n.oninput;
 })()`)).toBe(true);
 await e(`(()=>{for(const k of ['snapshots','reads','writes','turns','rows','options','scans'])controlWork[k]=0;globalThis.workStarted=performance.now()})()`);await gesture(e,send);return e(`({...controlWork,controls:document.querySelectorAll('[data-testid=retained]').length,choiceCount:(document.querySelector('select')?.options.length||1)-1,ms:performance.now()-workStarted})`)},s=>workProbe(s,seed))}
const checkKey=async(e,send)=>{await e(`document.querySelector('input').focus()`);await key(send,' ','Space',32);expect(await e(`document.querySelector('input').checked`)).toBe(false)};
const chooseNumber=async(e,send,options)=>{await selectByTyping(e,send,'t',String(options-1));expect(await e(`document.querySelector('select').value`)).toBe('1')};
async function rangePoint(e,f){return e(`(()=>{const b=document.querySelector('input').getBoundingClientRect();return {x:b.x+8+(b.width-16)*${f},y:b.y+b.height/2}})()`)}
async function drag(e,send,inputs){await send('Input.dispatchMouseEvent',{type:'mousePressed',...await rangePoint(e,.2),button:'left',clickCount:1});for(let i=0;i<inputs;i++)await send('Input.dispatchMouseEvent',{type:'mouseMoved',...await rangePoint(e,i%2?.8:.3),button:'left',buttons:1});expect(await e(`document.querySelector('input').value`)).toBe('6');await send('Input.dispatchMouseEvent',{type:'mouseReleased',...await rangePoint(e,.8),button:'left',clickCount:1})}
for(const mode of ['release','development']){
 test(`${mode} one read turn and repair ignore unrelated control counts`,async()=>{const rows=[];for(const controls of [8,64]){const r=await counted('work-check-'+controls,mode,checkKey);expect(r.controls).toBe(controls);expect(workFailures(r,1,1),JSON.stringify(r)).toBe(false);rows.push(r)}console.info('CHECK_WORK_'+mode+'='+JSON.stringify(rows))});
 test(`${mode} selected input and change ignore unchanged option and control counts`,async()=>{const rows=[];for(const controls of [8,64])for(const options of [8,512]){const r=await counted(`work-select-${controls}-${options}`,mode,(e,send)=>chooseNumber(e,send,options));expect(r.controls).toBe(controls);expect(workFailures(r,2,1,1),JSON.stringify(r)).toBe(false);expect(r.choiceCount).toBe(options);rows.push(r)}console.info('SELECT_WORK_'+mode+'='+JSON.stringify(rows))});
 test(`${mode} sustained drag counts every input and samples the thumb before release`,async()=>{const rows=[];for(const inputs of [8,64]){const r=await counted('work-range-64',mode,(e,s)=>drag(e,s,inputs));expect(r.controls).toBe(64);expect(workFailures(r,inputs,inputs),JSON.stringify(r)).toBe(false);rows.push({inputs,...r})}console.info('DRAG_WORK_'+mode+'='+JSON.stringify(rows))});
 for(const seed of ['walk','read'])test(`${mode} excess ${seed} fails the same control cost law`,async()=>{for(const controls of [8,64]){const r=await counted('work-check-'+controls,mode,checkKey,seed);expect(workFailures(r,1,1),JSON.stringify(r)).toBe(true);console.info('COST_SEED_'+mode+'_'+seed+'='+JSON.stringify(r))}});
 test(`${mode} a native change drops an input-only observation`,()=>page('work-check-8',mode,async(e,send)=>{await checkKey(e,send);expect(await e(`(document.querySelector('input')._offer??null)`)).toBeNull()}));
 test(`${mode} a model-only timer writes once without a control read`,async()=>{const rows=[];for(const controls of [8,64]){const r=await counted('work-timer-'+controls,mode,async e=>{await fixtureReady({evaluate:e},'counted property timer',`controlWork.turns===1`);expect(await e(`document.querySelector('input').checked`)).toBe(false)});expect(r.controls).toBe(controls);expect(workFailures(r,1,0),JSON.stringify(r)).toBe(false);rows.push(r)}console.info('TIMER_WORK_'+mode+'='+JSON.stringify(rows))});
 test(`${mode} a change-only reader keeps its input across a timer repair`,()=>page('change-only-range',mode,async(e,send)=>{await send('Input.dispatchMouseEvent',{type:'mousePressed',...await rangePoint(e,.2),button:'left',clickCount:1});await send('Input.dispatchMouseEvent',{type:'mouseMoved',...await rangePoint(e,.8),button:'left',buttons:1});await fixtureReady({evaluate:e},'timer during drag',`document.querySelector('[data-testid=accepted]').textContent==='4'`);expect(await e(`document.querySelector('input').value`)).toBe('4');await send('Input.dispatchMouseEvent',{type:'mouseReleased',...await rangePoint(e,.8),button:'left',clickCount:1});expect(await e(`document.querySelector('[data-testid=seen]').textContent`)).toBe('8')}));
}
for(const mode of ['release','development']){
 test(`${mode} a dismissed select paints a later timer write`,()=>page('cancel-select',mode,async(e,send)=>{await pointer(e,send,'select');await key(send,'ArrowDown','ArrowDown',40);await key(send,'Escape','Escape',27);await fixtureReady({evaluate:e},'select timer after Escape',`document.querySelector('[data-testid=accepted]').textContent==='c'`);expect(await e(`document.querySelector('select').value`)).toBe('c')}));
 test(`${mode} a pointer-cancelled range paints a later timer write`,()=>page('cancel-range',mode,async(e,send)=>{await send('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:1});await e(`globalThis.pointerCancels=0;document.querySelector('input').addEventListener('pointercancel',()=>pointerCancels++)`);await send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[await rangePoint(e,.2)]});await send('Input.dispatchTouchEvent',{type:'touchMove',touchPoints:[await rangePoint(e,.8)]});await send('Input.dispatchTouchEvent',{type:'touchCancel',touchPoints:[]});await fixtureReady({evaluate:e},'range cancel','pointerCancels>0');expect(await e('pointerCancels')).toBe(1);await fixtureReady({evaluate:e},'range timer after cancel',`document.querySelector('[data-testid=accepted]').textContent==='4'`);expect(await e(`document.querySelector('input').value`)).toBe('4')}));
 test(`${mode} a refused input still costs one observed turn and one repair`,async()=>{const r=await counted('refused-input',mode,async(e,send)=>{await pointer(e,send,'input',.8);expect(await e(`document.querySelector('input').value`)).toBe('2')});expect(workFailures(r,1,1),JSON.stringify(r)).toBe(false);console.info('REFUSED_WORK_'+mode+'='+JSON.stringify(r))});
}
for(const mode of ['release','development']){
 test(`${mode} missing range repair fails the thumb sample during drag`,async()=>{await expect(page('work-range-64',mode,(e,send)=>drag(e,send,8),s=>once(s,'function controlRepair(n,write=false){','function controlRepair(n,write=false){return;'))).rejects.toThrow()});
 test(`${mode} a missing input observation fails change after timer repair`,async()=>{await expect(page('change-only-range',mode,async(e,send)=>{await send('Input.dispatchMouseEvent',{type:'mousePressed',...await rangePoint(e,.2),button:'left',clickCount:1});await send('Input.dispatchMouseEvent',{type:'mouseMoved',...await rangePoint(e,.8),button:'left',buttons:1});await fixtureReady({evaluate:e},'seeded change-only timer',`document.querySelector('[data-testid=accepted]').textContent==='4'`);await send('Input.dispatchMouseEvent',{type:'mouseReleased',...await rangePoint(e,.8),button:'left',clickCount:1});expect(await e(`document.querySelector('[data-testid=seen]').textContent`)).toBe('8')},s=>once(s,"n._offer=p;","n._offer=null;"))).rejects.toThrow()});
}
async function retiredObservation(e,send){await e(`(()=>{const n=globalThis.retiredControl=document.querySelector('select');n.value='c';n.dispatchEvent(new Event('input'));})()`);expect(await e(`retiredControl._offer.value`)).toBe('c');await pointer(e,send,'button');expect(await e(`[retiredControl.isConnected,retiredControl._offer]`)).toEqual([false,null])}
for(const mode of ['release','development']){
 test(`${mode} removing an ancestor drops the control observation`,()=>page('observation-retire',mode,retiredObservation));
 test(`${mode} missing retirement cleanup fails the observation lifetime`,async()=>{await expect(page('observation-retire',mode,retiredObservation,s=>once(s,'function controlDrop(n){','function controlDrop(n){return;'))).rejects.toThrow()});
}
async function coveredReader(e,send){await selectByTyping(e,send,'g','c');expect(await e('location.pathname')).toBe('/away');expect(await e(`!!document.querySelector('select').closest('[inert]')`)).toBe(true);expect(await e(`document.querySelector('[data-testid=seen]').textContent`),'covered change reader').toBe('none')}
for(const mode of ['release','development']){
 test(`${mode} the covered route closes the following change reader`,()=>page('observation-covered',mode,coveredReader));
 test(`${mode} missing route visibility admits an edit to the covered control`,async()=>{
  await expect(page('observation-covered',mode,async(e,send)=>{
   await coveredReader(e,send);
   await e("const n=document.querySelector('select');n.value='c';n.dispatchEvent(new Event('input'));n.dispatchEvent(new Event('change'));");
   expect(await e("document.querySelector('[data-testid=seen]').textContent"),'covered edit').toBe('none');
  },s=>once(s,"||n.closest('[inert]')",''))).rejects.toThrow('covered edit');
 });
}
for(const mode of ['release','development']){
 test(`${mode} an input repairing a normalized range writes once`,async()=>{for(const controls of [8,64]){const r=await counted('work-normalized-'+controls,mode,async(e,send)=>{await pointer(e,send,'input',.8);expect(await e(`document.querySelector('input').value`)).toBe('3')});expect(workFailures(r,1,1),JSON.stringify(r)).toBe(false)}});
 test(`${mode} an input leaving no matching option keeps the private blank`,async()=>{for(const controls of [8,64]){const r=await counted('work-select-missing-'+controls,mode,async(e,send)=>{await selectByTyping(e,send,'t','511');expect(await selected(e)).toMatchObject({index:0,label:'',blank:true})});expect(workFailures(r,1,1),JSON.stringify(r)).toBe(false)}});
}
for(const mode of ['release','development'])test(`${mode} a second select repair write fails its changed-control bound`,async()=>{
 for(const seed of ['','double']){
  const r=await counted('work-select-64-512',mode,(e,send)=>chooseNumber(e,send,512),seed);
  expect(r.writes).toBe(seed?2:1);
  expect(workFailures(r,2,1,1),JSON.stringify(r)).toBe(!!seed);
 }
});
const restoredModelOnly=async(e,send)=>{await pointer(e,send,'input');await selectByTyping(e,send,'g','c');expect(await e(`({checked:document.querySelector('input').checked,choice:document.querySelector('select').value,model:document.querySelector('[data-testid=accepted]').textContent})`)).toEqual({checked:true,choice:'b',model:'true:b'});await send('Accessibility.disable');const history=await send('Page.getNavigationHistory'),entry=history.entries[history.currentIndex];await send('Page.navigate',{url:new URL('/leave',server.url).href});await fixtureReady({evaluate:e},'away from draft controls',`document.title==='Away'`);await send('Page.navigateToHistoryEntry',{entryId:entry.id});await fixtureReady({evaluate:e},'restored model controls',`!!document.querySelector('select')&&document.readyState==='complete'`);expect(await e('pageShows')).toContain(true);expect(await e(`({checked:document.querySelector('input').checked,choice:document.querySelector('select').value,model:document.querySelector('[data-testid=accepted]').textContent})`),'restored model controls').toEqual({checked:true,choice:'b',model:'true:b'})};
for(const mode of ['release','development'])test(`${mode} Back restores model-only controls without adopting their edits`,()=>page('restore-model',mode,restoredModelOnly));
for(const mode of ['release','development'])test(`${mode} a constant sibling select keeps its native choice`,()=>page('constant-sibling',mode,async(e,send)=>{expect(await e(`document.querySelector('[data-testid=fixed]').value`)).toBe('b');await selectByTyping(e,send,'b','b');expect(await e(`document.querySelector('select').value`),'controlled select repair').toBe('a');expect(await e(`document.querySelector('[data-testid=fixed]').value`)).toBe('b')}));
for(const mode of ['release','development'])test(`${mode} a sibling text input commits its offered value after repair`,()=>page('text-sibling',mode,async(e,send)=>{await e(`(()=>{const n=document.querySelector('input');n.focus();n.select()})()`);await send('Input.insertText',{text:' x '});expect(await e(`document.querySelector('input').value`)).toBe('x');await key(send,'Tab','Tab',9);expect(await e(`document.querySelector('[data-testid=seen]').textContent`)).toBe(' x ')}));

for(const mode of ['release','development']){
 test(`${mode} missing per-control selection fails a native reader`,async()=>{await expect(page('constant-sibling',mode,async(e,send)=>{await selectByTyping(e,send,'b','b');expect(await e(`document.querySelector('select').value`),'controlled select repair').toBe('a')},s=>once(s,',control:1',''))).rejects.toThrow('controlled select repair')});
}
for(const mode of ['release','development'])test(`${mode} an unvalued select follows the runner through disabled choices`,()=>page('select-default',mode,async(e,send)=>{expect(await selected(e)).toMatchObject({index:0,blank:true});await pointer(e,send,'[data-testid=enable]');expect(await selected(e)).toMatchObject({index:1,label:'Alpha',blank:false});await pointer(e,send,'[data-testid=disable-first]');expect(await selected(e)).toMatchObject({index:2,label:'Beta',blank:false})}));
