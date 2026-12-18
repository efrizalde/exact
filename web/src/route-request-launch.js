const held=new Map(),address=location.pathname+location.search;
const current=()=>globalThis.navigation?.currentEntry;
let launchEntry=current(),entry;
/*work{*/const work={prepared:0,starts:0,probes:0,promoted:0,retired:0,caught:0};/*}else{*//*}work*/
function start(index,source,args){
  /*work{*/work.prepared++;/*}else{*//*}work*/
  const request=formatters[source](args);
  return ()=>{
    try{
      const controller=new AbortController();
      const reply=fetchRequest(request,controller,false,location.origin+entry.url);
      /*work{*/work.starts++;/*}else{*//*}work*/held.set(index,{/*args{*/args,/*}else{*//*}args*/controller,reply});
    }catch{/*work{*/work.caught++;/*}else{*//*}work*/}
  };
}
function pageExit(event){if(!event.persisted)retire();}
function retire(){
  removeEventListener('pagehide',pageExit);
  /*work{*/work.retired+=held.size;/*}else{*//*}work*/for(const pending of held.values())pending.controller.abort();
  held.clear();launchEntry=entry=null;
}
(document.body.exactLaunchScript=document.currentScript).exactLaunch={routeRows,paramNames,routePathname,urlEncode,encode,formatters,fetchRequest,retire,requestArgs,
  attach(){if(current()?.key!==launchEntry?.key)retire();},
  routeURL:(url,ext)=>ext&&url===address&&entry||routeURL(url,ext),
  /*settle{*/onSettled(cb){if(held.size)Promise.allSettled([...held.values()].map(p=>p.reply)).then(()=>cb());},/*}else{*//*}settle*/
  /*work{*/work,/*}else{*//*}work*/take(index,request,forced,url){
    const pending=held.get(index);
    /*work{*/work.probes++;/*}else{*//*}work*/
    if(pending&&!forced&&url===entry.url&&current()?.key===launchEntry?.key/*args{*/&&JSON.stringify(request[requestArgs])===JSON.stringify(pending.args)/*}else{*//*}args*/){
      /*work{*/work.promoted++;/*}else{*//*}work*/held.delete(index);return pending;
    }
  }
};
addEventListener('pagehide',pageExit);
try{entry=routeURL(address,true);}catch{}
