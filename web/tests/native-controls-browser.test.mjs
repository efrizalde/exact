import {beforeAll,afterAll,test as browserTest,expect} from 'bun:test';
import {readFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady,selectByTyping} from './support/browser.mjs';
let browser,server,temp,html,site,publicationMode;
const seedFailures=[];
function test(name,check){for(const mode of ['release','development'])browserTest(`${mode} ${name}`,async()=>{publicationMode=mode;await check()})}
function once(s,a,b){const count=s.split(a).length-1;if(count!==1){seedFailures.push({anchor:a,count});throw Error('seed needs one anchor: '+a)}return s.replace(a,b)}
beforeAll(async()=>{
 temp=process.env.EXACT_NATIVE_CONTROLS ?? mkdtempSync(resolve(tmpdir(),'exact-native-controls-'));
 if(!process.env.EXACT_NATIVE_CONTROLS){
  const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','native_controls'],{env:{...process.env,EXACT_NATIVE_CONTROLS:temp},stdout:'inherit',stderr:'inherit'});
  expect(await child.exited).toBe(0);
 }
 server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:async request=>{const path=new URL(request.url).pathname;if(path==='/leave')return new Response('<!doctype html><title>Away</title><p>Away</p>',{headers:{'content-type':'text/html'}});if(site&&path.endsWith('.js')){return new Response(Bun.file(resolve(site,'.'+path)),{headers:{'content-type':'text/javascript'}});}return new Response(html,{headers:{'content-type':'text/html'}})}});
 browser=await cdpBrowser({needs:['bfcache']});
},120000);
afterAll(async()=>{await browser?.close();server?.stop(true);if(temp&&!process.env.EXACT_NATIVE_CONTROLS)rmSync(temp,{recursive:true,force:true});expect(seedFailures).toEqual([])});
async function page(name,check,mutate=s=>s,ready=`document.readyState==='complete'`){
 let result;for(const mode of [publicationMode]){
 html=mutate(readFileSync(resolve(temp,name+'-'+mode+'.html'),'utf8'));
 site=resolve(temp,name+'-'+mode+'.site');
 const {targetId,sessionId}=await browser.page(),send=(m,p={})=>browser.cdp.send(m,p,sessionId);
 const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value};
 try{await send('Page.enable');await send('Accessibility.enable');await send('Page.addScriptToEvaluateOnNewDocument',{source:"globalThis.pageErrors=[];globalThis.pageShows=[];addEventListener('pageshow',e=>pageShows.push(e.persisted));addEventListener('error',e=>pageErrors.push(e.message));"});await send('Page.navigate',{url:server.url.href});await fixtureReady({evaluate},name,ready);await evaluate(`globalThis.publicationMode=${JSON.stringify(mode)}`);result=await check(evaluate,send);expect(await evaluate('pageErrors')).toEqual([]);}finally{const errors=await evaluate('pageErrors');if(errors?.length)seedFailures.push({name,mode,errors});await browser.cdp.send('Target.closeTarget',{targetId})}}return result;
}
async function ax(send,selector){
 const result=await send('Runtime.evaluate',{expression:`document.querySelector(${JSON.stringify(selector)})`});
 const {node}=await send('DOM.describeNode',{objectId:result.result.objectId});
 const {nodes}=await send('Accessibility.getPartialAXTree',{backendNodeId:node.backendNodeId,fetchRelatives:false});
 return nodes.map(n=>({role:n.role?.value,name:n.name?.value,value:n.value?.value,states:Object.fromEntries((n.properties||[]).filter(p=>['disabled','checked','required','multiline','readonly','valuemin','valuemax','selected'].includes(p.name)).map(p=>[p.name,p.value.value]))}));
}
async function select(e,send){
 const read=async()=>({dom:await e(`(()=>{const n=document.querySelector('select');return [n.value,n.selectedIndex,[...n.options].filter(o=>!o.hasAttribute('data-control-blank')).map(o=>[o.text,o.disabled,getComputedStyle(o).display]),document.querySelector('[data-testid=accepted]').textContent,pageErrors]})()`),ax:await ax(send,'select')});
 const rows=[await read()];
 await selectByTyping(e,send,'a','a');
 rows.push(await read());
 // Blur starts the next type-ahead gesture with an empty prefix.
 await e("document.querySelector('select').blur()");
 await selectByTyping(e,send,'g','c');
 rows.push(await read());
 return rows;
}
function selectFailures(rows){return rows.flatMap((r,i)=>{const v=['b','b','a'][i],label=['Beta','Beta','Alpha'][i];return r.dom[0]!==v||r.dom[1]!==[2,2,1][i]||r.dom[3]!==v||r.dom[4].length||r.dom[2].some(o=>o[2]==='none')||r.ax[0]?.role!=='combobox'||r.ax[0]?.name!=='Choice'||r.ax[0]?.value!==label?[r]:[]})}
for(const name of ['select','select-dev',...['input','multiple'].flatMap(event=>[false,true].map(dev=>`select-${event}-${dev}`))])test(name+' keeps accepted native choices across a complete gesture',async()=>{const rows=await page(name,select);expect(selectFailures(rows),JSON.stringify(rows)).toEqual([]);expect(rows.map(r=>({role:r.ax[0].role,name:r.ax[0].name,value:r.ax[0].value,model:r.dom[0],disabled:r.ax[0].states.disabled??false}))).toEqual(JSON.parse(readFileSync(resolve(temp,'select-runner.json'),'utf8')))});
test('missing select repair is refused by the real choice outcome',async()=>{const rows=await page('select',select,s=>{s=once(s,'function controlRepair(n,write=false){','function controlRepair(n,write=false){return;');return s.includes('function repair(node){')?once(s,'function repair(node){','function repair(node){return;'):s});expect(selectFailures(rows).length).toBeGreaterThan(0)});
test('static select has published options and native keyboard behavior without a label element',async()=>{await page('select-static',async(e,send)=>{expect(await e(`document.querySelector('select').value`)).toBe('b');expect(await e(`document.querySelectorAll('label').length`)).toBe(0);await selectByTyping(e,send,'a','a');expect(await e(`document.querySelector('select').value`)).toBe('a')})});
test('disabled selects expose the native disabled state',async()=>{await page('select',async(e,send)=>{await pointer(e,send,'button');expect((await ax(send,'select'))[0].states.disabled).toBe(true);expect(await e(`document.querySelector('select').disabled`)).toBe(true)})});
test('cold selection mutation is refused in both published documents',async()=>{await page('select-static',async e=>{expect(await e(`document.querySelector('select').value`)).not.toBe('b')},s=>once(s,' selected','').replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,''))});
async function checkbox(e,send){const rows=[];async function read(){const tree=(await ax(send,'input'))[0];rows.push({role:tree.role,name:tree.name,checked:tree.states.checked,dom:await e(`document.querySelector('input').checked`),errors:await e('pageErrors')})}await read();for(let i=0;i<2;i++){await checkGesture(e,send);await read()}return rows}
for(const kind of ['checkbox','switch'])for(const event of ['input','change','multiple'])for(const accepted of [false,true])for(const dev of [false,true])test(`${kind} ${event} ${accepted} ${dev} carries a native boolean gesture`,async()=>{const rows=await page(`${kind}-${event}-${accepted}-${dev}`,checkbox);expect(rows.map(({role,name,checked})=>({role,name,checked}))).toEqual(JSON.parse(readFileSync(resolve(temp,`${kind}-runner-${accepted}.json`),'utf8')));expect(rows.map(r=>String(r.dom))).toEqual(rows.map(r=>r.checked));expect(rows.flatMap(r=>r.errors)).toEqual([])});
for(const kind of ['checkbox','switch'])test('static '+kind+' exposes the published checked state and native activation',async()=>{await page(kind+'-static',async(e,send)=>{expect(await e(`document.querySelector('input').checked`)).toBe(true);expect(await e(`document.querySelectorAll('label').length`)).toBe(0);await checkGesture(e,send);expect(await e(`document.querySelector('input').checked`)).toBe(false);expect((await ax(send,'input'))[0].states.checked).toBe('false')})});
test('missing checked repair is refused by the native boolean comparison',async()=>{const rows=await page('checkbox-input-false-true',checkbox,s=>once(s,'n.checked=n.model;',''));expect(rows.map(r=>String(r.dom))).not.toEqual(JSON.parse(readFileSync(resolve(temp,'checkbox-runner-false.json'),'utf8')).map(r=>r.checked))});
test('a text payload is refused by the native boolean comparison',async()=>{const rows=await page('checkbox-input-true-true',checkbox,s=>once(s,'const p0=e.target.checked;','const p0=e.target.value;'));expect(rows.map(({role,name,checked})=>({role,name,checked}))).not.toEqual(JSON.parse(readFileSync(resolve(temp,'checkbox-runner-true.json'),'utf8')))});
async function rangeControl(e,send){const rows=[];async function read(){const tree=(await ax(send,'input'))[0];rows.push({role:tree.role,name:tree.name,value:tree.value,min:tree.states.valuemin,max:tree.states.valuemax,dom:await e(`document.querySelector('input').value`),errors:await e('pageErrors')})}await read();for(const fraction of [.3,.8,1,0,.25]){await pointer(e,send,'input',fraction);await read()}return rows}
for(const event of ['input','change','multiple'])for(const dev of [false,true])test(`range ${event} ${dev} carries numbers through real pointer gestures`,async()=>{const rows=await page(`range-${event}-${dev}`,rangeControl);expect(rows.map(({role,name,value,min,max})=>({role,name,value,min,max}))).toEqual(JSON.parse(readFileSync(resolve(temp,'range-runner.json'),'utf8')));expect(rows.map(r=>r.dom)).toEqual(rows.map(r=>String(r.value)));expect(rows.flatMap(r=>r.errors)).toEqual([])});
test('native range static defaults and step cases need no script',async()=>{for(const [name,value] of [['step',2.5],['any',3.25],['default',50],['reversed',10],['invalid',50]])await page(`range-static-${name}`,async(e)=>{expect(await e(`Number(document.querySelector('input').value)`)).toBe(value);if(await e(`publicationMode==='release'`))expect(await e(`document.scripts.length`)).toBe(0)})});
test('native range ArrowRight and disabled state follow the platform',async()=>{await page('range-keyboard',async(e,send)=>{await e(`document.querySelector('input').focus()`);await key(send,'ArrowRight','ArrowRight',39);expect(await e(`document.querySelector('input').value`)).toBe('2.5');await pointer(e,send,'[data-testid=disable]');expect((await ax(send,'input'))[0].states.disabled).toBe(true)})});
test('a wrong numeric payload is refused by the pointer outcome',async()=>{const rows=await page('range-input-true',rangeControl,s=>once(s,readFileSync(resolve(import.meta.dir,'../src/range-number.js'),'utf8'),'function controlNumber(value,step,min,max){return value}'));expect(rows.map(r=>r.value)).not.toEqual(JSON.parse(readFileSync(resolve(temp,'range-runner.json'),'utf8')).map(r=>r.value))});
test('native separators expose published browser semantics without script',async()=>{await page('elements',async(e,send)=>{expect(await e(`document.querySelectorAll('hr').length`)).toBe(1);if(await e(`publicationMode==='release'`))expect(await e(`document.scripts.length`)).toBe(0);expect((await ax(send,'hr'))[0].role).toBe('separator')})});
test('a live separator keeps defaults and authored CSS through a native submit',async()=>{await page('elements-live',async(e,send)=>{expect(await e(`getComputedStyle(document.querySelector('hr')).borderTopWidth`)).toBe('1px');await e(`document.querySelector('input').focus()`);await key(send,'Enter','Enter',13);expect(await e(`getComputedStyle(document.querySelector('hr')).borderTopWidth`)).toBe('3px')})});
for(const dev of [false,true])test(`readonly ${dev} changes real editing permission`,async()=>{await page('readonly-'+dev,async(e,send)=>{await e(`document.querySelector('input').focus()`);await send('Input.insertText',{text:'abc'});expect(await e(`document.querySelector('input').value`)).toBe('abc');await pointer(e,send,'button');await e(`document.querySelector('input').focus()`);expect((await ax(send,'input'))[0].states.readonly).toBe(true);await send('Input.insertText',{text:'x'});expect(await e(`document.querySelector('input').value`)).toBe('abc');await pointer(e,send,'button');await e(`document.querySelector('input').focus()`);await send('Input.insertText',{text:'z'});expect(await e(`document.querySelector('input').value`)).toBe('abcz')})});
test('an in-place readonly turn equals rebuild',async()=>{const read=e=>e(`({readonly:document.querySelector('input').readOnly,value:document.querySelector('input').value,tag:document.querySelector('input').localName})`);const edited=await page('readonly-true',async(e,send)=>{await pointer(e,send,'button');return read(e)});expect(edited).toEqual(await page('readonly-rebuilt',read))});
test('an inverted editability mutation fails native readonly',async()=>{expect(await page('readonly-true',async(e,send)=>{await pointer(e,send,'button');return e(`document.querySelector('input').readOnly`)},s=>once(s,'?null:""','?"":null'))).toBe(false)});
test('the menu hint retains a working published button',async()=>{await page('menu-hint',async(e,send)=>{await pointer(e,send,'button');expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('1');expect(await e(`[...document.querySelector('button').attributes].some(a=>a.name.includes('menu'))`)).toBe(false)})});
async function optionChoices(e,send,selector='select'){const dom=await e(`[...document.querySelectorAll('${selector} option:not([data-control-blank])')].map(n=>({value:n.value,selected:n.selected}))`),rows=[];for(let i=0;i<dom.length;i++){const tree=(await ax(send,`${selector} option:nth-child(${i+2})`))[0];rows.push({role:tree.role,name:tree.name,value:dom[i].value,disabled:tree.states.disabled??false,selected:dom[i].selected,axSelected:tree.states.selected})}return rows}
test('published option accessibility matches the copied choices',async()=>{await page('select-options',async(e,send)=>{const rows=await optionChoices(e,send);expect(rows.length).toBe(3);expect(rows.map(({axSelected,...semantic})=>semantic)).toEqual(JSON.parse(readFileSync(resolve(temp,'select-options-runner.json'),'utf8')));expect(await e(`document.querySelector('select').autocomplete`)).toBe('off')})});
test('dropping an option disabled state fails that semantic comparison',async()=>{const rows=await page('select-options',optionChoices,s=>{const matches=s.match(/<option[^>]* disabled[^>]*>Beta<\/option>/g)||[];expect(matches.length).toBe(1);return once(s,matches[0],once(matches[0],' disabled','')).replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,'')});expect(rows.map(({axSelected,...semantic})=>semantic)).not.toEqual(JSON.parse(readFileSync(resolve(temp,'select-options-runner.json'),'utf8')))});
async function key(send,key,code,number){await send('Input.dispatchKeyEvent',{type:'keyDown',key,code,windowsVirtualKeyCode:number,...(key==='Enter'?{text:'\r'}:{})});await send('Input.dispatchKeyEvent',{type:'keyUp',key,code,windowsVirtualKeyCode:number})}
async function pointer(e,send,selector,fraction=0.5){const [x,y]=await e(`(()=>{const b=document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect();return [b.x+8+(b.width-16)*${fraction},b.y+b.height/2]})()`);await send('Input.dispatchMouseEvent',{type:'mousePressed',x,y,button:'left',clickCount:1});await send('Input.dispatchMouseEvent',{type:'mouseReleased',x,y,button:'left',clickCount:1})}
test('activation shares a rejected boolean with the change listener',async()=>{await page('checkbox-activation',async(e,send)=>{await e(`document.querySelector('input').focus()`);await key(send,' ','Space',32);expect(await e(`document.querySelector('[data-testid=seen]').textContent`)).toBe('true');expect(await e(`document.querySelector('input').checked`)).toBe(false)})});
async function chosenIdentity(e){expect(await e(`document.querySelector('select').selectedIndex`)).toBe(1)}
test('cold duplicate choices project only the runner chosen identity',async()=>{await page('select-duplicate',chosenIdentity)});
test('a wrong duplicate option identity is refused by the cold check',async()=>{await expect(page('select-duplicate',chosenIdentity,s=>once(once(s,' selected',''),'>Second',' selected>Second'))).rejects.toThrow()});
test('an equal-value live select repairs to the runner first identity',async()=>{await page('select-duplicate-live',async(e,send)=>{await selectByTyping(e,send,'s','x','Second');await chosenIdentity(e)})});
for(const mode of ['text','value'])test(`select declares its option ${mode} leaf as an input`,async()=>{const read=e=>e(`(()=>{const n=document.querySelector('select');return [n.value,n.selectedIndex,[...n.options].map(o=>[o.value,o.text,o.selected])]})()`);const edited=await page('select-leaf-'+mode,async(e,send)=>{expect(await e(`document.querySelector('select').selectedIndex`)).toBe(2);await pointer(e,send,'button');return read(e)});expect(edited).toEqual(await page('select-leaf-'+mode+'-rebuilt',read))});
test('skipping select leaf publication is refused by its chosen-identity check',async()=>{await expect(page('select-leaf-value',async(e,send)=>{await pointer(e,send,'button');await chosenIdentity(e)},s=>once(s,'if(r.contains(node))patch({children:[node],firstElementChild:node},[row]);',"if(r.contains(node)&&row.tag!=='select')patch({children:[node],firstElementChild:node},[row]);"))).rejects.toThrow()});
test('a button beside a constant select selects no repair helper',async()=>{const markup=readFileSync(resolve(temp,'constant-select-button.html'),'utf8');expect(markup.includes('function controlRepair')).toBe(false);expect(markup.includes('function controlAdopt')).toBe(false);await page('constant-select-button',async(e,send)=>{await pointer(e,send,'button');expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('1')})});
async function timerChecked(e,send){await e(`document.querySelector('input').focus()`);await key(send,' ','Space',32);await key(send,' ','Space',32);expect(await e(`document.querySelector('input').checked`)).toBe(true);await fixtureReady({evaluate:e},'timer checkbox',`document.querySelector('[data-testid=accepted]').textContent==='false'`);expect(await e(`document.querySelector('input').checked`)).toBe(false)}
test('a live checkbox without UI handlers projects timer writes to its property',async()=>{await page('checkbox-timer',timerChecked)});
test('an attribute-only checked writer is refused without UI handlers',async()=>{await expect(page('checkbox-timer',timerChecked,s=>once(s,"n.checked=n.model;","n.toggleAttribute('checked',n.model);"))).rejects.toThrow()});
test('a repair helper injected into a control-free publication fails the unused-byte check',async()=>{const markup=readFileSync(resolve(temp,'controls-absent.html'),'utf8');const unused=s=>{expect(s.includes('function controlRepair')).toBe(false);expect(s.includes('function controlAdopt')).toBe(false)};unused(markup);expect(()=>unused(markup+'<script>function controlRepair(n,write=false){return n}</script>')).toThrow();await page('controls-absent',async(e,send)=>{await pointer(e,send,'button');expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('1')})});
test('a constant select mounted by a live membership keeps its chosen identity',async()=>{await page('select-mounted',async(e,send)=>{await pointer(e,send,'button');expect(await e(`document.querySelector('select').value`)).toBe('b')})});
test('a constant false checkbox with an input reader still repairs its property',async()=>{await page('checkbox-constant-reader',async(e,send)=>{await checkGesture(e,send);expect(await e(`document.querySelector('input').checked`)).toBe(false)})});

async function checkGesture(e,send){await e(`document.querySelector('input').focus()`);await key(send,' ','Space',32)}

test('a cold select keeps its native input reader',async()=>{await page('cold-select',async(e,send)=>{await pointer(e,send,'[data-testid=wake]');await fixtureReady({evaluate:e},'cold select',`!!document.querySelector('select').oninput`);await selectByTyping(e,send,'a','a');expect(await e(`document.querySelector('select').value`)).toBe('b');expect(await e(`document.querySelector('[data-testid=accepted]').textContent`)).toBe('b')})});
function readonlyProbe(s,excess=false){s=once(s,'<script>(()=>{',"<script>(()=>{const readonlyWork=globalThis.readonlyWork={rows:0,turns:0};");s=once(s,'function turn(body){','function turn(body){readonlyWork.turns++;');s=once(s,'for(const row of rows){let node','for(const row of rows){readonlyWork.rows++;let node');if(excess)s=once(s,"node.setAttribute(name,value);","{for(let i=0;i<16;i++)node.setAttribute(name,value);}");return s}
// The first cold turn also removes its script. Count changes inside the mounted column.
async function readonlyCost(n,seed=false){return page('readonly-'+n,async(e,send)=>{await e(`(()=>{readonlyWork.rows=readonlyWork.turns=0;globalThis.readonlyMutations=0;globalThis.readonlyObserver=new MutationObserver(records=>readonlyMutations+=records.length);globalThis.draft=document.querySelector("input");readonlyObserver.observe(draft.parentElement,{subtree:true,attributes:true,characterData:true,childList:true});globalThis.readonlyStarted=performance.now()})()`);await pointer(e,send,'button');return e(`(()=>{readonlyMutations+=readonlyObserver.takeRecords().length;readonlyObserver.disconnect();return {...readonlyWork,locked:draft.isConnected&&draft.readOnly,mutations:readonlyMutations,retained:document.querySelectorAll('[data-testid=retained]').length,ms:performance.now()-readonlyStarted}})()`)},s=>readonlyProbe(s,seed))}
function readonlyFailures(r){expect(r.locked).toBe(true);return r.rows>6||r.turns!==1||r.mutations!==1}
test('readonly work stays at one changed attribute beside retained rows',async()=>{const rows=[];for(const n of [8,64]){const r=await readonlyCost(n);expect(r.retained).toBe(n);expect(readonlyFailures(r),JSON.stringify(r)).toBe(false);rows.push(r)}console.info('READONLY_WORK_'+publicationMode+'='+JSON.stringify(rows))});
test('excess readonly writes fail the same property law',async()=>{for(const n of [8,64])expect(readonlyFailures(await readonlyCost(n,true))).toBe(true)});
test('static input readonly is a native property',async()=>{await page('readonly-static-input',async(e,send)=>{expect(await e(`document.querySelector('input').readOnly`)).toBe(true);expect((await ax(send,'input'))[0].states.readonly).toBe(true);if(publicationMode==='release')expect(await e(`document.scripts.length`)).toBe(0)})});

import './native-control-repairs-browser.test.mjs';

test('native focus outlines follow keyboard modality and preserve native input', async () => {
  await page('focus-outlines', async (evaluate, send) => {
    const paint = selector => evaluate(`(() => {
      const node = document.querySelector(${JSON.stringify(selector)});
      const style = getComputedStyle(node);
      return [node === document.activeElement, node.matches(':focus-visible'),
        style.outlineWidth, style.outlineStyle, style.outlineOffset, style.outlineColor];
    })()`);
    const ring = [true, true, '2px', 'solid', '1px', 'rgb(51, 119, 255)'];
    const checkbox = '#preview', range = 'input[type=range]';
    await key(send, 'Tab', 'Tab', 9);
    expect(await paint(checkbox)).toEqual(ring);
    await key(send, ' ', 'Space', 32);
    expect(await evaluate("document.querySelector('#preview').checked")).toBe(true);
    await key(send, 'Tab', 'Tab', 9);
    expect(await paint(range)).toEqual(ring);
    expect((await paint(checkbox))[3]).not.toBe('solid');
    const before = await evaluate("document.querySelector('input[type=range]').valueAsNumber");
    await key(send, 'ArrowRight', 'ArrowRight', 39);
    expect(await evaluate("document.querySelector('input[type=range]').valueAsNumber")).toBe(before + 1);
    await key(send, 'Tab', 'Tab', 9);
    expect(await paint('select')).toEqual(ring);
    await selectByTyping(evaluate, send, 'b', 'b');
    await key(send, 'Tab', 'Tab', 9);
    const native = await paint('input[aria-label=Default]');
    expect(native.slice(0, 2)).toEqual([true, true]);
    expect(native.slice(2)).not.toEqual(ring.slice(2));
    for (const type of ['keyDown', 'keyUp']) {
      await send('Input.dispatchKeyEvent', {type, key:'Tab', code:'Tab', windowsVirtualKeyCode:9, modifiers:8});
    }
    expect(await paint('select')).toEqual(ring);
    await send('Emulation.setEmulatedMedia', {features:[{name:'forced-colors',value:'active'}]});
    expect(await evaluate("matchMedia('(forced-colors:active)').matches")).toBe(true);
    expect((await paint('select')).slice(0, 5)).toEqual(ring.slice(0, 5));
    await evaluate(`{
      const label = document.createElement('label');
      label.htmlFor = 'preview';
      label.textContent = 'Preview';
      document.body.append(label);
    }`);
    await pointer(evaluate, send, 'label');
    expect(await evaluate("document.querySelector('#preview').checked")).toBe(false);
    const clicked = await paint(checkbox);
    expect(clicked[3] === 'solid').toBe(clicked[1]);
  });
});

test('press feedback is delivered on the primary down before the action', async () => {
  await page('press-haptic', async (evaluate, send) => {
    await evaluate(`{
      window.cues=[];
      navigator.vibrate=ms=>{cues.push(ms);return true};
      const button=document.querySelector('[data-testid=choose]');
      const label=button.appendChild(document.createElement('span'));
      label.textContent=' here';
    }`);
    const {x,y}=await evaluate(`(()=>{const b=document.querySelector('[data-testid=choose] span').getBoundingClientRect();return {x:b.left+b.width/2,y:b.top+b.height/2}})()`);
    const mouse=type=>send('Input.dispatchMouseEvent',{type,x,y,button:'left',clickCount:1});
    const state=()=>evaluate("[cues.slice(),document.querySelector('[data-testid=count]').textContent]");
    if (publicationMode === 'development') {
      const values=await evaluate(`(()=>{const host=[...document.querySelectorAll('*')].find(n=>n.sessionHost).sessionHost;return ['choose','quiet'].map(id=>host.style(id,'press_haptic'))})()`);
      expect(values).toEqual(['selection','none']);
    }
    await mouse('mousePressed');
    expect(await state()).toEqual([[5],'0']);
    await mouse('mouseReleased');
    expect(await state()).toEqual([[5],'1']);
    await evaluate(`{
      const down=(id,options={})=>document.querySelector('[data-testid='+id+']').dispatchEvent(
        new PointerEvent('pointerdown',{bubbles:true,isPrimary:true,button:0,...options}));
      down('choose',{button:2});down('choose',{isPrimary:false});down('off');down('quiet');
      down('choose');down('again');
      document.querySelector('[data-testid=again]').inert=true;down('again');
    }`);
    expect(await state()).toEqual([[5,12,12],'1']);
    await evaluate("navigator.vibrate=undefined");
    await pointer(evaluate,send,'[data-testid=choose]');
    expect(await state()).toEqual([[5,12,12],'2']);
  });
});
test('time uses local dates and updates an inline age at its next minute',async()=>{
  await page('time',async(e,send)=>{
    await e(`globalThis.epochNow=59980;Date.now=()=>epochNow;
      globalThis.times=[...document.querySelectorAll('time')];
      document.dispatchEvent(new Event('visibilitychange'))`);
    expect(await e('times[0].dateTime')).toBe('1970-01-01T00:00:00.000Z');
    expect(await e('times[0].textContent')).toBe(await e("new Intl.DateTimeFormat(undefined,{dateStyle:'medium'}).format(0)"));
    expect(await e('times[1].style.minInlineSize')).toBe('');
    expect(await e('times[1].textContent')).toBe(await e("new Intl.RelativeTimeFormat(undefined,{numeric:'auto'}).format(0,'second')"));
    await e(`new Promise(resolve=>{
      const observer=new MutationObserver(()=>{observer.disconnect();resolve()});
      observer.observe(times[1],{subtree:true,characterData:true,childList:true});
      epochNow=60000;
    })`);
    expect(await e('times[1].textContent')).toBe(await e("new Intl.RelativeTimeFormat(undefined,{style:'short'}).format(-1,'minute')"));
    expect(await e('times.slice(2).map(t=>t.textContent)')).toEqual(['00:00','01:00']);
    await pointer(e,send,'button');
    expect(await e('times.map(t=>Date.parse(t.dateTime))')).toEqual([120000,120000,120000,120000]);
    expect(await e('times[2].textContent')).toBe('01:00');
    expect(await e('times[0].textContent')).not.toContain('No date');
    await pointer(e,send,'button');
    expect(await e('times[0].textContent')).toBe('No date');
    expect(await e('times[0].dateTime')).toBe('');
  });
});

test('calendar inputs preserve wall times, labels and accepted model changes', () => page('calendar', async (e,send) => {
  for (const [type,name] of [['date','Day'],['time','Meal']]) {
    expect((await ax(send,'input[type='+type+']')).some(node=>node.name===name)).toBe(true);
  }
  const values = () => e(`[...document.querySelectorAll('input')].map(n=>[n.type,n.value,n.min,n.max])`);
  expect(await values()).toEqual([
    ['date','2024-02-29','2020-01-01','2030-12-31'],['time','12:30','00:00','23:59']
  ]);
  await e(`const [day,meal]=document.querySelectorAll('input');
    day.value='2024-03-10';day.dispatchEvent(new Event('input',{bubbles:true}));
    meal.value='23:59';meal.dispatchEvent(new Event('input',{bubbles:true}));
    meal.dispatchEvent(new Event('change',{bubbles:true}));`);
  expect(await e("document.querySelector('[data-testid=report]').textContent")).toBe('2024-03-10 23:59 23:59');
  await e("document.querySelector('button').click()");
  expect((await values()).map(row=>row[1])).toEqual(['2025-01-01','00:00']);
  await e("meal.focus()");
  await key(send,'ArrowUp','ArrowUp',38);
  expect(await e("meal.value!=='00:00' && document.querySelector('[data-testid=report]').textContent.includes(' '+meal.value+' ')")).toBe(true);
}));

for (const other of ['menu','text','local']) {
  test('calendar inputs share a page with a '+other+' control', () => page('calendar-'+other, async (e,send) => {
    await e("const meal=document.querySelector('input[type=time]');meal.focus()");
    await key(send,'ArrowUp','ArrowUp',38);
    expect(await e("meal.value!=='12:30' && document.querySelector('[data-testid=report]').textContent.includes(' '+meal.value+' ')")).toBe(true);
    await e("document.querySelector('button').click()");
    expect(await e("meal.value")).toBe('00:00');
    if(other==='menu')expect(await e("document.querySelector('select').value")).toBe('00:00');
    if(other==='local'){
      await e(`const start=document.querySelector('input[type=datetime-local]');
        start.value='2025-01-01T23:15';start.dispatchEvent(new Event('input',{bubbles:true}));`);
      expect(await e("document.querySelector('[data-testid=report]').textContent")).toEndWith('2025-01-01T23:15');
    }
  }));
}
