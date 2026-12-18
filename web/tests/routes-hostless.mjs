import vm from 'node:vm';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {Node} from './saves-hostless.mjs';
import {compareFrame,comparisons,at as checkpoint} from './comparison.mjs';
import {documentFor,seeds,replyFor,history as historyKey,listed,served,openingAddress,visitSeedRefusal,valueSeedRefusal} from './routes-publication.mjs';
// Layout eligibility is exercised in browsers. The model supplies the selector surface.
export const routeCSS = {
  escape(value) {
    return String(value).replace(/[^a-zA-Z0-9_-]/gu, c => '\\' + c.codePointAt(0).toString(16) + ' ');
  },
};
export const routeMedia = media => ({media, matches: false, addEventListener() {}});
const plainBlocked = '[hidden],[inert]';
const splitBlocked = '[hidden],[inert]:not([data-route-top=false]),[data-route-top=false]';
function scrollerKeys(selector) {
  const keys = selector.split(',').map(part => /^\[data-k(\^?)="?([nm]\d+[\[-]?)"?\]$/.exec(part));
  assert.ok(keys.every(Boolean), 'unsupported scroller selector ' + selector);
  return keys;
}
function matchesScroller(node, keys) {
  return keys.some(([, prefix, key]) => prefix ? node.dataset.k?.startsWith(key) : node.dataset.k === key);
}
function blockedScroller(blocked) {
  if (blocked === plainBlocked) return node => node.hidden || node.inert ||
    node.getAttribute('inert') !== null || node.getAttribute('hidden') !== null;
  assert.ok(blocked.startsWith(splitBlocked), 'unsupported scroll coverage ' + blocked);
  const rest = blocked.slice(splitBlocked.length);
  const keys = /^(?::not\(\[data-k=([^\]]+)\]\))?(?:,\s*\[data-k=([^\]]+)\])?$/.exec(rest);
  assert.ok(keys, 'unsupported split pane exclusion ' + rest);
  const [, shown, skip] = keys;
  return node => {
    const key = routeCSS.escape(node.dataset.k);
    if (node.hidden || node.getAttribute('hidden') !== null || key === skip) return true;
    if (node.getAttribute('data-route-top') === 'false') return key !== shown;
    return node.inert || node.getAttribute('inert') !== null;
  };
}
export class RouteNode extends Node {
  scrollLeft = 0;
  scrollTop = 0;
  get isConnected() { return this.document.body.contains(this); }
  setAttribute(name, value) {
    super.setAttribute(name, value);
    if (name === 'data-route-top') this.dataset.routeTop = String(value);
  }
  matches(selector) {
    if (selector === '[data-route-top=false]') return this.dataset.routeTop === 'false';
    if (selector === ':disabled') return Boolean(this.disabled || this.getAttribute('disabled') !== null);
    if (selector === '[inert],[inert] *') return Boolean(this.closest('[inert]'));
    if (selector === ':disabled,[inert],[inert] *') {
      return Boolean(this.disabled || this.getAttribute('disabled') !== null || this.closest('[inert]'));
    }
    return matchesScroller(this, scrollerKeys(selector));
  }
  closest(selector){
    if(selector==='[inert]'){for(let n=this;n;n=n.parentElement)if(n.inert||n.getAttribute('inert')!==null)return n;return null;}
    for(let n=this;n;n=n.parentElement)if(n.inert||n.getAttribute('inert')!==null||n.getAttribute('hidden')!==null||n.getAttribute('aria-hidden')==='true')return n;return null;
  }
  getClientRects(){return this.closest()?[]:[{}];}
  querySelectorAll(selector){
    if (selector.startsWith(':is([data-k')) {
      const sections = /^:is\(([^)]*)\):not\((.*),:scope :is\(\2\) \*\)$/.exec(selector);
      assert.ok(sections, 'unsupported shown-scroller selector ' + selector);
      const keys = scrollerKeys(sections[1]), blocked = blockedScroller(sections[2]);
      return super.querySelectorAll('[data-k]').filter(node => {
        if (!matchesScroller(node, keys)) return false;
        for (let parent = node; parent && parent !== this; parent = parent.parentElement) {
          if (blocked(parent)) return false;
        }
        return true;
      });
    }
    if(!selector.startsWith('h1,'))return super.querySelectorAll(selector);const rows=[];const visit=n=>{if(/^h[1-6]$/.test(n.tagName)||n.getAttribute('role')==='heading')rows.push(n);n.children.forEach(visit)};this.children.forEach(visit);return rows;
  }
}
// A document's scripts as a browser runs them: every inline classic script in document order, the
// launch script included, each with its own element as `document.currentScript` while it runs. A
// data block is not run. The runner parses no markup, so a script element is the body's child as
// `parentElement` reads it, and not among the body's children.
export function documentScripts(html){
  return Array.from(html.matchAll(/<script(\s[^>]*)?>([\s\S]*?)<\/script>/g),([,tag='',text])=>{
    const attrs=Object.fromEntries(Array.from(tag.matchAll(/([^\s=]+)(?:=(?:"([^"]*)"|([^\s"]*)))?/g),([,k,q,v])=>[k,q??v??'']));
    return {attrs,script:new vm.Script(text)};
  }).filter(({attrs})=>{
    if(attrs.type==='application/json')return false;
    assert.ok(!('src' in attrs)&&!('type' in attrs),'the hostless runner runs inline classic scripts: '+JSON.stringify(attrs));
    return true;
  });
}
class ScriptElement extends Node{
  get parentNode(){return this.parentElement;}
  hasAttribute(name){return this.getAttribute(name)!==null;}
  remove(){this.parentElement=null;}
  replaceWith(){this.parentElement=null;}
}
export function runScripts(scripts,document,context){
  for(const {attrs,script} of scripts){
    const element=document.currentScript=new ScriptElement('script',document);element.parentElement=document.body;
    for(const [name,value] of Object.entries(attrs))element.setAttribute(name,value);
    try{script.runInContext(context);}finally{document.currentScript=null;}
  }
}
const launchScript=({attrs})=>'data-exact-route-requests' in attrs;
const sites=new Map();
function site(path) {
  if (!sites.has(path)) {
    const table=JSON.parse(readFileSync(join(path,'routes.json'))), compiled=new Map();
    sites.set(path,{table,html:file=>readFileSync(join(path,file),'utf8'),scripts(file,html) {
      if (!compiled.has(file)) compiled.set(file,documentScripts(html));
      return compiled.get(file);
    }});
  }
  return sites.get(path);
}
// `skip` names scripts the runner leaves out; only the runner's own seed passes one.
export async function compareRoute(p,path,skip=()=>false){
  assert.ok(!p.unavailable,'reference unavailable: '+p.unavailable);
  const s=site(path),row=documentFor(s.table,p.scenario.entry),html=s.html(row.document);
  let document,root,context,x,fetches=[];
  const location=new URL('https://routes.invalid'+p.scenario.entry),events=new Map(),entries=[];let at=-1,id=0;
  const move=(value)=>{if(value===undefined)return;const url=new URL(value,location);location.href=url.href;};
  const entryChange=(navigationType,from)=>{for(const f of events.get('navigation:currententrychange')||[])f({navigationType,from});};
  const navigation={
    get currentEntry(){return this.entries()[at]},
    entries(){return entries.map((e,index)=>({index,key:String(index),id:e.id,url:location.origin+e.url,getState:()=>structuredClone(e.nstate)}))},
    updateCurrentEntry({state}){const from=this.currentEntry;entries[at].nstate=structuredClone(state);entryChange(undefined,from);},
    addEventListener(name,f){const key='navigation:'+name;if(!events.has(key))events.set(key,[]);events.get(key).push(f);},
    traverseTo(key){history.go(Number(key)-at);const committed=new Promise(resolve=>queueMicrotask(resolve));return {committed,finished:committed};},
  };
  const history={
    get state(){return entries[at]?.state},
    replaceState(state,_,url){const from=navigation.currentEntry;move(url);entries[at<0?at=0:at]={state,id:++id,url:location.pathname+location.search};entryChange('replace',from);},
    pushState(state,_,url){const from=navigation.currentEntry;move(url);entries.length=++at;entries.push({state,id:++id,url:location.pathname+location.search});entryChange('push',from);},
    go(delta){const index=at+delta;if(!entries[index])return;const from=navigation.currentEntry;at=index;move(entries[at].url);queueMicrotask(()=>entryChange('traverse',from));},
  };
  entries.push({id:++id,url:location.pathname+location.search});at=0;
  function boot(){events.clear();const row=documentFor(s.table,location.pathname+location.search),html=s.html(row.document);
  document={head:{insertAdjacentHTML(){}},title:html.match(/<title>(.*?)<\/title>/)?.[1],createElement(tag){return new RouteNode(tag,this)},activeElement:null};
  root=document.body=new RouteNode('body',document);document.currentScript=null;
  // A browser rejects an aborted fetch with AbortError; the reply itself is scheduled by the history.
  context=vm.createContext({document,location,history,navigation,Element:RouteNode,CSS:routeCSS,matchMedia:routeMedia,
    MutationObserver:class{observe(){}disconnect(){}takeRecords(){return [];}},
    scrollX:0,scrollY:0,requestAnimationFrame(){},scrollTo(){},getComputedStyle:()=>({visibility:'visible'}),console,crypto,URL,URLSearchParams,AbortController,DOMException,structuredClone,performance,setTimeout,clearTimeout,queueMicrotask,
    addEventListener(name,f){if(!events.has(name))events.set(name,[]);events.get(name).push(f)},
    removeEventListener(name,f){events.set(name,(events.get(name)||[]).filter(g=>g!==f));},
    fetch(url,options){fetches.push({url,options});return new Promise((_,reject)=>options.signal.addEventListener('abort',()=>reject(new DOMException('aborted','AbortError'))));},
  });
    context.self=context;
    runScripts(s.scripts(row.document,html).filter(t=>!skip(t)),document,context);
    x=root.routeCheck;assert.ok(x,'emitted route hook');
  }
  compareFrame(row.status??200,served(p.entry),p.name+' document status','document status');
  if(p.entry.refusal?.reason==='UnknownRoute'){compareFrame({scripts:(html.match(/<script/g)||[]).length},{scripts:0},p.name+' stateless document','script');return 1;}
  boot();
  if(p.entry.refusal){compareFrame(x.entry,p.entry,p.name+' entry refusal','entry');return 1;}
  const settle=async()=>{for(let n=0;n<6;n++)await Promise.resolve();};let frames=0;
  for(let i=0;i<p.expected.length;i++)try{
    if(i){const s=p.steps[i-1];
      if(s.op==='reload'){for(const f of events.get('pagehide')||[])f({persisted:false});await settle();fetches=[];boot();}
      else if(s.op==='back'||s.op==='forward')history.go(s.op==='back'?-1:1);
      else if(s.op==='reply')x.reply(s.ticket,replyFor(s,p.expected[i]));
      else if(s.op==='land')root.exact.land();
      else if(s.op==='quiet'){}
      else if(s.op==='press')root.querySelector(`[data-testid=${s.id}]`).click();
      else if(s.op==='edit'){const n=root.querySelectorAll('[data-testid=title]').find(n=>{for(let p=n;p;p=p.parentElement)if(p.inert)return false;return true;});if(n){n.value=s.value;n.dispatchEvent({type:'input'});}}
      else if(s.op==='push'&&p.scenario.subject==='apps/notes')x.move('push',s.url);
      else if(s.op==='open'&&p.scenario.subject==='apps/notes')x.open(s.url);
      else if(s.url){const n=root.querySelector('[data-testid=destination]');n.value=s.url;n.dispatchEvent({type:'input'});root.querySelector(`[data-testid=${s.op==='replace'?'replaceTo':s.op}]`).click();}
      else root.querySelector(`[data-testid=${s.op}]`).click();
    }
    await settle();const f=x.frame();
    const active=node=>{for(let n=node;n;n=n.parentElement)if(n.inert||n.getAttribute('inert')!==null)return false;return true;};
    const find=id=>root.querySelectorAll('[data-testid='+id+']').find(active);
    for(const key of ['heading','pending','failed','count'])f[key]=find(key)?.textContent??'';
    Object.assign(f,{title:document.title,value:find('title')?.value??'',visible:f.url.startsWith('/items/')?'item':f.url.startsWith('/about')?'about':f.url.startsWith('/notes/')?'note':'home',historyPosition:at,historyEntries:entries.length});
    if(p.expected[i].list){f.list=[1,2].map(id=>find('title-'+id)?.textContent??'');f.error=find('error')?.textContent??'';}
    const expected={...p.expected[i]};delete expected.plain;delete expected.painted;compareFrame(f,expected,`${p.name} hostless step ${i}`);compareFrame(location.pathname+location.search,p.expected[i].url,`${p.name} address ${i}`,'address');
    if(!i)compareFrame(location.pathname+location.search+location.hash,openingAddress(expected.url,p.scenario.entry),p.name+' opening address','address');
    compareFrame(fetches.map(({url,options:o},n)=>({ticket:n+1,url,method:o.method,body:o.body||'',headers:o.headers,forced:o.cache==='reload'})),p.expected[i].requests,`${p.name} fetches ${i}`,'requests sent');
    compareFrame(fetches.flatMap(({options:o},n)=>o.signal.aborted?[n+1]:[]),p.expected[i].cancelled,`${p.name} aborts ${i}`,'requests aborted');frames++;
  }catch(error){error.message=historyKey(p.scenario.entry,p.steps)+": "+error.message;throw checkpoint(i,error);}
  return frames;
}
// The history product: one page per line on stdin; each disagreement is reported once, by its shortest history.
async function product(path){
  const failures=new Map(),missingPushes=new Map();let runs=0,failed=0,frames=0,missingPushRuns=0,line='';
  const start=performance.now();
  const run=async text=>{const p=JSON.parse(text);runs++;
    if(p.missingPushes?.length)missingPushRuns++;
    for(const [step,url] of p.missingPushes??[])missingPushes.set(historyKey(p.scenario.entry,p.steps.slice(0,step)),url);
    try{frames+=await compareRoute(p,path);}catch(error){if(!error.comparison)throw error;
      failed++;
      const addresses=frame=>frame?.visits?.map(([,url])=>url);
      const stack=error.fields.split(',').includes('visits')&&
        JSON.stringify(addresses(error.actual))!==JSON.stringify(addresses(error.expected));
      const k={history:historyKey(p.scenario.entry,p.steps.slice(0,error.checkpoint??0)),reason:error.reason,stack};failures.set(JSON.stringify(k),k);}};
  for await(const chunk of Bun.stdin.stream()){line+=new TextDecoder().decode(chunk);const rows=line.split('\n');line=rows.pop();for(const r of rows)if(r)await run(r);}
  if(line)await run(line);
  console.info('ROUTES_PRODUCT='+JSON.stringify({runs,failed,frames,ms:performance.now()-start,
    failures:[...failures.values()],missingPushes:[...missingPushes],missingPushRuns}));
}
if(import.meta.main&&process.argv[2]==='--product')await product(process.argv[3]);
else if(import.meta.main){const input=JSON.parse(readFileSync(process.argv[2])),start=performance.now(),awaited=listed(input.subject);
  const frames=await comparisons(input.pages,p=>compareRoute(p,input.site),awaited);
  const values=Object.entries(input.valueSeeds??{}).map(([seed,w])=>[seed,w.name]);
  for(const [seed,name]of [...Object.entries(input.seedCases||seeds),...values]){const p=input.pages.find(p=>p.name===name);assert.ok(p,seed);
    if(awaited.some(w=>w.check===name)){console.info(`hostless seed ${seed} waits on its listed witness ${name}`);continue;}
    await compareRoute(p,input.site);await assert.rejects(()=>compareRoute(p,input.seeds[seed]),error=>{
      if(input.visitSeeds?.[seed])return visitSeedRefusal(error,p,input.visitSeeds[seed],'hostless development');
      if(input.valueSeeds?.[seed])return valueSeedRefusal(error,seed,input.valueSeeds[seed],'hostless development');
      return error.comparison===true;
    });
    console.info('hostless seed refused: '+seed);}
  // A runner that skips the launch script again is refused by the first page whose document has one.
  const s=site(input.site),file=p=>documentFor(s.table,p.scenario.entry).document;
  const launched=input.pages.find(p=>!p.unavailable&&!p.entry.refusal&&s.scripts(file(p),s.html(file(p))).some(launchScript));
  assert.ok(launched||input.subject!=='apps/notes','a Notes document carries a launch script');
  if(launched){await compareRoute(launched,input.site);
    await assert.rejects(()=>compareRoute(launched,input.site,launchScript),/launchScript\.exactLaunch/);
    console.info('hostless runner seed refused: skip-launch ('+launched.name+')');}
  console.info(JSON.stringify({hostless:input.pages.length,frames,ms:performance.now()-start}));
}
