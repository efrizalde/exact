import vm from 'node:vm';
let modalEffects=0;
class Node {
  constructor(tag){this.tagName=tag.toUpperCase();this.childNodes=[];this.attrs={};this.dataset={};this.parentElement=null;}
  get id(){return this.attrs.id??'';}
  get isConnected(){return roots.includes(this)||this.parentElement?.isConnected===true;}
  querySelectorAll(){return this.children.flatMap(n=>[...(n.id?[n]:[]),...n.querySelectorAll()]);}
  matches(selector){if(selector!==':modal')throw Error('unsupported selector '+selector);return this.open===true;}
  showModal(){this.open=true;modalEffects++;}
  close(){this.open=false;}
  get children(){return this.childNodes.filter(n=>n instanceof Node);}
  get firstElementChild(){return this.children[0]??null;}
  get nextElementSibling(){const a=this.parentElement.children;return a[a.indexOf(this)+1]??null;}
  get textContent(){return this.childNodes.map(n=>typeof n==='string'?n:n.textContent).join('');}
  set textContent(v){for(const n of this.children)n.parentElement=null;this.childNodes=[String(v)];}
  setAttribute(k,v){this.attrs[k]=String(v);if(k.startsWith('data-'))this.dataset[k.slice(5)]=String(v);}
  hasAttribute(k){return Object.hasOwn(this.attrs,k);}
  getAttribute(k){return this.attrs[k]??null;}
  insertBefore(n,cursor){n.remove();n.parentElement=this;const i=cursor?this.childNodes.indexOf(cursor):-1;if(i<0)this.childNodes.push(n);else this.childNodes.splice(i,0,n);}
  remove(){if(this.parentElement){const a=this.parentElement.childNodes;a.splice(a.indexOf(this),1);this.parentElement=null;}}
  contains(n){return n===this||this.children.some(c=>c.contains(n));}
  addEventListener(){}
  find(id){return this.dataset.testid===id?this:this.children.map(c=>c.find(id)).find(Boolean);}
}
const {html,steps,ids,copies=1,inspect=false,inspectCommands=false}=JSON.parse(await Bun.stdin.text());
const roots=Array.from({length:copies},()=>new Node('body')),requests=[],pending=[],cancelled=[];
const document={currentScript:null,createElement:tag=>new Node(tag),addEventListener(){}};
const context=vm.createContext({document,crypto,URL,location:new URL('https://app.example'),
  BroadcastChannel:class{postMessage(){}},navigator:{locks:{request:async(name,options,run)=>run()}},
  AbortController,console,performance,structuredClone,queueMicrotask,setTimeout,clearTimeout,addEventListener(){},
  fetch:(url,options)=>{
    if(new URL(url,'https://app.example').origin!=='https://app.example'&&new Headers(options.headers).has('Exact-Login'))
      throw Error('cross-origin Exact-Login');
    const index=requests.length;requests.push(url);options.signal.addEventListener('abort',()=>cancelled.push(index));return new Promise(resolve=>pending[index]=resolve);}});
for(const root of roots){document.currentScript={parentNode:root,parentElement:root,replaceWith(){},remove(){}};for(const [,script]of html.matchAll(/<script>([\s\S]*?)<\/script>/g))vm.runInContext(script,context);}
const settle=async()=>{for(let i=0;i<4;i++)await new Promise(done=>setTimeout(done,0));};
const capture=()=>{const frames=roots.map(root=>Object.fromEntries(ids.map(id=>[id,root.find(id)?.textContent??'missing'])));return copies===1?frames[0]:frames;};
await settle();const frames=[capture()],effects=[modalEffects];
for(const step of steps){if(step.press){const node=roots[step.copy??0].find(step.press);if(!node?.onclick)throw Error('missing handler '+step.press);node.onclick({stopPropagation(){},target:node});}
  else{if(!pending[step.reply])throw Error('missing request '+step.reply);pending[step.reply]({status:step.status??200,headers:new Headers(step.headers),text:async()=>JSON.stringify(step.body)});pending[step.reply]=null;}
  await settle();frames.push(capture());effects.push(modalEffects);}
const objects=v=>{const set=new Set();function visit(v){if(v&&typeof v==='object'){set.add(v);Object.values(v).forEach(visit)}}visit(v);return set};
const aliased=()=>{const a=objects(context.states[0]),b=objects(context.states[1]);return [...a].some(v=>b.has(v))};
console.log(JSON.stringify({frames,requests,cancellations:cancelled.length,...(inspect?{aliased:aliased()}: {}),...(inspectCommands?{effects}: {})}));
