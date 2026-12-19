const stack=regionState.stack,leaf=stack.at(-1),tab=stack[0][1];
/*tabs{*/const tabs=regionRoots.map(([name,url],id)=>[name,[[id,name,url,name,leaf[4].map(()=>''),'']]]);
const routeTab=(tabs,name)=>tabs.find(t=>t?.[0]===name);
const selected=routeTab(tabs,tab),root=selected[1][0];
let next=tabs.length;
for(const visit of stack){
  visit[0]=visit===stack[0]&&(visit===leaf||visit[2]===root[2])?root[0]:next++;
  visit[3]=tab;
}
selected[1]=stack;
const initial={tab,tabs,stack,next};
/*}else{*/for(const [id,visit] of stack.entries()){visit[0]=id;visit[3]=tab;}
const initial={stack,next:stack.length};/*}tabs*/
function priorRouter(router){
  const I=Number.isSafeInteger,Q=new Set(),d={url:leaf[2]};
  if(/*route.valid*/){
    return /*tabs{*/{...router,stack:routeTab(router.tabs,router.tab)[1]}/*}else{*/router/*}tabs*/;
  }
}
function regionFragment(event){
  if(!event.hashChange)return false;
  const depart=regionState.depart;
  if(depart?.pending===navigation.currentEntry){
    navigation.addEventListener('navigatesuccess',()=>{
      if(event.signal.aborted||regionState.depart!==depart)return;
      regionState.depart=null;
      regionState.native=true;
      try{
        history.replaceState(history.state,'',regionState.entry+new URL(event.destination.url).hash);
        if(depart.state!==undefined)navigation.updateCurrentEntry({state:depart.state});
      }finally{regionState.native=false;}
    },{once:true,signal:event.signal});
  }
  return true;
}
function regionCapture(event){
  const entry=navigation.currentEntry,state=entry.getState();
  regionState.entry=location.pathname+location.search;
  const depart=regionState.depart={key:entry.key,state};
  const {scope,router,visitState,focus,focusVisit,focusFrame,scroll,kept,...host}=state||{};
  const compatible=typeof scope==='string'&&scope.startsWith(scopeKey);
  const record={...host,scope:compatible?scope:scopeKey+crypto.randomUUID()};
  const active=compatible&&priorRouter(router)||initial;
  const visit=active.stack.at(-1)[0];
  const path=routePath(document.activeElement),fields=path.length?{focus:path,focusVisit:visit,focusFrame:null}:{};
  /*scroll{*/fields.scroll={visit,window:[scrollX,scrollY],nodes:/*control.capture-nodes*/};/*}else{*//*}scroll*/
  /*private{*/depart.paths={...fields};
  const allowed=path=>!path.some(k=>privateKey.test(k));
  if(!allowed(path))Object.assign(fields,{focus:[],focusVisit:null,focusFrame:null});
  /*scroll{*/fields.scroll={...fields.scroll,nodes:fields.scroll.nodes.filter(([p])=>allowed(p))};/*}else{*//*}scroll*/
  /*}else{*//*}private*/
  const restore=()=>{
    if(navigation.currentEntry===entry&&regionState.depart===depart){
      regionState.depart=null;
      navigation.updateCurrentEntry({state:state??null});
    }
  };
  event.signal.addEventListener('abort',restore,{once:true});
  try{
    if(fields.focus||fields.scroll)navigation.updateCurrentEntry({state:Object.assign(record,fields)});
    record.router=active;
    navigation.updateCurrentEntry({state:record});
    depart.record=record;
    return true;
  }catch(error){
    if(!event.cancelable){restore();throw error;}
    event.preventDefault();
    restore();
    return false;
  }
}
