function pageResource(row){
  return Object.defineProperty(row,'value',{get(){return pageView(this,-1).value;}});
}
function pageReset(row){
  row.chunks=[];
  row.count=0;
  row.size=null;
  row.views=new Map();
  row.version={};
  row.previous=null;
}
function pages(options){
  const row=pageResource({...options,identity:null,demandMore:false,demandRetry:false,generation:0,active:null,
    pending:false,failed:false,failure:null,committed:0,current:false,cursor:null,hasMore:false,capped:false,
    pendingMore:false,failedMore:false,failureMore:null});
  pageReset(row);
  return row;
}
function pageRestore(row){
  row.chunks.length=row.count;
  for(const view of row.views.values())if(view.items!==row.chunks)view.items.length=view.length;
}
function pageView(row,field){
  const {chunks:chain,count,version,previous,views}=row;
  const old=views.get(field);
  if(old?.version===version)return old;
  const items=field===-1?chain:old?.items??[];
  let length=field===-1?count:old?.length??0;
  if(field!==-1){
    for(let n=old?.count??0;n<count;n++){
      const chunk=chain[n][field];
      if(length+chunk.length+2*count>pageSteps)throw Error('IterationLimit');
      for(const item of chunk)items[length++]=item;
    }
  }
  const view={chain,count,version,previous,items,length,at(i){
    if(i<0)i+=length;
    return i>=0&&i<length?items[i]:undefined;
  }};
  Object.defineProperty(view,'value',{get(){return this.aggregate??=items.slice(0,length);}});
  views.set(field,view);
  return view;
}
function pageDemand(index,demand){
  const row=resources[index];
  if(demand==='more')row.demandMore=true;
  else row.demandRetry=true;
}
function pageFinite(value){
  if(Array.isArray(value))return value.every(pageFinite);
  return typeof value!=='number'||Number.isFinite(value);
}
function pageArgument(value){
  if(!pageFinite(value))throw Error('source argument is not finite');
  return value;
}
// Argument evaluation belongs to the turn. A refused transport request
// has no capability to settle later, so record its failure here.
function pageRequest(source,args){
  pageArgument(args);
  try{return requestFor(source,args);}
  catch(error){return {refusal:error.message};}
}
// A scalar observing pages can change arguments without changing its HTTP
// request. Keep a matching flight unless the caller required a fresh answer.
function pageScalarGate(row,index,force,enabled=row.gate(),args=enabled?row.inputs():null){
  if(row.enabled===enabled&&(!enabled||!force&&equal(args,row.identity)))return false;
  const refresh=force||row.enabled===false;
  row.enabled=enabled;
  row.identity=enabled?args:null;
  row.pending=enabled;
  row.failed=false;
  row.failure=null;
  if(!enabled){row.active=null;return true;}
  const request=row.request(args);
  if(request.refusal){
    row.active=null;
    row.pending=false;
    row.failed=true;
    row.failure=['error',row.source+': '+request.refusal,''];
  }else if(refresh||!row.active||JSON.stringify(request)!==JSON.stringify(row.active.request)){
    row.active={resource:index,request,forced:refresh};
  }
  return true;
}
function pageGate(row,index,enabled=row.gate()){
  if(typeof enabled!=='boolean')throw Error('invalid pagination gate');
  const key=enabled?row.query():null;
  if(enabled&&!Array.isArray(key))throw Error('invalid pagination query key');
  const reopen=row.enabled===false,reset=row.generation===0||!cacheEqual(key,row.identity);
  const refresh=forced.delete(index),more=row.demandMore;
  const retry=row.demandRetry&&!reset&&(row.failed||row.failedMore);
  row.demandMore=row.demandRetry=false;
  row.enabled=enabled;
  if(reset){
    row.identity=key;
    row.active=null;
    pageReset(row);
    row.committed=0;
    row.cursor=row.failure=row.failureMore=null;
    row.current=row.pending=row.failed=row.pendingMore=row.failedMore=row.capped=row.hasMore=false;
  }
  const head=reset||refresh||retry&&row.failed;
  if(head)row.generation++;
  if(!enabled)return reset;
  if(!head&&(row.active||row.failed||!row.hasMore||!(row.failedMore?retry:more)))return false;
  const cursor=head?null:row.cursor;
  row.failed=row.failedMore=false;
  row.failure=row.failureMore=null;
  row.pending=head;
  row.pendingMore=!head;
  const request=row.request(cursor);
  row.active={resource:index,request,forced:retry||refresh||reopen,
    generation:head?row.generation:row.committed,page:head?0:row.count,cursor};
  if(request?.refusal)pageAnswer(row,row.active,{failure:['error',row.source+': '+request.refusal,'']});
  return true;
}
function pageAnswer(row,entry,answer){
  const tail=entry.page!==0;
  if(row.active!==entry||entry.generation!==(tail?row.committed:row.generation))return;
  if(tail&&(entry.page!==row.count||!equal(entry.cursor,row.cursor)))return;
  if(answer.value===pageOverflow)throw Error('ValueTooLarge');
  let failure=answer.failure;
  const size=failure?null:pageSize(answer.value,tail?row.size:null);
  const next=failure?null:row.next(answer.value,entry.cursor);
  if(!pageFinite(next))throw Error('non-finite pagination cursor');
  if(tail&&!failure&&equal(next,entry.cursor))failure=['pagination','non-advancing pagination cursor',''];
  row.active=null;
  row.pending=row.pendingMore=false;
  if(!failure){
    if(tail){
      row.previous=row.version;
      row.version={};
      row.views=new Map(row.views);
    }else{
      pageReset(row);
      row.current=true;
      row.committed=entry.generation;
    }
    row.size=size;
    row.chunks[row.count++]=answer.value;
    row.check?.(row);
    row.cursor=next;
    row.capped=next!==null&&row.count===row.pageLimit;
    row.hasMore=next!==null&&!row.capped;
    return;
  }
  if(tail){
    row.failedMore=true;
    row.failureMore=failure;
  }else{
    row.failed=true;
    row.failure=failure;
  }
}
// Reserve children before expansion. An omitted optional field still
// occupies one position, as does each occurrence of a shared module value.
const pageOverflow=Symbol();
function pageDecoder(decode){
  return function(value){
    const prefix=this?.active?.page?this.size:null;
    let nodes=prefix?.nodes??1,bytes=prefix?.bytes??0,overBytes=false;
    const charge=n=>{if((nodes+=n)>maxNodes)throw Error('ValueTooLarge');};
    const text=v=>{
      try{bytes=pageSize(v,{bytes,nodes:0}).bytes;return v;}
      catch(error){overBytes=true;throw error;}
    };
    try{charge(1);return decode(value,charge,text);}
    catch(error){
      // Decoding precedes the turn. Refuse an oversized aggregate
      // inside the turn, after the capability and cursor checks.
      if(overBytes||nodes>maxNodes)return pageOverflow;
      throw error;
    }
  };
}
// Module arrays can override iteration or grow as an index is read.
function pageList(input,decode,charge,maximum=Infinity,path){
  const length=input.length;
  if(!Number.isSafeInteger(length)||length<0)throw Error('ValueTooLarge');
  charge(length);
  if(length>maximum)throw Error(path+': list length '+length+' exceeds the declared maximum '+maximum);
  const items=new Array(length);
  for(let i=0;i<items.length;i++)items[i]=decode(input[i]);
  return items;
}
/*page-app{*/
function releasePageApp(entry){
  entry.started=true;
  const current=()=>!hidden&&resources[entry.resource].active===entry;
  const source=resources[entry.resource].source;
  const settle=answer=>{
    if(!current())return;
    const apply=()=>pageAnswer(resources[entry.resource],entry,answer);
    if(turn(apply)==='CommitRefused'&&current()){
      // The answer is spent even if the view also refuses the failure.
      pageAnswer(resources[entry.resource],entry,{failure:['error',$appMessage(turn.error),'']});
      turn(()=>{});
    }
  };
  return $appLoad(source,current).then(mod=>current()?mod[source](...entry.request.pageArgs):null).then(value=>{
    if(!current())return;
    const row=resources[entry.resource];
    let decoded;
    try{decoded=row.decode(value);}
    catch(error){return settle({failure:['shape',source+': '+$appMessage(error),'']});}
    settle({value:decoded});
  },error=>settle({failure:[$appCode(error),source+': '+$appMessage(error),'']}));
}
/*}else{*//*}page-app*/
