// The hostless carrier for the refused-turn product. It reads the emitted
// document into a small DOM, runs the page's own script, completes requests
// through the page's fetch, and compares every checkpoint with the engine's
// frame using the web's one comparison. Every difference is reported; none stops a run.
import vm from 'node:vm';
import {compareFrame} from './comparison.mjs';

class Text {
  constructor(data){this.data=data;this.parentElement=null;}
  get textContent(){return this.data;}
  remove(){if(this.parentElement){const a=this.parentElement.childNodes;a.splice(a.indexOf(this),1);this.parentElement=null;}}
  contains(n){return n===this;}
}
class Element {
  constructor(tag,document){this.tagName=tag.toUpperCase();this.ownerDocument=document;this.childNodes=[];this.attrs={};this.dataset={};this.parentElement=null;this._value='';}
  get parentNode(){return this.parentElement;}
  get isConnected(){return this===this.ownerDocument.body||this.parentElement?.isConnected===true;}
  get children(){return this.childNodes.filter(n=>n instanceof Element);}
  get firstChild(){return this.childNodes[0]??null;}
  get firstElementChild(){return this.children[0]??null;}
  get nextElementSibling(){const a=this.parentElement.children;return a[a.indexOf(this)+1]??null;}
  get textContent(){return this.childNodes.map(n=>n.textContent).join('');}
  set textContent(v){for(const n of this.childNodes)n.parentElement=null;this.childNodes=[];this.append(new Text(String(v)));}
  get value(){return this._value;}
  set value(v){this._value=String(v);}
  setAttribute(k,v){this.attrs[k]=String(v);if(k.startsWith('data-'))this.dataset[k.slice(5).replace(/-(.)/g,(_,c)=>c.toUpperCase())]=String(v);if(k==='value')this._value=String(v);}
  getAttribute(k){return this.attrs[k]??null;}
  append(...nodes){for(const n of nodes){const node=typeof n==='string'?new Text(n):n;node.remove();node.parentElement=this;this.childNodes.push(node);}}
  insertBefore(n,cursor){n.remove();n.parentElement=this;const i=cursor?this.childNodes.indexOf(cursor):-1;if(i<0)this.childNodes.push(n);else this.childNodes.splice(i,0,n);}
  remove(){if(this.parentElement){const a=this.parentElement.childNodes;a.splice(a.indexOf(this),1);this.parentElement=null;}}
  contains(n){return n===this||this.childNodes.some(c=>c.contains(n));}
  matches(selector){
    if(selector==='input:not([type=file]),select,textarea'){
      return this.tagName==='SELECT'||this.tagName==='TEXTAREA'||
        (this.tagName==='INPUT'&&this.getAttribute('type')?.toLowerCase()!=='file');
    }
    const m=/^\[([\w-]+)(\^?=)?["']?([^\]"']*)["']?\]$/.exec(selector);
    if(!m)throw Error(`unsupported selector ${selector}`);
    const v=this.attrs[m[1]];
    return v!==undefined&&(!m[2]||(m[2]==='='?v===m[3]:v.startsWith(m[3])));
  }
  querySelectorAll(selector){const out=[];const visit=n=>{for(const c of n.children){if(c.matches(selector))out.push(c);visit(c);}};visit(this);return out;}
  querySelector(selector){return this.querySelectorAll(selector)[0]??null;}
  addEventListener(type,run){(this.listeners??=[]).push([type,run]);}
  removeEventListener(type,run){this.listeners=this.listeners?.filter(([name,fn])=>name!==type||fn!==run);}
  dispatchEvent(e){let stopped=false;const event={...e,target:this,stopPropagation(){stopped=true;}};for(let n=this;n&&!stopped;n=n.parentElement){n['on'+e.type]?.(event);for(const [t,run] of n.listeners??[])if(t===e.type)run(event);if(!e.bubbles)break;}}
  click(){this.dispatchEvent({type:'click',bubbles:true});}
  focus(){this.ownerDocument.activeElement=this;}
  blur(){if(this.ownerDocument.activeElement===this)this.ownerDocument.activeElement=this.ownerDocument.body;}
  setSelectionRange(){}
}
const VOID=new Set(['meta','link','input','br','img','hr']);
const decode=s=>s.replace(/&(amp|lt|gt|quot|#39);/g,(_,e)=>({amp:'&',lt:'<',gt:'>',quot:'"','#39':"'"})[e]);
// Reads the emitted body. Classic scripts run in order with their own currentScript.
function read(html,document){
  const body=new Element('body',document),scripts=[];let map;let at=body,i=html.indexOf('<body>')+6;const end=html.lastIndexOf('</body>');
  while(i<end){
    if(html.startsWith('</',i)){at=at.parentElement;i=html.indexOf('>',i)+1;continue;}
    if(html[i]==='<'){const close=html.indexOf('>',i);const tag=/^<([\w-]+)/.exec(html.slice(i,close))[1];const node=new Element(tag,document);
      for(const m of html.slice(i+1+tag.length,close).matchAll(/([\w-]+)(?:="([^"]*)")?/g))node.setAttribute(m[1],decode(m[2]??''));
      if(tag==='script'){
        const end=html.indexOf('</script>',close);
        if(end<0)throw Error('unterminated script');
        const type=node.getAttribute('type');
        if(type==='importmap')map=JSON.parse(html.slice(close+1,end));
        else if(type!=='application/json'){
          if((type!==null&&type!=='text/javascript')||node.getAttribute('src')!==null)throw Error('unsupported executable script in refused-turn carrier');
          node.parentElement=at;
          node.remove=()=>{node.parentElement=null;};
          node.replaceWith=text=>{
            if(text!=='')throw Error('unsupported script replacement');
            node.remove();
          };
          scripts.push({node,source:html.slice(close+1,end)});
        }
        i=end+9;continue;
      }
      at.append(node);if(!VOID.has(tag))at=node;i=close+1;continue;}
    const next=html.indexOf('<',i);at.append(new Text(decode(html.slice(i,next))));i=next;
  }
  if(!scripts.length)throw Error('missing refused-turn activation script');
  return {body,scripts,map};
}
const settle=()=>new Promise(resolve=>setImmediate(resolve));

// Runs one case on one build. `door` is false for a release document.
export async function run(p,html,door){
  const document={head:{insertAdjacentHTML(){}},activeElement:null,createElement(tag){return new Element(tag,this)},createTextNode(data){return new Text(data)}};
  const {body,scripts,map}=read(html,document);document.body=body;
  document.readyState='loading';
  document.querySelector=s=>body.querySelector(s);document.querySelectorAll=s=>body.querySelectorAll(s);
  const fetches=[],tasks=[],errors=[],listeners=new Map(),location={pathname:'/',search:'',hash:'',origin:'https://page.example',get href(){return this.origin+this.pathname+this.search+this.hash;}};
  const go=url=>{const u=new URL(url,location.href);Object.assign(location,{pathname:u.pathname,search:u.search,hash:u.hash});};
  const navigators=new Set(), modules=new Map();
  let state;const navigation={currentEntry:{index:0,key:'initial',getState:()=>state},entries:()=>[],updateCurrentEntry:s=>state=s.state,
    addEventListener(name,fn){if(name==='navigate')navigators.add(fn);},
    removeEventListener(name,fn){if(name==='navigate')navigators.delete(fn);}};
  async function importModule(specifier){
    if(!modules.has(specifier))modules.set(specifier,(async()=>{
      const prefix=Object.keys(map?.imports??{}).find(key=>specifier.startsWith(key));
      const path=prefix&&map.imports[prefix]+specifier.slice(prefix.length);
      const source=p.chunks?.[path];
      if(!source||!map.integrity?.[path])throw Error(`unpublished module ${specifier}`);
      const module=new vm.SourceTextModule(source,{context,identifier:path,importModuleDynamically:importModule});
      await module.link(()=>{throw Error(`unexpected static import in ${path}`);});
      await module.evaluate();
      return module.namespace;
    })());
    return modules.get(specifier);
  }
  async function navigate(url){
    let interception;
    const event={destination:{url:new URL(url,location.href).href},canIntercept:true,downloadRequest:null,
      navigationType:'push',sourceElement:null,signal:new AbortController().signal,
      intercept(value){interception=value;}};
    for(const run of [...navigators])run(event);
    if(!interception)throw Error('navigation handoff did not intercept');
    const handlers=[];
    await interception.precommitHandler?.({addHandler:run=>handlers.push(run),redirect:next=>{url=next;}});
    go(url);
    for(const handler of [...handlers,interception.handler].filter(Boolean))await handler();
  }
  const context=vm.createContext({document,navigation,requestAnimationFrame(){},scrollTo(){},console,crypto,AbortController,DOMException,structuredClone,performance,
    location,URL,URLSearchParams,history:{state:null,length:1,pushState(state,_,url){this.state=state;this.length++;go(url);},replaceState(state,_,url){this.state=state;go(url);},back(){},forward(){},go(){}},
    addEventListener(name,f){listeners.set(name,f);},
    removeEventListener(name,f){if(listeners.get(name)===f)listeners.delete(name);},
    queueMicrotask(f){queueMicrotask(()=>{try{f();}catch(e){errors.push(String(e.message));}});},
    setTimeout(f){tasks.push(f);return tasks.length;},clearTimeout(id){tasks[id-1]=null;},
    fetch(url,options){return new Promise((resolve,reject)=>{const held={url,method:options?.method??'GET',body:options?.body??'',resolve,reject};fetches.push(held);
      options?.signal?.addEventListener('abort',()=>reject(new DOMException('aborted','AbortError')));});}});
  context.self=context;
  context.window=context;
  const rejected=e=>errors.push(String(e?.message??e));process.on('unhandledRejection',rejected);
  // The module boot catches activation failures and reports them to the console.
  if(map)context.console={...console,error:rejected};
  const failures=[];let at=0;const given=new Map();
  async function pump(){for(let n=0;n<8;n++){await settle();const due=tasks.splice(0);for(const f of due)if(f)try{f();}catch(e){errors.push(String(e.message));}}}
  try{
    const activationParent=scripts.at(-1).node.parentElement;
    for(const {node,source} of scripts){
      document.currentScript=node;
      try{new vm.Script(source,{importModuleDynamically:importModule}).runInContext(context);}catch(e){errors.push(String(e.message));}
      finally{document.currentScript=null;}
    }
    document.readyState='interactive';
    listeners.get('DOMContentLoaded')?.();
    await pump();
    const x=activationParent.exact??null;
    async function check(verdict,ticket){
      await pump();
      const expected=p.expected[at];
      const active=n=>{for(let p=n;p;p=p.parentElement)if(p.inert||p.getAttribute?.('inert')!==null)return false;return true;};
      const texts=Object.fromEntries(p.ids.map(id=>[id,body.querySelectorAll(`[data-testid="${id}"]`).find(active)?.textContent??null]));
      const server=fetches.map(f=>({method:f.method,url:f.url,body:f.body??''}));
      const want={texts:expected.texts,url:expected.url,server:p.expected.slice(0,at+1).flatMap(f=>f.released).map(w=>({method:w.method,url:w.url,body:w.body})),errors:[]};
      const actual={texts,url:context.location.pathname+context.location.search,server,errors:errors.splice(0)};
      if(door){
        const deliveries=x?x.deliveries.splice(0).map(({ticket,verdict})=>({ticket,verdict})):[];
        if(ticket!==undefined)verdict=deliveries.find(d=>d.ticket===ticket)?.verdict??null;
        Object.assign(want,{verdict:expected.verdict,released:expected.released,cancelled:expected.cancelled,deliveries:expected.deliveries});
        Object.assign(actual,{verdict,released:x?x.work.splice(0).map(({ticket,method,url,body,forced})=>({ticket,method,url,body:body??'',forced})):[],cancelled:x?x.cancelled.splice(0):[],deliveries});
      }
      try{compareFrame(actual,want,`${p.name} ${door?'development':'release'} frame ${at}`);}
      catch(error){if(!error.comparison)throw error;failures.push({name:p.name,build:door?'development':'release',frame:at,step:p.steps[at-1]??null,fields:error.fields,actual:error.actual,expected:error.expected});}
      at++;
    }
    await check('Accepted');
    for(const step of p.steps){
      let verdict='Accepted',ticket;
      if(step.action==='press'){
        try{body.querySelector(`[data-testid="${step.id}"]`).click();}catch(e){errors.push(String(e.message));}
        if(x&&'verdict' in x)verdict=x.verdict;
      }else if(step.action==='navigate'){
        try{await navigate(step.url);}catch(e){errors.push(String(e.message));}
      }else if(step.action==='reply'){
        given.set(step.ticket,step.reply);
        const held=fetches[step.ticket];ticket=step.ticket+1;
        if(!held)errors.push(`no request ${ticket} to complete`);
        else if(step.reply.kind)held.reject(new TypeError('Failed to fetch'));
        else held.resolve({status:step.reply.status,text:async()=>step.reply.body});
      }else if(step.action==='again'){
        ticket=step.ticket+1;
        if(door&&x)x.deliver(x.capabilities[step.ticket],given.get(step.ticket));
      }
      await check(verdict,ticket);
    }
  }finally{process.off('unhandledRejection',rejected);}
  return failures;
}

if(import.meta.main){
  const payloads=await Bun.stdin.json(),differences=[];let checkpoints=0;
  for(const p of payloads){
    differences.push(...await run(p,p.html,true),...await run(p,p.release,false));
    checkpoints+=2*p.expected.length;
  }
  console.log(JSON.stringify({cases:payloads.length,checkpoints,differences}));
}
