// The keyboard comparison in Chrome. The scene names the nodes, their order and eligibility; a
// plain page with one native element per node records what Tab, Enter and Space do and what the
// accessibility tree says, and the emitted page must record the same.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {siteFor} from './routes-browser.mjs';
import {compareFrame,comparisons} from './comparison.mjs';
import {documentOf,rows,listed,checkSeeds} from './keyboard-hostless.mjs';
const escape=s=>String(s).replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/"/g,'&quot;');
// The reference: each node as the element a hand-built page would use, an inert one inside `inert`.
export function plain(c){
  const element=n=>n.pressable?`<button type="button" data-testid="${n.id}"${n.disabled?' disabled':''}>${escape(n.name)}</button>`:
    `<input data-testid="${n.id}" aria-label="${escape(n.name)}"${n.disabled?' disabled':''}>`;
  return `<!doctype html><title>plain</title><body>${c.nodes.map(n=>n.inert?`<div inert>${element(n)}</div>`:element(n)).join('')}</body>`;
}
const keys={Tab:{key:'Tab',code:'Tab',windowsVirtualKeyCode:9},Enter:{key:'Enter',code:'Enter',windowsVirtualKeyCode:13,text:'\r'},Space:{key:' ',code:'Space',windowsVirtualKeyCode:32,text:' '}};
async function key(page,name){const k=keys[name];await page.call('Input.dispatchKeyEvent',{type:'keyDown',...k});await page.call('Input.dispatchKeyEvent',{type:'keyUp',...k,text:undefined});}
const settle=page=>page.evaluate('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))');
// A click that reaches the window is recorded and stopped there, so recording changes no state.
const recorder=`addEventListener('click',e=>{(self.clicks??=[]).push(e.target.closest?.('[data-testid]')?.dataset.testid??e.target.nodeName);e.stopImmediatePropagation();},true)`;
async function record(page,c){
  await page.evaluate(`document.activeElement?.blur();self.clicks=[];`);const tab=[];
  for(let n=0;n<c.nodes.length+3;n++){await key(page,'Tab');const at=await page.evaluate(`document.activeElement===document.body||!document.activeElement?null:document.activeElement.dataset?.testid??document.activeElement.nodeName`);if(at===null||tab.includes(at))break;tab.push(at);}
  const press={};
  for(const name of ['Enter','Space']){press[name]={};for(const n of c.nodes){
    await page.evaluate(`document.activeElement?.blur();self.clicks=[];document.querySelector(${JSON.stringify(`[data-testid="${n.id}"]`)})?.focus()`);
    await key(page,name);await settle(page);press[name][n.id]=(await page.evaluate('self.clicks')).includes(n.id);}}
  const {root}=await page.call('DOM.getDocument',{depth:-1}),accessibility={};
  for(const n of c.nodes){const {nodeId}=await page.call('DOM.querySelector',{nodeId:root.nodeId,selector:`[data-testid="${n.id}"]`});
    if(!nodeId){accessibility[n.id]=n.inert?{ignored:true}:{missing:true};continue;}
    const ax=(await page.call('Accessibility.getPartialAXTree',{nodeId,fetchRelatives:false})).nodes[0];
    const disabled=ax.properties?.find(p=>p.name==='disabled')?.value.value??false;
    accessibility[n.id]=ax.ignored?{ignored:true}:{role:ax.role?.value,name:ax.name?.value??'',disabled};}
  return {tab,enter:press.Enter,space:press.Space,accessibility};
}
async function opened(page,url,c,replies){
  await page.call('Page.addScriptToEvaluateOnNewDocument',{source:`(()=>{const native=fetch,replies=${JSON.stringify(replies)};self.fetch=(url,o)=>String(url) in replies?Promise.resolve(new Response(JSON.stringify(replies[url]),{status:200})):native(url,o);${recorder}})()`});
  await page.call('DOM.enable');await page.call('Accessibility.enable');await page.navigate(url);
  for(let n=0;n<200;n++){if(await page.evaluate(`${JSON.stringify(c.nodes.filter(n=>!n.inert).map(n=>n.id))}.every(id=>document.querySelector('[data-testid="'+id+'"]'))`))break;await Bun.sleep(10);}
  await settle(page);
}
// What the plain page records for each case, once.
const references=new Map();
async function reference(c,tab){
  if(references.has(c.name))return references.get(c.name);
  const html=plain(c);const page=await tab();
  try{await siteFor((_,res)=>{res.setHeader('Content-Type','text/html');res.end(html);},async origin=>opened(page,origin+'/',c,{}));
    const r=await record(page,c);
    // The instrument agrees with the scene before it judges anything: the plain page's order is the scene's.
    assert.deepEqual(r.tab,c.focus,`${c.name}: the plain page's Tab order is not the scene's focus order`);
    references.set(c.name,r);return r;}finally{await page.close();}
}
// What the emitted page records, once per site and case.
const recorded=new Map();
async function emitted(c,site,tab){
  const k=site+' '+c.name;if(recorded.has(k))return recorded.get(k);const page=await tab();
  try{const r=await siteFor((req,res)=>{res.setHeader('Content-Type','text/html');res.end(readFileSync(join(site,documentOf(site,req.url))));},
      async origin=>{await opened(page,origin+c.entry,c,c.replies);return record(page,c);});
    assert.deepEqual(page.errors(),[],`${c.name}: page exception`);recorded.set(k,r);return r;}finally{await page.close();}
}
export async function compareChrome(c,site,dimension,tab){
  const expected=await reference(c,tab),actual=await emitted(c,site,tab);
  compareFrame(actual[dimension],expected[dimension],`${c.name} ${dimension}`,dimension);
  if(dimension==='tab')compareFrame(actual.tab,c.focus,`${c.name} scene order`,'tab');
  return 1;
}
export function keyboardTests({test,tab}){
  if(!process.env.EXACT_KEYBOARD)return;
  test('keyboard comparison in Chrome',async()=>{
    const input=JSON.parse(readFileSync(process.env.EXACT_KEYBOARD)),start=performance.now();
    const checks=await comparisons(rows(input,'chrome'),r=>compareChrome(r.c,r.c.site,r.d,tab),listed('chrome'));
    await checkSeeds(input, 'chrome', (c, site, d) => compareChrome(c, site, d, tab));
    console.info(JSON.stringify({keyboard:'chrome',cases:input.cases.length,checks,ms:Math.round(performance.now()-start)}));
  },600000);
}
