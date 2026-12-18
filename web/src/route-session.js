/*tabs{*/function routeShape(value){return Object.defineProperties(value,{stack:{get(){return routeTab(this.tabs,this.tab)?.[1]||[];},set(v){routeTab(this.tabs,this.tab)[1]=v;},enumerable:true},0:{get(){return this.tab;}},1:{get(){return this.tabs;}},2:{get(){return this.next;}}});}
const routeTabIndex=Object.create(null);for(let i=0,n=0;i<routeRows.length;i++)if(!routeRows[i].notfound&&routeRows[i].parent===null)routeTabIndex[routeRows[i].name]=n++;
const routeTab=(t,k)=>{const i=routeTabIndex[k];return i!==undefined&&t[i]?.[0]===k?t[i]:t.find(x=>x[0]===k);};
/*}else{*/const routeRoot=/*fallback.root*/;/*}tabs*/
/*shell-travel{*/const routeSources=new WeakMap();
r.addEventListener('beforetoggle',({target,source,newState})=>{
  if(newState==='open'&&target.popover&&source&&r.contains(source))routeSources.set(target,source);
  else {
    /* Native focus return covers the outer popover. Follow its nested trigger too. */
    const opener=routeSources.get(target);
    routeSources.delete(target);
    if(newState==='closed'&&target.contains(document.activeElement)&&opener?.closest(':popover-open'))
      requestAnimationFrame(()=>{
        if(opener.isConnected&&opener.closest(':popover-open')&&!target.matches(':popover-open')&&
          (document.activeElement===document.body||target.contains(document.activeElement)))opener.focus({preventScroll:true});
      });
  }
},true);
function routeOpener(node,event){
  if(event?.navigationType==='traverse'&&event.destination.index>historyEntry().index)return null;
  const seen=new Set();
  for(let source;source=routeSources.get(node?.closest('[popover]'));){
    if(!source.isConnected||seen.has(source))break;
    seen.add(source);node=source;
  }
  return node;
}
const routeOpened=new WeakSet();/*}else{*//*}shell-travel*/const routeTop=()=>nav.stack.at(-1);/*split-push{*/let routeSplitPush=false;/*}else{*//*}split-push*//*id-queries{*/const routeQ=(u,k)=>{const q=u.indexOf('?');if(q<0)return null;for(const p of u.slice(q+1).split('&')){const i=p.indexOf('=');if(i>=0&&urlDecode(p.slice(0,i))===k)return urlDecode(p.slice(i+1));}return null;};/*}else{*//*}id-queries*/
function routeMove(op,live,raw,d,arrival){
  /*split-push{*/routeSplitPush=false;/*}else{*//*}split-push*//*continuation{*//*}else{*//*route-scroll{*/d||(fresh=0);/*}else{*//*}route-scroll*//*}continuation*/routeCapture();
  const out=/*tabs{*/routeShape({tabs:live.tabs.map(t=>[...t]),tab:live.tab,next:live.next})/*}else{*/{...live}/*}tabs*/;
  /*saved-router{*/out.next=Math.max(live.next,nav.next);/*}else{*//*}saved-router*/
  const mint=(row,url/*visit-params{*/,params/*}else{*//*}visit-params*//*tabs{*/,tab=out.tab/*}else{*//*}tabs*/,frag=''/*redo{*/,id=out.next++/*}else{*//*}redo*/)=>[/*redo{*/id/*}else{*/out.next++/*}redo*/,row.name,url,/*tabs{*/tab/*}else{*/routeRoot.name/*}tabs*/,/*path-params{*/paramNames.map(n=>params?.[n]||'')/*}else{*/[]/*}path-params*/,frag];
  /*redo{*/if(arrival){
    /*other-tabs{*/const tab=routeTab(out.tabs,arrival.tab);if(tab)out.tab=tab[0];/*}else{*//*}other-tabs*/
    const saved=arrival.stack,stack=out.stack,top=saved.at(-1),id=top?.[0],index=stack.findLastIndex(e=>e[0]===id);
    if(index>=0&&stack[index][2]===raw){out.stack=stack.slice(0,index+1);return out;}
    if(id!=null&&index<0&&saved.length===stack.length+1&&current().scope===routeScope&&top[2]===raw
      &&stack.every((e,i)=>{const v=saved[i];return v?.[0]===e[0]&&v?.[2]===e[2];})
      /*other-tabs{*/&&!out.tabs.some(([,rows])=>rows.some(visit=>visit[0]===id))/*}else{*//*}other-tabs*/)
      {d??=routeURL(raw);out.stack=[...stack,mint(d.row,d.url/*visit-params{*/,d.params/*}else{*//*}visit-params*//*tabs{*/,out.tab/*}else{*//*}tabs*/,d.fragment||'',id)];out.next=Math.max(out.next,id+1);/*owner-kept{*/keptLoad(id);/*}else{*//*}owner-kept*/return out;}
    /*split-push{*/if(id!=null&&index<0&&saved.length===stack.length&&stack.length>1&&current().scope===routeScope&&top[2]===raw
      &&stack.slice(0,-1).every((e,i)=>{const v=saved[i];return v?.[0]===e[0]&&v?.[2]===e[2];})
      /*other-tabs{*/&&!out.tabs.some(([,rows])=>rows.some(visit=>visit[0]===id))/*}else{*//*}other-tabs*/)
      {d??=routeURL(raw);out.stack=[...stack.slice(0,-1),mint(d.row,d.url/*visit-params{*/,d.params/*}else{*//*}visit-params*//*tabs{*/,out.tab/*}else{*//*}tabs*/,d.fragment||'',id)];out.next=Math.max(out.next,id+1);/*owner-kept{*/keptLoad(id);/*}else{*//*}owner-kept*/return out;}/*}else{*//*}split-push*/
  }
  /*}else{*/if(arrival){
    const id=arrival.stack.at(-1)?.[0],index=out.stack.findLastIndex(e=>e[0]===id&&e[2]===raw);
    if(index>=0){out.stack=out.stack.slice(0,index+1);return out;}
    /*split-push{*/const saved=arrival.stack,stack=out.stack;if(id!=null&&saved.length===stack.length&&stack.length>1&&saved.at(-1)?.[2]===raw&&stack.slice(0,-1).every((e,i)=>saved[i]?.[0]===e[0]&&saved[i]?.[2]===e[2])){d??=routeURL(raw);out.stack=[...stack.slice(0,-1),mint(d.row,d.url/*visit-params{*/,d.params/*}else{*//*}visit-params*//*tabs{*/,out.tab/*}else{*//*}tabs*/,d.fragment||'')];return out;}/*}else{*//*}split-push*/
  }/*}redo*/
  /*tabs{*/
  /*select{*/if(op==='select'){const tab=routeTab(out.tabs,raw);if(!tab)throw Error('select needs a declared tab');if(out.tab===raw)tab[1]=tab[1].slice(0,1);out.tab=raw;/*guards{*/if(typeof edits!=='undefined'&&edits.length)return out;const curTop=tab[1].at(-1);if(curTop&&typeof routeAdmit==='function'){const cd=routeURL(curTop[2]+(curTop[5]?'#'+curTop[5]:''),true),adm=routeAdmit(cd);if(adm.redirected)return routeMove('open',out,adm.url+(adm.fragment?'#'+adm.fragment:''),adm);}/*}else{*//*}guards*/return out;}/*}else{*//*}select*/
  /*}else{*//*}tabs*//*back{*/if(op==='back'){out.stack=out.stack.slice(0,Math.max(1,out.stack.length-1));return out;}/*}else{*//*}back*/
  /*modal{*/if(op==='dismiss'){let cut=Math.max(1,out.stack.length-1);for(let i=out.stack.length-1;i>0;i--){const pr=routeRows.find(r=>r.name===out.stack[i][1])?.presentation;if(pr==='sheet'||pr==='fullscreen'||(pr==='modalOnCompact'&&(typeof routeSplitWidth==='function'?routeSplitWidth():(typeof r!=='undefined'&&r.clientWidth>0?r.clientWidth:(typeof matchMedia==='function'&&matchMedia('(max-width:599px)').matches?0:1024)))<600)){cut=i;break;}}out.stack=out.stack.slice(0,cut);return out;}/*}else{*//*}modal*/d??=routeURL(raw);/*guards{*/if(typeof routeAdmit==='function'){const adm=routeAdmit(d);if(adm.redirected){d=adm;if(op==='push')op='open';}}/*}else{*//*}guards*/
  /*tabs{*//*reset{*/if(op==='reset'){out.tabs=[];/*auth-fence{*/routeFenceBump(d.url);/*}else{*//*}auth-fence*/}/*}else{*//*}reset*//*}else{*//*reset{*/if(op==='reset'){out.stack=[];/*auth-fence{*/routeFenceBump(d.url);/*}else{*//*}auth-fence*/}/*}else{*//*}reset*//*}tabs*/
  /*tabs{*/if(!out.tabs.length)for(const row of routeRows.filter(r=>!r.notfound&&r.parent===null)){/*visit-params{*/const selected=d.row===row;/*}else{*/const url=d.row===row?d.url:routePathname(row);/*}visit-params*/out.tabs.push([row.name,[mint(row,/*visit-params{*/selected?d.url:routePathname(row),selected?d.params:null/*}else{*/url/*}visit-params*/,row.name,d.row===row?d.fragment||'':'')]]);}/*}else{*//*}tabs*/
  /*other-tabs{*/let/*}else{*/const/*}other-tabs*/ stack=out.stack,found=op==='go'?stack.findLastIndex(e=>e[2]===d.url):-1;
  /*other-tabs{*/if(op==='go'&&found<0){const tab=out.tabs.find(t=>t[1].at(-1)?.[2]===d.url);if(tab){out.tab=tab[0];if(!d.fragment)return out;stack=tab[1];found=stack.length-1;}}/*}else{*//*}other-tabs*/
  if(op==='open'/*empty-stack{*/||!stack.length/*}else{*//*}empty-stack*//*reset{*/||op==='reset'/*}else{*//*}reset*/){
    const chain=/*tab-contexts{*/d.ctx?[d,d.ctx]:/*}else{*//*}tab-contexts*/[d];
    /*tab-contexts{*/if(!d.ctx)/*}else{*//*}tab-contexts*/for(let row=/*fallback{*/d.row.notfound?/*}else{*//*}fallback*/
      /*tabs{*//*fallback{*//*fallback.root*/:/*}else{*//*}fallback*/
      /*}else{*//*fallback{*/routeRoot:/*}else{*//*}fallback*//*}tabs*/routeRows[d.row.parent];row;row=routeRows[row.parent])
      /*ancestor{*/{const anc=routeAncestor(row,d.params);if(anc)chain.push(anc);}/*}else{*/chain.push({row,/*visit-params{*/params:Object.create(null),/*}else{*//*}visit-params*/url:routePathname(row)});/*}ancestor*/
    /*tabs{*/chain.reverse();if(op==='open'/*reset{*/||op==='reset'/*}else{*//*}reset*/)out.tab=chain[0].row.name;const previous=out.stack;/*}else{*//*}tabs*/
    out.stack=chain/*tabs{*//*}else{*/.reverse()/*}tabs*/.map(({row,/*visit-params{*/params,/*}else{*//*}visit-params*/url,fragment},i)=>
      /*tabs{*/previous/*}else{*/stack/*}tabs*/[i]?.[2]===url?/*tabs{*/previous/*}else{*/stack/*}tabs*/[i]:mint(row,url/*visit-params{*/,params/*}else{*//*}visit-params*//*tabs{*/,out.tab/*}else{*//*}tabs*/,fragment||''));
    /*shell-travel{*/if(op==='open')routeOpened.add(out.stack);/*}else{*//*}shell-travel*//*split-push{*/if(op==='open'&&out.stack.length>1&&out.stack.length===/*tabs{*/previous/*}else{*/stack/*}tabs*/.length&&/*tabs{*/previous/*}else{*/stack/*}tabs*/.at(-1)?.[0]!==out.stack.at(-1)?.[0])routeSplitPush=true;/*}else{*//*}split-push*/
  }
  /*replace{*/else if(op==='replace'){
    const last=stack.length-1,old=stack[last];
    if(last===0&&old[1]!==d.row.name)throw Error('replace cannot change the root route');
    const np=/*path-params{*/paramNames.map(n=>d.params[n]||'')/*}else{*/[]/*}path-params*/;
    const same=old[1]===d.row.name&&np.every((v,i)=>v===old[4][i])/*id-queries{*/&&(!d.row.idQ||d.row.idQ.every(([k,def])=>(routeQ(old[2],k)??def)===(routeQ(d.url,k)??def)))/*}else{*//*}id-queries*/;
    out.stack=stack.slice();out.stack[last]=[same?old[0]:out.next++,d.row.name,d.url,old[3],np,d.fragment||''];
  }/*}else{*//*}replace*/
  else if(found>=0){out.stack=stack.slice(0,found+1);const f=d.fragment||'';if((found===stack.length-1||f)&&out.stack[found][5]!==f)out.stack[found]=[...out.stack[found].slice(0,5),f];}
  else if(stack.at(-1)[2]!==d.url)/*owner-kept{*/{
    const visit=mint(d.row,d.url/*visit-params{*/,d.params/*}else{*//*}visit-params*//*tabs{*/,out.tab/*}else{*//*}tabs*/,d.fragment||''),saved=arrival?.stack.at(-1);
    if(saved?.[2]===raw&&current().scope===routeScope)keptLoad(visit[0],saved[0]);
    out.stack=[...stack,visit];
  }/*}else{*/out.stack=[...stack,mint(d.row,d.url/*visit-params{*/,d.params/*}else{*//*}visit-params*//*tabs{*/,out.tab/*}else{*//*}tabs*/,d.fragment||'')];/*}owner-kept*/
  /*stack-hash{*/if(op==='open'||op==='push'){
    const leaf=out.stack.at(-1),fragment=d.fragment||'';
    if(leaf[5]!==fragment){
      if(out.stack===stack)out.stack=stack.slice();
      out.stack[out.stack.length-1]=[...leaf.slice(0,5),fragment];
    }
  }/*}else{*//*}stack-hash*/
  return out;}
/*ancestor{*//*route.ancestor*//*}else{*//*}ancestor*/
/*development{*/let routeEntry;/*}else{*//*}development*/
/*tabs{*/let nav=routeShape({tabs:[],tab:'',next:0});/*}else{*/let nav={stack:[],next:0};/*}tabs*/
let published,traversing,publishing=0/*native-pop{*/,entry,pending;const requests=new Map()/*}else{*//*}native-pop*/;
let record,writing/*route-scroll{*/,foreign/*}else{*//*}route-scroll*//*continuation{*//*}else{*//*route-scroll{*/,fresh={}/*}else{*//*}route-scroll*//*}continuation*/;
const navigation=/*embed{*/routeNavApi/*}else{*/globalThis.navigation||{currentEntry:{key:'0',index:0,getState:()=>history.state},entries(){return[this.currentEntry]},updateCurrentEntry(o){history.replaceState(o.state,'')},addEventListener(t,f){t=='currententrychange'&&addEventListener('popstate',()=>f({navigationType:'traverse'}))},removeEventListener(){},traverseTo(){}}/*}embed*/;const historyEntry=()=>navigation.currentEntry,current=()=>record??=readRecord();
function readRecord(){
  const state=/*continuation{*/!published&&regionState.depart?regionState.depart.record:historyEntry().getState()/*}else{*/historyEntry().getState()/*}continuation*/;
  if(!state)return /*continuation{*/{}/*}else{*//*route-scroll{*/state===void 0&&fresh||{}/*}else{*/{}/*}route-scroll*//*}continuation*/;
  if(typeof state.scope==='string'&&state.scope.startsWith(scopeKey))return state;
  /*route-scroll{*/if(!published&&!location.hash)foreign=true;/*}else{*//*}route-scroll*/
  const {scope,router,visitState,focus,focusVisit,focusFrame,scroll,kept,...host}=state;
  return host;
}
/*auth-fence{*/const routeAfKey='exact:af:/*app.key*/',routeTabNonce=Math.random().toString(36).slice(2);
const routeAfNum=s=>{const n=Number(s);return Number.isSafeInteger(n)&&n>=0?n:-1;};
function routeAfRead(){let raw=null;try{raw=localStorage.getItem(routeAfKey);}catch{}if(!raw)try{raw=sessionStorage.getItem(routeAfKey);}catch{}if(!raw)return null;try{const p=JSON.parse(raw);if(p&&routeAfNum(p.g)>=0)return p;}catch{}const n=routeAfNum(raw);return n>=0?{g:String(n),n:'',u:'/'}:null;}
let routeAuthGen=routeAfRead()?.g||'0',routeFenceBusy=false;
function routeAfOpenBc(){try{const c=new BroadcastChannel(routeAfKey);c.unref?.();c.onmessage=e=>{const d=e.data;if(d&&d.n!==routeTabNonce)routeFenceSync(d.g,d.u,false);};return c;}catch{return null;}}
let routeAfBc=routeAfOpenBc();
function routeFenceBump(url){const cur=Math.max(0,routeAfNum(routeAuthGen));routeAuthGen=String(Math.max(cur+1,Date.now()));if(typeof routeSettled!=='undefined')routeSettled.clear();const payload={g:routeAuthGen,n:routeTabNonce,u:url||'/'};const raw=JSON.stringify(payload);try{localStorage.setItem(routeAfKey,raw);}catch{try{sessionStorage.setItem(routeAfKey,raw);}catch{}}try{routeAfBc?.postMessage(payload);}catch{}}
function routeFenceSync(gen,url,cleared){const cur=Math.max(0,routeAfNum(routeAuthGen)),ng=cleared?Math.max(cur+1,Date.now()):routeAfNum(gen);if(ng<0||(!cleared&&ng<=cur))return;routeAuthGen=String(ng);if(typeof routeSettled!=='undefined')routeSettled.clear();if(!published||routeFenceBusy)return;let safeUrl='/';if(typeof url==='string'&&url){try{safeUrl=routeURL(url,true).url;}catch{safeUrl='/';}}const top=routeTop();if(typeof routeAdmit==='function'&&top&&!cleared){try{const curD=routeURL(top[2],true),adm=routeAdmit(curD);if(!adm.redirected&&!adm.held&&(!nav.tabs||nav.tabs.every(t=>t[1].every(e=>{const a=routeAdmit(routeURL(e[2],true));return !a.redirected&&!a.held;}))))return;}catch{}}routeFenceBusy=true;try{turn(()=>{nav=routeMove('open',typeof routeShape==='function'?routeShape({tabs:[],tab:'',next:nav.next}):{stack:[],next:nav.next},safeUrl);});}catch{}finally{routeFenceBusy=false;}}
function routeFencePoll(){const rec=routeAfRead();if(!rec&&routeAuthGen!=='0'){routeFenceSync(null,'/',true);return;}if(rec&&rec.n!==routeTabNonce&&routeAfNum(rec.g)>routeAfNum(routeAuthGen))routeFenceSync(rec.g,rec.u,false);}
if(typeof addEventListener==='function'){addEventListener('pagehide',()=>{try{routeAfBc?.close();}catch{}routeAfBc=null;});addEventListener('pageshow',e=>{if(e.persisted){if(!routeAfBc)routeAfBc=routeAfOpenBc();routeFencePoll();}});addEventListener('storage',e=>{if(e.key===null){routeFenceSync(null,'/',true);return;}if(e.key===routeAfKey){if(e.newValue===null)routeFenceSync(null,'/',true);else try{const d=JSON.parse(e.newValue);if(d&&d.n!==routeTabNonce)routeFenceSync(d.g,d.u,false);}catch{routeFenceSync(null,'/',true);}}});if(typeof document!=='undefined')document.addEventListener?.('visibilitychange',()=>{if(!document.hidden)routeFencePoll();});}/*}else{*//*}auth-fence*/
function writeRecord(fields){
  const old=published?record=readRecord():current(),state={/*startup{*/scope:routeScope,router:published,/*}else{*//*cold-continuation{*/scope:routeScope,/*}else{*//*}cold-continuation*//*}startup*/...old,...fields/*auth-fence{*/,authGen:routeAuthGen/*}else{*//*}auth-fence*/};
  /*owner-kept{*//*startup{*/state.kept??=keptCopy();/*}else{*//*}startup*//*}else{*//*}owner-kept*/
  /*owner-kept{*//*}else{*/delete state.kept;/*}owner-kept*/delete state.visitState;
  /*owner-kept{*//*}else{*//*focus-only{*/if(fields.focus&&old.router&&old.scope===routeScope&&!('kept' in old||'visitState' in old)&&old.focusVisit===fields.focusVisit&&old.focusFrame===fields.focusFrame
    &&Array.isArray(old.focus)&&fields.focus.length===old.focus.length&&fields.focus.every((key,i)=>key===old.focus[i]))return;/*}else{*//*}focus-only*//*}owner-kept*/
  writing=true;
  try{navigation.updateCurrentEntry({state});if(record===old)record=state;}finally{writing=false;}
}
/*startup{*/let routeScope;const routeAddress=/*embed{*/routeEmbedAddress/*}else{*/()=>location.pathname+location.search/*}embed*/;/*}else{*/const start=current(),routeScope=start.scope||scopeKey+crypto.randomUUID(),routeAddress=/*embed{*/routeEmbedAddress/*}else{*/()=>location.pathname+location.search/*}embed*/;/*}startup*/
/*stack-hash{*/function routeReadHash(){
  const entry=routeTop();
  if(entry[5]!==location.hash.slice(1))nav=routeMove('go',nav,entry[2]+location.hash);
}
/*}else{*//*}stack-hash*/function stamp(url,push){
  /*continuation{*/const arrival=traversing===true&&url?current():null;/*}else{*//*}continuation*/
  if(url){/*embed{*/routeEmbedStamp(url,push);/*}else{*/history[push?'pushState':'replaceState'](null,'',/*stack-hash{*/url+(routeTop()[5]?'#'+routeTop()[5]:'')/*}else{*//*startup{*//*continuation{*/url+(!published||traversing===true?location.hash:'')/*}else{*/published?url:url+location.hash/*}continuation*//*}else{*//*continuation{*/url+(traversing===true?location.hash:'')/*}else{*/published?url:url+location.hash/*}continuation*//*}startup*//*}stack-hash*/);/*}embed*/record=null;}
  else if(routeTop()[2]!==routeAddress())return;
  /*stamp-skip{*/if(!url&&published&&record?.router===nav/*owner-kept{*/&&!keptVersion/*}else{*//*}owner-kept*/)return;
  /*}else{*//*}stamp-skip*//*owner-kept{*/const router=nav,version=keptVersion,kept=keptCopy();/*}else{*//*}owner-kept*/
  writeRecord({/*continuation{*/...arrival,/*}else{*//*}continuation*/scope:routeScope,router:nav/*owner-kept{*/,kept/*}else{*//*}owner-kept*/});
  /*owner-kept{*/if(keptVersion===version){
    keptVersion=0;
    if(nav===router)for(const id in keptRows){
      /*kept-prune{*/$work.keptExamined=($work.keptExamined||0)+1;/*}else{*//*}kept-prune*/
      if(!(id in kept))delete keptRows[id];
    }
  }/*}else{*//*}owner-kept*/
  /*development{*/routeRetire(nav);
  /*}else{*//*}development*/}
/*startup{*/function routeOpen(){const start=current();routeScope=start.scope||scopeKey+crypto.randomUUID();/*}else{*//*}startup*/try{
  /*continuation{*/const captured=start===regionState.depart?.record;
  if(captured)start.router={...start.router};
  /*}else{*//*}continuation*/const d=routeURL(/*continuation{*/regionState.entry||location.pathname+location.search/*}else{*/routeAddress()/*}continuation*/,true),router=start.router;
  /*development{*/routeEntry={status:d.row.notfound?404:200,url:d.url};/*}else{*//*}development*/
  const I=Number.isSafeInteger,Q=new Set();
  if(/*continuation{*/(captured?router.stack.at(-1)[2]===d.url:/*}else{*//*}continuation*//*route.valid*//*continuation{*/)/*}else{*//*}continuation*//*auth-fence{*/&&typeof start.authGen==='string'&&start.authGen===routeAuthGen/*}else{*//*}auth-fence*/)nav=/*tabs{*/routeShape(router)/*}else{*/router/*}tabs*/;
  /*redo{*/if(start.scope){
    const at=historyEntry().index;
    for(const entry of navigation.entries()){
      const state=entry.index===at?start:entry.getState();
      /*fixed-root{*/const next=state?.router?.next;if(state?.scope===routeScope&&next>nav.next)nav.next=next;
      /*}else{*/if(state?.scope===routeScope&&state.router?.next>nav.next){nav.next=state.router.next;}/*}fixed-root*/
    }
  }
  /*}else{*//*}redo*/if(!nav.stack.length)nav=routeMove('open',nav,d.url,d);/*stack-hash{*/routeReadHash();/*}else{*//*}stack-hash*/
}catch(refusal){
  /*development{*/r.routeCheck={entry:{status:refusal.reason==='UnknownRoute'?404:400,refusal}};/*}else{*//*}development*/
  /*continuation{*/throw refusal;/*}else{*/r.textContent=JSON.stringify(refusal);return/*startup{*/ true/*}else{*//*}startup*/;/*}continuation*/
}
/*development{*//*startup{*/r.routeCheck.entry=routeEntry;/*}else{*//*}startup*//*}else{*//*}development*/
/*owner-kept{*//*startup{*/keptOpen(start);/*}else{*//*}startup*//*}else{*//*}owner-kept*/
/*startup{*/}/*}else{*//*}startup*/
function routeFocus(){/*embed{*/const a=doc.activeElement;if(a&&r.contains(a))a.blur();/*}else{*/document.activeElement?.blur();/*}embed*/}
/*route.path*/
function routeNode(path/*frame-record{*/,visit,frame/*}else{*//*}frame-record*//*split-scroll-reader{*/,skipHidden/*}else{*//*}split-scroll-reader*//*scroll-index{*/,index/*}else{*//*}scroll-index*/){let node=r;for(let key of path||[]){/*visit-frame{*/if(frame!==null&&visit!==undefined&&visit!==routeTop()[0]){const match=/^(n\d+)(\[.*\])$/.exec(key);if(match){const pairs=JSON.parse(match[2]),pair=pairs.find(p=>p[0]===frame&&p[1]===visit+':0');if(pair)pair[1]=routeTop()[0]+':0';key=match[1]+JSON.stringify(pairs);}}/*}else{*//*}visit-frame*//*scroll-index{*/if(node&&index){const keys=index.get(node)||new Map(Array.from(node.children,n=>[n.dataset.k,n]).reverse());index.set(node,keys);node=keys.get(key);}else /*}else{*//*}scroll-index*/{/*wide-lookup{*/const parent=node;let steps=0;
node=parent?.firstElementChild;
while(node&&node.dataset.k!==key){
  if(++steps===8&&typeof key==='string'){
    const found=parent.querySelector(':scope>[data-k="'+CSS.escape(key)+'"]');
    if(found?.dataset.k===key){node=found;break;}
  }
  node=node.nextElementSibling;
}
/*}else{*/node=node?.firstElementChild;while(node&&node.dataset.k!==key)node=node.nextElementSibling;/*}wide-lookup*/}/*split-scroll-reader{*/if(skipHidden&&node&&(node===skipHidden||(!routeSplitShown||node!==routeSplitPane/*split-decl{*/&&!routeSplitPanes.includes(node)/*}else{*//*}split-decl*/)&&node.dataset.routeTop==='false'))return false;/*}else{*//*}split-scroll-reader*/}return path?.length?node:null;}
/*visit-frame{*/function routeOwner(node){for(;node&&node!==r;node=node.parentElement){const frame=node.getAttribute('data-route-frame');if(frame)return JSON.parse(frame).at(-1)?.[0]??null;}return null;}/*}else{*//*frame-record{*/const routeOwner=()=>null;/*}else{*//*}frame-record*//*}visit-frame*/
const /*route-scroll{*/routeShown=node=>node&&!node.closest('[inert],[hidden]')/*}else{*/routeVisible=node=>node&&!node.disabled&&!node.closest('[inert],[hidden],[aria-hidden=true]')/*}route-scroll*/&&node.getClientRects().length&&getComputedStyle(node).visibility==='visible'/*route-scroll{*/,routeVisible=node=>routeShown(node)&&!node.disabled&&!node.closest('[aria-hidden=true]')/*}else{*//*}route-scroll*/;
