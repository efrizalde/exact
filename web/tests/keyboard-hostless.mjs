// The keyboard comparison without a browser: the emitted elements and attributes against the
// scene's role, focus order and disabled flag. What Tab, Enter and Space do to an element is
// HTML's rule for that element; a key handled only by script is not the platform's control.
import assert from 'node:assert/strict';
import vm from 'node:vm';
import {readFileSync,existsSync} from 'node:fs';
import {join} from 'node:path';
import {Node} from './saves-hostless.mjs';
import {compareFrame,comparisons} from './comparison.mjs';
import {documentFor} from './routes-publication.mjs';
import {documentScripts,runScripts} from './routes-hostless.mjs';
import awaited from './keyboard-awaited.json';
const dimensions={hostless:['element','order'],chrome:['tab','enter','space','accessibility']};
export function documentOf(site,entry){
  const table=join(site,'routes.json');return existsSync(table)?documentFor(JSON.parse(readFileSync(table)),entry).document:'index.html';
}
// HTML's sequential focus navigation and activation behaviour, read from the element and its ancestors.
const control=n=>['button','input','select','textarea'].includes(n.tagName);
const inert=n=>!!n&&(n.getAttribute('inert')!==null||inert(n.parentElement));
const disabled=n=>control(n)&&n.getAttribute('disabled')!==null;
const index=n=>n.getAttribute('tabindex')===null?(control(n)||n.tagName==='a'&&n.getAttribute('href')!==null?0:null):Number(n.getAttribute('tabindex'));
const focusable=n=>!inert(n)&&!disabled(n)&&index(n)!==null&&index(n)>=0;
const role=n=>n.getAttribute('role')??({button:'button',input:'textbox'})[n.tagName]??(n.tagName==='a'&&n.getAttribute('href')!==null?'link':'none');
function activation(n){
  if(inert(n)||disabled(n))return 'none';
  if(n.tagName==='button')return 'native';
  if(n.tagName==='a'&&n.getAttribute('href')!==null)return 'link';
  // A text field's key listener releases the value its writer holds; a key there activates nothing.
  const keys=!['input','textarea'].includes(n.tagName)&&(n.onkeydown||n.onkeyup);
  return keys?'script':n.onclick?'pointer':'none';
}
export function order(root){
  const all=[];const visit=n=>{if(n!==root&&focusable(n))all.push(n);n.children.forEach(visit);};visit(root);
  const positive=all.filter(n=>index(n)>0).sort((a,b)=>index(a)-index(b));
  return [...positive,...all.filter(n=>index(n)===0)].map(n=>n.dataset.testid??n.tagName);
}
// The record the scene asks for: what a native element of the node's role gives.
export const wanted=c=>c.nodes.map(n=>({id:n.id,role:n.role,focusable:c.focus.includes(n.id),disabled:n.disabled,activation:n.pressable&&!n.disabled&&!n.inert?'native':'none'}));
class Element extends Node{
  removeAttribute(k){delete this.attrs[k];if(k.startsWith('data-'))delete this.dataset[k.slice(5)];}
  get inert(){return this.getAttribute('inert')!==null;}
  set inert(v){v?this.setAttribute('inert',''):this.removeAttribute('inert');}
  get disabled(){return this.getAttribute('disabled')!==null;}
  set disabled(v){v?this.setAttribute('disabled',''):this.removeAttribute('disabled');}
}
async function open(c,site){
  const html=readFileSync(join(site,documentOf(site,c.entry)),'utf8');
  const document={head:{insertAdjacentHTML(){}},title:'',createElement(tag){return new Element(tag,this)},activeElement:null};
  const root=document.body=new Element('body',document);
  const location=new URL('https://keyboard.invalid'+c.entry),entries=[];let at=-1;
  const move=url=>{location.href=new URL(url,location).href;};
  const history={get state(){return entries[at]?.state},replaceState(state,_,url){move(url);entries[at<0?at=0:at]={state};},pushState(state,_,url){move(url);entries.length=++at;entries.push({state});},go(){}};
  let state;const navigation={currentEntry:{index:0,key:'0',getState:()=>state},entries:()=>[],updateCurrentEntry:s=>state=s.state,addEventListener(){}};
  const context=vm.createContext({document,location,history,navigation,scrollTo(){},console,crypto,URL,URLSearchParams,AbortController,DOMException,structuredClone,performance,setTimeout,clearTimeout,queueMicrotask,Response,TextDecoder,
    exactClockNow:()=>0,addEventListener(){},removeEventListener(){},
    fetch(url){const body=c.replies[url];return body===undefined?new Promise(()=>{}):Promise.resolve(new Response(JSON.stringify(body),{status:200}));},
  });
  const scripts=documentScripts(html);
  if(!scripts.length)throw Error(`${c.name}: the document has no script`);
  runScripts(scripts,document,context);
  for(let n=0;n<20;n++){await new Promise(r=>setTimeout(r,0));}
  return root;
}
export async function compareHostless(c,site,dimension){
  const root=await open(c,site),find=id=>root.querySelector(`[data-testid=${id}]`);
  if(dimension==='order')compareFrame(order(root),c.focus,`${c.name} order`,'order');
  else {const nodes=c.nodes.filter(n=>!n.inert||find(n.id));compareFrame(nodes.map(n=>{const e=find(n.id);if(!e)throw Error(`${c.name}: ${n.id} is not emitted`);
    return {id:n.id,role:role(e),focusable:order(root).includes(n.id),disabled:disabled(e),activation:activation(e)};}),wanted({...c,nodes}),`${c.name} element`,'element');}
  return 1;
}
export const rows=(input,kind)=>input.cases.flatMap(c=>dimensions[kind].map(d=>({name:`${c.name} ${d}`,c,d})));
export const listed=kind=>awaited.filter(w=>dimensions[kind].includes(w.check.split(' ').at(-1)));
const note = id => id.startsWith('row-');
const changeElements = (matches, changed) => nodes => nodes.map(n => matches(n.id) ? {...n, ...changed} : n);
const changes = {
  'not-focusable': {
    element: changeElements(note, {focusable:false}),
    tab: ids => ids.filter(id => !note(id)),
  },
  'tabindex-reorders': {
    tab: ids => ['open', ...ids.filter(id => id !== 'open')],
  },
  'click-without-keys': {
    element: changeElements(note, {activation:'pointer'}),
    press: keys => Object.fromEntries(Object.entries(keys).map(([id, value]) => [id, note(id) ? false : value])),
  },
  'disabled-activates': {
    element: changeElements(id => id === 'unavailable', {focusable:true, disabled:false, activation:'native'}),
    tab: (ids, c) => c.nodes.map(n => n.id).filter(id => id === 'unavailable' || ids.includes(id)),
    press: keys => ({...keys, unavailable:true}),
    accessibility: tree => ({...tree, unavailable:{...tree.unavailable, disabled:false}}),
  },
};
export async function checkSeeds(input, kind, compare) {
  const carrier = kind === 'chrome' ? 'Chrome' : 'hostless';
  assert.deepEqual(Object.keys(input.seeds).sort(), Object.keys(changes).sort(), 'keyboard seeds');
  for (const [seed, {case:name, site}] of Object.entries(input.seeds)) {
    const c = input.cases.find(c => c.name === name), refused = [];
    for (const dimension of dimensions[kind]) {
      const field = {order:'tab', enter:'press', space:'press'}[dimension] ?? dimension;
      const change = changes[seed][field];
      const label = `${carrier} seed ${seed} (${dimension})`;
      try {
        await compare(c, site, dimension);
      } catch (error) {
        if (!error.comparison || error.fields !== dimension || !change) throw error;
        assert.deepEqual(error.actual, change(error.expected, c), label);
        refused.push(dimension);
        continue;
      }
      assert.ok(!change, `${label} did not change the reference`);
    }
    assert.ok(refused.length, `${carrier} missed keyboard seed ${seed}`);
    console.info(`${carrier} seed refused: ${seed} (${refused.join(', ')})`);
  }
}
if(import.meta.main){
  const input=JSON.parse(readFileSync(process.argv[2])),start=performance.now();
  const checks=await comparisons(rows(input,'hostless'),r=>compareHostless(r.c,r.c.site,r.d),listed('hostless'));
  await checkSeeds(input, 'hostless', compareHostless);
  console.info(JSON.stringify({keyboard:'hostless',cases:input.cases.length,checks,ms:Math.round(performance.now()-start)}));
}
